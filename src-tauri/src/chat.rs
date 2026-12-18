//! Decentralized chat.
//!
//! There is no central server: every device stores its own replica of each chat it
//! belongs to. Messages are identified by (chat, author, seq). Peers exchange compact
//! per-author "heads" when a control link comes up (and periodically afterwards) and
//! send each other only what the other side lacks. Group messages are relayed by every
//! member to its other connected members, so a message reaches members that are not
//! directly connected to the author. Group metadata (name, avatar, members, roles) is a
//! versioned record; each device independently validates permissions before accepting
//! a new version, so a regular member cannot promote themselves or remove others.

use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use std::sync::atomic::Ordering;
use std::sync::Arc;
use std::time::Duration;

use anyhow::{anyhow, bail, Result};
use tauri::Emitter;

use crate::chat_db as cdb;
use crate::models::{
    ChatDetail, ChatPreview, ChatView, MemberView, MessageView, Profile, ReceiptView, WireChatMeta, WireMember,
    WireMessage, WireReceipt,
};
use crate::notify;
use crate::protocol::Msg;
use crate::state::AppState;
use crate::transfer;
use crate::util::{human_size, now_ms, sanitize_file_name};

const MAX_TEXT: usize = 8000;
/// Inline media (images, GIF, short video/audio) travels inside the replicated log, so it must fit one frame.
const MAX_IMAGE: usize = 6 * 1024 * 1024;

/// Returns the message kind for an inline data URL: `image` for any image/* (GIF, WebP, AVIF, SVG...),
/// `media` for video/* and audio/*.
fn inline_media_kind(data_url: &str) -> Option<&'static str> {
    let mime = data_url.strip_prefix("data:")?.split([';', ',']).next()?;
    if mime.starts_with("image/") {
        Some("image")
    } else if mime.starts_with("video/") || mime.starts_with("audio/") {
        Some("media")
    } else {
        None
    }
}

fn inline_media_label(data_url: &str) -> &'static str {
    let mime = data_url
        .strip_prefix("data:")
        .and_then(|s| s.split([';', ',']).next())
        .unwrap_or("");
    match mime {
        "image/gif" => "GIF",
        m if m.starts_with("video/") => "Видео",
        m if m.starts_with("audio/") => "Аудио",
        _ => "Изображение",
    }
}
const MAX_AVATAR: usize = 600 * 1024;
const MAX_MEMBERS: usize = 256;
const BATCH_BYTES: usize = 3 * 1024 * 1024;
const ANTI_ENTROPY: Duration = Duration::from_secs(60);
const NOTIFY_WINDOW_MS: i64 = 10 * 60 * 1000;

// ---------- helpers ----------

pub fn dm_id(a: &str, b: &str) -> String {
    if a < b {
        format!("dm:{a}:{b}")
    } else {
        format!("dm:{b}:{a}")
    }
}

pub fn dm_peer(me: &str, chat_id: &str) -> Option<String> {
    let rest = chat_id.strip_prefix("dm:")?;
    let (a, b) = rest.split_once(':')?;
    if a == me {
        Some(b.to_string())
    } else if b == me {
        Some(a.to_string())
    } else {
        None
    }
}

fn member_key(state: &AppState, db: &rusqlite::Connection, chat: &str, author: &str) -> Option<String> {
    if author == state.device_id {
        return Some(state.identity.public.clone());
    }
    let pinned = crate::security::pin(db, author).ok().flatten().map(|p| p.1);
    if chat.starts_with("dm:") {
        return pinned;
    }
    let meta = cdb::get_meta(db, chat).ok().flatten()?;
    if role_of(&meta, author).is_none() {
        return None;
    }
    match (pinned, meta.keys.get(author)) {
        (Some(key), Some(expected)) if key != *expected => None,
        (Some(key), _) => Some(key),
        (_, other) => other.cloned(),
    }
}
fn sign_meta(state: &AppState, meta: &mut WireChatMeta) -> Result<()> {
    meta.keys
        .retain(|id, _| meta.members.iter().any(|m| &m.device_id == id));
    let db = state.db.lock().unwrap();
    for m in &meta.members {
        if m.device_id == state.device_id {
            meta.keys.insert(m.device_id.clone(), state.identity.public.clone());
        } else if let Some((_, key)) = crate::security::pin(&db, &m.device_id)? {
            anyhow::ensure!(
                meta.keys.get(&m.device_id).is_none_or(|old| old == &key),
                "Ключ участника изменился. Сначала удалите его из группы."
            );
            meta.keys.insert(m.device_id.clone(), key);
        }
    }
    anyhow::ensure!(
        meta.members.len() <= MAX_MEMBERS && serde_json::to_vec(meta)?.len() < 7 * 1024 * 1024,
        "Слишком большая группа. Уменьшите число участников или аватары."
    );
    meta.signature.clear();
    meta.signature = state.identity.sign(&canonical(meta)?)?;
    Ok(())
}
fn canonical(meta: &WireChatMeta) -> Result<Vec<u8>> {
    let mut value = meta.clone();
    value.signature.clear();
    value.members.sort_by(|a, b| a.device_id.cmp(&b.device_id));
    Ok(serde_json::to_vec(&value)?)
}
fn verify_meta(state: &AppState, from: &str, meta: &WireChatMeta, old: Option<&WireChatMeta>) -> Result<()> {
    let db = state.db.lock().unwrap();
    let key = if let Some(previous) = old {
        for (id, key) in &previous.keys {
            if role_of(meta, id).is_some() {
                anyhow::ensure!(meta.keys.get(id) == Some(key), "Ключ участника изменился");
            }
        }
        member_key(state, &db, &meta.id, &meta.updated_by)
    } else {
        anyhow::ensure!(
            from == meta.updated_by && matches!(role_of(meta, from), Some("owner" | "admin")),
            "Нет подписи пригласившего"
        );
        crate::security::pin(&db, from)?.map(|p| p.1)
    }
    .ok_or_else(|| anyhow!("Нет проверенного ключа"))?;
    for (id, k) in &meta.keys {
        if id == &state.device_id {
            anyhow::ensure!(*k == state.identity.public, "Ключ не совпадает");
        } else if let Some((_, p)) = crate::security::pin(&db, id)? {
            anyhow::ensure!(*k == p, "Ключ не совпадает");
        }
    }
    crate::security::verify(&key, &canonical(meta)?, &meta.signature)
}
fn role_of<'a>(meta: &'a WireChatMeta, id: &str) -> Option<&'a str> {
    meta.members.iter().find(|m| m.device_id == id).map(|m| m.role.as_str())
}

