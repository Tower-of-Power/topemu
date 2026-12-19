// SPDX-License-Identifier: MPL-2.0
//! YM2610 ADPCM-B (Delta-T) encoder and V-B ROM packer for Neo Geo cartridges.
//!
//! Clean-room encoder matching the decoder modelled in
//! `crates/top-opnb/src/adpcm_b.rs` (OPNB spec sections 8.3 and 8.4):
//!
//! - Initial state on start or repeat rewind: `accum = 0` (16-bit signed),
//!   `step = 127` (`STEP_MIN = 127`, `STEP_MAX = 24_576`).
//! - `STEP_SCALE[8] = [57, 57, 57, 57, 77, 102, 128, 153]` in 64ths.
//! - One nibble `n` (`0..=15`, high nibble first in each byte) decodes as:
//!   `delta = (2 * (n & 7) + 1) * step / 8`,
//!   `accum = (accum + delta).clamp(-32_768, 32_767)` when bit 3 is clear
//!   (else subtract `delta`),
//!   `step = (step * STEP_SCALE[n & 7] / 64).clamp(127, 24_576)`.
//!
//! Unlike ADPCM-A, ADPCM-B is variable-rate via the 16-bit `Delta-N` register
//! (`$19`/`$1A`), so samples are encoded directly at their native `Sample::rate`
//! without resampling and packed onto 256-byte blocks in the 16 MiB V-B bus.
//! Because hardware drops the low nibble of the final byte of `end_page`
//! (`crates/top-opnb/src/adpcm_b.rs:184`), the packer reserves at least one
//! trailing silence nibble when computing the block count and pads the tail of
//! the last block with encoded silence (target 0).

use std::vec::Vec;

use crate::Sample;

/// V-B block size in bytes (256 bytes, 512 nibbles per block).
pub const PAGE_SIZE: usize = 256;

/// Maximum addressable V-B ROM size on the 24-bit bus (16 MiB).
pub const MAX_BYTES: usize = 16 * 1024 * 1024;

/// Maximum addressable 256-byte V-B blocks (`0..=65535`).
pub const MAX_PAGES: usize = MAX_BYTES / PAGE_SIZE;

/// Minimum ADPCM-B step size (OPNB section 8.3).
pub const STEP_MIN: i32 = 127;

/// Maximum ADPCM-B step size (OPNB section 8.3).
pub const STEP_MAX: i32 = 24_576;

/// Step scale factors by nibble magnitude, in 64ths (OPNB section 8.3).
pub const STEP_SCALE: [i32; 8] = [57, 57, 57, 57, 77, 102, 128, 153];

/// Errors returned while encoding or packing ADPCM-B samples.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Error {
    /// The sample has no input samples.
    EmptySample,
    /// The sample rate is zero.
    InvalidSampleRate,
    /// The packed V-B ROM would exceed the 16 MiB 24-bit address space.
    RomFull,
}

impl core::fmt::Display for Error {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.write_str(match self {
            Self::EmptySample => "empty ADPCM-B sample",
            Self::InvalidSampleRate => "invalid ADPCM-B sample rate",
            Self::RomFull => "ADPCM-B V-B ROM full",
        })
    }
}

impl std::error::Error for Error {}

/// One packed sample's span inside V-B ROM.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct AdpcmBSpan {
    /// First 256-byte block of the sample (`$12`/`$13`).
    pub start_page: u16,
    /// Inclusive last 256-byte block of the sample (`$14`/`$15`).
    pub end_page: u16,
    /// Native sample rate in Hz (used to compute `Delta-N`).
    pub rate: u32,
    /// Whether hardware repeat (bit 4 of `$10`) should be set.
    pub repeat: bool,
    /// Encoded sample count excluding silence tail padding.
    pub nibbles: usize,
}

/// Packed V-B ROM image and per-sample spans.
#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct PackedVb {
    /// V-B ROM bytes, a whole number of 256-byte blocks.
    pub bytes: Vec<u8>,
    /// Span of each packed sample, in packing order.
    pub spans: Vec<AdpcmBSpan>,
}

/// Decode one ADPCM-B nibble exactly as the hardware does, returning the next
/// `(accum, step)`.
#[must_use]
pub fn decode_nibble(accum: i16, step: i32, nibble: u8) -> (i16, i32) {
    let step = step.clamp(STEP_MIN, STEP_MAX);
    let magnitude = usize::from(nibble & 7);
    let change = (2 * i32::from(nibble & 7) + 1) * step / 8;
    let raw = i32::from(accum) + if nibble & 8 == 0 { change } else { -change };
    let next_accum = i16::try_from(raw.clamp(-32_768, 32_767)).unwrap_or(0);
    let next_step = (step * STEP_SCALE[magnitude] / 64).clamp(STEP_MIN, STEP_MAX);
    (next_accum, next_step)
}

/// Decode packed ADPCM-B bytes (high nibble first) into 16-bit signed samples,
/// starting from accumulator 0 and step 127.
#[must_use]
pub fn decode(bytes: &[u8]) -> Vec<i16> {
    let mut out = Vec::with_capacity(bytes.len() * 2);
    let (mut accum, mut step) = (0i16, STEP_MIN);
    for &byte in bytes {
        for nibble in [byte >> 4, byte & 15] {
            (accum, step) = decode_nibble(accum, step, nibble);
            out.push(accum);
        }
    }
    out
}

