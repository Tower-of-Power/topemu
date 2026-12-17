// SPDX-License-Identifier: MPL-2.0
//! `pcm-triangle-v1`: integer conversion to 44100 Hz 16-bit stereo.
//!
//! # Used in
//!
//! Host disc import of every decoded audio member (WAVE, FLAC, MP3). This
//! establishes the disc's 44100-pair source timeline; it does not replace
//! the native 48000 Hz mixed-output grid or move host decoding into the
//! core (CD-DA sample holding, fader and projection stay in the existing
//! audio path).
//!
//! # Overview
//!
//! Mono is filtered once and duplicated. 44100 Hz bypasses the FIR.
//! Quantization is round-to-nearest, ties-to-even, then saturating, with no
//! dither. The accumulator is `i128`; overflow fails closed. No host
//! floating-point arithmetic is used on the sample path: floats are
//! interpreted as exact IEEE rationals. A bounded sliding window and tail
//! buffer suffice — the whole pre-conversion PCM stream is never retained,
//! and whole-file counts/phase are invariant under packet splits.
//!
//! # Behaviour and quirks
//!
//! ## Integer normalizer `pcm-triangle-v1`
//!
//! All rounding below is exact round-to-nearest, ties-to-even (also for negative
//! values); saturation clamps after rounding. No random dither. Convert each source
//! channel to signed Q1.31: a signed b-bit integer becomes `x*2^(32-b)`; unsigned
//! 8-bit first subtracts 128. For float, interpret finite IEEE bits as an exact
//! binary rational, multiply by 2^31, round and clamp to \[-2^31,2^31-1]. Reject
//! NaN/infinity; handle negative zero as zero. WAVE valid bits are extracted before
//! scaling. Extensible integer containers must have zero unused low bits; v1 rejects
//! nonzero padding as `InvalidSamples`. This specifies conversion without host floating-point arithmetic.
//!
//! For N retained pairs at constant R, output k=0..M-1, M=ceil(N*44100/R).
//! If R=44100 bypass filtering. Otherwise define the following fixed rational FIR
//! law independently for L and R, using mathematical integers:
//!
//! ```text
//! A = max(R, 44100)
//! w(k,j) = max(0, A - abs(j*44100 - k*R))
//! z[k] = round_even(sum_j w(k,j)*x[clamp(j,0,N-1)] / sum_j w(k,j))
//! ```
//!
//! Sum over every integer j with positive weight, including j outside the stream
//! with the stated endpoint extension. Accumulate in checked signed 128-bit
//! arithmetic. Coefficients depend only on integer rate/phase, not a platform math
//! library. This is a centered triangular FIR with zero timeline delay: import
//! lookahead supplies future samples, and the endpoints are held. At 22050 Hz,
//! input `\[0, 2^30]` gives four Q31 outputs `\[0, 2^29, 2^30, 2^30]`.
//! It is a bounded baseline filter, not a claim of ideal band limitation or
//! losslessness for alternate rates. Changing the filter requires a new version.
//!
//! Quantize z to i16 by `clamp(round_even(z/65536), -32768,32767)`, then serialize
//! L low byte, L high byte, R low byte, R high byte. At 44100 Hz signed i16 input
//! is byte-exact. Duplicate mono before serialization (filtering either one or both
//! identical channels must agree). Pad final FILE sector with zero pairs after
//! resampling/quantization. A bounded sliding window and tail buffer suffice; do
//! not retain the whole pre-conversion PCM stream. Whole-file counts and phase
//! must be invariant under all packet splits.
//!
//! This establishes the disc's 44100-pair source timeline. It does not replace the
//! existing native 48000 Hz mixed-output grid or move host decoding into the core.
//! CD-DA sample holding, fader and projection remain in the existing audio path.
//!
//!
//! # Known unknowns
//!
//!
//! # References
//!
//! 1. Project policy `pcm-triangle-v1` (versioned in `model.rs` as `PCM_POLICY`); changing the filter requires a new version and requalification. Format inputs: WAVE and FLAC references in `crates/top-content/src/disc/mod.rs` References.

use std::collections::VecDeque;
use std::path::Path;

use super::error::{DiscError, ErrorKind};

/// Output rate of [`PCM_POLICY`](super::model::PCM_POLICY).
pub(crate) const OUTPUT_RATE: u32 = 44_100;
/// PCM pairs in one CD-DA sector.
pub(crate) const PAIRS_PER_SECTOR: u64 = 588;
const MIN_RATE: u32 = 8_000;
const MAX_RATE: u32 = 192_000;
const MAX_TAPS: i128 = 64;

