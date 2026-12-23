// SPDX-License-Identifier: MPL-2.0
//! Passive Atari 7800 audio views and host listening controls.

use super::A2600Sound;

/// Bits 0–1 select TIA, 2–9 cartridge POKEYs, 10–13 XM POKEY,
/// 14–21 XM YM2151 and 22 the `BupChip`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct A7800AudioMix {
    pub muted: u32,
    pub solo: u32,
}

impl A7800AudioMix {
    /// Mute takes precedence over solo. Only fitted channels can affect the mix.
    #[must_use]
    pub const fn enabled(self, fitted: u32) -> u32 {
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
pub struct A7800Ym2151Channel {
    pub routing: u8,
    pub key_code: u8,
    pub key_fraction: u8,
    pub key_on: [bool; 4],
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct A7800Ym2151Audio {
    pub channels: [A7800Ym2151Channel; 8],
    pub timers: [u32; 2],
    pub status: u8,
    pub stereo: [i16; 2],
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct A7800AudioView {
    pub tia: A2600Sound,
    pub pokey: [Option<A7800PokeyAudio>; 2],
    pub xm_pokey: Option<A7800PokeyAudio>,
    pub ym2151: Option<A7800Ym2151Audio>,
    pub mix: A7800AudioMix,
}
