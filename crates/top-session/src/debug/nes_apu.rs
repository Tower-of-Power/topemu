// SPDX-License-Identifier: MPL-2.0
//! Peek-only NES APU / expansion-audio panel, passive DMC fetch ring buffer,
//! and tool-only per-channel mute/solo monitor (`#722`, `ADR-0029` §§5.2, 8–9).
//!
//! # Overview
//!
//! - [`NesApuView`] exposes live 2A03/2A07 channel state (Pulse 1, Pulse 2,
//!   Triangle, Noise, DMC), frame counter state, DMC DMA status and fetch log,
//!   and all six merged expansion-audio units (Namco `163`, Sunsoft `5B`,
//!   Konami `VRC6`, Famicom Disk System `RP2C33`, Konami `VRC7`, and Nintendo
//!   `MMC5`) strictly peek-only.
//! - [`NesApuMix`] applies per-channel mute and solo exclusively at the
//!   debugger/presentation boundary inside [`NesApuMonitor`]: muted channels
//!   are zeroed in both instantaneous tool readouts and the phase-locked
//!   tool-only 48 kHz PCM output without ever altering core simulation state,
//!   IRQ flags, DMC DMA fetches, canonical PCM, savestates, or `StateHash`.
//!
//! # References
//!
//! 1. `crates/top-core/src/nes/apu_view.rs:1-665`.
//! 2. `crates/top-apu/src/mixer.rs:1-148`,
//!    `crates/top-apu/src/resampler.rs:1-185`.
//! 3. `crates/top-session/src/debug/gb_apu.rs:1-277` (sibling pattern).

use alloc::{collections::VecDeque, vec::Vec};
use top_core::{
    Time,
    av::{AudioSink, PcmBatch},
    nes::{
        ApuStems, ExpansionAudioRouting, NesApuSnapshot, NesDebugView, NesExpansionAudioSample,
        NesMixerRevision, NesTimingProfile, Resampler, VRC6_STEP_Q15, mix_mmc5_audio,
        mix_versioned,
    },
};

/// Maximum number of DMC sample fetches retained in the passive fetch ring buffer.
pub const MAX_NES_DMC_FETCH_LOG: usize = 512;

const NATIVE_MASK_ALL: u8 = 0x1f;
const N163_MASK_ALL: u8 = 0xff;
const SUNSOFT5B_MASK_ALL: u8 = 0x07;
const VRC6_MASK_ALL: u8 = 0x07;
const FDS_MASK_ALL: u8 = 0x01;
const VRC7_MASK_ALL: u8 = 0x3f;
const MMC5_MASK_ALL: u8 = 0x07;
const VRC7_MAX_PARTIAL: i16 = 6 * 256;
const VRC7_GAIN: i16 = 16;

/// Selectable NES native or expansion audio channel for debugger tool-only muting.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Hash)]
pub enum NesAudioChannel {
    Pulse1,
    Pulse2,
    Triangle,
    Noise,
    Dmc,
    /// Namco `163` wavetable channel (`0..=7`).
    N163(u8),
    /// Sunsoft `5B` PSG channel (`0 = A`, `1 = B`, `2 = C`).
    Sunsoft5b(u8),
    /// Konami `VRC6` Pulse 1 channel.
    Vrc6Pulse1,
    /// Konami `VRC6` Pulse 2 channel.
    Vrc6Pulse2,
    /// Konami `VRC6` Sawtooth channel.
    Vrc6Saw,
    /// Famicom Disk System (`RP2C33`) wavetable channel.
    Fds,
    /// Konami `VRC7` (`DS1001` OPLL) FM melody channel (`0..=5`).
    Vrc7(u8),
    /// Nintendo `MMC5` Pulse 1 channel.
    Mmc5Pulse1,
    /// Nintendo `MMC5` Pulse 2 channel.
    Mmc5Pulse2,
    /// Nintendo `MMC5` 8-bit PCM channel.
    Mmc5Pcm,
}

impl NesAudioChannel {
    /// All five native Ricoh 2A03/2A07 channels.
    pub const ALL_NATIVE: [Self; 5] = [
        Self::Pulse1,
        Self::Pulse2,
        Self::Triangle,
        Self::Noise,
        Self::Dmc,
    ];

    /// All eight Namco `163` wavetable channels (`0..=7`).
    pub const ALL_N163: [Self; 8] = [
        Self::N163(0),
        Self::N163(1),
        Self::N163(2),
        Self::N163(3),
        Self::N163(4),
        Self::N163(5),
        Self::N163(6),
        Self::N163(7),
    ];

