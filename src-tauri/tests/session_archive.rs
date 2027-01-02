mod common;

use common::*;
use std::path::PathBuf;
use std::sync::Arc;
use tinycaptions_lib::archive::{write_session_archive, ArchiveInput};
use tinycaptions_lib::asr::{SessionState, StartSessionRequest};
use tinycaptions_lib::audio::DEFAULT_REMOTE_SOURCE;
use tinycaptions_lib::transcript::TranscriptTurn;

#[test]
fn stop_session_auto_saves_markdown_json_and_mixed_mono_wav_archive() {
    let archive_root = temp_path("full");
    let provider = FakeAudioDeviceProvider::new(&[(DEFAULT_REMOTE_SOURCE, false), ("RODE NT-USB", true)]);
    let controller = controller(&provider);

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

    let speech_16k = hello_16k_mono();

    // Remote Source speaks first (48 kHz stereo) followed by trailing silence
    let mut remote_16k = speech_16k.clone();
    remote_16k.extend(vec![0.0f32; 16_000]);
    let remote_48k_stereo = to_48k_stereo(&remote_16k);
    provider.push_audio(DEFAULT_REMOTE_SOURCE,
        &remote_48k_stereo,
        48_000,
        2,
    );

    // Local Source speaks after 1.5s of leading silence (16 kHz mono)
    let mut local_16k = vec![0.0f32; 24_000];
    local_16k.extend(&speech_16k);
    local_16k.extend(vec![0.0f32; 16_000]);
    provider.push_audio("RODE NT-USB", &local_16k, 16_000, 1);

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
    let archive_root = temp_path("no-wav");
    let provider = FakeAudioDeviceProvider::new(&[(DEFAULT_REMOTE_SOURCE, false)]);
    let controller = controller(&provider);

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

    let mut remote_16k = hello_16k_mono();
    remote_16k.extend(vec![0.0f32; 16_000]);
    provider.push_audio(DEFAULT_REMOTE_SOURCE, &remote_16k, 16_000, 1);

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
    let archive_root = temp_path("empty");
    let provider = FakeAudioDeviceProvider::new(&[(DEFAULT_REMOTE_SOURCE, false)]);
    let controller = controller(&provider);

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
    provider.push_audio(DEFAULT_REMOTE_SOURCE, &silence, 16_000, 1);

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
    let blocking_file = temp_path("unwritable-file");
    std::fs::write(&blocking_file, b"not a directory").unwrap();

    let provider = FakeAudioDeviceProvider::new(&[(DEFAULT_REMOTE_SOURCE, false)]);
    let controller = controller(&provider);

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

    let mut remote_16k = hello_16k_mono();
    remote_16k.extend(vec![0.0f32; 16_000]);
    provider.push_audio(DEFAULT_REMOTE_SOURCE, &remote_16k, 16_000, 1);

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

fn start_archiving(
    controller: &tinycaptions_lib::asr::SessionController,
    archive_root: &std::path::Path,
) {
    controller
        .start_session(
            StartSessionRequest {
                archive_dir: Some(archive_root.to_string_lossy().into_owned()),
                ..Default::default()
            },
            Arc::new(|_| {}),
            Arc::new(|_| {}),
        )
        .expect("session should start");
}

#[test]
fn a_session_whose_remote_source_disconnects_is_still_archived() {
    for restart in [false, true] {
        let archive_root = temp_path("disconnect");
        let provider = FakeAudioDeviceProvider::new(&[(DEFAULT_REMOTE_SOURCE, false)]);
        let controller = controller(&provider);
        start_archiving(&controller, &archive_root);
        provider.push_audio(DEFAULT_REMOTE_SOURCE, &hello_16k_mono(), 16_000, 1);
        provider.emit_error(DEFAULT_REMOTE_SOURCE, "stream disconnected");

        if restart {
            start_archiving(&controller, &archive_root);
            assert_eq!(controller.status().state, SessionState::Listening);
            assert!(controller.transcript_snapshot().turns.is_empty());
        } else {
            let stopped = controller.stop_session().unwrap();
            assert_eq!(stopped.state, SessionState::Error);
            assert!(stopped.error.unwrap().contains("stream disconnected"));
        }

        let archive = controller.status().last_archive.expect("should be archived");
        let markdown = std::fs::read_to_string(archive.markdown_path).unwrap();
        assert!(markdown.to_lowercase().contains("meeting"), "{markdown}");
        let _ = std::fs::remove_dir_all(&archive_root);
    }
}

#[test]
fn mixed_wav_contains_both_sources_and_markdown_matches_copy_transcript() {
    let fixture: serde_json::Value =
        serde_json::from_str(include_str!("fixtures/transcript_format.json")).unwrap();
    let turns: Vec<TranscriptTurn> = serde_json::from_value(fixture["turns"].clone()).unwrap();
    let archive_root = temp_path("mix");
    let now = chrono::Local::now();

    let archive = write_session_archive(ArchiveInput {
        archive_root: &archive_root,
        started_at: now,
        ended_at: now,
        language: "en",
        remote_source: None,
        local_source: None,
        turns: &turns,
        save_audio_wav: true,
        remote_pcm_16k: &[0.25, 0.25, 0.9],
        local_pcm_16k: &[0.0, 0.25, 0.9, -0.5],
    })
    .unwrap()
    .unwrap();

    let markdown = std::fs::read_to_string(archive.markdown_path).unwrap();
    let (_header, body) = markdown.split_once("---\n\n").unwrap();
    assert_eq!(body.trim_end(), fixture["markdown"].as_str().unwrap());

    let samples: Vec<f32> = hound::WavReader::open(archive.audio_path.unwrap())
        .unwrap()
        .samples::<i16>()
        .map(|s| s.unwrap() as f32 / i16::MAX as f32)
        .collect();
    assert_eq!(samples.len(), 4);
    for (got, want) in samples.iter().zip([0.25, 0.5, 1.0, -0.5]) {
        assert!((got - want).abs() < 0.01, "got {samples:?}");
    }
    let _ = std::fs::remove_dir_all(&archive_root);
}
