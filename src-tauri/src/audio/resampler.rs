pub const TARGET_SAMPLE_RATE: u32 = tinyasr::SAMPLE_RATE;

/// Stateful streaming downmixer (N-channel interleaved -> mono) and resampler
/// to TinyASR's required 16 kHz mono f32 format.
pub struct StreamingResampler {
    src_rate: u32,
    channels: usize,
    pos: f64,
    buffer: Vec<f32>,
}

impl StreamingResampler {
    pub fn new(src_rate: u32, channels: u16) -> Self {
        Self {
            src_rate: src_rate.max(1),
            channels: usize::from(channels.max(1)),
            pos: 0.0,
            buffer: Vec::new(),
        }
    }

    pub fn push_interleaved(&mut self, interleaved: &[f32]) -> Vec<f32> {
        if interleaved.is_empty() {
            return Vec::new();
        }

        // Downmix interleaved N-channel input to mono
        let mut mono = Vec::with_capacity(interleaved.len() / self.channels);
        if self.channels == 1 {
            mono.extend_from_slice(interleaved);
        } else {
            let inv_ch = 1.0 / self.channels as f32;
            for frame in interleaved.chunks_exact(self.channels) {
                let sum: f32 = frame.iter().copied().sum();
                mono.push(sum * inv_ch);
            }
        }

        if self.src_rate == TARGET_SAMPLE_RATE {
            return mono;
        }

        self.buffer.extend_from_slice(&mono);
        let step = self.src_rate as f64 / TARGET_SAMPLE_RATE as f64;
        let mut out = Vec::with_capacity(((self.buffer.len() as f64) / step) as usize + 1);

        if step > 1.0 {
            // Downsampling with simple boxcar averaging over [pos, pos + step)
            while self.pos + step <= self.buffer.len() as f64 {
                let start_idx = self.pos.floor() as usize;
                let end_f = self.pos + step;
                let end_idx = (end_f.ceil() as usize).min(self.buffer.len());
                let count = end_idx.saturating_sub(start_idx).max(1);
                let mut sum = 0.0f32;
                for &s in &self.buffer[start_idx..end_idx] {
                    sum += s;
                }
                out.push((sum / count as f32).clamp(-1.0, 1.0));
                self.pos += step;
            }
        } else {
            // Upsampling with linear interpolation
            while self.pos + 1.0 < self.buffer.len() as f64 {
                let idx = self.pos.floor() as usize;
                let frac = (self.pos - idx as f64) as f32;
                let a = self.buffer[idx];
                let b = self.buffer[idx + 1];
                out.push((a + (b - a) * frac).clamp(-1.0, 1.0));
                self.pos += step;
            }
        }

        let consumed = self.pos.floor() as usize;
        if consumed > 0 {
            let drain_end = consumed.min(self.buffer.len());
            self.buffer.drain(..drain_end);
            self.pos -= drain_end as f64;
        }

        out
    }
}
