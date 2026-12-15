//! App data dir persistence & scenario import/export.

use std::collections::HashMap;
use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};
use tauri::{AppHandle, Manager};

use crate::catalog::MessageCatalog;
use crate::error::{AppError, AppResult};
use crate::flow::Flow;
use crate::session::config::SessionConfig;

pub const STATE_FILE: &str = "app-state.json";
pub const SCENARIO_EXT: &str = "secs-scenario.json";

/// Global app preferences.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct AppSettings {
    #[serde(default = "default_theme")]
    pub theme: String,
    #[serde(default = "default_log_capacity")]
    pub log_capacity: usize,
    /// Restore last session list on startup.
    #[serde(default = "default_true")]
    pub restore_sessions: bool,
}

fn default_theme() -> String {
    "dark".into()
}
fn default_log_capacity() -> usize {
    5000
}
fn default_true() -> bool {
    true
}

impl Default for AppSettings {
    fn default() -> Self {
        Self {
            theme: default_theme(),
            log_capacity: default_log_capacity(),
            restore_sessions: true,
        }
    }
}

/// One session snapshot (no logs / no open runtime).
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct SessionSnapshot {
    pub id: String,
    pub config: SessionConfig,
    #[serde(default)]
    pub catalog: MessageCatalog,
    #[serde(default)]
    pub flows: Vec<Flow>,
    #[serde(default)]
    pub vars: HashMap<String, String>,
}

/// Full app state file in app_data_dir.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct AppPersistState {
    #[serde(default = "default_version")]
    pub version: u32,
    #[serde(default)]
    pub settings: AppSettings,
    #[serde(default)]
    pub sessions: Vec<SessionSnapshot>,
}

fn default_version() -> u32 {
    1
}

impl Default for AppPersistState {
    fn default() -> Self {
        Self {
            version: 1,
            settings: AppSettings::default(),
            sessions: Vec::new(),
        }
    }
}

/// Portable scenario file (`.secs-scenario.json`).
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct ScenarioFile {
    #[serde(default = "default_version")]
    pub version: u32,
    #[serde(default)]
    pub name: String,
    #[serde(default)]
    pub sessions: Vec<SessionSnapshot>,
}

impl Default for ScenarioFile {
    fn default() -> Self {
        Self {
            version: 1,
            name: "scenario".into(),
            sessions: Vec::new(),
        }
    }
}

pub fn app_data_dir(app: &AppHandle) -> AppResult<PathBuf> {
    app.path()
        .app_data_dir()
        .map_err(|e| AppError::Message(format!("app_data_dir: {e}")))
}

pub fn state_file_path(app: &AppHandle) -> AppResult<PathBuf> {
    Ok(app_data_dir(app)?.join(STATE_FILE))
}

pub fn ensure_app_data_dir(app: &AppHandle) -> AppResult<PathBuf> {
    let dir = app_data_dir(app)?;
    fs::create_dir_all(&dir).map_err(|e| AppError::Message(format!("create app_data: {e}")))?;
    Ok(dir)
}

pub fn save_state_to(path: &Path, state: &AppPersistState) -> AppResult<()> {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)
            .map_err(|e| AppError::Message(format!("create parent: {e}")))?;
    }
    let json = serde_json::to_string_pretty(state)
        .map_err(|e| AppError::Message(format!("serialize state: {e}")))?;
    let io = |e: std::io::Error| AppError::Message(format!("write state: {e}"));
    // write beside, then rename: a crash leaves the old file or the new one, never half
    let tmp = path.with_extension("json.tmp");
    let mut file = fs::File::create(&tmp).map_err(io)?;
    file.write_all(json.as_bytes()).map_err(io)?;
    file.sync_all().map_err(io)?;
    drop(file);
    if path.exists() {
        fs::copy(path, backup_path(path)).map_err(io)?;
    }
    fs::rename(&tmp, path).map_err(io)
}

/// The previous successful save.
fn backup_path(path: &Path) -> PathBuf {
    path.with_extension("json.bak")
}

