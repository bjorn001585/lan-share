//! UDP broadcast discovery: every instance periodically shouts an `Announce`
//! datagram to the LAN and listens for others on the same port.

use std::net::{Ipv4Addr, SocketAddr};
use std::sync::atomic::Ordering;
use std::sync::Arc;
use std::time::{Duration, Instant};

use socket2::{Domain, Protocol, Socket, Type};
use tokio::net::UdpSocket;

use crate::models::Profile;
use crate::network;
use crate::protocol::{Announce, APP_ID, PROTOCOL_VERSION};
use crate::state::{AppState, PeerEntry, ONLINE_TIMEOUT};
use crate::util::{avatar_hash, broadcast_targets, normalize_ip, now_ms};

fn bind(port: u16) -> std::io::Result<UdpSocket> {
    let socket = Socket::new(Domain::IPV4, Type::DGRAM, Some(Protocol::UDP))?;
    socket.set_reuse_address(true)?;
    #[cfg(all(unix, not(any(target_os = "solaris", target_os = "illumos"))))]
    socket.set_reuse_port(true)?;
    socket.set_broadcast(true)?;
    socket.set_nonblocking(true)?;
    socket.bind(&SocketAddr::from((Ipv4Addr::UNSPECIFIED, port)).into())?;
    UdpSocket::from_std(socket.into())
}

fn make_announce(state: &AppState, kind: &str) -> Option<Vec<u8>> {
    let port = state.tcp_port.load(Ordering::SeqCst);
    if port == 0 {
        return None;
    }
    let p = state.profile();
    let a = Announce {
        app: APP_ID.into(),
        v: PROTOCOL_VERSION,
        kind: kind.into(),
        device_id: p.device_id,
        nickname: p.nickname,
        device_name: p.device_name,
        os: p.os,
        status_message: p.status_message,
        port,
        avatar_hash: avatar_hash(&p.avatar),
        app_version: p.app_version,
    };
    serde_json::to_vec(&a).ok()
}

pub async fn start(state: Arc<AppState>) {
    let port = state.settings().discovery_port;
    let socket = match bind(port) {
        Ok(s) => Arc::new(s),
        Err(e) => {
            eprintln!("[lanshare] UDP discovery bind failed on {port}: {e}");
            return;
        }
    };

    let sender_socket = socket.clone();
    let sender_state = state.clone();
    tauri::async_runtime::spawn(async move {
        loop {
            let settings = sender_state.settings();
            if settings.discoverable {
                if let Some(pkt) = make_announce(&sender_state, "announce") {
                    for addr in broadcast_targets(port) {
                        let _ = sender_socket.send_to(&pkt, addr).await;
                    }
                }
            }
            tokio::time::sleep(Duration::from_secs(settings.broadcast_interval.clamp(1, 60))).await;
        }
    });

    tauri::async_runtime::spawn(auto_reconnect_loop(state.clone()));

    let mut buf = vec![0u8; 8192];
    loop {
        let (n, addr) = match socket.recv_from(&mut buf).await {
            Ok(v) => v,
            Err(_) => {
                // Windows reports WSAECONNRESET on UDP after ICMP unreachable; just keep going.
                tokio::time::sleep(Duration::from_millis(100)).await;
                continue;
            }
        };
        let Ok(announce) = serde_json::from_slice::<Announce>(&buf[..n]) else {
            continue;
        };
        if announce.app != APP_ID || announce.device_id == state.device_id {
            continue;
        }
        handle_announce(&state, &socket, announce, addr).await;
    }
}

