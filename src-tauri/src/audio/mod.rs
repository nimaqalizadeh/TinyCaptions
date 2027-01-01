pub mod resampler;

use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
use cpal::{SampleFormat, StreamConfig};
use serde::{Deserialize, Serialize};
use std::sync::mpsc;
use std::thread;

pub const DEFAULT_REMOTE_SOURCE: &str = "BlackHole 2ch";

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AudioSourceInfo {
    pub name: String,
    pub is_default: bool,
}

#[derive(Debug, Clone)]
pub struct RawAudioChunk {
    pub samples: Vec<f32>,
    pub sample_rate: u32,
    pub channels: u16,
}

/// Active audio capture stream handle. Dropping the handle stops capture cleanly.
pub trait CaptureHandle: Send {}

/// Testing seam at the OS audio / `cpal` boundary.
pub trait AudioDeviceProvider: Send + Sync {
    fn list_audio_sources(&self) -> Result<Vec<AudioSourceInfo>, String>;
    fn open_capture(
        &self,
        source_name: &str,
        on_audio: Box<dyn FnMut(RawAudioChunk) + Send>,
    ) -> Result<Box<dyn CaptureHandle>, String>;
}

struct CpalCaptureHandle {
    stop_tx: Option<mpsc::Sender<()>>,
    join: Option<thread::JoinHandle<()>>,
}

impl Drop for CpalCaptureHandle {
    fn drop(&mut self) {
        if let Some(tx) = self.stop_tx.take() {
            let _ = tx.send(());
        }
        if let Some(join) = self.join.take() {
            let _ = join.join();
        }
    }
}

impl CaptureHandle for CpalCaptureHandle {}

/// Production OS audio adapter backed by `cpal`.
pub struct CpalAudioDeviceProvider;

impl CpalAudioDeviceProvider {
    pub fn new() -> Self {
        Self
    }
}

impl Default for CpalAudioDeviceProvider {
    fn default() -> Self {
        Self::new()
    }
}

impl AudioDeviceProvider for CpalAudioDeviceProvider {
    fn list_audio_sources(&self) -> Result<Vec<AudioSourceInfo>, String> {
        let host = cpal::default_host();
        let default_name = host
            .default_input_device()
            .and_then(|d| d.name().ok());

        let devices = host
            .input_devices()
            .map_err(|e| format!("Failed to enumerate Audio Sources: {e}"))?;

        let mut sources = Vec::new();
        for device in devices {
            if let Ok(name) = device.name() {
                let is_default = default_name.as_deref() == Some(name.as_str());
                sources.push(AudioSourceInfo { name, is_default });
            }
        }
        Ok(sources)
    }

    fn open_capture(
        &self,
        source_name: &str,
        mut on_audio: Box<dyn FnMut(RawAudioChunk) + Send>,
    ) -> Result<Box<dyn CaptureHandle>, String> {
        let target_name = source_name.to_string();
        let (ready_tx, ready_rx) = mpsc::channel::<Result<(), String>>();
        let (stop_tx, stop_rx) = mpsc::channel::<()>();

        let join = thread::Builder::new()
            .name(format!("cpal-capture-{target_name}"))
            .spawn(move || {
                let host = cpal::default_host();
                let devices = match host.input_devices() {
                    Ok(d) => d,
                    Err(e) => {
                        let _ = ready_tx.send(Err(format!(
                            "Failed to enumerate Audio Sources: {e}"
                        )));
                        return;
                    }
                };

                let device = match devices
                    .into_iter()
                    .find(|d| d.name().ok().as_deref() == Some(target_name.as_str()))
                {
                    Some(d) => d,
                    None => {
                        let _ = ready_tx
                            .send(Err(format!("Audio Source not found: {target_name}")));
                        return;
                    }
                };

                let supported = match device.default_input_config() {
                    Ok(c) => c,
                    Err(e) => {
                        let _ = ready_tx.send(Err(format!(
                            "Failed to read input config for {target_name}: {e}"
                        )));
                        return;
                    }
                };

                let sample_format = supported.sample_format();
                let channels = supported.channels();
                let sample_rate = supported.sample_rate().0;
                let config: StreamConfig = supported.into();

                let err_fn = |err| {
                    eprintln!("[TinyCaptions] audio stream error: {err}");
                };

                let stream_res = match sample_format {
                    SampleFormat::F32 => device.build_input_stream(
                        &config,
                        move |data: &[f32], _| {
                            on_audio(RawAudioChunk {
                                samples: data.to_vec(),
                                sample_rate,
                                channels,
                            });
                        },
                        err_fn,
                        None,
                    ),
                    SampleFormat::I16 => device.build_input_stream(
                        &config,
                        move |data: &[i16], _| {
                            let samples = data.iter().map(|&s| s as f32 / 32768.0).collect();
                            on_audio(RawAudioChunk {
                                samples,
                                sample_rate,
                                channels,
                            });
                        },
                        err_fn,
                        None,
                    ),
                    SampleFormat::I32 => device.build_input_stream(
                        &config,
                        move |data: &[i32], _| {
                            let samples =
                                data.iter().map(|&s| s as f32 / 2_147_483_648.0).collect();
                            on_audio(RawAudioChunk {
                                samples,
                                sample_rate,
                                channels,
                            });
                        },
                        err_fn,
                        None,
                    ),
                    SampleFormat::U16 => device.build_input_stream(
                        &config,
                        move |data: &[u16], _| {
                            let samples = data
                                .iter()
                                .map(|&s| (s as f32 / 32768.0) - 1.0)
                                .collect();
                            on_audio(RawAudioChunk {
                                samples,
                                sample_rate,
                                channels,
                            });
                        },
                        err_fn,
                        None,
                    ),
                    fmt => {
                        let _ = ready_tx.send(Err(format!(
                            "Unsupported sample format on {target_name}: {fmt:?}"
                        )));
                        return;
                    }
                };

                let stream = match stream_res {
                    Ok(s) => s,
                    Err(e) => {
                        let _ = ready_tx.send(Err(format!(
                            "Failed to open Audio Source {target_name}: {e}"
                        )));
                        return;
                    }
                };

                if let Err(e) = stream.play() {
                    let _ = ready_tx.send(Err(format!(
                        "Failed to start Audio Source {target_name}: {e}"
                    )));
                    return;
                }

                let _ = ready_tx.send(Ok(()));
                let _ = stop_rx.recv();
                drop(stream);
            })
            .map_err(|e| format!("Failed to spawn audio capture thread: {e}"))?;

        match ready_rx.recv() {
            Ok(Ok(())) => Ok(Box::new(CpalCaptureHandle {
                stop_tx: Some(stop_tx),
                join: Some(join),
            })),
            Ok(Err(err)) => {
                let _ = join.join();
                Err(err)
            }
            Err(_) => {
                let _ = join.join();
                Err("Audio capture thread exited unexpectedly".into())
            }
        }
    }
}