/// How one source sample is stored before Q1.31 conversion.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum SampleKind {
    /// WAVE unsigned 8-bit, biased by 128.
    Unsigned8,
    /// Signed integer, MSB-aligned in its container.
    Signed,
    /// IEEE binary32. Converted from the bit pattern, not host arithmetic.
    Float32,
    /// IEEE binary64. Converted from the bit pattern, not host arithmetic.
    Float64,
}

/// Layout of one interleaved PCM chunk.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) struct PcmFormat {
    pub kind: SampleKind,
    pub channels: u16,
    pub rate: u32,
    pub container_bits: u16,
    pub valid_bits: u16,
}

/// Receives normalized little-endian stereo pairs.
pub(crate) trait PcmSink {
    fn push_pair(&mut self, left: i16, right: i16) -> Result<(), DiscError>;
}

impl PcmSink for Vec<u8> {
    fn push_pair(&mut self, left: i16, right: i16) -> Result<(), DiscError> {
        self.try_reserve(4).map_err(|_error| allocation())?;
        self.extend_from_slice(&left.to_le_bytes());
        self.extend_from_slice(&right.to_le_bytes());
        Ok(())
    }
}

/// Streaming converter. The window holds only the taps still required.
pub(crate) struct Normalizer<'a> {
    path: &'a Path,
    rate: u32,
    channels: u16,
    left: VecDeque<i32>,
    right: VecDeque<i32>,
    /// Absolute source index of `left[0]`.
    base: u64,
    pushed: u64,
    next_k: u64,
    emitted: u64,
}

impl<'a> Normalizer<'a> {
    pub(crate) fn new(path: &'a Path, rate: u32, channels: u16) -> Result<Self, DiscError> {
        if !(MIN_RATE..=MAX_RATE).contains(&rate) {
            return Err(unsupported(
                path,
                &format!("sample rate {rate} Hz is outside {MIN_RATE}..={MAX_RATE}"),
            ));
        }
        if channels == 0 {
            return Err(unsupported(path, "audio has no channels"));
        }
        if !matches!(channels, 1 | 2) {
            return Err(unsupported(path, "more than 2 channels"));
        }
        Ok(Self {
            path,
            rate,
            channels,
            left: VecDeque::new(),
            right: VecDeque::new(),
            base: 0,
            pushed: 0,
            next_k: 0,
            emitted: 0,
        })
    }

    #[must_use]
    pub(crate) fn emitted(&self) -> u64 {
        self.emitted
    }

    /// Push one source frame already scaled to Q1.31. `right` is required for stereo.
    pub(crate) fn push_q31<S: PcmSink>(
        &mut self,
        left: i32,
        right: Option<i32>,
        sink: &mut S,
    ) -> Result<(), DiscError> {
        if self.channels == 2 && right.is_none() {
            return Err(invalid(self.path, "stereo frame is missing a channel"));
        }
        if self.rate == OUTPUT_RATE {
            return self.emit_bypass(left, right, sink);
        }
        self.store(left, right)?;
        self.drain_ready(sink)
    }

    /// Push interleaved little-endian PCM in `format`.
    pub(crate) fn push_interleaved<S: PcmSink>(
        &mut self,
        format: &PcmFormat,
        bytes: &[u8],
        sink: &mut S,
    ) -> Result<(), DiscError> {
        if format.rate != self.rate || format.channels != self.channels {
            return Err(invalid(self.path, "pcm rate or channel count changed"));
        }
        let width = sample_width(self.path, format.container_bits)?;
        let frame = width
            .checked_mul(usize::from(format.channels))
            .ok_or_else(|| overflow(self.path, "pcm frame"))?;
        if frame == 0 || !bytes.len().is_multiple_of(frame) {
            return Err(invalid(
                self.path,
                "pcm block is not a whole number of frames",
            ));
        }
        for chunk in bytes.chunks(frame) {
            let left = sample_to_q31(self.path, format, &chunk[..width])?;
            let right = if format.channels == 2 {
                Some(sample_to_q31(self.path, format, &chunk[width..])?)
            } else {
                None
            };
            self.push_q31(left, right, sink)?;
        }
        Ok(())
    }

