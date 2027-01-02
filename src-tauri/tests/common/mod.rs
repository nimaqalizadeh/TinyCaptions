//! Shared by every integration test: an in-memory Audio Source provider plus fixtures.
#![allow(dead_code)]

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::{SystemTime, UNIX_EPOCH};
use tinycaptions_lib::asr::SessionController;
use tinycaptions_lib::audio::{
    AudioDeviceProvider, AudioSourceInfo, CaptureHandle, RawAudioChunk,
};

struct OpenCapture {
    on_audio: Box<dyn FnMut(RawAudioChunk) + Send>,
    on_error: Box<dyn FnMut(String) + Send>,
}

type OpenCaptures = Arc<Mutex<HashMap<String, OpenCapture>>>;

struct FakeCaptureHandle {
    source_name: String,
    open: OpenCaptures,
}

impl Drop for FakeCaptureHandle {
    fn drop(&mut self) {
        self.open.lock().unwrap().remove(&self.source_name);
    }
}

impl CaptureHandle for FakeCaptureHandle {}

pub struct FakeAudioDeviceProvider {
    sources: Mutex<Vec<AudioSourceInfo>>,
    open_errors: Mutex<HashMap<String, String>>,
    opened: Mutex<Vec<String>>,
    open: OpenCaptures,
}

impl FakeAudioDeviceProvider {
    /// Each entry is a source name and whether it is the system default.
    pub fn new(sources: &[(&str, bool)]) -> Arc<Self> {
        Arc::new(Self {
            sources: Mutex::new(source_list(sources)),
            open_errors: Mutex::default(),
            opened: Mutex::default(),
            open: OpenCaptures::default(),
        })
    }

    pub fn set_sources(&self, sources: &[(&str, bool)]) {
        *self.sources.lock().unwrap() = source_list(sources);
    }

    pub fn set_open_error(&self, source_name: &str, err: &str) {
        self.open_errors
            .lock()
            .unwrap()
            .insert(source_name.into(), err.into());
    }

    /// Every source opened so far, in order.
    pub fn opened(&self) -> Vec<String> {
        self.opened.lock().unwrap().clone()
    }

    pub fn is_capturing(&self, source_name: &str) -> bool {
        self.open.lock().unwrap().contains_key(source_name)
    }

    pub fn push_chunk(&self, source_name: &str, samples: &[f32], sample_rate: u32, channels: u16) {
        if let Some(capture) = self.open.lock().unwrap().get_mut(source_name) {
            (capture.on_audio)(RawAudioChunk {
                samples: samples.to_vec(),
                sample_rate,
                channels,
            });
        }
    }

    /// Pushes audio in 50 ms chunks, like a real device callback.
    pub fn push_audio(&self, source_name: &str, samples: &[f32], sample_rate: u32, channels: u16) {
        let frames = (sample_rate as usize / 20).max(1);
        for chunk in samples.chunks(frames * channels as usize) {
            self.push_chunk(source_name, chunk, sample_rate, channels);
        }
    }

    pub fn emit_error(&self, source_name: &str, err: &str) {
        if let Some(capture) = self.open.lock().unwrap().get_mut(source_name) {
            (capture.on_error)(err.to_string());
        }
    }
}

impl AudioDeviceProvider for FakeAudioDeviceProvider {
    fn list_audio_sources(&self) -> Result<Vec<AudioSourceInfo>, String> {
        Ok(self.sources.lock().unwrap().clone())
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
        if !self.sources.lock().unwrap().iter().any(|s| s.name == source_name) {
            return Err(format!("Audio Source not found: {source_name}"));
        }
        self.opened.lock().unwrap().push(source_name.into());
        self.open
            .lock()
            .unwrap()
            .insert(source_name.into(), OpenCapture { on_audio, on_error });
        Ok(Box::new(FakeCaptureHandle {
            source_name: source_name.into(),
            open: Arc::clone(&self.open),
        }))
    }
}

pub fn source_list(sources: &[(&str, bool)]) -> Vec<AudioSourceInfo> {
    sources
        .iter()
        .map(|&(name, is_default)| AudioSourceInfo {
            name: name.into(),
            is_default,
        })
        .collect()
}

pub fn controller(provider: &Arc<FakeAudioDeviceProvider>) -> SessionController {
    SessionController::new(Arc::clone(provider) as Arc<dyn AudioDeviceProvider>, models_dir())
}

pub fn models_dir() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("resources/models")
}

/// "Hello everyone, welcome to the meeting." as 16 kHz mono.
pub fn hello_16k_mono() -> Vec<f32> {
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/hello_en.wav");
    hound::WavReader::open(path)
        .expect("fixture WAV should open")
        .samples::<i16>()
        .map(|s| s.expect("sample should decode") as f32 / 32768.0)
        .collect()
}

/// What `BlackHole 2ch` would deliver for the same audio.
pub fn to_48k_stereo(mono_16k: &[f32]) -> Vec<f32> {
    let mut stereo = Vec::with_capacity(mono_16k.len() * 6);
    for (i, &current) in mono_16k.iter().enumerate() {
        let next = mono_16k.get(i + 1).copied().unwrap_or(current);
        for step in 0..3 {
            let sample = current + (next - current) * step as f32 / 3.0;
            stereo.extend([sample, sample]);
        }
    }
    stereo
}

/// A path no other test run uses. Nothing is created there.
pub fn temp_path(name: &str) -> PathBuf {
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_nanos();
    std::env::temp_dir().join(format!("tinycaptions-test-{name}-{nanos}"))
}
