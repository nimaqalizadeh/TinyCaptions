use crate::audio::resampler::StreamingResampler;
use crate::audio::{AudioDeviceProvider, CaptureHandle, RawAudioChunk, DEFAULT_REMOTE_SOURCE};
use crate::settings::sanitize_context_words;
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};
use std::sync::mpsc;
use std::sync::{Arc, Mutex};
use std::thread;
use tinyasr::{Event, Models, Options, Session, Word, DEFAULT_BEAM};

pub const LANGUAGE_EN: &str = "en";

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum Speaker {
    Others,
    You,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum SessionState {
    Idle,
    Listening,
    Finalizing,
    Error,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct StartSessionRequest {
    pub remote_source: Option<String>,
    pub context_words: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SessionStatusPayload {
    pub state: SessionState,
    pub remote_source: Option<String>,
    pub error: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TranscriptWord {
    pub text: String,
    pub start: f32,
    pub end: f32,
    pub join: bool,
}

impl From<&Word> for TranscriptWord {
    fn from(w: &Word) -> Self {
        Self {
            text: w.text.clone(),
            start: w.start,
            end: w.end,
            join: w.join,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TranscriptTurn {
    pub id: u64,
    pub speaker: Speaker,
    pub text: String,
    pub start: f32,
    pub end: f32,
    pub words: Vec<TranscriptWord>,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TranscriptUpdatePayload {
    pub others_live: String,
    pub you_live: String,
    pub turns: Vec<TranscriptTurn>,
}

pub type TranscriptCallback = Arc<dyn Fn(TranscriptUpdatePayload) + Send + Sync>;
pub type StatusCallback = Arc<dyn Fn(SessionStatusPayload) + Send + Sync>;

pub fn join_words(words: &[Word]) -> String {
    let mut out = String::new();
    for w in words {
        if !out.is_empty() && !w.join {
            out.push(' ');
        }
        out.push_str(&w.text);
    }
    out
}

pub fn load_shared_models(models_dir: &Path) -> Result<Arc<Models>, String> {
    let asr_path = models_dir.join("en-ru-uk.tzf");
    let vad_path = models_dir.join("silero_vad.onnx");
    let para_path = models_dir.join("tinypar.tpar");

    if !asr_path.exists() || !vad_path.exists() || !para_path.exists() {
        return Err(format!(
            "TinyASR model files missing in {}. Run scripts/fetch-models.sh first.",
            models_dir.display()
        ));
    }

    let mut models = Models::load_file(&asr_path, &vad_path)
        .map_err(|e| format!("Failed to load TinyASR models: {e}"))?;
    models
        .set_para_file(Some(&para_path))
        .map_err(|e| format!("Failed to load tinypar model: {e}"))?;
    models.set_threads(2);
    Ok(Arc::new(models))
}

#[derive(Default)]
struct TranscriptState {
    next_turn_id: u64,
    turns: Vec<TranscriptTurn>,
    others_partial: String,
}

impl TranscriptState {
    fn apply_others_event(&mut self, event: Event) -> bool {
        match event {
            Event::Partial { open, tail } => {
                let mut combined = Vec::with_capacity(open.len() + tail.len());
                combined.extend(open);
                combined.extend(tail);
                self.others_partial = join_words(&combined);
                true
            }
            Event::Commit(words) => {
                if words.is_empty() {
                    return false;
                }
                let text = join_words(&words);
                let start = words.first().map(|w| w.start).unwrap_or(0.0);
                let end = words.last().map(|w| w.end).unwrap_or(start);
                self.next_turn_id += 1;
                self.turns.push(TranscriptTurn {
                    id: self.next_turn_id,
                    speaker: Speaker::Others,
                    text,
                    start,
                    end,
                    words: words.iter().map(TranscriptWord::from).collect(),
                });
                self.others_partial.clear();
                true
            }
            Event::Replace(words) => {
                self.turns.retain(|t| t.speaker != Speaker::Others);
                if !words.is_empty() {
                    let text = join_words(&words);
                    let start = words.first().map(|w| w.start).unwrap_or(0.0);
                    let end = words.last().map(|w| w.end).unwrap_or(start);
                    self.next_turn_id += 1;
                    self.turns.push(TranscriptTurn {
                        id: self.next_turn_id,
                        speaker: Speaker::Others,
                        text,
                        start,
                        end,
                        words: words.iter().map(TranscriptWord::from).collect(),
                    });
                }
                self.others_partial.clear();
                true
            }
            Event::Eou { .. } => false,
        }
    }

    fn snapshot(&self) -> TranscriptUpdatePayload {
        let mut others_parts: Vec<&str> = self
            .turns
            .iter()
            .filter(|t| t.speaker == Speaker::Others)
            .map(|t| t.text.as_str())
            .filter(|s| !s.is_empty())
            .collect();
        if !self.others_partial.is_empty() {
            others_parts.push(self.others_partial.as_str());
        }

        TranscriptUpdatePayload {
            others_live: others_parts.join(" "),
            you_live: String::new(),
            turns: self.turns.clone(),
        }
    }
}

enum WorkerMsg {
    Audio(RawAudioChunk),
    Stop,
}

struct ActiveSession {
    capture_handle: Option<Box<dyn CaptureHandle>>,
    worker_tx: mpsc::SyncSender<WorkerMsg>,
    worker_join: Option<thread::JoinHandle<()>>,
    on_status: StatusCallback,
}

pub struct SessionController {
    provider: Arc<dyn AudioDeviceProvider>,
    models_dir: PathBuf,
    shared_models: Mutex<Option<Arc<Models>>>,
    status: Mutex<SessionStatusPayload>,
    applied_context_words: Mutex<Vec<String>>,
    transcript: Arc<Mutex<TranscriptState>>,
    active: Mutex<Option<ActiveSession>>,
}

impl SessionController {
    pub fn new(provider: Arc<dyn AudioDeviceProvider>, models_dir: PathBuf) -> Self {
        Self {
            provider,
            models_dir,
            shared_models: Mutex::new(None),
            status: Mutex::new(SessionStatusPayload {
                state: SessionState::Idle,
                remote_source: None,
                error: None,
            }),
            applied_context_words: Mutex::new(Vec::new()),
            transcript: Arc::new(Mutex::new(TranscriptState::default())),
            active: Mutex::new(None),
        }
    }

    pub fn provider(&self) -> &Arc<dyn AudioDeviceProvider> {
        &self.provider
    }

    pub fn status(&self) -> SessionStatusPayload {
        self.status.lock().unwrap().clone()
    }

    pub fn applied_context_words(&self) -> Vec<String> {
        self.applied_context_words.lock().unwrap().clone()
    }

    pub fn transcript_snapshot(&self) -> TranscriptUpdatePayload {
        self.transcript.lock().unwrap().snapshot()
    }

    fn ensure_models(&self) -> Result<Arc<Models>, String> {
        let mut guard = self.shared_models.lock().unwrap();
        if let Some(models) = guard.as_ref() {
            return Ok(Arc::clone(models));
        }
        let loaded = load_shared_models(&self.models_dir)?;
        *guard = Some(Arc::clone(&loaded));
        Ok(loaded)
    }

    pub fn start_session(
        &self,
        request: StartSessionRequest,
        on_transcript: TranscriptCallback,
        on_status: StatusCallback,
    ) -> Result<SessionStatusPayload, String> {
        {
            let active_guard = self.active.lock().unwrap();
            if active_guard.is_some() {
                return Ok(self.status());
            }
        }

        let remote_source = request
            .remote_source
            .filter(|s| !s.trim().is_empty())
            .unwrap_or_else(|| DEFAULT_REMOTE_SOURCE.to_string());
        let context_words = sanitize_context_words(&request.context_words);

        let models = match self.ensure_models() {
            Ok(m) => m,
            Err(err) => {
                let err_status = SessionStatusPayload {
                    state: SessionState::Error,
                    remote_source: Some(remote_source),
                    error: Some(err.clone()),
                };
                *self.status.lock().unwrap() = err_status.clone();
                on_status(err_status);
                return Err(err);
            }
        };

        // Reset transcript for the new Session
        {
            let mut tr = self.transcript.lock().unwrap();
            *tr = TranscriptState::default();
        }

        let (worker_tx, worker_rx) = mpsc::sync_channel::<WorkerMsg>(256);
        let audio_tx = worker_tx.clone();

        let capture_handle = match self.provider.open_capture(
            &remote_source,
            Box::new(move |chunk| {
                // Never block the real-time audio callback thread
                let _ = audio_tx.try_send(WorkerMsg::Audio(chunk));
            }),
        ) {
            Ok(handle) => handle,
            Err(err) => {
                let err_status = SessionStatusPayload {
                    state: SessionState::Error,
                    remote_source: Some(remote_source),
                    error: Some(err.clone()),
                };
                *self.status.lock().unwrap() = err_status.clone();
                on_status(err_status);
                return Err(err);
            }
        };

        let transcript_ref = Arc::clone(&self.transcript);
        let on_transcript_worker = Arc::clone(&on_transcript);
        let models_worker = Arc::clone(&models);
        let worker_context_words = context_words.clone();
        let (init_tx, init_rx) = mpsc::channel::<Result<(), String>>();

        let worker_join = thread::Builder::new()
            .name("tinyasr-others-worker".into())
            .spawn(move || {
                let opts = Options {
                    clock: None,
                    decode_rtf: 0.1,
                    beam: DEFAULT_BEAM,
                    low_cpu: false,
                };
                let mut session = match Session::new(&models_worker, LANGUAGE_EN, opts) {
                    Ok(s) => s,
                    Err(e) => {
                        let _ = init_tx.send(Err(format!(
                            "Failed to create TinyASR English session: {e}"
                        )));
                        return;
                    }
                };
                if !worker_context_words.is_empty() {
                    let phrase_refs: Vec<&str> =
                        worker_context_words.iter().map(|s| s.as_str()).collect();
                    session.set_context_phrases(&phrase_refs, 0.0);
                }
                let _ = init_tx.send(Ok(()));

                let mut resampler: Option<StreamingResampler> = None;

                while let Ok(msg) = worker_rx.recv() {
                    match msg {
                        WorkerMsg::Audio(chunk) => {
                            let r = resampler.get_or_insert_with(|| {
                                StreamingResampler::new(chunk.sample_rate, chunk.channels)
                            });
                            let pcm_16k = r.push_interleaved(&chunk.samples);
                            if pcm_16k.is_empty() {
                                continue;
                            }
                            let events = session.push(&pcm_16k);
                            if !events.is_empty() {
                                let snapshot = {
                                    let mut tr = transcript_ref.lock().unwrap();
                                    let mut changed = false;
                                    for ev in events {
                                        if tr.apply_others_event(ev) {
                                            changed = true;
                                        }
                                    }
                                    if changed {
                                        Some(tr.snapshot())
                                    } else {
                                        None
                                    }
                                };
                                if let Some(payload) = snapshot {
                                    on_transcript_worker(payload);
                                }
                            }
                        }
                        WorkerMsg::Stop => {
                            let final_events = session.finish();
                            if !final_events.is_empty() {
                                let snapshot = {
                                    let mut tr = transcript_ref.lock().unwrap();
                                    let mut changed = false;
                                    for ev in final_events {
                                        if tr.apply_others_event(ev) {
                                            changed = true;
                                        }
                                    }
                                    if changed {
                                        Some(tr.snapshot())
                                    } else {
                                        None
                                    }
                                };
                                if let Some(payload) = snapshot {
                                    on_transcript_worker(payload);
                                }
                            }
                            break;
                        }
                    }
                }
            })
            .map_err(|e| format!("Failed to spawn ASR worker thread: {e}"))?;

        match init_rx.recv() {
            Ok(Ok(())) => {}
            Ok(Err(err)) => {
                drop(capture_handle);
                let _ = worker_join.join();
                let err_status = SessionStatusPayload {
                    state: SessionState::Error,
                    remote_source: Some(remote_source),
                    error: Some(err.clone()),
                };
                *self.status.lock().unwrap() = err_status.clone();
                on_status(err_status);
                return Err(err);
            }
            Err(_) => {
                drop(capture_handle);
                let _ = worker_join.join();
                let err = "ASR worker thread exited unexpectedly".to_string();
                return Err(err);
            }
        }

        let listening_status = SessionStatusPayload {
            state: SessionState::Listening,
            remote_source: Some(remote_source),
            error: None,
        };
        *self.applied_context_words.lock().unwrap() = context_words;
        *self.status.lock().unwrap() = listening_status.clone();
        *self.active.lock().unwrap() = Some(ActiveSession {
            capture_handle: Some(capture_handle),
            worker_tx,
            worker_join: Some(worker_join),
            on_status: Arc::clone(&on_status),
        });
        on_status(listening_status.clone());
        Ok(listening_status)
    }

    pub fn stop_session(&self) -> Result<SessionStatusPayload, String> {
        let mut active = match self.active.lock().unwrap().take() {
            Some(a) => a,
            None => return Ok(self.status()),
        };

        // Stop audio capture first so no new chunks arrive
        drop(active.capture_handle.take());

        let finalizing_status = SessionStatusPayload {
            state: SessionState::Finalizing,
            remote_source: self.status.lock().unwrap().remote_source.clone(),
            error: None,
        };
        *self.status.lock().unwrap() = finalizing_status.clone();
        (active.on_status)(finalizing_status);

        let _ = active.worker_tx.send(WorkerMsg::Stop);
        if let Some(join) = active.worker_join.take() {
            let _ = join.join();
        }

        let idle_status = SessionStatusPayload {
            state: SessionState::Idle,
            remote_source: None,
            error: None,
        };
        *self.status.lock().unwrap() = idle_status.clone();
        (active.on_status)(idle_status.clone());
        Ok(idle_status)
    }
}