    /// Emit the tail, including endpoint hold, and return `M`.
    pub(crate) fn finish<S: PcmSink>(&mut self, sink: &mut S) -> Result<u64, DiscError> {
        if self.pushed == 0 {
            return Err(invalid(self.path, "decoded audio has no samples"));
        }
        if self.rate != OUTPUT_RATE {
            let total = resampled_pairs(self.pushed, self.rate)?;
            while self.next_k < total {
                self.emit_k(sink, true)?;
                self.next_k = self
                    .next_k
                    .checked_add(1)
                    .ok_or_else(|| overflow(self.path, "output phase"))?;
                self.drop_stale(true)?;
            }
        }
        let expect = resampled_pairs(self.pushed, self.rate)?;
        if self.emitted != expect {
            return Err(overflow(self.path, "normalizer length"));
        }
        Ok(self.emitted)
    }

    fn emit_bypass<S: PcmSink>(
        &mut self,
        left: i32,
        right: Option<i32>,
        sink: &mut S,
    ) -> Result<(), DiscError> {
        let quantized_left = quantize(self.path, left)?;
        let quantized_right = if self.channels == 1 {
            quantized_left
        } else {
            quantize(self.path, right.unwrap_or(left))?
        };
        sink.push_pair(quantized_left, quantized_right)?;
        self.pushed = self
            .pushed
            .checked_add(1)
            .ok_or_else(|| overflow(self.path, "source count"))?;
        self.emitted = self
            .emitted
            .checked_add(1)
            .ok_or_else(|| overflow(self.path, "output count"))?;
        Ok(())
    }

    fn store(&mut self, left: i32, right: Option<i32>) -> Result<(), DiscError> {
        self.left.try_reserve(1).map_err(|_error| allocation())?;
        self.left.push_back(left);
        if self.channels == 2 {
            self.right.try_reserve(1).map_err(|_error| allocation())?;
            self.right.push_back(right.unwrap_or(0));
        }
        self.pushed = self
            .pushed
            .checked_add(1)
            .ok_or_else(|| overflow(self.path, "source count"))?;
        Ok(())
    }

    fn drain_ready<S: PcmSink>(&mut self, sink: &mut S) -> Result<(), DiscError> {
        let limit = resampled_pairs(self.pushed, self.rate)?;
        let pushed = i128::from(self.pushed);
        while self.next_k < limit {
            let (_lo, hi) = tap_bounds(self.path, self.next_k, self.rate)?;
            if hi >= pushed {
                break;
            }
            self.emit_k(sink, false)?;
            self.next_k = self
                .next_k
                .checked_add(1)
                .ok_or_else(|| overflow(self.path, "output phase"))?;
            self.drop_stale(false)?;
        }
        Ok(())
    }

    fn emit_k<S: PcmSink>(&mut self, sink: &mut S, endpoint: bool) -> Result<(), DiscError> {
        let left = quantize(self.path, self.convolve(true, endpoint)?)?;
        let right = if self.channels == 1 {
            left
        } else {
            quantize(self.path, self.convolve(false, endpoint)?)?
        };
        sink.push_pair(left, right)?;
        self.emitted = self
            .emitted
            .checked_add(1)
            .ok_or_else(|| overflow(self.path, "output count"))?;
        Ok(())
    }

    fn convolve(&self, left_plane: bool, endpoint: bool) -> Result<i32, DiscError> {
        let (j_lo, j_hi) = tap_bounds(self.path, self.next_k, self.rate)?;
        let span = j_hi
            .checked_sub(j_lo)
            .and_then(|delta| delta.checked_add(1))
            .ok_or_else(|| overflow(self.path, "fir span"))?;
        if !(1..=MAX_TAPS).contains(&span) {
            return Err(overflow(self.path, "fir span"));
        }
        let aperture = i128::from(self.rate.max(OUTPUT_RATE));
        let center = i128::from(self.next_k)
            .checked_mul(i128::from(self.rate))
            .ok_or_else(|| overflow(self.path, "fir center"))?;
        let mut acc = 0i128;
        let mut weight_sum = 0i128;
        for index in j_lo..=j_hi {
            let weight = tap_weight(self.path, index, center, aperture)?;
            if weight == 0 {
                continue;
            }
            let sample = self.sample_at(left_plane, index, endpoint)?;
            let product = weight
                .checked_mul(i128::from(sample))
                .ok_or_else(|| overflow(self.path, "fir product"))?;
            acc = acc
                .checked_add(product)
                .ok_or_else(|| overflow(self.path, "fir accumulator"))?;
            weight_sum = weight_sum
                .checked_add(weight)
                .ok_or_else(|| overflow(self.path, "fir weight"))?;
        }
        if weight_sum <= 0 {
            return Err(overflow(self.path, "fir weight"));
        }
        let value = round_even_div(self.path, acc, weight_sum)?;
        i32::try_from(value).map_err(|_error| overflow(self.path, "fir result"))
    }

