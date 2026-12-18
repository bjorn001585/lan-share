//! Downloads persist across disconnects and reuse authenticated blocks.
use crate::models::TransferView;
use crate::protocol::Msg;
use crate::state::{is_terminal, AppState, Transfer};
use crate::util::{now_ms, sanitize_file_name};
use crate::vault::{self, Manifest};
use crate::{chat, db, notify};
use anyhow::{anyhow, bail, ensure, Result};
use std::{
    path::Path,
    sync::{atomic::Ordering, Arc},
};
use tauri::Emitter;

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
        let _ = db.execute("DELETE FROM downloads WHERE id=?1", [&snapshot.id]);
        if status == "cancelled" && snapshot.direction == "incoming" {
            let _=db.execute("INSERT OR IGNORE INTO paused_files SELECT id FROM vault_files WHERE id=?1 AND NOT EXISTS(SELECT 1 FROM downloads WHERE manifest=vault_files.manifest) AND EXISTS(SELECT 1 FROM vault_refs r LEFT JOIN vault_blocks b ON b.hash=r.hash WHERE r.id=vault_files.id AND b.hash IS NULL)",[t.manifest.id()]);
        }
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
    let who = if v.peer_nickname.is_empty() {
        v.peer_device_name.clone()
    } else {
        v.peer_nickname.clone()
    };
    let avatar = state.known_profile(&v.peer_id).and_then(|p| p.avatar);
    let (kind, title, body) = match (v.direction.as_str(), v.status.as_str()) {
        ("incoming", "completed") => ("file_received", "Файл получен", format!("{} от {who}", v.file_name)),
        ("outgoing", "completed") => ("file_sent", "Файл отправлен", format!("{} → {who}", v.file_name)),
        ("outgoing", "rejected") => (
            "file_rejected",
            "Файл отклонён",
            format!("{who} отказался от {}", v.file_name),
        ),
        ("incoming", "rejected") if in_chat => return,
        (_, "failed") => (
            "transfer_failed",
            "Ошибка передачи",
            format!("{}: {}", v.file_name, v.error.clone().unwrap_or_default()),
        ),
        (_, "cancelled") if v.error.is_some() => (
            "transfer_cancelled",
            "Передача отменена",
            format!("{} — {who}", v.file_name),
        ),
        _ => return,
    };
    notify::push(state, "transfers", kind, title, body, Some(v.id.clone()), avatar);
}

