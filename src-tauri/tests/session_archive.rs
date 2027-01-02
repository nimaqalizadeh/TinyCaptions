mod common;

use common::*;
use std::path::PathBuf;
use std::sync::Arc;
use tinycaptions_lib::archive::{
    write_session_archive, ArchiveInput, F32FileReader, F32FileWriter, PcmSampleReader,
    SlicePcmReader,
};
use tinycaptions_lib::asr::{SessionController, SessionState, StartSessionRequest};
use tinycaptions_lib::audio::{AudioDeviceProvider, DEFAULT_REMOTE_SOURCE};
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

    let mut remote = SlicePcmReader::new(&[0.25, 0.25, 0.9]);
    let mut local = SlicePcmReader::new(&[0.0, 0.25, 0.9, -0.5]);

    let outcome = write_session_archive(ArchiveInput {
        archive_root: &archive_root,
        started_at: now,
        ended_at: now,
        language: "en",
        remote_source: None,
        local_source: None,
        turns: &turns,
        save_audio_wav: true,
        remote_audio: Some(&mut remote),
        local_audio: Some(&mut local),
    })
    .unwrap()
    .unwrap();
    assert_eq!(outcome.audio_error, None);
    let archive = outcome.info;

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

#[test]
fn block_wise_wav_archive_mixes_multi_block_two_channel_recordings() {
    let fixture: serde_json::Value =
        serde_json::from_str(include_str!("fixtures/transcript_format.json")).unwrap();
    let turns: Vec<TranscriptTurn> = serde_json::from_value(fixture["turns"].clone()).unwrap();
    let archive_root = temp_path("multi-block");
    let spool_dir = temp_path("multi-block-spool");
    std::fs::create_dir_all(&spool_dir).unwrap();

    let remote_path = spool_dir.join("remote.f32");
    let local_path = spool_dir.join("local.f32");

    let remote_samples: Vec<f32> = (0..12_345)
        .map(|i| if i % 100 < 50 { 0.3 } else { -0.2 })
        .collect();
    let local_samples: Vec<f32> = (0..9_876)
        .map(|i| if i % 80 < 40 { 0.25 } else { -0.15 })
        .collect();

    {
        let mut rw = F32FileWriter::open_append(&remote_path).unwrap();
        for chunk in remote_samples.chunks(513) {
            rw.write_samples(chunk).unwrap();
        }
        rw.flush().unwrap();

        let mut lw = F32FileWriter::open_append(&local_path).unwrap();
        for chunk in local_samples.chunks(777) {
            lw.write_samples(chunk).unwrap();
        }
        lw.flush().unwrap();
    }

    let mut remote_reader = F32FileReader::open(&remote_path).unwrap();
    let mut local_reader = F32FileReader::open(&local_path).unwrap();
    let now = chrono::Local::now();

    let outcome = write_session_archive(ArchiveInput {
        archive_root: &archive_root,
        started_at: now,
        ended_at: now,
        language: "en",
        remote_source: Some(DEFAULT_REMOTE_SOURCE),
        local_source: Some("RODE NT-USB"),
        turns: &turns,
        save_audio_wav: true,
        remote_audio: Some(&mut remote_reader),
        local_audio: Some(&mut local_reader),
    })
    .unwrap()
    .unwrap();
    assert_eq!(outcome.audio_error, None);

    let wav_samples: Vec<f32> = hound::WavReader::open(outcome.info.audio_path.unwrap())
        .unwrap()
        .samples::<i16>()
        .map(|s| s.unwrap() as f32 / i16::MAX as f32)
        .collect();
    assert_eq!(wav_samples.len(), remote_samples.len());
    for i in [0, 4095, 4096, 8191, 8192, 9875, 9876, 12_344] {
        let r = remote_samples[i];
        let l = local_samples.get(i).copied().unwrap_or(0.0);
        let expected = tinycaptions_lib::archive::soft_clip(r + l);
        assert!(
            (wav_samples[i] - expected).abs() < 0.002,
            "sample {i}: got {}, expected {}",
            wav_samples[i],
            expected
        );
    }

    let _ = std::fs::remove_dir_all(&archive_root);
    let _ = std::fs::remove_dir_all(&spool_dir);
}