    /// All three Sunsoft `5B` PSG channels (`A`, `B`, `C`).
    pub const ALL_SUNSOFT5B: [Self; 3] =
        [Self::Sunsoft5b(0), Self::Sunsoft5b(1), Self::Sunsoft5b(2)];

    /// All three Konami `VRC6` channels (Pulse 1, Pulse 2, Sawtooth).
    pub const ALL_VRC6: [Self; 3] = [Self::Vrc6Pulse1, Self::Vrc6Pulse2, Self::Vrc6Saw];

    /// The Famicom Disk System (`RP2C33`) wavetable channel.
    pub const ALL_FDS: [Self; 1] = [Self::Fds];

    /// All six Konami `VRC7` (`DS1001`) FM melody channels (`0..=5`).
    pub const ALL_VRC7: [Self; 6] = [
        Self::Vrc7(0),
        Self::Vrc7(1),
        Self::Vrc7(2),
        Self::Vrc7(3),
        Self::Vrc7(4),
        Self::Vrc7(5),
    ];

    /// All three Nintendo `MMC5` channels (Pulse 1, Pulse 2, 8-bit PCM).
    pub const ALL_MMC5: [Self; 3] = [Self::Mmc5Pulse1, Self::Mmc5Pulse2, Self::Mmc5Pcm];
}

/// Tool-only per-channel mute and solo mask for the NES APU panel.
///
/// Never serialized into savestates and never alters deterministic core
/// simulation, IRQ timing, DMC fetches, or `StateHash`.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct NesApuMix {
    muted_native: u8,
    muted_n163: u8,
    muted_sunsoft5b: u8,
    muted_vrc6: u8,
    muted_fds: u8,
    muted_vrc7: u8,
    muted_mmc5: u8,
    solo_native: u8,
    solo_n163: u8,
    solo_sunsoft5b: u8,
    solo_vrc6: u8,
    solo_fds: u8,
    solo_vrc7: u8,
    solo_mmc5: u8,
}

impl NesApuMix {
    /// Default unmuted mix where every native and expansion channel is audible.
    #[must_use]
    pub const fn all_audible() -> Self {
        Self {
            muted_native: 0,
            muted_n163: 0,
            muted_sunsoft5b: 0,
            muted_vrc6: 0,
            muted_fds: 0,
            muted_vrc7: 0,
            muted_mmc5: 0,
            solo_native: 0,
            solo_n163: 0,
            solo_sunsoft5b: 0,
            solo_vrc6: 0,
            solo_fds: 0,
            solo_vrc7: 0,
            solo_mmc5: 0,
        }
    }

    /// Whether any channel currently has solo enabled.
    #[must_use]
    pub const fn any_solo(self) -> bool {
        ((self.solo_native & NATIVE_MASK_ALL)
            | self.solo_n163
            | (self.solo_sunsoft5b & SUNSOFT5B_MASK_ALL)
            | (self.solo_vrc6 & VRC6_MASK_ALL)
            | (self.solo_fds & FDS_MASK_ALL)
            | (self.solo_vrc7 & VRC7_MASK_ALL)
            | (self.solo_mmc5 & MMC5_MASK_ALL))
            != 0
    }

    /// Whether every native and expansion channel is audible (no mute or solo active).
    #[must_use]
    pub const fn is_all_audible(self) -> bool {
        self.native_audible_mask() == NATIVE_MASK_ALL
            && self.n163_audible_mask() == N163_MASK_ALL
            && self.sunsoft5b_audible_mask() == SUNSOFT5B_MASK_ALL
            && self.vrc6_audible_mask() == VRC6_MASK_ALL
            && self.fds_audible_mask() == FDS_MASK_ALL
            && self.vrc7_audible_mask() == VRC7_MASK_ALL
            && self.mmc5_audible_mask() == MMC5_MASK_ALL
    }

    /// Effective 5-bit audibility mask for native channels (`P1, P2, Tri, Noise, DMC`).
    #[must_use]
    pub const fn native_audible_mask(self) -> u8 {
        if self.any_solo() {
            self.solo_native & NATIVE_MASK_ALL
        } else {
            (!self.muted_native) & NATIVE_MASK_ALL
        }
    }

    /// Effective 8-bit audibility mask for Namco `163` channels (`0..=7`).
    #[must_use]
    pub const fn n163_audible_mask(self) -> u8 {
        if self.any_solo() {
            self.solo_n163
        } else {
            !self.muted_n163
        }
    }

