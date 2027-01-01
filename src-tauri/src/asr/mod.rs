use crate::archive::{write_session_archive, ArchiveInput, SessionArchiveInfo};
use crate::audio::resampler::StreamingResampler;
use crate::audio::{
    resolve_default_local_source, AudioDeviceProvider, CaptureHandle, RawAudioChunk,
    DEFAULT_REMOTE_SOURCE,
};
use crate::settings::{expand_archive_dir, sanitize_context_words};
use chrono::{DateTime, Local};
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::mpsc;
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::{Duration, Instant};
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

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct StartSessionRequest {
    pub remote_source: Option<String>,
    pub local_source_enabled: bool,
    pub local_source: Option<String>,
    pub context_words: Vec<String>,
    pub archive_dir: Option<String>,
    pub save_audio_wav: bool,
}

impl Default for StartSessionRequest {
    fn default() -> Self {
        Self {
            remote_source: None,
            local_source_enabled: false,
            local_source: None,
            context_words: Vec::new(),
            archive_dir: None,
            save_audio_wav: true,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SessionStatusPayload {
    pub state: SessionState,
    pub remote_source: Option<String>,
    pub local_source: Option<String>,
    pub error: Option<String>,
    pub last_archive: Option<SessionArchiveInfo>,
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
    pub others_partial: String,
    pub you_partial: String,
    pub turns: Vec<TranscriptTurn>,
}

pub fn sort_turns_chronologically(turns: &mut [TranscriptTurn]) {
    turns.sort_by(|a, b| {
        a.start
            .total_cmp(&b.start)
            .then_with(|| a.end.total_cmp(&b.end))
            .then_with(|| a.id.cmp(&b.id))
    });
}

pub fn recommended_asr_threads() -> usize {
    let cores = std::thread::available_parallelism()
        .map(|n| n.get())
        .unwrap_or(4);
    (cores / 2).clamp(2, 6)
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AudioLevelPayload {
    pub others: f32,
    pub you: f32,
}

pub type TranscriptCallback = Arc<dyn Fn(TranscriptUpdatePayload) + Send + Sync>;
pub type StatusCallback = Arc<dyn Fn(SessionStatusPayload) + Send + Sync>;
pub type AudioLevelCallback = Arc<dyn Fn(AudioLevelPayload) + Send + Sync>;

const AUDIO_LEVEL_EMIT_INTERVAL: Duration = Duration::from_millis(80);

struct AudioLevelTracker {
    callback: AudioLevelCallback,
    state: Mutex<(AudioLevelPayload, Option<Instant>)>,
}

impl AudioLevelTracker {
    fn new(callback: AudioLevelCallback) -> Self {
        Self {
            callback,
            state: Mutex::new((AudioLevelPayload::default(), None)),
        }
    }

    fn update_from_pcm(&self, speaker: Speaker, pcm: &[f32]) {
        if pcm.is_empty() {
            return;
        }
        let sum_sq: f32 = pcm.iter().map(|s| s * s).sum();
        let rms = (sum_sq / pcm.len() as f32).sqrt().clamp(0.0, 1.0);
        let now = Instant::now();
        let to_emit = {
            let mut guard = self.state.lock().unwrap();
            match speaker {
                Speaker::Others => guard.0.others = rms,
                Speaker::You => guard.0.you = rms,
            }
            let should_emit = match guard.1 {
                None => true,
                Some(prev) => now.duration_since(prev) >= AUDIO_LEVEL_EMIT_INTERVAL,
            };
            if should_emit {
                guard.1 = Some(now);
                Some(guard.0)
            } else {
                None
            }
        };
        if let Some(payload) = to_emit {
            (self.callback)(payload);
        }
    }

    fn reset_and_emit(&self) {
        let zero = AudioLevelPayload::default();
        {
            let mut guard = self.state.lock().unwrap();
            guard.0 = zero;
            guard.1 = Some(Instant::now());
        }
        (self.callback)(zero);
    }
}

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
    models.set_threads(recommended_asr_threads());
    Ok(Arc::new(models))
}

#[derive(Default)]
struct TranscriptState {
    next_turn_id: u64,
    turns: Vec<TranscriptTurn>,
    others_partial: String,
    you_partial: String,
}

impl TranscriptState {
    fn partial_slot_mut(&mut self, speaker: Speaker) -> &mut String {
        match speaker {
            Speaker::Others => &mut self.others_partial,
            Speaker::You => &mut self.you_partial,
        }
    }

    fn sort_turns_chronologically(&mut self) {
        sort_turns_chronologically(&mut self.turns);
    }

    fn push_words_as_turn(&mut self, speaker: Speaker, words: &[Word]) {
        if words.is_empty() {
            return;
        }
        let text = join_words(words);
        if text.trim().is_empty() {
            return;
        }
        let start = words.first().map(|w| w.start).unwrap_or(0.0);
        let end = words.last().map(|w| w.end).unwrap_or(start);
        self.next_turn_id += 1;
        self.turns.push(TranscriptTurn {
            id: self.next_turn_id,
            speaker,
            text,
            start,
            end,
            words: words.iter().map(TranscriptWord::from).collect(),
        });
    }

    fn apply_event(&mut self, speaker: Speaker, event: Event) -> bool {
        match event {
            Event::Partial { open, tail } => {
                let mut combined = Vec::with_capacity(open.len() + tail.len());
                combined.extend(open);
                combined.extend(tail);
                *self.partial_slot_mut(speaker) = join_words(&combined);
                true
            }
            Event::Commit(words) => {
                if words.is_empty() {
                    return false;
                }
                self.push_words_as_turn(speaker, &words);
                self.sort_turns_chronologically();
                self.partial_slot_mut(speaker).clear();
                true
            }
            Event::Replace(words) => {
                self.turns.retain(|t| t.speaker != speaker);
                let mut current_group: Vec<Word> = Vec::new();
                for word in words {
                    if word.text == "\n" || word.text == "\n\n" {
                        if !current_group.is_empty() {
                            self.push_words_as_turn(speaker, &current_group);
                            current_group.clear();
                        }
                    } else {
                        current_group.push(word);
                    }
                }
                if !current_group.is_empty() {
                    self.push_words_as_turn(speaker, &current_group);
                }
                self.sort_turns_chronologically();
                self.partial_slot_mut(speaker).clear();
                true
            }
            Event::Eou { .. } => false,
        }
    }

    fn live_text_for(&self, speaker: Speaker) -> String {
        let partial = match speaker {
            Speaker::Others => self.others_partial.as_str(),
            Speaker::You => self.you_partial.as_str(),
        };
        if !partial.is_empty() {
            return partial.to_string();
        }
        self.turns
            .iter()
            .rev()
            .find(|t| t.speaker == speaker && !t.text.is_empty())
            .map(|t| t.text.clone())
            .unwrap_or_default()
    }

    fn snapshot(&self) -> TranscriptUpdatePayload {
        TranscriptUpdatePayload {
            others_live: self.live_text_for(Speaker::Others),
            you_live: self.live_text_for(Speaker::You),
            others_partial: self.others_partial.clone(),
            you_partial: self.you_partial.clone(),
            turns: self.turns.clone(),
        }
    }
}

fn apply_and_emit_events(
    transcript: &Mutex<TranscriptState>,
    speaker: Speaker,
    events: Vec<Event>,
    on_transcript: &TranscriptCallback,
) {
    if events.is_empty() {
        return;
    }
    let snapshot = {
        let mut tr = transcript.lock().unwrap();
        let mut changed = false;
        for ev in events {
            if tr.apply_event(speaker, ev) {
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
        on_transcript(payload);
    }
}

enum WorkerMsg {
    Audio(RawAudioChunk),
    Stop,
}

struct ChannelWorker {
    capture_handle: Option<Box<dyn CaptureHandle>>,
    worker_tx: mpsc::SyncSender<WorkerMsg>,
    worker_join: Option<thread::JoinHandle<Vec<f32>>>,
}

impl ChannelWorker {
    fn stop_capture(&mut self) {
        drop(self.capture_handle.take());
    }

    fn finish_worker(&mut self) -> Vec<f32> {
        let _ = self.worker_tx.send(WorkerMsg::Stop);
        if let Some(join) = self.worker_join.take() {
            return join.join().unwrap_or_default();
        }
        Vec::new()
    }
}

struct ActiveSession {
    remote: ChannelWorker,
    local: Option<ChannelWorker>,
    started_at: DateTime<Local>,
    archive_dir: Option<PathBuf>,
    save_audio_wav: bool,
    remote_source: Option<String>,
    local_source: Option<String>,
    on_status: StatusCallback,
    level_tracker: Option<Arc<AudioLevelTracker>>,
}

enum ActiveSlot {
    Idle,
    Starting,
    Running(ActiveSession),
}

struct StartingGuard<'a> {
    active: &'a Mutex<ActiveSlot>,
    committed: bool,
}

impl<'a> StartingGuard<'a> {
    fn commit(mut self, session: ActiveSession) {
        *self.active.lock().unwrap() = ActiveSlot::Running(session);
        self.committed = true;
    }
}

impl Drop for StartingGuard<'_> {
    fn drop(&mut self) {
        if !self.committed {
            let mut guard = self.active.lock().unwrap();
            if matches!(*guard, ActiveSlot::Starting) {
                *guard = ActiveSlot::Idle;
            }
        }
    }
}

pub struct SessionController {
    provider: Arc<dyn AudioDeviceProvider>,
    models_dir: PathBuf,
    shared_models: Mutex<Option<Arc<Models>>>,
    models_load_count: AtomicUsize,
    status: Arc<Mutex<SessionStatusPayload>>,
    applied_context_words: Mutex<Vec<String>>,
    transcript: Arc<Mutex<TranscriptState>>,
    active: Mutex<ActiveSlot>,
}

impl SessionController {
    pub fn new(provider: Arc<dyn AudioDeviceProvider>, models_dir: PathBuf) -> Self {
        Self {
            provider,
            models_dir,
            shared_models: Mutex::new(None),
            models_load_count: AtomicUsize::new(0),
            status: Arc::new(Mutex::new(SessionStatusPayload {
                state: SessionState::Idle,
                remote_source: None,
                local_source: None,
                error: None,
                last_archive: None,
            })),
            applied_context_words: Mutex::new(Vec::new()),
            transcript: Arc::new(Mutex::new(TranscriptState::default())),
            active: Mutex::new(ActiveSlot::Idle),
        }
    }

    pub fn provider(&self) -> &Arc<dyn AudioDeviceProvider> {
        &self.provider
    }

    pub fn status(&self) -> SessionStatusPayload {
        self.status.lock().unwrap().clone()
    }

    pub fn models_load_count(&self) -> usize {
        self.models_load_count.load(Ordering::SeqCst)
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
        self.models_load_count.fetch_add(1, Ordering::SeqCst);
        *guard = Some(Arc::clone(&loaded));
        Ok(loaded)
    }

    #[allow(clippy::too_many_arguments)]
    fn spawn_channel_worker(
        &self,
        speaker: Speaker,
        source_name: &str,
        models: Arc<Models>,
        context_words: Vec<String>,
        record_audio: bool,
        on_transcript: TranscriptCallback,
        on_status: StatusCallback,
        level_tracker: Option<Arc<AudioLevelTracker>>,
    ) -> Result<ChannelWorker, String> {
        let (worker_tx, worker_rx) = mpsc::sync_channel::<WorkerMsg>(256);
        let audio_tx = worker_tx.clone();
        let status_ref = Arc::clone(&self.status);
        let err_source_name = source_name.to_string();

        let capture_handle = self.provider.open_capture(
            source_name,
            Box::new(move |chunk| {
                // Never block the real-time audio callback thread
                let _ = audio_tx.try_send(WorkerMsg::Audio(chunk));
            }),
            Box::new(move |raw_err| {
                let channel_label = match speaker {
                    Speaker::Others => "Remote Source",
                    Speaker::You => "Local Source",
                };
                let formatted = if raw_err.contains(&err_source_name) {
                    raw_err
                } else {
                    format!("{channel_label} {err_source_name}: {raw_err}")
                };
                let next_status = {
                    let mut st = status_ref.lock().unwrap();
                    if speaker == Speaker::Others {
                        st.state = SessionState::Error;
                    }
                    st.error = Some(formatted);
                    st.clone()
                };
                on_status(next_status);
            }),
        )?;

        let transcript_ref = Arc::clone(&self.transcript);
        let (init_tx, init_rx) = mpsc::channel::<Result<(), String>>();
        let thread_name = match speaker {
            Speaker::Others => "tinyasr-others-worker",
            Speaker::You => "tinyasr-you-worker",
        };

        let worker_join = thread::Builder::new()
            .name(thread_name.into())
            .spawn(move || {
                let opts = Options {
                    clock: None,
                    decode_rtf: 0.1,
                    beam: DEFAULT_BEAM,
                    low_cpu: false,
                };
                let mut session = match Session::new(&models, LANGUAGE_EN, opts) {
                    Ok(s) => s,
                    Err(e) => {
                        let _ = init_tx.send(Err(format!(
                            "Failed to create TinyASR English session: {e}"
                        )));
                        return Vec::new();
                    }
                };
                if !context_words.is_empty() {
                    let phrase_refs: Vec<&str> =
                        context_words.iter().map(|s| s.as_str()).collect();
                    session.set_context_phrases(&phrase_refs, 0.0);
                }
                let _ = init_tx.send(Ok(()));

                let mut resampler: Option<StreamingResampler> = None;
                let mut recorded_pcm: Vec<f32> = Vec::new();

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
                            if let Some(ref tracker) = level_tracker {
                                tracker.update_from_pcm(speaker, &pcm_16k);
                            }
                            if record_audio {
                                recorded_pcm.extend_from_slice(&pcm_16k);
                            }
                            let events = session.push(&pcm_16k);
                            apply_and_emit_events(&transcript_ref, speaker, events, &on_transcript);
                        }
                        WorkerMsg::Stop => {
                            let final_events = session.finish();
                            apply_and_emit_events(
                                &transcript_ref,
                                speaker,
                                final_events,
                                &on_transcript,
                            );
                            break;
                        }
                    }
                }
                recorded_pcm
            })
            .map_err(|e| format!("Failed to spawn ASR worker thread: {e}"))?;

        match init_rx.recv() {
            Ok(Ok(())) => Ok(ChannelWorker {
                capture_handle: Some(capture_handle),
                worker_tx,
                worker_join: Some(worker_join),
            }),
            Ok(Err(err)) => {
                drop(capture_handle);
                let _ = worker_join.join();
                Err(err)
            }
            Err(_) => {
                drop(capture_handle);
                let _ = worker_join.join();
                Err("ASR worker thread exited unexpectedly".to_string())
            }
        }
    }

