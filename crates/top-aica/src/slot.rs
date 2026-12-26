// SPDX-License-Identifier: MPL-2.0
//! Slot registers.
//!
//! Each of the 64 slots has 18 registers, four bytes apart, from offset
//! `00` to `44` of its `80`-byte block. Official \[5] §8.4.5 except for
//! bits 6 and 5 of `28`. Neither \[1] nor \[5] lists those bits. For
//! filter pass-through \[5] specifies resonance 4 and levels `1FF8`.
//! The driver \[3] sets bit 5 with resonance 4 to disable the filter.
//! The bit 6 label follows \[6] (single-source, U-5253), which bypasses
//! total level, amplitude envelope and amplitude modulation together.
//!
//! | Offset | Bits | Field |
//! |---|---|---|
//! | `00` | 15 | Key-on execute (write only, quirk 1) |
//! | `00` | 14 | Key-on bit |
//! | `00` | 10 | Noise instead of sample |
//! | `00` | 9 | Loop |
//! | `00` | 8..7 | Sample format: 0 PCM 16, 1 PCM 8, 2 ADPCM, 3 ADPCM long stream |
//! | `00` | 6..0 | Sample address, bits 22..16 |
//! | `04` | 15..0 | Sample address, bits 15..0 |
//! | `08` | 15..0 | Loop start |
//! | `0C` | 15..0 | Loop end |
//! | `10` | 15..11, 10..6, 4..0 | Decay 2 rate, decay 1 rate, attack rate |
//! | `14` | 14, 13..10, 9..5, 4..0 | Loop start link, key rate scaling, decay level, release rate |
//! | `18` | 14..11, 9..0 | Octave (signed), frequency number |
//! | `1C` | 15, 14..10, 9..8, 7..5, 4..3, 2..0 | Oscillator reset, frequency, pitch wave, pitch depth, amplitude wave, amplitude depth |
//! | `20` | 7..4, 3..0 | DSP input level, DSP input select |
//! | `24` | 11..8, 4..0 | Direct send level, direct pan |
//! | `28` | 15..8, 6, 5, 4..0 | Total level, attenuation bypass, filter bypass, resonance |
//! | `2C..=3C` | 12..0 | Filter levels 0 to 4 |
//! | `40` | 12..8, 4..0 | Filter attack rate, filter decay 1 rate |
//! | `44` | 12..8, 4..0 | Filter decay 2 rate, filter release rate |
//!
//! The playback step is `2^octave * (1 + frequency / 1024)` samples per output
//! sample. The ten-bit fraction is official \[5] §8.4.5 (FNS). Bit 10 of
//! `18` has no documented meaning. [`SlotRegs::raw`] keeps it.
//!
//! References are those of the crate header.

use top_state::pod_struct;

/// Number of slots.
pub const SLOTS: usize = 64;
/// Bytes of register space per slot.
pub const SLOT_STRIDE: u32 = 0x80;
/// Registers per slot.
pub const SLOT_WORDS: usize = 18;

/// Sample format of a slot.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum SampleFormat {
    /// 16-bit PCM.
    Pcm16,
    /// 8-bit PCM.
    Pcm8,
    /// 4-bit ADPCM.
    Adpcm,
    /// 4-bit ADPCM, long stream mode.
    AdpcmStream,
}

/// The 18 registers of one slot, as written.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct SlotRegs {
    /// Raw register words, index = offset / 4.
    pub raw: [u16; SLOT_WORDS],
}

pod_struct!(SlotRegs {
    1 => raw: [u16; SLOT_WORDS],
});

/// Extracts `count` bits of `word` starting at bit `low`.
const fn field(word: u16, low: u32, count: u32) -> u16 {
    (word >> low) & ((1 << count) - 1)
}

impl SlotRegs {
    /// All registers clear.
    #[must_use]
    pub const fn cleared() -> Self {
        Self {
            raw: [0; SLOT_WORDS],
        }
    }

    /// The register index for an offset inside a slot block, if the offset
    /// selects a register.
    #[must_use]
    pub const fn index(offset: u32) -> Option<usize> {
        let index = (offset % SLOT_STRIDE) / 4;
        if index < 18 {
            // Below 18, so the conversion cannot lose bits.
            Some(index as usize)
        } else {
            None
        }
    }

    /// Key-on bit.
    #[must_use]
    pub const fn key_on(&self) -> bool {
        field(self.raw[0], 14, 1) != 0
    }

    /// Noise instead of sample data.
    #[must_use]
    pub const fn noise(&self) -> bool {
        field(self.raw[0], 10, 1) != 0
    }

    /// Loop enabled.
    #[must_use]
    pub const fn looped(&self) -> bool {
        field(self.raw[0], 9, 1) != 0
    }

    /// Sample format.
    #[must_use]
    pub const fn format(&self) -> SampleFormat {
        match field(self.raw[0], 7, 2) {
            0 => SampleFormat::Pcm16,
            1 => SampleFormat::Pcm8,
            2 => SampleFormat::Adpcm,
            _ => SampleFormat::AdpcmStream,
        }
    }

