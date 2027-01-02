use crate::transcript::{sort_turns_chronologically, TranscriptTurn};
use chrono::{DateTime, Local};
use serde::{Deserialize, Serialize};
use std::fs::{self, File, OpenOptions};
use std::io::{BufReader, BufWriter, ErrorKind, Read, Write};
use std::path::{Path, PathBuf};

pub const ARCHIVE_SAMPLE_RATE: u32 = 16_000;
const AUDIO_BLOCK_SAMPLES: usize = 4_096;
const FILE_BUFFER_BYTES: usize = 64 * 1024;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SessionArchiveInfo {
    pub directory: String,
    pub markdown_path: String,
    pub json_path: String,
    pub audio_path: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ArchiveOutcome {
    pub info: SessionArchiveInfo,
    pub audio_error: Option<String>,
}

/// A readable 16 kHz mono 32-bit float PCM recording for one channel.
pub trait PcmSampleReader {
    /// Reads up to `buf.len()` samples into `buf`, returning the number of samples read.
    /// Returning `Ok(0)` indicates end-of-stream.
    fn read_samples(&mut self, buf: &mut [f32]) -> Result<usize, String>;
}

/// In-memory slice reader implementing [`PcmSampleReader`].
pub struct SlicePcmReader<'a> {
    samples: &'a [f32],
    pos: usize,
}

impl<'a> SlicePcmReader<'a> {
    pub fn new(samples: &'a [f32]) -> Self {
        Self { samples, pos: 0 }
    }
}

impl PcmSampleReader for SlicePcmReader<'_> {
    fn read_samples(&mut self, buf: &mut [f32]) -> Result<usize, String> {
        let remaining = &self.samples[self.pos..];
        let count = remaining.len().min(buf.len());
        buf[..count].copy_from_slice(&remaining[..count]);
        self.pos += count;
        Ok(count)
    }
}

/// Buffered writer that appends 32-bit little-endian float PCM samples to a temporary file.
pub struct F32FileWriter {
    writer: BufWriter<File>,
}

impl F32FileWriter {
    pub fn open_append(path: &Path) -> Result<Self, String> {
        let file = OpenOptions::new()
            .create(true)
            .append(true)
            .open(path)
            .map_err(|e| {
                format!(
                    "Failed to open temporary Session audio file {}: {e}",
                    path.display()
                )
            })?;
        Ok(Self {
            writer: BufWriter::with_capacity(FILE_BUFFER_BYTES, file),
        })
    }

    pub fn write_samples(&mut self, samples: &[f32]) -> Result<(), String> {
        let mut bytes = [0u8; AUDIO_BLOCK_SAMPLES * 4];
        for chunk in samples.chunks(AUDIO_BLOCK_SAMPLES) {
            for (i, &sample) in chunk.iter().enumerate() {
                bytes[i * 4..(i + 1) * 4].copy_from_slice(&sample.to_le_bytes());
            }
            self.writer
                .write_all(&bytes[..chunk.len() * 4])
                .map_err(|e| format!("Failed to write temporary Session audio: {e}"))?;
        }
        Ok(())
    }

    pub fn write_silence(&mut self, mut sample_count: u64) -> Result<(), String> {
        let zeros = [0u8; AUDIO_BLOCK_SAMPLES * 4];
        while sample_count > 0 {
            let batch = sample_count.min(AUDIO_BLOCK_SAMPLES as u64) as usize;
            self.writer
                .write_all(&zeros[..batch * 4])
                .map_err(|e| format!("Failed to write silence to temporary Session audio: {e}"))?;
            sample_count -= batch as u64;
        }
        Ok(())
    }

    pub fn flush(&mut self) -> Result<(), String> {
        self.writer
            .flush()
            .map_err(|e| format!("Failed to flush temporary Session audio: {e}"))
    }
}

/// Buffered reader that streams 32-bit little-endian float PCM samples from a temporary file.
pub struct F32FileReader {
    reader: BufReader<File>,
    byte_buf: Vec<u8>,
}

