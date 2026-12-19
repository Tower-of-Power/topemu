// SPDX-License-Identifier: MPL-2.0
//! Neo Geo YM2610 (OPNB) debugger view, presentation mute/solo, sound-command
//! player status and VGM capture types (T-NEO-DBG5).
//!
//! Reuses the shared FM channel, operator, pitch and timer descriptors from
//! [`super::audio`].

use alloc::vec::Vec;

use crate::Time;

use super::{MdFmChannel, MdFmPitch, MdFmTimer};

/// Bounded capacity of captured YM2610 register writes kept in memory for VGM export.
pub const MAX_YM2610_VGM_WRITES: usize = 1 << 20;

/// One addressable YM2610 voice for host-side presentation mute and solo.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Ym2610MixSource {
    /// FM channels 0..=3 (CH1..CH4).
    Fm(u8),
    /// SSG tone/noise channels 0..=2 (A..C).
    Ssg(u8),
    /// ADPCM-A rhythm voices 0..=5 (V1..V6).
    AdpcmA(u8),
    /// ADPCM-B variable-rate voice (cartridge boards only).
    AdpcmB,
}

impl Ym2610MixSource {
    const fn bit(self) -> u16 {
        match self {
            Self::Fm(ch) if ch < 4 => 1 << ch,
            Self::Ssg(ch) if ch < 3 => 1 << (4 + ch),
            Self::AdpcmA(voice) if voice < 6 => 1 << (7 + voice),
            Self::AdpcmB => 1 << 13,
            _ => 0,
        }
    }
}

/// Host-side presentation mute/solo selection for the YM2610 panel.
///
/// Kept outside canonical machine state and savestate so canonical PCM,
/// frame digests and replay identity stay bit-identical.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct Ym2610MixControl {
    muted: u16,
    solo: u16,
}

impl Ym2610MixControl {
    const ALL_BITS: u16 = 0x3fff;

    #[must_use]
    pub const fn with_muted(mut self, source: Ym2610MixSource, muted: bool) -> Self {
        let bit = source.bit();
        if muted {
            self.muted |= bit;
        } else {
            self.muted &= !bit;
        }
        self
    }

    #[must_use]
    pub const fn with_solo(mut self, source: Ym2610MixSource, solo: bool) -> Self {
        let bit = source.bit();
        if solo {
            self.solo |= bit;
        } else {
            self.solo &= !bit;
        }
        self
    }

    #[must_use]
    pub const fn is_muted(self, source: Ym2610MixSource) -> bool {
        (self.muted & source.bit()) != 0
    }

    #[must_use]
    pub const fn is_solo(self, source: Ym2610MixSource) -> bool {
        (self.solo & source.bit()) != 0
    }

    #[must_use]
    pub const fn any_solo(self) -> bool {
        (self.solo & Self::ALL_BITS) != 0
    }

    #[must_use]
    pub const fn is_default(self) -> bool {
        (self.muted & Self::ALL_BITS) == 0 && (self.solo & Self::ALL_BITS) == 0
    }

    /// Whether `source` is heard in the host monitor mix.
    #[must_use]
    pub const fn audible(self, source: Ym2610MixSource) -> bool {
        let bit = source.bit();
        if bit == 0 {
            return false;
        }
        if self.any_solo() {
            (self.solo & bit) != 0
        } else {
            (self.muted & bit) == 0
        }
    }

    /// 14-bit stem audibility mask matching `top_opnb::StemMask::from_bits`.
    #[must_use]
    pub const fn audible_bits(self) -> u16 {
        if self.any_solo() {
            self.solo & Self::ALL_BITS
        } else {
            (!self.muted) & Self::ALL_BITS
        }
    }
}

/// Live state of one SSG channel (A, B or C).
#[allow(clippy::struct_excessive_bools)] // Independent gate and polarity flags.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Ym2610SsgChannel {
    pub period: u16,
    pub counter: u16,
    pub tone_enabled: bool,
    pub noise_enabled: bool,
    pub envelope_mode: bool,
    pub volume: u8,
    pub polarity: bool,
    pub output: u16,
}

/// Live state of the YM2610 SSG unit (A:$00–$0D).
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Ym2610SsgDebug {
    pub channels: [Ym2610SsgChannel; 3],
    pub mixer_reg: u8,
    pub noise_period: u8,
    pub noise_counter: u8,
    pub noise_lfsr: u32,
    pub noise_output: bool,
    pub env_period: u16,
    pub env_counter: u16,
    pub env_shape: u8,
    pub env_position: u8,
    pub env_level: u8,
}

