//! SECS Simulator — Tauri backend.

mod catalog;
mod commands;
mod error;
mod flow;
mod persistence;
mod session;
mod sml_bridge;

use commands::app::{
    app_get_settings, app_get_state, app_load_notice, app_load_state, app_local_ipv4, app_save_state,
    app_set_settings,
};
use commands::catalog::{
    session_add_message_from_sml, session_export_smd, session_get_catalog, session_import_smd,
    session_new_blank_message, session_remove_message, session_save_smd, session_send_message,
    session_set_catalog, session_upsert_message,
};
use commands::flow::{
    flow_run, flow_stop, session_get_flows, session_running_flows, session_set_flows,
};
use commands::message::{
    session_clear_logs, session_export_logs, session_get_logs, session_save_logs, session_send_sml,
    sml_parse,
};
use commands::scenario::{
    scenario_export, scenario_export_path, scenario_get, scenario_import, scenario_import_path,
    scenario_save,
};
use commands::session::{
    session_close, session_close_all, session_create, session_create_from_template,
    session_create_loopback_pair, session_duplicate, session_get_config, session_get_vars,
    session_list, session_list_templates, session_open, session_open_all, session_remove,
    session_send_linktest, session_send_s9, session_send_separate, session_set_ar_delay,
    session_set_vars, session_update_config,
};
use session::new_shared;
use tauri::Manager;

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    tauri::Builder::default()
        .plugin(tauri_plugin_opener::init())
        .plugin(tauri_plugin_process::init())
        .plugin(tauri_plugin_updater::Builder::new().build())
        .manage(new_shared())
        .setup(|app| {
            let manager = app.state::<session::SharedSessionManager>();
            if let Ok(path) = persistence::state_file_path(app.handle()) {
                let (state, notice) = persistence::load_or_recover(&path);
                if let Ok(mut g) = manager.lock() {
                    g.load_notice = notice;
                    if state.settings.restore_sessions && !state.sessions.is_empty() {
                        let _ = g.restore_snapshot(state);
                    } else {
                        g.set_settings(state.settings);
                    }
                }
            }
            Ok(())
        })
        .invoke_handler(tauri::generate_handler![
            app_get_settings,
            app_set_settings,
            app_save_state,
            app_load_state,
            app_load_notice,
            app_get_state,
            app_local_ipv4,
            session_list,
            session_create,
            session_remove,
            session_duplicate,
            session_update_config,
            session_get_config,
            session_open,
            session_close,
            session_open_all,
            session_close_all,
            session_get_vars,
            session_set_vars,
            session_set_ar_delay,
            session_send_linktest,
            session_send_separate,
            session_send_s9,
            session_get_logs,
            session_clear_logs,
            session_export_logs,
            session_save_logs,
            session_list_templates,
            session_create_from_template,
            session_create_loopback_pair,
            session_get_catalog,
            session_set_catalog,
            session_upsert_message,
            session_remove_message,
            session_import_smd,
            session_export_smd,
            session_save_smd,
            session_add_message_from_sml,
            session_new_blank_message,
            session_send_message,
            session_get_flows,
            session_set_flows,
            flow_run,
            flow_stop,
            session_running_flows,
            scenario_export,
            scenario_save,
            scenario_import,
            scenario_export_path,
            scenario_import_path,
            scenario_get,
            sml_parse,
            session_send_sml,
        ])
        .run(tauri::generate_context!())
        .expect("error while running tauri application");
}