    fn sample_at(&self, left_plane: bool, index: i128, endpoint: bool) -> Result<i32, DiscError> {
        let last = self
            .pushed
            .checked_sub(1)
            .ok_or_else(|| overflow(self.path, "empty fir"))?;
        let resolved = resolve_index(self.path, index, self.pushed, last, endpoint)?;
        if resolved < self.base {
            return Err(overflow(self.path, "fir window dropped a live tap"));
        }
        let offset = usize::try_from(resolved - self.base)
            .map_err(|_error| overflow(self.path, "fir index"))?;
        let plane = if left_plane || self.channels == 1 {
            &self.left
        } else {
            &self.right
        };
        plane
            .get(offset)
            .copied()
            .ok_or_else(|| overflow(self.path, "fir window"))
    }

    fn drop_stale(&mut self, _endpoint: bool) -> Result<(), DiscError> {
        let (j_lo, _hi) = tap_bounds(self.path, self.next_k, self.rate)?;
        let mut keep = if j_lo <= 0 {
            0
        } else {
            u64::try_from(j_lo).unwrap_or(u64::MAX)
        };
        if self.pushed > 0 {
            keep = keep.min(self.pushed - 1);
        }
        while self.base < keep {
            self.left.pop_front();
            if self.channels == 2 {
                self.right.pop_front();
            }
            self.base = self
                .base
                .checked_add(1)
                .ok_or_else(|| overflow(self.path, "window base"))?;
        }
        Ok(())
    }
}

/// `M = ceil(N * 44100 / R)`. At 44100 Hz this is `N`.
pub(crate) fn resampled_pairs(source_pairs: u64, rate: u32) -> Result<u64, DiscError> {
    if rate == 0 {
        return Err(DiscError::new(
            ErrorKind::ArithmeticOverflow,
            "sample rate is zero",
        ));
    }
    if rate == OUTPUT_RATE {
        return Ok(source_pairs);
    }
    source_pairs
        .checked_mul(u64::from(OUTPUT_RATE))
        .map(|product| product.div_ceil(u64::from(rate)))
        .ok_or_else(|| DiscError::new(ErrorKind::ArithmeticOverflow, "resampled length overflowed"))
}

/// `F = ceil(M / 588)`.
pub(crate) fn file_frames(pairs: u64) -> Result<u32, DiscError> {
    u32::try_from(pairs.div_ceil(PAIRS_PER_SECTOR))
        .map_err(|_error| DiscError::new(ErrorKind::ArithmeticOverflow, "sector count overflowed"))
}

fn resolve_index(
    path: &Path,
    index: i128,
    pushed: u64,
    last: u64,
    endpoint: bool,
) -> Result<u64, DiscError> {
    if index < 0 {
        return Ok(0);
    }
    let raw = u64::try_from(index).map_err(|_error| overflow(path, "fir index"))?;
    if raw >= pushed {
        if endpoint {
            Ok(last)
        } else {
            Err(overflow(path, "fir tap past input"))
        }
    } else {
        Ok(raw)
    }
}

fn tap_bounds(path: &Path, k: u64, rate: u32) -> Result<(i128, i128), DiscError> {
    let aperture = i128::from(rate.max(OUTPUT_RATE));
    let center = i128::from(k)
        .checked_mul(i128::from(rate))
        .ok_or_else(|| overflow(path, "fir center"))?;
    let output = i128::from(OUTPUT_RATE);
    let j_lo = (center - aperture).div_euclid(output) + 1;
    let j_hi = (center + aperture - 1).div_euclid(output);
    if j_hi < j_lo {
        return Err(overflow(path, "fir bounds"));
    }
    Ok((j_lo, j_hi))
}

fn tap_weight(path: &Path, index: i128, center: i128, aperture: i128) -> Result<i128, DiscError> {
    let position = index
        .checked_mul(i128::from(OUTPUT_RATE))
        .ok_or_else(|| overflow(path, "fir position"))?;
    let delta = position
        .checked_sub(center)
        .ok_or_else(|| overflow(path, "fir distance"))?;
    let distance = delta.unsigned_abs();
    let aperture = u128::try_from(aperture).map_err(|_error| overflow(path, "fir aperture"))?;
    if distance >= aperture {
        return Ok(0);
    }
    i128::try_from(aperture - distance).map_err(|_error| overflow(path, "fir weight"))
}