    /// Effective 3-bit audibility mask for Sunsoft `5B` channels (`A`, `B`, `C`).
    #[must_use]
    pub const fn sunsoft5b_audible_mask(self) -> u8 {
        if self.any_solo() {
            self.solo_sunsoft5b & SUNSOFT5B_MASK_ALL
        } else {
            (!self.muted_sunsoft5b) & SUNSOFT5B_MASK_ALL
        }
    }

    /// Effective 3-bit audibility mask for `VRC6` channels (`Pulse 1, Pulse 2, Saw`).
    #[must_use]
    pub const fn vrc6_audible_mask(self) -> u8 {
        if self.any_solo() {
            self.solo_vrc6 & VRC6_MASK_ALL
        } else {
            (!self.muted_vrc6) & VRC6_MASK_ALL
        }
    }

    /// Effective 1-bit audibility mask for the `FDS` wavetable channel.
    #[must_use]
    pub const fn fds_audible_mask(self) -> u8 {
        if self.any_solo() {
            self.solo_fds & FDS_MASK_ALL
        } else {
            (!self.muted_fds) & FDS_MASK_ALL
        }
    }

    /// Effective 6-bit audibility mask for `VRC7` melody channels (`0..=5`).
    #[must_use]
    pub const fn vrc7_audible_mask(self) -> u8 {
        if self.any_solo() {
            self.solo_vrc7 & VRC7_MASK_ALL
        } else {
            (!self.muted_vrc7) & VRC7_MASK_ALL
        }
    }

    /// Effective 3-bit audibility mask for `MMC5` channels (`Pulse 1, Pulse 2, PCM`).
    #[must_use]
    pub const fn mmc5_audible_mask(self) -> u8 {
        if self.any_solo() {
            self.solo_mmc5 & MMC5_MASK_ALL
        } else {
            (!self.muted_mmc5) & MMC5_MASK_ALL
        }
    }

    /// Whether `channel` has its mute flag set.
    #[must_use]
    pub const fn is_muted(self, channel: NesAudioChannel) -> bool {
        match channel {
            NesAudioChannel::Pulse1 => (self.muted_native & 0x01) != 0,
            NesAudioChannel::Pulse2 => (self.muted_native & 0x02) != 0,
            NesAudioChannel::Triangle => (self.muted_native & 0x04) != 0,
            NesAudioChannel::Noise => (self.muted_native & 0x08) != 0,
            NesAudioChannel::Dmc => (self.muted_native & 0x10) != 0,
            NesAudioChannel::N163(ch) if ch < 8 => (self.muted_n163 & (1u8 << ch)) != 0,
            NesAudioChannel::Sunsoft5b(ch) if ch < 3 => (self.muted_sunsoft5b & (1u8 << ch)) != 0,
            NesAudioChannel::Vrc6Pulse1 => (self.muted_vrc6 & 0x01) != 0,
            NesAudioChannel::Vrc6Pulse2 => (self.muted_vrc6 & 0x02) != 0,
            NesAudioChannel::Vrc6Saw => (self.muted_vrc6 & 0x04) != 0,
            NesAudioChannel::Fds => (self.muted_fds & 0x01) != 0,
            NesAudioChannel::Vrc7(ch) if ch < 6 => (self.muted_vrc7 & (1u8 << ch)) != 0,
            NesAudioChannel::Mmc5Pulse1 => (self.muted_mmc5 & 0x01) != 0,
            NesAudioChannel::Mmc5Pulse2 => (self.muted_mmc5 & 0x02) != 0,
            NesAudioChannel::Mmc5Pcm => (self.muted_mmc5 & 0x04) != 0,
            NesAudioChannel::N163(_) | NesAudioChannel::Sunsoft5b(_) | NesAudioChannel::Vrc7(_) => {
                false
            }
        }
    }

