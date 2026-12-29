// SPDX-License-Identifier: MPL-2.0
//! Deterministic audio capture, WAV export, spectral/envelope analysis and
//! cross-session audio comparison for `top-mcp`.

use std::{collections::VecDeque, f64::consts::PI};

use serde_json::{Value, json};
use sha2::{Digest, Sha256};

use crate::{
    AudioChunk, Result, Server, ToolError,
    args::Args,
    inspect::{hex, write_file},
    server::Output,
};

/// Canonical analysis and WAV output rate in Hz.
pub(crate) const CAPTURE_RATE: u32 = 48_000;
/// Maximum retained stereo frames per session (30 s at 48 kHz = ~5.76 MiB).
const MAX_CAPTURE_FRAMES: usize = CAPTURE_RATE as usize * 30;
const FFT_SIZE: usize = 1024;
const FFT_HOP: usize = 512;

/// Bounded per-session audio capture ring (48 kHz stereo `i16`).
#[derive(Clone, Debug)]
pub(crate) struct AudioBuffer {
    pub enabled: bool,
    pub native_rate_hz: Option<f64>,
    pub total_captured: u64,
    pub dropped_frames: u64,
    samples: VecDeque<[i16; 2]>,
    /// Linear resampler fractional phase in source frames.
    phase: f64,
    /// Last source sample carried across chunk boundaries.
    prev: [i16; 2],
    has_prev: bool,
}

impl Default for AudioBuffer {
    fn default() -> Self {
        Self {
            enabled: true,
            native_rate_hz: None,
            total_captured: 0,
            dropped_frames: 0,
            samples: VecDeque::new(),
            phase: 0.0,
            prev: [0, 0],
            has_prev: false,
        }
    }
}

impl AudioBuffer {
    pub fn clear(&mut self) {
        self.samples.clear();
        self.total_captured = 0;
        self.dropped_frames = 0;
        self.phase = 0.0;
        self.prev = [0, 0];
        self.has_prev = false;
    }

    #[allow(
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss,
        clippy::cast_precision_loss
    )]
    pub fn push_chunk(&mut self, chunk: &AudioChunk) {
        if !self.enabled
            || chunk.samples.is_empty()
            || !chunk.sample_rate.is_finite()
            || chunk.sample_rate <= 0.0
        {
            return;
        }
        let target_rate = f64::from(CAPTURE_RATE);
        let step = chunk.sample_rate / target_rate;
        if !step.is_finite() || step <= 0.0 {
            return;
        }
        self.native_rate_hz = Some(chunk.sample_rate);
        if (chunk.sample_rate - target_rate).abs() < 0.5 {
            for &frame in &chunk.samples {
                self.push_frame(frame);
            }
            if let Some(&last) = chunk.samples.last() {
                self.prev = last;
                self.has_prev = true;
            }
            self.phase = 0.0;
            return;
        }

        let len = chunk.samples.len() as f64;
        let first_prev = if self.has_prev {
            self.prev
        } else {
            chunk.samples[0]
        };
        let mut pos = self.phase;
        while pos < len {
            let idx = pos.floor() as isize;
            let frac = pos - (idx as f64);
            let s0 = if idx < 0 {
                first_prev
            } else {
                chunk.samples[idx as usize]
            };
            let next_idx = idx + 1;
            let s1 = if next_idx < 0 {
                first_prev
            } else if (next_idx as usize) < chunk.samples.len() {
                chunk.samples[next_idx as usize]
            } else {
                chunk.samples[chunk.samples.len() - 1]
            };
            let l = (f64::from(s0[0]) + (f64::from(s1[0]) - f64::from(s0[0])) * frac)
                .round()
                .clamp(f64::from(i16::MIN), f64::from(i16::MAX)) as i16;
            let r = (f64::from(s0[1]) + (f64::from(s1[1]) - f64::from(s0[1])) * frac)
                .round()
                .clamp(f64::from(i16::MIN), f64::from(i16::MAX)) as i16;
            self.push_frame([l, r]);
            pos += step;
        }
        self.phase = pos - len;
        self.prev = chunk.samples[chunk.samples.len() - 1];
        self.has_prev = true;
    }

    fn push_frame(&mut self, frame: [i16; 2]) {
        if self.samples.len() == MAX_CAPTURE_FRAMES {
            self.samples.pop_front();
            self.dropped_frames += 1;
        }
        self.samples.push_back(frame);
        self.total_captured += 1;
    }

    pub fn len(&self) -> usize {
        self.samples.len()
    }

    #[allow(clippy::cast_precision_loss)]
    pub fn duration_ms(&self) -> f64 {
        self.samples.len() as f64 * 1000.0 / f64::from(CAPTURE_RATE)
    }

    /// Copy the retained window `[start_ms, end_ms]` into a contiguous vector.
    #[allow(
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss,
        clippy::cast_precision_loss
    )]
    pub fn slice_ms(&self, start_ms: Option<u64>, end_ms: Option<u64>) -> Result<Vec<[i16; 2]>> {
        let total = self.samples.len();
        let start = start_ms.map_or(0, |ms| {
            ((ms as f64 * f64::from(CAPTURE_RATE) / 1000.0).round() as usize).min(total)
        });
        let end = end_ms.map_or(total, |ms| {
            ((ms as f64 * f64::from(CAPTURE_RATE) / 1000.0).round() as usize).min(total)
        });
        if start > end {
            return Err(ToolError::new("`start_ms` must be at most `end_ms`."));
        }
        Ok(self
            .samples
            .iter()
            .skip(start)
            .take(end - start)
            .copied()
            .collect())
    }
}

