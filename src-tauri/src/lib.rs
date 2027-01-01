pub mod asr;
pub mod audio;
pub mod settings;

use asr::{SessionController, SessionStatusPayload, StartSessionRequest};
use audio::{AudioSourceInfo, CpalAudioDeviceProvider};
use settings::{AppSettings, SettingsStore};
use std::path::PathBuf;
use std::sync::Arc;
use tauri::{AppHandle, Emitter, Manager, PhysicalPosition, State};

pub const EVENT_TRANSCRIPT_UPDATE: &str = "transcript-update";
pub const EVENT_SESSION_STATUS: &str = "session-status";

struct AppState {
    controller: Arc<SessionController>,
    settings: Arc<SettingsStore>,
}

pub fn resolve_settings_path(app: &AppHandle) -> PathBuf {
    app.path()
        .app_config_dir()
        .unwrap_or_else(|_| std::env::temp_dir().join("tinycaptions"))
        .join("settings.json")
}

pub fn resolve_models_dir(app: &AppHandle) -> PathBuf {
    if let Ok(res_dir) = app.path().resource_dir() {
        let bundled = res_dir.join("resources").join("models");
        if bundled.join("en-ru-uk.tzf").exists() {
            return bundled;
        }
        let flat = res_dir.join("models");
        if flat.join("en-ru-uk.tzf").exists() {
            return flat;
        }
    }
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("resources")
        .join("models")
}

fn position_compact_bar_bottom_center(app: &AppHandle) {
    let Some(win) = app.get_webview_window("main") else {
        return;
    };
    let Ok(Some(monitor)) = win.current_monitor() else {
        return;
    };
    let Ok(win_size) = win.outer_size() else {
        return;
    };
    let work = monitor.work_area();
    let scale = monitor.scale_factor();
    let margin = (24.0 * scale).round() as i32;
    let x = work.position.x + ((work.size.width as i32 - win_size.width as i32) / 2);
    let y = work.position.y + work.size.height as i32 - win_size.height as i32 - margin;
    let _ = win.set_position(PhysicalPosition::new(x, y));
}

#[tauri::command]
fn list_audio_sources(state: State<'_, AppState>) -> Result<Vec<AudioSourceInfo>, String> {
    state.controller.provider().list_audio_sources()
}

#[tauri::command]
fn get_settings(state: State<'_, AppState>) -> AppSettings {
    state.settings.get()
}

#[tauri::command]
fn update_settings(
    state: State<'_, AppState>,
    settings: AppSettings,
) -> Result<AppSettings, String> {
    state.settings.update(settings)
}

#[tauri::command]
fn get_session_status(state: State<'_, AppState>) -> SessionStatusPayload {
    state.controller.status()
}

#[tauri::command]
fn start_session(
    app: AppHandle,
    state: State<'_, AppState>,
    remote_source: Option<String>,
    local_source_enabled: Option<bool>,
    local_source: Option<String>,
    context_words: Option<Vec<String>>,
) -> Result<SessionStatusPayload, String> {
    let persisted = state.settings.get();
    let app_transcript = app.clone();
    let app_status = app.clone();
    state.controller.start_session(
        StartSessionRequest {
            remote_source: remote_source.or(Some(persisted.remote_source)),
            local_source_enabled: local_source_enabled.unwrap_or(persisted.local_source_enabled),
            local_source: local_source.or(persisted.local_source),
            context_words: context_words.unwrap_or(persisted.context_words),
        },
        Arc::new(move |payload| {
            let _ = app_transcript.emit(EVENT_TRANSCRIPT_UPDATE, payload);
        }),
        Arc::new(move |status| {
            let _ = app_status.emit(EVENT_SESSION_STATUS, status);
        }),
    )
}

#[tauri::command]
fn stop_session(state: State<'_, AppState>) -> Result<SessionStatusPayload, String> {
    state.controller.stop_session()
}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    tauri::Builder::default()
        .setup(|app| {
            let models_dir = resolve_models_dir(app.handle());
            let settings_path = resolve_settings_path(app.handle());
            let settings = Arc::new(SettingsStore::load_or_default(settings_path));
            let provider = Arc::new(CpalAudioDeviceProvider::new());
            let controller = Arc::new(SessionController::new(provider, models_dir));
            app.manage(AppState {
                controller,
                settings,
            });

            position_compact_bar_bottom_center(app.handle());
            Ok(())
        })
        .invoke_handler(tauri::generate_handler![
            list_audio_sources,
            get_settings,
            update_settings,
            get_session_status,
            start_session,
            stop_session,
        ])
        .run(tauri::generate_context!())
        .expect("error while running TinyCaptions");
}