fn role_label(role: &str) -> &'static str {
    match role {
        "owner" => "Владелец",
        "admin" => "Администратор",
        _ => "Участник",
    }
}

fn member_ids(state: &AppState, chat_id: &str) -> Vec<String> {
    if let Some(peer) = dm_peer(&state.device_id, chat_id) {
        return vec![state.device_id.clone(), peer];
    }
    cdb::members(&state.db.lock().unwrap(), chat_id)
        .unwrap_or_default()
        .into_iter()
        .map(|m| m.device_id)
        .collect()
}

fn send_to_members(state: &AppState, ids: &[String], exclude: &[&str], msg: &Msg) {
    for id in ids {
        if *id == state.device_id || exclude.contains(&id.as_str()) {
            continue;
        }
        if state.is_connected(id) {
            let _ = state.send_to(id, msg.clone());
        }
    }
}

fn chunk_messages(messages: Vec<WireMessage>) -> Vec<Vec<WireMessage>> {
    let mut out = Vec::new();
    let mut cur = Vec::new();
    let mut bytes = 0usize;
    for m in messages {
        let size = serde_json::to_vec(&m).map_or(BATCH_BYTES, |data| data.len());
        if !cur.is_empty() && bytes + size > BATCH_BYTES {
            out.push(std::mem::take(&mut cur));
            bytes = 0;
        }
        bytes += size;
        cur.push(m);
    }
    if !cur.is_empty() {
        out.push(cur);
    }
    out
}

fn push_messages(state: &AppState, peers: &[String], exclude: &[&str], chat_id: &str, messages: Vec<WireMessage>) {
    for chunk in chunk_messages(messages) {
        send_to_members(
            state,
            peers,
            exclude,
            &Msg::ChatMessages {
                chat_id: chat_id.into(),
                messages: chunk,
            },
        );
    }
}

fn touch(state: &AppState, chat_id: &str) {
    state.chats_dirty.store(true, Ordering::SeqCst);
    let _ = state.app.emit("chat-messages-updated", chat_id.to_string());
}

fn member_from_profile(p: &Profile, role: &str, added_by: &str) -> WireMember {
    WireMember {
        device_id: p.device_id.clone(),
        nickname: p.nickname.clone(),
        device_name: p.device_name.clone(),
        os: p.os.clone(),
        avatar: p.avatar.clone(),
        role: role.into(),
        added_by: added_by.into(),
        added_at: now_ms(),
    }
}

fn preview_text(m: &WireMessage) -> String {
    match m.kind.as_str() {
        "image" | "media" => {
            let label = inline_media_label(m.image.as_deref().unwrap_or(""));
            if m.body.trim().is_empty() {
                label.into()
            } else {
                format!("{label}: {}", truncate(&m.body, 100))
            }
        }
        "file" => format!(
            "Файл: {} ({})",
            m.file_name.clone().unwrap_or_default(),
            human_size(m.file_size.unwrap_or(0))
        ),
        _ => truncate(&m.body, 140),
    }
}

fn truncate(s: &str, n: usize) -> String {
    let t: String = s.chars().take(n).collect();
    if s.chars().count() > n {
        format!("{t}…")
    } else {
        t
    }
}

fn sanitize_message(m: &mut WireMessage) -> bool {
    if uuid::Uuid::parse_str(&m.id).is_err()
        || uuid::Uuid::parse_str(&m.author_id).is_err()
        || !(1..i64::MAX / 2).contains(&m.seq)
        || !(1..i64::MAX / 2).contains(&m.lamport)
        || m.kind != "file" && m.manifest.is_some()
    {
        return false;
    }
    if !matches!(m.kind.as_str(), "text" | "image" | "media" | "file" | "system") {
        return false;
    }
    if m.body.len() > MAX_TEXT * 4 {
        return false;
    }
    if let Some(img) = &m.image {
        if img.len() > MAX_IMAGE + 1024 {
            return false;
        }
        match inline_media_kind(img) {
            Some(kind) if matches!(m.kind.as_str(), "image" | "media") && kind != m.kind => return false,
            Some(_) => {}
            None => return false,
        }
    }
    if matches!(m.kind.as_str(), "image" | "media") && m.image.is_none() {
        return false;
    }
    if m.kind == "file" {
        let Some(name) = &m.file_name else {
            return false;
        };
        m.file_name = Some(sanitize_file_name(name));
    }
    m.author_nickname = m.author_nickname.chars().take(48).collect();
    m.author_device_name = m.author_device_name.chars().take(64).collect();
    true
}

fn sanitize_meta(meta: &mut WireChatMeta) -> bool {
    if uuid::Uuid::parse_str(&meta.id).is_err()
        || !(1..i64::MAX / 2).contains(&meta.version)
        || meta.keys.len() > MAX_MEMBERS
        || meta.kind != "group"
    {
        return false;
    }
    if meta.members.is_empty() || meta.members.len() > MAX_MEMBERS {
        return false;
    }
    if meta.avatar.as_ref().is_some_and(|a| a.len() > MAX_AVATAR) {
        return false;
    }
    meta.name = meta.name.chars().take(64).collect();
    let mut seen = HashSet::new();
    for m in &mut meta.members {
        if !seen.insert(m.device_id.clone()) || !matches!(m.role.as_str(), "owner" | "admin" | "member") {
            return false;
        }
        if m.avatar.as_ref().is_some_and(|a| a.len() > MAX_AVATAR) {
            m.avatar = None;
        }
    }
    meta.members.iter().filter(|m| m.role == "owner").count() == 1
}

// ---------- permissions ----------

fn is_newer(new: &WireChatMeta, old: &WireChatMeta) -> bool {
    (new.version, new.updated_by.as_str()) > (old.version, old.updated_by.as_str())
}