/// Spectral bands in dBFS.
#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct BandEnergy {
    pub sub_bass: f64,
    pub bass: f64,
    pub low_mid: f64,
    pub mid: f64,
    pub high_mid: f64,
    pub treble: f64,
}

#[derive(Clone, Debug)]
pub(crate) struct AudioStats {
    pub frames: usize,
    pub duration_ms: f64,
    pub rms_l_db: f64,
    pub rms_r_db: f64,
    pub rms_mono_db: f64,
    pub ac_rms_l_db: f64,
    pub ac_rms_r_db: f64,
    pub ac_rms_mono_db: f64,
    pub peak_l: u16,
    pub peak_r: u16,
    pub peak_db: f64,
    pub ac_peak_l: u16,
    pub ac_peak_r: u16,
    pub ac_peak_db: f64,
    pub dc_offset_l: f64,
    pub dc_offset_r: f64,
    pub silence_ratio: f64,
    pub ac_silence_ratio: f64,
    pub clipping_samples: u64,
    pub channel_mode: &'static str,
    pub ac_channel_mode: &'static str,
    pub stereo_correlation: f64,
    pub zcr_hz_l: f64,
    pub zcr_hz_r: f64,
    pub bands: BandEnergy,
    pub dominant_hz: Option<f64>,
    pub envelope_db: Vec<f64>,
    pub ac_envelope_db: Vec<f64>,
}

impl AudioStats {
    pub fn to_json(&self, native_rate_hz: Option<f64>, include_envelope: bool) -> Value {
        let mut value = json!({
            "frames": self.frames,
            "sample_rate": CAPTURE_RATE,
            "native_sample_rate": native_rate_hz.map(round2),
            "duration_ms": round2(self.duration_ms),
            "rms_l_db": round2(self.rms_l_db),
            "rms_r_db": round2(self.rms_r_db),
            "rms_mono_db": round2(self.rms_mono_db),
            "ac_rms_l_db": round2(self.ac_rms_l_db),
            "ac_rms_r_db": round2(self.ac_rms_r_db),
            "ac_rms_mono_db": round2(self.ac_rms_mono_db),
            "peak_l": self.peak_l,
            "peak_r": self.peak_r,
            "peak_db": round2(self.peak_db),
            "ac_peak_l": self.ac_peak_l,
            "ac_peak_r": self.ac_peak_r,
            "ac_peak_db": round2(self.ac_peak_db),
            "dc_offset_l": round4(self.dc_offset_l),
            "dc_offset_r": round4(self.dc_offset_r),
            "silence_ratio": round4(self.silence_ratio),
            "ac_silence_ratio": round4(self.ac_silence_ratio),
            "clipping_samples": self.clipping_samples,
            "channel_mode": self.channel_mode,
            "ac_channel_mode": self.ac_channel_mode,
            "stereo_correlation": round4(self.stereo_correlation),
            "zero_crossing_hz_l": round1(self.zcr_hz_l),
            "zero_crossing_hz_r": round1(self.zcr_hz_r),
            "dominant_hz": self.dominant_hz.map(round1),
            "bands_db": {
                "sub_bass": round2(self.bands.sub_bass),
                "bass": round2(self.bands.bass),
                "low_mid": round2(self.bands.low_mid),
                "mid": round2(self.bands.mid),
                "high_mid": round2(self.bands.high_mid),
                "treble": round2(self.bands.treble),
            },
        });
        if include_envelope {
            value["envelope_db"] = self
                .envelope_db
                .iter()
                .map(|&db| round2(db))
                .collect::<Vec<_>>()
                .into();
            value["ac_envelope_db"] = self
                .ac_envelope_db
                .iter()
                .map(|&db| round2(db))
                .collect::<Vec<_>>()
                .into();
        }
        value
    }
}