/// What happened to the state file at startup, so the user can be told.
#[derive(Debug, Clone, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct LoadNotice {
    /// `restored` from backup, `reset` to empty, or `blocked`: file left alone, saving off.
    pub kind: &'static str,
    /// Where the damaged file was kept, or the file that could not be touched.
    pub path: String,
    pub error: String,
}

/// Startup load that never loses a file it cannot use: a damaged one is set aside
/// and the backup takes its place; after `blocked` the caller must not save.
pub fn load_or_recover(path: &Path) -> (AppPersistState, Option<LoadNotice>) {
    let notice = |kind, at: &Path, error: String| {
        Some(LoadNotice {
            kind,
            path: at.display().to_string(),
            error,
        })
    };
    if !path.exists() {
        return (AppPersistState::default(), None);
    }
    let raw = match fs::read_to_string(path) {
        Ok(raw) => raw,
        // not valid UTF-8 means damaged; anything else may be temporary
        Err(e) if e.kind() == std::io::ErrorKind::InvalidData => String::new(),
        Err(e) => return (AppPersistState::default(), notice("blocked", path, e.to_string())),
    };
    let error = match serde_json::from_str(&raw) {
        Ok(state) => return (state, None),
        Err(e) => e.to_string(),
    };
    let stamp = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0);
    let aside = path.with_extension(format!("damaged-{stamp}.json"));
    if let Err(e) = fs::rename(path, &aside) {
        return (AppPersistState::default(), notice("blocked", path, e.to_string()));
    }
    let backup = backup_path(path);
    match load_state_from(&backup) {
        Ok(state) if backup.exists() => {
            // put it back now, so quitting before the next save does not lose it
            let _ = fs::copy(&backup, path);
            (state, notice("restored", &aside, error))
        }
        _ => (AppPersistState::default(), notice("reset", &aside, error)),
    }
}

pub fn load_state_from(path: &Path) -> AppResult<AppPersistState> {
    if !path.exists() {
        return Ok(AppPersistState::default());
    }
    let raw =
        fs::read_to_string(path).map_err(|e| AppError::Message(format!("read state: {e}")))?;
    serde_json::from_str(&raw).map_err(|e| AppError::Message(format!("parse state: {e}")))
}

pub fn save_app_state(app: &AppHandle, state: &AppPersistState) -> AppResult<()> {
    ensure_app_data_dir(app)?;
    save_state_to(&state_file_path(app)?, state)
}

pub fn load_app_state(app: &AppHandle) -> AppResult<AppPersistState> {
    let path = state_file_path(app)?;
    load_state_from(&path)
}

pub fn scenario_to_json(scenario: &ScenarioFile) -> AppResult<String> {
    serde_json::to_string_pretty(scenario)
        .map_err(|e| AppError::Message(format!("serialize scenario: {e}")))
}

pub fn scenario_from_json(json: &str) -> AppResult<ScenarioFile> {
    serde_json::from_str(json.trim())
        .map_err(|e| AppError::Message(format!("parse scenario: {e}")))
}

pub fn write_scenario_file(path: &Path, scenario: &ScenarioFile) -> AppResult<()> {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)
            .map_err(|e| AppError::Message(format!("create parent: {e}")))?;
    }
    let json = scenario_to_json(scenario)?;
    fs::write(path, json).map_err(|e| AppError::Message(format!("write scenario: {e}")))?;
    Ok(())
}

