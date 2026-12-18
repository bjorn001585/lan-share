//! TCP server + persistent control connections between paired devices.

use std::net::SocketAddr;
use std::sync::atomic::Ordering;
use std::sync::Arc;
use std::time::Duration;

use anyhow::{anyhow, bail, Result};
use tokio::io::AsyncWriteExt;
use tokio::net::{TcpListener, TcpStream};
use tokio::sync::{mpsc, oneshot};
use tokio::time::timeout;

use crate::db;
use crate::models::Profile;
use crate::protocol::{read_msg, write_msg, Msg};
use crate::state::{AppState, ControlConn, PendingConnRequest};
use crate::util::{normalize_ip, now_ms};
use crate::{channel, chat, notify, security, transfer};
use tokio::io::DuplexStream;

const CONNECT_TIMEOUT: Duration = Duration::from_secs(6);
const USER_DECISION_TIMEOUT: Duration = Duration::from_secs(60);
const HEARTBEAT_INTERVAL: Duration = Duration::from_secs(5);
const READ_TIMEOUT: Duration = Duration::from_secs(20);

pub async fn start(state: Arc<AppState>) {
    let handshakes = Arc::new(tokio::sync::Semaphore::new(32));
    let preferred = state.settings().tcp_port;
    let listener = match TcpListener::bind(("0.0.0.0", preferred)).await {
        Ok(l) => l,
        Err(e) => {
            eprintln!("[lanshare] TCP port {preferred} busy ({e}), using a random port");
            match TcpListener::bind(("0.0.0.0", 0)).await {
                Ok(l) => l,
                Err(e) => {
                    eprintln!("[lanshare] TCP bind failed: {e}");
                    return;
                }
            }
        }
    };
    let port = listener.local_addr().map(|a| a.port()).unwrap_or(preferred);
    state.tcp_port.store(port, Ordering::SeqCst);

    loop {
        match listener.accept().await {
            Ok((stream, addr)) => {
                let Ok(permit) = handshakes.clone().try_acquire_owned() else {
                    continue;
                };
                let st = state.clone();
                tauri::async_runtime::spawn(async move {
                    if let Err(e) = handle_incoming(st, stream, addr, permit).await {
                        eprintln!("[lanshare] incoming {addr}: {e}");
                    }
                });
            }
            Err(e) => {
                eprintln!("[lanshare] accept error: {e}");
                tokio::time::sleep(Duration::from_millis(200)).await;
            }
        }
    }
}

async fn handle_incoming(
    state: Arc<AppState>,
    stream: TcpStream,
    addr: SocketAddr,
    permit: tokio::sync::OwnedSemaphorePermit,
) -> Result<()> {
    let ip = normalize_ip(addr.ip());
    let (stream, profile, port) = pair(&state, stream, &ip, None).await?;
    drop(permit);
    run_control(state, profile, ip, port, stream).await;
    Ok(())
}

pub(crate) async fn pair(
    state: &AppState,
    socket: TcpStream,
    ip: &str,
    expected: Option<&str>,
) -> Result<(DuplexStream, Profile, u16)> {
    let channel::Channel {
        mut stream,
        noise,
        signing,
        code,
    } = timeout(
        CONNECT_TIMEOUT,
        channel::start(socket, &state.identity, expected.is_some()),
    )
    .await??;
    // Both sides exchange a minimal profile before approving the full profile.
    let known = state.db.lock().unwrap().query_row(
        "SELECT EXISTS(SELECT 1 FROM device_keys WHERE noise=?1 AND signing=?2)",
        [&noise, &signing],
        |r| r.get::<_, bool>(0),
    )?;
    let mut me = state.profile();
    me.avatar = None;
    me.status_message.clear();
    let hello = Msg::Hello {
        profile: me,
        port: state.tcp_port.load(Ordering::SeqCst),
        known: known && (expected.is_some() || state.settings().auto_accept_trusted),
    };
    timeout(CONNECT_TIMEOUT, write_msg(&mut stream, &hello)).await??;
    let Msg::Hello {
        profile,
        port,
        known: remote_known,
    } = timeout(CONNECT_TIMEOUT, read_msg(&mut stream)).await??
    else {
        bail!("Неверное приветствие")
    };
    let id = profile.device_id.clone();
    if uuid::Uuid::parse_str(&id).is_err()
        || id == state.device_id
        || expected.is_some_and(|e| e != id)
        || port == 0
        || profile.nickname.len() > 256
        || profile.device_name.len() > 256
        || profile.avatar.is_some()
    {
        bail!("Неверный профиль устройства")
    }
    let pin = security::pin(&state.db.lock().unwrap(), &id)?;
    if pin.is_some_and(|p| p.0 != noise || p.1 != signing) || known && !state.is_trusted(&id) {
        bail!("Изменился ключ устройства. Проверьте устройство перед повторным сопряжением.")
    }
    let accepted = if known && remote_known && (expected.is_some() || state.settings().auto_accept_trusted) {
        true
    } else {
        let (tx, rx) = oneshot::channel();
        {
            let mut requests = state.conn_requests.lock().unwrap();
            if requests.contains_key(&id) || requests.len() >= 8 {
                bail!("Уже идёт сопряжение")
            }
            requests.insert(
                id.clone(),
                PendingConnRequest {
                    profile: profile.clone(),
                    ip: ip.into(),
                    port,
                    created_at: now_ms(),
                    code: code.clone(),
                    responder: Some(tx),
                },
            );
        }
        state.emit_connection_requests();
        let decision = timeout(USER_DECISION_TIMEOUT, rx).await;
        state.conn_requests.lock().unwrap().remove(&id);
        state.emit_connection_requests();
        matches!(decision, Ok(Ok(true)))
    };
    timeout(CONNECT_TIMEOUT, write_msg(&mut stream, &Msg::Confirm { accepted })).await??;
    if !accepted
        || !matches!(
            timeout(USER_DECISION_TIMEOUT + CONNECT_TIMEOUT, read_msg(&mut stream)).await??,
            Msg::Confirm { accepted: true }
        )
    {
        bail!("Сопряжение отклонено или истекло время ожидания")
    }
    security::remember(&state.db.lock().unwrap(), &profile, ip, port, &noise, &signing)?;
    state.suppress_reconnect.lock().unwrap().remove(&id);
    Ok((stream, profile, port))
}

