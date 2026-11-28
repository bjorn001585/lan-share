//! File transfers. Each accepted file gets its own dedicated TCP connection, so any
//! number of uploads and downloads run in parallel without a queue.

use std::path::{Path, PathBuf};
use std::sync::atomic::Ordering;
use std::sync::Arc;
use std::time::{Duration, Instant};

use anyhow::{anyhow, bail, Result};
use tauri::Emitter;
use tokio::io::{AsyncReadExt, AsyncWriteExt, BufWriter};
use tokio::net::TcpStream;
use tokio::time::timeout;

use crate::models::TransferView;
use crate::protocol::{read_msg, write_msg, Msg};
use crate::state::{is_terminal, AppState, Transfer};
use crate::util::{human_size, now_ms, sanitize_file_name};
use crate::{chat, db, notify};

const CHUNK: usize = 256 * 1024;
const IO_TIMEOUT: Duration = Duration::from_secs(60);

struct Meter {
    start: Instant,
    last: Instant,
    last_bytes: u64,
    speed: f64,
}

impl Meter {
    fn new() -> Self {
        let now = Instant::now();
        Self {
            start: now,
            last: now,
            last_bytes: 0,
            speed: 0.0,
        }
    }

    fn tick(&mut self, state: &AppState, t: &Transfer, done: u64, total: u64, force: bool) {
        let now = Instant::now();
        let dt = now.duration_since(self.last).as_secs_f64();
        if !force && dt < 0.25 {
            return;
        }
        let instant = (done.saturating_sub(self.last_bytes)) as f64 / dt.max(0.001);
        self.speed = if self.speed == 0.0 {
            instant
        } else {
            self.speed * 0.7 + instant * 0.3
        };
        self.last = now;
        self.last_bytes = done;
        let elapsed = now.duration_since(self.start).as_millis() as u64;
        let eta = if self.speed > 1.0 {
            Some(((total.saturating_sub(done)) as f64 / self.speed * 1000.0) as u64)
        } else {
            None
        };
        {
            let mut v = t.view.lock().unwrap();
            v.transferred = done;
            v.speed = self.speed;
            v.elapsed_ms = elapsed;
            v.eta_ms = eta;
        }
        state.mark_transfers_dirty();
    }
}

fn peer_info(state: &AppState, peer_id: &str) -> Option<(String, u16, crate::models::Profile)> {
    let conns = state.conns.lock().unwrap();
    conns.get(peer_id).map(|c| (c.ip.clone(), c.port, c.profile.clone()))
}

/// Moves a transfer into a terminal state exactly once and records it in history.
pub fn finish(state: &AppState, t: &Transfer, status: &str, error: Option<String>) {
    let snapshot = {
        let mut v = t.view.lock().unwrap();
        if is_terminal(&v.status) {
            return;
        }
        v.status = status.into();
        v.error = error;
        v.finished_at = Some(now_ms());
        v.eta_ms = None;
        v.speed = if v.elapsed_ms > 0 {
            v.transferred as f64 * 1000.0 / v.elapsed_ms as f64
        } else {
            0.0
        };
        v.clone()
    };
    {
        let db = state.db.lock().unwrap();
        if let Err(e) = db::insert_history(&db, &snapshot) {
            eprintln!("[lanshare] history insert failed: {e}");
        }
    }
    state.mark_transfers_dirty();
    let _ = state.app.emit("history-updated", ());

    if snapshot.direction == "incoming" {
        if let Some((chat_id, msg_id)) = &t.chat {
            chat::on_incoming_finished(state, chat_id, msg_id, status, &snapshot.file_path);
        }
    }
    notify_finished(state, &snapshot, t.chat.is_some());
}

