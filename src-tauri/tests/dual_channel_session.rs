mod common;

use common::*;
use std::sync::{Arc, Mutex};
use tinycaptions_lib::asr::{SessionState, StartSessionRequest};
use tinycaptions_lib::audio::DEFAULT_REMOTE_SOURCE;
use tinycaptions_lib::transcript::{
    OverlayTurn, Speaker, TranscriptSnapshotPayload, TranscriptUpdatePayload,
};

fn replay_updates(
    mut state: TranscriptSnapshotPayload,
    updates: &[TranscriptUpdatePayload],
) -> TranscriptSnapshotPayload {
    for update in updates {
        if update.session_id > state.session_id && update.revision == 0 {
            state.session_id = update.session_id;
            state.revision = 0;
            state.turns.clear();
        } else if update.session_id == state.session_id && update.revision <= state.revision {
            continue;
        } else {
            assert_eq!(
                update.session_id, state.session_id,
                "unexpected session_id jump"
            );
            assert_eq!(
                update.revision,
                state.revision + 1,
                "expected strict revision ordering with no gaps"
            );
            state.revision = update.revision;
        }

        if !update.removed_turn_ids.is_empty() {
            state
                .turns
                .retain(|t| !update.removed_turn_ids.contains(&t.id));
        }
        state.turns.extend(update.added_turns.iter().cloned());
        state.turns.sort_by(|a, b| {
            a.start
                .total_cmp(&b.start)
                .then_with(|| a.end.total_cmp(&b.end))
                .then_with(|| a.id.cmp(&b.id))
        });
        state.others_live = update.others_live.clone();
        state.you_live = update.you_live.clone();
        state.others_partial = update.others_partial.clone();
        state.you_partial = update.you_partial.clone();
    }
    state
}

#[test]
fn dual_channel_session_runs_independent_others_and_you_without_interference_and_merges_turns_chronologically()
{
    let provider = FakeAudioDeviceProvider::new(&[(DEFAULT_REMOTE_SOURCE, false), ("RODE NT-USB", true)]);
    let controller = controller(&provider);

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

    let mono_16k = hello_16k_mono();

    // You starts at t=0.0s (16 kHz mono) + 0.6s trailing silence
    let mut you_pcm = mono_16k.clone();
    you_pcm.extend(vec![0.0; 16_000 * 6 / 10]);

    // Others starts at t=1.0s (overlapping You!) in 48 kHz stereo + 0.6s trailing silence
    let mut others_mono = vec![0.0; 16_000];
    others_mono.extend_from_slice(&mono_16k);
    others_mono.extend(vec![0.0; 16_000 * 6 / 10]);
    let others_stereo_48k = to_48k_stereo(&others_mono);

    let you_chunks: Vec<&[f32]> = you_pcm.chunks(640).collect(); // 40ms @ 16k mono
    let others_chunks: Vec<&[f32]> = others_stereo_48k.chunks(3840).collect(); // 40ms @ 48k stereo
    let total_steps = you_chunks.len().max(others_chunks.len());

    for step in 0..total_steps {
        if let Some(chunk) = you_chunks.get(step) {
            provider.push_chunk("RODE NT-USB", chunk, 16_000, 1);
        }
        if let Some(chunk) = others_chunks.get(step) {
            provider.push_chunk(DEFAULT_REMOTE_SOURCE, chunk, 48_000, 2);
        }
    }

    let stopped = controller.stop_session().expect("session should stop");
    assert_eq!(stopped.state, SessionState::Idle);
    assert_eq!(stopped.local_source, None);

    // Verify both capture handles were stopped cleanly
    assert!(!provider.is_capturing(DEFAULT_REMOTE_SOURCE));
    assert!(!provider.is_capturing("RODE NT-USB"));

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

    // Verify strict revision ordering (0, 1, 2, ...) with no gaps and full replay parity
    let session_id = recorded[0].session_id;
    assert!(session_id > 0);
    for (idx, payload) in recorded.iter().enumerate() {
        assert_eq!(payload.session_id, session_id);
        assert_eq!(
            payload.revision, idx as u64,
            "updates must arrive in strict revision order with no gaps"
        );
    }

    let final_snapshot = controller.transcript_snapshot();
    assert_eq!(
        replay_updates(TranscriptSnapshotPayload::default(), &recorded),
        final_snapshot,
        "replaying every incremental update must exactly rebuild the final Transcript after Stop reformat"
    );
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
    let provider = FakeAudioDeviceProvider::new(&[(DEFAULT_REMOTE_SOURCE, false), ("RODE NT-USB", true)]);
    provider.set_open_error(
        "RODE NT-USB",
        "Permission denied for Audio Source RODE NT-USB. Grant Microphone access in System Settings.",
    );

    let controller = controller(&provider);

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
    assert!(!provider.is_capturing(DEFAULT_REMOTE_SOURCE));
}

