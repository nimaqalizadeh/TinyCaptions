use crate::archive::{
    write_session_archive, ArchiveInput, F32FileReader, F32FileWriter, PcmSampleReader,
    SessionArchiveInfo, ARCHIVE_SAMPLE_RATE,
};
use crate::audio::resampler::StreamingResampler;
use crate::audio::{
    resolve_default_local_source, AudioDeviceProvider, CaptureHandle, RawAudioChunk,
    DEFAULT_REMOTE_SOURCE,
};
use crate::settings::{expand_archive_dir, sanitize_context_words};
use crate::transcript::{
    ChannelOrigin, Speaker, TranscriptSnapshotPayload, TranscriptState, TranscriptUpdatePayload,
};
use chrono::{DateTime, Local};
use serde::{Deserialize, Serialize};
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering};
use std::sync::mpsc;
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};
use tinyasr::{Event, Models, Options, Session, DEFAULT_BEAM};

static NEXT_TEMP_DIR_ID: AtomicU64 = AtomicU64::new(1);

pub const LANGUAGE_EN: &str = "en";

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum SessionState {
    #[default]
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

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SessionStatusPayload {
    pub state: SessionState,
    pub remote_source: Option<String>,
    pub local_source: Option<String>,
    pub error: Option<String>,
    pub last_archive: Option<SessionArchiveInfo>,
}

pub fn asr_threads_for_cores(cores: usize) -> usize {
    (cores / 4).clamp(2, 4)
}

pub fn recommended_asr_threads() -> usize {
    let cores = std::thread::available_parallelism()
        .map(|n| n.get())
        .unwrap_or(4);
    asr_threads_for_cores(cores)
}

fn session_options() -> Options {
    Options {
        clock: None,
        decode_rtf: 0.1,
        beam: DEFAULT_BEAM,
        low_cpu: true,
    }
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AudioLevelPayload {
    pub others: f32,
    pub you: f32,
}

impl AudioLevelPayload {
    fn level_mut(&mut self, speaker: Speaker) -> &mut f32 {
        match speaker {
            Speaker::Others => &mut self.others,
            Speaker::You => &mut self.you,
        }
    }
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
            *guard.0.level_mut(speaker) = rms;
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

    fn silence(&self, speaker: Speaker) {
        let payload = {
            let mut guard = self.state.lock().unwrap();
            *guard.0.level_mut(speaker) = 0.0;
            guard.0
        };
        (self.callback)(payload);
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

fn apply_and_emit_events(
    transcript: &Mutex<TranscriptState>,
    emit_lock: &Mutex<()>,
    origin: ChannelOrigin,
    events: Vec<Event>,
    on_transcript: &TranscriptCallback,
) {
    if events.is_empty() {
        return;
    }
    let _emit_guard = emit_lock.lock().unwrap();
    let payload = {
        let mut tr = transcript.lock().unwrap();
        tr.apply_events(origin, events)
    };
    if let Some(payload) = payload {
        on_transcript(payload);
    }
}

enum WorkerMsg {
    Audio(RawAudioChunk),
    Stop,
}

struct WorkerAudioOutcome {
    written_samples: u64,
    audio_error: Option<String>,
}

struct ChannelAudioRecorder {
    writer: F32FileWriter,
    written_samples: u64,
    pending_silence_samples: u64,
}

impl ChannelAudioRecorder {
    fn write_chunk(&mut self, pcm_16k: &[f32]) -> Result<(), String> {
        if pcm_16k.is_empty() {
            return Ok(());
        }
        if self.pending_silence_samples > 0 {
            self.writer.write_silence(self.pending_silence_samples)?;
            self.written_samples += self.pending_silence_samples;
            self.pending_silence_samples = 0;
        }
        self.writer.write_samples(pcm_16k)?;
        self.written_samples += pcm_16k.len() as u64;
        Ok(())
    }

    fn finish(mut self) -> Result<u64, String> {
        self.writer.flush()?;
        Ok(self.written_samples)
    }
}

struct SessionTempDir {
    path: PathBuf,
    active_registry: Arc<Mutex<Option<PathBuf>>>,
}

impl SessionTempDir {
    fn create(root: &Path, active_registry: Arc<Mutex<Option<PathBuf>>>) -> Result<Self, String> {
        let mut active = active_registry.lock().unwrap();
        fs::create_dir_all(root).map_err(|e| {
            format!(
                "Failed to prepare temporary Session audio directory {}: {e}",
                root.display()
            )
        })?;
        let pid = std::process::id();
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or(0);
        let seq = NEXT_TEMP_DIR_ID.fetch_add(1, Ordering::Relaxed);
        let path = root.join(format!("session-{pid}-{nanos}-{seq}"));
        fs::create_dir(&path).map_err(|e| {
            format!(
                "Failed to create temporary Session audio folder {}: {e}",
                path.display()
            )
        })?;
        *active = Some(path.clone());
        drop(active);
        Ok(Self {
            path,
            active_registry,
        })
    }

    fn path(&self) -> &Path {
        &self.path
    }
}

fn parse_session_dir_pid(path: &Path) -> Option<u32> {
    let name = path.file_name()?.to_str()?;
    let rest = name.strip_prefix("session-")?;
    let pid_str = rest.split('-').next()?;
    pid_str.parse::<u32>().ok()
}

#[cfg(unix)]
fn is_process_alive(pid: u32) -> bool {
    if pid == 0 {
        return false;
    }
    match std::process::Command::new("kill")
        .args(["-0", &pid.to_string()])
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::null())
        .output()
    {
        Ok(output) => {
            if output.status.success() {
                true
            } else {
                let stderr = String::from_utf8_lossy(&output.stderr);
                stderr.to_ascii_lowercase().contains("operation not permitted")
            }
        }
        Err(_) => false,
    }
}

#[cfg(not(unix))]
fn is_process_alive(_pid: u32) -> bool {
    false
}

impl Drop for SessionTempDir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.path);
        let mut active = self.active_registry.lock().unwrap();
        if active.as_deref() == Some(self.path.as_path()) {
            *active = None;
        }
    }
}