#[test]
fn archive_writes_both_transcript_files_and_removes_partial_wav_when_audio_read_fails() {
    struct FailingAfterFirstBlockReader {
        calls: usize,
    }
    impl PcmSampleReader for FailingAfterFirstBlockReader {
        fn read_samples(&mut self, buf: &mut [f32]) -> Result<usize, String> {
            self.calls += 1;
            if self.calls == 1 {
                for s in buf.iter_mut() {
                    *s = 0.25;
                }
                Ok(buf.len())
            } else {
                Err("simulated audio disk read failure".to_string())
            }
        }
    }

    let fixture: serde_json::Value =
        serde_json::from_str(include_str!("fixtures/transcript_format.json")).unwrap();
    let turns: Vec<TranscriptTurn> = serde_json::from_value(fixture["turns"].clone()).unwrap();
    let archive_root = temp_path("audio-fail");
    let now = chrono::Local::now();
    let mut failing_remote = FailingAfterFirstBlockReader { calls: 0 };

    let outcome = write_session_archive(ArchiveInput {
        archive_root: &archive_root,
        started_at: now,
        ended_at: now,
        language: "en",
        remote_source: Some(DEFAULT_REMOTE_SOURCE),
        local_source: None,
        turns: &turns,
        save_audio_wav: true,
        remote_audio: Some(&mut failing_remote),
        local_audio: None,
    })
    .expect("transcript archive should still succeed when audio fails")
    .expect("non-empty transcript should create an archive");

    let audio_err = outcome
        .audio_error
        .expect("audio failure should be reported");
    assert!(
        audio_err.to_lowercase().contains("audio"),
        "error should name the audio problem, got: {audio_err}"
    );
    assert!(outcome.info.audio_path.is_none());

    let dir = PathBuf::from(&outcome.info.directory);
    assert!(dir.join("transcript.md").exists(), "transcript.md must exist");
    assert!(
        dir.join("transcript.json").exists(),
        "transcript.json must exist"
    );
    assert!(
        !dir.join("audio.wav").exists(),
        "incomplete audio.wav must not be left behind"
    );

    let json_raw = std::fs::read_to_string(dir.join("transcript.json")).unwrap();
    let parsed: serde_json::Value = serde_json::from_str(&json_raw).unwrap();
    assert!(parsed["audioFile"].is_null());

    let _ = std::fs::remove_dir_all(&archive_root);
}

fn count_dir_entries(path: &std::path::Path) -> usize {
    if !path.exists() {
        return 0;
    }
    std::fs::read_dir(path)
        .map(|entries| entries.count())
        .unwrap_or(0)
}

