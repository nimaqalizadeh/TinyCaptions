mod common;

use common::*;
use std::sync::{Arc, Mutex};
use tinycaptions_lib::asr::{SessionController, SessionState, StartSessionRequest};
use tinycaptions_lib::audio::{
    AudioDeviceProvider, AudioSourceInfo, CaptureHandle, RawAudioChunk, DEFAULT_REMOTE_SOURCE,
};
use tinycaptions_lib::transcript::{Speaker, TranscriptUpdatePayload};

#[test]
fn session_starts_idle_and_defaults_remote_source_to_blackhole_2ch() {
    let provider = FakeAudioDeviceProvider::new(&[("Built-in Microphone", true), (DEFAULT_REMOTE_SOURCE, false)]);
    let controller = controller(&provider);

    assert_eq!(controller.status().state, SessionState::Idle);
    assert!(provider.opened().is_empty());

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
    assert_eq!(provider.opened(), [DEFAULT_REMOTE_SOURCE]);

    let stopped = controller
        .stop_session()
        .expect("stopping session should succeed");
    assert_eq!(stopped.state, SessionState::Idle);
    assert!(!provider.is_capturing(DEFAULT_REMOTE_SOURCE));
}

#[test]
fn missing_remote_source_surfaces_error_status() {
    let provider = FakeAudioDeviceProvider::new(&[("Built-in Microphone", true)]);
    let controller = controller(&provider);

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
    let provider = FakeAudioDeviceProvider::new(&[(DEFAULT_REMOTE_SOURCE, false)]);
    let controller = controller(&provider);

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

    let stereo_48k = to_48k_stereo(&hello_16k_mono());

    // Feed 48 kHz 2-channel audio in 40 ms chunks (1920 frames * 2 channels = 3840 f32 samples)
    for chunk in stereo_48k.chunks(3840) {
        provider.push_chunk(DEFAULT_REMOTE_SOURCE, chunk, 48_000, 2);
    }
    // Feed 0.5s trailing silence so VAD / end-of-utterance flushes cleanly
    for _ in 0..12 {
        provider.push_chunk(DEFAULT_REMOTE_SOURCE, &[0.0; 3840], 48_000, 2);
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
    let second_updates: Arc<Mutex<Vec<TranscriptUpdatePayload>>> = Arc::new(Mutex::new(Vec::new()));
    let second_updates_cb = Arc::clone(&second_updates);
    controller
        .start_session(
            StartSessionRequest::default(),
            Arc::new(move |payload| {
                second_updates_cb.lock().unwrap().push(payload);
            }),
            Arc::new(|_| {}),
        )
        .expect("second session should start cleanly reusing shared Models");
    let second_snap = controller.transcript_snapshot();
    assert!(
        second_snap.others_live.is_empty(),
        "new session should start with an empty transcript"
    );
    assert!(
        second_snap.session_id > final_snapshot.session_id,
        "new session must have a higher session_id"
    );
    assert_eq!(second_snap.revision, 0);
    assert_eq!(second_updates.lock().unwrap()[0].revision, 0);
    assert_eq!(
        second_updates.lock().unwrap()[0].session_id,
        second_snap.session_id
    );
    assert_eq!(
        controller.stop_session().expect("second stop should succeed").state,
        SessionState::Idle
    );
}

#[test]
fn multi_turn_session_keeps_live_slot_on_latest_turn_and_exposes_uncommitted_partial() {
    let provider = FakeAudioDeviceProvider::new(&[(DEFAULT_REMOTE_SOURCE, false)]);
    let controller = controller(&provider);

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

    let stereo_48k = to_48k_stereo(&hello_16k_mono());

    // Feed two utterances separated by 2.0s of silence so multiple turns commit
    for utterance_idx in 0..2 {
        for chunk in stereo_48k.chunks(3840) {
            provider.push_chunk(DEFAULT_REMOTE_SOURCE, chunk, 48_000, 2);
        }
        let silence_chunks = if utterance_idx == 0 { 50 } else { 15 };
        for _ in 0..silence_chunks {
            provider.push_chunk(DEFAULT_REMOTE_SOURCE, &[0.0; 3840], 48_000, 2);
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
    let provider = FakeAudioDeviceProvider::new(&[(DEFAULT_REMOTE_SOURCE, false)]);
    let controller = controller(&provider);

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
    provider.push_chunk(DEFAULT_REMOTE_SOURCE, &samples, 16_000, 1);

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