    /// Whether `channel` has its solo flag set.
    #[must_use]
    pub const fn is_solo(self, channel: NesAudioChannel) -> bool {
        match channel {
            NesAudioChannel::Pulse1 => (self.solo_native & 0x01) != 0,
            NesAudioChannel::Pulse2 => (self.solo_native & 0x02) != 0,
            NesAudioChannel::Triangle => (self.solo_native & 0x04) != 0,
            NesAudioChannel::Noise => (self.solo_native & 0x08) != 0,
            NesAudioChannel::Dmc => (self.solo_native & 0x10) != 0,
            NesAudioChannel::N163(ch) if ch < 8 => (self.solo_n163 & (1u8 << ch)) != 0,
            NesAudioChannel::Sunsoft5b(ch) if ch < 3 => (self.solo_sunsoft5b & (1u8 << ch)) != 0,
            NesAudioChannel::Vrc6Pulse1 => (self.solo_vrc6 & 0x01) != 0,
            NesAudioChannel::Vrc6Pulse2 => (self.solo_vrc6 & 0x02) != 0,
            NesAudioChannel::Vrc6Saw => (self.solo_vrc6 & 0x04) != 0,
            NesAudioChannel::Fds => (self.solo_fds & 0x01) != 0,
            NesAudioChannel::Vrc7(ch) if ch < 6 => (self.solo_vrc7 & (1u8 << ch)) != 0,
            NesAudioChannel::Mmc5Pulse1 => (self.solo_mmc5 & 0x01) != 0,
            NesAudioChannel::Mmc5Pulse2 => (self.solo_mmc5 & 0x02) != 0,
            NesAudioChannel::Mmc5Pcm => (self.solo_mmc5 & 0x04) != 0,
            NesAudioChannel::N163(_) | NesAudioChannel::Sunsoft5b(_) | NesAudioChannel::Vrc7(_) => {
                false
            }
        }
    }

    /// Whether `channel` is currently audible in the debugger tool output.
    #[must_use]
    pub const fn is_audible(self, channel: NesAudioChannel) -> bool {
        match channel {
            NesAudioChannel::Pulse1 => (self.native_audible_mask() & 0x01) != 0,
            NesAudioChannel::Pulse2 => (self.native_audible_mask() & 0x02) != 0,
            NesAudioChannel::Triangle => (self.native_audible_mask() & 0x04) != 0,
            NesAudioChannel::Noise => (self.native_audible_mask() & 0x08) != 0,
            NesAudioChannel::Dmc => (self.native_audible_mask() & 0x10) != 0,
            NesAudioChannel::N163(ch) if ch < 8 => (self.n163_audible_mask() & (1u8 << ch)) != 0,
            NesAudioChannel::Sunsoft5b(ch) if ch < 3 => {
                (self.sunsoft5b_audible_mask() & (1u8 << ch)) != 0
            }
            NesAudioChannel::Vrc6Pulse1 => (self.vrc6_audible_mask() & 0x01) != 0,
            NesAudioChannel::Vrc6Pulse2 => (self.vrc6_audible_mask() & 0x02) != 0,
            NesAudioChannel::Vrc6Saw => (self.vrc6_audible_mask() & 0x04) != 0,
            NesAudioChannel::Fds => (self.fds_audible_mask() & 0x01) != 0,
            NesAudioChannel::Vrc7(ch) if ch < 6 => (self.vrc7_audible_mask() & (1u8 << ch)) != 0,
            NesAudioChannel::Mmc5Pulse1 => (self.mmc5_audible_mask() & 0x01) != 0,
            NesAudioChannel::Mmc5Pulse2 => (self.mmc5_audible_mask() & 0x02) != 0,
            NesAudioChannel::Mmc5Pcm => (self.mmc5_audible_mask() & 0x04) != 0,
            NesAudioChannel::N163(_) | NesAudioChannel::Sunsoft5b(_) | NesAudioChannel::Vrc7(_) => {
                false
            }
        }
    }

    /// Return a copy with `channel`'s mute flag updated.
    #[must_use]
    pub const fn with_mute(mut self, channel: NesAudioChannel, muted: bool) -> Self {
        match channel {
            NesAudioChannel::Pulse1 => set_bit(&mut self.muted_native, 0x01, muted),
            NesAudioChannel::Pulse2 => set_bit(&mut self.muted_native, 0x02, muted),
            NesAudioChannel::Triangle => set_bit(&mut self.muted_native, 0x04, muted),
            NesAudioChannel::Noise => set_bit(&mut self.muted_native, 0x08, muted),
            NesAudioChannel::Dmc => set_bit(&mut self.muted_native, 0x10, muted),
            NesAudioChannel::N163(ch) if ch < 8 => set_bit(&mut self.muted_n163, 1u8 << ch, muted),
            NesAudioChannel::Sunsoft5b(ch) if ch < 3 => {
                set_bit(&mut self.muted_sunsoft5b, 1u8 << ch, muted);
            }
            NesAudioChannel::Vrc6Pulse1 => set_bit(&mut self.muted_vrc6, 0x01, muted),
            NesAudioChannel::Vrc6Pulse2 => set_bit(&mut self.muted_vrc6, 0x02, muted),
            NesAudioChannel::Vrc6Saw => set_bit(&mut self.muted_vrc6, 0x04, muted),
            NesAudioChannel::Fds => set_bit(&mut self.muted_fds, 0x01, muted),
            NesAudioChannel::Vrc7(ch) if ch < 6 => set_bit(&mut self.muted_vrc7, 1u8 << ch, muted),
            NesAudioChannel::Mmc5Pulse1 => set_bit(&mut self.muted_mmc5, 0x01, muted),
            NesAudioChannel::Mmc5Pulse2 => set_bit(&mut self.muted_mmc5, 0x02, muted),
            NesAudioChannel::Mmc5Pcm => set_bit(&mut self.muted_mmc5, 0x04, muted),
            NesAudioChannel::N163(_) | NesAudioChannel::Sunsoft5b(_) | NesAudioChannel::Vrc7(_) => {
            }
        }
        self
    }

