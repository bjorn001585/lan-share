use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicI64, AtomicU16, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, RwLock};
use std::time::{Duration, Instant};

use anyhow::{anyhow, Result};
#[cfg(not(test))]
use tauri::AppHandle;
use tauri::Emitter;
#[cfg(test)]
type AppHandle = tauri::AppHandle<tauri::test::MockRuntime>;
use tokio::sync::{mpsc, oneshot};

use crate::db;
use crate::models::{ConnectionRequestView, PeerView, Profile, Settings, TransferView};
use crate::protocol::Msg;

pub const ONLINE_TIMEOUT: Duration = Duration::from_secs(12);

pub struct PeerEntry {
    pub profile: Profile,
    pub ip: String,
    pub port: u16,
    pub last_seen: Instant,
    pub last_seen_ts: i64,
}

pub struct ControlConn {
    pub conn_id: u64,
    pub tx: mpsc::Sender<Msg>,
    pub ip: String,
    pub port: u16,
    pub profile: Profile,
}

pub struct PendingConnRequest {
    pub code: String,
    pub profile: Profile,
    pub ip: String,
    pub port: u16,
    pub created_at: i64,
    pub responder: Option<oneshot::Sender<bool>>,
}

pub struct Transfer {
    pub view: Mutex<TransferView>,
    pub cancel: AtomicBool,
    pub manifest: crate::vault::Manifest,
    /// (chat_id, msg_id) when the file was shared inside a chat.
    pub chat: Option<(String, String)>,
}

impl Transfer {
    pub fn snapshot(&self) -> TransferView {
        self.view.lock().unwrap().clone()
    }

    pub fn set_status(&self, status: &str) {
        self.view.lock().unwrap().status = status.into();
    }
}

pub fn is_terminal(status: &str) -> bool {
    matches!(status, "completed" | "rejected" | "cancelled" | "failed")
}

pub struct AppState {
    pub app: AppHandle,
    pub vault: crate::vault::Vault,
    pub identity: crate::security::Identity,
    pub db: Mutex<rusqlite::Connection>,
    pub db_path: PathBuf,
    pub device_id: String,
    pub settings: RwLock<Settings>,
    pub profile: RwLock<Profile>,
    pub peers: Mutex<HashMap<String, PeerEntry>>,
    pub conns: Mutex<HashMap<String, ControlConn>>,
    pub conn_requests: Mutex<HashMap<String, PendingConnRequest>>,
    pub transfers: Mutex<HashMap<String, Arc<Transfer>>>,
    pub connecting: Mutex<HashSet<String>>,
    pub suppress_reconnect: Mutex<HashSet<String>>,
    pub reserved_paths: Mutex<HashSet<PathBuf>>,
    pub tcp_port: AtomicU16,
    pub next_conn_id: AtomicU64,
    pub transfers_dirty: AtomicBool,
    pub peers_dirty: AtomicBool,
    pub chats_dirty: AtomicBool,
    pub lamport: AtomicI64,
    pub active_chat: Mutex<Option<String>>,
    pub notified_devices: Mutex<HashSet<String>>,
}

impl AppState {
    #[cfg(not(test))]
    pub fn new(app: AppHandle, db_path: PathBuf) -> Result<Self> {
        let (identity, conn) = crate::security::unlock(&db_path)?;
        Self::from_parts(app, db_path, identity, conn)
    }
    pub(crate) fn from_parts(
        app: AppHandle,
        db_path: PathBuf,
        identity: crate::security::Identity,
        conn: rusqlite::Connection,
    ) -> Result<Self> {
        db::init(&conn)?;
        let profile = db::load_or_create_profile(&conn)?;
        let settings = db::load_settings(&conn)?;
        db::save_settings(&conn, &settings)?;
        let lamport = crate::chat_db::max_lamport(&conn).unwrap_or(0);
        Ok(Self {
            chats_dirty: AtomicBool::new(true),
            lamport: AtomicI64::new(lamport),
            active_chat: Mutex::new(None),
            notified_devices: Mutex::new(HashSet::new()),
            app,
            identity,
            vault: crate::vault::Vault::new(db_path.parent().unwrap(), &conn)?,
            device_id: profile.device_id.clone(),
            db: Mutex::new(conn),
            db_path,
            settings: RwLock::new(settings),
            profile: RwLock::new(profile),
            peers: Mutex::new(HashMap::new()),
            conns: Mutex::new(HashMap::new()),
            conn_requests: Mutex::new(HashMap::new()),
            transfers: Mutex::new(HashMap::new()),
            connecting: Mutex::new(HashSet::new()),
            suppress_reconnect: Mutex::new(HashSet::new()),
            reserved_paths: Mutex::new(HashSet::new()),
            tcp_port: AtomicU16::new(0),
            next_conn_id: AtomicU64::new(1),
            transfers_dirty: AtomicBool::new(true),
            peers_dirty: AtomicBool::new(true),
        })
    }

    pub fn settings(&self) -> Settings {
        self.settings.read().unwrap().clone()
    }