fn sample_width(path: &Path, bits: u16) -> Result<usize, DiscError> {
    if bits == 0 || !bits.is_multiple_of(8) || bits > 64 {
        return Err(invalid(path, "pcm container width"));
    }
    Ok(usize::from(bits / 8))
}

fn sample_to_q31(path: &Path, format: &PcmFormat, bytes: &[u8]) -> Result<i32, DiscError> {
    match format.kind {
        SampleKind::Unsigned8 => Ok(unsigned8_to_q31(bytes[0])),
        SampleKind::Signed => signed_container_to_q31(
            path,
            read_le_unsigned(bytes),
            u32::from(format.container_bits),
            u32::from(format.valid_bits),
        ),
        SampleKind::Float32 => {
            let bits = u32::from_le_bytes(bytes[..4].try_into().unwrap_or([0; 4]));
            ieee_to_q31(path, u64::from(bits), 8, 23)
        }
        SampleKind::Float64 => {
            let bits = u64::from_le_bytes(bytes[..8].try_into().unwrap_or([0; 8]));
            ieee_to_q31(path, bits, 11, 52)
        }
    }
}

fn unsigned8_to_q31(sample: u8) -> i32 {
    let centered = i32::from(sample) - 128;
    centered << 24
}

/// MSB-aligned signed PCM. Unused low bits must be zero.
pub(crate) fn signed_container_to_q31(
    path: &Path,
    raw: u32,
    container_bits: u32,
    valid_bits: u32,
) -> Result<i32, DiscError> {
    if valid_bits == 0 || valid_bits > container_bits || container_bits > 32 {
        return Err(invalid(path, "signed pcm width"));
    }
    let unused = container_bits - valid_bits;
    if unused > 0 {
        let mask = (1u32 << unused) - 1;
        if raw & mask != 0 {
            return Err(invalid(path, "unused low bits are not zero"));
        }
    }
    let shift = 32 - container_bits;
    let shifted = raw << shift;
    Ok(i32::from_ne_bytes(shifted.to_ne_bytes()))
}

/// Sign-extended integer whose magnitude fits in `bits` signed bits.
pub(crate) fn sign_extended_to_q31(path: &Path, sample: i32, bits: u32) -> Result<i32, DiscError> {
    if bits == 0 || bits > 32 {
        return Err(invalid(path, "signed pcm width"));
    }
    if bits < 32 {
        let limit = 1i32 << (bits - 1);
        if sample < -limit || sample >= limit {
            return Err(invalid(path, "sample does not fit in its bit depth"));
        }
    }
    let shift = 32 - bits;
    Ok(sample << shift)
}

fn read_le_unsigned(bytes: &[u8]) -> u32 {
    match bytes.len() {
        1 => u32::from(bytes[0]),
        2 => u32::from(u16::from_le_bytes([bytes[0], bytes[1]])),
        3 => u32::from(bytes[0]) | (u32::from(bytes[1]) << 8) | (u32::from(bytes[2]) << 16),
        _ => u32::from_le_bytes(bytes[..4].try_into().unwrap_or([0; 4])),
    }
}

/// Exact IEEE binary rational times `2^31`, rounded ties-to-even, then clamped.
pub(crate) fn ieee_to_q31(
    path: &Path,
    bits: u64,
    exp_bits: u32,
    frac_bits: u32,
) -> Result<i32, DiscError> {
    let sign = ((bits >> (exp_bits + frac_bits)) & 1) == 1;
    let exp_mask = (1u64 << exp_bits) - 1;
    let exp = (bits >> frac_bits) & exp_mask;
    let frac = bits & ((1u64 << frac_bits) - 1);
    if exp == exp_mask {
        return Err(invalid(path, "non-finite float sample"));
    }
    if exp == 0 {
        return Ok(0);
    }
    let exponent_bias = i32::try_from((1u32 << (exp_bits - 1)) - 1)
        .map_err(|_error| overflow(path, "float bias"))?;
    let shift = i32::try_from(exp).unwrap_or(i32::MAX) - exponent_bias + 31
        - i32::try_from(frac_bits).unwrap_or(0);
    let significand = i128::from((1u64 << frac_bits) | frac);
    // Clamp before shifting: checked_shl checks the shift amount, not lost bits.
    let magnitude = if shift >= 0 {
        if shift >= 31 || significand >= ((1i128 << 31) >> shift) {
            1i128 << 31
        } else {
            significand << shift
        }
    } else if shift <= -127 {
        // Even the largest significand is below half a Q31 unit here.
        0
    } else {
        round_even_div(path, significand, 1i128 << (-shift))?
    };
    Ok(apply_sign(magnitude, sign))
}

