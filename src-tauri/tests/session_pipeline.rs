use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use tinycaptions_lib::asr::{
    SessionController, SessionState, Speaker, StartSessionRequest, TranscriptUpdatePayload,
};
use tinycaptions_lib::audio::{
    AudioDeviceProvider, AudioSourceInfo, CaptureHandle, RawAudioChunk, DEFAULT_REMOTE_SOURCE,
};

struct FakeCaptureHandle {
    stopped: Arc<Mutex<bool>>,
    on_audio_slot: Arc<Mutex<Option<Box<dyn FnMut(RawAudioChunk) + Send>>>>,
}

impl Drop for FakeCaptureHandle {
    fn drop(&mut self) {
        *self.stopped.lock().unwrap() = true;
        *self.on_audio_slot.lock().unwrap() = None;
    }
}

impl CaptureHandle for FakeCaptureHandle {}

struct FakeAudioDeviceProvider {
    sources: Vec<AudioSourceInfo>,
    opened_sources: Arc<Mutex<Vec<String>>>,
    stopped_flags: Arc<Mutex<Vec<Arc<Mutex<bool>>>>>,
    active_callback: Arc<Mutex<Option<Box<dyn FnMut(RawAudioChunk) + Send>>>>,
}

impl FakeAudioDeviceProvider {
    fn new(sources: Vec<AudioSourceInfo>) -> Self {
        Self {
            sources,
            opened_sources: Arc::new(Mutex::new(Vec::new())),
            stopped_flags: Arc::new(Mutex::new(Vec::new())),
            active_callback: Arc::new(Mutex::new(None)),
        }
    }

    fn push_chunk(&self, chunk: RawAudioChunk) {
        let mut guard = self.active_callback.lock().unwrap();
        if let Some(cb) = guard.as_mut() {
            cb(chunk);
        }
    }
}

impl AudioDeviceProvider for FakeAudioDeviceProvider {
    fn list_audio_sources(&self) -> Result<Vec<AudioSourceInfo>, String> {
        Ok(self.sources.clone())
    }

    fn open_capture(
        &self,
        source_name: &str,
        on_audio: Box<dyn FnMut(RawAudioChunk) + Send>,
        _on_error: Box<dyn FnMut(String) + Send>,
    ) -> Result<Box<dyn CaptureHandle>, String> {
        if !self.sources.iter().any(|s| s.name == source_name) {
            return Err(format!("Audio Source not found: {source_name}"));
        }
        self.opened_sources
            .lock()
            .unwrap()
            .push(source_name.to_string());
        let stopped = Arc::new(Mutex::new(false));
        self.stopped_flags.lock().unwrap().push(Arc::clone(&stopped));
        *self.active_callback.lock().unwrap() = Some(on_audio);
        Ok(Box::new(FakeCaptureHandle {
            stopped,
            on_audio_slot: Arc::clone(&self.active_callback),
        }))
    }
}

fn models_dir() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("resources")
        .join("models")
}

/// Loads a 16-bit PCM mono 16 kHz WAV fixture and upsamples + interleaves it to
/// 48 kHz 2-channel stereo f32 (simulating BlackHole 2ch output).
fn load_fixture_as_48k_stereo(wav_path: &std::path::Path) -> Vec<f32> {
    let bytes = std::fs::read(wav_path).expect("fixture WAV should exist");
    // Locate "data" chunk in WAV header
    let mut pos = 12usize;
    let mut data_slice: Option<&[u8]> = None;
    while pos + 8 <= bytes.len() {
        let id = &bytes[pos..pos + 4];
        let size = u32::from_le_bytes([
            bytes[pos + 4],
            bytes[pos + 5],
            bytes[pos + 6],
            bytes[pos + 7],
        ]) as usize;
        pos += 8;
        if id == b"data" {
            data_slice = Some(&bytes[pos..pos.saturating_add(size).min(bytes.len())]);
            break;
        }
        pos = pos.saturating_add(size);
    }
    let pcm_bytes = data_slice.expect("WAV file should contain a data chunk");
    let mono_16k: Vec<f32> = pcm_bytes
        .chunks_exact(2)
        .map(|b| i16::from_le_bytes([b[0], b[1]]) as f32 / 32768.0)
        .collect();

    // Linearly upsample 16 kHz -> 48 kHz (3x) and duplicate to 2-channel stereo
    let mut stereo_48k = Vec::with_capacity(mono_16k.len() * 3 * 2);
    for i in 0..mono_16k.len() {
        let s0 = mono_16k[i];
        let s1 = if i + 1 < mono_16k.len() {
            mono_16k[i + 1]
        } else {
            s0
        };
        for step in 0..3 {
            let t = step as f32 / 3.0;
            let sample = s0 + (s1 - s0) * t;
            stereo_48k.push(sample); // L
            stereo_48k.push(sample); // R
        }
    }
    stereo_48k
}