    /// Return a copy with `channel`'s solo flag updated.
    #[must_use]
    pub const fn with_solo(mut self, channel: NesAudioChannel, solo: bool) -> Self {
        match channel {
            NesAudioChannel::Pulse1 => set_bit(&mut self.solo_native, 0x01, solo),
            NesAudioChannel::Pulse2 => set_bit(&mut self.solo_native, 0x02, solo),
            NesAudioChannel::Triangle => set_bit(&mut self.solo_native, 0x04, solo),
            NesAudioChannel::Noise => set_bit(&mut self.solo_native, 0x08, solo),
            NesAudioChannel::Dmc => set_bit(&mut self.solo_native, 0x10, solo),
            NesAudioChannel::N163(ch) if ch < 8 => set_bit(&mut self.solo_n163, 1u8 << ch, solo),
            NesAudioChannel::Sunsoft5b(ch) if ch < 3 => {
                set_bit(&mut self.solo_sunsoft5b, 1u8 << ch, solo);
            }
            NesAudioChannel::Vrc6Pulse1 => set_bit(&mut self.solo_vrc6, 0x01, solo),
            NesAudioChannel::Vrc6Pulse2 => set_bit(&mut self.solo_vrc6, 0x02, solo),
            NesAudioChannel::Vrc6Saw => set_bit(&mut self.solo_vrc6, 0x04, solo),
            NesAudioChannel::Fds => set_bit(&mut self.solo_fds, 0x01, solo),
            NesAudioChannel::Vrc7(ch) if ch < 6 => set_bit(&mut self.solo_vrc7, 1u8 << ch, solo),
            NesAudioChannel::Mmc5Pulse1 => set_bit(&mut self.solo_mmc5, 0x01, solo),
            NesAudioChannel::Mmc5Pulse2 => set_bit(&mut self.solo_mmc5, 0x02, solo),
            NesAudioChannel::Mmc5Pcm => set_bit(&mut self.solo_mmc5, 0x04, solo),
            NesAudioChannel::N163(_) | NesAudioChannel::Sunsoft5b(_) | NesAudioChannel::Vrc7(_) => {
            }
        }
        self
    }

    /// Zero muted native channel DAC codes for tool-only output mixing.
    #[must_use]
    pub const fn mask_stems(self, stems: ApuStems) -> ApuStems {
        let mask = self.native_audible_mask();
        ApuStems {
            pulse1: if (mask & 0x01) != 0 { stems.pulse1 } else { 0 },
            pulse2: if (mask & 0x02) != 0 { stems.pulse2 } else { 0 },
            triangle: if (mask & 0x04) != 0 {
                stems.triangle
            } else {
                0
            },
            noise: if (mask & 0x08) != 0 { stems.noise } else { 0 },
            dmc: if (mask & 0x10) != 0 { stems.dmc } else { 0 },
        }
    }