/// Owner: anything (exactly one owner must remain).
/// Admin: rename/avatar, add plain members, remove plain members, leave.
/// Member: only leave (remove themselves).
pub fn validate_update(old: &WireChatMeta, new: &WireChatMeta) -> bool {
    if new.id != old.id || new.kind != old.kind || new.created_by != old.created_by {
        return false;
    }
    let actor = new.updated_by.as_str();
    let Some(actor_role) = role_of(old, actor) else {
        return false;
    };
    if new.members.iter().filter(|m| m.role == "owner").count() != 1 {
        return false;
    }
    if actor_role == "owner" {
        return true;
    }

    let old_map: HashMap<&str, &WireMember> = old.members.iter().map(|m| (m.device_id.as_str(), m)).collect();
    let new_map: HashMap<&str, &WireMember> = new.members.iter().map(|m| (m.device_id.as_str(), m)).collect();
    let meta_changed = new.name != old.name || new.avatar != old.avatar;

    if actor_role == "member" {
        if meta_changed || new_map.contains_key(actor) || new.members.len() + 1 != old.members.len() {
            return false;
        }
        return old
            .members
            .iter()
            .filter(|m| m.device_id != actor)
            .all(|m| new_map.get(m.device_id.as_str()).is_some_and(|n| n.role == m.role));
    }

    for (id, m) in &old_map {
        match new_map.get(id) {
            Some(n) if n.role != m.role => return false,
            Some(_) => {}
            None if *id == actor => {}
            None if m.role != "member" => return false,
            None => {}
        }
    }
    new_map
        .iter()
        .all(|(id, n)| old_map.contains_key(id) || n.role == "member")
}

// ---------- outgoing ----------

fn ensure_can_post(state: &AppState, chat_id: &str) -> Result<()> {
    if let Some(peer) = dm_peer(&state.device_id, chat_id) {
        if !state.is_trusted(&peer) {
            bail!("Сначала сверьте код устройства");
        }
        return Ok(());
    }
    let meta = cdb::get_meta(&state.db.lock().unwrap(), chat_id)?.ok_or_else(|| anyhow!("Чат не найден"))?;
    if role_of(&meta, &state.device_id).is_none() {
        bail!("Вы больше не участник этой группы");
    }
    Ok(())
}

#[allow(clippy::too_many_arguments)]
fn post(
    state: &Arc<AppState>,
    chat_id: &str,
    kind: &str,
    body: String,
    image: Option<String>,
    file: Option<(String, crate::vault::Manifest)>,
    local_path: Option<String>,
    file_state: &str,
) -> Result<WireMessage> {
    let me = state.profile();
    let offline = dm_peer(&me.device_id, chat_id).filter(|id| !state.is_connected(id));
    let msg = {
        let db = state.db.lock().unwrap();
        if dm_peer(&me.device_id, chat_id).is_some() {
            cdb::ensure_direct(&db, chat_id, &me.device_id, now_ms())?;
        }
        let seq = cdb::next_seq(&db, chat_id, &me.device_id)?;
        let (file_name, file_size, manifest) = match file {
            Some((n, m)) => (Some(n), Some(m.size), Some(m)),
            None => (None, None, None),
        };
        let mut msg = WireMessage {
            signature: String::new(),
            manifest,
            id: uuid::Uuid::new_v4().to_string(),
            chat_id: chat_id.into(),
            author_id: me.device_id.clone(),
            author_nickname: me.nickname.clone(),
            author_device_name: me.device_name.clone(),
            seq,
            lamport: state.tick_lamport(),
            kind: kind.into(),
            body,
            image,
            file_name,
            file_size,
            created_at: now_ms(),
        };
        msg.signature = state.identity.sign(&serde_json::to_vec(&msg)?)?;
        let tx = db.unchecked_transaction()?;
        anyhow::ensure!(
            cdb::insert_message(&tx, &msg, msg.created_at, local_path.as_deref(), file_state)?,
            "Повтор сообщения"
        );
        if let Some(peer) = offline {
            crate::mailbox::queue(&tx, &peer, &msg)?;
        }
        cdb::mark_read(&tx, chat_id, msg.created_at)?;
        tx.commit()?;
        msg
    };
    let ids = member_ids(state, chat_id);
    push_messages(state, &ids, &[], chat_id, vec![msg.clone()]);
    touch(state, chat_id);
    Ok(msg)
}

fn system(state: &Arc<AppState>, chat_id: &str, text: String) {
    let _ = post(state, chat_id, "system", text, None, None, None, "none");
}

pub fn send_text(state: &Arc<AppState>, chat_id: &str, text: String) -> Result<()> {
    let text = text.trim().to_string();
    if text.is_empty() {
        bail!("Пустое сообщение");
    }
    if text.chars().count() > MAX_TEXT {
        bail!("Сообщение слишком длинное (максимум {MAX_TEXT} символов)");
    }
    ensure_can_post(state, chat_id)?;
    post(state, chat_id, "text", text, None, None, None, "none")?;
    Ok(())
}

pub fn send_image(state: &Arc<AppState>, chat_id: &str, data_url: String, caption: String) -> Result<()> {
    let Some(kind) = inline_media_kind(&data_url) else {
        bail!("Неподдерживаемый формат: в чат можно встраивать изображения, GIF, видео и аудио");
    };
    if data_url.len() > MAX_IMAGE {
        bail!("Слишком большой файл для встраивания в чат (максимум ~4.5 МБ). Отправьте его как файл.");
    }
    ensure_can_post(state, chat_id)?;
    let caption: String = caption.trim().chars().take(MAX_TEXT).collect();
    post(state, chat_id, kind, caption, Some(data_url), None, None, "none")?;
    Ok(())
}

pub fn send_files(state: &Arc<AppState>, chat_id: &str, paths: Vec<String>) -> Result<()> {
    ensure_can_post(state, chat_id)?;
    for path in paths {
        let (name, m) = crate::vault::import(state, &PathBuf::from(&path))?;
        ensure_can_post(state, chat_id)?;
        post(
            state,
            chat_id,
            "file",
            String::new(),
            None,
            Some((name, m)),
            None,
            "sent",
        )?;
    }
    Ok(())
}
pub fn request_file(state: &Arc<AppState>, chat_id: &str, msg_id: &str) -> Result<()> {
    let stored = cdb::get_message(&state.db.lock().unwrap(), msg_id)?.ok_or_else(|| anyhow!("Сообщение не найдено"))?;
    let w = stored.wire;
    anyhow::ensure!(w.chat_id == chat_id && w.kind == "file", "Это не файл");
    let m = w
        .manifest
        .ok_or_else(|| anyhow!("Старое вложение. Попросите автора отправить файл заново."))?;
    transfer::receive_chat(
        state,
        &w.author_id,
        w.file_name.unwrap_or_default(),
        m,
        (chat_id.into(), msg_id.into()),
    )
}