pub fn respond_connection(state: &AppState, device_id: &str, code: &str, accept: bool) -> Result<()> {
    let responder = {
        let mut reqs = state.conn_requests.lock().unwrap();
        reqs.get_mut(device_id)
            .filter(|r| r.code == code)
            .and_then(|r| r.responder.take())
    };
    let responder = responder.ok_or_else(|| anyhow!("Запрос не найден или истёк"))?;
    let _ = responder.send(accept);
    Ok(())
}

pub async fn connect_to_peer(state: Arc<AppState>, device_id: String) -> Result<()> {
    if state.is_connected(&device_id) {
        return Ok(());
    }
    let (ip, port) = resolve_address(&state, &device_id)?;

    if !state.connecting.lock().unwrap().insert(device_id.clone()) {
        return Ok(());
    }
    state.suppress_reconnect.lock().unwrap().remove(&device_id);
    state.mark_peers_dirty();

    let result = async {
        let socket = timeout(CONNECT_TIMEOUT, TcpStream::connect((ip.as_str(), port))).await??;
        pair(&state, socket, &ip, Some(&device_id)).await
    }
    .await;
    state.connecting.lock().unwrap().remove(&device_id);
    state.mark_peers_dirty();

    let (stream, profile, port) = result?;
    tauri::async_runtime::spawn(run_control(state, profile, ip, port, stream));
    Ok(())
}

fn resolve_address(state: &AppState, device_id: &str) -> Result<(String, u16)> {
    if let Some(p) = state.peers.lock().unwrap().get(device_id) {
        return Ok((p.ip.clone(), p.port));
    }
    let trusted = db::list_trusted(&state.db.lock().unwrap())?;
    trusted
        .into_iter()
        .find(|t| t.profile.device_id == device_id)
        .map(|t| (t.last_ip, t.last_port))
        .ok_or_else(|| anyhow!("Устройство не найдено в сети"))
}

/// Owns one paired control link: heartbeat, message dispatch, cleanup on drop.
pub async fn run_control(state: Arc<AppState>, profile: Profile, ip: String, port: u16, stream: DuplexStream) {
    let device_id = profile.device_id.clone();
    let conn_id = state.next_conn_id.fetch_add(1, Ordering::SeqCst);
    let (mut reader, mut writer) = tokio::io::split(stream);
    let (tx, mut rx) = mpsc::channel::<Msg>(24);

    state.conns.lock().unwrap().insert(
        device_id.clone(),
        ControlConn {
            conn_id,
            tx,
            ip,
            port,
            profile: profile.clone(),
        },
    );
    state.mark_peers_dirty();
    let peer_name = if profile.nickname.is_empty() {
        profile.device_name.clone()
    } else {
        profile.nickname.clone()
    };
    notify::push(
        &state,
        "connections",
        "peer_connected",
        "Устройство подключено",
        format!("{peer_name} ({})", profile.device_name),
        Some(device_id.clone()),
        profile.avatar.clone(),
    );

    tauri::async_runtime::spawn(async move {
        let mut ping = tokio::time::interval(HEARTBEAT_INTERVAL);
        ping.tick().await;
        loop {
            tokio::select! {
                msg = rx.recv() => match msg {
                    Some(m) => {
                        let stop = matches!(m, Msg::Disconnect);
                        if write_msg(&mut writer, &m).await.is_err() || stop {
                            break;
                        }
                    }
                    None => break,
                },
                _ = ping.tick() => {
                    if write_msg(&mut writer, &Msg::Ping).await.is_err() {
                        break;
                    }
                }
            }
        }
        let _ = writer.shutdown().await;
    });

    // Exchange chat metadata and missing messages as soon as the link is up.
    let _ = state.send_to(
        &device_id,
        Msg::ProfileUpdate {
            profile: state.profile(),
        },
    );
    chat::on_peer_connected(&state, &device_id);

    loop {
        match timeout(READ_TIMEOUT, read_msg(&mut reader)).await {
            Ok(Ok(Msg::Disconnect)) => {
                state.suppress_reconnect.lock().unwrap().insert(device_id.clone());
                break;
            }
            Ok(Ok(msg)) => {
                if !state
                    .conns
                    .lock()
                    .unwrap()
                    .get(&device_id)
                    .is_some_and(|c| c.conn_id == conn_id)
                {
                    break;
                }
                let st = state.clone();
                let peer = device_id.clone();
                if tokio::task::spawn_blocking(move || handle_control_msg(&st, &peer, msg))
                    .await
                    .is_err()
                {
                    break;
                }
            }
            _ => break,
        }
    }

    let was_current = {
        let mut conns = state.conns.lock().unwrap();
        match conns.get(&device_id) {
            Some(c) if c.conn_id == conn_id => {
                conns.remove(&device_id);
                true
            }
            _ => false,
        }
    };
    if was_current {
        crate::replica::forget_locations(&state, &device_id);
        transfer::fail_pending_for_peer(&state, &device_id);
        notify::push(
            &state,
            "connections",
            "peer_disconnected",
            "Соединение закрыто",
            peer_name,
            Some(device_id.clone()),
            None,
        );
    }
    state.mark_peers_dirty();
    state.chats_dirty.store(true, Ordering::SeqCst);
}

