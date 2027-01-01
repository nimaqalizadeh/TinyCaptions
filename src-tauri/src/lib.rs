pub mod asr;
pub mod audio;

use asr::{SessionController, SessionStatusPayload, StartSessionRequest};
use audio::{AudioSourceInfo, CpalAudioDeviceProvider};
use std::path::PathBuf;
use std::sync::Arc;
use tauri::{AppHandle, Emitter, Manager, PhysicalPosition, State};

pub const EVENT_TRANSCRIPT_UPDATE: &str = "transcript-update";
pub const EVENT_SESSION_STATUS: &str = "session-status";

struct AppState {
    controller: Arc<SessionController>,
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
fn get_session_status(state: State<'_, AppState>) -> SessionStatusPayload {
    state.controller.status()
}

#[tauri::command]
fn start_session(
    app: AppHandle,
    state: State<'_, AppState>,
    remote_source: Option<String>,
) -> Result<SessionStatusPayload, String> {
    let app_transcript = app.clone();
    let app_status = app.clone();
    state.controller.start_session(
        StartSessionRequest { remote_source },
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
            let provider = Arc::new(CpalAudioDeviceProvider::new());
            let controller = Arc::new(SessionController::new(provider, models_dir));
            app.manage(AppState { controller });

            position_compact_bar_bottom_center(app.handle());
            Ok(())
        })
        .invoke_handler(tauri::generate_handler![
            list_audio_sources,
            get_session_status,
            start_session,
            stop_session,
        ])
        .run(tauri::generate_context!())
        .expect("error while running TinyCaptions");
}