fn set_my_receipt(state: &AppState, chat_id: &str, msg_id: &str, status: &str) {
    let mut r = WireReceipt {
        signature: String::new(),
        msg_id: msg_id.into(),
        chat_id: chat_id.into(),
        device_id: state.device_id.clone(),
        status: status.into(),
        ts: now_ms(),
    };
    let Ok(sig) = serde_json::to_vec(&r)
        .map_err(anyhow::Error::from)
        .and_then(|b| state.identity.sign(&b))
    else {
        return;
    };
    r.signature = sig;
    let _ = cdb::upsert_receipt(&state.db.lock().unwrap(), &r);
    let ids = member_ids(state, chat_id);
    send_to_members(
        state,
        &ids,
        &[],
        &Msg::ChatReceipts {
            chat_id: chat_id.into(),
            receipts: vec![r],
        },
    );
    touch(state, chat_id);
}

// ---------- hooks from the transfer engine ----------

pub fn on_offer_decision(state: &AppState, chat_id: &str, msg_id: &str, accepted: bool) {
    let status = if accepted { "accepted" } else { "rejected" };
    let _ = cdb::set_file_state(&state.db.lock().unwrap(), msg_id, status, None);
    set_my_receipt(state, chat_id, msg_id, status);
}

pub fn on_incoming_finished(state: &AppState, chat_id: &str, msg_id: &str, status: &str, path: &str) {
    match status {
        "completed" => {
            let _ = cdb::set_file_state(&state.db.lock().unwrap(), msg_id, "downloaded", Some(path));
            set_my_receipt(state, chat_id, msg_id, "downloaded");
        }
        "rejected" => {}
        _ => {
            let _ = cdb::set_file_state(&state.db.lock().unwrap(), msg_id, "failed", None);
            touch(state, chat_id);
        }
    }
}

// ---------- incoming protocol messages ----------

pub fn on_messages(state: &Arc<AppState>, from: &str, chat_id: String, messages: Vec<WireMessage>) {
    let me = state.device_id.clone();
    let is_dm = chat_id.starts_with("dm:");
    let (allowed, forward_to): (HashSet<String>, Vec<String>) = if is_dm {
        if dm_peer(&me, &chat_id).as_deref() != Some(from) {
            return;
        }
        ([me.clone(), from.to_string()].into_iter().collect(), Vec::new())
    } else {
        let Ok(Some(meta)) = cdb::get_meta(&state.db.lock().unwrap(), &chat_id) else {
            return;
        };
        let ids: Vec<String> = meta.members.iter().map(|m| m.device_id.clone()).collect();
        if !ids.contains(&me) || !ids.iter().any(|i| i == from) {
            return;
        }
        (ids.iter().cloned().collect(), ids)
    };

    let mut inserted = Vec::new();
    {
        let db = state.db.lock().unwrap();
        if is_dm {
            let _ = cdb::ensure_direct(&db, &chat_id, from, now_ms());
        }
        for mut m in messages {
            if m.chat_id != chat_id || !sanitize_message(&mut m) {
                continue;
            }
            if !allowed.contains(&m.author_id) {
                continue;
            }
            let Some(key) = member_key(state, &db, &chat_id, &m.author_id) else {
                continue;
            };
            let sig = std::mem::take(&mut m.signature);
            if crate::security::verify(&key, &serde_json::to_vec(&m).unwrap_or_default(), &sig).is_err() {
                continue;
            }
            m.signature = sig;
            if m.kind == "file"
                && !m
                    .manifest
                    .as_ref()
                    .is_some_and(|v| v.valid() && Some(v.size) == m.file_size)
            {
                continue;
            }
            state.observe_lamport(m.lamport);
            let file_state = if m.kind == "file" && m.author_id == me {
                "sent"
            } else {
                "none"
            };
            if let Ok(true) = cdb::insert_message(&db, &m, now_ms(), None, file_state) {
                inserted.push(m);
            }
        }
    }
    if inserted.is_empty() {
        return;
    }
    touch(state, &chat_id);
    if state.settings().auto_accept_files {
        for m in inserted.iter().filter(|m| m.kind == "file" && m.author_id != me) {
            let _ = request_file(state, &chat_id, &m.id);
        }
    }
    if !is_dm {
        push_messages(state, &forward_to, &[from], &chat_id, inserted.clone());
    }
    notify_new_messages(state, &chat_id, &inserted);
}

fn notify_new_messages(state: &AppState, chat_id: &str, msgs: &[WireMessage]) {
    let cutoff = now_ms() - NOTIFY_WINDOW_MS;
    let fresh: Vec<&WireMessage> = msgs
        .iter()
        .filter(|m| m.author_id != state.device_id && m.kind != "system" && m.created_at > cutoff)
        .collect();
    let Some(last) = fresh.last() else {
        return;
    };
    let row = cdb::chat_row(&state.db.lock().unwrap(), chat_id).ok().flatten();
    let Some(row) = row else {
        return;
    };
    if row.muted {
        return;
    }
    let viewing = state.active_chat.lock().unwrap().as_deref() == Some(chat_id) && notify::window_focused(state);
    if viewing {
        return;
    }
    let author = state.known_profile(&last.author_id);
    let title = if row.kind == "group" {
        row.name.clone()
    } else {
        author
            .as_ref()
            .map(|p| p.nickname.clone())
            .unwrap_or_else(|| last.author_nickname.clone())
    };
    let prefix = if row.kind == "group" {
        format!("{}: ", last.author_nickname)
    } else {
        String::new()
    };
    let body = if fresh.len() == 1 {
        format!("{prefix}{}", preview_text(last))
    } else {
        format!("{} новых сообщений · {prefix}{}", fresh.len(), preview_text(last))
    };
    let kind = if last.kind == "file" {
        "chat_file"
    } else {
        "chat_message"
    };
    notify::push(
        state,
        "messages",
        kind,
        title,
        body,
        Some(chat_id.into()),
        author.and_then(|p| p.avatar),
    );
}

