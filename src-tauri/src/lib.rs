pub mod archive;
pub mod asr;
pub mod audio;
pub mod overlay;
pub mod settings;
pub mod shortcuts;
pub mod tray;

use asr::{SessionController, SessionState, SessionStatusPayload, StartSessionRequest};
use audio::{AudioSourceInfo, CpalAudioDeviceProvider};
use overlay::{
    apply_min_size_for_view_mode, apply_window_bounds, compute_sidebar_bounds, compute_snap_bounds,
    compute_view_mode_bounds, configure_overlay_window, work_area_for_window,
};
use settings::{
    AppSettings, SettingsStore, ShortcutSettings, SidebarDock, SnapPreset, ViewMode, WindowBounds,
};
use shortcuts::{ShortcutAction, ShortcutManager, TauriShortcutRegistrar};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{mpsc, Arc, Mutex};
use std::time::Duration;
use tauri::{AppHandle, Emitter, Manager, State, WindowEvent};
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
    bounds_tx: mpsc::Sender<WindowBounds>,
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
    let mut next = state.settings.get();
    if view_mode == ViewMode::MiniPill && next.view_mode != ViewMode::MiniPill {
        *state.previous_view_mode.lock().unwrap() = next.view_mode;
    } else if view_mode != ViewMode::MiniPill {
        *state.previous_view_mode.lock().unwrap() = view_mode;
    }

    if let Some(current_bounds) = capture_current_bounds(app) {
        next.view_mode_bounds.set(next.view_mode, current_bounds);
    }
    next.view_mode = view_mode;

    if let Some(win) = app.get_webview_window("main") {
        apply_min_size_for_view_mode(&win, view_mode);
        if let Some(work) = work_area_for_window(&win) {
            let target = compute_view_mode_bounds(view_mode, &next, work);
            apply_bounds_guarded(app, state, target)?;
            next.view_mode_bounds.set(view_mode, target);
        }
    }

    let saved = state.settings.update(next)?;
    let _ = app.emit(EVENT_SETTINGS_CHANGED, saved.clone());
    sync_tray(state);
    Ok(saved)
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

fn start_session_impl(
    app: &AppHandle,
    state: &AppState,
    remote_source: Option<String>,
    local_source_enabled: Option<bool>,
    local_source: Option<String>,
    context_words: Option<Vec<String>>,
) -> Result<SessionStatusPayload, String> {
    let persisted = state.settings.get();
    let app_transcript = app.clone();
    let app_status = app.clone();
    let app_level = app.clone();
    let result = state.controller.start_session_with_audio_level(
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
            let app_state = app_status.state::<AppState>();
            sync_tray(&app_state);
        }),
        Some(Arc::new(move |level| {
            let _ = app_level.emit(EVENT_AUDIO_LEVEL, level);
        })),
    );
    sync_tray(state);
    result
}

fn stop_session_impl(state: &AppState) -> Result<SessionStatusPayload, String> {
    let result = state.controller.stop_session();
    sync_tray(state);
    result
}

fn toggle_session_impl(app: &AppHandle, state: &AppState) {
    if state.controller.status().state == SessionState::Listening {
        let _ = stop_session_impl(state);
    } else {
        let _ = start_session_impl(app, state, None, None, None, None);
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
        TRAY_TOGGLE_OVERLAY => {
            let next_visible = !state.overlay_visible.load(Ordering::SeqCst);
            let _ = set_overlay_visible_impl(app, &state, next_visible);
        }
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
        TRAY_QUIT => {
            let _ = stop_session_impl(&state);
            app.exit(0);
        }
        _ => {}
    }
}

