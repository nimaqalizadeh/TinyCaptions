use crate::asr::{Speaker, TranscriptTurn};
use chrono::{DateTime, Local};
use serde::{Deserialize, Serialize};
use std::fs;
use std::path::{Path, PathBuf};

pub const ARCHIVE_SAMPLE_RATE: u32 = 16_000;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SessionArchiveInfo {
    pub directory: String,
    pub markdown_path: String,
    pub json_path: String,
    pub audio_path: Option<String>,
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TranscriptJsonArchive {
    pub started_at: String,
    pub ended_at: String,
    pub language: String,
    pub remote_source: Option<String>,
    pub local_source: Option<String>,
    pub audio_file: Option<String>,
    pub turns: Vec<TranscriptTurn>,
}

pub struct ArchiveInput<'a> {
    pub archive_root: &'a Path,
    pub started_at: DateTime<Local>,
    pub ended_at: DateTime<Local>,
    pub language: &'a str,
    pub remote_source: Option<&'a str>,
    pub local_source: Option<&'a str>,
    pub turns: &'a [TranscriptTurn],
    pub save_audio_wav: bool,
    pub remote_pcm_16k: &'a [f32],
    pub local_pcm_16k: &'a [f32],
}

fn format_timestamp_mmss(seconds: f32) -> String {
    let total = seconds.max(0.0).floor() as u64;
    let mins = total / 60;
    let secs = total % 60;
    format!("{mins:02}:{secs:02}")
}

fn speaker_label(speaker: Speaker) -> &'static str {
    match speaker {
        Speaker::Others => "Others",
        Speaker::You => "You",
    }
}

pub fn format_markdown_transcript(input: &ArchiveInput<'_>) -> String {
    let mut out = String::new();
    out.push_str("# TinyCaptions Session Transcript\n\n");
    out.push_str(&format!("- **Started:** {}\n", input.started_at.to_rfc3339()));
    out.push_str(&format!("- **Ended:** {}\n", input.ended_at.to_rfc3339()));
    out.push_str(&format!("- **Language:** {}\n", input.language));
    if let Some(remote) = input.remote_source {
        out.push_str(&format!("- **Remote Source:** {remote}\n"));
    }
    if let Some(local) = input.local_source {
        out.push_str(&format!("- **Local Source:** {local}\n"));
    }
    out.push_str("\n---\n\n");

    let mut sorted: Vec<&TranscriptTurn> = input.turns.iter().collect();
    sorted.sort_by(|a, b| {
        a.start
            .total_cmp(&b.start)
            .then_with(|| a.end.total_cmp(&b.end))
            .then_with(|| a.id.cmp(&b.id))
    });

    for (idx, turn) in sorted.iter().enumerate() {
        if idx > 0 {
            out.push('\n');
        }
        let ts = format_timestamp_mmss(turn.start);
        let label = speaker_label(turn.speaker);
        out.push_str(&format!("**[{ts}] {label}:** {}\n", turn.text.trim()));
    }

    out
}

/// Soft-clips a summed PCM sample so normal speech (<= 0.85) keeps unity gain
/// while dual-channel peaks smoothly saturate within [-1.0, 1.0].
pub fn soft_clip(sample: f32) -> f32 {
    let knee = 0.85_f32;
    let abs = sample.abs();
    if abs <= knee {
        sample
    } else {
        let headroom = 1.0 - knee;
        let compressed = knee + headroom * ((abs - knee) / headroom).tanh();
        compressed.copysign(sample).clamp(-1.0, 1.0)
    }
}

pub fn mix_mono_16k(remote: &[f32], local: &[f32]) -> Vec<f32> {
    let len = remote.len().max(local.len());
    let mut mixed = Vec::with_capacity(len);
    for i in 0..len {
        let r = remote.get(i).copied().unwrap_or(0.0);
        let l = local.get(i).copied().unwrap_or(0.0);
        mixed.push(soft_clip(r + l));
    }
    mixed
}