#[test]
fn session_starts_idle_and_defaults_remote_source_to_blackhole_2ch() {
    let provider = Arc::new(FakeAudioDeviceProvider::new(vec![
        AudioSourceInfo {
            name: "Built-in Microphone".into(),
            is_default: true,
        },
        AudioSourceInfo {
            name: DEFAULT_REMOTE_SOURCE.into(),
            is_default: false,
        },
    ]));
    let opened = Arc::clone(&provider.opened_sources);
    let stopped_flags = Arc::clone(&provider.stopped_flags);

    let controller = SessionController::new(provider, models_dir());

    assert_eq!(controller.status().state, SessionState::Idle);
    assert!(opened.lock().unwrap().is_empty());

    let started = controller
        .start_session(
            StartSessionRequest::default(),
            Arc::new(|_| {}),
            Arc::new(|_| {}),
        )
        .expect("starting session should succeed");
    assert_eq!(started.state, SessionState::Listening);
    assert_eq!(
        started.remote_source.as_deref(),
        Some(DEFAULT_REMOTE_SOURCE)
    );
    assert_eq!(
        *opened.lock().unwrap(),
        vec![DEFAULT_REMOTE_SOURCE.to_string()]
    );

    let stopped = controller
        .stop_session()
        .expect("stopping session should succeed");
    assert_eq!(stopped.state, SessionState::Idle);
    assert!(*stopped_flags.lock().unwrap()[0].lock().unwrap());
}

#[test]
fn missing_remote_source_surfaces_error_status() {
    let provider = Arc::new(FakeAudioDeviceProvider::new(vec![AudioSourceInfo {
        name: "Built-in Microphone".into(),
        is_default: true,
    }]));
    let controller = SessionController::new(provider, models_dir());

    let err = controller
        .start_session(
            StartSessionRequest::default(),
            Arc::new(|_| {}),
            Arc::new(|_| {}),
        )
        .expect_err("starting without BlackHole 2ch should fail");

    assert!(err.contains(DEFAULT_REMOTE_SOURCE));
    assert_eq!(controller.status().state, SessionState::Error);
    assert!(controller
        .status()
        .error
        .as_deref()
        .unwrap_or("")
        .contains(DEFAULT_REMOTE_SOURCE));
}

