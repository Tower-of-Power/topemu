// SPDX-License-Identifier: MPL-2.0
//! YM2610 ADPCM-A encoder and 1 MiB PCM RAM packer for Neo Geo CD.
//!
//! Clean-room encoder matching the decoder modelled in
//! `crates/top-opnb/src/adpcm.rs` (OPNB spec section 4). The decoder
//! parameters are fixed hardware constants:
//!
//! - `STEPS[49]`, the step-size table indexed by a 0..=48 step index.
//! - `INDEX_CHANGE[8] = [-1, -1, -1, -1, 2, 5, 7, 9]`, applied to the
//!   step index by the low three bits of each nibble, clamped to 0..=48.
//! - One nibble `n` (`0..=15`) decodes from `(predictor, step)` as
//!   `delta = (2 * (n & 7) + 1) * STEPS[step] / 8`,
//!   `next = predictor + delta` when bit 3 of `n` is clear, otherwise
//!   `predictor - delta`, wrapped into the 12-bit signed range
//!   `-2048..=2047`. Bytes pack the high nibble first.
//!
//! The encoder greedily picks, for each 12-bit target sample, the nibble
//! whose *unwrapped* candidate predictor lands in `-2048..=2047` and is
//! closest to the target (ties go to the lowest nibble index); candidates
//! that would overflow the 12-bit range are rejected so playback never
//! takes the decoder's wrap discontinuity. Samples are resampled with
//! exact integer linear interpolation to the ADPCM-A nibble rate
//! `TICKS_PER_SECOND / ADPCM_PERIOD` (NGCD ticks), and packed onto
//! 256-byte PCM RAM pages, padding the final page with encoded silence
//! (target 0) so no DC click trails the sample.
//!
//! Hardware boundary guard (`crates/top-opnb/src/adpcm.rs:63`, OPNB spec
//! section 4.1): a voice stops when its cursor reaches
//! `((end_page + 1) << 8) & 0x0F_FFFF`, compared on the low 20 address
//! bits. A sample spanning all 4096 pages would therefore stop at nibble
//! zero, so one sample may span at most 4095 pages while the whole RAM
//! holds at most 4096 pages.

use std::vec::Vec;

use top_sound_rig::ngcd::{ADPCM_PERIOD, PCM_RAM_LEN, TICKS_PER_SECOND};

use crate::Sample;

/// PCM RAM page size in bytes. ADPCM-A addresses are in 256-byte blocks.
pub const PAGE_SIZE: usize = 256;

/// Total PCM RAM size in bytes (1 MiB).
pub const MAX_BYTES: usize = PCM_RAM_LEN;

/// Total PCM RAM pages (4096). One sample may use at most
/// `MAX_PAGES - 1` of them; see the module-level guard note.
pub const MAX_PAGES: usize = MAX_BYTES / PAGE_SIZE;

/// Step sizes indexed by step index 0..=48 (OPNB spec section 4.2).
pub const STEPS: [i16; 49] = [
    16, 17, 19, 21, 23, 25, 28, 31, 34, 37, 41, 45, 50, 55, 60, 66, 73, 80, 88, 97, 107, 118, 130,
    143, 157, 173, 190, 209, 230, 253, 279, 307, 337, 371, 408, 449, 494, 544, 598, 658, 724, 796,
    876, 963, 1060, 1166, 1282, 1411, 1552,
];

/// Step-index change selected by the low three bits of a nibble.
pub const INDEX_CHANGE: [i8; 8] = [-1, -1, -1, -1, 2, 5, 7, 9];

/// Errors returned while encoding or packing ADPCM-A samples.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Error {
    /// The sample has no input samples.
    EmptySample,
    /// The sample rate is zero.
    InvalidSampleRate,
    /// The packed PCM would exceed the 1 MiB RAM, or one sample would
    /// span 4096 pages (see the module-level guard note).
    PcmRamFull,
}

impl core::fmt::Display for Error {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.write_str(match self {
            Self::EmptySample => "empty ADPCM-A sample",
            Self::InvalidSampleRate => "invalid ADPCM-A sample rate",
            Self::PcmRamFull => "ADPCM-A PCM RAM full",
        })
    }
}