fn db(amp: f64) -> f64 {
    if amp <= 1e-6 {
        -120.0
    } else {
        (20.0 * amp.log10()).max(-120.0)
    }
}

#[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
fn peak_to_u16(norm_peak: f64) -> u16 {
    (norm_peak * 32768.0)
        .round()
        .clamp(0.0, f64::from(u16::MAX)) as u16
}

fn classify_channel_mode(rms_l: f64, rms_r: f64, rms_m: f64, rms_diff: f64) -> &'static str {
    if rms_l < 1e-4 && rms_r < 1e-4 {
        "silent"
    } else if rms_l >= 1e-4 && rms_r < 1e-4 {
        "left_only"
    } else if rms_r >= 1e-4 && rms_l < 1e-4 {
        "right_only"
    } else if rms_diff <= rms_m * 0.02 {
        "mono"
    } else {
        "stereo"
    }
}

fn round1(x: f64) -> f64 {
    (x * 10.0).round() / 10.0
}

fn round2(x: f64) -> f64 {
    (x * 100.0).round() / 100.0
}

fn round4(x: f64) -> f64 {
    (x * 10_000.0).round() / 10_000.0
}

#[allow(
    clippy::cast_precision_loss,
    clippy::too_many_lines,
    clippy::many_single_char_names
)]
pub(crate) fn analyze_pcm(samples: &[[i16; 2]]) -> AudioStats {
    let n = samples.len();
    if n == 0 {
        return AudioStats {
            frames: 0,
            duration_ms: 0.0,
            rms_l_db: -120.0,
            rms_r_db: -120.0,
            rms_mono_db: -120.0,
            ac_rms_l_db: -120.0,
            ac_rms_r_db: -120.0,
            ac_rms_mono_db: -120.0,
            peak_l: 0,
            peak_r: 0,
            peak_db: -120.0,
            ac_peak_l: 0,
            ac_peak_r: 0,
            ac_peak_db: -120.0,
            dc_offset_l: 0.0,
            dc_offset_r: 0.0,
            silence_ratio: 1.0,
            ac_silence_ratio: 1.0,
            clipping_samples: 0,
            channel_mode: "silent",
            ac_channel_mode: "silent",
            stereo_correlation: 0.0,
            zcr_hz_l: 0.0,
            zcr_hz_r: 0.0,
            bands: BandEnergy {
                sub_bass: -120.0,
                bass: -120.0,
                low_mid: -120.0,
                mid: -120.0,
                high_mid: -120.0,
                treble: -120.0,
            },
            dominant_hz: None,
            envelope_db: Vec::new(),
            ac_envelope_db: Vec::new(),
        };
    }

    let scale = 1.0 / 32768.0;
    let mut sum_l = 0.0f64;
    let mut sum_r = 0.0f64;
    let mut sq_l = 0.0f64;
    let mut sq_r = 0.0f64;
    let mut sq_m = 0.0f64;
    let mut sq_diff = 0.0f64;
    let mut peak_l = 0u16;
    let mut peak_r = 0u16;
    let mut clipping = 0u64;
    let mut zc_l = 0u64;
    let mut zc_r = 0u64;
    let mut prev_l = samples[0][0];
    let mut prev_r = samples[0][1];

    for &[l_i, r_i] in samples {
        let left = f64::from(l_i) * scale;
        let right = f64::from(r_i) * scale;
        let mono = f64::midpoint(left, right);
        let diff = left - right;
        sum_l += left;
        sum_r += right;
        sq_l += left * left;
        sq_r += right * right;
        sq_m += mono * mono;
        sq_diff += diff * diff;
        peak_l = peak_l.max(l_i.unsigned_abs());
        peak_r = peak_r.max(r_i.unsigned_abs());
        if l_i == i16::MIN || l_i == i16::MAX {
            clipping += 1;
        }
        if r_i == i16::MIN || r_i == i16::MAX {
            clipping += 1;
        }
        if (prev_l < 0 && l_i >= 0) || (prev_l >= 0 && l_i < 0) {
            zc_l += 1;
        }
        if (prev_r < 0 && r_i >= 0) || (prev_r >= 0 && r_i < 0) {
            zc_r += 1;
        }
        prev_l = l_i;
        prev_r = r_i;
    }

    let nf = n as f64;
    let mean_l = sum_l / nf;
    let mean_r = sum_r / nf;
    let rms_l = (sq_l / nf).sqrt();
    let rms_r = (sq_r / nf).sqrt();
    let rms_m = (sq_m / nf).sqrt();
    let rms_diff = (sq_diff / nf).sqrt();

    let mut cov = 0.0f64;
    let mut var_l = 0.0f64;
    let mut var_r = 0.0f64;
    let mut var_m = 0.0f64;
    let mut var_diff = 0.0f64;
    let mut ac_peak_left = 0.0f64;
    let mut ac_peak_right = 0.0f64;
    for &[l_i, r_i] in samples {
        let dl = f64::from(l_i) * scale - mean_l;
        let dr = f64::from(r_i) * scale - mean_r;
        let dm = f64::midpoint(dl, dr);
        let ddiff = dl - dr;
        cov += dl * dr;
        var_l += dl * dl;
        var_r += dr * dr;
        var_m += dm * dm;
        var_diff += ddiff * ddiff;
        ac_peak_left = ac_peak_left.max(dl.abs());
        ac_peak_right = ac_peak_right.max(dr.abs());
    }
    let denom = (var_l * var_r).sqrt();
    let stereo_correlation = if denom > 1e-12 {
        (cov / denom).clamp(-1.0, 1.0)
    } else {
        0.0
    };
    let ac_rms_l = (var_l / nf).sqrt();
    let ac_rms_r = (var_r / nf).sqrt();
    let ac_rms_m = (var_m / nf).sqrt();
    let ac_rms_diff = (var_diff / nf).sqrt();
    let ac_peak_l = peak_to_u16(ac_peak_left);
    let ac_peak_r = peak_to_u16(ac_peak_right);
    let ac_peak_norm = ac_peak_left.max(ac_peak_right);

    let channel_mode = classify_channel_mode(rms_l, rms_r, rms_m, rms_diff);
    let ac_channel_mode = classify_channel_mode(ac_rms_l, ac_rms_r, ac_rms_m, ac_rms_diff);

    let mean_m = f64::midpoint(mean_l, mean_r);

    // Silence ratio over 10 ms windows (480 frames).
    let win = (CAPTURE_RATE as usize) / 100;
    let mut silent_windows = 0usize;
    let mut ac_silent_windows = 0usize;
    let mut total_windows = 0usize;
    for chunk in samples.chunks(win.max(1)) {
        total_windows += 1;
        let mut sq = 0.0f64;
        let mut ac_sq = 0.0f64;
        for &[l, r] in chunk {
            let mono = f64::midpoint(f64::from(l), f64::from(r)) * scale;
            let ac_mono = mono - mean_m;
            sq += mono * mono;
            ac_sq += ac_mono * ac_mono;
        }
        let len_f = chunk.len() as f64;
        if (sq / len_f).sqrt() < 1e-3 {
            silent_windows += 1;
        }
        if (ac_sq / len_f).sqrt() < 1e-3 {
            ac_silent_windows += 1;
        }
    }
    let silence_ratio = if total_windows == 0 {
        1.0
    } else {
        silent_windows as f64 / total_windows as f64
    };
    let ac_silence_ratio = if total_windows == 0 {
        1.0
    } else {
        ac_silent_windows as f64 / total_windows as f64
    };

    // Coarse loudness envelopes: up to 40 equal buckets (raw and DC-blocked).
    let bucket_count = 40usize.min(n).max(1);
    let bucket_len = n.div_ceil(bucket_count);
    let mut envelope_db = Vec::with_capacity(bucket_count);
    let mut ac_envelope_db = Vec::with_capacity(bucket_count);
    for chunk in samples.chunks(bucket_len.max(1)) {
        let mut sq = 0.0f64;
        let mut ac_sq = 0.0f64;
        for &[l, r] in chunk {
            let mono = f64::midpoint(f64::from(l), f64::from(r)) * scale;
            let ac_mono = mono - mean_m;
            sq += mono * mono;
            ac_sq += ac_mono * ac_mono;
        }
        let len_f = chunk.len() as f64;
        envelope_db.push(db((sq / len_f).sqrt()));
        ac_envelope_db.push(db((ac_sq / len_f).sqrt()));
    }

    let (bands, dominant_hz) = spectral_summary(samples);
    let duration_s = nf / f64::from(CAPTURE_RATE);
    let peak = peak_l.max(peak_r);

    AudioStats {
        frames: n,
        duration_ms: duration_s * 1000.0,
        rms_l_db: db(rms_l),
        rms_r_db: db(rms_r),
        rms_mono_db: db(rms_m),
        ac_rms_l_db: db(ac_rms_l),
        ac_rms_r_db: db(ac_rms_r),
        ac_rms_mono_db: db(ac_rms_m),
        peak_l,
        peak_r,
        peak_db: db(f64::from(peak) * scale),
        ac_peak_l,
        ac_peak_r,
        ac_peak_db: db(ac_peak_norm),
        dc_offset_l: mean_l,
        dc_offset_r: mean_r,
        silence_ratio,
        ac_silence_ratio,
        clipping_samples: clipping,
        channel_mode,
        ac_channel_mode,
        stereo_correlation,
        zcr_hz_l: if duration_s > 0.0 {
            0.5 * zc_l as f64 / duration_s
        } else {
            0.0
        },
        zcr_hz_r: if duration_s > 0.0 {
            0.5 * zc_r as f64 / duration_s
        } else {
            0.0
        },
        bands,
        dominant_hz,
        envelope_db,
        ac_envelope_db,
    }
}