    fn set_error_status(
        &self,
        remote_source: Option<String>,
        local_source: Option<String>,
        err: &str,
        on_status: &StatusCallback,
    ) {
        let err_status = SessionStatusPayload {
            state: SessionState::Error,
            remote_source,
            local_source,
            error: Some(err.to_string()),
            last_archive: None,
        };
        *self.status.lock().unwrap() = err_status.clone();
        on_status(err_status);
    }

    pub fn start_session(
        &self,
        request: StartSessionRequest,
        on_transcript: TranscriptCallback,
        on_status: StatusCallback,
    ) -> Result<SessionStatusPayload, String> {
        self.start_session_with_audio_level(request, on_transcript, on_status, None)
    }

    pub fn start_session_with_audio_level(
        &self,
        request: StartSessionRequest,
        on_transcript: TranscriptCallback,
        on_status: StatusCallback,
        on_audio_level: Option<AudioLevelCallback>,
    ) -> Result<SessionStatusPayload, String> {
        let stale_active = {
            let mut active_guard = self.active.lock().unwrap();
            match std::mem::replace(&mut *active_guard, ActiveSlot::Starting) {
                ActiveSlot::Idle => None,
                ActiveSlot::Starting => {
                    return Err("Session is already starting".to_string());
                }
                ActiveSlot::Running(existing) => {
                    if self.status.lock().unwrap().state == SessionState::Error {
                        Some(existing)
                    } else {
                        *active_guard = ActiveSlot::Running(existing);
                        return Ok(self.status());
                    }
                }
            }
        };
        let starting_guard = StartingGuard {
            active: &self.active,
            committed: false,
        };
        if let Some(mut stale) = stale_active {
            stale.remote.stop_capture();
            if let Some(ref mut local) = stale.local {
                local.stop_capture();
            }
            stale.remote.finish_worker();
            if let Some(ref mut local) = stale.local {
                local.finish_worker();
            }
        }

        let remote_source = request
            .remote_source
            .filter(|s| !s.trim().is_empty())
            .unwrap_or_else(|| DEFAULT_REMOTE_SOURCE.to_string());
        let context_words = sanitize_context_words(&request.context_words);

        let local_source = if request.local_source_enabled {
            let explicit = request
                .local_source
                .and_then(|s| {
                    let trimmed = s.trim();
                    if trimmed.is_empty() {
                        None
                    } else {
                        Some(trimmed.to_string())
                    }
                });
            match explicit {
                Some(name) => Some(name),
                None => {
                    let sources = match self.provider.list_audio_sources() {
                        Ok(s) => s,
                        Err(err) => {
                            self.set_error_status(Some(remote_source), None, &err, &on_status);
                            return Err(err);
                        }
                    };
                    match resolve_default_local_source(&sources, &remote_source) {
                        Some(resolved) => Some(resolved),
                        None => {
                            let err = "No Local Source available. Connect an Audio Source or disable Local Source.".to_string();
                            self.set_error_status(Some(remote_source), None, &err, &on_status);
                            return Err(err);
                        }
                    }
                }
            }
        } else {
            None
        };

        let models = match self.ensure_models() {
            Ok(m) => m,
            Err(err) => {
                self.set_error_status(
                    Some(remote_source),
                    local_source,
                    &err,
                    &on_status,
                );
                return Err(err);
            }
        };

        let archive_dir = request
            .archive_dir
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(expand_archive_dir);
        let save_audio_wav = request.save_audio_wav;
        let record_audio = archive_dir.is_some() && save_audio_wav;
        let level_tracker = on_audio_level.map(|cb| Arc::new(AudioLevelTracker::new(cb)));

        // Reset transcript for the new Session
        {
            let mut tr = self.transcript.lock().unwrap();
            *tr = TranscriptState::default();
        }

        let mut remote_worker = match self.spawn_channel_worker(
            Speaker::Others,
            &remote_source,
            Arc::clone(&models),
            context_words.clone(),
            record_audio,
            Arc::clone(&on_transcript),
            Arc::clone(&on_status),
            level_tracker.clone(),
        ) {
            Ok(w) => w,
            Err(err) => {
                self.set_error_status(Some(remote_source), local_source, &err, &on_status);
                return Err(err);
            }
        };

        let local_worker = if let Some(ref local_name) = local_source {
            match self.spawn_channel_worker(
                Speaker::You,
                local_name,
                Arc::clone(&models),
                context_words.clone(),
                record_audio,
                Arc::clone(&on_transcript),
                Arc::clone(&on_status),
                level_tracker.clone(),
            ) {
                Ok(w) => Some(w),
                Err(err) => {
                    // Clean up remote capture and worker so no handles leak
                    remote_worker.stop_capture();
                    let _ = remote_worker.finish_worker();
                    self.set_error_status(Some(remote_source), local_source, &err, &on_status);
                    return Err(err);
                }
            }
        } else {
            None
        };

        let listening_status = SessionStatusPayload {
            state: SessionState::Listening,
            remote_source: Some(remote_source.clone()),
            local_source: local_source.clone(),
            error: None,
            last_archive: None,
        };
        *self.applied_context_words.lock().unwrap() = context_words;
        *self.status.lock().unwrap() = listening_status.clone();
        starting_guard.commit(ActiveSession {
            remote: remote_worker,
            local: local_worker,
            started_at: Local::now(),
            archive_dir,
            save_audio_wav,
            remote_source: Some(remote_source),
            local_source,
            on_status: Arc::clone(&on_status),
            level_tracker,
        });
        on_status(listening_status.clone());
        Ok(listening_status)
    }