/// One packed sample's span inside PCM RAM.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct AdpcmSpan {
    /// First 256-byte page of the sample.
    pub start_page: u16,
    /// Inclusive last 256-byte page of the sample.
    pub end_page: u16,
    /// Decoded nibble count of the sample itself, excluding the encoded
    /// silence padding that fills its final page.
    pub nibbles: usize,
}

/// The result of packing samples into PCM RAM.
#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct PackedPcm {
    /// 1 MiB-or-less PCM RAM image, a whole number of 256-byte pages.
    pub bytes: Vec<u8>,
    /// Span of each packed sample, in packing order.
    pub spans: Vec<AdpcmSpan>,
}

/// Wrap an integer into the 12-bit signed range `-2048..=2047`.
#[must_use]
pub fn wrap_i12(value: i32) -> i16 {
    let wrapped = value.rem_euclid(4096);
    let signed = if wrapped >= 2048 {
        wrapped - 4096
    } else {
        wrapped
    };
    i16::try_from(signed).unwrap_or(0)
}

/// Decode one nibble exactly as the hardware does, returning the next
/// `(predictor, step)`. `step` is clamped to `0..=48`, only the low four
/// bits of `nibble` are used, and the predictor wraps modulo 4096.
#[must_use]
pub fn decode_nibble(predictor: i16, step: i8, nibble: u8) -> (i16, i8) {
    let step = step.clamp(0, 48);
    let step_index = usize::try_from(step).unwrap_or(0);
    let delta = i32::from(2 * i16::from(nibble & 7) + 1) * i32::from(STEPS[step_index]) / 8;
    let raw = i32::from(predictor) + if nibble & 8 == 0 { delta } else { -delta };
    let next_step = (step + INDEX_CHANGE[usize::from(nibble & 7)]).clamp(0, 48);
    (wrap_i12(raw), next_step)
}

/// Decode packed ADPCM-A bytes (high nibble first) into 12-bit predictor
/// samples, starting from predictor 0 and step index 0, as at voice start.
#[must_use]
pub fn decode(bytes: &[u8]) -> Vec<i16> {
    let mut out = Vec::with_capacity(bytes.len() * 2);
    let (mut predictor, mut step) = (0i16, 0i8);
    for &byte in bytes {
        for nibble in [byte >> 4, byte & 15] {
            (predictor, step) = decode_nibble(predictor, step, nibble);
            out.push(predictor);
        }
    }
    out
}

/// Stateful greedy ADPCM-A encoder. Feed it 12-bit targets one at a time;
/// it emits the nibble minimizing the distance to the target among the
/// candidates whose unwrapped predictor stays inside `-2048..=2047`
/// (ties go to the lowest nibble index).
#[derive(Clone, Copy, Debug)]
pub struct Encoder {
    predictor: i16,
    step: i8,
}

impl Default for Encoder {
    fn default() -> Self {
        Self::new()
    }
}

impl Encoder {
    #[must_use]
    pub const fn new() -> Self {
        Self {
            predictor: 0,
            step: 0,
        }
    }

    #[must_use]
    pub const fn predictor(&self) -> i16 {
        self.predictor
    }

    #[must_use]
    pub const fn step(&self) -> i8 {
        self.step
    }

    /// Encode one 12-bit target (clamped to `-2048..=2047`), returning the
    /// chosen nibble.
    pub fn encode_i12(&mut self, target: i16) -> u8 {
        let target = target.clamp(-2048, 2047);
        let step_index = usize::try_from(self.step).unwrap_or(0);
        let step_size = i32::from(STEPS[step_index]);
        let mut best: Option<(i32, u8, i16, i8)> = None;
        for nibble in 0..16u8 {
            let delta = i32::from(2 * i16::from(nibble & 7) + 1) * step_size / 8;
            let candidate =
                i32::from(self.predictor) + if nibble & 8 == 0 { delta } else { -delta };
            if !(-2048..=2047).contains(&candidate) {
                continue;
            }
            let error = (candidate - i32::from(target)).abs();
            if best.is_none_or(|(best_error, _, _, _)| error < best_error) {
                let next_step = (self.step + INDEX_CHANGE[usize::from(nibble & 7)]).clamp(0, 48);
                best = Some((
                    error,
                    nibble,
                    i16::try_from(candidate).unwrap_or(0),
                    next_step,
                ));
            }
        }
        // At least one magnitude-0 sign always stays in range, so `best`
        // is set; fall back to the hardware wrap rather than panicking.
        let (_, nibble, predictor, step) = best.unwrap_or_else(|| {
            let (predictor, step) = decode_nibble(self.predictor, self.step, 0);
            (0, 0, predictor, step)
        });
        self.predictor = predictor;
        self.step = step;
        nibble
    }

