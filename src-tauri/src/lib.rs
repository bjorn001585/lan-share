mod channel;
mod chat;
mod chat_db;
mod commands;
mod db;
mod discovery;
mod mailbox;
mod models;
mod network;
mod notify;
mod protocol;
mod recovery;
mod replica;
#[cfg(test)]
mod scenarios;
mod security;
mod state;
mod transfer;
mod util;
mod vault;

#[cfg(not(test))]
use std::sync::Arc;

#[cfg(not(test))]
use tauri::{Manager, RunEvent};

#[cfg_attr(mobile, tauri::mobile_entry_point)]
#[cfg(not(test))]
pub fn run() {
    let app = tauri::Builder::default()
        .plugin(tauri_plugin_dialog::init())
        .plugin(tauri_plugin_opener::init())
        .plugin(tauri_plugin_notification::init())
        .setup(|app| {
            let data_dir = app.path().app_data_dir()?;
            std::fs::create_dir_all(&data_dir)?;
            // The profile, its key registration and the migration must have one writer.
            let lock = std::fs::OpenOptions::new()
                .read(true)
                .write(true)
                .create(true)
                .truncate(false)
                .open(data_dir.join("profile.lock"))?;
            fs2::FileExt::try_lock_exclusive(&lock)
                .map_err(|_| std::io::Error::other("Профиль LAN Share уже открыт в другом процессе"))?;
            app.manage(lock);
            let state = Arc::new(state::AppState::new(
                app.handle().clone(),
                data_dir.join("lanshare.db"),
            )?);
            transfer::restore(&state)?;
            app.manage(state.clone());
            tauri::async_runtime::spawn(replica::run(state.clone()));
            notify::ensure_permission(app.handle());

            tauri::async_runtime::spawn(network::start(state.clone()));
            tauri::async_runtime::spawn(discovery::start(state.clone()));
            tauri::async_runtime::spawn(chat::run_anti_entropy(state.clone()));
            tauri::async_runtime::spawn(state::run_emitters(state));
            Ok(())
        })
        .invoke_handler(tauri::generate_handler![
            commands::vault_remove,
            commands::vault_resume,
            commands::vault_add,
            commands::vault_backup,
            commands::vault_recover,
            commands::vault_report,
            commands::vault_export,
            commands::clear_replicas,
            commands::get_local_info,
            commands::get_profile,
            commands::update_profile,
            commands::get_settings,
            commands::update_settings,
            commands::get_default_download_dir,
            commands::get_peers,
            commands::connect_peer,
            commands::disconnect_peer,
            commands::forget_peer,
            commands::get_connection_requests,
            commands::respond_connection,
            commands::send_files,
            commands::respond_offer,
            commands::cancel_transfer,
            commands::get_transfers,
            commands::clear_finished_transfers,
            commands::get_history,
            commands::delete_history,
            commands::clear_history,
            commands::open_path,
            commands::get_chats,
            commands::get_chat_detail,
            commands::get_chat_messages,
            commands::open_direct_chat,
            commands::create_group,
            commands::update_group,
            commands::add_group_members,
            commands::remove_group_member,
            commands::set_member_role,
            commands::leave_group,
            commands::delete_chat,
            commands::send_chat_text,
            commands::send_chat_image,
            commands::send_chat_files,
            commands::respond_chat_file,
            commands::request_chat_file,
            commands::mark_chat_read,
            commands::set_chat_muted,
            commands::set_active_chat,
            commands::get_notifications,
            commands::mark_notifications_read,
            commands::clear_notifications,
            commands::test_notification,
        ])
        .build(tauri::generate_context!())
        .expect("error while building LAN Share");

    app.run(|handle, event| {
        if let RunEvent::Exit = event {
            if let Some(state) = handle.try_state::<Arc<state::AppState>>() {
                discovery::send_bye(&state);
            }
        }
    });
}