pub fn send_files(state: &Arc<AppState>, peer_id: &str, paths: Vec<String>) -> Result<Vec<String>> {
    let mut ids = Vec::new();
    for raw in paths {
        ensure!(state.is_connected(peer_id), "Нет подключения");
        let (name, m) = vault::import(state, Path::new(&raw))?;
        let id = uuid::Uuid::new_v4().to_string();
        let t = make(
            state,
            peer_id,
            id.clone(),
            name.clone(),
            m.clone(),
            None,
            "outgoing",
            "waiting",
        );
        t.view.lock().unwrap().file_path = raw;
        if let Err(e) = state.send_to(
            peer_id,
            Msg::FileOffer {
                transfer_id: id.clone(),
                file_name: name,
                manifest: m,
            },
        ) {
            finish(state, &t, "failed", Some(e.to_string()));
            return Err(e);
        }
        ids.push(id);
    }
    Ok(ids)
}
fn make(
    s: &AppState,
    peer: &str,
    id: String,
    name: String,
    m: Manifest,
    chat: Option<(String, String)>,
    direction: &str,
    status: &str,
) -> Arc<Transfer> {
    let p = s.known_profile(peer).unwrap_or_default();
    let v = TransferView {
        id: id.clone(),
        peer_id: peer.into(),
        peer_nickname: p.nickname,
        peer_device_name: p.device_name,
        peer_ip: s.peer_ip(peer),
        direction: direction.into(),
        file_name: sanitize_file_name(&name),
        file_path: String::new(),
        size: m.size,
        transferred: 0,
        speed: 0.,
        elapsed_ms: 0,
        eta_ms: None,
        status: status.into(),
        error: None,
        created_at: now_ms(),
        finished_at: None,
        chat_id: chat.as_ref().map(|x| x.0.clone()),
        chat_msg_id: chat.as_ref().map(|x| x.1.clone()),
    };
    let t = Arc::new(Transfer {
        view: std::sync::Mutex::new(v),
        cancel: false.into(),
        manifest: m,
        chat,
    });
    s.transfers.lock().unwrap().insert(id, t.clone());
    s.mark_transfers_dirty();
    t
}
pub fn on_offer(s: &Arc<AppState>, peer: &str, id: String, name: String, m: Manifest) {
    if !m.valid() || name.len() > 1024 || uuid::Uuid::parse_str(&id).is_err() || s.get_transfer(&id).is_some() {
        return;
    }
    let t = make(s, peer, id.clone(), name, m, None, "incoming", "pending");
    notify::push(
        s,
        "transfers",
        "file_offer",
        "Входящий файл",
        t.snapshot().file_name,
        Some(id.clone()),
        None,
    );
    if s.settings().auto_accept_files {
        let _ = respond_offer(s, &id, true);
    } else {
        let _ = s.app.emit("transfer-offer", t.snapshot());
    }
}
pub fn receive_chat(s: &Arc<AppState>, peer: &str, name: String, m: Manifest, chat: (String, String)) -> Result<()> {
    ensure!(m.valid(), "Неверный манифест");
    if s.transfers
        .lock()
        .unwrap()
        .values()
        .any(|t| t.chat.as_ref() == Some(&chat) && !is_terminal(&t.snapshot().status))
    {
        bail!("Уже загружается")
    }
    let id = uuid::Uuid::new_v4().to_string();
    make(s, peer, id.clone(), name, m, Some(chat), "incoming", "pending");
    respond_offer(s, &id, true)
}
pub fn respond_offer(s: &AppState, id: &str, accepted: bool) -> Result<()> {
    let t = s.get_transfer(id).ok_or_else(|| anyhow!("Нет передачи"))?;
    let v = t.snapshot();
    ensure!(v.direction == "incoming" && v.status == "pending", "Уже обработано");
    if accepted {
        let db = s.db.lock().unwrap();
        vault::register(&db, &v.file_name, &t.manifest, false)?;
        db.execute(
            "INSERT OR REPLACE INTO downloads VALUES(?1,?2,?3,?4,?5,?6)",
            rusqlite::params![
                id,
                v.peer_id,
                v.file_name,
                serde_json::to_string(&t.manifest)?,
                v.chat_id,
                v.chat_msg_id
            ],
        )?;
        t.set_status("active");
    }
    if let Some((c, msg)) = &t.chat {
        chat::on_offer_decision(s, c, msg, accepted)
    } else {
        let _ = s.send_to(
            &v.peer_id,
            Msg::FileOfferResponse {
                transfer_id: id.into(),
                accepted,
            },
        );
    }
    if !accepted {
        finish(s, &t, "rejected", None);
    }
    s.mark_transfers_dirty();
    Ok(())
}
pub fn restore(s: &AppState) -> Result<()> {
    let rows = {
        let db = s.db.lock().unwrap();
        let mut stmt = db.prepare("SELECT id,peer,name,manifest,chat,msg FROM downloads")?;
        let rows = stmt
            .query_map([], |r| {
                Ok((
                    r.get::<_, String>(0)?,
                    r.get::<_, String>(1)?,
                    r.get::<_, String>(2)?,
                    r.get::<_, String>(3)?,
                    r.get::<_, Option<String>>(4)?,
                    r.get::<_, Option<String>>(5)?,
                ))
            })?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        rows
    };
    for (id, p, n, m, c, msg) in rows {
        if let Some((chat, msg)) = c.as_ref().zip(msg.as_ref()) {
            chat::on_offer_decision(s, chat, msg, true)
        }
        make(
            s,
            &p,
            id,
            n,
            serde_json::from_str(&m)?,
            c.zip(msg),
            "incoming",
            "active",
        );
    }
    Ok(())
}
pub fn on_offer_response(s: &AppState, peer: &str, id: &str, accepted: bool) {
    if let Some(t) = s.get_transfer(id) {
        let v = t.snapshot();
        if v.direction != "outgoing" || v.peer_id != peer || v.status != "waiting" {
            return;
        }
        if accepted {
            t.set_status("active");
            s.mark_transfers_dirty()
        } else {
            finish(s, &t, "rejected", None)
        }
    }
}
pub fn progress(s: &AppState, t: &Transfer, done: u64) {
    let mut v = t.view.lock().unwrap();
    if v.status != "active" {
        return;
    }
    v.transferred = done.min(v.size);
    v.elapsed_ms = (now_ms() - v.created_at).max(1) as u64;
    v.speed = v.transferred as f64 * 1000. / v.elapsed_ms as f64;
    if v.speed > 0. {
        v.eta_ms = Some(((v.size - v.transferred) as f64 * 1000. / v.speed) as u64)
    }
    s.mark_transfers_dirty();
}
pub fn remote_progress(s: &AppState, peer: &str, id: &str, done: u64, complete: bool) {
    if let Some(t) = s.get_transfer(id) {
        let v = t.snapshot();
        if v.peer_id == peer && v.direction == "outgoing" && !is_terminal(&v.status) {
            t.set_status("active");
            progress(s, &t, done);
            if complete && done == v.size {
                finish(s, &t, "completed", None)
            }
        }
    }
}
pub fn update_downloads(s: &AppState, local: &std::collections::HashSet<String>) -> Result<()> {
    let ts: Vec<_> = s.transfers.lock().unwrap().values().cloned().collect();
    for t in ts {
        let v = t.snapshot();
        if v.direction != "incoming" || v.status != "active" {
            continue;
        }
        let done = t
            .manifest
            .blocks
            .iter()
            .enumerate()
            .filter(|(_, h)| local.contains(*h))
            .map(|(i, _)| t.manifest.len(i) as u64)
            .sum::<u64>();
        if done != v.transferred {
            progress(s, &t, done);
        }
        if done == v.size {
            match vault::export_checked(s, &v.file_name, &t.manifest, Some(&t.cancel)) {
                Ok(path) => {
                    t.view.lock().unwrap().file_path = path.display().to_string();
                    finish(s, &t, "completed", None);
                }
                Err(e) => {
                    finish(s, &t, "failed", Some(e.to_string()));
                    let _ = s.send_to(&v.peer_id, Msg::TransferCancel { transfer_id: v.id });
                    continue;
                }
            }
        }
        if t.chat.is_none() && (done != v.transferred || done == v.size) {
            let _ = s.send_to(
                &v.peer_id,
                Msg::FileProgress {
                    transfer_id: v.id,
                    done,
                    complete: done == v.size,
                },
            );
        }
    }
    Ok(())
}

pub fn cancel(state: &AppState, transfer_id: &str) -> Result<()> {
    let t = state
        .get_transfer(transfer_id)
        .ok_or_else(|| anyhow!("Передача не найдена"))?;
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

/// Accepted downloads survive a disconnect and can continue from other devices.
pub fn fail_pending_for_peer(state: &AppState, peer_id: &str) {
    let list: Vec<Arc<Transfer>> = state.transfers.lock().unwrap().values().cloned().collect();
    for t in list {
        let matches = {
            let v = t.view.lock().unwrap();
            v.peer_id == peer_id && (v.status == "pending" || v.direction == "outgoing" && !is_terminal(&v.status))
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
