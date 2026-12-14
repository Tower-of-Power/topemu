// SPDX-License-Identifier: MPL-2.0
//! Streaming headerless `RawAudio` PCM generator per `crates/top-content/src/mmi/mod.rs` notes 9-11.
//!
//! Format: signed 16-bit little-endian interleaved L then R (`[l_lo, l_hi, r_lo, r_hi]`)
//! at 44,100 stereo pairs/s.
//!
//! For `B` video lead-in pictures, the first active analog pair (ABA 0, pair 0)
//! sits at pair index:
//!
//! ```text
//! skip = floor(B * 44100 * 1001 / 30000)
//! ```

use std::io::{self, Write};

/// Stereo pairs per CD/LD sector (`588` at 44,100 Hz / 75 sectors/s).
pub const PAIRS_PER_SECTOR: u64 = 588;

/// Bytes per stereo s16le pair (`4`).
pub const BYTES_PER_PAIR: u64 = 4;

/// Bytes per 588-pair audio sector (`2,352`).
pub const BYTES_PER_AUDIO_SECTOR: usize = 2_352;

/// Deterministic sample pattern for synthetic stereo 44.1 kHz audio.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AudioPattern {
    /// Independent deterministic L and R ramps encoding sector and pair index.
    StereoRamp {
        /// Initial left value at `(ABA 0, pair 0)`.
        left_seed: i16,
        /// Initial right value at `(ABA 0, pair 0)`.
        right_seed: i16,
        /// Per-pair increment on the left channel.
        left_step: i16,
        /// Per-pair decrement on the right channel.
        right_step: i16,
    },
    /// Pure integer square-wave tone at independent L/R frequencies (Hz).
    SquareTone {
        /// Left channel frequency in Hz (0 = silent).
        left_hz: u32,
        /// Right channel frequency in Hz (0 = silent).
        right_hz: u32,
        /// Peak sample magnitude.
        amplitude: i16,
    },
    /// Constant L/R sample pair (useful for gain/attenuation rounding tests).
    Constant {
        /// Left channel level.
        left: i16,
        /// Right channel level.
        right: i16,
    },
    /// All-zero silence (fast chunked streaming for full-length tests).
    Silent,
}

impl AudioPattern {
    /// Default distinct analog stereo ramp.
    #[must_use]
    pub const fn default_analog_ramp() -> Self {
        Self::StereoRamp {
            left_seed: 1_000,
            right_seed: -1_000,
            left_step: 13,
            right_step: 19,
        }
    }

    /// Default distinct digital CD-DA stereo ramp (clearly distinguishable from analog).
    #[must_use]
    pub const fn default_digital_ramp() -> Self {
        Self::StereoRamp {
            left_seed: -8_000,
            right_seed: 8_000,
            left_step: 23,
            right_step: 11,
        }
    }

    /// Evaluates one deterministic stereo pair `(left, right)` at zero-based
    /// `pair_index` within the active stream (or track).
    #[must_use]
    #[allow(clippy::cast_possible_truncation)]
    pub const fn sample_at(self, pair_index: u64) -> (i16, i16) {
        match self {
            Self::StereoRamp {
                left_seed,
                right_seed,
                left_step,
                right_step,
            } => {
                let sector = (pair_index / PAIRS_PER_SECTOR) as i16;
                let pair_in_sector = (pair_index % PAIRS_PER_SECTOR) as i16;
                let left = left_seed
                    .wrapping_add(pair_in_sector.wrapping_mul(left_step))
                    .wrapping_add(sector.wrapping_mul(37));
                let right = right_seed
                    .wrapping_sub(pair_in_sector.wrapping_mul(right_step))
                    .wrapping_sub(sector.wrapping_mul(53));
                (left, right)
            }
            Self::SquareTone {
                left_hz,
                right_hz,
                amplitude,
            } => {
                let l = square_sample(pair_index, left_hz, amplitude);
                let r = square_sample(pair_index, right_hz, amplitude);
                (l, r)
            }
            Self::Constant { left, right } => (left, right),
            Self::Silent => (0, 0),
        }
    }
}