pub fn on_meta(state: &Arc<AppState>, from: &str, mut meta: WireChatMeta) {
    if !sanitize_meta(&mut meta) {
        return;
    }
    let me = state.device_id.clone();
    let old = cdb::get_meta(&state.db.lock().unwrap(), &meta.id).ok().flatten();
    if verify_meta(state, from, &meta, old.as_ref()).is_err() {
        return;
    }
    match old {
        None => {
            if role_of(&meta, &me).is_none() || role_of(&meta, from).is_none() {
                return;
            }
            if cdb::save_meta(&state.db.lock().unwrap(), &meta, &me).is_err() {
                return;
            }
            touch(state, &meta.id);
            let inviter = meta
                .members
                .iter()
                .find(|m| m.device_id == meta.updated_by)
                .map(|m| m.nickname.clone())
                .unwrap_or_default();
            notify::push(
                state,
                "messages",
                "group_invite",
                "Новая группа",
                format!("{inviter} добавил(а) вас в группу «{}»", meta.name),
                Some(meta.id.clone()),
                meta.avatar.clone(),
            );
            request_sync(state, from, &meta.id);
        }
        Some(old) => {
            if !is_newer(&meta, &old) || !validate_update(&old, &meta) {
                return;
            }
            if cdb::save_meta(&state.db.lock().unwrap(), &meta, &me).is_err() {
                return;
            }
            touch(state, &meta.id);
            let was = role_of(&old, &me).map(String::from);
            let now = role_of(&meta, &me).map(String::from);
            if meta.updated_by != me {
                match (was, now) {
                    (Some(_), None) => notify::push(
                        state,
                        "messages",
                        "group_removed",
                        meta.name.clone(),
                        "Вас исключили из группы",
                        Some(meta.id.clone()),
                        meta.avatar.clone(),
                    ),
                    (None, Some(_)) => {
                        notify::push(
                            state,
                            "messages",
                            "group_invite",
                            "Новая группа",
                            format!("Вас снова добавили в группу «{}»", meta.name),
                            Some(meta.id.clone()),
                            meta.avatar.clone(),
                        );
                        request_sync(state, from, &meta.id);
                    }
                    (Some(a), Some(b)) if a != b => notify::push(
                        state,
                        "messages",
                        "group_role",
                        meta.name.clone(),
                        format!("Ваша роль изменена: {}", role_label(&b)),
                        Some(meta.id.clone()),
                        meta.avatar.clone(),
                    ),
                    _ => {}
                }
            }
            let mut union: Vec<String> = old.members.iter().map(|m| m.device_id.clone()).collect();
            for m in &meta.members {
                if !union.contains(&m.device_id) {
                    union.push(m.device_id.clone());
                }
            }
            send_to_members(state, &union, &[from], &Msg::ChatMeta { meta });
        }
    }
}

pub fn request_sync(state: &AppState, peer: &str, chat_id: &str) {
    let heads = cdb::heads(&state.db.lock().unwrap(), chat_id).unwrap_or_default();
    let _ = state.send_to(
        peer,
        Msg::ChatSyncRequest {
            chat_id: chat_id.into(),
            heads,
        },
    );
}

pub(crate) fn peer_may_read(state: &AppState, peer: &str, chat_id: &str) -> bool {
    if let Some(p) = dm_peer(&state.device_id, chat_id) {
        return p == peer;
    }
    match cdb::get_meta(&state.db.lock().unwrap(), chat_id) {
        Ok(Some(meta)) => role_of(&meta, peer).is_some() && role_of(&meta, &state.device_id).is_some(),
        _ => false,
    }
}

pub fn on_sync_request(state: &Arc<AppState>, from: &str, chat_id: String, heads: HashMap<String, i64>) {
    if !peer_may_read(state, from, &chat_id) {
        return;
    }
    if heads.len() > MAX_MEMBERS * 4 {
        return;
    }
    let ((msgs, more), receipts) = {
        let db = state.db.lock().unwrap();
        (
            cdb::messages_after(&db, &chat_id, &heads).unwrap_or_default(),
            cdb::receipts_for_chat(&db, &chat_id).unwrap_or_default(),
        )
    };
    let mut next = heads;
    if more {
        for m in &msgs {
            next.insert(m.author_id.clone(), m.seq);
        }
    }
    for chunk in chunk_messages(msgs) {
        let _ = state.send_to(
            from,
            Msg::ChatMessages {
                chat_id: chat_id.clone(),
                messages: chunk,
            },
        );
    }
    if more {
        let _ = state.send_to(from, Msg::SyncNext { chat_id, heads: next });
    } else {
        for page in receipts.chunks(512) {
            let _ = state.send_to(
                from,
                Msg::ChatReceipts {
                    chat_id: chat_id.clone(),
                    receipts: page.to_vec(),
                },
            );
        }
    }
}

pub fn on_receipts(state: &Arc<AppState>, from: &str, chat_id: String, receipts: Vec<WireReceipt>) {
    if !peer_may_read(state, from, &chat_id) {
        return;
    }
    let mut changed = Vec::new();
    {
        let db = state.db.lock().unwrap();
        for mut r in receipts {
            let Some(key) = member_key(state, &db, &chat_id, &r.device_id) else {
                continue;
            };
            let sig = std::mem::take(&mut r.signature);
            if crate::security::verify(&key, &serde_json::to_vec(&r).unwrap_or_default(), &sig).is_err() {
                continue;
            }
            r.signature = sig;
            if r.chat_id != chat_id || !matches!(r.status.as_str(), "accepted" | "rejected" | "downloaded" | "failed") {
                continue;
            }
            let belongs = matches!(cdb::get_message(&db, &r.msg_id), Ok(Some(m)) if m.wire.chat_id == chat_id);
            if belongs && cdb::upsert_receipt(&db, &r).unwrap_or(false) {
                changed.push(r);
            }
        }
    }
    if changed.is_empty() {
        return;
    }
    touch(state, &chat_id);
    if !chat_id.starts_with("dm:") {
        let ids = member_ids(state, &chat_id);
        send_to_members(
            state,
            &ids,
            &[from],
            &Msg::ChatReceipts {
                chat_id,
                receipts: changed,
            },
        );
    }
}

