use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::{SystemTime, UNIX_EPOCH};
use tinycaptions_lib::asr::{SessionController, SessionState, StartSessionRequest};
use tinycaptions_lib::audio::{
    resolve_default_local_source, AudioDeviceProvider, AudioSourceInfo, CaptureHandle,
    RawAudioChunk, DEFAULT_REMOTE_SOURCE,
};
use tinycaptions_lib::settings::{AppSettings, SettingsStore};

struct DummyCaptureHandle;
impl CaptureHandle for DummyCaptureHandle {}

struct DynamicFakeAudioDeviceProvider {
    sources: Arc<Mutex<Vec<AudioSourceInfo>>>,
    opened_sources: Arc<Mutex<Vec<String>>>,
}

impl DynamicFakeAudioDeviceProvider {
    fn new(initial: Vec<AudioSourceInfo>) -> Self {
        Self {
            sources: Arc::new(Mutex::new(initial)),
            opened_sources: Arc::new(Mutex::new(Vec::new())),
        }
    }

    fn set_sources(&self, next: Vec<AudioSourceInfo>) {
        *self.sources.lock().unwrap() = next;
    }
}

impl AudioDeviceProvider for DynamicFakeAudioDeviceProvider {
    fn list_audio_sources(&self) -> Result<Vec<AudioSourceInfo>, String> {
        Ok(self.sources.lock().unwrap().clone())
    }

    fn open_capture(
        &self,
        source_name: &str,
        _on_audio: Box<dyn FnMut(RawAudioChunk) + Send>,
        _on_error: Box<dyn FnMut(String) + Send>,
    ) -> Result<Box<dyn CaptureHandle>, String> {
        let sources = self.sources.lock().unwrap();
        if !sources.iter().any(|s| s.name == source_name) {
            return Err(format!("Audio Source not found: {source_name}"));
        }
        self.opened_sources
            .lock()
            .unwrap()
            .push(source_name.to_string());
        Ok(Box::new(DummyCaptureHandle))
    }
}

fn models_dir() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("resources")
        .join("models")
}

fn temp_settings_path(name: &str) -> PathBuf {
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_nanos();
    std::env::temp_dir()
        .join(format!("tinycaptions-test-{name}-{nanos}"))
        .join("settings.json")
}

#[test]
fn settings_store_defaults_and_round_trips_across_restarts() {
    let path = temp_settings_path("roundtrip");

    // First launch: no file on disk -> sensible defaults
    let store = SettingsStore::load_or_default(path.clone());
    let initial = store.get();
    assert_eq!(initial.remote_source, DEFAULT_REMOTE_SOURCE);
    assert!(!initial.local_source_enabled);
    assert_eq!(initial.local_source, None);
    assert!(initial.show_you_in_compact_bar);
    assert!(initial.context_words.is_empty());
    assert_eq!(initial.font_size, 18);
    assert!((initial.background_opacity - 0.86).abs() < 0.001);
    assert!(
        initial.archive_dir.ends_with("Documents/TinyCaptions")
            || initial.archive_dir.ends_with("Documents\\TinyCaptions"),
        "default archive_dir should point to Documents/TinyCaptions, got: {}",
        initial.archive_dir
    );
    assert!(initial.save_audio_wav);

    // Update settings including Local Source, Show You in Compact Bar, archive settings, and whitespace in context words
    let saved = store
        .update(AppSettings {
            remote_source: "RODE NT-USB".into(),
            local_source_enabled: true,
            local_source: Some("  Wired Hands-Free Headset  ".into()),
            show_you_in_compact_bar: false,
            context_words: vec![
                " TinyCaptions ".into(),
                "".into(),
                "BlackHole".into(),
                "TinyCaptions".into(),
            ],
            font_size: 24,
            background_opacity: 0.72,
            archive_dir: "  /tmp/my-session-archives  ".into(),
            save_audio_wav: false,
            ..AppSettings::default()
        })
        .expect("updating settings should persist to disk");

    assert_eq!(saved.remote_source, "RODE NT-USB");
    assert!(saved.local_source_enabled);
    assert_eq!(
        saved.local_source.as_deref(),
        Some("Wired Hands-Free Headset")
    );
    assert!(!saved.show_you_in_compact_bar);
    assert_eq!(saved.context_words, vec!["TinyCaptions", "BlackHole"]);
    assert_eq!(saved.font_size, 24);
    assert!((saved.background_opacity - 0.72).abs() < 0.001);
    assert_eq!(saved.archive_dir, "/tmp/my-session-archives");
    assert!(!saved.save_audio_wav);
    assert!(path.exists(), "settings file should be created on disk");

    // Simulate application restart by loading a fresh store from the same path
    let restored_store = SettingsStore::load_or_default(path.clone());
    let restored = restored_store.get();
    assert_eq!(restored, saved);

    let _ = std::fs::remove_dir_all(path.parent().unwrap());
}