fn notify_finished(state: &AppState, v: &TransferView, in_chat: bool) {
    let who = if v.peer_nickname.is_empty() { v.peer_device_name.clone() } else { v.peer_nickname.clone() };
    let avatar = state.known_profile(&v.peer_id).and_then(|p| p.avatar);
    let (kind, title, body) = match (v.direction.as_str(), v.status.as_str()) {
        ("incoming", "completed") => ("file_received", "Файл получен", format!("{} от {who}", v.file_name)),
        ("outgoing", "completed") => ("file_sent", "Файл отправлен", format!("{} → {who}", v.file_name)),
        ("outgoing", "rejected") => ("file_rejected", "Файл отклонён", format!("{who} отказался от {}", v.file_name)),
        ("incoming", "rejected") if in_chat => return,
        (_, "failed") => (
            "transfer_failed",
            "Ошибка передачи",
            format!("{}: {}", v.file_name, v.error.clone().unwrap_or_default()),
        ),
        (_, "cancelled") if v.error.is_some() => ("transfer_cancelled", "Передача отменена", format!("{} — {who}", v.file_name)),
        _ => return,
    };
    notify::push(state, "transfers", kind, title, body, Some(v.id.clone()), avatar);
}

pub fn send_files(state: &Arc<AppState>, peer_id: &str, paths: Vec<String>) -> Result<Vec<String>> {
    send_files_ctx(state, peer_id, paths, None)
}

pub fn send_files_ctx(
    state: &Arc<AppState>,
    peer_id: &str,
    paths: Vec<String>,
    chat_ctx: Option<(String, String)>,
) -> Result<Vec<String>> {
    let (ip, _port, profile) = peer_info(state, peer_id).ok_or_else(|| anyhow!("Устройство не подключено"))?;
    let mut ids = Vec::new();
    for raw in paths {
        let path = PathBuf::from(&raw);
        let meta = std::fs::metadata(&path).map_err(|e| anyhow!("{raw}: {e}"))?;
        if !meta.is_file() {
            bail!("{raw}: можно отправлять только файлы");
        }
        let file_name = path
            .file_name()
            .map(|s| s.to_string_lossy().to_string())
            .unwrap_or_else(|| "file".into());
        let id = uuid::Uuid::new_v4().to_string();
        let view = TransferView {
            id: id.clone(),
            direction: "outgoing".into(),
            peer_id: peer_id.into(),
            peer_nickname: profile.nickname.clone(),
            peer_device_name: profile.device_name.clone(),
            peer_ip: ip.clone(),
            file_name: file_name.clone(),
            file_path: raw.clone(),
            size: meta.len(),
            transferred: 0,
            speed: 0.0,
            elapsed_ms: 0,
            eta_ms: None,
            status: "waiting".into(),
            error: None,
            created_at: now_ms(),
            finished_at: None,
            chat_id: chat_ctx.as_ref().map(|c| c.0.clone()),
            chat_msg_id: chat_ctx.as_ref().map(|c| c.1.clone()),
        };
        state
            .transfers
            .lock()
            .unwrap()
            .insert(id.clone(), Transfer::with_chat(view, Some(path), chat_ctx.clone()));
        state.send_to(
            peer_id,
            Msg::FileOffer {
                transfer_id: id.clone(),
                file_name,
                size: meta.len(),
                chat_id: chat_ctx.as_ref().map(|c| c.0.clone()),
                chat_msg_id: chat_ctx.as_ref().map(|c| c.1.clone()),
            },
        )?;
        ids.push(id);
    }
    state.mark_transfers_dirty();
    Ok(ids)
}