    pub fn profile(&self) -> Profile {
        self.profile.read().unwrap().clone()
    }

    pub fn mark_peers_dirty(&self) {
        self.peers_dirty.store(true, Ordering::SeqCst);
    }

    pub fn mark_transfers_dirty(&self) {
        self.transfers_dirty.store(true, Ordering::SeqCst);
    }

    pub fn is_connected(&self, device_id: &str) -> bool {
        self.conns.lock().unwrap().contains_key(device_id)
    }

    pub fn tick_lamport(&self) -> i64 {
        self.lamport.fetch_add(1, Ordering::SeqCst) + 1
    }

    pub fn observe_lamport(&self, value: i64) {
        self.lamport.fetch_max(value, Ordering::SeqCst);
    }

    /// connected | online | offline
    pub fn peer_status(&self, device_id: &str) -> String {
        if self.is_connected(device_id) {
            return "connected".into();
        }
        let online = self
            .peers
            .lock()
            .unwrap()
            .get(device_id)
            .is_some_and(|p| p.last_seen.elapsed() < ONLINE_TIMEOUT);
        if online { "online" } else { "offline" }.into()
    }

    pub fn peer_ip(&self, device_id: &str) -> String {
        if let Some(c) = self.conns.lock().unwrap().get(device_id) {
            return c.ip.clone();
        }
        self.peers
            .lock()
            .unwrap()
            .get(device_id)
            .map(|p| p.ip.clone())
            .unwrap_or_default()
    }

    /// Best known profile: live connection, then discovery, then the trusted-device table.
    /// Must not be called while holding the db lock.
    pub fn known_profile(&self, device_id: &str) -> Option<Profile> {
        if let Some(c) = self.conns.lock().unwrap().get(device_id) {
            return Some(c.profile.clone());
        }
        let discovered = self
            .peers
            .lock()
            .unwrap()
            .get(device_id)
            .filter(|p| !p.profile.nickname.is_empty())
            .map(|p| p.profile.clone());
        let trusted = db::list_trusted(&self.db.lock().unwrap())
            .ok()
            .and_then(|l| l.into_iter().find(|t| t.profile.device_id == device_id))
            .map(|t| t.profile);
        if trusted.is_some() && self.is_trusted(device_id) {
            return trusted;
        }
        match (discovered, trusted) {
            (Some(mut d), t) => {
                if d.avatar.is_none() {
                    d.avatar = t.and_then(|t| t.avatar);
                }
                Some(d)
            }
            (None, t) => t,
        }
    }

    pub fn is_trusted(&self, device_id: &str) -> bool {
        db::is_trusted(&self.db.lock().unwrap(), device_id)
    }

    pub fn send_to(&self, device_id: &str, msg: Msg) -> Result<()> {
        let tx = {
            let conns = self.conns.lock().unwrap();
            conns
                .get(device_id)
                .map(|c| c.tx.clone())
                .ok_or_else(|| anyhow!("Устройство не подключено"))?
        };
        tx.try_send(msg)
            .map_err(|_| anyhow!("Очередь заполнена или соединение закрыто"))
    }

    pub fn broadcast_to_connected(&self, msg: Msg) {
        let txs: Vec<_> = self.conns.lock().unwrap().values().map(|c| c.tx.clone()).collect();
        for tx in txs {
            let _ = tx.try_send(msg.clone());
        }
    }

    pub fn get_transfer(&self, id: &str) -> Option<Arc<Transfer>> {
        self.transfers.lock().unwrap().get(id).cloned()
    }

    pub fn reserve_path(&self, dir: &Path, name: &str, overwrite: bool) -> PathBuf {
        let mut reserved = self.reserved_paths.lock().unwrap();
        let path = if overwrite && !reserved.contains(&dir.join(name)) {
            dir.join(name)
        } else {
            crate::util::unique_path(dir, name, |p| reserved.contains(p))
        };
        reserved.insert(path.clone());
        path
    }

    pub fn release_path(&self, path: &Path) {
        self.reserved_paths.lock().unwrap().remove(path);
    }

    pub fn transfer_views(&self) -> Vec<TransferView> {
        let list: Vec<Arc<Transfer>> = self.transfers.lock().unwrap().values().cloned().collect();
        let mut views: Vec<TransferView> = list.iter().map(|t| t.snapshot()).collect();
        views.sort_by(|a, b| b.created_at.cmp(&a.created_at));
        views
    }

    pub fn connection_request_views(&self) -> Vec<ConnectionRequestView> {
        let reqs = self.conn_requests.lock().unwrap();
        let mut list: Vec<_> = reqs
            .iter()
            .map(|(id, r)| ConnectionRequestView {
                code: r.code.clone(),
                device_id: id.clone(),
                nickname: r.profile.nickname.clone(),
                device_name: r.profile.device_name.clone(),
                os: r.profile.os.clone(),
                avatar: r.profile.avatar.clone(),
                ip: r.ip.clone(),
                port: r.port,
                created_at: r.created_at,
            })
            .collect();
        list.sort_by_key(|r| r.created_at);
        list
    }

