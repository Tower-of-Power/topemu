// SPDX-License-Identifier: MPL-2.0
//! Passive Atari 7800 audio views and host listening controls.

use super::A2600Sound;

/// TIA channels occupy bits 0–1, followed by four bits per fitted POKEY.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct A7800AudioMix {
    pub muted: u16,
    pub solo: u16,
}

impl A7800AudioMix {
    /// Mute takes precedence over solo. Only fitted channels can affect the mix.
    #[must_use]
    pub const fn enabled(self, fitted: u16) -> u16 {
        let solo = self.solo & fitted;
        let selected = if solo == 0 { fitted } else { solo };
        selected & !self.muted
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct A7800PokeyAudio {
    pub audctl: u8,
    pub audf: [u8; 4],
    pub audc: [u8; 4],
    pub counters: [u8; 4],
    pub stems: [u8; 4],
    /// Nominal steady square-wave pitch. Noise, filtered and nonuniform
    /// timer outputs have no single note.
    pub pitch_millihertz: [Option<u64>; 4],
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct A7800AudioView {
    pub tia: A2600Sound,
    pub pokey: [Option<A7800PokeyAudio>; 2],
    pub mix: A7800AudioMix,
}
