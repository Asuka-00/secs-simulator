//! App-level commands (settings, version, persist).

use tauri::AppHandle;

use crate::error::AppResult;
use crate::persistence::{
    load_app_state, save_app_state, AppPersistState, AppSettings, LoadNotice,
};
use crate::session::SharedSessionManager;

fn lock_err(e: impl ToString) -> crate::error::AppError {
    crate::error::AppError::Message(e.to_string())
}

/// Write the in-memory state, unless that would overwrite a file we could not read.
fn save(app: &AppHandle, manager: &SharedSessionManager) -> AppResult<()> {
    let state = {
        let guard = manager.lock().map_err(lock_err)?;
        if let Some(n) = guard.load_notice.as_ref().filter(|n| n.kind == "blocked") {
            return Err(lock_err(format!("saving is off, {} could not be read", n.path)));
        }
        guard.snapshot()
    };
    save_app_state(app, &state)
}

#[tauri::command]
pub fn app_load_notice(
    manager: tauri::State<'_, SharedSessionManager>,
) -> AppResult<Option<LoadNotice>> {
    Ok(manager.lock().map_err(lock_err)?.load_notice.clone())
}

#[tauri::command]
pub fn app_get_settings(
    manager: tauri::State<'_, SharedSessionManager>,
) -> AppResult<AppSettings> {
    let guard = manager.lock().map_err(lock_err)?;
    Ok(guard.settings().clone())
}

#[tauri::command]
pub fn app_set_settings(
    app: AppHandle,
    manager: tauri::State<'_, SharedSessionManager>,
    settings: AppSettings,
) -> AppResult<()> {
    {
        let mut guard = manager.lock().map_err(lock_err)?;
        guard.set_settings(settings);
    }
    // Persist immediately.
    save(&app, &manager)
}

/// Save full app state (settings + sessions) to app_data_dir.
#[tauri::command]
pub fn app_save_state(
    app: AppHandle,
    manager: tauri::State<'_, SharedSessionManager>,
) -> AppResult<()> {
    save(&app, &manager)
}

/// Load app state from disk into memory (requires no open sessions).
#[tauri::command]
pub fn app_load_state(
    app: AppHandle,
    manager: tauri::State<'_, SharedSessionManager>,
) -> AppResult<AppPersistState> {
    let state = load_app_state(&app)?;
    {
        let mut guard = manager.lock().map_err(lock_err)?;
        if state.settings.restore_sessions {
            guard.restore_snapshot(state.clone())?;
        } else {
            guard.set_settings(state.settings.clone());
        }
    }
    Ok(state)
}

/// Return current in-memory snapshot (debug / UI).
#[tauri::command]
pub fn app_get_state(
    manager: tauri::State<'_, SharedSessionManager>,
) -> AppResult<AppPersistState> {
    let guard = manager.lock().map_err(lock_err)?;
    Ok(guard.snapshot())
}

/// Default-route IPv4 for cross-device Active/Passive hints (empty if unknown).
#[tauri::command]
pub fn app_local_ipv4() -> String {
    crate::session::runtime::local_outbound_ipv4().unwrap_or_default()
}