/// Called whenever a control link comes up: share group metadata and pull missing history.
pub fn on_peer_connected(state: &Arc<AppState>, peer: &str) {
    let me = state.device_id.clone();
    let removals = cdb::removals_for(&state.db.lock().unwrap(), peer).unwrap_or_default();
    for meta in removals {
        let _ = state.send_to(peer, Msg::ChatMeta { meta });
    }
    let (metas, dm_exists) = {
        let db = state.db.lock().unwrap();
        let ids = cdb::groups_with_member(&db, peer).unwrap_or_default();
        let metas: Vec<WireChatMeta> = ids
            .iter()
            .filter_map(|id| cdb::get_meta(&db, id).ok().flatten())
            .filter(|m| role_of(m, &me).is_some())
            .collect();
        let dm = cdb::chat_row(&db, &dm_id(&me, peer)).ok().flatten().is_some();
        (metas, dm)
    };
    for meta in metas {
        let id = meta.id.clone();
        let _ = state.send_to(peer, Msg::ChatMeta { meta });
        request_sync(state, peer, &id);
    }
    if dm_exists {
        let id = dm_id(&me, peer);
        let _ = state.send_to(peer, Msg::DirectReady { chat_id: id });
        request_sync(state, peer, &dm_id(&me, peer));
    }
    state.chats_dirty.store(true, Ordering::SeqCst);
}

/// Periodic anti-entropy so replicas converge even if a relay was missed.
pub async fn run_anti_entropy(state: Arc<AppState>) {
    loop {
        tokio::time::sleep(ANTI_ENTROPY).await;
        let peers: Vec<String> = state.conns.lock().unwrap().keys().cloned().collect();
        for p in peers {
            on_peer_connected(&state, &p);
        }
    }
}

// ---------- group management ----------

fn modify(
    state: &Arc<AppState>,
    chat_id: &str,
    f: impl FnOnce(&mut WireChatMeta) -> Result<()>,
) -> Result<WireChatMeta> {
    let old = cdb::get_meta(&state.db.lock().unwrap(), chat_id)?.ok_or_else(|| anyhow!("Группа не найдена"))?;
    let mut new = old.clone();
    f(&mut new)?;
    new.version = old.version + 1;
    new.updated_by = state.device_id.clone();
    new.updated_at = now_ms();
    if !validate_update(&old, &new) {
        bail!("Недостаточно прав для этого действия");
    }
    sign_meta(state, &mut new)?;
    cdb::save_meta(&state.db.lock().unwrap(), &new, &state.device_id)?;
    let mut union: Vec<String> = old.members.iter().map(|m| m.device_id.clone()).collect();
    for m in &new.members {
        if !union.contains(&m.device_id) {
            union.push(m.device_id.clone());
        }
    }
    send_to_members(state, &union, &[], &Msg::ChatMeta { meta: new.clone() });
    touch(state, chat_id);
    Ok(new)
}

fn check_avatar(avatar: &Option<String>) -> Result<()> {
    if avatar.as_ref().is_some_and(|a| a.len() > MAX_AVATAR) {
        bail!("Аватар группы слишком большой");
    }
    Ok(())
}

pub fn open_direct(state: &Arc<AppState>, device_id: &str) -> Result<String> {
    if !state.is_connected(device_id) {
        bail!("Сначала подключитесь к устройству");
    }
    let id = dm_id(&state.device_id, device_id);
    cdb::ensure_direct(&state.db.lock().unwrap(), &id, &state.device_id, now_ms())?;
    touch(state, &id);
    Ok(id)
}

pub fn create_group(
    state: &Arc<AppState>,
    name: String,
    avatar: Option<String>,
    member_ids: Vec<String>,
) -> Result<String> {
    let name: String = name.trim().chars().take(64).collect();
    if name.is_empty() {
        bail!("Укажите название группы");
    }
    check_avatar(&avatar)?;
    let me = state.profile();
    let mut members = vec![member_from_profile(&me, "owner", &me.device_id)];
    for id in member_ids {
        if id == me.device_id || members.iter().any(|m| m.device_id == id) {
            continue;
        }
        let p = state
            .known_profile(&id)
            .filter(|_| state.is_connected(&id))
            .ok_or_else(|| anyhow!("Устройство не подключено"))?;
        members.push(member_from_profile(&p, "member", &me.device_id));
    }
    let now = now_ms();
    let mut meta = WireChatMeta {
        keys: Default::default(),
        signature: String::new(),
        id: uuid::Uuid::new_v4().to_string(),
        kind: "group".into(),
        name: name.clone(),
        avatar: avatar.filter(|a| !a.is_empty()),
        created_by: me.device_id.clone(),
        created_at: now,
        version: 1,
        updated_by: me.device_id.clone(),
        updated_at: now,
        members,
    };
    sign_meta(state, &mut meta)?;
    cdb::save_meta(&state.db.lock().unwrap(), &meta, &me.device_id)?;
    let ids: Vec<String> = meta.members.iter().map(|m| m.device_id.clone()).collect();
    let id = meta.id.clone();
    send_to_members(state, &ids, &[], &Msg::ChatMeta { meta });
    system(state, &id, format!("{} создал(а) группу «{name}»", me.nickname));
    Ok(id)
}

pub fn update_group(state: &Arc<AppState>, chat_id: &str, name: String, avatar: Option<String>) -> Result<()> {
    let name: String = name.trim().chars().take(64).collect();
    if name.is_empty() {
        bail!("Укажите название группы");
    }
    check_avatar(&avatar)?;
    let old_name = cdb::get_meta(&state.db.lock().unwrap(), chat_id)?
        .map(|m| m.name)
        .unwrap_or_default();
    modify(state, chat_id, |m| {
        m.name = name.clone();
        m.avatar = avatar.filter(|a| !a.is_empty());
        Ok(())
    })?;
    if old_name != name {
        let me = state.profile();
        system(
            state,
            chat_id,
            format!("{} переименовал(а) группу в «{name}»", me.nickname),
        );
    }
    Ok(())
}