/// Deterministic windowed radix-2 FFT averaged across the clip.
#[allow(clippy::cast_precision_loss)]
fn spectral_summary(samples: &[[i16; 2]]) -> (BandEnergy, Option<f64>) {
    let mut accum = vec![0.0f64; FFT_SIZE / 2];
    let mut windows = 0usize;
    let scale = 1.0 / 32768.0;
    let hann: Vec<f64> = (0..FFT_SIZE)
        .map(|i| 0.5 * (1.0 - (2.0 * PI * i as f64 / (FFT_SIZE as f64)).cos()))
        .collect();

    let mut start = 0usize;
    let mut real = vec![0.0f64; FFT_SIZE];
    let mut imag = vec![0.0f64; FFT_SIZE];
    while start < samples.len() {
        for i in 0..FFT_SIZE {
            let s = if start + i < samples.len() {
                let [l, r] = samples[start + i];
                f64::midpoint(f64::from(l), f64::from(r)) * scale
            } else {
                0.0
            };
            real[i] = s * hann[i];
            imag[i] = 0.0;
        }
        fft_in_place(&mut real, &mut imag);
        // Normalize by window coherent gain (~0.5 * N).
        let norm = 1.0 / (0.5 * FFT_SIZE as f64);
        for k in 0..FFT_SIZE / 2 {
            let mag2 = (real[k] * real[k] + imag[k] * imag[k]) * norm * norm;
            accum[k] += mag2;
        }
        windows += 1;
        if start + FFT_SIZE >= samples.len() {
            break;
        }
        start += FFT_HOP;
    }

    if windows == 0 {
        return (
            BandEnergy {
                sub_bass: -120.0,
                bass: -120.0,
                low_mid: -120.0,
                mid: -120.0,
                high_mid: -120.0,
                treble: -120.0,
            },
            None,
        );
    }

    let bin_hz = f64::from(CAPTURE_RATE) / FFT_SIZE as f64;
    let mut sub_bass = 0.0;
    let mut bass = 0.0;
    let mut low_mid = 0.0;
    let mut mid = 0.0;
    let mut high_mid = 0.0;
    let mut treble = 0.0;
    let mut best_bin = None;
    let mut best_power = 1e-9;

    for (k, &sum_power) in accum.iter().enumerate().skip(1) {
        let power = sum_power / windows as f64;
        let hz = k as f64 * bin_hz;
        if power > best_power {
            best_power = power;
            best_bin = Some(hz);
        }
        if hz < 80.0 {
            sub_bass += power;
        } else if hz < 250.0 {
            bass += power;
        } else if hz < 800.0 {
            low_mid += power;
        } else if hz < 2500.0 {
            mid += power;
        } else if hz < 6000.0 {
            high_mid += power;
        } else if hz <= 16_000.0 {
            treble += power;
        }
    }

    let bands = BandEnergy {
        sub_bass: db(sub_bass.sqrt()),
        bass: db(bass.sqrt()),
        low_mid: db(low_mid.sqrt()),
        mid: db(mid.sqrt()),
        high_mid: db(high_mid.sqrt()),
        treble: db(treble.sqrt()),
    };
    (bands, best_bin)
}

