// SPDX-License-Identifier: MPL-2.0

use alloc::vec::Vec;

/// Channel order for the monitor controls and oscilloscope traces.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum GbApuChannel {
    Pulse1,
    Pulse2,
    Wave,
    Noise,
}

impl GbApuChannel {
    pub const ALL: [Self; 4] = [Self::Pulse1, Self::Pulse2, Self::Wave, Self::Noise];

    const fn bit(self) -> u8 {
        1 << (self as u8)
    }
}

/// Presentation-only channel selection. Solo overrides the mute mask while
/// one or more channels are soloed, and clearing solo restores prior mutes.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct GbApuMix {
    muted: u8,
    solo: u8,
}

impl GbApuMix {
    #[must_use]
    pub const fn muted(self, channel: GbApuChannel) -> bool {
        self.muted & channel.bit() != 0
    }

    #[must_use]
    pub const fn soloed(self, channel: GbApuChannel) -> bool {
        self.solo & channel.bit() != 0
    }

    #[must_use]
    pub const fn with_mute(mut self, channel: GbApuChannel, muted: bool) -> Self {
        self.muted = set_bit(self.muted, channel.bit(), muted);
        self
    }

    #[must_use]
    pub const fn with_solo(mut self, channel: GbApuChannel, soloed: bool) -> Self {
        self.solo = set_bit(self.solo, channel.bit(), soloed);
        self
    }

    #[must_use]
    pub const fn audible_mask(self) -> u8 {
        if self.solo == 0 {
            0x0f & !self.muted
        } else {
            self.solo
        }
    }
}

const fn set_bit(mask: u8, bit: u8, on: bool) -> u8 {
    if on { mask | bit } else { mask & !bit }
}

/// Live volume envelope settings and counter for a pulse or noise channel.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct GbApuEnvelope {
    pub initial_volume: u8,
    pub volume: u8,
    pub increasing: bool,
    pub pace: u8,
    pub remaining: u8,
    pub locked: bool,
}

/// Pulse 1 sweep settings, counter, and shadow period.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct GbApuSweep {
    pub enabled: bool,
    pub decreasing: bool,
    pub shift: u8,
    pub pace: u8,
    pub remaining: u8,
    pub shadow: u16,
}

/// Live generator state for one of the Game Boy's four audio channels.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct GbApuVoice {
    pub active: bool,
    pub dac_enabled: bool,
    pub digital: u8,
    pub length: u16,
    pub length_enabled: bool,
    /// Programmed tone period register (CH1–CH3) or NR43 (CH4).
    pub frequency_register: u16,
    /// Tone frequency for CH1–CH3, or the LFSR clock rate for CH4.
    pub frequency_millihz: u32,
    /// Equal-tempered semitone number (A4 = 69) for a pitched channel.
    pub note: Option<u8>,
    pub envelope: Option<GbApuEnvelope>,
}

/// Recent unmasked digital channel levels on the 48 kHz PCM grid.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct GbApuScope {
    pub first: u64,
    pub samples: Vec<[u8; 4]>,
}

/// APU state at the current debugger cut, with monitor controls and scope history.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct GbApuView {
    pub powered: bool,
    pub next_step: u8,
    pub voices: [GbApuVoice; 4],
    pub sweep: GbApuSweep,
    pub wave_ram: [u8; 16],
    pub wave_position: u8,
    pub wave_level: u8,
    pub mix: GbApuMix,
    /// `None` if capture is disabled. A newly enabled capture starts empty.
    pub scope: Option<GbApuScope>,
}