    /// Apply tool-only per-channel mute/solo to an expansion-audio sample.
    #[must_use]
    pub fn mask_expansion_sample(self, sample: NesExpansionAudioSample) -> i16 {
        match sample {
            NesExpansionAudioSample::None => 0,
            NesExpansionAudioSample::N163 {
                channel,
                raw_dac,
                gain,
                disabled,
            } => {
                if disabled || !self.is_audible(NesAudioChannel::N163(channel)) {
                    0
                } else {
                    raw_dac.saturating_mul(gain)
                }
            }
            NesExpansionAudioSample::Sunsoft5b { channels } => {
                let mask = self.sunsoft5b_audible_mask();
                let mut sum = 0u32;
                for (idx, &level) in channels.iter().enumerate() {
                    if (mask & (1u8 << idx)) != 0 {
                        sum += u32::from(level);
                    }
                }
                i16::try_from((sum + 1) / 3).unwrap_or(i16::MAX)
            }
            NesExpansionAudioSample::Vrc6 {
                pulse1,
                pulse2,
                saw,
            } => {
                let mask = self.vrc6_audible_mask();
                let p1 = if (mask & 0x01) != 0 { pulse1 } else { 0 };
                let p2 = if (mask & 0x02) != 0 { pulse2 } else { 0 };
                let s = if (mask & 0x04) != 0 { saw } else { 0 };
                i16::from(p1 + p2 + s).saturating_mul(VRC6_STEP_Q15)
            }
            NesExpansionAudioSample::Fds { sample } => {
                if self.fds_audible_mask() != 0 {
                    sample
                } else {
                    0
                }
            }
            NesExpansionAudioSample::Vrc7 { channels, disabled } => {
                if disabled {
                    0
                } else {
                    let mask = self.vrc7_audible_mask();
                    let mut sum = 0i16;
                    for (idx, &ch_out) in channels.iter().enumerate() {
                        if (mask & (1u8 << idx)) != 0 {
                            sum = sum.saturating_add(ch_out);
                        }
                    }
                    sum.clamp(-VRC7_MAX_PARTIAL, VRC7_MAX_PARTIAL)
                        .saturating_mul(VRC7_GAIN)
                }
            }
            NesExpansionAudioSample::Mmc5 {
                pulse1,
                pulse2,
                pcm,
            } => {
                let mask = self.mmc5_audible_mask();
                let p1 = if (mask & 0x01) != 0 { pulse1 } else { 0 };
                let p2 = if (mask & 0x02) != 0 { pulse2 } else { 0 };
                let pcm_out = if (mask & 0x04) != 0 { pcm } else { 0 };
                mix_mmc5_audio(p1, p2, pcm_out)
            }
            NesExpansionAudioSample::Raw(value) => {
                if self.any_solo() {
                    0
                } else {
                    value
                }
            }
        }
    }
}

const fn set_bit(target: &mut u8, mask: u8, on: bool) {
    if on {
        *target |= mask;
    } else {
        *target &= !mask;
    }
}

/// One passively recorded DMC DMA sample fetch.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct NesDmcFetchEntry {
    /// Monotonic sequence number within the current DMC fetch log epoch.
    pub seq: u64,
    /// Half-master NES timestamp of the DMC GET read.
    pub at: Time,
    /// CPU `M2` cycle counter at the fetch.
    pub m2_cycle: u64,
    /// PPU scanline on the active profile's dot grid.
    pub line: u16,
    /// PPU dot within the scanline (`0..341`).
    pub dot: u16,
    /// Physical 16-bit sample address read by DMC DMA (`$8000..=$FFFF`).
    pub address: u16,
    /// Sample byte delivered to the DMC reader buffer.
    pub value: u8,
}

/// Owned snapshot of the passive DMC fetch ring buffer.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct NesDmcFetchLogView {
    /// Capture epoch incremented on enable, clear, disable, or timeline discontinuity.
    pub epoch: u64,
    /// Current machine cut when the view was captured.
    pub cut: Time,
    /// Retained DMC sample fetch records, oldest first.
    pub entries: Vec<NesDmcFetchEntry>,
    /// Number of oldest entries evicted past [`MAX_NES_DMC_FETCH_LOG`].
    pub dropped: u64,
}

/// Complete peek-only NES APU and expansion-audio panel view.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct NesApuView {
    /// Current machine cut.
    pub cut: Time,
    /// Unmodified canonical core APU, DMC DMA, and expansion-audio state.
    pub snapshot: NesApuSnapshot,
    /// Active tool-only per-channel mute/solo configuration.
    pub mix: NesApuMix,
    /// Tool-only masked native DAC codes (`0` for muted channels).
    pub tool_stems: ApuStems,
    /// Tool-only masked pre-routing expansion sample (`0` for muted channels).
    pub tool_expansion_sample: i16,
    /// Tool-only mixed DAC level after applying [`Self::mix`] and console routing.
    pub tool_mixed_level: i32,
    /// Retained DMC fetch ring buffer when passive DMC fetch logging is enabled.
    pub dmc_fetches: Option<NesDmcFetchLogView>,
}