pub fn on_offer(
    state: &Arc<AppState>,
    peer_id: &str,
    transfer_id: String,
    file_name: String,
    size: u64,
    chat_ctx: Option<(String, String)>,
) {
    let Some((ip, _port, profile)) = peer_info(state, peer_id) else {
        return;
    };
    if state.get_transfer(&transfer_id).is_some() {
        return;
    }
    // A chat offer is only honoured for chats we belong to and messages we already hold.
    let chat_ctx = chat_ctx.filter(|(chat_id, msg_id)| chat::offer_is_valid(state, peer_id, chat_id, msg_id));
    let avatar = profile.avatar.clone();
    let who = profile.nickname.clone();
    let view = TransferView {
        id: transfer_id.clone(),
        direction: "incoming".into(),
        peer_id: peer_id.into(),
        peer_nickname: profile.nickname,
        peer_device_name: profile.device_name,
        peer_ip: ip,
        file_name: sanitize_file_name(&file_name),
        file_path: String::new(),
        size,
        transferred: 0,
        speed: 0.0,
        elapsed_ms: 0,
        eta_ms: None,
        status: "pending".into(),
        error: None,
        created_at: now_ms(),
        finished_at: None,
        chat_id: chat_ctx.as_ref().map(|c| c.0.clone()),
        chat_msg_id: chat_ctx.as_ref().map(|c| c.1.clone()),
    };
    let snapshot = view.clone();
    state
        .transfers
        .lock()
        .unwrap()
        .insert(transfer_id.clone(), Transfer::with_chat(view, None, chat_ctx.clone()));
    state.mark_transfers_dirty();

    if let Some((chat_id, msg_id)) = &chat_ctx {
        chat::on_incoming_offer(state, chat_id, msg_id);
    }

    if state.settings().auto_accept_files {
        let _ = respond_offer(state, &transfer_id, true);
    } else {
        // Chat files are accepted from the file card in the chat; plain offers open a dialog.
        if chat_ctx.is_none() {
            let _ = state.app.emit("transfer-offer", snapshot.clone());
        }
        notify::push(
            state,
            "transfers",
            "file_offer",
            "Входящий файл",
            format!("{who} хочет отправить {} ({})", snapshot.file_name, human_size(size)),
            Some(transfer_id.clone()),
            avatar,
        );
    }
}

/// Finds the pending incoming transfer for a chat file message, if any.
pub fn pending_for_chat_msg(state: &AppState, msg_id: &str) -> Option<String> {
    state
        .transfers
        .lock()
        .unwrap()
        .values()
        .find(|t| {
            t.chat.as_ref().is_some_and(|c| c.1 == msg_id) && {
                let v = t.view.lock().unwrap();
                v.direction == "incoming" && v.status == "pending"
            }
        })
        .map(|t| t.view.lock().unwrap().id.clone())
}

pub fn respond_offer(state: &AppState, transfer_id: &str, accept: bool) -> Result<()> {
    let t = state.get_transfer(transfer_id).ok_or_else(|| anyhow!("Передача не найдена"))?;
    let (peer_id, ok) = {
        let v = t.view.lock().unwrap();
        (v.peer_id.clone(), v.direction == "incoming" && v.status == "pending")
    };
    if !ok {
        bail!("Предложение уже обработано");
    }
    if accept {
        t.set_status("accepted");
    }
    if let Some((chat_id, msg_id)) = &t.chat {
        chat::on_offer_decision(state, chat_id, msg_id, accept);
    }
    let sent = state.send_to(
        &peer_id,
        Msg::FileOfferResponse {
            transfer_id: transfer_id.into(),
            accepted: accept,
        },
    );
    if !accept {
        finish(state, &t, "rejected", None);
    } else if let Err(e) = sent {
        finish(state, &t, "failed", Some(e.to_string()));
    }
    state.mark_transfers_dirty();
    Ok(())
}

pub fn on_offer_response(state: &Arc<AppState>, peer_id: &str, transfer_id: &str, accepted: bool) {
    let Some(t) = state.get_transfer(transfer_id) else {
        return;
    };
    let ok = {
        let v = t.view.lock().unwrap();
        v.direction == "outgoing" && v.peer_id == peer_id && v.status == "waiting"
    };
    if !ok {
        return;
    }
    if !accepted {
        finish(state, &t, "rejected", Some("Получатель отклонил файл".into()));
        return;
    }
    let Some((ip, port, _)) = peer_info(state, peer_id) else {
        finish(state, &t, "failed", Some("Соединение потеряно".into()));
        return;
    };
    t.set_status("active");
    state.mark_transfers_dirty();
    let st = state.clone();
    tauri::async_runtime::spawn(async move {
        let result = send_data(&st, &t, &ip, port).await;
        match result {
            Ok(()) => finish(&st, &t, "completed", None),
            Err(_) if t.cancel.load(Ordering::SeqCst) => finish(&st, &t, "cancelled", None),
            Err(e) => {
                finish(&st, &t, "failed", Some(e.to_string()));
                let id = t.snapshot().id;
                let _ = st.send_to(&t.snapshot().peer_id, Msg::TransferCancel { transfer_id: id });
            }
        }
    });
}

