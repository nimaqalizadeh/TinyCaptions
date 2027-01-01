use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::{SystemTime, UNIX_EPOCH};
use tinycaptions_lib::asr::{SessionController, SessionState, StartSessionRequest};
use tinycaptions_lib::audio::{
    AudioDeviceProvider, AudioSourceInfo, CaptureHandle, RawAudioChunk, DEFAULT_REMOTE_SOURCE,
};

struct FakeCaptureHandle {
    source_name: String,
    callbacks: Arc<Mutex<HashMap<String, Box<dyn FnMut(RawAudioChunk) + Send>>>>,
}

impl Drop for FakeCaptureHandle {
    fn drop(&mut self) {
        self.callbacks.lock().unwrap().remove(&self.source_name);
    }
}

impl CaptureHandle for FakeCaptureHandle {}

struct FakeAudioDeviceProvider {
    sources: Vec<AudioSourceInfo>,
    callbacks: Arc<Mutex<HashMap<String, Box<dyn FnMut(RawAudioChunk) + Send>>>>,
}

impl FakeAudioDeviceProvider {
    fn new(sources: Vec<AudioSourceInfo>) -> Self {
        Self {
            sources,
            callbacks: Arc::new(Mutex::new(HashMap::new())),
        }
    }

    fn push_chunk(&self, source_name: &str, chunk: RawAudioChunk) {
        let mut guard = self.callbacks.lock().unwrap();
        if let Some(cb) = guard.get_mut(source_name) {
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
        self.callbacks
            .lock()
            .unwrap()
            .insert(source_name.to_string(), on_audio);
        Ok(Box::new(FakeCaptureHandle {
            source_name: source_name.to_string(),
            callbacks: Arc::clone(&self.callbacks),
        }))
    }
}

fn models_dir() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("resources")
        .join("models")
}

fn temp_archive_root(name: &str) -> PathBuf {
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_nanos();
    std::env::temp_dir().join(format!("tinycaptions-archive-{name}-{nanos}"))
}

