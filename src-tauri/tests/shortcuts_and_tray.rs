use std::collections::HashSet;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::{SystemTime, UNIX_EPOCH};
use tinycaptions_lib::asr::{SessionController, SessionState, StartSessionRequest};
use tinycaptions_lib::audio::{
    AudioDeviceProvider, AudioSourceInfo, CaptureHandle, RawAudioChunk, DEFAULT_REMOTE_SOURCE,
};
use tinycaptions_lib::settings::{
    AppSettings, SettingsStore, ShortcutSettings, ViewMode, DEFAULT_SHORTCUT_TOGGLE_MINI_PILL,
    DEFAULT_SHORTCUT_TOGGLE_OVERLAY, DEFAULT_SHORTCUT_TOGGLE_SESSION,
    DEFAULT_SHORTCUT_UNLOCK_CLICK_THROUGH,
};
use tinycaptions_lib::shortcuts::{ShortcutAction, ShortcutManager, ShortcutRegistrar};
use tinycaptions_lib::tray::{TrayMenuSnapshot, TrayState};

fn temp_settings_path(name: &str) -> PathBuf {
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_nanos();
    std::env::temp_dir()
        .join(format!("tinycaptions-shortcuts-test-{name}-{nanos}"))
        .join("settings.json")
}

struct FakeShortcutRegistrar {
    registered: Mutex<HashSet<String>>,
    fail_on: Mutex<HashSet<String>>,
}

impl FakeShortcutRegistrar {
    fn new() -> Self {
        Self {
            registered: Mutex::new(HashSet::new()),
            fail_on: Mutex::new(HashSet::new()),
        }
    }

    fn fail_register_for(&self, shortcut: &str) {
        self.fail_on.lock().unwrap().insert(shortcut.to_string());
    }

    fn registered_list(&self) -> HashSet<String> {
        self.registered.lock().unwrap().clone()
    }
}

impl ShortcutRegistrar for FakeShortcutRegistrar {
    fn register(&self, shortcut: &str) -> Result<(), String> {
        if self.fail_on.lock().unwrap().contains(shortcut) {
            return Err(format!("shortcut already reserved by OS: {shortcut}"));
        }
        let mut reg = self.registered.lock().unwrap();
        if !reg.insert(shortcut.to_string()) {
            return Err(format!("shortcut already registered: {shortcut}"));
        }
        Ok(())
    }

    fn unregister(&self, shortcut: &str) -> Result<(), String> {
        self.registered.lock().unwrap().remove(shortcut);
        Ok(())
    }
}

#[test]
fn settings_store_defaults_and_persists_global_shortcuts_with_legacy_fallback() {
    let path = temp_settings_path("shortcut-roundtrip");

    let store = SettingsStore::load_or_default(path.clone());
    let defaults = store.get();
    assert_eq!(
        defaults.shortcuts.toggle_session,
        DEFAULT_SHORTCUT_TOGGLE_SESSION
    );
    assert_eq!(
        defaults.shortcuts.toggle_overlay,
        DEFAULT_SHORTCUT_TOGGLE_OVERLAY
    );
    assert_eq!(
        defaults.shortcuts.toggle_mini_pill,
        DEFAULT_SHORTCUT_TOGGLE_MINI_PILL
    );
    assert_eq!(
        defaults.shortcuts.unlock_click_through,
        DEFAULT_SHORTCUT_UNLOCK_CLICK_THROUGH
    );

    let updated = AppSettings {
        shortcuts: ShortcutSettings {
            toggle_session: "CommandOrControl+Alt+L".into(),
            toggle_overlay: "CommandOrControl+Alt+H".into(),
            toggle_mini_pill: "CommandOrControl+Alt+M".into(),
            unlock_click_through: "CommandOrControl+Alt+U".into(),
        },
        ..defaults
    };
    let saved = store.update(updated.clone()).expect("save should succeed");
    assert_eq!(saved.shortcuts, updated.shortcuts);

    let reloaded = SettingsStore::load_or_default(path.clone()).get();
    assert_eq!(reloaded.shortcuts, updated.shortcuts);

    // Legacy JSON without shortcuts field falls back to defaults cleanly
    std::fs::write(
        &path,
        r#"{
            "remoteSource": "BlackHole 2ch",
            "fontSize": 18
        }"#,
    )
    .expect("write legacy settings");
    let legacy = SettingsStore::load_or_default(path.clone()).get();
    assert_eq!(legacy.shortcuts, ShortcutSettings::default());

    let _ = std::fs::remove_dir_all(path.parent().unwrap());
}