fn apply_sign(magnitude: i128, sign: bool) -> i32 {
    const LIMIT: i128 = 1i128 << 31;
    if magnitude >= LIMIT {
        return if sign { i32::MIN } else { i32::MAX };
    }
    let magnitude = i32::try_from(magnitude).unwrap_or(i32::MAX);
    if sign {
        magnitude.checked_neg().unwrap_or(i32::MIN)
    } else {
        magnitude
    }
}

fn quantize(path: &Path, value: i32) -> Result<i16, DiscError> {
    let rounded = round_even_div(path, i128::from(value), 65_536)?;
    if rounded > i128::from(i16::MAX) {
        Ok(i16::MAX)
    } else if rounded < i128::from(i16::MIN) {
        Ok(i16::MIN)
    } else {
        i16::try_from(rounded).map_err(|_error| overflow(path, "quantize"))
    }
}

fn round_even_div(path: &Path, numer: i128, den: i128) -> Result<i128, DiscError> {
    if den <= 0 {
        return Err(overflow(path, "divisor"));
    }
    let quotient = numer.div_euclid(den);
    let remainder = numer.rem_euclid(den);
    let twice = remainder
        .checked_mul(2)
        .ok_or_else(|| overflow(path, "remainder"))?;
    if twice < den || (twice == den && quotient.rem_euclid(2) == 0) {
        Ok(quotient)
    } else {
        quotient
            .checked_add(1)
            .ok_or_else(|| overflow(path, "round"))
    }
}

fn allocation() -> DiscError {
    DiscError::new(
        ErrorKind::AllocationFailed,
        "allocation failed during normalized audio",
    )
}

fn invalid(path: &Path, detail: &str) -> DiscError {
    DiscError::new(
        ErrorKind::InvalidSamples,
        format!("{}: {detail}", path.display()),
    )
}

fn unsupported(path: &Path, detail: &str) -> DiscError {
    DiscError::new(
        ErrorKind::UnsupportedFormat,
        format!("{}: {detail}", path.display()),
    )
}

fn overflow(path: &Path, stage: &str) -> DiscError {
    DiscError::new(
        ErrorKind::ArithmeticOverflow,
        format!("{}: normalizer overflow during {stage}", path.display()),
    )
}

#[cfg(test)]
mod tests {
    use std::path::Path;

    use super::{
        Normalizer, OUTPUT_RATE, PcmFormat, SampleKind, ieee_to_q31, quantize, resampled_pairs,
    };

    fn render(rate: u32, channels: u16, frames: &[(i32, Option<i32>)]) -> Vec<i16> {
        let path = Path::new("norm");
        let mut normalizer = Normalizer::new(path, rate, channels).unwrap();
        let mut bytes = Vec::new();
        for (left, right) in frames {
            normalizer.push_q31(*left, *right, &mut bytes).unwrap();
        }
        normalizer.finish(&mut bytes).unwrap();
        decode_i16(&bytes)
    }

    fn render_chunks(rate: u32, frames: &[i32], chunk: usize) -> Vec<i16> {
        let path = Path::new("norm");
        let mut normalizer = Normalizer::new(path, rate, 1).unwrap();
        let mut bytes = Vec::new();
        for piece in frames.chunks(chunk) {
            for sample in piece {
                normalizer.push_q31(*sample, None, &mut bytes).unwrap();
            }
        }
        normalizer.finish(&mut bytes).unwrap();
        decode_i16(&bytes)
    }

    fn decode_i16(bytes: &[u8]) -> Vec<i16> {
        bytes
            .as_chunks::<2>()
            .0
            .iter()
            .map(|pair| i16::from_le_bytes([pair[0], pair[1]]))
            .collect()
    }

    #[test]
    fn quantize_ties_to_even_and_saturates() {
        let path = Path::new("q");
        assert_eq!(quantize(path, 32_768).unwrap(), 0);
        assert_eq!(quantize(path, 98_304).unwrap(), 2);
        assert_eq!(quantize(path, -32_768).unwrap(), 0);
        assert_eq!(quantize(path, -98_304).unwrap(), -2);
        assert_eq!(quantize(path, i32::MAX).unwrap(), i16::MAX);
        assert_eq!(quantize(path, i32::MIN).unwrap(), i16::MIN);
    }

    #[test]
    fn triangle_22050_matches_the_spec_vector() {
        let half = 1i32 << 30;
        let samples = render(22_050, 1, &[(0, None), (half, None)]);
        assert_eq!(
            samples,
            vec![0, 0, 8_192, 8_192, 16_384, 16_384, 16_384, 16_384]
        );
    }