#[derive(Clone, Copy)]
pub(crate) struct PendingDmcFetch {
    pub(crate) m2_cycle: u64,
    pub(crate) line: u16,
    pub(crate) dot: u16,
    pub(crate) address: u16,
    pub(crate) value: u8,
}

struct NesDmcFetchLog {
    epoch: u64,
    next_seq: u64,
    entries: VecDeque<NesDmcFetchEntry>,
    dropped: u64,
}

impl NesDmcFetchLog {
    const fn new(epoch: u64) -> Self {
        Self {
            epoch,
            next_seq: 0,
            entries: VecDeque::new(),
            dropped: 0,
        }
    }

    fn clear(&mut self, epoch: u64) {
        self.epoch = epoch;
        self.next_seq = 0;
        self.entries.clear();
        self.dropped = 0;
    }

    fn truncate_from(&mut self, target: Time) {
        self.entries.retain(|entry| entry.at.edge < target.edge);
    }

    fn retain_pass(&mut self, from: Time, end: Time, pending: &[(u64, PendingDmcFetch)]) {
        if end.edge <= from.edge {
            return;
        }
        for &(edge, raw) in pending {
            if edge < from.edge || edge >= end.edge {
                continue;
            }
            let seq = self.next_seq;
            self.next_seq = seq.wrapping_add(1);
            if self.entries.len() == MAX_NES_DMC_FETCH_LOG {
                self.entries.pop_front();
                self.dropped = self.dropped.saturating_add(1);
            }
            self.entries.push_back(NesDmcFetchEntry {
                seq,
                at: Time::nes(edge),
                m2_cycle: raw.m2_cycle,
                line: raw.line,
                dot: raw.dot,
                address: raw.address,
                value: raw.value,
            });
        }
    }

    fn view(&self, cut: Time) -> NesDmcFetchLogView {
        NesDmcFetchLogView {
            epoch: self.epoch,
            cut,
            entries: self.entries.iter().copied().collect(),
            dropped: self.dropped,
        }
    }
}

struct ToolPcmSink<'a> {
    first: &'a mut Option<u64>,
    frames: &'a mut Vec<[i16; 2]>,
}

impl AudioSink for ToolPcmSink<'_> {
    fn push(&mut self, batch: PcmBatch<'_>) {
        if !batch.frames.is_empty() {
            self.first.get_or_insert(batch.first);
            self.frames.extend_from_slice(batch.frames);
        }
    }
}

/// Session-owned APU panel monitor: DMC fetch log + tool-only 48 kHz remixer.
/// Never serialized into savestates.
pub(crate) struct NesApuMonitor {
    mix: NesApuMix,
    dmc_log: Option<NesDmcFetchLog>,
    dmc_epoch: u64,
    resampler: Option<Resampler>,
    prefix_first: Option<u64>,
    prefix_pcm: Vec<[i16; 2]>,
    retained_first: Option<u64>,
    retained_pcm: Vec<[i16; 2]>,
}

impl NesApuMonitor {
    #[must_use]
    pub(crate) const fn new() -> Self {
        Self {
            mix: NesApuMix::all_audible(),
            dmc_log: None,
            dmc_epoch: 0,
            resampler: None,
            prefix_first: None,
            prefix_pcm: Vec::new(),
            retained_first: None,
            retained_pcm: Vec::new(),
        }
    }

    #[must_use]
    pub(crate) const fn mix(&self) -> NesApuMix {
        self.mix
    }

    #[must_use]
    pub(crate) const fn dmc_log_enabled(&self) -> bool {
        self.dmc_log.is_some()
    }

    #[must_use]
    pub(crate) const fn is_active(&self) -> bool {
        self.dmc_log.is_some() || !self.mix.is_all_audible()
    }

    pub(crate) fn set_mix(&mut self, mix: NesApuMix) {
        if self.mix != mix {
            self.mix = mix;
            self.reset_audio_buffers();
        }
    }

    pub(crate) fn set_dmc_log_enabled(&mut self, enabled: bool) {
        if enabled {
            if self.dmc_log.is_none() {
                self.dmc_epoch = self.dmc_epoch.wrapping_add(1);
                self.dmc_log = Some(NesDmcFetchLog::new(self.dmc_epoch));
            }
        } else if self.dmc_log.take().is_some() {
            self.dmc_epoch = self.dmc_epoch.wrapping_add(1);
        }
    }