async fn send_data(state: &AppState, t: &Transfer, ip: &str, port: u16) -> Result<()> {
    let (id, size) = {
        let v = t.view.lock().unwrap();
        (v.id.clone(), v.size)
    };
    let path = t.source_path.clone().ok_or_else(|| anyhow!("Нет пути к файлу"))?;
    let mut file = tokio::fs::File::open(&path).await?;
    let mut stream = timeout(Duration::from_secs(10), TcpStream::connect((ip, port)))
        .await
        .map_err(|_| anyhow!("Таймаут подключения"))??;
    stream.set_nodelay(true).ok();

    write_msg(
        &mut stream,
        &Msg::FileStream {
            transfer_id: id,
            device_id: state.device_id.clone(),
        },
    )
    .await?;
    match timeout(Duration::from_secs(15), read_msg(&mut stream)).await?? {
        Msg::StreamReady { ok: true, .. } => {}
        Msg::StreamReady { reason, .. } => bail!(reason.unwrap_or_else(|| "Получатель отказал".into())),
        _ => bail!("Неожиданный ответ получателя"),
    }

    let mut meter = Meter::new();
    let mut buf = vec![0u8; CHUNK];
    let mut sent: u64 = 0;
    while sent < size {
        if t.cancel.load(Ordering::SeqCst) {
            bail!("Отменено");
        }
        let want = std::cmp::min(CHUNK as u64, size - sent) as usize;
        let n = file.read(&mut buf[..want]).await?;
        if n == 0 {
            bail!("Файл был изменён во время передачи");
        }
        timeout(IO_TIMEOUT, stream.write_all(&buf[..n]))
            .await
            .map_err(|_| anyhow!("Таймаут отправки"))??;
        sent += n as u64;
        meter.tick(state, t, sent, size, false);
    }
    stream.flush().await?;
    let ack = timeout(Duration::from_secs(120), stream.read_u8())
        .await
        .map_err(|_| anyhow!("Получатель не подтвердил приём"))??;
    if ack != 1 {
        bail!("Получатель не подтвердил приём");
    }
    meter.tick(state, t, sent, size, true);
    Ok(())
}

pub async fn receive_stream(
    state: Arc<AppState>,
    mut stream: TcpStream,
    transfer_id: String,
    device_id: String,
    ip: String,
) -> Result<()> {
    stream.set_nodelay(true).ok();
    let Some(t) = state.get_transfer(&transfer_id) else {
        reject_stream(&mut stream, "Неизвестная передача").await;
        return Ok(());
    };
    let (valid, size, file_name) = {
        let v = t.view.lock().unwrap();
        (
            v.direction == "incoming" && v.status == "accepted" && v.peer_id == device_id && v.peer_ip == ip,
            v.size,
            v.file_name.clone(),
        )
    };
    if !valid {
        reject_stream(&mut stream, "Передача не была принята").await;
        return Ok(());
    }

    let settings = state.settings();
    let dir = PathBuf::from(&settings.download_dir);
    if let Err(e) = tokio::fs::create_dir_all(&dir).await {
        let msg = format!("Не удалось создать папку загрузок: {e}");
        reject_stream(&mut stream, &msg).await;
        finish(&state, &t, "failed", Some(msg));
        return Ok(());
    }
    let final_path = state.reserve_path(&dir, &file_name, settings.overwrite_existing);
    let part_path = part_path_for(&final_path);
    {
        let mut v = t.view.lock().unwrap();
        v.file_path = final_path.to_string_lossy().to_string();
        v.status = "active".into();
    }
    state.mark_transfers_dirty();

    write_msg(&mut stream, &Msg::StreamReady { ok: true, reason: None }).await?;

    let result = receive_data(
        &state,
        &t,
        &mut stream,
        size,
        &part_path,
        &final_path,
        settings.overwrite_existing,
    )
    .await;
    state.release_path(&final_path);

    match result {
        Ok(()) => finish(&state, &t, "completed", None),
        Err(e) => {
            let _ = tokio::fs::remove_file(&part_path).await;
            if t.cancel.load(Ordering::SeqCst) {
                finish(&state, &t, "cancelled", None);
            } else {
                finish(&state, &t, "failed", Some(e.to_string()));
            }
        }
    }
    Ok(())
}