#[test]
fn temp_audio_is_stored_in_app_temp_dir_and_cleaned_up_after_normal_empty_and_disconnected_sessions()
{
    let temp_audio_dir = temp_path("temp-audio-lifecycle");
    let archive_root = temp_path("archive-lifecycle");
    let provider = FakeAudioDeviceProvider::new(&[(DEFAULT_REMOTE_SOURCE, false)]);
    let controller = SessionController::with_temp_audio_dir(
        Arc::clone(&provider) as Arc<dyn AudioDeviceProvider>,
        models_dir(),
        temp_audio_dir.clone(),
    );

    // 1. Normal Session: temp files created in temp_audio_dir (not archive_root) and deleted on stop
    controller
        .start_session(
            StartSessionRequest {
                archive_dir: Some(archive_root.to_string_lossy().into_owned()),
                save_audio_wav: true,
                ..Default::default()
            },
            Arc::new(|_| {}),
            Arc::new(|_| {}),
        )
        .unwrap();
    let mut speech = hello_16k_mono();
    speech.extend(vec![0.0f32; 16_000]);
    provider.push_audio(DEFAULT_REMOTE_SOURCE, &speech, 16_000, 1);

    assert!(
        count_dir_entries(&temp_audio_dir) > 0,
        "temp audio directory should hold active Session files during a Session"
    );
    assert!(
        !archive_root.exists(),
        "temp audio must not be placed inside the Session Archive folder"
    );

    let stopped = controller.stop_session().unwrap();
    assert_eq!(stopped.state, SessionState::Idle);
    assert!(stopped.last_archive.is_some());
    assert_eq!(
        count_dir_entries(&temp_audio_dir),
        0,
        "temp audio files must be deleted after normal Stop"
    );

    // 2. Empty/zero-speech Session: temp files deleted on stop
    controller
        .start_session(
            StartSessionRequest {
                archive_dir: Some(archive_root.to_string_lossy().into_owned()),
                save_audio_wav: true,
                ..Default::default()
            },
            Arc::new(|_| {}),
            Arc::new(|_| {}),
        )
        .unwrap();
    provider.push_audio(DEFAULT_REMOTE_SOURCE, &vec![0.0f32; 16_000], 16_000, 1);
    let stopped = controller.stop_session().unwrap();
    assert!(stopped.last_archive.is_none());
    assert_eq!(
        count_dir_entries(&temp_audio_dir),
        0,
        "temp audio files must be deleted after empty/zero-speech Session"
    );

    // 3. Disconnected Remote Source Session: archived and temp files deleted
    controller
        .start_session(
            StartSessionRequest {
                archive_dir: Some(archive_root.to_string_lossy().into_owned()),
                save_audio_wav: true,
                ..Default::default()
            },
            Arc::new(|_| {}),
            Arc::new(|_| {}),
        )
        .unwrap();
    provider.push_audio(DEFAULT_REMOTE_SOURCE, &speech, 16_000, 1);
    provider.emit_error(DEFAULT_REMOTE_SOURCE, "stream disconnected");
    let stopped = controller.stop_session().unwrap();
    assert_eq!(stopped.state, SessionState::Error);
    assert!(stopped.last_archive.is_some());
    assert_eq!(
        count_dir_entries(&temp_audio_dir),
        0,
        "temp audio files must be deleted after disconnected Session"
    );

    // 4. Failed start (Local Source missing after Remote opened): temp files deleted
    let failed_start = controller.start_session(
        StartSessionRequest {
            archive_dir: Some(archive_root.to_string_lossy().into_owned()),
            save_audio_wav: true,
            local_source_enabled: true,
            local_source: Some("Missing Mic".into()),
            ..Default::default()
        },
        Arc::new(|_| {}),
        Arc::new(|_| {}),
    );
    assert!(failed_start.is_err());
    assert_eq!(
        count_dir_entries(&temp_audio_dir),
        0,
        "temp audio files must be deleted after a failed Session start"
    );

    let _ = std::fs::remove_dir_all(&archive_root);
    let _ = std::fs::remove_dir_all(&temp_audio_dir);
}

#[test]
fn no_temp_audio_files_are_created_when_save_audio_wav_is_false() {
    let temp_audio_dir = temp_path("temp-audio-off");
    let archive_root = temp_path("archive-audio-off");
    let provider = FakeAudioDeviceProvider::new(&[(DEFAULT_REMOTE_SOURCE, false)]);
    let controller = SessionController::with_temp_audio_dir(
        Arc::clone(&provider) as Arc<dyn AudioDeviceProvider>,
        models_dir(),
        temp_audio_dir.clone(),
    );

    controller
        .start_session(
            StartSessionRequest {
                archive_dir: Some(archive_root.to_string_lossy().into_owned()),
                save_audio_wav: false,
                ..Default::default()
            },
            Arc::new(|_| {}),
            Arc::new(|_| {}),
        )
        .unwrap();

    let mut speech = hello_16k_mono();
    speech.extend(vec![0.0f32; 16_000]);
    provider.push_audio(DEFAULT_REMOTE_SOURCE, &speech, 16_000, 1);

    assert!(
        !temp_audio_dir.exists(),
        "no temp audio directory or files may be created when save_audio_wav is false"
    );

    let stopped = controller.stop_session().unwrap();
    assert_eq!(stopped.state, SessionState::Idle);
    assert!(!temp_audio_dir.exists());

    let _ = std::fs::remove_dir_all(&archive_root);
}