/// Live state of one ADPCM-A voice (1 through 6).
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Ym2610AdpcmAVoice {
    pub active: bool,
    pub level: u8,
    /// Stereo pan enables in `[left, right]` order.
    pub pan: [bool; 2],
    pub start_addr: u32,
    pub end_addr: u32,
    pub current_addr: u32,
    pub predictor: i16,
    pub step_index: u8,
    pub end_flag: bool,
    pub masked: bool,
}

/// Live state of the six-voice ADPCM-A unit.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Ym2610AdpcmADebug {
    pub master_level: u8,
    pub end_flags: u8,
    pub end_mask: u8,
    pub voices: [Ym2610AdpcmAVoice; 6],
}

/// Live state of the cartridge-board ADPCM-B voice.
#[allow(clippy::struct_excessive_bools)] // Active, repeat, flag and mask are independent latches.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Ym2610AdpcmBDebug {
    pub active: bool,
    pub repeat: bool,
    /// Stereo pan enables in `[left, right]` order.
    pub pan: [bool; 2],
    pub level: u8,
    pub delta_n: u16,
    pub start_addr: u32,
    pub end_addr: u32,
    pub play_start_addr: u32,
    pub play_end_addr: u32,
    pub current_addr: u32,
    pub output: i16,
    pub step: i32,
    pub end_flag: bool,
    pub masked: bool,
}

/// One sound command sent through the debugger's sound-command player.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Ym2610CommandLogEntry {
    pub at: Time,
    pub command: u8,
    pub reply_before: u8,
}

/// Live state of the Z80 sound mailbox and 68000 sound-test hold.
#[allow(clippy::struct_excessive_bools)] // Independent latch and mode flags.
#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct Ym2610SoundPlayerStatus {
    pub command: u8,
    pub reply: u8,
    pub nmi_enabled: bool,
    /// True once the Z80 has been released from reset (always true on cartridge boards).
    pub z80_released: bool,
    /// True while the 68000 holds the Z80 sound bus (Neo Geo CD only).
    pub sound_bus_held: bool,
    /// True while the debugger parks the 68000 so Z80 sound commands run alone.
    pub hold_68000: bool,
    pub recent_commands: Vec<Ym2610CommandLogEntry>,
}

/// Live status of the opt-in YM2610 VGM capture buffer.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct Ym2610VgmStatus {
    pub recording: bool,
    pub write_count: usize,
    pub duration_ticks: u64,
    pub tick_hz: u64,
    pub chip_hz: u32,
    pub has_adpcm_b: bool,
    pub dropped: u64,
}

/// One resolved YM2610 register write inside a [`Ym2610VgmCapture`].
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Ym2610VgmWrite {
    /// Tick offset relative to capture start.
    pub tick: u64,
    /// `0` for Bank A (`$04`/`$05`), `1` for Bank B (`$06`/`$07`).
    pub bank: u8,
    pub reg: u8,
    pub value: u8,
}

/// Owned YM2610 capture exported to VGM/VGZ on host request.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Ym2610VgmCapture {
    pub board_name: &'static str,
    pub board_name_ja: &'static str,
    pub tick_hz: u64,
    pub chip_hz: u32,
    pub duration_ticks: u64,
    pub writes: Vec<Ym2610VgmWrite>,
    /// Trimmed ADPCM-A sample image for VGM data block type `$82`.
    pub adpcm_a: Vec<u8>,
    /// Trimmed ADPCM-B sample image for VGM data block type `$83` (empty on NGCD).
    pub adpcm_b: Vec<u8>,
    pub dropped: u64,
}

/// Complete snapshot for the Neo Geo YM2610 debugger panel (T-NEO-DBG5).
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Ym2610Debug {
    pub cut: Time,
    pub board_name: &'static str,
    pub tick_hz: u64,
    pub chip_hz: u32,
    pub selected_bank: u8,
    pub selected_reg: u8,
    pub busy: bool,
    pub busy_clocks: u64,
    pub irq: bool,
    pub timer_control: u8,
    pub timer_a: MdFmTimer,
    pub timer_b: MdFmTimer,
    pub lfo_enabled: bool,
    pub lfo_rate: u8,
    pub lfo_phase: u8,
    /// FM channels 1 through 4 (Bank A CH1/CH2, Bank B CH3/CH4).
    pub fm_channels: [MdFmChannel; 4],
    /// Committed CH2 split pitches in O1, O2, O3 order.
    pub ch2_split_pitches: [MdFmPitch; 3],
    pub ssg: Ym2610SsgDebug,
    pub adpcm_a: Ym2610AdpcmADebug,
    /// `Some` on cartridge boards, `None` on Neo Geo CD.
    pub adpcm_b: Option<Ym2610AdpcmBDebug>,
    pub mix: Ym2610MixControl,
    pub player: Ym2610SoundPlayerStatus,
    pub vgm: Ym2610VgmStatus,
}