pub fn add_members(state: &Arc<AppState>, chat_id: &str, ids: Vec<String>) -> Result<()> {
    let me = state.profile();
    let mut added = Vec::new();
    modify(state, chat_id, |m| {
        for id in &ids {
            if m.members.iter().any(|x| &x.device_id == id) {
                continue;
            }
            let p = state
                .known_profile(id)
                .ok_or_else(|| anyhow!("Неизвестное устройство"))?;
            added.push(p.nickname.clone());
            m.members.push(member_from_profile(&p, "member", &me.device_id));
        }
        if m.members.len() > MAX_MEMBERS {
            bail!("Слишком много участников");
        }
        Ok(())
    })?;
    if !added.is_empty() {
        system(
            state,
            chat_id,
            format!("{} добавил(а): {}", me.nickname, added.join(", ")),
        );
    }
    Ok(())
}

pub fn remove_member(state: &Arc<AppState>, chat_id: &str, device_id: &str) -> Result<()> {
    if device_id == state.device_id {
        return leave_group(state, chat_id);
    }
    let me = state.profile();
    let mut removed = String::new();
    modify(state, chat_id, |m| {
        let pos = m
            .members
            .iter()
            .position(|x| x.device_id == device_id)
            .ok_or_else(|| anyhow!("Участник не найден"))?;
        removed = m.members.remove(pos).nickname;
        Ok(())
    })?;
    system(state, chat_id, format!("{} исключил(а) {removed}", me.nickname));
    Ok(())
}

pub fn set_role(state: &Arc<AppState>, chat_id: &str, device_id: &str, role: &str) -> Result<()> {
    if !matches!(role, "owner" | "admin" | "member") {
        bail!("Неизвестная роль");
    }
    let me = state.profile();
    let mut target = String::new();
    modify(state, chat_id, |m| {
        if role == "owner" {
            for x in m.members.iter_mut().filter(|x| x.role == "owner") {
                x.role = "admin".into();
            }
        }
        let x = m
            .members
            .iter_mut()
            .find(|x| x.device_id == device_id)
            .ok_or_else(|| anyhow!("Участник не найден"))?;
        if x.role == "owner" && role != "owner" {
            bail!("Сначала передайте права владельца другому участнику");
        }
        x.role = role.into();
        target = x.nickname.clone();
        Ok(())
    })?;
    system(
        state,
        chat_id,
        format!(
            "{} назначил(а) {target}: {}",
            me.nickname,
            role_label(role).to_lowercase()
        ),
    );
    Ok(())
}

pub fn leave_group(state: &Arc<AppState>, chat_id: &str) -> Result<()> {
    let me = state.profile();
    let meta = cdb::get_meta(&state.db.lock().unwrap(), chat_id)?.ok_or_else(|| anyhow!("Группа не найдена"))?;
    if role_of(&meta, &me.device_id).is_none() {
        return Ok(());
    }
    system(state, chat_id, format!("{} покинул(а) группу", me.nickname));
    modify(state, chat_id, |m| {
        let was_owner = role_of(m, &me.device_id) == Some("owner");
        m.members.retain(|x| x.device_id != me.device_id);
        if m.members.is_empty() {
            bail!("Вы последний участник — удалите группу вместо выхода");
        }
        if was_owner {
            let idx = m.members.iter().position(|x| x.role == "admin").unwrap_or(0);
            m.members[idx].role = "owner".into();
        }
        Ok(())
    })?;
    Ok(())
}

pub fn delete_chat(state: &Arc<AppState>, chat_id: &str) -> Result<()> {
    if !chat_id.starts_with("dm:") {
        let still_member = cdb::get_meta(&state.db.lock().unwrap(), chat_id)?
            .map(|m| role_of(&m, &state.device_id).is_some() && m.members.len() > 1)
            .unwrap_or(false);
        if still_member {
            leave_group(state, chat_id)?;
        }
    }
    cdb::delete_chat(&state.db.lock().unwrap(), chat_id)?;
    touch(state, chat_id);
    Ok(())
}

pub fn mark_read(state: &AppState, chat_id: &str) -> Result<()> {
    cdb::mark_read(&state.db.lock().unwrap(), chat_id, now_ms())?;
    state.chats_dirty.store(true, Ordering::SeqCst);
    Ok(())
}

pub fn set_muted(state: &AppState, chat_id: &str, muted: bool) -> Result<()> {
    cdb::set_muted(&state.db.lock().unwrap(), chat_id, muted)?;
    state.chats_dirty.store(true, Ordering::SeqCst);
    Ok(())
}

// ---------- views ----------

fn build_view(
    state: &AppState,
    row: cdb::ChatRow,
    members: Vec<WireMember>,
    unread: i64,
    last: Option<WireMessage>,
) -> ChatView {
    let me = &state.device_id;
    let last_message = last.map(|m| ChatPreview {
        author_nickname: m.author_nickname.clone(),
        kind: m.kind.clone(),
        text: preview_text(&m),
        created_at: m.created_at,
        mine: &m.author_id == me,
    });
    if row.kind == "direct" {
        let peer = dm_peer(me, &row.id).unwrap_or_default();
        let profile = state.known_profile(&peer);
        let status = state.peer_status(&peer);
        return ChatView {
            id: row.id,
            kind: "direct".into(),
            name: profile
                .as_ref()
                .map(|p| p.nickname.clone())
                .filter(|n| !n.is_empty())
                .unwrap_or_else(|| "Неизвестное устройство".into()),
            avatar: profile.and_then(|p| p.avatar),
            can_post: state.is_trusted(&peer),
            peer_id: Some(peer),
            peer_status: status,
            member_count: 2,
            online_count: 0,
            my_role: "member".into(),
            left: false,
            muted: row.muted,
            unread,
            last_message,
            last_activity: row.last_activity,
        };
    }
    let my_role = members
        .iter()
        .find(|m| &m.device_id == me)
        .map(|m| m.role.clone())
        .unwrap_or_default();
    let online_count = members
        .iter()
        .filter(|m| &m.device_id != me && state.is_connected(&m.device_id))
        .count();
    ChatView {
        id: row.id,
        kind: "group".into(),
        name: row.name,
        avatar: row.avatar,
        peer_id: None,
        peer_status: String::new(),
        member_count: members.len(),
        online_count,
        can_post: !my_role.is_empty(),
        my_role,
        left: row.left,
        muted: row.muted,
        unread,
        last_message,
        last_activity: row.last_activity,
    }
}