#[test]
fn switching_audio_source_mid_session_preserves_silence_gap_in_audio_wav() {
    let temp_audio_dir = temp_path("temp-audio-switch");
    let archive_root = temp_path("archive-switch");
    let provider = FakeAudioDeviceProvider::new(&[
        (DEFAULT_REMOTE_SOURCE, false),
        ("Backup Loopback", false),
    ]);
    let controller = SessionController::with_temp_audio_dir(
        Arc::clone(&provider) as Arc<dyn AudioDeviceProvider>,
        models_dir(),
        temp_audio_dir.clone(),
    );

    controller
        .start_session(
            StartSessionRequest {
                archive_dir: Some(archive_root.to_string_lossy().into_owned()),
                save_audio_wav: true,
                ..Default::default()
            },
            Arc::new(|_| {}),
            Arc::new(|_| {}),
        )
        .unwrap();

    // Push 0.2s (3,200 samples) of constant tone on the first Audio Source
    let first_tone = vec![0.4f32; 3_200];
    provider.push_audio(DEFAULT_REMOTE_SOURCE, &first_tone, 16_000, 1);

    // Wait 550 ms so the Session timeline advances past 0.2s (leaving >= ~0.35s gap)
    std::thread::sleep(std::time::Duration::from_millis(550));

    let switched = controller.switch_sources("Backup Loopback", false, None);
    assert_eq!(switched.state, SessionState::Listening);
    assert_eq!(switched.remote_source.as_deref(), Some("Backup Loopback"));

    let mut second_speech = hello_16k_mono();
    second_speech.extend(vec![0.0f32; 16_000]);
    provider.push_audio("Backup Loopback", &second_speech, 16_000, 1);

    let stopped = controller.stop_session().unwrap();
    assert_eq!(stopped.state, SessionState::Idle);
    let archive = stopped.last_archive.expect("archive should be created");

    let samples: Vec<i16> = hound::WavReader::open(archive.audio_path.unwrap())
        .unwrap()
        .samples::<i16>()
        .map(|s| s.unwrap())
        .collect();

    // First 0.2s should contain the initial tone
    assert!(
        samples[..3_000].iter().all(|&s| s > 5_000),
        "initial segment should contain tone before switch"
    );
    // Gap between 0.22s (sample 3520) and 0.45s (sample 7200) should be silence
    assert!(
        samples[3_520..7_200].iter().all(|&s| s == 0),
        "gap across mid-Session source switch must be preserved as silence"
    );
    // Total length should include the gap plus the second speech
    assert!(
        samples.len() >= 8_000 + second_speech.len(),
        "WAV length {} should include gap + second segment (expected >= {})",
        samples.len(),
        8_000 + second_speech.len()
    );
    // Audible speech should appear after the gap
    let max_after_gap = samples[7_200..]
        .iter()
        .map(|s| s.unsigned_abs())
        .max()
        .unwrap_or(0);
    assert!(
        max_after_gap > 500,
        "speech from switched Audio Source should appear after silence gap"
    );
    assert_eq!(count_dir_entries(&temp_audio_dir), 0);

    let _ = std::fs::remove_dir_all(&archive_root);
    let _ = std::fs::remove_dir_all(&temp_audio_dir);
}

