use std::sync::atomic::Ordering;
use std::sync::Arc;

use tauri::{AppHandle, State};
use tauri_plugin_opener::OpenerExt;

use crate::models::{
    ChatDetail, ChatView, ConnectionRequestView, HistoryPage, LocalInfo, MessageView, NotificationList, PeerView,
    Profile, Settings, TransferView,
};
use crate::{chat, chat_db, db};
use crate::network;
use crate::protocol::Msg;
use crate::state::AppState;
use crate::transfer;
use crate::util::{hostname, local_ipv4s, os_name, APP_VERSION};

type Shared<'a> = State<'a, Arc<AppState>>;
type CmdResult<T> = Result<T, String>;

fn err<E: std::fmt::Display>(e: E) -> String {
    e.to_string()
}

#[tauri::command]
pub fn get_local_info(state: Shared<'_>) -> LocalInfo {
    let settings = state.settings();
    LocalInfo {
        device_id: state.device_id.clone(),
        hostname: hostname(),
        os: os_name(),
        ips: local_ipv4s().into_iter().map(|ip| ip.to_string()).collect(),
        tcp_port: state.tcp_port.load(Ordering::SeqCst),
        discovery_port: settings.discovery_port,
        app_version: APP_VERSION.into(),
        db_path: state.db_path.to_string_lossy().to_string(),
    }
}

#[tauri::command]
pub fn get_profile(state: Shared<'_>) -> Profile {
    state.profile()
}

#[tauri::command]
pub fn update_profile(state: Shared<'_>, profile: Profile) -> CmdResult<Profile> {
    let nickname = profile.nickname.trim().to_string();
    let device_name = profile.device_name.trim().to_string();
    if nickname.is_empty() || device_name.is_empty() {
        return Err("Ник и название устройства не могут быть пустыми".into());
    }
    if let Some(a) = &profile.avatar {
        if a.len() > 512 * 1024 {
            return Err("Аватар слишком большой".into());
        }
    }
    let updated = {
        let mut p = state.profile.write().unwrap();
        p.nickname = nickname.chars().take(48).collect();
        p.device_name = device_name.chars().take(64).collect();
        p.status_message = profile.status_message.trim().chars().take(120).collect();
        p.avatar = profile.avatar.filter(|a| !a.is_empty());
        p.clone()
    };
    db::save_profile(&state.db.lock().unwrap(), &updated).map_err(err)?;
    state.broadcast_to_connected(Msg::ProfileUpdate {
        profile: updated.clone(),
    });
    Ok(updated)
}

#[tauri::command]
pub fn get_settings(state: Shared<'_>) -> Settings {
    state.settings()
}

#[tauri::command]
pub fn update_settings(state: Shared<'_>, settings: Settings) -> CmdResult<Settings> {
    let mut s = settings;
    if s.download_dir.trim().is_empty() {
        s.download_dir = crate::util::default_download_dir();
    }
    if s.tcp_port == s.discovery_port {
        return Err("TCP и UDP порты должны отличаться".into());
    }
    s.broadcast_interval = s.broadcast_interval.clamp(1, 60);
    if !matches!(s.theme.as_str(), "light" | "dark" | "system") {
        s.theme = "light".into();
    }
    db::save_settings(&state.db.lock().unwrap(), &s).map_err(err)?;
    *state.settings.write().unwrap() = s.clone();
    Ok(s)
}

#[tauri::command]
pub fn get_default_download_dir() -> String {
    crate::util::default_download_dir()
}

#[tauri::command]
pub fn get_peers(state: Shared<'_>) -> Vec<PeerView> {
    state.peer_views()
}

#[tauri::command]
pub async fn connect_peer(state: Shared<'_>, device_id: String) -> CmdResult<()> {
    network::connect_to_peer(state.inner().clone(), device_id)
        .await
        .map_err(err)
}

#[tauri::command]
pub fn disconnect_peer(state: Shared<'_>, device_id: String) {
    network::disconnect_peer(&state, &device_id);
}

#[tauri::command]
pub fn forget_peer(state: Shared<'_>, device_id: String) -> CmdResult<()> {
    network::disconnect_peer(&state, &device_id);
    db::remove_trusted(&state.db.lock().unwrap(), &device_id).map_err(err)?;
    state.mark_peers_dirty();
    Ok(())
}

