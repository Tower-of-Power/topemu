// SPDX-License-Identifier: MPL-2.0
//! POKEY inspector data and presentation mix, shared by every machine with
//! the chip.

/// What a channel's waveform follows.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum PokeyDistortion {
    #[default]
    PureTone,
    GatedTone,
    Long {
        gated: bool,
    },
    Poly4 {
        gated: bool,
    },
}

/// The clock that advances a channel's divider.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum PokeyClock {
    #[default]
    Input,
    Div28,
    Div114,
    Linked,
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct PokeyChannelView {
    pub audf: u8,
    pub audc: u8,
    pub distortion: PokeyDistortion,
    pub volume_only: bool,
    pub volume: u8,
    pub clock: PokeyClock,
    pub low_of_pair: bool,
    /// Input clocks between pulses.
    pub period: Option<u32>,
    /// The pitch of a pure tone.
    pub pitch_millihz: Option<u64>,
    pub counter: u8,
    /// The gated DAC code.
    pub level: u8,
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct PokeyPotView {
    pub latch: u8,
    pub tracking: bool,
    pub above_threshold: bool,
}

/// Host playback selection. It never reaches the chip or the recorded output.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct PokeyMix {
    pub muted: [bool; 4],
    pub solo: [bool; 4],
}

impl PokeyMix {
    /// The channels heard. Solo overrides mute.
    #[must_use]
    pub fn audible(self) -> [bool; 4] {
        if self.solo == [false; 4] {
            self.muted.map(|muted| !muted)
        } else {
            self.solo
        }
    }
}

#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct PokeyView {
    /// The chip's input clock.
    pub clock_hz: u32,
    pub channels: [PokeyChannelView; 4],
    pub audctl: u8,
    pub skctl: u8,
    pub irqen: u8,
    pub irqst: u8,
    pub skstat: u8,
    pub kbcode: u8,
    /// The next keyboard scan code.
    pub scan: u8,
    pub allpot: u8,
    pub pots: [PokeyPotView; 8],
    pub mix: PokeyMix,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn solo_overrides_mute() {
        let mix = PokeyMix {
            muted: [true, false, false, false],
            solo: [true, false, false, false],
        };
        assert_eq!(mix.audible(), [true, false, false, false]);
        let mix = PokeyMix {
            solo: [false; 4],
            ..mix
        };
        assert_eq!(mix.audible(), [false, true, true, true]);
    }
}