#[test]
fn startup_cleanup_removes_stale_temp_audio_without_touching_active_session() {
    let temp_audio_dir = temp_path("temp-audio-stale");
    let archive_root = temp_path("archive-stale");
    let stale_session_dir = temp_audio_dir.join("session-999999-stale");
    std::fs::create_dir_all(&stale_session_dir).unwrap();
    std::fs::write(stale_session_dir.join("remote.f32"), b"leftover bytes").unwrap();

    let provider = FakeAudioDeviceProvider::new(&[(DEFAULT_REMOTE_SOURCE, false)]);
    let controller = SessionController::with_temp_audio_dir(
        Arc::clone(&provider) as Arc<dyn AudioDeviceProvider>,
        models_dir(),
        temp_audio_dir.clone(),
    );

    // Start an active Session while stale leftovers exist
    controller
        .start_session(
            StartSessionRequest {
                archive_dir: Some(archive_root.to_string_lossy().into_owned()),
                save_audio_wav: true,
                ..Default::default()
            },
            Arc::new(|_| {}),
            Arc::new(|_| {}),
        )
        .unwrap();

    let mut speech = hello_16k_mono();
    speech.extend(vec![0.0f32; 16_000]);
    provider.push_audio(DEFAULT_REMOTE_SOURCE, &speech, 16_000, 1);

    // Cleanup must remove stale directory while leaving the active Session untouched
    controller.cleanup_stale_temp_audio();
    assert!(
        !stale_session_dir.exists(),
        "stale crash-leftover temp audio must be deleted"
    );
    assert_eq!(
        count_dir_entries(&temp_audio_dir),
        1,
        "active Session temp directory must not be touched by stale cleanup"
    );

    let stopped = controller.stop_session().unwrap();
    assert_eq!(stopped.state, SessionState::Idle);
    assert_eq!(stopped.error, None);
    let archive = stopped.last_archive.expect("active Session should archive");
    assert!(archive.audio_path.is_some());
    assert_eq!(count_dir_entries(&temp_audio_dir), 0);

    // Calling cleanup when idle also deletes any stale files
    let stale_again = temp_audio_dir.join("session-888888-stale");
    std::fs::create_dir_all(&stale_again).unwrap();
    std::fs::write(stale_again.join("local.f32"), b"more leftover").unwrap();
    controller.cleanup_stale_temp_audio();
    assert!(!stale_again.exists());

    let _ = std::fs::remove_dir_all(&archive_root);
    let _ = std::fs::remove_dir_all(&temp_audio_dir);
}

#[cfg(unix)]
#[test]
fn startup_cleanup_skips_temp_audio_owned_by_another_live_process() {
    let temp_audio_dir = temp_path("temp-audio-other-pid");
    let mut live_child = std::process::Command::new("sleep")
        .arg("10")
        .spawn()
        .expect("spawn helper child process");
    let live_pid = live_child.id();

    let live_other_dir = temp_audio_dir.join(format!("session-{live_pid}-12345-0"));
    let dead_other_dir = temp_audio_dir.join("session-999999-12345-0");
    std::fs::create_dir_all(&live_other_dir).unwrap();
    std::fs::write(live_other_dir.join("remote.f32"), b"in use by other process").unwrap();
    std::fs::create_dir_all(&dead_other_dir).unwrap();
    std::fs::write(dead_other_dir.join("remote.f32"), b"stale dead process").unwrap();

    let provider = FakeAudioDeviceProvider::new(&[(DEFAULT_REMOTE_SOURCE, false)]);
    let controller = SessionController::with_temp_audio_dir(
        Arc::clone(&provider) as Arc<dyn AudioDeviceProvider>,
        models_dir(),
        temp_audio_dir.clone(),
    );

    controller.cleanup_stale_temp_audio();

    let live_still_exists = live_other_dir.exists();
    let dead_still_exists = dead_other_dir.exists();

    let _ = live_child.kill();
    let _ = live_child.wait();
    let _ = std::fs::remove_dir_all(&temp_audio_dir);

    assert!(
        live_still_exists,
        "temp audio directory belonging to another live process must not be deleted"
    );
    assert!(
        !dead_still_exists,
        "temp audio directory belonging to a dead process must be deleted"
    );
}