#[test]
fn resamples_48khz_stereo_and_transcribes_english_others_captions_end_to_end() {
    let provider = Arc::new(FakeAudioDeviceProvider::new(vec![AudioSourceInfo {
        name: DEFAULT_REMOTE_SOURCE.into(),
        is_default: false,
    }]));
    let controller = SessionController::new(Arc::clone(&provider) as Arc<dyn AudioDeviceProvider>, models_dir());

    let updates: Arc<Mutex<Vec<TranscriptUpdatePayload>>> = Arc::new(Mutex::new(Vec::new()));
    let updates_cb = Arc::clone(&updates);

    controller
        .start_session(
            StartSessionRequest::default(),
            Arc::new(move |payload| {
                updates_cb.lock().unwrap().push(payload);
            }),
            Arc::new(|_| {}),
        )
        .expect("session should start");

    let fixture_path = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("tests")
        .join("fixtures")
        .join("hello_en.wav");
    let stereo_48k = load_fixture_as_48k_stereo(&fixture_path);

    // Feed 48 kHz 2-channel audio in 40 ms chunks (1920 frames * 2 channels = 3840 f32 samples)
    for chunk in stereo_48k.chunks(3840) {
        provider.push_chunk(RawAudioChunk {
            samples: chunk.to_vec(),
            sample_rate: 48_000,
            channels: 2,
        });
    }
    // Feed 0.5s trailing silence so VAD / end-of-utterance flushes cleanly
    for _ in 0..12 {
        provider.push_chunk(RawAudioChunk {
            samples: vec![0.0; 3840],
            sample_rate: 48_000,
            channels: 2,
        });
    }

    let stopped = controller.stop_session().expect("session should stop");
    assert_eq!(stopped.state, SessionState::Idle);

    let recorded = updates.lock().unwrap();
    assert!(
        !recorded.is_empty(),
        "expected at least one live Others transcript update"
    );

    let final_snapshot = controller.transcript_snapshot();
    let lower = final_snapshot.others_live.to_lowercase();
    assert!(
        lower.contains("hello") && lower.contains("meeting"),
        "expected English transcription of fixture ('Hello everyone, welcome to the meeting.'), got: {:?}",
        final_snapshot.others_live
    );
    assert!(
        final_snapshot
            .turns
            .iter()
            .all(|t| t.speaker == Speaker::Others),
        "all turns should be attributed to Others"
    );

    // Starting a second Session reuses the shared Models instance and resets prior transcript
    controller
        .start_session(
            StartSessionRequest::default(),
            Arc::new(|_| {}),
            Arc::new(|_| {}),
        )
        .expect("second session should start cleanly reusing shared Models");
    assert!(
        controller.transcript_snapshot().others_live.is_empty(),
        "new session should start with an empty transcript"
    );
    assert_eq!(
        controller.stop_session().expect("second stop should succeed").state,
        SessionState::Idle
    );
}

#[test]
fn multi_turn_session_keeps_live_slot_on_latest_turn_and_exposes_uncommitted_partial() {
    let provider = Arc::new(FakeAudioDeviceProvider::new(vec![AudioSourceInfo {
        name: DEFAULT_REMOTE_SOURCE.into(),
        is_default: false,
    }]));
    let controller = SessionController::new(
        Arc::clone(&provider) as Arc<dyn AudioDeviceProvider>,
        models_dir(),
    );

    let updates: Arc<Mutex<Vec<TranscriptUpdatePayload>>> = Arc::new(Mutex::new(Vec::new()));
    let updates_cb = Arc::clone(&updates);

    controller
        .start_session(
            StartSessionRequest::default(),
            Arc::new(move |payload| {
                updates_cb.lock().unwrap().push(payload);
            }),
            Arc::new(|_| {}),
        )
        .expect("session should start");

    let fixture_path = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("tests")
        .join("fixtures")
        .join("hello_en.wav");
    let stereo_48k = load_fixture_as_48k_stereo(&fixture_path);

    // Feed two utterances separated by 2.0s of silence so multiple turns commit
    for utterance_idx in 0..2 {
        for chunk in stereo_48k.chunks(3840) {
            provider.push_chunk(RawAudioChunk {
                samples: chunk.to_vec(),
                sample_rate: 48_000,
                channels: 2,
            });
        }
        let silence_chunks = if utterance_idx == 0 { 50 } else { 15 };
        for _ in 0..silence_chunks {
            provider.push_chunk(RawAudioChunk {
                samples: vec![0.0; 3840],
                sample_rate: 48_000,
                channels: 2,
            });
        }
    }

    let stopped = controller.stop_session().expect("session should stop");
    assert_eq!(stopped.state, SessionState::Idle);

    let recorded = updates.lock().unwrap();
    assert!(
        recorded.iter().any(|u| !u.others_partial.is_empty()),
        "expected at least one live update with non-empty others_partial"
    );

    let final_snapshot = controller.transcript_snapshot();
    assert!(
        final_snapshot.turns.len() >= 2,
        "expected multiple committed turns, got: {:?}",
        final_snapshot.turns
    );
    let last_turn = final_snapshot
        .turns
        .iter()
        .rev()
        .find(|t| t.speaker == Speaker::Others)
        .expect("expected at least one Others turn");
    assert_eq!(
        final_snapshot.others_live, last_turn.text,
        "others_live must show only the latest turn/partial, not all committed history"
    );
    assert!(
        final_snapshot.others_partial.is_empty(),
        "others_partial must be empty after session finalization"
    );
}