#[allow(clippy::cast_precision_loss)]
fn fft_in_place(real: &mut [f64], imag: &mut [f64]) {
    let n = real.len();
    let mut j = 0usize;
    for i in 1..n {
        let mut bit = n >> 1;
        while j & bit != 0 {
            j ^= bit;
            bit >>= 1;
        }
        j ^= bit;
        if i < j {
            real.swap(i, j);
            imag.swap(i, j);
        }
    }
    let mut len = 2usize;
    while len <= n {
        let angle = -2.0 * PI / len as f64;
        let wlen_r = angle.cos();
        let wlen_i = angle.sin();
        let half = len / 2;
        for base in (0..n).step_by(len) {
            let mut wr = 1.0;
            let mut wi = 0.0;
            for k in 0..half {
                let u_r = real[base + k];
                let u_i = imag[base + k];
                let v_r = real[base + k + half] * wr - imag[base + k + half] * wi;
                let v_i = real[base + k + half] * wi + imag[base + k + half] * wr;
                real[base + k] = u_r + v_r;
                imag[base + k] = u_i + v_i;
                real[base + k + half] = u_r - v_r;
                imag[base + k + half] = u_i - v_i;
                let next_wr = wr * wlen_r - wi * wlen_i;
                wi = wr * wlen_i + wi * wlen_r;
                wr = next_wr;
            }
        }
        len <<= 1;
    }
}