#[tauri::command]
pub fn get_connection_requests(state: Shared<'_>) -> Vec<ConnectionRequestView> {
    state.connection_request_views()
}

#[tauri::command]
pub fn respond_connection(state: Shared<'_>, device_id: String, accept: bool) -> CmdResult<()> {
    network::respond_connection(&state, &device_id, accept).map_err(err)
}

#[tauri::command]
pub fn send_files(state: Shared<'_>, device_id: String, paths: Vec<String>) -> CmdResult<Vec<String>> {
    transfer::send_files(state.inner(), &device_id, paths).map_err(err)
}

#[tauri::command]
pub fn respond_offer(state: Shared<'_>, transfer_id: String, accept: bool) -> CmdResult<()> {
    transfer::respond_offer(&state, &transfer_id, accept).map_err(err)
}

#[tauri::command]
pub fn cancel_transfer(state: Shared<'_>, transfer_id: String) -> CmdResult<()> {
    transfer::cancel(&state, &transfer_id).map_err(err)
}

#[tauri::command]
pub fn get_transfers(state: Shared<'_>) -> Vec<TransferView> {
    state.transfer_views()
}

#[tauri::command]
pub fn clear_finished_transfers(state: Shared<'_>) {
    transfer::clear_finished(&state);
}

#[tauri::command]
pub fn get_history(
    state: Shared<'_>,
    direction: Option<String>,
    status: Option<String>,
    search: Option<String>,
    limit: i64,
    offset: i64,
) -> CmdResult<HistoryPage> {
    db::query_history(&state.db.lock().unwrap(), direction, status, search, limit, offset).map_err(err)
}

#[tauri::command]
pub fn delete_history(state: Shared<'_>, id: String) -> CmdResult<()> {
    db::delete_history(&state.db.lock().unwrap(), &id).map_err(err)
}

#[tauri::command]
pub fn clear_history(state: Shared<'_>) -> CmdResult<()> {
    db::clear_history(&state.db.lock().unwrap()).map_err(err)
}

#[tauri::command]
pub fn open_path(app: AppHandle, path: String, reveal: bool) -> CmdResult<()> {
    if path.is_empty() {
        return Err("Путь не указан".into());
    }
    if reveal {
        app.opener().reveal_item_in_dir(&path).map_err(err)
    } else {
        app.opener().open_path(path, None::<&str>).map_err(err)
    }
}

// ---------- chats ----------

#[tauri::command]
pub fn get_chats(state: Shared<'_>) -> CmdResult<Vec<ChatView>> {
    chat::list_chats(&state).map_err(err)
}

#[tauri::command]
pub fn get_chat_detail(state: Shared<'_>, chat_id: String) -> CmdResult<ChatDetail> {
    chat::chat_detail(&state, &chat_id).map_err(err)
}

#[tauri::command]
pub fn get_chat_messages(
    state: Shared<'_>,
    chat_id: String,
    before: Option<i64>,
    limit: Option<i64>,
) -> CmdResult<Vec<MessageView>> {
    chat::messages(&state, &chat_id, before, limit.unwrap_or(100).clamp(1, 500)).map_err(err)
}

#[tauri::command]
pub fn open_direct_chat(state: Shared<'_>, device_id: String) -> CmdResult<String> {
    chat::open_direct(&state, &device_id).map_err(err)
}

#[tauri::command]
pub fn create_group(
    state: Shared<'_>,
    name: String,
    avatar: Option<String>,
    member_ids: Vec<String>,
) -> CmdResult<String> {
    chat::create_group(&state, name, avatar, member_ids).map_err(err)
}

#[tauri::command]
pub fn update_group(state: Shared<'_>, chat_id: String, name: String, avatar: Option<String>) -> CmdResult<()> {
    chat::update_group(&state, &chat_id, name, avatar).map_err(err)
}

#[tauri::command]
pub fn add_group_members(state: Shared<'_>, chat_id: String, member_ids: Vec<String>) -> CmdResult<()> {
    chat::add_members(&state, &chat_id, member_ids).map_err(err)
}

