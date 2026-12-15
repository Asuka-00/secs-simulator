//! Message catalog commands (SMD import, CRUD, send prefab).

use serde::Serialize;
use tauri::{AppHandle, Manager};

use crate::catalog::{new_blank_message, MessageCatalog, PrefabMessage};
use crate::error::{AppError, AppResult};
use crate::session::{SessionManager, SharedSessionManager};
use crate::sml_bridge::{reply_info, SendSmlResult};

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AddedMessageResult {
    pub message: PrefabMessage,
    pub catalog: MessageCatalog,
}

fn lock_err(e: impl ToString) -> crate::error::AppError {
    crate::error::AppError::Message(e.to_string())
}

#[tauri::command]
pub fn session_get_catalog(
    manager: tauri::State<'_, SharedSessionManager>,
    id: String,
) -> AppResult<MessageCatalog> {
    let guard = manager.lock().map_err(lock_err)?;
    guard.get_catalog(&id)
}

#[tauri::command]
pub fn session_set_catalog(
    manager: tauri::State<'_, SharedSessionManager>,
    id: String,
    catalog: MessageCatalog,
) -> AppResult<()> {
    let mut guard = manager.lock().map_err(lock_err)?;
    guard.set_catalog(&id, catalog)
}

#[tauri::command]
pub fn session_upsert_message(
    manager: tauri::State<'_, SharedSessionManager>,
    id: String,
    message: PrefabMessage,
) -> AppResult<MessageCatalog> {
    let mut guard = manager.lock().map_err(lock_err)?;
    guard.upsert_message(&id, message)
}

#[tauri::command]
pub fn session_remove_message(
    manager: tauri::State<'_, SharedSessionManager>,
    id: String,
    message_id: String,
) -> AppResult<MessageCatalog> {
    let mut guard = manager.lock().map_err(lock_err)?;
    guard.remove_message(&id, &message_id)
}

#[tauri::command]
pub fn session_import_smd(
    manager: tauri::State<'_, SharedSessionManager>,
    id: String,
    xml: String,
    source: Option<String>,
) -> AppResult<MessageCatalog> {
    let mut guard = manager.lock().map_err(lock_err)?;
    let src = source.unwrap_or_else(|| "import.smd".into());
    let (_n, cat) = guard.import_smd(&id, &xml, &src)?;
    Ok(cat)
}

#[tauri::command]
pub fn session_export_smd(
    manager: tauri::State<'_, SharedSessionManager>,
    id: String,
) -> AppResult<String> {
    let guard = manager.lock().map_err(lock_err)?;
    guard.export_smd(&id)
}

#[tauri::command]
pub fn session_save_smd(
    app: AppHandle,
    manager: tauri::State<'_, SharedSessionManager>,
    id: String,
) -> AppResult<String> {
    let (xml, session_name) = {
        let guard = manager.lock().map_err(lock_err)?;
        let name = guard
            .get_config(&id)
            .map(|c| c.name)
            .unwrap_or_else(|_| "catalog".into());
        (guard.export_smd(&id)?, name)
    };
    let safe: String = session_name
        .chars()
        .map(|c| if c.is_ascii_alphanumeric() || c == '-' || c == '_' { c } else { '_' })
        .collect();
    let stem = if safe.trim_matches('_').is_empty() { "catalog" } else { safe.trim_matches('_') };
    let filename = format!(
        "{stem}-{}.SMD",
        chrono::Local::now().format("%Y%m%d-%H%M%S")
    );
    let path = app.path().download_dir().map_err(lock_err)?.join(filename);
    std::fs::write(&path, xml).map_err(|e| AppError::Message(format!("write SMD: {e}")))?;
    Ok(path.display().to_string())
}

#[tauri::command]
pub fn session_add_message_from_sml(
    manager: tauri::State<'_, SharedSessionManager>,
    id: String,
    sml: String,
    log_dir: Option<String>,
    name: Option<String>,
) -> AppResult<AddedMessageResult> {
    let mut guard = manager.lock().map_err(lock_err)?;
    let (message, catalog) = guard.add_message_from_sml(&id, &sml, log_dir.as_deref(), name)?;
    Ok(AddedMessageResult { message, catalog })
}

#[tauri::command]
pub fn session_new_blank_message() -> PrefabMessage {
    new_blank_message()
}

/// Send a prefabricated message (uses Wait as W-bit).
/// W-bit primaries return immediately; T3 wait runs in the background.
#[tauri::command]
pub fn session_send_message(
    app: tauri::AppHandle,
    manager: tauri::State<'_, SharedSessionManager>,
    id: String,
    message: PrefabMessage,
) -> AppResult<SendSmlResult> {
    let vars = manager
        .lock()
        .map_err(lock_err)?
        .get_vars(&id)
        .unwrap_or_default();
    let body = message.body_secs2_with_vars(&[], &vars)?;
    let stream = message.stream;
    let function = message.function;
    let wbit = message.wait;
    let w = if wbit { " W" } else { "" };
    let summary = format!(
        "S{stream}F{function}{w} ({})",
        message.message_name
    );

    let waiting = wbit && function % 2 == 1;
    let reply_msg = SessionManager::send_data_ui(
        manager.inner(),
        &id,
        stream,
        function,
        wbit,
        body,
        Some(app),
    )?;
    let reply = reply_msg.as_ref().map(reply_info);

    Ok(SendSmlResult {
        stream,
        function,
        wbit,
        summary,
        reply,
        waiting,
    })
}