    /// Encode targets into nibble values (one per target), without byte
    /// packing or page padding.
    pub fn encode_nibbles(&mut self, targets: &[i16]) -> Vec<u8> {
        targets
            .iter()
            .map(|&target| self.encode_i12(target))
            .collect()
    }

    /// Encode targets into packed bytes, high nibble first. A trailing
    /// odd nibble is padded with a `0x0` low nibble.
    pub fn encode_pcm_i12(&mut self, targets: &[i16]) -> Vec<u8> {
        pack_nibbles(&self.encode_nibbles(targets))
    }
}

/// Pack nibble values (low four bits of each element) into bytes, high
/// nibble first, padding a trailing odd nibble with `0x0`.
#[must_use]
pub fn pack_nibbles(nibbles: &[u8]) -> Vec<u8> {
    let mut bytes = Vec::with_capacity(nibbles.len().div_ceil(2));
    let mut chunks = nibbles.chunks_exact(2);
    for pair in &mut chunks {
        bytes.push((pair[0] & 15) << 4 | (pair[1] & 15));
    }
    if let [last] = chunks.remainder() {
        bytes.push((last & 15) << 4);
    }
    bytes
}

/// Convert an unsigned 8-bit sample to the 12-bit signed range.
#[must_use]
pub fn u8_to_i12(value: u8) -> i16 {
    (i16::from(value) - 128) * 16
}

/// Encode unsigned 8-bit samples as ADPCM-A bytes.
#[must_use]
pub fn encode_u8(samples: &[u8]) -> Vec<u8> {
    let targets: Vec<i16> = samples.iter().map(|&sample| u8_to_i12(sample)).collect();
    Encoder::new().encode_pcm_i12(&targets)
}

/// Encode 12-bit signed targets as ADPCM-A bytes.
#[must_use]
pub fn encode_pcm_i12(targets: &[i16]) -> Vec<u8> {
    Encoder::new().encode_pcm_i12(targets)
}

/// Number of ADPCM-A nibbles produced by resampling `input_len` samples at
/// `rate` Hz to the exact NGCD ADPCM-A rate
/// `TICKS_PER_SECOND / ADPCM_PERIOD`, with a minimum of one nibble for a
/// non-empty input.
#[must_use]
pub fn output_nibbles(rate: u32, input_len: usize) -> usize {
    if input_len == 0 || rate == 0 {
        return 0;
    }
    let count = u128::try_from(input_len).unwrap_or(u128::MAX) * u128::from(TICKS_PER_SECOND)
        / (u128::from(rate) * u128::from(ADPCM_PERIOD));
    usize::try_from(count).unwrap_or(usize::MAX).max(1)
}

/// Resample unsigned 8-bit PCM at `rate` Hz to 12-bit targets at the exact
/// ADPCM-A nibble rate, using integer linear interpolation truncating toward
/// zero.
///
/// # Errors
/// Returns [`Error::EmptySample`] for empty input, [`Error::InvalidSampleRate`]
/// for a zero rate, and [`Error::PcmRamFull`] if the resampled output would
/// exceed [`MAX_BYTES`] * 2 nibbles.
pub fn resample_to_adpcm_a(pcm: &[u8], rate: u32) -> Result<Vec<i16>, Error> {
    if pcm.is_empty() {
        return Err(Error::EmptySample);
    }
    if rate == 0 {
        return Err(Error::InvalidSampleRate);
    }
    let count = output_nibbles(rate, pcm.len());
    if count > MAX_BYTES * 2 {
        return Err(Error::PcmRamFull);
    }
    Ok(resample_with_count(pcm, rate, count))
}