impl F32FileReader {
    pub fn open(path: &Path) -> Result<Self, String> {
        let file = File::open(path).map_err(|e| {
            format!(
                "Failed to open temporary Session audio file {}: {e}",
                path.display()
            )
        })?;
        Ok(Self {
            reader: BufReader::with_capacity(FILE_BUFFER_BYTES, file),
            byte_buf: vec![0u8; AUDIO_BLOCK_SAMPLES * 4],
        })
    }
}

fn read_f32_samples(
    reader: &mut impl Read,
    byte_buf: &mut [u8],
    buf: &mut [f32],
) -> Result<usize, String> {
    if buf.is_empty() {
        return Ok(0);
    }
    let max_samples = buf.len().min(byte_buf.len() / 4);
    let target_bytes = max_samples * 4;
    let mut filled = 0usize;
    while filled < target_bytes {
        match reader.read(&mut byte_buf[filled..target_bytes]) {
            Ok(0) => break,
            Ok(n) => filled += n,
            Err(e) if e.kind() == ErrorKind::Interrupted => continue,
            Err(e) => {
                return Err(format!("Failed to read temporary Session audio: {e}"));
            }
        }
    }
    let samples_read = filled / 4;
    for (i, sample) in buf.iter_mut().take(samples_read).enumerate() {
        let chunk: [u8; 4] = byte_buf[i * 4..(i + 1) * 4].try_into().unwrap();
        *sample = f32::from_le_bytes(chunk);
    }
    Ok(samples_read)
}

impl PcmSampleReader for F32FileReader {
    fn read_samples(&mut self, buf: &mut [f32]) -> Result<usize, String> {
        read_f32_samples(&mut self.reader, &mut self.byte_buf, buf)
    }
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
    pub remote_audio: Option<&'a mut dyn PcmSampleReader>,
    pub local_audio: Option<&'a mut dyn PcmSampleReader>,
}