fn handle_shortcut_action(app: &AppHandle, action: ShortcutAction) {
    let state = app.state::<AppState>();
    match action {
        ShortcutAction::ToggleSession => toggle_session_impl(app, &state),
        ShortcutAction::ToggleOverlay => {
            let next_visible = !state.overlay_visible.load(Ordering::SeqCst);
            let _ = set_overlay_visible_impl(app, &state, next_visible);
        }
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
    let saved = state.settings.update(settings)?;
    if let Some(win) = app.get_webview_window("main") {
        let _ = win.set_content_protected(saved.hide_from_screen_share);
    }
    let _ = app.emit(EVENT_SETTINGS_CHANGED, saved.clone());
    sync_tray(&state);
    Ok(saved)
}

#[tauri::command]
fn update_shortcuts(
    app: AppHandle,
    state: State<'_, AppState>,
    shortcuts: ShortcutSettings,
) -> Result<AppSettings, String> {
    let registrar = TauriShortcutRegistrar::new(&app);
    let applied = state.shortcuts.apply_shortcuts(&registrar, &shortcuts)?;
    let mut next = state.settings.get();
    next.shortcuts = applied;
    let saved = state.settings.update(next)?;
    let _ = app.emit(EVENT_SETTINGS_CHANGED, saved.clone());
    Ok(saved)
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
fn snap_window(
    app: AppHandle,
    state: State<'_, AppState>,
    preset: SnapPreset,
) -> Result<AppSettings, String> {
    let mut next = state.settings.get();
    next.snap_preset = preset;
    next.view_mode = ViewMode::CompactBar;
    *state.previous_view_mode.lock().unwrap() = ViewMode::CompactBar;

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

    let saved = state.settings.update(next)?;
    let _ = app.emit(EVENT_SETTINGS_CHANGED, saved.clone());
    sync_tray(&state);
    Ok(saved)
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

    let saved = state.settings.update(next)?;
    let _ = app.emit(EVENT_SETTINGS_CHANGED, saved.clone());
    Ok(saved)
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
    set_click_through_impl(&app, &state, locked)
}

#[tauri::command]
fn get_overlay_visible(state: State<'_, AppState>) -> bool {
    state.overlay_visible.load(Ordering::SeqCst)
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
    let mut next = state.settings.get();
    next.hide_from_screen_share = enabled;
    let saved = state.settings.update(next)?;
    let _ = app.emit(EVENT_SETTINGS_CHANGED, saved.clone());
    Ok(saved)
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
    start_session_impl(
        &app,
        &state,
        remote_source,
        local_source_enabled,
        local_source,
        context_words,
    )
}

#[tauri::command]
fn stop_session(state: State<'_, AppState>) -> Result<SessionStatusPayload, String> {
    stop_session_impl(&state)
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
            let settings = Arc::new(SettingsStore::load_or_default(settings_path));
            let initial_settings = settings.get();
            let initial_previous_mode = if initial_settings.view_mode == ViewMode::MiniPill {
                ViewMode::CompactBar
            } else {
                initial_settings.view_mode
            };
            let provider = Arc::new(CpalAudioDeviceProvider::new());
            let controller = Arc::new(SessionController::new(provider, models_dir));
            let shortcuts = Arc::new(ShortcutManager::new());

            let tray = TrayController::create(
                app.handle(),
                initial_settings.view_mode,
                |app_handle, menu_id| {
                    handle_tray_menu_event(app_handle, menu_id);
                },
            )
            .ok();

            let (bounds_tx, bounds_rx) = mpsc::channel::<WindowBounds>();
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
                        let mut next = debounced_settings.get();
                        if next.view_mode_bounds.get(next.view_mode) != Some(latest) {
                            next.view_mode_bounds.set(next.view_mode, latest);
                            let _ = debounced_settings.update(next);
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
                    let _ = state.bounds_tx.send(bounds);
                }
            }
        })
        .invoke_handler(tauri::generate_handler![
            list_audio_sources,
            get_settings,
            update_settings,
            update_shortcuts,
            set_view_mode,
            snap_window,
            set_sidebar_dock,
            get_click_through,
            set_click_through,
            get_overlay_visible,
            set_overlay_visible,
            set_content_protected,
            get_session_status,
            start_session,
            stop_session,
            copy_to_clipboard,
            open_archive_dir,
        ])
        .run(tauri::generate_context!())
        .expect("error while running TinyCaptions");
}