fn resample_with_count(pcm: &[u8], rate: u32, count: usize) -> Vec<i16> {
    let input: Vec<i16> = pcm.iter().map(|&sample| u8_to_i12(sample)).collect();
    let denominator = u128::from(TICKS_PER_SECOND);
    let mut out = Vec::with_capacity(count);
    for index in 0..count {
        let position = u128::try_from(index).unwrap_or(u128::MAX)
            * u128::from(rate)
            * u128::from(ADPCM_PERIOD);
        let base = usize::try_from(position / denominator).unwrap_or(usize::MAX);
        if base + 1 >= input.len() {
            out.push(input[input.len() - 1]);
            continue;
        }
        let fraction = position % denominator;
        let a = i128::from(input[base]);
        let b = i128::from(input[base + 1]);
        let value = (a * i128::try_from(denominator - fraction).unwrap_or(0)
            + b * i128::try_from(fraction).unwrap_or(0))
            / i128::try_from(denominator).unwrap_or(1);
        out.push(i16::try_from(value.clamp(-2048, 2047)).unwrap_or(0));
    }
    out
}

fn pages_for_nibbles(nibbles: usize) -> usize {
    // Each page holds PAGE_SIZE bytes = 2 * PAGE_SIZE nibbles.
    nibbles.div_ceil(2 * PAGE_SIZE)
}

/// Incremental 1 MiB PCM RAM packer. Samples are appended on page
/// boundaries; use [`Packer::finish`] to take the packed image.
#[derive(Clone, Debug, Default)]
pub struct Packer {
    bytes: Vec<u8>,
    spans: Vec<AdpcmSpan>,
}

impl Packer {
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    #[must_use]
    pub fn bytes(&self) -> &[u8] {
        &self.bytes
    }

    #[must_use]
    pub fn spans(&self) -> &[AdpcmSpan] {
        &self.spans
    }

    /// Append one tracker sample, resampled to the ADPCM-A rate.
    ///
    /// # Errors
    /// Returns [`Error::EmptySample`], [`Error::InvalidSampleRate`] or
    /// [`Error::PcmRamFull`] as described on [`Error`]; on error the
    /// packer is left unchanged.
    pub fn pack(&mut self, sample: &Sample) -> Result<AdpcmSpan, Error> {
        if sample.pcm.is_empty() {
            return Err(Error::EmptySample);
        }
        if sample.rate == 0 {
            return Err(Error::InvalidSampleRate);
        }
        let count = output_nibbles(sample.rate, sample.pcm.len());
        let pages = self.reserve(count)?;
        let targets = resample_with_count(&sample.pcm, sample.rate, count);
        Ok(self.append_nibbles(&targets, pages))
    }

    /// Append already-rate-matched 12-bit targets without resampling.
    ///
    /// # Errors
    /// Returns [`Error::EmptySample`] for empty input or
    /// [`Error::PcmRamFull`] when the target would exceed the RAM or the
    /// 4095-page single-sample cap; on error the packer is unchanged.
    pub fn pack_i12(&mut self, targets: &[i16]) -> Result<AdpcmSpan, Error> {
        if targets.is_empty() {
            return Err(Error::EmptySample);
        }
        let pages = self.reserve(targets.len())?;
        Ok(self.append_nibbles(targets, pages))
    }

    /// Take the packed PCM RAM image and spans.
    #[must_use]
    pub fn finish(self) -> PackedPcm {
        PackedPcm {
            bytes: self.bytes,
            spans: self.spans,
        }
    }

    fn reserve(&self, nibbles: usize) -> Result<usize, Error> {
        let pages = pages_for_nibbles(nibbles);
        let used = self.bytes.len() / PAGE_SIZE;
        // A sample spanning all 4096 pages would stop at nibble zero on
        // the hardware end compare, so cap one sample at 4095 pages.
        if pages > MAX_PAGES - 1 || used + pages > MAX_PAGES {
            return Err(Error::PcmRamFull);
        }
        Ok(pages)
    }

