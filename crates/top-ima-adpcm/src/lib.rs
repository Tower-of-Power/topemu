// SPDX-License-Identifier: MPL-2.0
//! # IMA ADPCM audio (4 bits per sample)
//!
//! ## Used in
//!
//! No machine yet. The first user planned is the Zeebo, whose games ship sound effects in
//! this format. The crate has no knowledge of any machine.
//!
//! ## Overview
//!
//! Each 16-bit sample is stored as a 4-bit code: a sign and a 3-bit multiple of the current
//! step size. The decoder holds the last output sample and an index into a table of 89 step
//! sizes, which every code moves up or down. The format is also called DVI ADPCM. Official
//! \[1] §6, \[2] "DVI ADPCM Wave Type".
//!
//! [`Decoder`] is the algorithm alone. [`decode_block`] adds the framing of WAVE files,
//! where every block restarts the decoder from its header.
//!
//! ## Format map (WAVE type `0x0011`)
//!
//! A block holds one header word per channel, then data words that take turns between the
//! channels. A word is 4 bytes. Official \[2].
//!
//! | Header byte | Content |
//! |---|---|
//! | 0–1 | first sample of the block, little-endian |
//! | 2 | step index, 0–88 |
//! | 3 | reserved |
//!
//! A data word holds 8 codes of one channel, in byte order, low nibble first. The header's
//! sample is itself the first output, so a block of `n` bytes with `c` channels holds
//! `(n - 4c) * 2 / c + 1` samples per channel.
//!
//! ## Behaviour and quirks
//!
//! 1. **Difference.** The sum of `step` (bit 2), `step >> 1` (bit 1), `step >> 2` (bit 0)
//!    and always `step >> 3`, each truncated on its own. Multiplying first gives other
//!    results. Bit 3 negates the sum. Official \[1] §6.2.
//! 2. **Limits.** The sample saturates to 16 bits and the index to 0–88. Official \[1] §6.2.
//! 3. **Order.** The step size used for a code is the one before the code moves the index.
//!    Official \[1] §6.2.
//! 4. **Reserved header byte.** Ignored. \[2] reserves it "for future use".
//! 5. **Bad index.** A header index above 88 has no meaning in \[2]. The block is refused
//!    (project contract).
//!
//! ## Known unknowns
//!
//! - The 3-bit variant of \[2] is not implemented.
//! - Other containers order nibbles and channels differently. A caller with one of those
//!   uses [`Decoder`] directly.
//!
//! ## References
//!
//! - \[1] Interactive Multimedia Association, *Recommended Practices for Enhancing Digital
//!   Audio Compatibility in Multimedia Systems*, revision 3.00, 21 October 1992: §6.
//! - \[2] Microsoft, *Multimedia Data Standards Update*, 15 April 1994: "DVI ADPCM Wave
//!   Type", pages 30 to 33.

#![no_std]
#![forbid(unsafe_code)]

use top_state::Pod;

/// Change of the step index for the three magnitude bits of a code.
const INDEX_CHANGE: [i8; 8] = [-1, -1, -1, -1, 2, 4, 6, 8];

/// Step sizes by index.
const STEPS: [u16; 89] = [
    7, 8, 9, 10, 11, 12, 13, 14, 16, 17, 19, 21, 23, 25, 28, 31, 34, 37, 41, 45, 50, 55, 60, 66,
    73, 80, 88, 97, 107, 118, 130, 143, 157, 173, 190, 209, 230, 253, 279, 307, 337, 371, 408, 449,
    494, 544, 598, 658, 724, 796, 876, 963, 1060, 1166, 1282, 1411, 1552, 1707, 1878, 2066, 2272,
    2499, 2749, 3024, 3327, 3660, 4026, 4428, 4871, 5358, 5894, 6484, 7132, 7845, 8630, 9493,
    10442, 11487, 12635, 13899, 15289, 16818, 18500, 20350, 22385, 24623, 27086, 29794, 32767,
];

/// Largest step index.
pub const MAX_INDEX: u8 = 88;
/// Bytes of a header or data word.
const WORD: usize = 4;
/// Codes in a data word.
const CODES: usize = 8;

/// The state of one channel.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Pod)]
pub struct Decoder {
    #[id(1)]
    sample: i16,
    #[id(2)]
    index: u8,
}

impl Decoder {
    /// A decoder that continues from `sample` with step `index`; `None` for an index above
    /// [`MAX_INDEX`]. The default value is the initial state of \[1]: both zero.
    #[must_use]
    pub const fn new(sample: i16, index: u8) -> Option<Self> {
        if index > MAX_INDEX {
            return None;
        }
        Some(Self { sample, index })
    }

    /// The last output sample.
    #[must_use]
    pub const fn sample(&self) -> i16 {
        self.sample
    }

    /// The current step index.
    #[must_use]
    pub const fn index(&self) -> u8 {
        self.index
    }

    /// Decode the low four bits of `code` into the next sample.
    pub fn decode(&mut self, code: u8) -> i16 {
        // A restored state can hold any index, so it is limited before use.
        let index = self.index.min(MAX_INDEX);
        let step = i32::from(STEPS[usize::from(index)]);
        let mut difference = step >> 3;
        for (bit, shift) in [(4, 0), (2, 1), (1, 2)] {
            if code & bit != 0 {
                difference += step >> shift;
            }
        }
        if code & 8 != 0 {
            difference = -difference;
        }
        let sum = i32::from(self.sample) + difference;
        self.sample = i16::try_from(sum).unwrap_or(if sum < 0 { i16::MIN } else { i16::MAX });
        self.index = index
            .saturating_add_signed(INDEX_CHANGE[usize::from(code & 7)])
            .min(MAX_INDEX);
        self.sample
    }
}

/// Why a block was refused.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BlockError {
    /// No channel, or a length that is not whole header and data words for every channel.
    Size,
    /// A header holds a step index above [`MAX_INDEX`].
    Index,
    /// The output is shorter than the block's samples.
    Output,
}

/// Samples per channel in a block of `bytes` bytes, or `None` when the size is not valid.
#[must_use]
pub const fn samples_per_channel(bytes: usize, channels: usize) -> Option<usize> {
    let Some(row) = WORD.checked_mul(channels) else {
        return None;
    };
    if row == 0 || bytes < row || bytes % row != 0 {
        return None;
    }
    Some((bytes / row - 1) * CODES + 1)
}

/// Decode one WAVE block into interleaved samples and return the samples per channel.
///
/// # Errors
///
/// See [`BlockError`]. After an error the content of `output` is not specified.
pub fn decode_block(
    block: &[u8],
    channels: usize,
    output: &mut [i16],
) -> Result<usize, BlockError> {
    let samples = samples_per_channel(block.len(), channels).ok_or(BlockError::Size)?;
    if output.len() / channels < samples {
        return Err(BlockError::Output);
    }
    let row = WORD * channels;
    let (headers, data) = block.split_at(row);
    for (channel, header) in headers.chunks_exact(WORD).enumerate() {
        let first = i16::from_le_bytes([header[0], header[1]]);
        let mut decoder = Decoder::new(first, header[2]).ok_or(BlockError::Index)?;
        let mut slots = output[channel..].iter_mut().step_by(channels);
        let words = data.chunks_exact(row).map(|r| &r[channel * WORD..][..WORD]);
        let codes = words.flatten().flat_map(|byte| [byte & 15, byte >> 4]);
        if let Some(slot) = slots.next() {
            *slot = first;
        }
        for (slot, code) in slots.zip(codes) {
            *slot = decoder.decode(code);
        }
    }
    Ok(samples)
}

#[cfg(test)]
mod tests;