/// Remove the DC offset as a series capacitor does: a first-order high-pass
/// at 5 Hz, charged to the first frame. For listening only.
///
/// `top-runtime` has the same filter on its device output. This crate may not
/// depend on it (`tools/arch_lint.py`).
#[allow(clippy::cast_possible_truncation)] // Clamped to the sample range.
pub(crate) fn ac_couple(samples: &mut [[i16; 2]]) {
    let step = -(-2.0 * PI * 5.0 / f64::from(CAPTURE_RATE)).exp_m1();
    let Some(mut charge) = samples.first().map(|frame| frame.map(f64::from)) else {
        return;
    };
    for frame in samples {
        for (sample, charge) in frame.iter_mut().zip(&mut charge) {
            let output = f64::from(*sample) - *charge;
            *charge += step * output;
            *sample = output
                .round()
                .clamp(f64::from(i16::MIN), f64::from(i16::MAX)) as i16;
        }
    }
}

/// Encode 16-bit stereo PCM at [`CAPTURE_RATE`] as a standard RIFF WAV file.
pub(crate) fn encode_wav(samples: &[[i16; 2]]) -> Result<Vec<u8>> {
    let data_bytes = u32::try_from(samples.len().saturating_mul(4))
        .map_err(|_| ToolError::new("The audio capture is too large for WAV."))?;
    let mut out = Vec::with_capacity(44 + data_bytes as usize);
    out.extend_from_slice(b"RIFF");
    out.extend_from_slice(&data_bytes.saturating_add(36).to_le_bytes());
    out.extend_from_slice(b"WAVE");
    out.extend_from_slice(b"fmt ");
    out.extend_from_slice(&16u32.to_le_bytes());
    out.extend_from_slice(&1u16.to_le_bytes()); // PCM
    out.extend_from_slice(&2u16.to_le_bytes()); // Stereo
    out.extend_from_slice(&CAPTURE_RATE.to_le_bytes());
    out.extend_from_slice(&(CAPTURE_RATE * 4).to_le_bytes());
    out.extend_from_slice(&4u16.to_le_bytes()); // Block align
    out.extend_from_slice(&16u16.to_le_bytes()); // Bits per sample
    out.extend_from_slice(b"data");
    out.extend_from_slice(&data_bytes.to_le_bytes());
    for &[l, r] in samples {
        out.extend_from_slice(&l.to_le_bytes());
        out.extend_from_slice(&r.to_le_bytes());
    }
    Ok(out)
}

/// Mix session A (mono sum -> Left) and session B (mono sum -> Right) into one
/// headphone comparison WAV.
pub(crate) fn encode_split_stereo_wav(a: &[[i16; 2]], b: &[[i16; 2]]) -> Result<Vec<u8>> {
    let len = a.len().max(b.len());
    let mut mixed = Vec::with_capacity(len);
    for i in 0..len {
        let la = a.get(i).map_or(0i16, |&[l, r]| {
            i16::try_from((i32::from(l) + i32::from(r)) / 2).unwrap_or(0)
        });
        let rb = b.get(i).map_or(0i16, |&[l, r]| {
            i16::try_from((i32::from(l) + i32::from(r)) / 2).unwrap_or(0)
        });
        mixed.push([la, rb]);
    }
    encode_wav(&mixed)
}