    fn append_nibbles(&mut self, targets: &[i16], pages: usize) -> AdpcmSpan {
        let mut encoder = Encoder::new();
        let mut nibbles = encoder.encode_nibbles(targets);
        let padded = pages * 2 * PAGE_SIZE;
        nibbles.resize(padded, 0);
        for slot in &mut nibbles[targets.len()..] {
            *slot = encoder.encode_i12(0);
        }
        let start_page = u16::try_from(self.bytes.len() / PAGE_SIZE).unwrap_or(u16::MAX);
        self.bytes.extend(pack_nibbles(&nibbles));
        debug_assert_eq!(self.bytes.len() % PAGE_SIZE, 0);
        let span = AdpcmSpan {
            start_page,
            end_page: start_page + u16::try_from(pages).unwrap_or(u16::MAX) - 1,
            nibbles: targets.len(),
        };
        self.spans.push(span);
        span
    }
}

/// Pack tracker samples sequentially into a PCM RAM image.
///
/// # Errors
/// Propagates the first error from [`Packer::pack`] for any sample.
pub fn pack_samples(samples: &[Sample]) -> Result<PackedPcm, Error> {
    let mut packer = Packer::new();
    for sample in samples {
        packer.pack(sample)?;
    }
    Ok(packer.finish())
}

/// Pack a single tracker sample into a PCM RAM image.
///
/// # Errors
/// Propagates any error from [`pack_samples`].
pub fn pack_sample(sample: &Sample) -> Result<PackedPcm, Error> {
    pack_samples(core::slice::from_ref(sample))
}

/// Maximum addressable cartridge V-A ROM size on the 24-bit bus (16 MiB).
pub const CART_MAX_BYTES: usize = 16 * 1024 * 1024;

/// Maximum addressable 256-byte V-A pages on a Neo Geo cartridge (`65_536`).
pub const CART_MAX_PAGES: usize = CART_MAX_BYTES / PAGE_SIZE;

/// Pages inside one 1 MiB hardware ADPCM-A bank (`4096`). Each sample stays
/// strictly inside a single 1 MiB bank because the hardware's running cursor
/// wraps on the low 20 address bits (`top-opnb` section 4.1).
pub const BANK_PAGES: usize = MAX_PAGES;

/// Number of ADPCM-A nibbles produced by resampling `input_len` samples at
/// `rate` Hz to the exact ADPCM-A nibble rate `ym_hz / 432` of a cartridge
/// board (MVS: `8_000_000 / 432`, AES: `8_055_943 / 432`), with a minimum of
/// one nibble for a non-empty input.
#[must_use]
pub fn output_nibbles_for_ym_hz(rate: u32, input_len: usize, ym_hz: u32) -> usize {
    if input_len == 0 || rate == 0 || ym_hz == 0 {
        return 0;
    }
    let count = u128::try_from(input_len).unwrap_or(u128::MAX) * u128::from(ym_hz)
        / (u128::from(rate) * 432);
    usize::try_from(count).unwrap_or(usize::MAX).max(1)
}

fn resample_with_ym_hz(pcm: &[u8], rate: u32, count: usize, ym_hz: u32) -> Vec<i16> {
    let input: Vec<i16> = pcm.iter().map(|&sample| u8_to_i12(sample)).collect();
    let denominator = u128::from(ym_hz);
    let mut out = Vec::with_capacity(count);
    for index in 0..count {
        let position = u128::try_from(index).unwrap_or(u128::MAX) * u128::from(rate) * 432;
        let base = usize::try_from(position / denominator).unwrap_or(usize::MAX);
        if base + 1 >= input.len() {
            out.push(input[input.len() - 1]);
            continue;
        }
        let fraction = position % denominator;
        let a = i128::from(input[base]);
        let b = i128::from(input[base + 1]);
        let value = (a * i128::try_from(denominator - fraction).unwrap_or(0)
            + b * i128::try_from(fraction).unwrap_or(0))
            / i128::try_from(denominator).unwrap_or(1);
        out.push(i16::try_from(value.clamp(-2048, 2047)).unwrap_or(0));
    }
    out
}