    pub fn emit_connection_requests(&self) {
        let _ = self.app.emit("connection-requests", self.connection_request_views());
        self.mark_peers_dirty();
    }

    pub fn peer_views(&self) -> Vec<PeerView> {
        let trusted = db::list_trusted(&self.db.lock().unwrap()).unwrap_or_default();
        let mut map: HashMap<String, PeerView> = HashMap::new();

        for t in trusted {
            map.insert(
                t.profile.device_id.clone(),
                PeerView {
                    device_id: t.profile.device_id.clone(),
                    nickname: t.profile.nickname,
                    device_name: t.profile.device_name,
                    os: t.profile.os,
                    avatar: t.profile.avatar,
                    status_message: t.profile.status_message,
                    app_version: String::new(),
                    ip: t.last_ip,
                    port: t.last_port,
                    status: "offline".into(),
                    last_seen: t.last_connected,
                    trusted: self.is_trusted(&t.profile.device_id),
                },
            );
        }

        {
            let peers = self.peers.lock().unwrap();
            for (id, p) in peers.iter() {
                let online = p.last_seen.elapsed() < ONLINE_TIMEOUT;
                let entry = map.entry(id.clone()).or_insert_with(|| PeerView {
                    device_id: id.clone(),
                    nickname: String::new(),
                    device_name: String::new(),
                    os: String::new(),
                    avatar: None,
                    status_message: String::new(),
                    app_version: String::new(),
                    ip: String::new(),
                    port: 0,
                    status: "offline".into(),
                    last_seen: 0,
                    trusted: false,
                });
                if !entry.trusted {
                    entry.nickname = p.profile.nickname.clone();
                    entry.os = p.profile.os.clone();
                    entry.app_version = p.profile.app_version.clone();
                }
                entry.ip = p.ip.clone();
                entry.port = p.port;
                entry.last_seen = p.last_seen_ts;
                if online {
                    entry.status = "online".into();
                }
            }
        }

        {
            let connecting = self.connecting.lock().unwrap();
            for id in connecting.iter() {
                if let Some(e) = map.get_mut(id) {
                    e.status = "connecting".into();
                }
            }
        }

        {
            let reqs = self.conn_requests.lock().unwrap();
            for (id, r) in reqs.iter() {
                let e = map
                    .entry(id.clone())
                    .or_insert_with(|| profile_to_view(&r.profile, &r.ip, r.port));
                e.status = "pending".into();
            }
        }

        {
            let conns = self.conns.lock().unwrap();
            for (id, c) in conns.iter() {
                let e = map
                    .entry(id.clone())
                    .or_insert_with(|| profile_to_view(&c.profile, &c.ip, c.port));
                e.nickname = c.profile.nickname.clone();
                e.device_name = c.profile.device_name.clone();
                e.os = c.profile.os.clone();
                e.status_message = c.profile.status_message.clone();
                if !c.profile.app_version.is_empty() {
                    e.app_version = c.profile.app_version.clone();
                }
                e.avatar = c.profile.avatar.clone().or(e.avatar.take());
                e.ip = c.ip.clone();
                e.port = c.port;
                e.status = "connected".into();
                e.last_seen = crate::util::now_ms();
            }
        }

        let rank = |s: &str| match s {
            "connected" => 0,
            "pending" => 1,
            "connecting" => 2,
            "online" => 3,
            _ => 4,
        };
        let mut list: Vec<PeerView> = map.into_values().collect();
        list.sort_by(|a, b| {
            rank(&a.status)
                .cmp(&rank(&b.status))
                .then_with(|| a.nickname.to_lowercase().cmp(&b.nickname.to_lowercase()))
        });
        list
    }
}

fn profile_to_view(p: &Profile, ip: &str, port: u16) -> PeerView {
    PeerView {
        device_id: p.device_id.clone(),
        nickname: p.nickname.clone(),
        device_name: p.device_name.clone(),
        os: p.os.clone(),
        avatar: p.avatar.clone(),
        status_message: p.status_message.clone(),
        app_version: p.app_version.clone(),
        ip: ip.into(),
        port,
        status: "online".into(),
        last_seen: crate::util::now_ms(),
        trusted: false,
    }
}

/// Coalesces state changes into throttled UI events.
pub async fn run_emitters(state: Arc<AppState>) {
    let mut tick = tokio::time::interval(Duration::from_millis(250));
    let mut n: u64 = 0;
    loop {
        tick.tick().await;
        n = n.wrapping_add(1);
        if state.transfers_dirty.swap(false, Ordering::SeqCst) {
            let _ = state.app.emit("transfers-updated", state.transfer_views());
        }
        if state.peers_dirty.swap(false, Ordering::SeqCst) || n % 8 == 0 {
            let _ = state.app.emit("peers-updated", state.peer_views());
        }
        if state.chats_dirty.swap(false, Ordering::SeqCst) || n % 16 == 0 {
            let _ = state.app.emit("chats-updated", ());
        }
    }
}