struct ChannelWorker {
    capture_handle: Option<Box<dyn CaptureHandle>>,
    worker_tx: mpsc::SyncSender<WorkerMsg>,
    worker_join: thread::JoinHandle<WorkerAudioOutcome>,
}

/// One speaker's side of a Session. Its Audio Source can be closed and reopened
/// while the Session runs, so the temporary audio file outlives any single worker.
struct Channel {
    speaker: Speaker,
    source: Option<String>,
    worker: Option<ChannelWorker>,
    audio_file_path: Option<PathBuf>,
    written_samples: u64,
    audio_error: Option<String>,
}

impl Channel {
    fn new(speaker: Speaker) -> Self {
        Self {
            speaker,
            source: None,
            worker: None,
            audio_file_path: None,
            written_samples: 0,
            audio_error: None,
        }
    }

    fn temp_file_name(&self) -> &'static str {
        match self.speaker {
            Speaker::Others => "remote.f32",
            Speaker::You => "local.f32",
        }
    }

    fn open_source(&self) -> Option<&str> {
        self.worker.as_ref().and(self.source.as_deref())
    }

    fn stop_capture(&mut self) {
        if let Some(worker) = self.worker.as_mut() {
            drop(worker.capture_handle.take());
        }
    }

    /// Stops capture, lets the recognizer finalize, and flushes the temporary
    /// audio file so it can be reopened on a source switch or read at Stop.
    fn close(&mut self) {
        self.stop_capture();
        let Some(worker) = self.worker.take() else {
            return;
        };
        let _ = worker.worker_tx.send(WorkerMsg::Stop);
        if let Ok(outcome) = worker.worker_join.join() {
            self.written_samples = outcome.written_samples;
            if let Some(err) = outcome.audio_error {
                self.audio_error.get_or_insert(err);
            }
        }
    }

    fn open_audio_recorder(
        &mut self,
        temp_audio_dir: Option<&Path>,
        offset_secs: f32,
    ) -> Option<ChannelAudioRecorder> {
        if self.audio_error.is_some() {
            return None;
        }
        let dir = temp_audio_dir?;
        let file_name = self.temp_file_name();
        let path = self
            .audio_file_path
            .get_or_insert_with(|| dir.join(file_name))
            .clone();
        match F32FileWriter::open_append(&path) {
            Ok(writer) => {
                let target_offset_samples =
                    (offset_secs.max(0.0) * ARCHIVE_SAMPLE_RATE as f32).round() as u64;
                let pending_silence_samples =
                    target_offset_samples.saturating_sub(self.written_samples);
                Some(ChannelAudioRecorder {
                    writer,
                    written_samples: self.written_samples,
                    pending_silence_samples,
                })
            }
            Err(err) => {
                self.audio_error = Some(err);
                None
            }
        }
    }

    fn open_audio_reader(&self) -> Result<Option<F32FileReader>, String> {
        if self.written_samples == 0 {
            return Ok(None);
        }
        let Some(path) = self.audio_file_path.as_deref() else {
            return Ok(None);
        };
        F32FileReader::open(path).map(Some)
    }
}