fn format_timestamp_mmss(seconds: f32) -> String {
    let total = seconds.max(0.0).floor() as u64;
    let mins = total / 60;
    let secs = total % 60;
    format!("{mins:02}:{secs:02}")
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

    let mut sorted = input.turns.to_vec();
    sort_turns_chronologically(&mut sorted);

    for (idx, turn) in sorted.iter().enumerate() {
        if idx > 0 {
            out.push('\n');
        }
        let ts = format_timestamp_mmss(turn.start);
        let label = turn.speaker.label();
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

fn read_block_full(
    reader: &mut dyn PcmSampleReader,
    buf: &mut [f32],
) -> Result<usize, String> {
    let mut filled = 0;
    while filled < buf.len() {
        let n = reader.read_samples(&mut buf[filled..])?;
        if n == 0 {
            break;
        }
        filled += n;
    }
    Ok(filled)
}

fn read_next_block(
    reader: &mut Option<&mut dyn PcmSampleReader>,
    buf: &mut [f32],
) -> Result<usize, String> {
    let Some(r) = reader.as_deref_mut() else {
        return Ok(0);
    };
    let n = read_block_full(r, buf)?;
    if n < buf.len() {
        *reader = None;
    }
    Ok(n)
}

fn write_wav_16k_mono_streaming(
    path: &Path,
    mut remote: Option<&mut dyn PcmSampleReader>,
    mut local: Option<&mut dyn PcmSampleReader>,
) -> Result<bool, String> {
    let spec = hound::WavSpec {
        channels: 1,
        sample_rate: ARCHIVE_SAMPLE_RATE,
        bits_per_sample: 16,
        sample_format: hound::SampleFormat::Int,
    };

    let mut remote_buf = vec![0.0f32; AUDIO_BLOCK_SAMPLES];
    let mut local_buf = vec![0.0f32; AUDIO_BLOCK_SAMPLES];
    let mut writer: Option<hound::WavWriter<BufWriter<File>>> = None;

    let result = (|| -> Result<bool, String> {
        loop {
            let r_len = read_next_block(&mut remote, &mut remote_buf)?;
            let l_len = read_next_block(&mut local, &mut local_buf)?;

            let count = r_len.max(l_len);
            if count == 0 {
                break;
            }

            let wav = match writer.as_mut() {
                Some(w) => w,
                None => {
                    let created = hound::WavWriter::create(path, spec)
                        .map_err(|e| format!("Failed to create audio.wav: {e}"))?;
                    writer.insert(created)
                }
            };

            for i in 0..count {
                let r = if i < r_len { remote_buf[i] } else { 0.0 };
                let l = if i < l_len { local_buf[i] } else { 0.0 };
                let mixed = soft_clip(r + l);
                let s16 = (mixed.clamp(-1.0, 1.0) * i16::MAX as f32).round() as i16;
                wav.write_sample(s16)
                    .map_err(|e| format!("Failed to write audio.wav sample: {e}"))?;
            }
        }

        if let Some(wav) = writer.take() {
            wav.finalize()
                .map_err(|e| format!("Failed to finalize audio.wav: {e}"))?;
            Ok(true)
        } else {
            Ok(false)
        }
    })();

    if result.is_err() {
        drop(writer);
        let _ = fs::remove_file(path);
    }

    result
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

pub fn write_session_archive(
    mut input: ArchiveInput<'_>,
) -> Result<Option<ArchiveOutcome>, String> {
    // Skip creating cluttering empty archives when no speech was captured.
    if input.turns.is_empty() {
        return Ok(None);
    }

    let session_dir = create_unique_session_dir(input.archive_root, input.started_at)?;

    let markdown_path = session_dir.join("transcript.md");
    let markdown = format_markdown_transcript(&input);
    fs::write(&markdown_path, markdown)
        .map_err(|e| format!("Failed to write transcript.md: {e}"))?;

    let mut audio_path = None;
    let mut audio_error = None;
    if input.save_audio_wav && (input.remote_audio.is_some() || input.local_audio.is_some()) {
        let wav_path = session_dir.join("audio.wav");
        match write_wav_16k_mono_streaming(
            &wav_path,
            input.remote_audio.take(),
            input.local_audio.take(),
        ) {
            Ok(true) => audio_path = Some(wav_path),
            Ok(false) => {}
            Err(err) => audio_error = Some(err),
        }
    }

    let mut sorted_turns = input.turns.to_vec();
    sort_turns_chronologically(&mut sorted_turns);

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

    Ok(Some(ArchiveOutcome {
        info: SessionArchiveInfo {
            directory: session_dir.to_string_lossy().into_owned(),
            markdown_path: markdown_path.to_string_lossy().into_owned(),
            json_path: json_path.to_string_lossy().into_owned(),
            audio_path: audio_path.map(|p| p.to_string_lossy().into_owned()),
        },
        audio_error,
    }))
}

#[cfg(test)]
mod tests {
    use super::*;

    struct InterruptedOnceReader {
        interrupted: bool,
        bytes: Vec<u8>,
        pos: usize,
    }

    impl Read for InterruptedOnceReader {
        fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
            if !self.interrupted {
                self.interrupted = true;
                return Err(std::io::Error::new(ErrorKind::Interrupted, "EINTR"));
            }
            let remaining = &self.bytes[self.pos..];
            let n = remaining.len().min(buf.len());
            buf[..n].copy_from_slice(&remaining[..n]);
            self.pos += n;
            Ok(n)
        }
    }

    #[test]
    fn read_f32_samples_retries_on_interrupted() {
        let expected = [0.25f32, -0.5f32, 0.75f32];
        let mut bytes = Vec::with_capacity(expected.len() * 4);
        for s in expected {
            bytes.extend_from_slice(&s.to_le_bytes());
        }
        let mut reader = InterruptedOnceReader {
            interrupted: false,
            bytes,
            pos: 0,
        };
        let mut byte_buf = vec![0u8; AUDIO_BLOCK_SAMPLES * 4];
        let mut out = [0.0f32; 4];

        let count = read_f32_samples(&mut reader, &mut byte_buf, &mut out).unwrap();
        assert_eq!(count, expected.len());
        assert_eq!(&out[..count], &expected);
    }
}
