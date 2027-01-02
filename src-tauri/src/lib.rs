pub mod archive;
pub mod asr;
pub mod audio;
pub mod overlay;
pub mod settings;
pub mod shortcuts;
pub mod transcript;
pub mod tray;

use asr::{SessionController, SessionState, SessionStatusPayload, StartSessionRequest};
use audio::{AudioSourceInfo, CpalAudioDeviceProvider};
use overlay::{
    apply_min_size_for_view_mode, apply_window_bounds, compute_view_mode_bounds,
    configure_overlay_window, work_area_for_window,
};
use settings::{AppSettings, SettingsStore, ShortcutSettings, ViewMode, WindowBounds};
use shortcuts::{ShortcutAction, ShortcutManager, TauriShortcutRegistrar};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{mpsc, Arc, Mutex};
use std::time::Duration;
use tauri::{AppHandle, Emitter, Manager, RunEvent, State, WindowEvent};
use tauri_plugin_clipboard_manager::ClipboardExt;
use tauri_plugin_global_shortcut::ShortcutState;
use tray::{
    TrayController, TrayState, TRAY_OPEN_SETTINGS, TRAY_QUIT, TRAY_TOGGLE_OVERLAY,
    TRAY_TOGGLE_SESSION, TRAY_UNLOCK_CLICK_THROUGH, TRAY_VIEW_COMPACT_BAR, TRAY_VIEW_MINI_PILL,
    TRAY_VIEW_TRANSCRIPT_SIDEBAR,
};

pub const EVENT_TRANSCRIPT_UPDATE: &str = "transcript-update";
pub const EVENT_SESSION_STATUS: &str = "session-status";
pub const EVENT_AUDIO_LEVEL: &str = "audio-level";
pub const EVENT_CLICK_THROUGH_CHANGED: &str = "click-through-changed";
pub const EVENT_SETTINGS_CHANGED: &str = "settings-changed";
pub const EVENT_OVERLAY_VISIBILITY_CHANGED: &str = "overlay-visibility-changed";
pub const EVENT_OPEN_SETTINGS_REQUESTED: &str = "open-settings-requested";

const BOUNDS_PERSIST_DEBOUNCE: Duration = Duration::from_millis(250);

struct AppState {
    controller: Arc<SessionController>,
    settings: Arc<SettingsStore>,
    shortcuts: Arc<ShortcutManager>,
    tray: Mutex<Option<TrayController>>,
    click_through: AtomicBool,
    overlay_visible: AtomicBool,
    previous_view_mode: Mutex<ViewMode>,
    applying_bounds: AtomicBool,
    bounds_tx: mpsc::Sender<(ViewMode, WindowBounds)>,
}

pub fn resolve_settings_path(app: &AppHandle) -> PathBuf {
    app.path()
        .app_config_dir()
        .unwrap_or_else(|_| std::env::temp_dir().join("tinycaptions"))
        .join("settings.json")
}