#[test]
fn shortcut_manager_registers_defaults_normalizes_aliases_detects_conflicts_and_rolls_back_on_failure() {
    let registrar = FakeShortcutRegistrar::new();
    let manager = ShortcutManager::new();

    // Register defaults cleanly
    let applied = manager
        .apply_shortcuts(&registrar, &ShortcutSettings::default())
        .expect("default shortcuts should register cleanly");
    assert_eq!(applied, ShortcutSettings::default());
    assert_eq!(registrar.registered_list().len(), 4);
    assert_eq!(
        manager.action_for_shortcut_str(DEFAULT_SHORTCUT_TOGGLE_SESSION),
        Some(ShortcutAction::ToggleSession)
    );
    assert_eq!(
        manager.action_for_shortcut_str(DEFAULT_SHORTCUT_TOGGLE_OVERLAY),
        Some(ShortcutAction::ToggleOverlay)
    );
    assert_eq!(
        manager.action_for_shortcut_str(DEFAULT_SHORTCUT_TOGGLE_MINI_PILL),
        Some(ShortcutAction::ToggleMiniPill)
    );
    assert_eq!(
        manager.action_for_shortcut_str(DEFAULT_SHORTCUT_UNLOCK_CLICK_THROUGH),
        Some(ShortcutAction::UnlockClickThrough)
    );

    // Customizing with macOS-friendly aliases normalizes cleanly and unregisters old bindings
    let custom = ShortcutSettings {
        toggle_session: "Cmd+Alt+L".into(),
        toggle_overlay: "Command+Alt+H".into(),
        toggle_mini_pill: "CmdOrCtrl+Alt+M".into(),
        unlock_click_through: "CommandOrControl+Alt+U".into(),
    };
    let normalized = manager
        .apply_shortcuts(&registrar, &custom)
        .expect("custom shortcuts should register cleanly");
    assert_eq!(normalized.toggle_session, "CommandOrControl+Alt+L");
    assert_eq!(normalized.toggle_overlay, "CommandOrControl+Alt+H");
    assert_eq!(normalized.toggle_mini_pill, "CommandOrControl+Alt+M");
    assert_eq!(normalized.unlock_click_through, "CommandOrControl+Alt+U");
    assert!(registrar.registered_list().contains("CommandOrControl+Alt+L"));
    assert!(!registrar
        .registered_list()
        .contains(DEFAULT_SHORTCUT_TOGGLE_SESSION));

    // Reject duplicate shortcuts across two actions without disturbing active bindings
    let duplicate = ShortcutSettings {
        toggle_session: "CommandOrControl+Shift+K".into(),
        toggle_overlay: "Cmd+Shift+K".into(),
        toggle_mini_pill: "CommandOrControl+Shift+M".into(),
        unlock_click_through: "CommandOrControl+Shift+U".into(),
    };
    let dup_err = manager
        .apply_shortcuts(&registrar, &duplicate)
        .expect_err("duplicate shortcuts must be rejected");
    assert!(
        dup_err.to_lowercase().contains("conflict")
            || dup_err.to_lowercase().contains("duplicate"),
        "expected conflict error, got: {dup_err}"
    );
    assert!(registrar.registered_list().contains("CommandOrControl+Alt+L"));

    // Reject unmodified key (no Ctrl/Cmd/Alt/Shift modifier)
    let unmodified = ShortcutSettings {
        toggle_session: "KeyL".into(),
        ..normalized.clone()
    };
    let unmod_err = manager
        .apply_shortcuts(&registrar, &unmodified)
        .expect_err("unmodified shortcut must be rejected");
    assert!(
        unmod_err.to_lowercase().contains("modifier"),
        "expected modifier error, got: {unmod_err}"
    );

    // OS conflict during registration rolls back to previous working shortcuts
    registrar.fail_register_for("CommandOrControl+Shift+P");
    let os_conflict = ShortcutSettings {
        toggle_session: "CommandOrControl+Shift+J".into(),
        toggle_overlay: "CommandOrControl+Shift+P".into(),
        toggle_mini_pill: "CommandOrControl+Shift+N".into(),
        unlock_click_through: "CommandOrControl+Shift+B".into(),
    };
    let os_err = manager
        .apply_shortcuts(&registrar, &os_conflict)
        .expect_err("OS-reserved shortcut must fail");
    assert!(os_err.contains("CommandOrControl+Shift+P"));
    // Rolled back: previous shortcuts are still registered, failed batch is not
    assert!(registrar.registered_list().contains("CommandOrControl+Alt+L"));
    assert!(registrar.registered_list().contains("CommandOrControl+Alt+H"));
    assert!(!registrar
        .registered_list()
        .contains("CommandOrControl+Shift+J"));
}