#[test]
fn refreshes_audio_sources_dynamically_and_applies_context_words_to_new_session() {
    let provider = Arc::new(DynamicFakeAudioDeviceProvider::new(vec![
        AudioSourceInfo {
            name: DEFAULT_REMOTE_SOURCE.into(),
            is_default: false,
        },
    ]));
    let controller = SessionController::new(
        Arc::clone(&provider) as Arc<dyn AudioDeviceProvider>,
        models_dir(),
    );

    let initial_sources = controller
        .provider()
        .list_audio_sources()
        .expect("listing initial sources should succeed");
    assert_eq!(initial_sources.len(), 1);

    // Hot-plug a new wired hands-free headset
    provider.set_sources(vec![
        AudioSourceInfo {
            name: DEFAULT_REMOTE_SOURCE.into(),
            is_default: false,
        },
        AudioSourceInfo {
            name: "Wired Hands-Free Headset".into(),
            is_default: true,
        },
    ]);

    let refreshed_sources = controller
        .provider()
        .list_audio_sources()
        .expect("listing refreshed sources should succeed");
    assert_eq!(refreshed_sources.len(), 2);
    assert!(refreshed_sources
        .iter()
        .any(|s| s.name == "Wired Hands-Free Headset"));

    // Start a Session with the switched Remote Source and Context Words
    let started = controller
        .start_session(
            StartSessionRequest {
                remote_source: Some("Wired Hands-Free Headset".into()),
                local_source_enabled: false,
                local_source: None,
                context_words: vec![
                    " TinyCaptions ".into(),
                    "BlackHole".into(),
                    "".into(),
                    "Kubernetes".into(),
                ],
                ..Default::default()
            },
            Arc::new(|_| {}),
            Arc::new(|_| {}),
        )
        .expect("session should start with switched source and context words");

    assert_eq!(started.state, SessionState::Listening);
    assert_eq!(
        started.remote_source.as_deref(),
        Some("Wired Hands-Free Headset")
    );
    assert_eq!(
        *provider.opened_sources.lock().unwrap(),
        vec!["Wired Hands-Free Headset".to_string()]
    );
    assert_eq!(
        controller.applied_context_words(),
        vec!["TinyCaptions", "BlackHole", "Kubernetes"]
    );

    let stopped = controller.stop_session().expect("session should stop");
    assert_eq!(stopped.state, SessionState::Idle);
}

#[test]
fn resolves_default_non_loopback_local_source() {
    let sources_with_usb_default = vec![
        AudioSourceInfo {
            name: DEFAULT_REMOTE_SOURCE.into(),
            is_default: false,
        },
        AudioSourceInfo {
            name: "Built-in Microphone".into(),
            is_default: false,
        },
        AudioSourceInfo {
            name: "RODE NT-USB".into(),
            is_default: true,
        },
    ];
    assert_eq!(
        resolve_default_local_source(&sources_with_usb_default, DEFAULT_REMOTE_SOURCE).as_deref(),
        Some("RODE NT-USB")
    );

    // If OS default is BlackHole loopback, fall back to first non-loopback input
    let sources_with_loopback_default = vec![
        AudioSourceInfo {
            name: DEFAULT_REMOTE_SOURCE.into(),
            is_default: true,
        },
        AudioSourceInfo {
            name: "Wired Hands-Free Headset".into(),
            is_default: false,
        },
    ];
    assert_eq!(
        resolve_default_local_source(&sources_with_loopback_default, DEFAULT_REMOTE_SOURCE)
            .as_deref(),
        Some("Wired Hands-Free Headset")
    );

    // Only loopback present -> None
    let only_loopback = vec![AudioSourceInfo {
        name: DEFAULT_REMOTE_SOURCE.into(),
        is_default: true,
    }];
    assert_eq!(
        resolve_default_local_source(&only_loopback, DEFAULT_REMOTE_SOURCE),
        None
    );
}

#[test]
fn settings_store_writes_atomically_via_temp_file_rename_without_leaving_stray_files() {
    let path = temp_settings_path("atomic");
    let store = SettingsStore::load_or_default(path.clone());

    store
        .update(AppSettings {
            font_size: 20,
            ..AppSettings::default()
        })
        .expect("initial write should succeed");

    #[cfg(unix)]
    let first_ino = {
        use std::os::unix::fs::MetadataExt;
        std::fs::metadata(&path).unwrap().ino()
    };

    store
        .update(AppSettings {
            font_size: 22,
            ..AppSettings::default()
        })
        .expect("second write should succeed");

    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        let second_ino = std::fs::metadata(&path).unwrap().ino();
        assert_ne!(
            first_ino, second_ino,
            "atomic write must replace settings.json via rename rather than truncating in place"
        );
    }

    let entries: Vec<_> = std::fs::read_dir(path.parent().unwrap())
        .unwrap()
        .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
        .collect();
    assert_eq!(
        entries,
        vec!["settings.json"],
        "no temporary files should remain after atomic settings write"
    );

    let reloaded = SettingsStore::load_or_default(path.clone()).get();
    assert_eq!(reloaded.font_size, 22);

    let _ = std::fs::remove_dir_all(path.parent().unwrap());
}