/// Incremental 16 MiB cartridge V-A ROM packer for a given YM2610 input clock
/// (`8_000_000` Hz on MVS, `8_055_943` Hz on AES). Keeps every sample within a
/// single 1 MiB hardware window (`start_page >> 12 == end_page >> 12`) and at
/// most 4095 pages long so the 20-bit hardware end compare never wraps early.
#[derive(Clone, Debug)]
pub struct CartridgePacker {
    ym_hz: u32,
    bytes: Vec<u8>,
    spans: Vec<AdpcmSpan>,
}

impl CartridgePacker {
    #[must_use]
    pub const fn new(ym_hz: u32) -> Self {
        Self {
            ym_hz,
            bytes: Vec::new(),
            spans: Vec::new(),
        }
    }

    #[must_use]
    pub fn bytes(&self) -> &[u8] {
        &self.bytes
    }

    #[must_use]
    pub fn spans(&self) -> &[AdpcmSpan] {
        &self.spans
    }

    /// Append one tracker sample, resampled to the board's exact ADPCM-A rate.
    ///
    /// # Errors
    /// Returns [`Error::EmptySample`], [`Error::InvalidSampleRate`], or
    /// [`Error::PcmRamFull`] when the sample exceeds 4095 pages or the 16 MiB
    /// V-A bus; on error the packer is left unchanged.
    pub fn pack(&mut self, sample: &Sample) -> Result<AdpcmSpan, Error> {
        if sample.pcm.is_empty() {
            return Err(Error::EmptySample);
        }
        if sample.rate == 0 || self.ym_hz == 0 {
            return Err(Error::InvalidSampleRate);
        }
        let count = output_nibbles_for_ym_hz(sample.rate, sample.pcm.len(), self.ym_hz);
        let pages = pages_for_nibbles(count);
        if pages > BANK_PAGES - 1 {
            return Err(Error::PcmRamFull);
        }
        let mut used = self.bytes.len() / PAGE_SIZE;
        let in_bank = used % BANK_PAGES;
        // Never cross a 1 MiB hardware boundary: pad to the next bank if needed.
        let pad_pages = if in_bank != 0 && in_bank + pages > BANK_PAGES {
            BANK_PAGES - in_bank
        } else {
            0
        };
        used += pad_pages;
        if used
            .checked_add(pages)
            .is_none_or(|end| end > CART_MAX_PAGES)
        {
            return Err(Error::PcmRamFull);
        }
        let Ok(start_page) = u16::try_from(used) else {
            return Err(Error::PcmRamFull);
        };
        let Ok(end_page) = u16::try_from(used + pages - 1) else {
            return Err(Error::PcmRamFull);
        };
        let targets = resample_with_ym_hz(&sample.pcm, sample.rate, count, self.ym_hz);
        if pad_pages != 0 {
            self.bytes.resize(used * PAGE_SIZE, 0);
        }
        let mut encoder = Encoder::new();
        let mut nibbles = encoder.encode_nibbles(&targets);
        let padded = pages * 2 * PAGE_SIZE;
        nibbles.resize(padded, 0);
        for slot in &mut nibbles[targets.len()..] {
            *slot = encoder.encode_i12(0);
        }
        self.bytes.extend(pack_nibbles(&nibbles));
        debug_assert_eq!(self.bytes.len() % PAGE_SIZE, 0);
        let span = AdpcmSpan {
            start_page,
            end_page,
            nibbles: targets.len(),
        };
        self.spans.push(span);
        Ok(span)
    }

    #[must_use]
    pub fn finish(self) -> PackedPcm {
        PackedPcm {
            bytes: self.bytes,
            spans: self.spans,
        }
    }
}

/// Encode `targets` followed by silence (target 0) up to a whole number
/// of 256-byte pages, returning the packed bytes. This is the page
/// padding [`Packer`] applies after every sample.
#[must_use]
pub fn encode_pcm_i12_padded(targets: &[i16]) -> Vec<u8> {
    if targets.is_empty() {
        return vec![];
    }
    let mut encoder = Encoder::new();
    let mut nibbles = encoder.encode_nibbles(targets);
    let padded = pages_for_nibbles(nibbles.len()) * 2 * PAGE_SIZE;
    nibbles.resize(padded, 0);
    for slot in &mut nibbles[targets.len()..] {
        *slot = encoder.encode_i12(0);
    }
    pack_nibbles(&nibbles)
}