fn load_fixture_mono_16k(wav_path: &Path) -> Vec<f32> {
    let mut reader = hound::WavReader::open(wav_path).expect("fixture WAV should open");
    reader
        .samples::<i16>()
        .map(|s| s.expect("sample should decode") as f32 / 32768.0)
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

fn push_in_chunks(
    provider: &FakeAudioDeviceProvider,
    source_name: &str,
    samples: &[f32],
    sample_rate: u32,
    channels: u16,
) {
    let frames_per_chunk = (sample_rate as usize / 20).max(1); // 50ms chunks
    let samples_per_chunk = frames_per_chunk * channels as usize;
    for chunk in samples.chunks(samples_per_chunk) {
        provider.push_chunk(
            source_name,
            RawAudioChunk {
                samples: chunk.to_vec(),
                sample_rate,
                channels,
            },
        );
    }
}

#[test]
fn stop_session_auto_saves_markdown_json_and_mixed_mono_wav_archive() {
    let archive_root = temp_archive_root("full");
    let provider = Arc::new(FakeAudioDeviceProvider::new(vec![
        AudioSourceInfo {
            name: DEFAULT_REMOTE_SOURCE.into(),
            is_default: false,
        },
        AudioSourceInfo {
            name: "RODE NT-USB".into(),
            is_default: true,
        },
    ]));
    let controller = SessionController::new(provider.clone(), models_dir());

    let start_status = controller
        .start_session(
            StartSessionRequest {
                remote_source: Some(DEFAULT_REMOTE_SOURCE.into()),
                local_source_enabled: true,
                local_source: Some("RODE NT-USB".into()),
                context_words: Vec::new(),
                archive_dir: Some(archive_root.to_string_lossy().into_owned()),
                save_audio_wav: true,
            },
            Arc::new(|_| {}),
            Arc::new(|_| {}),
        )
        .expect("start_session should succeed");
    assert_eq!(start_status.state, SessionState::Listening);
    assert!(start_status.last_archive.is_none());

    let fixture_path = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("tests")
        .join("fixtures")
        .join("hello_en.wav");
    let speech_16k = load_fixture_mono_16k(&fixture_path);

    // Remote Source speaks first (48 kHz stereo) followed by trailing silence
    let mut remote_16k = speech_16k.clone();
    remote_16k.extend(vec![0.0f32; 16_000]);
    let remote_48k_stereo = upsample_16k_mono_to_48k_stereo(&remote_16k);
    push_in_chunks(
        &provider,
        DEFAULT_REMOTE_SOURCE,
        &remote_48k_stereo,
        48_000,
        2,
    );

    // Local Source speaks after 1.5s of leading silence (16 kHz mono)
    let mut local_16k = vec![0.0f32; 24_000];
    local_16k.extend(&speech_16k);
    local_16k.extend(vec![0.0f32; 16_000]);
    push_in_chunks(&provider, "RODE NT-USB", &local_16k, 16_000, 1);

    let stop_status = controller
        .stop_session()
        .expect("stop_session should succeed");
    assert_eq!(stop_status.state, SessionState::Idle);
    assert_eq!(stop_status.error, None);

    let archive = stop_status
        .last_archive
        .expect("Session with speech should produce a Session Archive");

    let archive_dir = PathBuf::from(&archive.directory);
    assert!(archive_dir.starts_with(&archive_root));
    assert!(archive_dir.is_dir(), "archive folder should exist on disk");

    // Folder name should start with YYYY-MM-DD_HH-MM-SS
    let folder_name = archive_dir
        .file_name()
        .and_then(|n| n.to_str())
        .expect("folder name should be valid UTF-8");
    assert!(
        folder_name.len() >= 19
            && &folder_name[4..5] == "-"
            && &folder_name[7..8] == "-"
            && &folder_name[10..11] == "_"
            && &folder_name[13..14] == "-"
            && &folder_name[16..17] == "-",
        "folder name should follow YYYY-MM-DD_HH-MM-SS, got: {folder_name}"
    );

    // 1. Validate transcript.md
    let md_path = PathBuf::from(&archive.markdown_path);
    assert_eq!(md_path, archive_dir.join("transcript.md"));
    let md = std::fs::read_to_string(&md_path).expect("transcript.md should be readable");
    assert!(
        md.contains("Others:"),
        "transcript.md should contain Others: dialogue, got:\n{md}"
    );
    assert!(
        md.contains("You:"),
        "transcript.md should contain You: dialogue, got:\n{md}"
    );

    // 2. Validate transcript.json
    let json_path = PathBuf::from(&archive.json_path);
    assert_eq!(json_path, archive_dir.join("transcript.json"));
    let json_raw = std::fs::read_to_string(&json_path).expect("transcript.json should be readable");
    let parsed: serde_json::Value =
        serde_json::from_str(&json_raw).expect("transcript.json should be valid JSON");
    assert_eq!(parsed["language"], "en");
    assert_eq!(parsed["remoteSource"], DEFAULT_REMOTE_SOURCE);
    assert_eq!(parsed["localSource"], "RODE NT-USB");
    assert_eq!(parsed["audioFile"], "audio.wav");
    assert!(parsed["startedAt"].as_str().is_some_and(|s| !s.is_empty()));
    assert!(parsed["endedAt"].as_str().is_some_and(|s| !s.is_empty()));

    let turns = parsed["turns"]
        .as_array()
        .expect("turns should be a JSON array");
    assert!(
        turns.iter().any(|t| t["speaker"] == "Others"),
        "JSON turns should include Others"
    );
    assert!(
        turns.iter().any(|t| t["speaker"] == "You"),
        "JSON turns should include You"
    );
    for turn in turns {
        let words = turn["words"]
            .as_array()
            .expect("each turn should include word-level timestamps");
        assert!(!words.is_empty(), "turn words should be non-empty");
        for w in words {
            assert!(w["text"].as_str().is_some());
            assert!(w["start"].as_f64().is_some());
            assert!(w["end"].as_f64().is_some());
        }
    }

    // 3. Validate mixed 16 kHz mono 16-bit PCM audio.wav
    let wav_path_str = archive
        .audio_path
        .as_ref()
        .expect("audio_path should be Some when save_audio_wav is true");
    let wav_path = PathBuf::from(wav_path_str);
    assert_eq!(wav_path, archive_dir.join("audio.wav"));
    let mut wav_reader = hound::WavReader::open(&wav_path).expect("audio.wav should be playable");
    let spec = wav_reader.spec();
    assert_eq!(spec.channels, 1);
    assert_eq!(spec.sample_rate, 16_000);
    assert_eq!(spec.bits_per_sample, 16);
    assert_eq!(spec.sample_format, hound::SampleFormat::Int);

    let samples: Vec<i16> = wav_reader
        .samples::<i16>()
        .map(|s| s.expect("WAV sample should decode"))
        .collect();
    // Mixed length should cover at least the longer of the two channels (local_16k)
    assert!(
        samples.len() >= local_16k.len() - 64,
        "mixed WAV should cover full session duration: got {}, expected >= {}",
        samples.len(),
        local_16k.len()
    );
    let max_abs = samples.iter().map(|s| s.unsigned_abs()).max().unwrap_or(0);
    assert!(max_abs > 500, "mixed WAV should contain audible speech");

    let _ = std::fs::remove_dir_all(&archive_root);
}

#[test]
fn stop_session_skips_wav_when_save_audio_wav_disabled() {
    let archive_root = temp_archive_root("no-wav");
    let provider = Arc::new(FakeAudioDeviceProvider::new(vec![AudioSourceInfo {
        name: DEFAULT_REMOTE_SOURCE.into(),
        is_default: false,
    }]));
    let controller = SessionController::new(provider.clone(), models_dir());

    controller
        .start_session(
            StartSessionRequest {
                remote_source: Some(DEFAULT_REMOTE_SOURCE.into()),
                local_source_enabled: false,
                local_source: None,
                context_words: Vec::new(),
                archive_dir: Some(archive_root.to_string_lossy().into_owned()),
                save_audio_wav: false,
            },
            Arc::new(|_| {}),
            Arc::new(|_| {}),
        )
        .expect("start_session should succeed");

    let fixture_path = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("tests")
        .join("fixtures")
        .join("hello_en.wav");
    let mut remote_16k = load_fixture_mono_16k(&fixture_path);
    remote_16k.extend(vec![0.0f32; 16_000]);
    push_in_chunks(&provider, DEFAULT_REMOTE_SOURCE, &remote_16k, 16_000, 1);

    let stop_status = controller
        .stop_session()
        .expect("stop_session should succeed");
    assert_eq!(stop_status.state, SessionState::Idle);
    assert_eq!(stop_status.error, None);

    let archive = stop_status
        .last_archive
        .expect("transcript archive should still be saved when WAV is disabled");
    let archive_dir = PathBuf::from(&archive.directory);
    assert!(archive_dir.join("transcript.md").exists());
    assert!(archive_dir.join("transcript.json").exists());
    assert!(archive.audio_path.is_none());
    assert!(!archive_dir.join("audio.wav").exists());

    let json_raw = std::fs::read_to_string(archive_dir.join("transcript.json")).unwrap();
    let parsed: serde_json::Value = serde_json::from_str(&json_raw).unwrap();
    assert!(parsed["audioFile"].is_null());

    let _ = std::fs::remove_dir_all(&archive_root);
}

#[test]
fn stop_session_skips_archive_when_zero_speech_captured() {
    let archive_root = temp_archive_root("empty");
    let provider = Arc::new(FakeAudioDeviceProvider::new(vec![AudioSourceInfo {
        name: DEFAULT_REMOTE_SOURCE.into(),
        is_default: false,
    }]));
    let controller = SessionController::new(provider.clone(), models_dir());

    controller
        .start_session(
            StartSessionRequest {
                remote_source: Some(DEFAULT_REMOTE_SOURCE.into()),
                local_source_enabled: false,
                local_source: None,
                context_words: Vec::new(),
                archive_dir: Some(archive_root.to_string_lossy().into_owned()),
                save_audio_wav: true,
            },
            Arc::new(|_| {}),
            Arc::new(|_| {}),
        )
        .expect("start_session should succeed");

    // Push pure silence (typical loopback stream when nobody speaks)
    let silence = vec![0.0f32; 16_000];
    push_in_chunks(&provider, DEFAULT_REMOTE_SOURCE, &silence, 16_000, 1);

    let stop_status = controller
        .stop_session()
        .expect("stop_session should succeed");
    assert_eq!(stop_status.state, SessionState::Idle);
    assert_eq!(stop_status.error, None);
    assert!(
        stop_status.last_archive.is_none(),
        "empty/zero-speech Session should not create a Session Archive"
    );
    assert!(
        !archive_root.exists(),
        "no cluttering archive directory should be created for empty Session"
    );
}

#[test]
fn stop_session_reports_error_when_archive_directory_is_unwritable() {
    let blocking_file = temp_archive_root("unwritable-file");
    std::fs::write(&blocking_file, b"not a directory").unwrap();

    let provider = Arc::new(FakeAudioDeviceProvider::new(vec![AudioSourceInfo {
        name: DEFAULT_REMOTE_SOURCE.into(),
        is_default: false,
    }]));
    let controller = SessionController::new(provider.clone(), models_dir());

    controller
        .start_session(
            StartSessionRequest {
                remote_source: Some(DEFAULT_REMOTE_SOURCE.into()),
                local_source_enabled: false,
                local_source: None,
                context_words: Vec::new(),
                archive_dir: Some(blocking_file.to_string_lossy().into_owned()),
                save_audio_wav: true,
            },
            Arc::new(|_| {}),
            Arc::new(|_| {}),
        )
        .expect("start_session should succeed");

    let fixture_path = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("tests")
        .join("fixtures")
        .join("hello_en.wav");
    let mut remote_16k = load_fixture_mono_16k(&fixture_path);
    remote_16k.extend(vec![0.0f32; 16_000]);
    push_in_chunks(&provider, DEFAULT_REMOTE_SOURCE, &remote_16k, 16_000, 1);

    let stop_status = controller
        .stop_session()
        .expect("stop_session should return error status cleanly");
    assert_eq!(stop_status.state, SessionState::Error);
    assert!(stop_status.last_archive.is_none());
    let err = stop_status
        .error
        .expect("archive failure should populate error message");
    assert!(
        err.contains("Session Archive"),
        "error should mention Session Archive, got: {err}"
    );

    let _ = std::fs::remove_file(&blocking_file);
}