pub fn resolve_temp_audio_dir(app: &AppHandle) -> PathBuf {
    app.path()
        .app_cache_dir()
        .unwrap_or_else(|_| std::env::temp_dir().join("tinycaptions"))
        .join("session-audio")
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

fn sync_tray(state: &AppState) {
    let tray_state = TrayState {
        is_listening: state.controller.status().state == SessionState::Listening,
        overlay_visible: state.overlay_visible.load(Ordering::SeqCst),
        view_mode: state.settings.get().view_mode,
        click_through: state.click_through.load(Ordering::SeqCst),
    };
    if let Some(tray) = state.tray.lock().unwrap().as_ref() {
        tray.sync_state(tray_state);
    }
}

fn publish_settings(app: &AppHandle, state: &AppState, saved: AppSettings) -> AppSettings {
    let _ = app.emit(EVENT_SETTINGS_CHANGED, saved.clone());
    sync_tray(state);
    saved
}

fn resolve_previous_view_mode(state: &AppState) -> ViewMode {
    let prev = *state.previous_view_mode.lock().unwrap();
    if prev == ViewMode::MiniPill {
        ViewMode::CompactBar
    } else {
        prev
    }
}

fn set_overlay_visible_impl(
    app: &AppHandle,
    state: &AppState,
    visible: bool,
) -> Result<bool, String> {
    if let Some(win) = app.get_webview_window("main") {
        if visible {
            win.show()
                .map_err(|e| format!("Failed to show Caption Overlay: {e}"))?;
        } else {
            win.hide()
                .map_err(|e| format!("Failed to hide Caption Overlay: {e}"))?;
        }
    }
    state.overlay_visible.store(visible, Ordering::SeqCst);
    let _ = app.emit(EVENT_OVERLAY_VISIBILITY_CHANGED, visible);
    sync_tray(state);
    Ok(visible)
}

fn set_view_mode_impl(
    app: &AppHandle,
    state: &AppState,
    view_mode: ViewMode,
) -> Result<AppSettings, String> {
    let current = state.settings.get();
    if view_mode != ViewMode::MiniPill {
        *state.previous_view_mode.lock().unwrap() = view_mode;
    } else if current.view_mode != ViewMode::MiniPill {
        *state.previous_view_mode.lock().unwrap() = current.view_mode;
    }

    let leaving_bounds = capture_current_bounds(app);
    let mut entering_bounds = None;
    if let Some(win) = app.get_webview_window("main") {
        apply_min_size_for_view_mode(&win, view_mode);
        if let Some(work) = work_area_for_window(&win) {
            let target = compute_view_mode_bounds(view_mode, &current, work);
            apply_bounds_guarded(app, state, target)?;
            entering_bounds = Some(target);
        }
    }

    let saved = state.settings.modify(|s| {
        if let Some(bounds) = leaving_bounds {
            s.view_mode_bounds.set(s.view_mode, bounds);
        }
        s.view_mode = view_mode;
        if let Some(bounds) = entering_bounds {
            s.view_mode_bounds.set(view_mode, bounds);
        }
    })?;
    Ok(publish_settings(app, state, saved))
}

fn toggle_mini_pill_impl(app: &AppHandle, state: &AppState) -> Result<AppSettings, String> {
    let current = state.settings.get().view_mode;
    let target = if current == ViewMode::MiniPill {
        resolve_previous_view_mode(state)
    } else {
        ViewMode::MiniPill
    };
    set_view_mode_impl(app, state, target)
}

fn set_click_through_impl(
    app: &AppHandle,
    state: &AppState,
    locked: bool,
) -> Result<bool, String> {
    if let Some(win) = app.get_webview_window("main") {
        win.set_ignore_cursor_events(locked)
            .map_err(|e| format!("Failed to update click-through lock: {e}"))?;
    }
    state.click_through.store(locked, Ordering::SeqCst);
    let _ = app.emit(EVENT_CLICK_THROUGH_CHANGED, locked);
    sync_tray(state);
    Ok(locked)
}

fn toggle_overlay_impl(app: &AppHandle, state: &AppState) {
    let next_visible = !state.overlay_visible.load(Ordering::SeqCst);
    let _ = set_overlay_visible_impl(app, state, next_visible);
}

fn handle_session_status(app: &AppHandle, status: SessionStatusPayload) {
    let _ = app.emit(EVENT_SESSION_STATUS, status);
    // Audio threads report errors here too. Queue the rest on the main thread, where
    // Sessions start and stop, so this never blocks an audio thread.
    let main_app = app.clone();
    let _ = app.run_on_main_thread(move || {
        let state = main_app.state::<AppState>();
        sync_tray(&state);
        // Without its Remote Source a Session is over: save it and release the
        // Local Source. Does nothing when no Session is running.
        if state.controller.status().state == SessionState::Error {
            let _ = state.controller.stop_session();
        }
    });
}

fn start_session_impl(app: &AppHandle, state: &AppState) -> Result<SessionStatusPayload, String> {
    let persisted = state.settings.get();
    let app_transcript = app.clone();
    let app_status = app.clone();
    let app_level = app.clone();
    state.controller.start_session_with_audio_level(
        StartSessionRequest {
            remote_source: Some(persisted.remote_source),
            local_source_enabled: persisted.local_source_enabled,
            local_source: persisted.local_source,
            context_words: persisted.context_words,
            archive_dir: Some(persisted.archive_dir),
            save_audio_wav: persisted.save_audio_wav,
        },
        Arc::new(move |payload| {
            let _ = app_transcript.emit(EVENT_TRANSCRIPT_UPDATE, payload);
        }),
        Arc::new(move |status| handle_session_status(&app_status, status)),
        Some(Arc::new(move |level| {
            let _ = app_level.emit(EVENT_AUDIO_LEVEL, level);
        })),
    )
}

fn toggle_session_impl(app: &AppHandle, state: &AppState) {
    if state.controller.status().state == SessionState::Listening {
        let _ = state.controller.stop_session();
    } else {
        let _ = start_session_impl(app, state);
    }
}

fn open_settings_impl(app: &AppHandle, state: &AppState) {
    if !state.overlay_visible.load(Ordering::SeqCst) {
        let _ = set_overlay_visible_impl(app, state, true);
    }
    if state.click_through.load(Ordering::SeqCst) {
        let _ = set_click_through_impl(app, state, false);
    }
    if state.settings.get().view_mode == ViewMode::MiniPill {
        let target = resolve_previous_view_mode(state);
        let _ = set_view_mode_impl(app, state, target);
    }
    let _ = app.emit(EVENT_OPEN_SETTINGS_REQUESTED, ());
}

fn handle_tray_menu_event(app: &AppHandle, menu_id: &str) {
    let state = app.state::<AppState>();
    match menu_id {
        TRAY_TOGGLE_SESSION => toggle_session_impl(app, &state),
        TRAY_TOGGLE_OVERLAY => toggle_overlay_impl(app, &state),
        TRAY_VIEW_COMPACT_BAR => {
            let _ = set_view_mode_impl(app, &state, ViewMode::CompactBar);
        }
        TRAY_VIEW_TRANSCRIPT_SIDEBAR => {
            let _ = set_view_mode_impl(app, &state, ViewMode::TranscriptSidebar);
        }
        TRAY_VIEW_MINI_PILL => {
            let _ = set_view_mode_impl(app, &state, ViewMode::MiniPill);
        }
        TRAY_UNLOCK_CLICK_THROUGH => {
            let _ = set_click_through_impl(app, &state, false);
        }
        TRAY_OPEN_SETTINGS => open_settings_impl(app, &state),
        TRAY_QUIT => app.exit(0),
        _ => {}
    }
}

fn handle_shortcut_action(app: &AppHandle, action: ShortcutAction) {
    let state = app.state::<AppState>();
    match action {
        ShortcutAction::ToggleSession => toggle_session_impl(app, &state),
        ShortcutAction::ToggleOverlay => toggle_overlay_impl(app, &state),
        ShortcutAction::ToggleMiniPill => {
            let _ = toggle_mini_pill_impl(app, &state);
        }
        ShortcutAction::UnlockClickThrough => {
            let _ = set_click_through_impl(app, &state, false);
        }
    }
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
    let previous = state.settings.get();
    let saved = state.settings.update_preferences(settings)?;
    let sources = |s: &AppSettings| {
        (
            s.remote_source.clone(),
            s.local_source_enabled,
            s.local_source.clone(),
        )
    };
    if sources(&previous) != sources(&saved) {
        state.controller.switch_sources(
            &saved.remote_source,
            saved.local_source_enabled,
            saved.local_source.as_deref(),
        );
    }
    Ok(publish_settings(&app, &state, saved))
}

#[tauri::command]
fn update_shortcuts(
    app: AppHandle,
    state: State<'_, AppState>,
    shortcuts: ShortcutSettings,
) -> Result<AppSettings, String> {
    let registrar = TauriShortcutRegistrar::new(&app);
    let applied = state.shortcuts.apply_shortcuts(&registrar, &shortcuts)?;
    let saved = state.settings.modify(|s| s.shortcuts = applied)?;
    Ok(publish_settings(&app, &state, saved))
}

#[tauri::command]
fn set_view_mode(
    app: AppHandle,
    state: State<'_, AppState>,
    view_mode: ViewMode,
) -> Result<AppSettings, String> {
    set_view_mode_impl(&app, &state, view_mode)
}

#[tauri::command]
fn toggle_mini_pill(app: AppHandle, state: State<'_, AppState>) -> Result<AppSettings, String> {
    toggle_mini_pill_impl(&app, &state)
}

#[tauri::command]
fn set_click_through(
    app: AppHandle,
    state: State<'_, AppState>,
    locked: bool,
) -> Result<bool, String> {
    set_click_through_impl(&app, &state, locked)
}

#[tauri::command]
fn set_overlay_visible(
    app: AppHandle,
    state: State<'_, AppState>,
    visible: bool,
) -> Result<bool, String> {
    set_overlay_visible_impl(&app, &state, visible)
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
    let saved = state
        .settings
        .modify(|s| s.hide_from_screen_share = enabled)?;
    Ok(publish_settings(&app, &state, saved))
}

#[tauri::command]
fn get_session_status(state: State<'_, AppState>) -> SessionStatusPayload {
    state.controller.status()
}

#[tauri::command]
fn get_transcript_snapshot(state: State<'_, AppState>) -> transcript::TranscriptSnapshotPayload {
    state.controller.transcript_snapshot()
}

#[tauri::command]
fn start_session(
    app: AppHandle,
    state: State<'_, AppState>,
) -> Result<SessionStatusPayload, String> {
    start_session_impl(&app, &state)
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

#[tauri::command]
fn open_archive_dir(state: State<'_, AppState>, path: Option<String>) -> Result<(), String> {
    let raw = path
        .filter(|p| !p.trim().is_empty())
        .unwrap_or_else(|| state.settings.get().archive_dir);
    let dir = settings::expand_archive_dir(&raw);
    std::fs::create_dir_all(&dir)
        .map_err(|e| format!("Failed to prepare Session Archive folder: {e}"))?;

    #[cfg(target_os = "macos")]
    let mut cmd = {
        let mut c = std::process::Command::new("open");
        c.arg(&dir);
        c
    };

    #[cfg(target_os = "windows")]
    let mut cmd = {
        let mut c = std::process::Command::new("explorer");
        c.arg(&dir);
        c
    };

    #[cfg(all(unix, not(target_os = "macos")))]
    let mut cmd = {
        let mut c = std::process::Command::new("xdg-open");
        c.arg(&dir);
        c
    };

    cmd.spawn()
        .map_err(|e| format!("Failed to open Session Archive folder: {e}"))?;
    Ok(())
}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    tauri::Builder::default()
        .plugin(tauri_plugin_clipboard_manager::init())
        .plugin(
            tauri_plugin_global_shortcut::Builder::new()
                .with_handler(|app, shortcut, event| {
                    if event.state == ShortcutState::Pressed {
                        let action = {
                            let state = app.state::<AppState>();
                            state.shortcuts.action_for_shortcut(shortcut)
                        };
                        if let Some(action) = action {
                            handle_shortcut_action(app, action);
                        }
                    }
                })
                .build(),
        )
        .setup(|app| {
            let models_dir = resolve_models_dir(app.handle());
            let settings_path = resolve_settings_path(app.handle());
            let temp_audio_dir = resolve_temp_audio_dir(app.handle());
            let settings = Arc::new(SettingsStore::load_or_default(settings_path));
            let initial_settings = settings.get();
            let initial_previous_mode = if initial_settings.view_mode == ViewMode::MiniPill {
                ViewMode::CompactBar
            } else {
                initial_settings.view_mode
            };
            let provider = Arc::new(CpalAudioDeviceProvider::new());
            let controller = Arc::new(SessionController::with_temp_audio_dir(
                provider,
                models_dir,
                temp_audio_dir,
            ));
            controller.cleanup_stale_temp_audio();
            let shortcuts = Arc::new(ShortcutManager::new());

            let tray = TrayController::create(
                app.handle(),
                initial_settings.view_mode,
                |app_handle, menu_id| {
                    handle_tray_menu_event(app_handle, menu_id);
                },
            )
            .ok();

            let (bounds_tx, bounds_rx) = mpsc::channel::<(ViewMode, WindowBounds)>();
            let debounced_settings = Arc::clone(&settings);
            let _ = std::thread::Builder::new()
                .name("bounds-persist-debouncer".into())
                .spawn(move || {
                    while let Ok(mut latest) = bounds_rx.recv() {
                        loop {
                            match bounds_rx.recv_timeout(BOUNDS_PERSIST_DEBOUNCE) {
                                Ok(newer) => latest = newer,
                                Err(mpsc::RecvTimeoutError::Timeout) => break,
                                Err(mpsc::RecvTimeoutError::Disconnected) => return,
                            }
                        }
                        let (mode, bounds) = latest;
                        if debounced_settings.get().view_mode_bounds.get(mode) != Some(bounds) {
                            let _ = debounced_settings
                                .modify(|s| s.view_mode_bounds.set(mode, bounds));
                        }
                    }
                });

            app.manage(AppState {
                controller,
                settings,
                shortcuts: Arc::clone(&shortcuts),
                tray: Mutex::new(tray),
                click_through: AtomicBool::new(false),
                overlay_visible: AtomicBool::new(true),
                previous_view_mode: Mutex::new(initial_previous_mode),
                applying_bounds: AtomicBool::new(true),
                bounds_tx,
            });

            if let Some(win) = app.get_webview_window("main") {
                configure_overlay_window(&win, &initial_settings);
            }
            app.state::<AppState>()
                .applying_bounds
                .store(false, Ordering::SeqCst);

            let registrar = TauriShortcutRegistrar::new(app.handle());
            if let Err(err) = shortcuts.apply_shortcuts(&registrar, &initial_settings.shortcuts) {
                eprintln!("Warning: failed to register initial global shortcuts: {err}");
            }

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
                    let _ = state.bounds_tx.send((state.settings.get().view_mode, bounds));
                }
            }
        })
        .invoke_handler(tauri::generate_handler![
            list_audio_sources,
            get_settings,
            update_settings,
            update_shortcuts,
            set_view_mode,
            toggle_mini_pill,
            set_click_through,
            set_overlay_visible,
            set_content_protected,
            get_session_status,
            get_transcript_snapshot,
            start_session,
            stop_session,
            copy_to_clipboard,
            open_archive_dir,
        ])
        .build(tauri::generate_context!())
        .expect("error while building TinyCaptions")
        .run(|app, event| {
            // Every way of quitting ends here, including Cmd+Q and the Dock menu
            if let RunEvent::Exit = event {
                let _ = app.state::<AppState>().controller.stop_session();
            }
        });
}