#[test]
fn unwritable_temp_audio_dir_keeps_captions_running_and_archives_both_transcript_files() {
    let blocking_temp_file = temp_path("temp-audio-blocked");
    std::fs::write(&blocking_temp_file, b"cannot create subdir here").unwrap();
    let archive_root = temp_path("archive-audio-blocked");

    let provider = FakeAudioDeviceProvider::new(&[(DEFAULT_REMOTE_SOURCE, false)]);
    let controller = SessionController::with_temp_audio_dir(
        Arc::clone(&provider) as Arc<dyn AudioDeviceProvider>,
        models_dir(),
        blocking_temp_file.clone(),
    );

    let started = controller
        .start_session(
            StartSessionRequest {
                archive_dir: Some(archive_root.to_string_lossy().into_owned()),
                save_audio_wav: true,
                ..Default::default()
            },
            Arc::new(|_| {}),
            Arc::new(|_| {}),
        )
        .expect("Session must still start even when temporary audio directory fails");
    assert_eq!(started.state, SessionState::Listening);

    let mut speech = hello_16k_mono();
    speech.extend(vec![0.0f32; 16_000]);
    provider.push_audio(DEFAULT_REMOTE_SOURCE, &speech, 16_000, 1);

    let stopped = controller.stop_session().unwrap();
    assert_eq!(stopped.state, SessionState::Error);
    let err = stopped
        .error
        .expect("audio write failure must be reported at Stop");
    assert!(
        err.to_lowercase().contains("audio"),
        "error should name the audio problem, got: {err}"
    );

    let archive = stopped
        .last_archive
        .expect("both Transcript files must still be archived");
    assert!(archive.audio_path.is_none());
    let dir = PathBuf::from(&archive.directory);
    let md = std::fs::read_to_string(dir.join("transcript.md")).unwrap();
    assert!(md.to_lowercase().contains("meeting"), "{md}");
    let json_raw = std::fs::read_to_string(dir.join("transcript.json")).unwrap();
    let parsed: serde_json::Value = serde_json::from_str(&json_raw).unwrap();
    assert!(parsed["audioFile"].is_null());
    assert!(
        !dir.join("audio.wav").exists(),
        "no audio.wav should exist when temporary audio failed"
    );

    let _ = std::fs::remove_file(&blocking_temp_file);
    let _ = std::fs::remove_dir_all(&archive_root);
}

#[test]
fn empty_session_does_not_open_temp_audio_readers_or_surface_audio_error() {
    let temp_audio_dir = temp_path("temp-audio-empty-session");
    let archive_root = temp_path("archive-empty-session");

    let provider = FakeAudioDeviceProvider::new(&[(DEFAULT_REMOTE_SOURCE, false)]);
    let controller = SessionController::with_temp_audio_dir(
        Arc::clone(&provider) as Arc<dyn AudioDeviceProvider>,
        models_dir(),
        temp_audio_dir.clone(),
    );

    controller
        .start_session(
            StartSessionRequest {
                archive_dir: Some(archive_root.to_string_lossy().into_owned()),
                save_audio_wav: true,
                ..Default::default()
            },
            Arc::new(|_| {}),
            Arc::new(|_| {}),
        )
        .unwrap();

    // Push silence so temp audio file is written, while Transcript stays empty
    provider.push_audio(DEFAULT_REMOTE_SOURCE, &vec![0.0f32; 16_000], 16_000, 1);

    // Wait briefly or remove the temp file so opening it at Stop would fail if attempted
    let mut removed_file = false;
    for _ in 0..50 {
        if let Ok(entries) = std::fs::read_dir(&temp_audio_dir) {
            for entry in entries.flatten() {
                let remote_file = entry.path().join("remote.f32");
                if remote_file.exists() && std::fs::remove_file(&remote_file).is_ok() {
                    removed_file = true;
                }
            }
        }
        if removed_file {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
    assert!(removed_file, "expected remote.f32 temp file to exist");

    let stopped = controller.stop_session().unwrap();
    assert_eq!(stopped.state, SessionState::Idle);
    assert_eq!(stopped.error, None);
    assert!(stopped.last_archive.is_none());

    let _ = std::fs::remove_dir_all(&temp_audio_dir);
    let _ = std::fs::remove_dir_all(&archive_root);
}