/// Compare two audio streams and return structured deltas + envelope lag.
#[allow(clippy::cast_precision_loss)]
pub(crate) fn compare_pcm(
    a: &[[i16; 2]],
    native_a: Option<f64>,
    b: &[[i16; 2]],
    native_b: Option<f64>,
) -> Value {
    let stats_a = analyze_pcm(a);
    let stats_b = analyze_pcm(b);

    // Compute 20 ms RMS envelopes (raw and DC-blocked) to estimate loudness
    // correlation and lag.
    let env_a = rms_envelope(a, 20, 0.0);
    let env_b = rms_envelope(b, 20, 0.0);
    let env_match = envelope_correlation(&env_a, &env_b, 20.0);

    let dc_mono_a = f64::midpoint(stats_a.dc_offset_l, stats_a.dc_offset_r);
    let dc_mono_b = f64::midpoint(stats_b.dc_offset_l, stats_b.dc_offset_r);
    let ac_env_a = rms_envelope(a, 20, dc_mono_a);
    let ac_env_b = rms_envelope(b, 20, dc_mono_b);
    let ac_env_match = envelope_correlation(&ac_env_a, &ac_env_b, 20.0);

    json!({
        "a": stats_a.to_json(native_a, false),
        "b": stats_b.to_json(native_b, false),
        "delta": {
            "duration_ms": round2(stats_b.duration_ms - stats_a.duration_ms),
            "rms_mono_db": round2(stats_b.rms_mono_db - stats_a.rms_mono_db),
            "rms_l_db": round2(stats_b.rms_l_db - stats_a.rms_l_db),
            "rms_r_db": round2(stats_b.rms_r_db - stats_a.rms_r_db),
            "ac_rms_mono_db": round2(stats_b.ac_rms_mono_db - stats_a.ac_rms_mono_db),
            "ac_rms_l_db": round2(stats_b.ac_rms_l_db - stats_a.ac_rms_l_db),
            "ac_rms_r_db": round2(stats_b.ac_rms_r_db - stats_a.ac_rms_r_db),
            "peak_db": round2(stats_b.peak_db - stats_a.peak_db),
            "ac_peak_db": round2(stats_b.ac_peak_db - stats_a.ac_peak_db),
            "silence_ratio": round4(stats_b.silence_ratio - stats_a.silence_ratio),
            "ac_silence_ratio": round4(stats_b.ac_silence_ratio - stats_a.ac_silence_ratio),
            "channel_mode_match": stats_a.channel_mode == stats_b.channel_mode,
            "ac_channel_mode_match": stats_a.ac_channel_mode == stats_b.ac_channel_mode,
            "bands_db": {
                "sub_bass": round2(stats_b.bands.sub_bass - stats_a.bands.sub_bass),
                "bass": round2(stats_b.bands.bass - stats_a.bands.bass),
                "low_mid": round2(stats_b.bands.low_mid - stats_a.bands.low_mid),
                "mid": round2(stats_b.bands.mid - stats_a.bands.mid),
                "high_mid": round2(stats_b.bands.high_mid - stats_a.bands.high_mid),
                "treble": round2(stats_b.bands.treble - stats_a.bands.treble),
            },
            "envelope_correlation": env_match.map(|(corr, _)| round4(corr)),
            "envelope_best_lag_ms": env_match.map(|(_, lag)| round1(lag)),
            "ac_envelope_correlation": ac_env_match.map(|(corr, _)| round4(corr)),
            "ac_envelope_best_lag_ms": ac_env_match.map(|(_, lag)| round1(lag)),
        }
    })
}

#[allow(clippy::cast_precision_loss)]
fn rms_envelope(samples: &[[i16; 2]], window_ms: usize, dc_offset_mono: f64) -> Vec<f64> {
    let win = ((CAPTURE_RATE as usize) * window_ms / 1000).max(1);
    let scale = 1.0 / 32768.0;
    samples
        .chunks(win)
        .map(|chunk| {
            let sq: f64 = chunk
                .iter()
                .map(|&[l, r]| {
                    let mono = f64::midpoint(f64::from(l), f64::from(r)) * scale - dc_offset_mono;
                    mono * mono
                })
                .sum();
            (sq / chunk.len() as f64).sqrt()
        })
        .collect()
}

