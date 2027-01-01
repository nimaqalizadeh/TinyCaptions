pub mod archive;
pub mod asr;
pub mod audio;
pub mod overlay;
pub mod settings;

use asr::{SessionController, SessionStatusPayload, StartSessionRequest};
use audio::{AudioSourceInfo, CpalAudioDeviceProvider};
use overlay::{
    apply_window_bounds, compute_sidebar_bounds, compute_snap_bounds, compute_view_mode_bounds,
    configure_overlay_window, work_area_for_window,
};
use settings::{AppSettings, SettingsStore, SidebarDock, SnapPreset, ViewMode, WindowBounds};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use tauri::{AppHandle, Emitter, Manager, State, WindowEvent};
use tauri_plugin_clipboard_manager::ClipboardExt;

pub const EVENT_TRANSCRIPT_UPDATE: &str = "transcript-update";
pub const EVENT_SESSION_STATUS: &str = "session-status";
pub const EVENT_CLICK_THROUGH_CHANGED: &str = "click-through-changed";

struct AppState {
    controller: Arc<SessionController>,
    settings: Arc<SettingsStore>,
    click_through: AtomicBool,
    applying_bounds: AtomicBool,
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

fn capture_current_bounds(app: &AppHandle) -> Option<WindowBounds> {
    let win = app.get_webview_window("main")?;
    let pos = win.outer_position().ok()?;
    let size = win.outer_size().ok()?;
    Some(WindowBounds {
        x: pos.x,
        y: pos.y,
        width: size.width,
        height: size.height,
    })
}

fn apply_bounds_guarded(app: &AppHandle, state: &AppState, bounds: WindowBounds) -> Result<(), String> {
    let Some(win) = app.get_webview_window("main") else {
        return Ok(());
    };
    state.applying_bounds.store(true, Ordering::SeqCst);
    let result = apply_window_bounds(&win, bounds);
    state.applying_bounds.store(false, Ordering::SeqCst);
    result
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
    app: AppHandle,
    state: State<'_, AppState>,
    settings: AppSettings,
) -> Result<AppSettings, String> {
    let saved = state.settings.update(settings)?;
    if let Some(win) = app.get_webview_window("main") {
        let _ = win.set_content_protected(saved.hide_from_screen_share);
    }
    Ok(saved)
}

#[tauri::command]
fn set_view_mode(
    app: AppHandle,
    state: State<'_, AppState>,
    view_mode: ViewMode,
) -> Result<AppSettings, String> {
    let mut next = state.settings.get();
    if let Some(current_bounds) = capture_current_bounds(&app) {
        next.view_mode_bounds.set(next.view_mode, current_bounds);
    }
    next.view_mode = view_mode;

    if let Some(win) = app.get_webview_window("main") {
        if let Some(work) = work_area_for_window(&win) {
            let target = compute_view_mode_bounds(view_mode, &next, work);
            apply_bounds_guarded(&app, &state, target)?;
            next.view_mode_bounds.set(view_mode, target);
        }
    }

    state.settings.update(next)
}

#[tauri::command]
fn snap_window(
    app: AppHandle,
    state: State<'_, AppState>,
    preset: SnapPreset,
) -> Result<AppSettings, String> {
    let mut next = state.settings.get();
    next.snap_preset = preset;
    next.view_mode = ViewMode::CompactBar;

    if let Some(win) = app.get_webview_window("main") {
        if let Some(work) = work_area_for_window(&win) {
            let size = win
                .outer_size()
                .map(|s| (s.width, s.height))
                .unwrap_or_else(|_| {
                    let b = compute_view_mode_bounds(ViewMode::CompactBar, &next, work);
                    (b.width, b.height)
                });
            let snapped = compute_snap_bounds(preset, work, size);
            apply_bounds_guarded(&app, &state, snapped)?;
            next.view_mode_bounds.set(ViewMode::CompactBar, snapped);
        }
    }

    state.settings.update(next)
}

#[tauri::command]
fn set_sidebar_dock(
    app: AppHandle,
    state: State<'_, AppState>,
    dock: SidebarDock,
) -> Result<AppSettings, String> {
    let mut next = state.settings.get();
    next.sidebar_dock = dock;

    if next.view_mode == ViewMode::TranscriptSidebar {
        if let Some(win) = app.get_webview_window("main") {
            if let Some(work) = work_area_for_window(&win) {
                let preferred_w = next.view_mode_bounds.transcript_sidebar.map(|b| b.width);
                let bounds = compute_sidebar_bounds(dock, work, preferred_w);
                apply_bounds_guarded(&app, &state, bounds)?;
                next.view_mode_bounds
                    .set(ViewMode::TranscriptSidebar, bounds);
            }
        }
    }

    state.settings.update(next)
}

#[tauri::command]
fn get_click_through(state: State<'_, AppState>) -> bool {
    state.click_through.load(Ordering::SeqCst)
}

#[tauri::command]
fn set_click_through(
    app: AppHandle,
    state: State<'_, AppState>,
    locked: bool,
) -> Result<bool, String> {
    if let Some(win) = app.get_webview_window("main") {
        win.set_ignore_cursor_events(locked)
            .map_err(|e| format!("Failed to update click-through lock: {e}"))?;
    }
    state.click_through.store(locked, Ordering::SeqCst);
    let _ = app.emit(EVENT_CLICK_THROUGH_CHANGED, locked);
    Ok(locked)
}

#[tauri::command]
fn set_content_protected(
    app: AppHandle,
    state: State<'_, AppState>,
    enabled: bool,
) -> Result<AppSettings, String> {
    if let Some(win) = app.get_webview_window("main") {
        win.set_content_protected(enabled)
            .map_err(|e| format!("Failed to update screen-share protection: {e}"))?;
    }
    let mut next = state.settings.get();
    next.hide_from_screen_share = enabled;
    state.settings.update(next)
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
            archive_dir: Some(persisted.archive_dir),
            save_audio_wav: persisted.save_audio_wav,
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

#[tauri::command]
fn copy_to_clipboard(app: AppHandle, text: String) -> Result<(), String> {
    app.clipboard()
        .write_text(text)
        .map_err(|e| format!("Failed to copy transcript to clipboard: {e}"))
}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    tauri::Builder::default()
        .plugin(tauri_plugin_clipboard_manager::init())
        .setup(|app| {
            let models_dir = resolve_models_dir(app.handle());
            let settings_path = resolve_settings_path(app.handle());
            let settings = Arc::new(SettingsStore::load_or_default(settings_path));
            let initial_settings = settings.get();
            let provider = Arc::new(CpalAudioDeviceProvider::new());
            let controller = Arc::new(SessionController::new(provider, models_dir));
            app.manage(AppState {
                controller,
                settings,
                click_through: AtomicBool::new(false),
                applying_bounds: AtomicBool::new(true),
            });

            if let Some(win) = app.get_webview_window("main") {
                configure_overlay_window(&win, &initial_settings);
            }
            app.state::<AppState>()
                .applying_bounds
                .store(false, Ordering::SeqCst);
            Ok(())
        })
        .on_window_event(|window, event| {
            if window.label() != "main" {
                return;
            }
            if matches!(event, WindowEvent::Moved(_) | WindowEvent::Resized(_)) {
                let app = window.app_handle();
                let state = app.state::<AppState>();
                if state.applying_bounds.load(Ordering::SeqCst) {
                    return;
                }
                if let Some(bounds) = capture_current_bounds(app) {
                    let mut next = state.settings.get();
                    if next.view_mode_bounds.get(next.view_mode) != Some(bounds) {
                        next.view_mode_bounds.set(next.view_mode, bounds);
                        let _ = state.settings.update(next);
                    }
                }
            }
        })
        .invoke_handler(tauri::generate_handler![
            list_audio_sources,
            get_settings,
            update_settings,
            set_view_mode,
            snap_window,
            set_sidebar_dock,
            get_click_through,
            set_click_through,
            set_content_protected,
            get_session_status,
            start_session,
            stop_session,
            copy_to_clipboard,
        ])
        .run(tauri::generate_context!())
        .expect("error while running TinyCaptions");
}