    #[test]
    fn rate_44100_signed_i16_is_byte_exact() {
        let path = Path::new("pcm");
        let format = PcmFormat {
            kind: SampleKind::Signed,
            channels: 2,
            rate: OUTPUT_RATE,
            container_bits: 16,
            valid_bits: 16,
        };
        let raw = [0x00, 0x80, 0xff, 0x7f, 0x34, 0x12, 0xfe, 0xff];
        let mut normalizer = Normalizer::new(path, OUTPUT_RATE, 2).unwrap();
        let mut out = Vec::new();
        normalizer
            .push_interleaved(&format, &raw, &mut out)
            .unwrap();
        normalizer.finish(&mut out).unwrap();
        assert_eq!(out, raw);
    }

    #[test]
    fn mono_matches_identical_stereo_channels() {
        let frames = [0i32, 1 << 20, -(1 << 28), i32::MAX, i32::MIN];
        let mono = render(
            22_050,
            1,
            &frames
                .iter()
                .map(|sample| (*sample, None))
                .collect::<Vec<_>>(),
        );
        let stereo = render(
            22_050,
            2,
            &frames
                .iter()
                .map(|sample| (*sample, Some(*sample)))
                .collect::<Vec<_>>(),
        );
        assert_eq!(mono, stereo);
    }

    #[test]
    fn chunk_splits_match_the_whole_buffer() {
        let frames: Vec<i32> = (0..17).map(|index| index * 1_000_000 - 8_000_000).collect();
        let whole = render_chunks(48_000, &frames, frames.len());
        assert_eq!(render_chunks(48_000, &frames, 1), whole);
        assert_eq!(render_chunks(48_000, &frames, 3), whole);
        assert_eq!(
            render_chunks(96_000, &frames, 1),
            render_chunks(96_000, &frames, 5)
        );
    }

    #[test]
    fn twenty_four_bit_peak_saturates_without_dither() {
        let path = Path::new("pcm");
        let format = PcmFormat {
            kind: SampleKind::Signed,
            channels: 1,
            rate: OUTPUT_RATE,
            container_bits: 24,
            valid_bits: 24,
        };
        let mut normalizer = Normalizer::new(path, OUTPUT_RATE, 1).unwrap();
        let mut out = Vec::new();
        normalizer
            .push_interleaved(&format, &[0xff, 0xff, 0x7f], &mut out)
            .unwrap();
        normalizer.finish(&mut out).unwrap();
        assert_eq!(decode_i16(&out), vec![i16::MAX, i16::MAX]);
    }

    #[test]
    fn unsigned_eight_bit_endpoints() {
        let path = Path::new("pcm");
        let format = PcmFormat {
            kind: SampleKind::Unsigned8,
            channels: 1,
            rate: OUTPUT_RATE,
            container_bits: 8,
            valid_bits: 8,
        };
        let mut normalizer = Normalizer::new(path, OUTPUT_RATE, 1).unwrap();
        let mut out = Vec::new();
        normalizer
            .push_interleaved(&format, &[128, 255, 0], &mut out)
            .unwrap();
        normalizer.finish(&mut out).unwrap();
        assert_eq!(
            decode_i16(&out),
            vec![0, 0, 32_512, 32_512, -32_768, -32_768]
        );
    }

    #[test]
    fn ieee_values_match_the_spec_examples() {
        let path = Path::new("float");
        let half = ieee_to_q31(path, u64::from(0.5f32.to_bits()), 8, 23).unwrap();
        assert_eq!(quantize(path, half).unwrap(), 16_384);
        let one = ieee_to_q31(path, u64::from(1.0f32.to_bits()), 8, 23).unwrap();
        assert_eq!(one, i32::MAX);
        assert_eq!(quantize(path, one).unwrap(), i16::MAX);
        let neg = ieee_to_q31(path, u64::from((-1.0f32).to_bits()), 8, 23).unwrap();
        assert_eq!(neg, i32::MIN);
        assert_eq!(quantize(path, neg).unwrap(), i16::MIN);
        assert!(ieee_to_q31(path, u64::from(f32::NAN.to_bits()), 8, 23).is_err());
        assert!(ieee_to_q31(path, u64::from(f32::INFINITY.to_bits()), 8, 23).is_err());
        assert_eq!(
            ieee_to_q31(path, u64::from((-0.0f32).to_bits()), 8, 23).unwrap(),
            0
        );
        assert_eq!(ieee_to_q31(path, 1, 8, 23).unwrap(), 0);
        let wide = ieee_to_q31(path, 0.5f64.to_bits(), 11, 52).unwrap();
        assert_eq!(wide, half);
    }