/// What every channel of a Session shares.
struct SessionContext {
    models: Arc<Models>,
    context_words: Vec<String>,
    record_audio: bool,
    started: Instant,
    on_transcript: TranscriptCallback,
    on_status: StatusCallback,
    level_tracker: Option<Arc<AudioLevelTracker>>,
}

struct ActiveSession {
    context: SessionContext,
    remote: Channel,
    local: Channel,
    started_at: DateTime<Local>,
    archive_dir: Option<PathBuf>,
    temp_audio_dir: Option<SessionTempDir>,
    audio_error: Option<String>,
}

impl ActiveSession {
    fn close(&mut self) {
        // Stop capture on both channels first so no new chunks arrive
        self.remote.stop_capture();
        self.local.stop_capture();
        self.remote.close();
        self.local.close();
        if let Some(tracker) = &self.context.level_tracker {
            tracker.reset_and_emit();
        }
    }

    fn status(&self, state: SessionState) -> SessionStatusPayload {
        SessionStatusPayload {
            state,
            remote_source: self.remote.open_source().map(str::to_string),
            local_source: self.local.open_source().map(str::to_string),
            ..Default::default()
        }
    }
}

enum ActiveSlot {
    Idle,
    Starting,
    Running(Box<ActiveSession>),
}

struct StartingGuard<'a> {
    active: &'a Mutex<ActiveSlot>,
    committed: bool,
}

impl<'a> StartingGuard<'a> {
    fn commit(mut self, session: ActiveSession) {
        *self.active.lock().unwrap() = ActiveSlot::Running(Box::new(session));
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
    temp_audio_dir: PathBuf,
    active_temp_dir: Arc<Mutex<Option<PathBuf>>>,
    shared_models: Mutex<Option<Arc<Models>>>,
    models_load_count: AtomicUsize,
    status: Arc<Mutex<SessionStatusPayload>>,
    applied_context_words: Mutex<Vec<String>>,
    next_session_id: AtomicU64,
    transcript: Arc<Mutex<TranscriptState>>,
    transcript_emit_lock: Arc<Mutex<()>>,
    active: Mutex<ActiveSlot>,
}

impl SessionController {
    pub fn new(provider: Arc<dyn AudioDeviceProvider>, models_dir: PathBuf) -> Self {
        let default_temp = std::env::temp_dir()
            .join("tinycaptions")
            .join("session-audio");
        Self::with_temp_audio_dir(provider, models_dir, default_temp)
    }

    pub fn with_temp_audio_dir(
        provider: Arc<dyn AudioDeviceProvider>,
        models_dir: PathBuf,
        temp_audio_dir: PathBuf,
    ) -> Self {
        Self {
            provider,
            models_dir,
            temp_audio_dir,
            active_temp_dir: Arc::new(Mutex::new(None)),
            shared_models: Mutex::new(None),
            models_load_count: AtomicUsize::new(0),
            status: Arc::new(Mutex::new(SessionStatusPayload::default())),
            applied_context_words: Mutex::new(Vec::new()),
            next_session_id: AtomicU64::new(0),
            transcript: Arc::new(Mutex::new(TranscriptState::default())),
            transcript_emit_lock: Arc::new(Mutex::new(())),
            active: Mutex::new(ActiveSlot::Idle),
        }
    }

