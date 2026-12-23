// SPDX-License-Identifier: MPL-2.0
//! Mono PCM WAV input through a sign comparator.

extern crate alloc;

use alloc::{boxed::Box, vec};

/// Why a `.wav` recording is not a usable tape.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum WavError {
    NotWave,
    Truncated,
    /// Only integer PCM (format 1) is read.
    Encoding(u16),
    /// Only one channel is read.
    Channels(u16),
    /// Only 8 and 16 bits per sample are read.
    Depth(u16),
    /// Rates outside 8 kHz to 192 kHz are refused.
    Rate(u32),
    Empty,
    TooLong,
}

/// Comparator levels at a fixed sample rate, packed least-significant bit first.
pub struct ComparatorLevels {
    rate: u32,
    samples: u64,
    bits: Box<[u8]>,
}

impl ComparatorLevels {
    /// Samples per second.
    #[must_use]
    pub const fn rate(&self) -> u32 {
        self.rate
    }

    /// Length in samples.
    #[must_use]
    pub const fn len(&self) -> u64 {
        self.samples
    }

    #[must_use]
    pub const fn is_empty(&self) -> bool {
        self.samples == 0
    }

    /// Comparator level at `sample`. Past the end the input is silent.
    #[must_use]
    pub fn level(&self, sample: u64) -> bool {
        if sample >= self.samples {
            return false;
        }
        usize::try_from(sample >> 3)
            .ok()
            .and_then(|index| self.bits.get(index))
            .is_some_and(|&bits| bits & (1u8 << (sample & 7)) != 0)
    }

    /// Packed comparator levels. The unused high bits of the final byte are zero.
    #[must_use]
    pub fn packed(&self) -> &[u8] {
        &self.bits
    }

    /// Take ownership of the packed comparator levels.
    #[must_use]
    pub fn into_packed(self) -> Box<[u8]> {
        self.bits
    }
}

/// Read comparator levels from a mono 8- or 16-bit PCM WAV. A sample is high
/// when it is above zero (above 128 for unsigned 8-bit PCM).
///
/// # Errors
/// Returns a `WavError` for invalid headers, unsupported formats or rates,
/// or a recording with zero samples or more than `max_samples` samples.
pub fn comparator_levels(bytes: &[u8], max_samples: usize) -> Result<ComparatorLevels, WavError> {
    if bytes.len() < 12 || &bytes[..4] != b"RIFF" || &bytes[8..12] != b"WAVE" {
        return Err(WavError::NotWave);
    }
    let mut format = None;
    let mut data = None;
    let mut at = 12;
    while at + 8 <= bytes.len() {
        let size = usize::try_from(u32::from_le_bytes([
            bytes[at + 4],
            bytes[at + 5],
            bytes[at + 6],
            bytes[at + 7],
        ]))
        .unwrap_or(usize::MAX);
        let body = at + 8;
        // A recorder that never finished its file leaves the data chunk
        // longer than the file: use what is there.
        let end = body.saturating_add(size).min(bytes.len());
        match &bytes[at..at + 4] {
            b"fmt " => {
                if end - body < 16 || end - body != size {
                    return Err(WavError::Truncated);
                }
                format = Some(&bytes[body..end]);
            }
            b"data" if data.is_none() => data = Some(&bytes[body..end]),
            _ => {}
        }
        at = body.saturating_add(size).saturating_add(size & 1);
    }
    let (Some(format), Some(data)) = (format, data) else {
        return Err(WavError::Truncated);
    };
    let field = |at: usize| u16::from_le_bytes([format[at], format[at + 1]]);
    let rate = u32::from_le_bytes([format[4], format[5], format[6], format[7]]);
    match (field(0), field(2), field(14)) {
        (1, 1, 8 | 16) => {}
        (tag, _, _) if tag != 1 => return Err(WavError::Encoding(tag)),
        (_, channels, _) if channels != 1 => return Err(WavError::Channels(channels)),
        (_, _, depth) => return Err(WavError::Depth(depth)),
    }
    if !(8_000..=192_000).contains(&rate) {
        return Err(WavError::Rate(rate));
    }
    let wide = field(14) == 16;
    let samples = data.len() / if wide { 2 } else { 1 };
    if samples == 0 {
        return Err(WavError::Empty);
    }
    if samples > max_samples {
        return Err(WavError::TooLong);
    }
    let mut bits = vec![0u8; samples.div_ceil(8)];
    for index in 0..samples {
        let level = if wide {
            i16::from_le_bytes([data[2 * index], data[2 * index + 1]]) > 0
        } else {
            data[index] > 128
        };
        bits[index / 8] |= u8::from(level) << (index & 7);
    }
    Ok(ComparatorLevels {
        rate,
        samples: samples as u64,
        bits: bits.into_boxed_slice(),
    })
}

#[cfg(test)]
mod tests {
    use super::{WavError, comparator_levels};

    #[test]
    fn caller_limit_and_packing_use_samples() {
        let wav = b"RIFF\x2d\x00\x00\x00WAVE\
                    fmt \x10\x00\x00\x00\x01\x00\x01\x00\x40\x1f\x00\x00\
                    \x40\x1f\x00\x00\x01\x00\x08\x00\
                    data\x09\x00\x00\x00\x80\x81\x7f\x00\x00\x00\x00\xff\x81";
        assert!(matches!(comparator_levels(wav, 8), Err(WavError::TooLong)));
        let levels = comparator_levels(wav, 9).unwrap();
        assert_eq!((levels.rate(), levels.len()), (8_000, 9));
        assert_eq!(levels.packed(), [0x82, 0x01]);
        assert!(levels.level(8));
        assert!(!levels.level(9));
    }
}
