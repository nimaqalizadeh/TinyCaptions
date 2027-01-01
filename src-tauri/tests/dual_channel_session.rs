use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use tinycaptions_lib::asr::{
    SessionController, SessionState, Speaker, StartSessionRequest, TranscriptUpdatePayload,
};
use tinycaptions_lib::audio::{
    AudioDeviceProvider, AudioSourceInfo, CaptureHandle, RawAudioChunk, DEFAULT_REMOTE_SOURCE,
};

struct DualFakeCaptureHandle {
    source_name: String,
    stopped: Arc<Mutex<bool>>,
    callbacks: Arc<Mutex<HashMap<String, Box<dyn FnMut(RawAudioChunk) + Send>>>>,
    error_callbacks: Arc<Mutex<HashMap<String, Box<dyn FnMut(String) + Send>>>>,
}

impl Drop for DualFakeCaptureHandle {
    fn drop(&mut self) {
        *self.stopped.lock().unwrap() = true;
        self.callbacks.lock().unwrap().remove(&self.source_name);
        self.error_callbacks.lock().unwrap().remove(&self.source_name);
    }
}

impl CaptureHandle for DualFakeCaptureHandle {}

struct DualFakeAudioDeviceProvider {
    sources: Vec<AudioSourceInfo>,
    open_errors: Arc<Mutex<HashMap<String, String>>>,
    opened_sources: Arc<Mutex<Vec<String>>>,
    stopped_flags: Arc<Mutex<HashMap<String, Arc<Mutex<bool>>>>>,
    callbacks: Arc<Mutex<HashMap<String, Box<dyn FnMut(RawAudioChunk) + Send>>>>,
    error_callbacks: Arc<Mutex<HashMap<String, Box<dyn FnMut(String) + Send>>>>,
}

impl DualFakeAudioDeviceProvider {
    fn new(sources: Vec<AudioSourceInfo>) -> Self {
        Self {
            sources,
            open_errors: Arc::new(Mutex::new(HashMap::new())),
            opened_sources: Arc::new(Mutex::new(Vec::new())),
            stopped_flags: Arc::new(Mutex::new(HashMap::new())),
            callbacks: Arc::new(Mutex::new(HashMap::new())),
            error_callbacks: Arc::new(Mutex::new(HashMap::new())),
        }
    }

    fn set_open_error(&self, source_name: &str, err: &str) {
        self.open_errors
            .lock()
            .unwrap()
            .insert(source_name.to_string(), err.to_string());
    }

    fn push_chunk(&self, source_name: &str, chunk: RawAudioChunk) {
        let mut guard = self.callbacks.lock().unwrap();
        if let Some(cb) = guard.get_mut(source_name) {
            cb(chunk);
        }
    }

    fn emit_error(&self, source_name: &str, err: &str) {
        let mut guard = self.error_callbacks.lock().unwrap();
        if let Some(cb) = guard.get_mut(source_name) {
            cb(err.to_string());
        }
    }
}

impl AudioDeviceProvider for DualFakeAudioDeviceProvider {
    fn list_audio_sources(&self) -> Result<Vec<AudioSourceInfo>, String> {
        Ok(self.sources.clone())
    }

    fn open_capture(
        &self,
        source_name: &str,
        on_audio: Box<dyn FnMut(RawAudioChunk) + Send>,
        on_error: Box<dyn FnMut(String) + Send>,
    ) -> Result<Box<dyn CaptureHandle>, String> {
        if let Some(err) = self.open_errors.lock().unwrap().get(source_name) {
            return Err(err.clone());
        }
        if !self.sources.iter().any(|s| s.name == source_name) {
            return Err(format!("Audio Source not found: {source_name}"));
        }
        self.opened_sources
            .lock()
            .unwrap()
            .push(source_name.to_string());
        let stopped = Arc::new(Mutex::new(false));
        self.stopped_flags
            .lock()
            .unwrap()
            .insert(source_name.to_string(), Arc::clone(&stopped));
        self.callbacks
            .lock()
            .unwrap()
            .insert(source_name.to_string(), on_audio);
        self.error_callbacks
            .lock()
            .unwrap()
            .insert(source_name.to_string(), on_error);
        Ok(Box::new(DualFakeCaptureHandle {
            source_name: source_name.to_string(),
            stopped,
            callbacks: Arc::clone(&self.callbacks),
            error_callbacks: Arc::clone(&self.error_callbacks),
        }))
    }
}

fn models_dir() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("resources")
        .join("models")
}

fn load_fixture_mono_16k(wav_path: &Path) -> Vec<f32> {
    let bytes = std::fs::read(wav_path).expect("fixture WAV should exist");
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
    pcm_bytes
        .chunks_exact(2)
        .map(|b| i16::from_le_bytes([b[0], b[1]]) as f32 / 32768.0)
        .collect()
}

fn upsample_16k_mono_to_48k_stereo(mono_16k: &[f32]) -> Vec<f32> {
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
            stereo_48k.push(sample);
            stereo_48k.push(sample);
        }
    }
    stereo_48k
}