#[test]
fn mid_session_disconnect_surfaces_clear_error_and_allows_recovery() {
    let provider = FakeAudioDeviceProvider::new(&[(DEFAULT_REMOTE_SOURCE, false), ("Backup Loopback", false), ("RODE NT-USB", true)]);
    let controller = controller(&provider);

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

#[test]
fn turning_off_local_source_mid_session_releases_it_and_keeps_what_was_said() {
    let provider =
        FakeAudioDeviceProvider::new(&[(DEFAULT_REMOTE_SOURCE, false), ("RODE NT-USB", true)]);
    let controller = controller(&provider);
    controller
        .start_session(
            StartSessionRequest {
                local_source_enabled: true,
                ..Default::default()
            },
            Arc::new(|_| {}),
            Arc::new(|_| {}),
        )
        .expect("session should start");

    let mut speech = hello_16k_mono();
    speech.extend(vec![0.0; 16_000]);
    provider.push_audio("RODE NT-USB", &speech, 16_000, 1);

    let status = controller.switch_sources(DEFAULT_REMOTE_SOURCE, false, None);

    assert_eq!(status.state, SessionState::Listening);
    assert_eq!(status.local_source, None);
    assert!(!provider.is_capturing("RODE NT-USB"));
    assert!(provider.is_capturing(DEFAULT_REMOTE_SOURCE));
    assert_eq!(provider.opened(), [DEFAULT_REMOTE_SOURCE, "RODE NT-USB"]);
    let you_turns = |turns: &[OverlayTurn]| {
        turns
            .iter()
            .filter(|t| t.speaker == Speaker::You)
            .count()
    };
    let before = you_turns(&controller.transcript_snapshot().turns);
    assert!(before > 0, "earlier You speech should stay in the Transcript");

    // Turning it back on adds to the same Transcript, after what was already said
    let status = controller.switch_sources(DEFAULT_REMOTE_SOURCE, true, None);
    assert_eq!(status.local_source.as_deref(), Some("RODE NT-USB"));
    provider.push_audio("RODE NT-USB", &speech, 16_000, 1);
    controller.stop_session().expect("session should stop");
    assert!(you_turns(&controller.transcript_snapshot().turns) > before);
}

#[test]
fn switching_remote_source_mid_session_keeps_listening_on_the_new_one() {
    let provider =
        FakeAudioDeviceProvider::new(&[(DEFAULT_REMOTE_SOURCE, false), ("Backup Loopback", false)]);
    let controller = controller(&provider);
    controller
        .start_session(
            StartSessionRequest::default(),
            Arc::new(|_| {}),
            Arc::new(|_| {}),
        )
        .expect("session should start");

    let status = controller.switch_sources("Backup Loopback", false, None);
    assert_eq!(status.state, SessionState::Listening);
    assert_eq!(status.remote_source.as_deref(), Some("Backup Loopback"));
    assert!(!provider.is_capturing(DEFAULT_REMOTE_SOURCE));

    let status = controller.switch_sources("Unplugged", false, None);
    assert_eq!(status.state, SessionState::Error);
    assert!(status.error.unwrap().contains("Unplugged"));
}

#[test]
fn mid_session_snapshot_and_source_changes_preserve_ordered_revisions_and_replay_parity() {
    let provider = FakeAudioDeviceProvider::new(&[
        (DEFAULT_REMOTE_SOURCE, false),
        ("Backup Loopback", false),
        ("RODE NT-USB", true),
    ]);
    let controller = controller(&provider);

    let updates: Arc<Mutex<Vec<TranscriptUpdatePayload>>> = Arc::new(Mutex::new(Vec::new()));
    let updates_cb = Arc::clone(&updates);

    controller
        .start_session(
            StartSessionRequest {
                remote_source: Some(DEFAULT_REMOTE_SOURCE.into()),
                local_source_enabled: true,
                local_source: Some("RODE NT-USB".into()),
                ..Default::default()
            },
            Arc::new(move |payload| {
                updates_cb.lock().unwrap().push(payload);
            }),
            Arc::new(|_| {}),
        )
        .expect("session should start");

    let mut speech = hello_16k_mono();
    speech.extend(vec![0.0; 16_000]);

    // Both speakers talk
    provider.push_audio(DEFAULT_REMOTE_SOURCE, &speech, 16_000, 1);
    provider.push_audio("RODE NT-USB", &speech, 16_000, 1);

    // Turn Local Source off and switch Remote Source mid-Session (flushes the initial workers)
    let status = controller.switch_sources("Backup Loopback", false, None);
    assert_eq!(status.state, SessionState::Listening);

    // Take a mid-Session snapshot while the Session is still actively listening
    let mid_snapshot = controller.transcript_snapshot();
    assert!(mid_snapshot.session_id > 0);
    assert!(mid_snapshot.revision > 0);
    assert!(
        !mid_snapshot.turns.is_empty(),
        "mid-Session snapshot should contain turns committed so far"
    );

    provider.push_audio("Backup Loopback", &speech, 16_000, 1);

    // Turn Local Source back on and continue speaking
    let status = controller.switch_sources("Backup Loopback", true, Some("RODE NT-USB"));
    assert_eq!(status.state, SessionState::Listening);
    provider.push_audio("RODE NT-USB", &speech, 16_000, 1);

    controller.stop_session().expect("session should stop");

    let recorded = updates.lock().unwrap();
    let session_id = recorded[0].session_id;
    for (idx, payload) in recorded.iter().enumerate() {
        assert_eq!(payload.session_id, session_id);
        assert_eq!(
            payload.revision, idx as u64,
            "revisions must stay contiguous across mid-Session source changes"
        );
    }

    let final_snapshot = controller.transcript_snapshot();
    assert!(final_snapshot.revision > mid_snapshot.revision);

    // Replay from scratch matches final snapshot
    assert_eq!(
        replay_updates(TranscriptSnapshotPayload::default(), &recorded),
        final_snapshot
    );

    // Replay from mid-Session snapshot (ignoring already-applied revisions) matches final snapshot
    assert_eq!(replay_updates(mid_snapshot, &recorded), final_snapshot);
}