struct DummyCaptureHandle;
impl CaptureHandle for DummyCaptureHandle {}

struct StubAudioDeviceProvider;
impl AudioDeviceProvider for StubAudioDeviceProvider {
    fn list_audio_sources(&self) -> Result<Vec<AudioSourceInfo>, String> {
        Ok(vec![AudioSourceInfo {
            name: DEFAULT_REMOTE_SOURCE.into(),
            is_default: false,
        }])
    }

    fn open_capture(
        &self,
        _source_name: &str,
        _on_audio: Box<dyn FnMut(RawAudioChunk) + Send>,
        _on_error: Box<dyn FnMut(String) + Send>,
    ) -> Result<Box<dyn CaptureHandle>, String> {
        Ok(Box::new(DummyCaptureHandle))
    }
}

#[test]
fn tray_menu_snapshot_reflects_listening_visibility_view_mode_and_click_through_without_stopping_session() {
    let models_dir = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("resources")
        .join("models");
    let controller = SessionController::new(Arc::new(StubAudioDeviceProvider), models_dir);

    // Idle, visible, Compact Bar, unlocked
    let idle_snap = TrayMenuSnapshot::from_state(TrayState {
        is_listening: false,
        overlay_visible: true,
        view_mode: ViewMode::CompactBar,
        click_through: false,
    });
    assert_eq!(idle_snap.session_label, "Start Session");
    assert_eq!(idle_snap.overlay_label, "Hide Caption Overlay");
    assert_eq!(idle_snap.tooltip, "TinyCaptions — Idle");
    assert_eq!(idle_snap.title_indicator, "");
    assert!(!idle_snap.unlock_enabled);
    assert_eq!(idle_snap.active_view_mode, ViewMode::CompactBar);

    // Start Session
    let started = controller
        .start_session(
            StartSessionRequest {
                remote_source: Some(DEFAULT_REMOTE_SOURCE.into()),
                ..StartSessionRequest::default()
            },
            Arc::new(|_| {}),
            Arc::new(|_| {}),
        )
        .expect("session should start");
    assert_eq!(started.state, SessionState::Listening);

    // Hide Caption Overlay & lock click-through while Session is listening
    let hidden_listening = TrayMenuSnapshot::from_state(TrayState {
        is_listening: true,
        overlay_visible: false,
        view_mode: ViewMode::MiniPill,
        click_through: true,
    });
    assert_eq!(hidden_listening.session_label, "Stop Session");
    assert_eq!(hidden_listening.overlay_label, "Show Caption Overlay");
    assert_eq!(hidden_listening.tooltip, "TinyCaptions — Listening");
    assert_eq!(hidden_listening.title_indicator, "●");
    assert!(hidden_listening.unlock_enabled);
    assert_eq!(hidden_listening.active_view_mode, ViewMode::MiniPill);

    // Active Session remains listening when overlay is hidden
    assert_eq!(controller.status().state, SessionState::Listening);

    let stopped = controller.stop_session().expect("session should stop");
    assert_eq!(stopped.state, SessionState::Idle);
}