    /// Sample address in bytes.
    #[must_use]
    pub fn sample_address(&self) -> u32 {
        (u32::from(field(self.raw[0], 0, 7)) << 16) | u32::from(self.raw[1])
    }

    /// Loop start in samples.
    #[must_use]
    pub const fn loop_start(&self) -> u16 {
        self.raw[2]
    }

    /// Loop end in samples.
    #[must_use]
    pub const fn loop_end(&self) -> u16 {
        self.raw[3]
    }

    /// Attack rate.
    #[must_use]
    pub const fn attack_rate(&self) -> u16 {
        field(self.raw[4], 0, 5)
    }

    /// Decay 1 rate.
    #[must_use]
    pub const fn decay1_rate(&self) -> u16 {
        field(self.raw[4], 6, 5)
    }

    /// Decay 2 rate.
    #[must_use]
    pub const fn decay2_rate(&self) -> u16 {
        field(self.raw[4], 11, 5)
    }

    /// Release rate.
    #[must_use]
    pub const fn release_rate(&self) -> u16 {
        field(self.raw[5], 0, 5)
    }

    /// Decay level.
    #[must_use]
    pub const fn decay_level(&self) -> u16 {
        field(self.raw[5], 5, 5)
    }

    /// Key rate scaling.
    #[must_use]
    pub const fn key_rate_scaling(&self) -> u16 {
        field(self.raw[5], 10, 4)
    }

    /// Loop start link: the envelope moves to decay 1 at the loop start.
    #[must_use]
    pub const fn loop_start_link(&self) -> bool {
        field(self.raw[5], 14, 1) != 0
    }

    /// Octave, as the raw four-bit two's complement field.
    #[must_use]
    pub const fn octave(&self) -> u16 {
        field(self.raw[6], 11, 4)
    }

    /// Frequency number: the ten-bit fraction of the playback step.
    #[must_use]
    pub const fn frequency_number(&self) -> u16 {
        field(self.raw[6], 0, 10)
    }

    /// Holds the low-frequency oscillator at its start.
    #[must_use]
    pub const fn lfo_reset(&self) -> bool {
        field(self.raw[7], 15, 1) != 0
    }

    /// Rate of the low-frequency oscillator.
    #[must_use]
    pub const fn lfo_rate(&self) -> u16 {
        field(self.raw[7], 10, 5)
    }

    /// Wave that bends the pitch.
    #[must_use]
    pub const fn lfo_pitch_wave(&self) -> u16 {
        field(self.raw[7], 8, 2)
    }

    /// Depth of the pitch wave.
    #[must_use]
    pub const fn lfo_pitch_depth(&self) -> u16 {
        field(self.raw[7], 5, 3)
    }

    /// Wave that attenuates the slot.
    #[must_use]
    pub const fn lfo_amplitude_wave(&self) -> u16 {
        field(self.raw[7], 3, 2)
    }

    /// Depth of the attenuation wave.
    #[must_use]
    pub const fn lfo_amplitude_depth(&self) -> u16 {
        field(self.raw[7], 0, 3)
    }

    /// DSP input select (which of the 16 mix inputs).
    #[must_use]
    pub const fn dsp_input(&self) -> u16 {
        field(self.raw[8], 0, 4)
    }

    /// DSP input level.
    #[must_use]
    pub const fn dsp_level(&self) -> u16 {
        field(self.raw[8], 4, 4)
    }

    /// Direct pan.
    #[must_use]
    pub const fn pan(&self) -> u16 {
        field(self.raw[9], 0, 5)
    }

    /// Direct send level.
    #[must_use]
    pub const fn send_level(&self) -> u16 {
        field(self.raw[9], 8, 4)
    }

    /// Total level (attenuation).
    #[must_use]
    pub const fn total_level(&self) -> u16 {
        field(self.raw[10], 8, 8)
    }

    /// Filter resonance.
    #[must_use]
    pub const fn resonance(&self) -> u16 {
        field(self.raw[10], 0, 5)
    }

    /// Filter bypass.
    #[must_use]
    pub const fn filter_off(&self) -> bool {
        field(self.raw[10], 5, 1) != 0
    }

    /// Attenuation bypass: ignores total level, amplitude envelope and
    /// amplitude LFO while leaving sends and pan active (single-source \[6]).
    #[must_use]
    pub const fn attenuation_off(&self) -> bool {
        field(self.raw[10], 6, 1) != 0
    }

    /// Filter level `n`, 0 to 4.
    #[must_use]
    pub const fn filter_level(&self, n: usize) -> u16 {
        field(self.raw[11 + n % 5], 0, 13)
    }

    /// Filter rates: attack, decay 1, decay 2, release.
    #[must_use]
    pub const fn filter_rates(&self) -> [u16; 4] {
        [
            field(self.raw[16], 8, 5),
            field(self.raw[16], 0, 5),
            field(self.raw[17], 8, 5),
            field(self.raw[17], 0, 5),
        ]
    }
}