    pub(crate) fn clear_dmc_log(&mut self) -> bool {
        let Some(log) = self.dmc_log.as_mut() else {
            return false;
        };
        self.dmc_epoch = self.dmc_epoch.wrapping_add(1);
        log.clear(self.dmc_epoch);
        true
    }

    #[must_use]
    pub(crate) fn dmc_log_view(&self, cut: Time) -> Option<NesDmcFetchLogView> {
        self.dmc_log.as_ref().map(|log| log.view(cut))
    }

    pub(crate) fn discontinuity(&mut self) {
        if let Some(log) = self.dmc_log.as_mut() {
            self.dmc_epoch = self.dmc_epoch.wrapping_add(1);
            log.clear(self.dmc_epoch);
        }
        self.reset_audio_buffers();
    }

    pub(crate) fn truncate_from(&mut self, target: Time) {
        if let Some(log) = self.dmc_log.as_mut() {
            log.truncate_from(target);
        }
        self.resampler = None;
        self.prefix_first = None;
        self.prefix_pcm.clear();
    }

    fn reset_audio_buffers(&mut self) {
        self.resampler = None;
        self.prefix_first = None;
        self.prefix_pcm.clear();
        self.retained_first = None;
        self.retained_pcm.clear();
    }

    #[allow(
        clippy::too_many_arguments,
        reason = "commits DMC fetches and integrates masked tool PCM over [from, cut)"
    )]
    pub(crate) fn commit(
        &mut self,
        from: Time,
        cut: Time,
        frame_cut: bool,
        timing: NesTimingProfile,
        mixer_revision: NesMixerRevision,
        expansion_routing: ExpansionAudioRouting,
        aligned_resampler: Resampler,
        pending_dmc: &[(u64, PendingDmcFetch)],
        pending_audio: &[(u64, ApuStems, NesExpansionAudioSample)],
    ) {
        if let Some(log) = self.dmc_log.as_mut() {
            log.retain_pass(from, cut, pending_dmc);
        }

        if self.mix.is_all_audible() {
            return;
        }

        if cut.edge > from.edge {
            if self.resampler.is_none_or(|r| r.at() != from.edge) {
                self.resampler = Some(aligned_resampler);
                self.prefix_first = None;
                self.prefix_pcm.clear();
            }
            if let Some(resampler) = self.resampler.as_mut() {
                let mut sink = ToolPcmSink {
                    first: &mut self.prefix_first,
                    frames: &mut self.prefix_pcm,
                };
                for &(edge, stems, expansion) in pending_audio {
                    if edge < from.edge || edge >= cut.edge {
                        continue;
                    }
                    if edge > resampler.at() {
                        resampler.advance(edge, timing, &mut sink);
                    }
                    let masked_stems = self.mix.mask_stems(stems);
                    let masked_exp = self.mix.mask_expansion_sample(expansion);
                    let level =
                        mix_versioned(mixer_revision, expansion_routing, masked_stems, masked_exp);
                    resampler.hold(level);
                }
                resampler.advance(cut.edge, timing, &mut sink);
            }
        }

        if frame_cut {
            core::mem::swap(&mut self.retained_pcm, &mut self.prefix_pcm);
            self.retained_first = self.prefix_first.take();
            self.prefix_pcm.clear();
        }
    }

    /// Most recently completed field's tool-remixed 48 kHz PCM when mute/solo is active.
    #[must_use]
    pub(crate) fn retained_pcm(&self) -> Option<(u64, &[[i16; 2]])> {
        self.retained_first
            .map(|first| (first, self.retained_pcm.as_slice()))
    }
}

/// Build a peek-only [`NesApuView`] with tool-only mute masking applied strictly
/// to the derived `tool_*` fields while preserving the canonical core snapshot.
#[must_use]
pub(crate) fn build_apu_view(
    view: NesDebugView<'_>,
    cut: Time,
    mix: NesApuMix,
    dmc_fetches: Option<NesDmcFetchLogView>,
) -> NesApuView {
    let snapshot = view.apu_snapshot();
    let tool_stems = mix.mask_stems(snapshot.apu.stems);
    let tool_expansion_sample = mix.mask_expansion_sample(snapshot.expansion_audio_sample());
    let tool_mixed_level = mix_versioned(
        snapshot.mixer_revision,
        snapshot.expansion_routing,
        tool_stems,
        tool_expansion_sample,
    );
    NesApuView {
        cut,
        snapshot,
        mix,
        tool_stems,
        tool_expansion_sample,
        tool_mixed_level,
        dmc_fetches,
    }
}
