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
use crate::{chat, notify, transfer};

const CONNECT_TIMEOUT: Duration = Duration::from_secs(6);
const USER_DECISION_TIMEOUT: Duration = Duration::from_secs(60);
const HEARTBEAT_INTERVAL: Duration = Duration::from_secs(5);
const READ_TIMEOUT: Duration = Duration::from_secs(20);

pub async fn start(state: Arc<AppState>) {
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
                let st = state.clone();
                tauri::async_runtime::spawn(async move {
                    if let Err(e) = handle_incoming(st, stream, addr).await {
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

async fn handle_incoming(state: Arc<AppState>, mut stream: TcpStream, addr: SocketAddr) -> Result<()> {
    stream.set_nodelay(true).ok();
    let ip = normalize_ip(addr.ip());
    let first = timeout(Duration::from_secs(10), read_msg(&mut stream)).await??;
    match first {
        Msg::InfoRequest => {
            let profile = state.profile();
            write_msg(&mut stream, &Msg::InfoResponse { profile }).await?;
        }
        Msg::ConnectRequest { profile, port } => {
            handle_connect_request(state, stream, profile, ip, port).await?;
        }
        Msg::FileStream { transfer_id, device_id } => {
            transfer::receive_stream(state, stream, transfer_id, device_id, ip).await?;
        }
        _ => {}
    }
    Ok(())
}

pub async fn request_info(ip: &str, port: u16) -> Result<Profile> {
    let mut stream = timeout(CONNECT_TIMEOUT, TcpStream::connect((ip, port))).await??;
    write_msg(&mut stream, &Msg::InfoRequest).await?;
    match timeout(Duration::from_secs(6), read_msg(&mut stream)).await?? {
        Msg::InfoResponse { profile } => Ok(profile),
        _ => bail!("unexpected response"),
    }
}

async fn handle_connect_request(
    state: Arc<AppState>,
    mut stream: TcpStream,
    profile: Profile,
    ip: String,
    port: u16,
) -> Result<()> {
    let device_id = profile.device_id.clone();
    if device_id.is_empty() || device_id == state.device_id {
        bail!("invalid device id");
    }

    let settings = state.settings();
    let auto_accept = settings.auto_accept_trusted && state.is_trusted(&device_id);

    let accepted = if auto_accept {
        true
    } else {
        let (tx, rx) = oneshot::channel();
        state.conn_requests.lock().unwrap().insert(
            device_id.clone(),
            PendingConnRequest {
                profile: profile.clone(),
                ip: ip.clone(),
                port,
                created_at: now_ms(),
                responder: Some(tx),
            },
        );
        state.emit_connection_requests();
        let decision = timeout(USER_DECISION_TIMEOUT, rx).await;
        state.conn_requests.lock().unwrap().remove(&device_id);
        state.emit_connection_requests();
        matches!(decision, Ok(Ok(true)))
    };

    if !accepted {
        let _ = write_msg(
            &mut stream,
            &Msg::ConnectResponse {
                accepted: false,
                profile: None,
                reason: Some("Запрос отклонён".into()),
            },
        )
        .await;
        return Ok(());
    }

    let me = state.profile();
    write_msg(
        &mut stream,
        &Msg::ConnectResponse {
            accepted: true,
            profile: Some(me),
            reason: None,
        },
    )
    .await?;

    {
        let db = state.db.lock().unwrap();
        db::upsert_trusted(&db, &profile, &ip, port)?;
    }
    state.suppress_reconnect.lock().unwrap().remove(&device_id);
    run_control(state, profile, ip, port, stream).await;
    Ok(())
}

pub fn respond_connection(state: &AppState, device_id: &str, accept: bool) -> Result<()> {
    let responder = {
        let mut reqs = state.conn_requests.lock().unwrap();
        reqs.get_mut(device_id).and_then(|r| r.responder.take())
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

    let result = dial(&state, &ip, port).await;
    state.connecting.lock().unwrap().remove(&device_id);
    state.mark_peers_dirty();

    let (stream, profile) = result?;
    if profile.device_id != device_id {
        bail!("Устройство ответило с другим идентификатором");
    }
    {
        let db = state.db.lock().unwrap();
        db::upsert_trusted(&db, &profile, &ip, port)?;
    }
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

async fn dial(state: &AppState, ip: &str, port: u16) -> Result<(TcpStream, Profile)> {
    let mut stream = timeout(CONNECT_TIMEOUT, TcpStream::connect((ip, port)))
        .await
        .map_err(|_| anyhow!("Таймаут подключения к {ip}:{port}"))??;
    stream.set_nodelay(true).ok();
    let me = state.profile();
    let my_port = state.tcp_port.load(Ordering::SeqCst);
    write_msg(&mut stream, &Msg::ConnectRequest { profile: me, port: my_port }).await?;
    let response = timeout(USER_DECISION_TIMEOUT + Duration::from_secs(10), read_msg(&mut stream))
        .await
        .map_err(|_| anyhow!("Устройство не ответило на запрос"))??;
    match response {
        Msg::ConnectResponse {
            accepted: true,
            profile: Some(p),
            ..
        } => Ok((stream, p)),
        Msg::ConnectResponse { reason, .. } => bail!(reason.unwrap_or_else(|| "Запрос отклонён".into())),
        _ => bail!("Неожиданный ответ"),
    }
}

/// Owns one paired control link: heartbeat, message dispatch, cleanup on drop.
pub async fn run_control(state: Arc<AppState>, profile: Profile, ip: String, port: u16, stream: TcpStream) {
    let device_id = profile.device_id.clone();
    let conn_id = state.next_conn_id.fetch_add(1, Ordering::SeqCst);
    let (mut reader, mut writer) = stream.into_split();
    let (tx, mut rx) = mpsc::unbounded_channel::<Msg>();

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
    let peer_name = if profile.nickname.is_empty() { profile.device_name.clone() } else { profile.nickname.clone() };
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
    chat::on_peer_connected(&state, &device_id);

    loop {
        match timeout(READ_TIMEOUT, read_msg(&mut reader)).await {
            Ok(Ok(Msg::Disconnect)) => {
                state.suppress_reconnect.lock().unwrap().insert(device_id.clone());
                break;
            }
            Ok(Ok(msg)) => handle_control_msg(&state, &device_id, msg),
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

fn handle_control_msg(state: &Arc<AppState>, peer_id: &str, msg: Msg) {
    match msg {
        Msg::Ping => {
            let _ = state.send_to(peer_id, Msg::Pong);
        }
        Msg::ProfileUpdate { profile } => {
            if profile.device_id != peer_id {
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
        Msg::FileOffer {
            transfer_id,
            file_name,
            size,
            chat_id,
            chat_msg_id,
        } => {
            let ctx = chat_id.zip(chat_msg_id);
            transfer::on_offer(state, peer_id, transfer_id, file_name, size, ctx)
        }
        Msg::ChatMeta { meta } => chat::on_meta(state, peer_id, meta),
        Msg::ChatMessages { chat_id, messages } => chat::on_messages(state, peer_id, chat_id, messages),
        Msg::ChatSyncRequest { chat_id, heads } => chat::on_sync_request(state, peer_id, chat_id, heads),
        Msg::ChatReceipts { chat_id, receipts } => chat::on_receipts(state, peer_id, chat_id, receipts),
        Msg::ChatFileRequest { chat_id, msg_id } => chat::on_file_request(state, peer_id, chat_id, msg_id),
        Msg::FileOfferResponse { transfer_id, accepted } => {
            transfer::on_offer_response(state, peer_id, &transfer_id, accepted)
        }
        Msg::TransferCancel { transfer_id } => transfer::on_remote_cancel(state, peer_id, &transfer_id),
        _ => {}
    }
}

pub fn disconnect_peer(state: &AppState, device_id: &str) {
    let conn = state.conns.lock().unwrap().remove(device_id);
    if let Some(c) = conn {
        let _ = c.tx.send(Msg::Disconnect);
    }
    state.suppress_reconnect.lock().unwrap().insert(device_id.to_string());
    transfer::fail_pending_for_peer(state, device_id);
    state.mark_peers_dirty();
}