#[test]
fn emits_audio_level_notifications_in_unit_range_and_resets_on_stop() {
    let provider = Arc::new(FakeAudioDeviceProvider::new(vec![AudioSourceInfo {
        name: DEFAULT_REMOTE_SOURCE.into(),
        is_default: false,
    }]));
    let controller = SessionController::new(
        Arc::clone(&provider) as Arc<dyn AudioDeviceProvider>,
        models_dir(),
    );

    let levels: Arc<Mutex<Vec<tinycaptions_lib::asr::AudioLevelPayload>>> =
        Arc::new(Mutex::new(Vec::new()));
    let levels_cb = Arc::clone(&levels);

    controller
        .start_session_with_audio_level(
            StartSessionRequest::default(),
            Arc::new(|_| {}),
            Arc::new(|_| {}),
            Some(Arc::new(move |payload| {
                levels_cb.lock().unwrap().push(payload);
            })),
        )
        .expect("session should start");

    // Push a non-silent 16 kHz mono sine burst (0.5 amplitude)
    let samples: Vec<f32> = (0..1600)
        .map(|i| 0.5 * (2.0 * std::f32::consts::PI * 440.0 * i as f32 / 16_000.0).sin())
        .collect();
    provider.push_chunk(RawAudioChunk {
        samples,
        sample_rate: 16_000,
        channels: 1,
    });

    let stopped = controller.stop_session().expect("session should stop");
    assert_eq!(stopped.state, SessionState::Idle);

    let recorded = levels.lock().unwrap();
    assert!(
        recorded
            .iter()
            .any(|l| l.others > 0.1 && l.others <= 1.0 && l.you == 0.0),
        "expected non-zero Others audio level in (0.1, 1.0], got: {:?}",
        *recorded
    );
    let last = recorded.last().expect("expected final reset audio level");
    assert_eq!(last.others, 0.0);
    assert_eq!(last.you, 0.0);
}

#[test]
fn concurrent_start_session_prevents_toctou_duplicate_capture_streams() {
    struct SlowOpenProvider {
        open_count: Arc<std::sync::atomic::AtomicUsize>,
    }
    struct NoopHandle;
    impl CaptureHandle for NoopHandle {}

    impl AudioDeviceProvider for SlowOpenProvider {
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
            self.open_count
                .fetch_add(1, std::sync::atomic::Ordering::SeqCst);
            std::thread::sleep(std::time::Duration::from_millis(80));
            Ok(Box::new(NoopHandle))
        }
    }

    let open_count = Arc::new(std::sync::atomic::AtomicUsize::new(0));
    let provider = Arc::new(SlowOpenProvider {
        open_count: Arc::clone(&open_count),
    });
    let controller = Arc::new(SessionController::new(provider, models_dir()));

    let barrier = Arc::new(std::sync::Barrier::new(2));
    let mut handles = Vec::new();
    for _ in 0..2 {
        let ctrl = Arc::clone(&controller);
        let b = Arc::clone(&barrier);
        handles.push(std::thread::spawn(move || {
            b.wait();
            ctrl.start_session(
                StartSessionRequest::default(),
                Arc::new(|_| {}),
                Arc::new(|_| {}),
            )
        }));
    }

    let results: Vec<_> = handles
        .into_iter()
        .map(|h| h.join().expect("thread should not panic"))
        .collect();

    assert_eq!(
        open_count.load(std::sync::atomic::Ordering::SeqCst),
        1,
        "concurrent start_session calls must open capture only once"
    );
    assert!(
        results.iter().any(|r| r.is_ok()),
        "at least one concurrent start_session call should succeed"
    );

    let _ = controller.stop_session();
}