async fn reject_stream(stream: &mut TcpStream, reason: &str) {
    let _ = write_msg(
        stream,
        &Msg::StreamReady {
            ok: false,
            reason: Some(reason.into()),
        },
    )
    .await;
}

fn part_path_for(final_path: &Path) -> PathBuf {
    let name = final_path
        .file_name()
        .map(|s| s.to_string_lossy().to_string())
        .unwrap_or_else(|| "file".into());
    final_path.with_file_name(format!("{name}.lspart"))
}

async fn receive_data(
    state: &AppState,
    t: &Transfer,
    stream: &mut TcpStream,
    size: u64,
    part_path: &Path,
    final_path: &Path,
    overwrite: bool,
) -> Result<()> {
    let file = tokio::fs::File::create(part_path).await?;
    let mut writer = BufWriter::with_capacity(1024 * 1024, file);
    let mut buf = vec![0u8; CHUNK];
    let mut received: u64 = 0;
    let mut meter = Meter::new();

    while received < size {
        if t.cancel.load(Ordering::SeqCst) {
            bail!("Отменено");
        }
        let want = std::cmp::min(CHUNK as u64, size - received) as usize;
        let n = timeout(IO_TIMEOUT, stream.read(&mut buf[..want]))
            .await
            .map_err(|_| anyhow!("Таймаут получения данных"))??;
        if n == 0 {
            bail!("Соединение разорвано отправителем");
        }
        writer.write_all(&buf[..n]).await?;
        received += n as u64;
        meter.tick(state, t, received, size, false);
    }
    writer.flush().await?;
    let file = writer.into_inner();
    file.sync_all().await.ok();
    drop(file);

    if overwrite && tokio::fs::try_exists(final_path).await.unwrap_or(false) {
        tokio::fs::remove_file(final_path).await?;
    }
    tokio::fs::rename(part_path, final_path).await?;
    stream.write_u8(1).await?;
    stream.flush().await?;
    meter.tick(state, t, received, size, true);
    Ok(())
}

pub fn cancel(state: &AppState, transfer_id: &str) -> Result<()> {
    let t = state.get_transfer(transfer_id).ok_or_else(|| anyhow!("Передача не найдена"))?;
    let (status, direction, peer_id) = {
        let v = t.view.lock().unwrap();
        (v.status.clone(), v.direction.clone(), v.peer_id.clone())
    };
    if is_terminal(&status) {
        return Ok(());
    }
    if direction == "incoming" && status == "pending" {
        return respond_offer(state, transfer_id, false);
    }
    t.cancel.store(true, Ordering::SeqCst);
    let _ = state.send_to(
        &peer_id,
        Msg::TransferCancel {
            transfer_id: transfer_id.into(),
        },
    );
    finish(state, &t, "cancelled", None);
    Ok(())
}

pub fn on_remote_cancel(state: &AppState, peer_id: &str, transfer_id: &str) {
    let Some(t) = state.get_transfer(transfer_id) else {
        return;
    };
    if t.view.lock().unwrap().peer_id != peer_id {
        return;
    }
    t.cancel.store(true, Ordering::SeqCst);
    finish(state, &t, "cancelled", Some("Отменено другой стороной".into()));
}

/// Offers that never started cannot survive a lost control link; active streams keep going.
pub fn fail_pending_for_peer(state: &AppState, peer_id: &str) {
    let list: Vec<Arc<Transfer>> = state.transfers.lock().unwrap().values().cloned().collect();
    for t in list {
        let matches = {
            let v = t.view.lock().unwrap();
            v.peer_id == peer_id && matches!(v.status.as_str(), "pending" | "waiting" | "accepted")
        };
        if matches {
            t.cancel.store(true, Ordering::SeqCst);
            finish(state, &t, "failed", Some("Соединение потеряно".into()));
        }
    }
}

pub fn clear_finished(state: &AppState) {
    state
        .transfers
        .lock()
        .unwrap()
        .retain(|_, t| !is_terminal(&t.view.lock().unwrap().status));
    state.mark_transfers_dirty();
}