#[allow(clippy::cast_precision_loss, clippy::cast_possible_wrap)]
fn envelope_correlation(a: &[f64], b: &[f64], step_ms: f64) -> Option<(f64, f64)> {
    let n = a.len().min(b.len());
    if n < 3 {
        return None;
    }
    let max_lag = 15isize.min((n as isize) / 3);
    let mut best: Option<(f64, isize)> = None;
    for lag in -max_lag..=max_lag {
        let mut pairs = Vec::new();
        for (i, &xa) in a.iter().take(n).enumerate() {
            if let Ok(j) = usize::try_from(i as isize + lag)
                && j < n
            {
                pairs.push((xa, b[j]));
            }
        }
        if pairs.len() < 3 {
            continue;
        }
        let m = pairs.len() as f64;
        let mean_a = pairs.iter().map(|(x, _)| *x).sum::<f64>() / m;
        let mean_b = pairs.iter().map(|(_, y)| *y).sum::<f64>() / m;
        let mut cov = 0.0;
        let mut va = 0.0;
        let mut vb = 0.0;
        for (x, y) in pairs {
            let dx = x - mean_a;
            let dy = y - mean_b;
            cov += dx * dy;
            va += dx * dx;
            vb += dy * dy;
        }
        let denom = (va * vb).sqrt();
        if denom <= 1e-12 {
            continue;
        }
        let corr = (cov / denom).clamp(-1.0, 1.0);
        let better = match best {
            None => true,
            Some((best_corr, best_lag)) => {
                corr > best_corr + 1e-9
                    || ((corr - best_corr).abs() <= 1e-9 && lag.abs() < best_lag.abs())
            }
        };
        if better {
            best = Some((corr, lag));
        }
    }
    best.map(|(corr, lag)| (corr, lag as f64 * step_ms))
}

pub(crate) fn status(server: &mut Server, _: &Args) -> Result<Output> {
    let session = server.session()?;
    let samples = session.audio.slice_ms(None, None)?;
    let stats = analyze_pcm(&samples);
    Ok(json!({
        "session": session.handle,
        "name": session.name,
        "capturing": session.audio.enabled,
        "retained_frames": session.audio.len(),
        "total_captured_frames": session.audio.total_captured,
        "dropped_frames": session.audio.dropped_frames,
        "duration_ms": round2(session.audio.duration_ms()),
        "stats": stats.to_json(session.audio.native_rate_hz, false),
    })
    .into())
}

pub(crate) fn capture(server: &mut Server, args: &Args) -> Result<Output> {
    let enabled = args.flag("enabled", true);
    let clear = args.flag("clear", false);
    let session = server.session()?;
    session.audio.enabled = enabled;
    if clear {
        session.audio.clear();
    }
    Ok(json!({
        "session": session.handle,
        "capturing": session.audio.enabled,
        "retained_frames": session.audio.len(),
    })
    .into())
}

pub(crate) fn clear(server: &mut Server, _: &Args) -> Result<Output> {
    let session = server.session()?;
    session.audio.clear();
    Ok(json!({
        "session": session.handle,
        "cleared": true,
    })
    .into())
}

pub(crate) fn analyze(server: &mut Server, args: &Args) -> Result<Output> {
    let start_ms = args.int("start_ms");
    let end_ms = args.int("end_ms");
    let session = server.session()?;
    let samples = session.audio.slice_ms(start_ms, end_ms)?;
    if samples.is_empty() {
        return Err(ToolError::new(
            "No audio captured in that window. Step frames with run.step_frames first.",
        ));
    }
    let stats = analyze_pcm(&samples);
    Ok(stats.to_json(session.audio.native_rate_hz, true).into())
}

pub(crate) fn export_wav(server: &mut Server, args: &Args) -> Result<Output> {
    let path = args
        .text("path")
        .ok_or_else(|| ToolError::new("`path` is required."))?;
    crate::compare::preflight_output_path(path)?;
    let start_ms = args.int("start_ms");
    let end_ms = args.int("end_ms");
    let ac_coupled = args.flag("ac_coupled", false);
    let session = server.session()?;
    let mut samples = session.audio.slice_ms(start_ms, end_ms)?;
    if samples.is_empty() {
        return Err(ToolError::new(
            "No audio captured in that window. Step frames with run.step_frames first.",
        ));
    }
    if ac_coupled {
        ac_couple(&mut samples);
    }
    let wav = encode_wav(&samples)?;
    write_file(path, &wav)?;
    let stats = analyze_pcm(&samples);
    Ok(json!({
        "path": path,
        "bytes": wav.len(),
        "sha256": hex(&Sha256::digest(&wav)),
        "ac_coupled": ac_coupled,
        "stats": stats.to_json(session.audio.native_rate_hz, false),
    })
    .into())
}