/// Stateful greedy ADPCM-B encoder picking the nibble whose decoded
/// accumulator is closest to each 16-bit target (ties go to the lowest nibble).
#[derive(Clone, Copy, Debug)]
pub struct Encoder {
    accum: i16,
    step: i32,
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
            accum: 0,
            step: STEP_MIN,
        }
    }

    #[must_use]
    pub const fn accum(&self) -> i16 {
        self.accum
    }

    #[must_use]
    pub const fn step(&self) -> i32 {
        self.step
    }

    /// Encode one signed 16-bit target sample, returning the chosen nibble.
    pub fn encode_i16(&mut self, target: i16) -> u8 {
        let (mut best_accum, mut best_step) = decode_nibble(self.accum, self.step, 0);
        let mut best_err = (i32::from(best_accum) - i32::from(target)).abs();
        let mut best_nibble = 0u8;
        for nibble in 1..16u8 {
            let (cand_accum, cand_step) = decode_nibble(self.accum, self.step, nibble);
            let error = (i32::from(cand_accum) - i32::from(target)).abs();
            if error < best_err {
                best_err = error;
                best_nibble = nibble;
                best_accum = cand_accum;
                best_step = cand_step;
            }
        }
        self.accum = best_accum;
        self.step = best_step;
        best_nibble
    }

    /// Encode signed 16-bit targets into nibble values without byte packing.
    pub fn encode_nibbles(&mut self, targets: &[i16]) -> Vec<u8> {
        targets
            .iter()
            .map(|&target| self.encode_i16(target))
            .collect()
    }
}

/// Convert an unsigned 8-bit sample (`0..=255`, midpoint 128) to signed 16-bit.
#[must_use]
pub fn u8_to_i16(value: u8) -> i16 {
    (i16::from(value) - 128) * 256
}

/// Compute the 256-byte block count needed to hold `nibbles` playable nibbles,
/// reserving at least one trailing slot for the hardware's dropped final low
/// nibble (`crates/top-opnb/src/adpcm_b.rs:184`).
#[must_use]
pub const fn pages_for_nibbles(nibbles: usize) -> usize {
    (nibbles + 1).div_ceil(2 * PAGE_SIZE)
}

/// Incremental 16 MiB V-B ROM packer. Samples are appended on 256-byte block
/// boundaries without resampling.
#[derive(Clone, Debug, Default)]
pub struct Packer {
    bytes: Vec<u8>,
    spans: Vec<AdpcmBSpan>,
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
    pub fn spans(&self) -> &[AdpcmBSpan] {
        &self.spans
    }

    /// Append one tracker sample at its native rate, padding the tail of its
    /// final 256-byte block with encoded silence (target 0).
    ///
    /// # Errors
    /// Returns [`Error::EmptySample`], [`Error::InvalidSampleRate`], or
    /// [`Error::RomFull`] leaving the packer unchanged.
    pub fn pack(&mut self, sample: &Sample) -> Result<AdpcmBSpan, Error> {
        if sample.pcm.is_empty() {
            return Err(Error::EmptySample);
        }
        if sample.rate == 0 {
            return Err(Error::InvalidSampleRate);
        }
        let targets: Vec<i16> = sample.pcm.iter().map(|&b| u8_to_i16(b)).collect();
        self.pack_i16(&targets, sample.rate, sample.loop_bounds.is_some())
    }

    /// Append already-signed 16-bit targets at `rate` Hz.
    ///
    /// # Errors
    /// Returns [`Error::EmptySample`], [`Error::InvalidSampleRate`], or
    /// [`Error::RomFull`].
    pub fn pack_i16(
        &mut self,
        targets: &[i16],
        rate: u32,
        repeat: bool,
    ) -> Result<AdpcmBSpan, Error> {
        if targets.is_empty() {
            return Err(Error::EmptySample);
        }
        if rate == 0 {
            return Err(Error::InvalidSampleRate);
        }
        let pages = pages_for_nibbles(targets.len());
        let used = self.bytes.len() / PAGE_SIZE;
        if used
            .checked_add(pages)
            .is_none_or(|total| total > MAX_PAGES)
        {
            return Err(Error::RomFull);
        }
        let Ok(start_page) = u16::try_from(used) else {
            return Err(Error::RomFull);
        };
        let Ok(end_page) = u16::try_from(used + pages - 1) else {
            return Err(Error::RomFull);
        };
        let mut encoder = Encoder::new();
        let mut nibbles = encoder.encode_nibbles(targets);
        let padded = pages * 2 * PAGE_SIZE;
        nibbles.resize(padded, 0);
        for slot in &mut nibbles[targets.len()..] {
            *slot = encoder.encode_i16(0);
        }
        self.bytes.extend(crate::adpcm_a::pack_nibbles(&nibbles));
        debug_assert_eq!(self.bytes.len() % PAGE_SIZE, 0);
        let span = AdpcmBSpan {
            start_page,
            end_page,
            rate,
            repeat,
            nibbles: targets.len(),
        };
        self.spans.push(span);
        Ok(span)
    }

    /// Consume the packer and return the V-B ROM image and spans.
    #[must_use]
    pub fn finish(self) -> PackedVb {
        PackedVb {
            bytes: self.bytes,
            spans: self.spans,
        }
    }
}