pub fn list_chats(state: &AppState) -> Result<Vec<ChatView>> {
    let me = state.device_id.clone();
    let rows = {
        let db = state.db.lock().unwrap();
        let mut out = Vec::new();
        for row in cdb::list_chat_rows(&db)? {
            let members = if row.kind == "group" {
                cdb::members(&db, &row.id)?
            } else {
                Vec::new()
            };
            let unread = cdb::unread_count(&db, &row.id, row.last_read_at, &me)?;
            let last = cdb::last_message(&db, &row.id)?;
            out.push((row, members, unread, last));
        }
        out
    };
    Ok(rows
        .into_iter()
        .map(|(r, m, u, l)| build_view(state, r, m, u, l))
        .collect())
}

fn member_view(state: &AppState, m: &WireMember) -> MemberView {
    let is_me = m.device_id == state.device_id;
    let live = if is_me {
        Some(state.profile())
    } else {
        state.known_profile(&m.device_id)
    };
    let live = live.filter(|p| !p.nickname.is_empty());
    MemberView {
        device_id: m.device_id.clone(),
        nickname: live
            .as_ref()
            .map(|p| p.nickname.clone())
            .unwrap_or_else(|| m.nickname.clone()),
        device_name: live
            .as_ref()
            .map(|p| p.device_name.clone())
            .unwrap_or_else(|| m.device_name.clone()),
        os: live
            .as_ref()
            .map(|p| p.os.clone())
            .filter(|o| !o.is_empty())
            .unwrap_or_else(|| m.os.clone()),
        avatar: live.and_then(|p| p.avatar).or_else(|| m.avatar.clone()),
        role: m.role.clone(),
        status: if is_me {
            "self".into()
        } else {
            state.peer_status(&m.device_id)
        },
        ip: if is_me {
            String::new()
        } else {
            state.peer_ip(&m.device_id)
        },
        is_me,
    }
}

pub fn chat_detail(state: &AppState, chat_id: &str) -> Result<ChatDetail> {
    let me = state.device_id.clone();
    let (row, members, unread, last) = {
        let db = state.db.lock().unwrap();
        let row = cdb::chat_row(&db, chat_id)?.ok_or_else(|| anyhow!("Чат не найден"))?;
        let members = if row.kind == "group" {
            cdb::members(&db, chat_id)?
        } else {
            Vec::new()
        };
        let unread = cdb::unread_count(&db, chat_id, row.last_read_at, &me)?;
        let last = cdb::last_message(&db, chat_id)?;
        (row, members, unread, last)
    };
    let created_by = row.created_by.clone();
    let created_at = row.created_at;
    let member_views: Vec<MemberView> = if row.kind == "direct" {
        let my = state.profile();
        let mut list = vec![member_view(state, &member_from_profile(&my, "member", ""))];
        if let Some(peer) = dm_peer(&me, chat_id) {
            let p = state.known_profile(&peer).unwrap_or(Profile {
                device_id: peer.clone(),
                nickname: "Неизвестное устройство".into(),
                ..Default::default()
            });
            list.push(member_view(state, &member_from_profile(&p, "member", "")));
        }
        list
    } else {
        members.iter().map(|m| member_view(state, m)).collect()
    };
    let chat = build_view(state, row, members, unread, last);
    Ok(ChatDetail {
        can_manage: matches!(chat.my_role.as_str(), "owner" | "admin") && chat.kind == "group",
        is_owner: chat.my_role == "owner",
        chat,
        members: member_views,
        created_by,
        created_at,
    })
}

pub fn messages(state: &AppState, chat_id: &str, before: Option<i64>, limit: i64) -> Result<Vec<MessageView>> {
    let (stored, receipts, members) = {
        let db = state.db.lock().unwrap();
        (
            cdb::list_messages(&db, chat_id, before, limit)?,
            cdb::receipts_for_chat(&db, chat_id)?,
            cdb::members(&db, chat_id)?,
        )
    };
    let me = state.profile();
    let mut people: HashMap<String, (String, Option<String>)> = HashMap::new();
    people.insert(me.device_id.clone(), (me.nickname.clone(), me.avatar.clone()));
    for m in &members {
        people.insert(m.device_id.clone(), (m.nickname.clone(), m.avatar.clone()));
    }
    let mut resolve = |id: &str, fallback: &str| -> (String, Option<String>) {
        if id != me.device_id {
            if let Some(p) = state.known_profile(id).filter(|p| !p.nickname.is_empty()) {
                let entry = (p.nickname, p.avatar);
                people.insert(id.to_string(), entry.clone());
                return entry;
            }
        }
        people.get(id).cloned().unwrap_or_else(|| (fallback.to_string(), None))
    };

    let mut by_msg: HashMap<String, Vec<WireReceipt>> = HashMap::new();
    for r in receipts {
        by_msg.entry(r.msg_id.clone()).or_default().push(r);
    }

    let mut cache: HashMap<String, (String, Option<String>)> = HashMap::new();
    let mut out = Vec::with_capacity(stored.len());
    for s in stored {
        let w = s.wire;
        let (nick, avatar) = match cache.get(&w.author_id) {
            Some(v) => v.clone(),
            None => {
                let v = resolve(&w.author_id, &w.author_nickname);
                cache.insert(w.author_id.clone(), v.clone());
                v
            }
        };
        let receipts = by_msg
            .remove(&w.id)
            .unwrap_or_default()
            .into_iter()
            .map(|r| {
                let nickname = match cache.get(&r.device_id) {
                    Some(v) => v.0.clone(),
                    None => {
                        let v = resolve(&r.device_id, "Участник");
                        cache.insert(r.device_id.clone(), v.clone());
                        v.0
                    }
                };
                ReceiptView {
                    device_id: r.device_id,
                    nickname,
                    status: r.status,
                    ts: r.ts,
                }
            })
            .collect();
        out.push(MessageView {
            mine: w.author_id == me.device_id,
            id: w.id,
            chat_id: w.chat_id,
            author_id: w.author_id,
            author_nickname: nick,
            author_device_name: w.author_device_name,
            author_avatar: avatar,
            kind: w.kind,
            body: w.body,
            image: w.image,
            file_name: w.file_name,
            file_size: w.file_size,
            created_at: w.created_at,
            lamport: w.lamport,
            file_state: s.file_state,
            local_path: s.local_path,
            receipts,
        });
    }
    Ok(out)
}