fn write_wav_16k_mono(path: &Path, samples: &[f32]) -> Result<(), String> {
    let spec = hound::WavSpec {
        channels: 1,
        sample_rate: ARCHIVE_SAMPLE_RATE,
        bits_per_sample: 16,
        sample_format: hound::SampleFormat::Int,
    };
    let mut writer = hound::WavWriter::create(path, spec)
        .map_err(|e| format!("Failed to create audio.wav: {e}"))?;
    for &sample in samples {
        let s16 = (sample.clamp(-1.0, 1.0) * i16::MAX as f32).round() as i16;
        writer
            .write_sample(s16)
            .map_err(|e| format!("Failed to write audio.wav sample: {e}"))?;
    }
    writer
        .finalize()
        .map_err(|e| format!("Failed to finalize audio.wav: {e}"))?;
    Ok(())
}

fn create_unique_session_dir(root: &Path, started_at: DateTime<Local>) -> Result<PathBuf, String> {
    fs::create_dir_all(root).map_err(|e| {
        format!(
            "Failed to create Session Archive directory {}: {e}",
            root.display()
        )
    })?;

    let base_name = started_at.format("%Y-%m-%d_%H-%M-%S").to_string();
    let mut candidate = root.join(&base_name);
    let mut suffix = 2u32;
    while candidate.exists() {
        candidate = root.join(format!("{base_name}-{suffix}"));
        suffix += 1;
    }

    fs::create_dir(&candidate).map_err(|e| {
        format!(
            "Failed to create Session Archive folder {}: {e}",
            candidate.display()
        )
    })?;
    Ok(candidate)
}

pub fn write_session_archive(input: ArchiveInput<'_>) -> Result<Option<SessionArchiveInfo>, String> {
    // Skip creating cluttering empty archives when no speech was captured.
    if input.turns.is_empty() {
        return Ok(None);
    }

    let session_dir = create_unique_session_dir(input.archive_root, input.started_at)?;

    let markdown_path = session_dir.join("transcript.md");
    let markdown = format_markdown_transcript(&input);
    fs::write(&markdown_path, markdown)
        .map_err(|e| format!("Failed to write transcript.md: {e}"))?;

    let has_audio = !input.remote_pcm_16k.is_empty() || !input.local_pcm_16k.is_empty();
    let audio_path = if input.save_audio_wav && has_audio {
        let wav_path = session_dir.join("audio.wav");
        let mixed = mix_mono_16k(input.remote_pcm_16k, input.local_pcm_16k);
        write_wav_16k_mono(&wav_path, &mixed)?;
        Some(wav_path)
    } else {
        None
    };

    let mut sorted_turns = input.turns.to_vec();
    sorted_turns.sort_by(|a, b| {
        a.start
            .total_cmp(&b.start)
            .then_with(|| a.end.total_cmp(&b.end))
            .then_with(|| a.id.cmp(&b.id))
    });

    let json_payload = TranscriptJsonArchive {
        started_at: input.started_at.to_rfc3339(),
        ended_at: input.ended_at.to_rfc3339(),
        language: input.language.to_string(),
        remote_source: input.remote_source.map(ToString::to_string),
        local_source: input.local_source.map(ToString::to_string),
        audio_file: audio_path.as_ref().map(|_| "audio.wav".to_string()),
        turns: sorted_turns,
    };

    let json_path = session_dir.join("transcript.json");
    let json_string = serde_json::to_string_pretty(&json_payload)
        .map_err(|e| format!("Failed to serialize transcript.json: {e}"))?;
    fs::write(&json_path, json_string)
        .map_err(|e| format!("Failed to write transcript.json: {e}"))?;

    Ok(Some(SessionArchiveInfo {
        directory: session_dir.to_string_lossy().into_owned(),
        markdown_path: markdown_path.to_string_lossy().into_owned(),
        json_path: json_path.to_string_lossy().into_owned(),
        audio_path: audio_path.map(|p| p.to_string_lossy().into_owned()),
    }))
}