    #[test]
    fn example_lengths_match_the_spec() {
        assert_eq!(resampled_pairs(8_452, 44_100).unwrap(), 8_452);
        assert_eq!(resampled_pairs(48_001, 48_000).unwrap(), 44_101);
        let zeros = vec![0i32; 48_001];
        assert_eq!(render_chunks(48_000, &zeros, 1_000).len(), 44_101 * 2);
    }
}

#[cfg(test)]
mod reference_tests {
    use super::*;

    fn rounded(n: i128, d: i128) -> i128 {
        let sign = n.signum();
        let magnitude = n.abs();
        let whole = magnitude / d;
        let rem = magnitude % d;
        sign * (whole + i128::from(rem * 2 > d || (rem * 2 == d && whole % 2 == 1)))
    }

    #[test]
    fn fir_matches_dense_integer_definition_for_impulses_ramps_and_endpoints() {
        let path = Path::new("reference");
        for rate in [8_000, 22_050, 44_100, 48_000, 96_000, 192_000] {
            for count in [1, 2, 3, 17] {
                for impulse in [false, true] {
                    let input: Vec<i32> = (0..count)
                        .map(|i| {
                            if impulse {
                                if i == count / 2 { i32::MAX } else { i32::MIN }
                            } else {
                                (i * 123_456_789) - 987_654_321
                            }
                        })
                        .collect();
                    let mut normalizer = Normalizer::new(path, rate, 2).unwrap();
                    let mut bytes = Vec::new();
                    for &value in &input {
                        normalizer
                            .push_q31(value, Some(-value.saturating_add(1)), &mut bytes)
                            .unwrap();
                    }
                    normalizer.finish(&mut bytes).unwrap();
                    let total =
                        (i128::from(count) * 44_100 + i128::from(rate) - 1) / i128::from(rate);
                    let mut expected = Vec::new();
                    for k in 0..total {
                        for right in [false, true] {
                            let source = |j: i128| {
                                let index =
                                    usize::try_from(j.clamp(0, i128::from(count) - 1)).unwrap();
                                let sample = input[index];
                                i128::from(if right {
                                    -sample.saturating_add(1)
                                } else {
                                    sample
                                })
                            };
                            let q31 = if rate == 44_100 {
                                source(k)
                            } else {
                                let aperture = i128::from(rate.max(44_100));
                                let mut sum = 0;
                                let mut weights = 0;
                                // Deliberately dense, independent of production tap_bounds/window.
                                for j in -8..i128::from(count) + 8 {
                                    let weight = (aperture
                                        - (j * 44_100 - k * i128::from(rate)).abs())
                                    .max(0);
                                    sum += weight * source(j);
                                    weights += weight;
                                }
                                rounded(sum, weights)
                            };
                            let value = rounded(q31, 65_536).clamp(-32_768, 32_767);
                            expected.extend(i16::try_from(value).unwrap().to_le_bytes());
                        }
                    }
                    assert_eq!(
                        bytes, expected,
                        "rate {rate} count {count} impulse {impulse}"
                    );
                }
            }
        }
    }

    #[test]
    fn arithmetic_overflow_and_ieee_extremes_fail_closed_or_saturate() {
        let path = Path::new("bounds");
        assert_eq!(
            resampled_pairs(u64::MAX, 8_000).unwrap_err().kind(),
            ErrorKind::ArithmeticOverflow
        );
        assert_eq!(
            round_even_div(path, i128::MAX - 1, i128::MAX)
                .unwrap_err()
                .kind(),
            ErrorKind::ArithmeticOverflow
        );
        for value in [f64::MAX, 1e100, 1e30] {
            assert_eq!(
                ieee_to_q31(path, value.to_bits(), 11, 52).unwrap(),
                i32::MAX
            );
            assert_eq!(
                ieee_to_q31(path, (-value).to_bits(), 11, 52).unwrap(),
                i32::MIN
            );
        }
        for value in [f64::MIN_POSITIVE, 1e-100, 1e-30] {
            assert_eq!(ieee_to_q31(path, value.to_bits(), 11, 52).unwrap(), 0);
        }
        assert_eq!(
            ieee_to_q31(path, (0.5f64 / 2_147_483_648.0).to_bits(), 11, 52).unwrap(),
            0
        );
    }
}