async fn handle_announce(state: &Arc<AppState>, socket: &UdpSocket, a: Announce, addr: SocketAddr) {
    let ip = normalize_ip(addr.ip());

    if a.kind == "bye" {
        state.peers.lock().unwrap().remove(&a.device_id);
        state.mark_peers_dirty();
        return;
    }

    let mut should_reply = false;
    let mut fetch_avatar = false;
    {
        let mut peers = state.peers.lock().unwrap();
        let entry = peers.entry(a.device_id.clone()).or_insert_with(|| {
            should_reply = true;
            PeerEntry {
                profile: Profile {
                    device_id: a.device_id.clone(),
                    ..Default::default()
                },
                ip: ip.clone(),
                port: a.port,
                last_seen: Instant::now(),
                last_seen_ts: now_ms(),
                avatar_hash: 0,
                avatar_fetched_hash: 0,
                avatar_fetching: false,
            }
        });
        if entry.last_seen.elapsed() > ONLINE_TIMEOUT {
            should_reply = true;
        }
        entry.profile.nickname = a.nickname.clone();
        entry.profile.device_name = a.device_name.clone();
        entry.profile.os = a.os.clone();
        entry.profile.status_message = a.status_message.clone();
        entry.profile.app_version = a.app_version.clone();
        entry.ip = ip.clone();
        entry.port = a.port;
        entry.last_seen = Instant::now();
        entry.last_seen_ts = now_ms();
        entry.avatar_hash = a.avatar_hash;
        if a.avatar_hash == 0 {
            entry.profile.avatar = None;
            entry.avatar_fetched_hash = 0;
        } else if entry.avatar_fetched_hash != a.avatar_hash && !entry.avatar_fetching {
            entry.avatar_fetching = true;
            fetch_avatar = true;
        }
    }

    if should_reply && state.notified_devices.lock().unwrap().insert(a.device_id.clone()) {
        let name = if a.nickname.is_empty() { a.device_name.clone() } else { a.nickname.clone() };
        crate::notify::push(
            state,
            "devices",
            "device_found",
            "Найдено новое устройство",
            format!("{name} · {} · {ip}", a.device_name),
            Some(a.device_id.clone()),
            None,
        );
    }

    if should_reply {
        state.mark_peers_dirty();
        if state.settings().discoverable {
            if let Some(pkt) = make_announce(state, "announce") {
                let _ = socket.send_to(&pkt, addr).await;
            }
        }
    }

    if fetch_avatar {
        let st = state.clone();
        let device_id = a.device_id.clone();
        let hash = a.avatar_hash;
        let port = a.port;
        tauri::async_runtime::spawn(async move {
            let result = network::request_info(&ip, port).await;
            {
                let mut peers = st.peers.lock().unwrap();
                if let Some(e) = peers.get_mut(&device_id) {
                    e.avatar_fetching = false;
                    if let Ok(profile) = &result {
                        e.profile.avatar = profile.avatar.clone();
                        e.avatar_fetched_hash = hash;
                    }
                }
            }
            if let Ok(profile) = result {
                let db = st.db.lock().unwrap();
                let _ = crate::db::update_trusted_avatar(&db, &device_id, &profile.avatar);
            }
            st.mark_peers_dirty();
        });
    }
}

/// Re-establishes control connections with trusted devices as soon as they show up.
/// Only the side with the lexicographically smaller device id dials, avoiding duplicate links.
async fn auto_reconnect_loop(state: Arc<AppState>) {
    loop {
        tokio::time::sleep(Duration::from_secs(3)).await;
        if !state.settings().auto_reconnect {
            continue;
        }
        let candidates: Vec<String> = {
            let peers = state.peers.lock().unwrap();
            peers
                .iter()
                .filter(|(id, p)| p.last_seen.elapsed() < ONLINE_TIMEOUT && state.device_id.as_str() < id.as_str())
                .map(|(id, _)| id.clone())
                .collect()
        };
        for id in candidates {
            let busy = state.is_connected(&id)
                || state.connecting.lock().unwrap().contains(&id)
                || state.conn_requests.lock().unwrap().contains_key(&id)
                || state.suppress_reconnect.lock().unwrap().contains(&id);
            if busy || !state.is_trusted(&id) {
                continue;
            }
            let st = state.clone();
            tauri::async_runtime::spawn(async move {
                let _ = network::connect_to_peer(st, id).await;
            });
        }
    }
}

pub fn send_bye(state: &AppState) {
    let port = state.settings().discovery_port;
    if let Some(pkt) = make_announce(state, "bye") {
        if let Ok(sock) = std::net::UdpSocket::bind((Ipv4Addr::UNSPECIFIED, 0)) {
            let _ = sock.set_broadcast(true);
            for addr in broadcast_targets(port) {
                let _ = sock.send_to(&pkt, addr);
            }
        }
    }
}