#[tauri::command]
pub fn remove_group_member(state: Shared<'_>, chat_id: String, device_id: String) -> CmdResult<()> {
    chat::remove_member(&state, &chat_id, &device_id).map_err(err)
}

#[tauri::command]
pub fn set_member_role(state: Shared<'_>, chat_id: String, device_id: String, role: String) -> CmdResult<()> {
    chat::set_role(&state, &chat_id, &device_id, &role).map_err(err)
}

#[tauri::command]
pub fn leave_group(state: Shared<'_>, chat_id: String) -> CmdResult<()> {
    chat::leave_group(&state, &chat_id).map_err(err)
}

#[tauri::command]
pub fn delete_chat(state: Shared<'_>, chat_id: String) -> CmdResult<()> {
    chat::delete_chat(&state, &chat_id).map_err(err)
}

#[tauri::command]
pub fn send_chat_text(state: Shared<'_>, chat_id: String, text: String) -> CmdResult<()> {
    chat::send_text(&state, &chat_id, text).map_err(err)
}

#[tauri::command]
pub fn send_chat_image(state: Shared<'_>, chat_id: String, data_url: String, caption: Option<String>) -> CmdResult<()> {
    chat::send_image(&state, &chat_id, data_url, caption.unwrap_or_default()).map_err(err)
}

#[tauri::command]
pub fn send_chat_files(state: Shared<'_>, chat_id: String, paths: Vec<String>) -> CmdResult<()> {
    chat::send_files(&state, &chat_id, paths).map_err(err)
}

/// Accept or decline a file shared in a chat. Accepting a file whose offer is no longer
/// pending asks the author (or any member holding it) to send it again.
#[tauri::command]
pub fn respond_chat_file(state: Shared<'_>, chat_id: String, msg_id: String, accept: bool) -> CmdResult<()> {
    match transfer::pending_for_chat_msg(&state, &msg_id) {
        Some(transfer_id) => transfer::respond_offer(&state, &transfer_id, accept).map_err(err),
        None if accept => chat::request_file(&state, &chat_id, &msg_id).map_err(err),
        None => {
            chat::on_offer_decision(&state, &chat_id, &msg_id, false);
            Ok(())
        }
    }
}

#[tauri::command]
pub fn request_chat_file(state: Shared<'_>, chat_id: String, msg_id: String) -> CmdResult<()> {
    chat::request_file(&state, &chat_id, &msg_id).map_err(err)
}

#[tauri::command]
pub fn mark_chat_read(state: Shared<'_>, chat_id: String) -> CmdResult<()> {
    chat::mark_read(&state, &chat_id).map_err(err)
}

#[tauri::command]
pub fn set_chat_muted(state: Shared<'_>, chat_id: String, muted: bool) -> CmdResult<()> {
    chat::set_muted(&state, &chat_id, muted).map_err(err)
}

#[tauri::command]
pub fn set_active_chat(state: Shared<'_>, chat_id: Option<String>) {
    *state.active_chat.lock().unwrap() = chat_id;
}

// ---------- notifications ----------

#[tauri::command]
pub fn get_notifications(state: Shared<'_>, limit: Option<i64>) -> CmdResult<NotificationList> {
    let db = state.db.lock().unwrap();
    Ok(NotificationList {
        items: chat_db::list_notifications(&db, limit.unwrap_or(100).clamp(1, 500)).map_err(err)?,
        unread: chat_db::unread_notifications(&db).map_err(err)?,
    })
}

#[tauri::command]
pub fn mark_notifications_read(state: Shared<'_>, ids: Option<Vec<String>>) -> CmdResult<()> {
    chat_db::mark_notifications_read(&state.db.lock().unwrap(), ids).map_err(err)?;
    Ok(())
}

#[tauri::command]
pub fn test_notification(state: Shared<'_>) -> CmdResult<()> {
    crate::notify::test(&state).map_err(err)
}

#[tauri::command]
pub fn clear_notifications(state: Shared<'_>) -> CmdResult<()> {
    chat_db::clear_notifications(&state.db.lock().unwrap()).map_err(err)?;
    Ok(())
}