    /// Removes stale crash-leftover temporary Session audio files from the
    /// app-owned temporary directory without touching any active Session or
    /// any temporary folder owned by another currently live process.
    pub fn cleanup_stale_temp_audio(&self) {
        let active_guard = self.active_temp_dir.lock().unwrap();
        let Ok(entries) = fs::read_dir(&self.temp_audio_dir) else {
            return;
        };
        let current_pid = std::process::id();
        for entry in entries.flatten() {
            let path = entry.path();
            if active_guard.as_deref() == Some(path.as_path()) {
                continue;
            }
            if let Some(pid) = parse_session_dir_pid(&path)
                && pid != current_pid
                && is_process_alive(pid)
            {
                continue;
            }
            if path.is_dir() {
                let _ = fs::remove_dir_all(&path);
            } else {
                let _ = fs::remove_file(&path);
            }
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

    pub fn transcript_snapshot(&self) -> TranscriptSnapshotPayload {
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

    fn open_channel(
        &self,
        context: &SessionContext,
        temp_audio_dir: Option<&Path>,
        channel: &mut Channel,
        source_name: &str,
        offset_secs: f32,
    ) -> Result<(), String> {
        let speaker = channel.speaker;
        let (worker_tx, worker_rx) = mpsc::sync_channel::<WorkerMsg>(256);
        let audio_tx = worker_tx.clone();
        let status_ref = Arc::clone(&self.status);
        let on_status = Arc::clone(&context.on_status);
        let err_source_name = source_name.to_string();

        let capture_handle = self.provider.open_capture(
            source_name,
            Box::new(move |chunk| {
                // Never block the real-time audio callback thread
                let _ = audio_tx.try_send(WorkerMsg::Audio(chunk));
            }),
            Box::new(move |raw_err| {
                let formatted = if raw_err.contains(&err_source_name) {
                    raw_err
                } else {
                    format!("{} {err_source_name}: {raw_err}", speaker.source_term())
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

        let mut recorder = if context.record_audio {
            channel.open_audio_recorder(temp_audio_dir, offset_secs)
        } else {
            None
        };

        let origin = self
            .transcript
            .lock()
            .unwrap()
            .open_channel(speaker, offset_secs);
        let transcript_ref = Arc::clone(&self.transcript);
        let emit_lock_ref = Arc::clone(&self.transcript_emit_lock);
        let models = Arc::clone(&context.models);
        let context_words = context.context_words.clone();
        let on_transcript = Arc::clone(&context.on_transcript);
        let level_tracker = context.level_tracker.clone();
        let initial_written_samples = channel.written_samples;
        let (init_tx, init_rx) = mpsc::channel::<Result<(), String>>();

        let worker_join = thread::Builder::new()
            .name(format!("tinyasr-{}", speaker.label().to_lowercase()))
            .spawn(move || {
                let mut session = match Session::new(&models, LANGUAGE_EN, session_options()) {
                    Ok(s) => s,
                    Err(e) => {
                        let _ = init_tx.send(Err(format!(
                            "Failed to create TinyASR English session: {e}"
                        )));
                        return WorkerAudioOutcome {
                            written_samples: initial_written_samples,
                            audio_error: None,
                        };
                    }
                };
                if !context_words.is_empty() {
                    let phrase_refs: Vec<&str> =
                        context_words.iter().map(|s| s.as_str()).collect();
                    session.set_context_phrases(&phrase_refs, 0.0);
                }
                let _ = init_tx.send(Ok(()));

                let mut resampler: Option<StreamingResampler> = None;
                let mut audio_error: Option<String> = None;
                let mut written_samples = initial_written_samples;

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
                            if let Some(rec) = recorder.as_mut() {
                                if let Err(err) = rec.write_chunk(&pcm_16k) {
                                    audio_error = Some(err);
                                    recorder = None;
                                } else {
                                    written_samples = rec.written_samples;
                                }
                            }
                            let events = session.push(&pcm_16k);
                            apply_and_emit_events(
                                &transcript_ref,
                                &emit_lock_ref,
                                origin,
                                events,
                                &on_transcript,
                            );
                        }
                        WorkerMsg::Stop => {
                            let final_events = session.finish();
                            apply_and_emit_events(
                                &transcript_ref,
                                &emit_lock_ref,
                                origin,
                                final_events,
                                &on_transcript,
                            );
                            break;
                        }
                    }
                }

                if let Some(rec) = recorder {
                    match rec.finish() {
                        Ok(total) => written_samples = total,
                        Err(err) => {
                            audio_error.get_or_insert(err);
                        }
                    }
                }

                WorkerAudioOutcome {
                    written_samples,
                    audio_error,
                }
            })
            .map_err(|e| format!("Failed to spawn ASR worker thread: {e}"))?;

        let init = init_rx
            .recv()
            .unwrap_or_else(|_| Err("ASR worker thread exited unexpectedly".to_string()));
        if let Err(err) = init {
            drop(capture_handle);
            let _ = worker_join.join();
            return Err(err);
        }

        channel.source = Some(source_name.to_string());
        channel.worker = Some(ChannelWorker {
            capture_handle: Some(capture_handle),
            worker_tx,
            worker_join,
        });
        Ok(())
    }

    fn resolve_local_source(
        &self,
        requested: Option<&str>,
        remote_source: &str,
    ) -> Result<String, String> {
        if let Some(name) = requested.map(str::trim).filter(|s| !s.is_empty()) {
            return Ok(name.to_string());
        }
        resolve_default_local_source(&self.provider.list_audio_sources()?, remote_source)
            .ok_or_else(|| {
                "No Local Source available. Connect an Audio Source or disable Local Source."
                    .to_string()
            })
    }

    fn publish_status(
        &self,
        status: SessionStatusPayload,
        on_status: &StatusCallback,
    ) -> SessionStatusPayload {
        *self.status.lock().unwrap() = status.clone();
        on_status(status.clone());
        status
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
        let failed_session = {
            let mut active_guard = self.active.lock().unwrap();
            match std::mem::replace(&mut *active_guard, ActiveSlot::Starting) {
                ActiveSlot::Idle => None,
                ActiveSlot::Starting => {
                    return Err("Session is already starting".to_string());
                }
                ActiveSlot::Running(existing) => {
                    if self.status.lock().unwrap().state == SessionState::Error {
                        Some(*existing)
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

        // A Session whose Remote Source failed still holds a Transcript. Save it
        // first, and keep it in memory if saving fails.
        let last_archive = match failed_session {
            Some(failed) => {
                let finished = self.finish_session(failed, None);
                if let Some(err) = finished.error {
                    return Err(err);
                }
                finished.last_archive
            }
            None => None,
        };

        let remote_source = request
            .remote_source
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .unwrap_or(DEFAULT_REMOTE_SOURCE)
            .to_string();
        let mut local_source = None;

        match self.open_session(
            &request,
            &remote_source,
            &mut local_source,
            on_transcript,
            &on_status,
            on_audio_level,
        ) {
            Ok(session) => {
                let status = SessionStatusPayload {
                    last_archive,
                    ..session.status(SessionState::Listening)
                };
                starting_guard.commit(session);
                Ok(self.publish_status(status, &on_status))
            }
            Err(err) => {
                self.publish_status(
                    SessionStatusPayload {
                        state: SessionState::Error,
                        remote_source: Some(remote_source),
                        local_source,
                        error: Some(err.clone()),
                        last_archive,
                    },
                    &on_status,
                );
                Err(err)
            }
        }
    }

    fn open_session(
        &self,
        request: &StartSessionRequest,
        remote_source: &str,
        local_source: &mut Option<String>,
        on_transcript: TranscriptCallback,
        on_status: &StatusCallback,
        on_audio_level: Option<AudioLevelCallback>,
    ) -> Result<ActiveSession, String> {
        if request.local_source_enabled {
            *local_source =
                Some(self.resolve_local_source(request.local_source.as_deref(), remote_source)?);
        }
        let models = self.ensure_models()?;
        let archive_dir = request
            .archive_dir
            .as_deref()
            .filter(|s| !s.trim().is_empty())
            .map(expand_archive_dir);
        let context_words = sanitize_context_words(&request.context_words);
        *self.applied_context_words.lock().unwrap() = context_words.clone();

        // Clear the previous Session's Transcript here and on screen
        let session_id = self.next_session_id.fetch_add(1, Ordering::SeqCst) + 1;
        {
            let _emit_guard = self.transcript_emit_lock.lock().unwrap();
            let initial_update = self
                .transcript
                .lock()
                .unwrap()
                .reset_for_session(session_id);
            on_transcript(initial_update);
        }

        let record_audio = archive_dir.is_some() && request.save_audio_wav;
        let (temp_audio_dir, audio_error) = if record_audio {
            match SessionTempDir::create(&self.temp_audio_dir, Arc::clone(&self.active_temp_dir)) {
                Ok(dir) => (Some(dir), None),
                Err(err) => (None, Some(err)),
            }
        } else {
            (None, None)
        };

        let mut session = ActiveSession {
            context: SessionContext {
                models,
                context_words,
                record_audio,
                started: Instant::now(),
                on_transcript,
                on_status: Arc::clone(on_status),
                level_tracker: on_audio_level.map(|cb| Arc::new(AudioLevelTracker::new(cb))),
            },
            remote: Channel::new(Speaker::Others),
            local: Channel::new(Speaker::You),
            started_at: Local::now(),
            archive_dir,
            temp_audio_dir,
            audio_error,
        };
        let temp_path = session.temp_audio_dir.as_ref().map(SessionTempDir::path);
        self.open_channel(
            &session.context,
            temp_path,
            &mut session.remote,
            remote_source,
            0.0,
        )?;
        if let Some(name) = local_source.as_deref() {
            let temp_path = session.temp_audio_dir.as_ref().map(SessionTempDir::path);
            if let Err(err) =
                self.open_channel(&session.context, temp_path, &mut session.local, name, 0.0)
            {
                session.close();
                return Err(err);
            }
        }
        Ok(session)
    }

    /// Applies an Audio Source change to the running Session. Does nothing when no
    /// Session is listening; the next one reads the saved settings.
    pub fn switch_sources(
        &self,
        remote_source: &str,
        local_source_enabled: bool,
        local_source: Option<&str>,
    ) -> SessionStatusPayload {
        let mut session = {
            let mut active_guard = self.active.lock().unwrap();
            if self.status.lock().unwrap().state != SessionState::Listening {
                return self.status();
            }
            match std::mem::replace(&mut *active_guard, ActiveSlot::Starting) {
                ActiveSlot::Running(session) => *session,
                other => {
                    *active_guard = other;
                    return self.status();
                }
            }
        };

        let temp_path = session
            .temp_audio_dir
            .as_ref()
            .map(|d| d.path().to_path_buf());
        let remote_result = self.switch_channel(
            &session.context,
            temp_path.as_deref(),
            &mut session.remote,
            Some(remote_source.to_string()),
        );
        let local_result = match local_source_enabled
            .then(|| self.resolve_local_source(local_source, remote_source))
            .transpose()
        {
            Ok(wanted) => self.switch_channel(
                &session.context,
                temp_path.as_deref(),
                &mut session.local,
                wanted,
            ),
            Err(err) => self
                .switch_channel(&session.context, temp_path.as_deref(), &mut session.local, None)
                .and(Err(err)),
        };

        let state = if remote_result.is_ok() {
            SessionState::Listening
        } else {
            SessionState::Error
        };
        let status = SessionStatusPayload {
            error: remote_result.and(local_result).err(),
            ..session.status(state)
        };
        let on_status = Arc::clone(&session.context.on_status);
        *self.active.lock().unwrap() = ActiveSlot::Running(Box::new(session));
        self.publish_status(status, &on_status)
    }

    fn switch_channel(
        &self,
        context: &SessionContext,
        temp_audio_dir: Option<&Path>,
        channel: &mut Channel,
        wanted: Option<String>,
    ) -> Result<(), String> {
        if channel.open_source() == wanted.as_deref() {
            return Ok(());
        }
        channel.close();
        if let Some(tracker) = &context.level_tracker {
            tracker.silence(channel.speaker);
        }
        match wanted {
            Some(name) => {
                let offset_secs = context.started.elapsed().as_secs_f32();
                self.open_channel(context, temp_audio_dir, channel, &name, offset_secs)
            }
            None => Ok(()),
        }
    }

    pub fn stop_session(&self) -> Result<SessionStatusPayload, String> {
        let session = {
            let mut active_guard = self.active.lock().unwrap();
            match std::mem::replace(&mut *active_guard, ActiveSlot::Idle) {
                ActiveSlot::Running(session) => *session,
                other => {
                    *active_guard = other;
                    return Ok(self.status());
                }
            }
        };
        // Keep showing why a failed Session ended after it has been saved
        let failure = Some(self.status()).filter(|s| s.state == SessionState::Error);
        Ok(self.finish_session(session, failure.and_then(|s| s.error)))
    }

    /// The only way a Session ends: finalize recognition, write the Session
    /// Archive, and publish the outcome.
    fn finish_session(
        &self,
        mut session: ActiveSession,
        failure: Option<String>,
    ) -> SessionStatusPayload {
        let on_status = Arc::clone(&session.context.on_status);
        self.publish_status(session.status(SessionState::Finalizing), &on_status);
        session.close();

        let turns = self.transcript.lock().unwrap().turns().to_vec();
        let mut recorded_audio_error = session
            .audio_error
            .take()
            .or_else(|| session.remote.audio_error.take())
            .or_else(|| session.local.audio_error.take());

        let archived = match &session.archive_dir {
            Some(root) => {
                let mut remote_reader = None;
                let mut local_reader = None;
                if !turns.is_empty()
                    && session.context.record_audio
                    && recorded_audio_error.is_none()
                {
                    match session.remote.open_audio_reader() {
                        Ok(r) => remote_reader = r,
                        Err(err) => recorded_audio_error = Some(err),
                    }
                    if recorded_audio_error.is_none() {
                        match session.local.open_audio_reader() {
                            Ok(l) => local_reader = l,
                            Err(err) => recorded_audio_error = Some(err),
                        }
                    }
                }
                let save_audio_wav =
                    session.context.record_audio && recorded_audio_error.is_none();
                write_session_archive(ArchiveInput {
                    archive_root: root,
                    started_at: session.started_at,
                    ended_at: Local::now(),
                    language: LANGUAGE_EN,
                    remote_source: session.remote.source.as_deref(),
                    local_source: session.local.source.as_deref(),
                    turns: &turns,
                    save_audio_wav,
                    remote_audio: remote_reader
                        .as_mut()
                        .map(|r| r as &mut dyn PcmSampleReader),
                    local_audio: local_reader
                        .as_mut()
                        .map(|l| l as &mut dyn PcmSampleReader),
                })
            }
            None => Ok(None),
        };

        // Always delete temporary Session audio before publishing Stop status
        drop(session);

        let (last_archive, archive_error, wav_error) = match archived {
            Ok(Some(outcome)) => (Some(outcome.info), None, outcome.audio_error),
            Ok(None) => (None, None, None),
            Err(err) => (None, Some(err), None),
        };
        let audio_error = recorded_audio_error.or(wav_error);
        let errors: Vec<String> = failure
            .into_iter()
            .chain(archive_error)
            .chain(audio_error)
            .collect();
        let error = (!errors.is_empty()).then(|| errors.join(" "));
        self.publish_status(
            SessionStatusPayload {
                state: if error.is_some() {
                    SessionState::Error
                } else {
                    SessionState::Idle
                },
                error,
                last_archive,
                ..Default::default()
            },
            &on_status,
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn asr_threads_uses_quarter_of_logical_cores_clamped_to_two_through_four() {
        assert_eq!(asr_threads_for_cores(1), 2);
        assert_eq!(asr_threads_for_cores(4), 2);
        assert_eq!(asr_threads_for_cores(8), 2);
        assert_eq!(asr_threads_for_cores(12), 3);
        assert_eq!(asr_threads_for_cores(16), 4);
        assert_eq!(asr_threads_for_cores(24), 4);
        assert_eq!(asr_threads_for_cores(64), 4);

        let host_threads = recommended_asr_threads();
        assert!(
            (2..=4).contains(&host_threads),
            "recommended_asr_threads() must stay within 2..=4, got {host_threads}"
        );
    }

    #[test]
    fn session_options_enables_power_saving_with_default_beam() {
        let opts = session_options();
        assert!(opts.low_cpu, "TinyASR power-saving mode must be enabled");
        assert_eq!(
            opts.beam, DEFAULT_BEAM,
            "TinyASR must keep the default beam width"
        );
    }
}
