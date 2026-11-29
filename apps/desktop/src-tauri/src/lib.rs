mod commands;
mod keychain;
mod sessions;
mod sftp_hub;
mod state;
mod tunnels;

use tauri::Manager;

pub fn run() {
    tauri::Builder::default()
        .plugin(tauri_plugin_dialog::init())
        .setup(|app| {
            let data_dir = app.path().app_data_dir()?;
            std::fs::create_dir_all(&data_dir)?;
            let db_path = data_dir.join("lintas.db");

            let db = tauri::async_runtime::block_on(lintas_store::Database::open(&db_path))
                .map_err(|error| format!("tidak bisa membuka {}: {error}", db_path.display()))?;

            app.manage(state::AppState::new(db, data_dir));
            app.manage(std::sync::Arc::new(sessions::Sessions::new()));
            app.manage(std::sync::Arc::new(tunnels::Tunnels::new()));
            app.manage(std::sync::Arc::new(sftp_hub::SftpHub::new()));
            Ok(())
        })
        .invoke_handler(tauri::generate_handler![
            commands::vault_status,
            commands::vault_create,
            commands::vault_unlock,
            commands::vault_lock,
            commands::groups_list,
            commands::group_create,
            commands::hosts_list,
            commands::host_upsert,
            commands::host_delete,
            commands::keys_list,
            commands::key_generate,
            commands::key_import,
            commands::key_delete,
            commands::shells_list,
            commands::session_open_local,
            commands::session_open_ssh,
            commands::session_write,
            commands::session_resize,
            commands::session_close,
            commands::session_ack,
            commands::hostkey_trust,
            commands::sftp_list,
            commands::sftp_stat,
            commands::sftp_mkdir,
            commands::sftp_rename,
            commands::sftp_remove,
            commands::sftp_download,
            commands::sftp_upload,
            commands::tunnel_start,
            commands::tunnel_stop,
            commands::tunnel_list,
        ])
        .run(tauri::generate_context!())
        .expect("gagal menjalankan Lintas");
}