pub fn read_scenario_file(path: &Path) -> AppResult<ScenarioFile> {
    let raw = fs::read_to_string(path)
        .map_err(|e| AppError::Message(format!("read scenario: {e}")))?;
    scenario_from_json(&raw)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::session::config::{ConnectionMode, Role, SessionConfig};
    use std::time::{SystemTime, UNIX_EPOCH};

    fn tmp_path(name: &str) -> PathBuf {
        let n = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        std::env::temp_dir().join(format!("secs-sim-{n}-{name}"))
    }

    #[test]
    fn roundtrip_app_state_file() {
        let path = tmp_path("state.json");
        let state = AppPersistState {
            version: 1,
            settings: AppSettings {
                theme: "dark".into(),
                log_capacity: 1000,
                restore_sessions: true,
            },
            sessions: vec![SessionSnapshot {
                id: "aaa".into(),
                config: SessionConfig {
                    name: "Equip".into(),
                    role: Role::Equipment,
                    mode: ConnectionMode::Passive,
                    port: 5000,
                    ..SessionConfig::default()
                },
                catalog: MessageCatalog::default(),
                flows: vec![],
                vars: HashMap::new(),
            }],
        };
        save_state_to(&path, &state).unwrap();
        let loaded = load_state_from(&path).unwrap();
        assert_eq!(loaded.sessions.len(), 1);
        assert_eq!(loaded.sessions[0].config.name, "Equip");
        assert_eq!(loaded.settings.log_capacity, 1000);
        let _ = fs::remove_file(&path);
    }

    fn named(name: &str) -> AppPersistState {
        let mut state = AppPersistState::default();
        state.sessions.push(SessionSnapshot {
            id: name.into(),
            config: SessionConfig::default(),
            catalog: MessageCatalog::default(),
            flows: vec![],
            vars: HashMap::new(),
        });
        state
    }

    #[test]
    fn damaged_state_is_kept_and_the_backup_restored() {
        let dir = tmp_path("recover");
        let path = dir.join(STATE_FILE);
        save_state_to(&path, &named("first")).unwrap();
        save_state_to(&path, &named("second")).unwrap();
        assert!(!path.with_extension("json.tmp").exists());

        fs::write(&path, "{ half a fi").unwrap();
        let (state, notice) = load_or_recover(&path);
        let notice = notice.unwrap();
        assert_eq!(notice.kind, "restored");
        assert_eq!(state.sessions[0].id, "first", "the save before the last one");
        assert_eq!(fs::read_to_string(&notice.path).unwrap(), "{ half a fi");
        assert_eq!(load_state_from(&path).unwrap().sessions[0].id, "first");

        // nothing to fall back to: still keep the file
        fs::remove_file(backup_path(&path)).unwrap();
        fs::write(&path, [0xff, 0xfe]).unwrap();
        let (state, notice) = load_or_recover(&path);
        let notice = notice.unwrap();
        assert_eq!((notice.kind, state.sessions.len()), ("reset", 0));
        assert_eq!(fs::read(&notice.path).unwrap(), [0xff, 0xfe]);
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn unreadable_state_blocks_saving_and_a_missing_one_does_not() {
        let dir = tmp_path("blocked");
        let path = dir.join(STATE_FILE);
        assert!(load_or_recover(&path).1.is_none());
        fs::create_dir_all(&path).unwrap(); // a directory cannot be read as a file
        assert_eq!(load_or_recover(&path).1.unwrap().kind, "blocked");
        assert!(path.exists());
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn scenario_json_roundtrip() {
        let sc = ScenarioFile {
            version: 1,
            name: "loopback".into(),
            sessions: vec![SessionSnapshot {
                id: "h1".into(),
                config: SessionConfig {
                    name: "Host".into(),
                    role: Role::Host,
                    mode: ConnectionMode::Active,
                    ..SessionConfig::default()
                },
                catalog: MessageCatalog::default(),
                flows: vec![],
                vars: HashMap::new(),
            }],
        };
        let json = scenario_to_json(&sc).unwrap();
        assert!(json.contains("secs") || json.contains("Host") || json.contains("host"));
        let back = scenario_from_json(&json).unwrap();
        assert_eq!(back.name, "loopback");
        assert_eq!(back.sessions[0].config.role, Role::Host);

        let path = tmp_path("demo.secs-scenario.json");
        write_scenario_file(&path, &sc).unwrap();
        let file_back = read_scenario_file(&path).unwrap();
        assert_eq!(file_back.sessions.len(), 1);
        let _ = fs::remove_file(&path);
    }
}
