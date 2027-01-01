use std::f64::consts::PI;

pub const TARGET_SAMPLE_RATE: u32 = tinyasr::SAMPLE_RATE;

/// Kernel half-width, in zero crossings of the low-pass filter.
const ZERO_CROSSINGS: f64 = 16.0;
/// Cutoff as a fraction of Nyquist, leaving room for the filter's transition band.
const CUTOFF: f64 = 0.92;

fn gcd(a: usize, b: usize) -> usize {
    if b == 0 {
        a
    } else {
        gcd(b, a % b)
    }
}

/// Stateful streaming downmixer (N-channel interleaved -> mono) and band-limited
/// resampler to TinyASR's required 16 kHz mono f32 format.
///
/// The rate ratio is kept as the fraction `advance / phases`, so the output never
/// drifts from the input however long a Session runs.
pub struct StreamingResampler {
    channels: usize,
    phases: usize,
    advance: usize,
    /// One windowed-sinc kernel per output phase. Empty when no resampling is needed.
    kernels: Vec<Vec<f32>>,
    phase: usize,
    buffer: Vec<f32>,
}

impl StreamingResampler {
    pub fn new(src_rate: u32, channels: u16) -> Self {
        let src = src_rate.max(1) as usize;
        let dst = TARGET_SAMPLE_RATE as usize;
        let divisor = gcd(src, dst);
        let (phases, advance) = (dst / divisor, src / divisor);

        let (kernels, buffer) = if src == dst {
            (Vec::new(), Vec::new())
        } else {
            let bandwidth = CUTOFF * (dst as f64 / src as f64).min(1.0);
            let half = (ZERO_CROSSINGS / bandwidth).ceil() as usize;
            let kernels = (0..phases)
                .map(|phase| kernel(half, phase as f64 / phases as f64, bandwidth))
                .collect();
            // Leading silence centres the first kernel on the first input sample.
            (kernels, vec![0.0; half - 1])
        };

        Self {
            channels: usize::from(channels.max(1)),
            phases,
            advance,
            kernels,
            phase: 0,
            buffer,
        }
    }

    pub fn push_interleaved(&mut self, interleaved: &[f32]) -> Vec<f32> {
        let scale = 1.0 / self.channels as f32;
        let mono = interleaved
            .chunks_exact(self.channels)
            .map(|frame| frame.iter().sum::<f32>() * scale);

        if self.kernels.is_empty() {
            return mono.collect();
        }
        self.buffer.extend(mono);

        let taps = self.kernels[0].len();
        let mut out = Vec::new();
        let mut pos = 0;
        while pos + taps <= self.buffer.len() {
            let sample: f32 = self.buffer[pos..pos + taps]
                .iter()
                .zip(&self.kernels[self.phase])
                .map(|(s, k)| s * k)
                .sum();
            out.push(sample.clamp(-1.0, 1.0));
            self.phase += self.advance;
            pos += self.phase / self.phases;
            self.phase %= self.phases;
        }
        self.buffer.drain(..pos);
        out
    }
}

/// Blackman-windowed sinc centred `fraction` of a sample past tap `half - 1`.
fn kernel(half: usize, fraction: f64, bandwidth: f64) -> Vec<f32> {
    let raw: Vec<f64> = (0..2 * half)
        .map(|tap| {
            let x = tap as f64 - (half - 1) as f64 - fraction;
            let angle = PI * bandwidth * x;
            let sinc = if angle.abs() < 1e-9 {
                1.0
            } else {
                angle.sin() / angle
            };
            let w = PI * x / half as f64;
            sinc * (0.42 + 0.5 * w.cos() + 0.08 * (2.0 * w).cos())
        })
        .collect();
    let gain: f64 = raw.iter().sum();
    raw.into_iter().map(|k| (k / gain) as f32).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tone(freq: f64, rate: u32, secs: f64) -> Vec<f32> {
        (0..(rate as f64 * secs) as usize)
            .map(|i| (0.5 * (2.0 * PI * freq * i as f64 / rate as f64).sin()) as f32)
            .collect()
    }

    fn resample(src: &[f32], rate: u32) -> Vec<f32> {
        let mut r = StreamingResampler::new(rate, 1);
        src.chunks(441).flat_map(|c| r.push_interleaved(c)).collect()
    }

    fn rms(samples: &[f32]) -> f32 {
        let body = &samples[200..samples.len() - 200];
        (body.iter().map(|s| s * s).sum::<f32>() / body.len() as f32).sqrt()
    }

    #[test]
    fn removes_tones_above_8khz_instead_of_folding_them_into_speech() {
        for rate in [44_100, 48_000, 96_000] {
            let out = resample(&tone(10_000.0, rate, 1.0), rate);
            assert!(rms(&out) < 0.001, "{rate} Hz leaked {}", rms(&out));
        }
    }

    #[test]
    fn keeps_speech_band_level_timing_and_duration() {
        for rate in [8_000, 44_100, 48_000, 96_000] {
            let out = resample(&tone(1_000.0, rate, 1.0), rate);
            assert!((out.len() as i64 - 16_000).abs() < 40, "{rate} Hz: {}", out.len());
            let expected = tone(1_000.0, 16_000, 1.0);
            for i in 200..out.len() - 200 {
                assert!((out[i] - expected[i]).abs() < 0.01, "{rate} Hz, sample {i}");
            }
        }
    }
}