    pub fn stop_session(&self) -> Result<SessionStatusPayload, String> {
        let mut active = {
            let mut active_guard = self.active.lock().unwrap();
            match std::mem::replace(&mut *active_guard, ActiveSlot::Idle) {
                ActiveSlot::Running(a) => a,
                ActiveSlot::Starting => {
                    *active_guard = ActiveSlot::Starting;
                    return Ok(self.status());
                }
                ActiveSlot::Idle => return Ok(self.status()),
            }
        };

        // Stop audio capture on both channels first so no new chunks arrive
        active.remote.stop_capture();
        if let Some(ref mut local) = active.local {
            local.stop_capture();
        }

        let finalizing_status = SessionStatusPayload {
            state: SessionState::Finalizing,
            remote_source: active.remote_source.clone(),
            local_source: active.local_source.clone(),
            error: None,
            last_archive: None,
        };
        *self.status.lock().unwrap() = finalizing_status.clone();
        (active.on_status)(finalizing_status);

        let remote_pcm = active.remote.finish_worker();
        let local_pcm = match active.local.as_mut() {
            Some(local) => local.finish_worker(),
            None => Vec::new(),
        };
        if let Some(ref tracker) = active.level_tracker {
            tracker.reset_and_emit();
        }

        let ended_at = Local::now();
        let final_turns = self.transcript.lock().unwrap().turns.clone();

        let final_status = if let Some(ref root) = active.archive_dir {
            match write_session_archive(ArchiveInput {
                archive_root: root,
                started_at: active.started_at,
                ended_at,
                language: LANGUAGE_EN,
                remote_source: active.remote_source.as_deref(),
                local_source: active.local_source.as_deref(),
                turns: &final_turns,
                save_audio_wav: active.save_audio_wav,
                remote_pcm_16k: &remote_pcm,
                local_pcm_16k: &local_pcm,
            }) {
                Ok(archive_info) => SessionStatusPayload {
                    state: SessionState::Idle,
                    remote_source: None,
                    local_source: None,
                    error: None,
                    last_archive: archive_info,
                },
                Err(err) => SessionStatusPayload {
                    state: SessionState::Error,
                    remote_source: None,
                    local_source: None,
                    error: Some(err),
                    last_archive: None,
                },
            }
        } else {
            SessionStatusPayload {
                state: SessionState::Idle,
                remote_source: None,
                local_source: None,
                error: None,
                last_archive: None,
            }
        };

        *self.status.lock().unwrap() = final_status.clone();
        (active.on_status)(final_status.clone());
        Ok(final_status)
    }
}
