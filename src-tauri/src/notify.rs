//! In-app notification center (persisted in SQLite) plus native OS notifications.

use tauri::{Emitter, Manager};
use tauri_plugin_notification::NotificationExt;

use crate::chat_db;
use crate::models::NotificationView;
use crate::state::AppState;
use crate::util::now_ms;

pub fn window_focused(state: &AppState) -> bool {
    state
        .app
        .webview_windows()
        .values()
        .any(|w| w.is_focused().unwrap_or(false))
}

/// `category` is one of devices | connections | transfers | messages and maps to a settings toggle.
pub fn push(
    state: &AppState,
    category: &str,
    kind: &str,
    title: impl Into<String>,
    body: impl Into<String>,
    ref_id: Option<String>,
    avatar: Option<String>,
) {
    let s = state.settings();
    if !s.notifications_enabled {
        return;
    }
    let enabled = match category {
        "devices" => s.notify_devices,
        "connections" => s.notify_connections,
        "transfers" => s.notify_transfers,
        "messages" => s.notify_messages,
        _ => true,
    };
    if !enabled {
        return;
    }
    let n = NotificationView {
        id: uuid::Uuid::new_v4().to_string(),
        category: category.into(),
        kind: kind.into(),
        title: title.into(),
        body: body.into(),
        ref_id,
        avatar,
        created_at: now_ms(),
        read: false,
    };
    {
        let db = state.db.lock().unwrap();
        if let Err(e) = chat_db::insert_notification(&db, &n) {
            eprintln!("[lanshare] notification insert failed: {e}");
        }
    }
    let _ = state.app.emit("notification", n.clone());

    // Every event goes to the OS notification center (Windows Action Center, macOS Notification
    // Center, freedesktop on Linux) and is duplicated into the in-app list above.
    if s.os_notifications {
        if let Err(e) = state
            .app
            .notification()
            .builder()
            .title(if category == "messages" { "LAN Share" } else { &n.title })
            .body(if category == "messages" {
                "Новое событие в чате"
            } else {
                &n.body
            })
            .show()
        {
            eprintln!("[lanshare] system notification failed: {e}");
        }
    }
    if !window_focused(state) {
        for w in state.app.webview_windows().values() {
            let _ = w.request_user_attention(Some(tauri::UserAttentionType::Informational));
        }
    }
}

/// Asks the OS for notification permission (macOS prompts once; Windows/Linux grant immediately).
pub fn ensure_permission(app: &tauri::AppHandle) {
    use tauri::plugin::PermissionState;
    match app.notification().permission_state() {
        Ok(PermissionState::Granted) => {}
        _ => {
            let _ = app.notification().request_permission();
        }
    }
}

/// Sends a sample system notification so the user can check OS settings.
pub fn test(state: &AppState) -> anyhow::Result<()> {
    state
        .app
        .notification()
        .builder()
        .title("LAN Share")
        .body("Системные уведомления работают")
        .show()?;
    Ok(())
}