#[test]
fn dual_channel_session_runs_independent_others_and_you_without_interference_and_merges_turns_chronologically()
{
    let provider = Arc::new(DualFakeAudioDeviceProvider::new(vec![
        AudioSourceInfo {
            name: DEFAULT_REMOTE_SOURCE.into(),
            is_default: false,
        },
        AudioSourceInfo {
            name: "RODE NT-USB".into(),
            is_default: true,
        },
    ]));
    let controller = SessionController::new(
        Arc::clone(&provider) as Arc<dyn AudioDeviceProvider>,
        models_dir(),
    );

    let updates: Arc<Mutex<Vec<TranscriptUpdatePayload>>> = Arc::new(Mutex::new(Vec::new()));
    let updates_cb = Arc::clone(&updates);

    let started = controller
        .start_session(
            StartSessionRequest {
                remote_source: Some(DEFAULT_REMOTE_SOURCE.into()),
                local_source_enabled: true,
                local_source: None, // should auto-resolve to system default non-loopback: RODE NT-USB
                context_words: vec!["TinyCaptions".into()],
                ..Default::default()
            },
            Arc::new(move |payload| {
                updates_cb.lock().unwrap().push(payload);
            }),
            Arc::new(|_| {}),
        )
        .expect("dual-channel session should start");

    assert_eq!(started.state, SessionState::Listening);
    assert_eq!(
        started.remote_source.as_deref(),
        Some(DEFAULT_REMOTE_SOURCE)
    );
    assert_eq!(started.local_source.as_deref(), Some("RODE NT-USB"));
    assert_eq!(
        controller.models_load_count(),
        1,
        "dual sessions must share a single loaded tinyasr::Models instance"
    );

    let fixture_path = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("tests")
        .join("fixtures")
        .join("hello_en.wav");
    let mono_16k = load_fixture_mono_16k(&fixture_path);

    // You starts at t=0.0s (16 kHz mono) + 0.6s trailing silence
    let mut you_pcm = mono_16k.clone();
    you_pcm.extend(vec![0.0; 16_000 * 6 / 10]);

    // Others starts at t=1.0s (overlapping You!) in 48 kHz stereo + 0.6s trailing silence
    let mut others_mono = vec![0.0; 16_000];
    others_mono.extend_from_slice(&mono_16k);
    others_mono.extend(vec![0.0; 16_000 * 6 / 10]);
    let others_stereo_48k = upsample_16k_mono_to_48k_stereo(&others_mono);

    let you_chunks: Vec<&[f32]> = you_pcm.chunks(640).collect(); // 40ms @ 16k mono
    let others_chunks: Vec<&[f32]> = others_stereo_48k.chunks(3840).collect(); // 40ms @ 48k stereo
    let total_steps = you_chunks.len().max(others_chunks.len());

    for step in 0..total_steps {
        if let Some(chunk) = you_chunks.get(step) {
            provider.push_chunk(
                "RODE NT-USB",
                RawAudioChunk {
                    samples: chunk.to_vec(),
                    sample_rate: 16_000,
                    channels: 1,
                },
            );
        }
        if let Some(chunk) = others_chunks.get(step) {
            provider.push_chunk(
                DEFAULT_REMOTE_SOURCE,
                RawAudioChunk {
                    samples: chunk.to_vec(),
                    sample_rate: 48_000,
                    channels: 2,
                },
            );
        }
    }

    let stopped = controller.stop_session().expect("session should stop");
    assert_eq!(stopped.state, SessionState::Idle);
    assert_eq!(stopped.local_source, None);

    // Verify both capture handles were stopped cleanly
    let flags = provider.stopped_flags.lock().unwrap();
    assert!(*flags[DEFAULT_REMOTE_SOURCE].lock().unwrap());
    assert!(*flags["RODE NT-USB"].lock().unwrap());

    // Verify non-interfering live slots: once a speaker has live text, updates from the other speaker never clear it
    let recorded = updates.lock().unwrap();
    assert!(!recorded.is_empty());
    let mut saw_others = false;
    let mut saw_you = false;
    for payload in recorded.iter() {
        if !payload.others_live.is_empty() {
            saw_others = true;
        } else if saw_others {
            panic!("Others live slot was cleared while You was active");
        }
        if !payload.you_live.is_empty() {
            saw_you = true;
        } else if saw_you {
            panic!("You live slot was cleared while Others was active");
        }
    }
    assert!(saw_others && saw_you);

    let final_snapshot = controller.transcript_snapshot();
    assert!(
        final_snapshot.others_live.to_lowercase().contains("hello")
            && final_snapshot.others_live.to_lowercase().contains("meeting"),
        "expected Others live captions, got: {:?}",
        final_snapshot.others_live
    );
    assert!(
        final_snapshot.you_live.to_lowercase().contains("hello")
            && final_snapshot.you_live.to_lowercase().contains("meeting"),
        "expected You live captions, got: {:?}",
        final_snapshot.you_live
    );

    let first_you = final_snapshot
        .turns
        .iter()
        .find(|t| t.speaker == Speaker::You)
        .expect("expected finalized You turn");
    let first_others = final_snapshot
        .turns
        .iter()
        .find(|t| t.speaker == Speaker::Others)
        .expect("expected finalized Others turn");

    assert!(
        first_you.start < first_others.start,
        "expected You (t=0s) to precede Others (t=1s), got you={} others={}",
        first_you.start,
        first_others.start
    );
    for pair in final_snapshot.turns.windows(2) {
        assert!(
            pair[0].start <= pair[1].start,
            "turns must be sorted chronologically: {:?} vs {:?}",
            pair[0],
            pair[1]
        );
    }
    assert_eq!(controller.models_load_count(), 1);
}