const fn square_sample(pair_index: u64, hz: u32, amplitude: i16) -> i16 {
    if hz == 0 {
        return 0;
    }
    let half_cycles = (pair_index as u128 * 2 * hz as u128) / 44_100;
    if half_cycles % 2 == 0 {
        amplitude
    } else {
        amplitude.wrapping_neg()
    }
}

/// Computes the exact number of skipped lead-in stereo pairs for `B` video
/// lead-in pictures: `floor(B * 44100 * 1001 / 30000)`.
///
/// For `B = 3`, returns `4_414` (`crates/top-content/src/mmi/mod.rs` notes 9-11).
#[must_use]
#[allow(clippy::cast_possible_truncation)]
pub const fn lead_in_skip_pairs(lead_in_pictures: u32) -> u64 {
    ((lead_in_pictures as u128 * 44_100 * 1_001) / 30_000) as u64
}

/// Computes the lead-in marker sample at `lead_in_index < skip_pairs`.
///
/// Uses a recognizable non-zero pattern (unless `pattern == Silent`) so tests
/// can confirm lead-in samples are skipped at ABA 0 yet remain part of the raw
/// stream digest.
#[must_use]
#[allow(clippy::cast_possible_truncation)]
pub const fn lead_in_sample_at(lead_in_index: u64, pattern: AudioPattern) -> (i16, i16) {
    if matches!(pattern, AudioPattern::Silent) {
        return (0, 0);
    }
    let off = (lead_in_index % 1_024) as i16;
    (-28_000i16 + off, 28_000i16 - off)
}

/// Streams a complete `RawAudio` PCM member (`skip_pairs` lead-in pairs
/// followed by `active_pairs` active pairs plus optional `trailing_extra_bytes`
/// for misalignment negative tests) using a fixed 64 KiB buffer.
///
/// # Errors
///
/// Returns any underlying I/O error.
#[allow(clippy::missing_panics_doc)]
pub fn stream_raw_audio<W: Write + ?Sized>(
    w: &mut W,
    skip_pairs: u64,
    active_pairs: u64,
    pattern: AudioPattern,
    trailing_extra_bytes: usize,
) -> io::Result<()> {
    const CHUNK_PAIRS: usize = 16_384;
    let mut chunk = vec![0u8; CHUNK_PAIRS * 4];

    if matches!(pattern, AudioPattern::Silent) {
        let mut remaining = skip_pairs + active_pairs;
        while remaining > 0 {
            let take = usize::try_from(remaining.min(CHUNK_PAIRS as u64)).expect("<= CHUNK_PAIRS");
            w.write_all(&chunk[..take * 4])?;
            remaining -= take as u64;
        }
    } else {
        // Stream lead-in pairs.
        let mut written: u64 = 0;
        while written < skip_pairs {
            let take = usize::try_from((skip_pairs - written).min(CHUNK_PAIRS as u64))
                .expect("<= CHUNK_PAIRS");
            for i in 0..take {
                let (l, r) = lead_in_sample_at(written + i as u64, pattern);
                let base = i * 4;
                chunk[base..base + 2].copy_from_slice(&l.to_le_bytes());
                chunk[base + 2..base + 4].copy_from_slice(&r.to_le_bytes());
            }
            w.write_all(&chunk[..take * 4])?;
            written += take as u64;
        }

        // Stream active pairs starting at (ABA 0, pair 0).
        let mut written_active: u64 = 0;
        while written_active < active_pairs {
            let take = usize::try_from((active_pairs - written_active).min(CHUNK_PAIRS as u64))
                .expect("<= CHUNK_PAIRS");
            for i in 0..take {
                let (l, r) = pattern.sample_at(written_active + i as u64);
                let base = i * 4;
                chunk[base..base + 2].copy_from_slice(&l.to_le_bytes());
                chunk[base + 2..base + 4].copy_from_slice(&r.to_le_bytes());
            }
            w.write_all(&chunk[..take * 4])?;
            written_active += take as u64;
        }
    }

    if trailing_extra_bytes > 0 {
        let junk = vec![0x5Au8; trailing_extra_bytes];
        w.write_all(&junk)?;
    }

    Ok(())
}