pub(crate) fn handle_control_msg(state: &Arc<AppState>, peer_id: &str, msg: Msg) {
    match msg {
        Msg::Ping => {
            let _ = state.send_to(peer_id, Msg::Pong);
        }
        Msg::ProfileUpdate { profile } => {
            if profile.device_id != peer_id
                || profile.nickname.len() > 256
                || profile.device_name.len() > 256
                || profile.status_message.len() > 512
                || profile
                    .avatar
                    .as_ref()
                    .is_some_and(|x| x.len() > 512 * 1024 || !x.starts_with("data:image/"))
            {
                return;
            }
            let (ip, port) = {
                let mut conns = state.conns.lock().unwrap();
                match conns.get_mut(peer_id) {
                    Some(c) => {
                        c.profile = profile.clone();
                        (c.ip.clone(), c.port)
                    }
                    None => return,
                }
            };
            if let Some(p) = state.peers.lock().unwrap().get_mut(peer_id) {
                p.profile = profile.clone();
            }
            let db = state.db.lock().unwrap();
            let _ = db::upsert_trusted(&db, &profile, &ip, port);
            drop(db);
            state.mark_peers_dirty();
        }
        Msg::SyncNext { chat_id, heads } => {
            if heads.len() <= 1024 && chat::peer_may_read(state, peer_id, &chat_id) {
                let _ = state.send_to(peer_id, Msg::ChatSyncRequest { chat_id, heads });
            }
        }
        Msg::Mail {
            recipient,
            body,
            expires,
        } => {
            let _ = crate::mailbox::deliver(state, peer_id, recipient, body, expires);
        }
        Msg::MailAck { token } => {
            let _ = state
                .db
                .lock()
                .unwrap()
                .execute("DELETE FROM mailbox WHERE token=?1 AND recipient=?2", [&token, peer_id]);
        }
        Msg::FileOffer {
            transfer_id,
            file_name,
            manifest,
        } => transfer::on_offer(state, peer_id, transfer_id, file_name, manifest),
        Msg::FileProgress {
            transfer_id,
            done,
            complete,
        } => transfer::remote_progress(state, peer_id, &transfer_id, done, complete),
        Msg::DirectReady { chat_id } => {
            if chat::dm_id(&state.device_id, peer_id) == chat_id {
                chat::request_sync(state, peer_id, &chat_id)
            }
        }
        Msg::ChatMeta { meta } => chat::on_meta(state, peer_id, meta),
        Msg::ChatMessages { chat_id, messages } => chat::on_messages(state, peer_id, chat_id, messages),
        Msg::ChatSyncRequest { chat_id, heads } => chat::on_sync_request(state, peer_id, chat_id, heads),
        Msg::ChatReceipts { chat_id, receipts } => chat::on_receipts(state, peer_id, chat_id, receipts),
        Msg::FileOfferResponse { transfer_id, accepted } => {
            transfer::on_offer_response(state, peer_id, &transfer_id, accepted)
        }
        Msg::TransferCancel { transfer_id } => transfer::on_remote_cancel(state, peer_id, &transfer_id),
        other => crate::replica::receive(state, peer_id, other),
    }
}

pub fn disconnect_peer(state: &AppState, device_id: &str) {
    let conn = state.conns.lock().unwrap().remove(device_id);
    if let Some(c) = conn {
        let _ = c.tx.try_send(Msg::Disconnect);
    }
    state.suppress_reconnect.lock().unwrap().insert(device_id.to_string());
    crate::replica::forget_locations(state, device_id);
    transfer::fail_pending_for_peer(state, device_id);
    state.mark_peers_dirty();
}