#[test]
fn permission_denied_local_source_cleans_up_remote_and_surfaces_error() {
    let provider = Arc::new(DualFakeAudioDeviceProvider::new(vec![
        AudioSourceInfo {
            name: DEFAULT_REMOTE_SOURCE.into(),
            is_default: false,
        },
        AudioSourceInfo {
            name: "RODE NT-USB".into(),
            is_default: true,
        },
    ]));
    provider.set_open_error(
        "RODE NT-USB",
        "Permission denied for Audio Source RODE NT-USB. Grant Microphone access in System Settings.",
    );

    let controller = SessionController::new(
        Arc::clone(&provider) as Arc<dyn AudioDeviceProvider>,
        models_dir(),
    );

    let err = controller
        .start_session(
            StartSessionRequest {
                remote_source: Some(DEFAULT_REMOTE_SOURCE.into()),
                local_source_enabled: true,
                local_source: Some("RODE NT-USB".into()),
                context_words: Vec::new(),
                ..Default::default()
            },
            Arc::new(|_| {}),
            Arc::new(|_| {}),
        )
        .expect_err("permission-denied Local Source should fail start_session");

    assert!(err.contains("RODE NT-USB"));
    assert!(err.to_lowercase().contains("permission"));
    assert_eq!(controller.status().state, SessionState::Error);
    assert!(controller
        .status()
        .error
        .as_deref()
        .unwrap_or("")
        .contains("RODE NT-USB"));

    // Remote capture handle must have been cleaned up (not leaked)
    let flags = provider.stopped_flags.lock().unwrap();
    assert!(*flags[DEFAULT_REMOTE_SOURCE].lock().unwrap());
}

#[test]
fn mid_session_disconnect_surfaces_clear_error_and_allows_recovery() {
    let provider = Arc::new(DualFakeAudioDeviceProvider::new(vec![
        AudioSourceInfo {
            name: DEFAULT_REMOTE_SOURCE.into(),
            is_default: false,
        },
        AudioSourceInfo {
            name: "Backup Loopback".into(),
            is_default: false,
        },
        AudioSourceInfo {
            name: "RODE NT-USB".into(),
            is_default: true,
        },
    ]));
    let controller = SessionController::new(
        Arc::clone(&provider) as Arc<dyn AudioDeviceProvider>,
        models_dir(),
    );

    let statuses = Arc::new(Mutex::new(Vec::new()));
    let statuses_cb = Arc::clone(&statuses);

    controller
        .start_session(
            StartSessionRequest {
                remote_source: Some(DEFAULT_REMOTE_SOURCE.into()),
                local_source_enabled: true,
                local_source: Some("RODE NT-USB".into()),
                context_words: Vec::new(),
                ..Default::default()
            },
            Arc::new(|_| {}),
            Arc::new(move |st| {
                statuses_cb.lock().unwrap().push(st);
            }),
        )
        .expect("dual-channel session should start");

    // Local Source disconnects mid-session: status error reported, Remote continues listening
    provider.emit_error("RODE NT-USB", "device disconnected");

    let after_local_disconnect = controller.status();
    assert_eq!(after_local_disconnect.state, SessionState::Listening);
    assert!(
        after_local_disconnect
            .error
            .as_deref()
            .unwrap_or("")
            .contains("RODE NT-USB"),
        "expected Local Source name in error, got: {:?}",
        after_local_disconnect.error
    );

    // Remote Source disconnects mid-session: status transitions to Error
    provider.emit_error(DEFAULT_REMOTE_SOURCE, "stream disconnected");

    let after_remote_disconnect = controller.status();
    assert_eq!(after_remote_disconnect.state, SessionState::Error);
    assert!(
        after_remote_disconnect
            .error
            .as_deref()
            .unwrap_or("")
            .contains(DEFAULT_REMOTE_SOURCE),
        "expected Remote Source name in error, got: {:?}",
        after_remote_disconnect.error
    );

    // User picks another Audio Source and starts a new Session cleanly without crashing
    let recovered = controller
        .start_session(
            StartSessionRequest {
                remote_source: Some("Backup Loopback".into()),
                local_source_enabled: false,
                local_source: None,
                context_words: Vec::new(),
                ..Default::default()
            },
            Arc::new(|_| {}),
            Arc::new(|_| {}),
        )
        .expect("starting a new session after disconnect should recover cleanly");
    assert_eq!(recovered.state, SessionState::Listening);
    assert_eq!(recovered.remote_source.as_deref(), Some("Backup Loopback"));
    assert_eq!(recovered.error, None);

    let stopped = controller.stop_session().expect("stop should succeed");
    assert_eq!(stopped.state, SessionState::Idle);
}
