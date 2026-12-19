// SPDX-License-Identifier: MPL-2.0
//! Read-only inspection snapshots for the YM2610 (OPNB) debugger panel (T-NEO-DBG5).
//!
//! Every snapshot is a pure projection of committed chip state: taking one never
//! strobes a port, advances a counter or alters savestate.

/// Committed FM pitch register pair (11-bit F-number and 3-bit block).
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct FmPitchSnapshot {
    pub f_number: u16,
    pub block: u8,
}

impl FmPitchSnapshot {
    pub(crate) const fn from_word(word: u16) -> Self {
        Self {
            f_number: word & 0x7ff,
            block: word.to_be_bytes()[0] >> 3,
        }
    }
}

/// Envelope generator stage of an FM operator.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum FmEnvelopeStage {
    Attack,
    Decay,
    Sustain,
    Release,
}

/// Live state of one FM operator in musical order (O1..O4).
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct FmOperatorSnapshot {
    pub phase: u32,
    pub phase_increment: u32,
    pub output: i16,
    /// Requested key bit from A:$28.
    pub manual_key: bool,
    /// Effective key currently latched in the envelope generator.
    pub key: bool,
    pub envelope_stage: FmEnvelopeStage,
    /// Raw 10-bit envelope attenuation (0 is loudest, 1023 is silent).
    pub envelope_level: u16,
    /// Effective attenuation including total level and SSG-EG inversion.
    pub effective_attenuation: u16,
    /// Committed register rows `$30` through `$90` in order.
    pub registers: [u8; 7],
}

/// Live state of one of the four YM2610 FM channels.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct FmChannelSnapshot {
    pub pitch: FmPitchSnapshot,
    pub algorithm: u8,
    pub feedback: u8,
    /// Committed stereo pan enables in `[left, right]` order.
    pub pan: [bool; 2],
    pub am_sensitivity: u8,
    pub pm_sensitivity: u8,
    /// Instantaneous mixed carrier sum from committed operator state.
    pub output: i16,
    /// Operators in musical order (O1, O2, O3, O4).
    pub operators: [FmOperatorSnapshot; 4],
}

/// Live state of one FM timer (A or B).
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct TimerSnapshot {
    pub preload: u16,
    pub counter: u16,
    pub running: bool,
    pub flag_enable: bool,
    pub overflow: bool,
}

/// Live state of the FM LFO (A:$22).
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct LfoSnapshot {
    pub enabled: bool,
    pub rate: u8,
    pub phase: u8,
}

/// Live state of one SSG tone/noise channel (A, B or C).
#[allow(clippy::struct_excessive_bools)] // Independent tone, noise, envelope and polarity flags.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct SsgChannelSnapshot {
    /// 12-bit tone period register.
    pub period: u16,
    pub counter: u16,
    /// Tone gate enabled (active-low bit in R7 clear).
    pub tone_enabled: bool,
    /// Noise gate enabled (active-low bit in R7 clear).
    pub noise_enabled: bool,
    /// True when amplitude register bit 4 selects the hardware envelope.
    pub envelope_mode: bool,
    /// Fixed 4-bit volume (0..=15).
    pub volume: u8,
    pub polarity: bool,
    /// Instantaneous output level in the chip's 14-bit SSG scale.
    pub output: u16,
}

/// Live state of the SSG unit (A:$00–$0D).
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct SsgSnapshot {
    pub channels: [SsgChannelSnapshot; 3],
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
pub struct AdpcmAVoiceSnapshot {
    pub active: bool,
    /// Voice level (0..=31).
    pub level: u8,
    /// Stereo pan enables in `[left, right]` order.
    pub pan: [bool; 2],
    /// Programmed start byte address (`start << 8`).
    pub start_addr: u32,
    /// Programmed inclusive end byte address (`(end << 8) | 0xff`).
    pub end_addr: u32,
    /// Current playback byte cursor on the ADPCM-A bus.
    pub current_addr: u32,
    pub predictor: i16,
    pub step_index: u8,
    pub end_flag: bool,
    pub masked: bool,
}

/// Live state of the six-voice ADPCM-A unit (B:$00–$2D, A:$1C).
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct AdpcmASnapshot {
    /// Master attenuation level (0..=63).
    pub master_level: u8,
    pub end_flags: u8,
    pub end_mask: u8,
    pub voices: [AdpcmAVoiceSnapshot; 6],
}

/// Live state of the cartridge-board ADPCM-B voice (A:$10–$1B, A:$1C D7).
#[allow(clippy::struct_excessive_bools)] // Active, repeat, flag and mask are independent latches.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct AdpcmBSnapshot {
    pub active: bool,
    pub repeat: bool,
    /// Stereo pan enables in `[left, right]` order.
    pub pan: [bool; 2],
    pub level: u8,
    pub delta_n: u16,
    /// Programmed start byte address (`start << 8`).
    pub start_addr: u32,
    /// Programmed inclusive end byte address (`(end << 8) | 0xff`).
    pub end_addr: u32,
    /// Latched playback start byte address from the last start strobe.
    pub play_start_addr: u32,
    /// Latched playback end byte address from the last start strobe.
    pub play_end_addr: u32,
    /// Current playback byte cursor on the ADPCM-B bus.
    pub current_addr: u32,
    pub output: i16,
    pub step: i32,
    pub end_flag: bool,
    pub masked: bool,
}

/// Complete read-only snapshot of a YM2610 (`Opnb` or `CartOpnb`).
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct OpnbSnapshot {
    pub selected_bank: u8,
    pub selected_reg: u8,
    pub busy: bool,
    pub busy_clocks: u64,
    pub irq: bool,
    pub timer_control: u8,
    pub timer_a: TimerSnapshot,
    pub timer_b: TimerSnapshot,
    pub lfo: LfoSnapshot,
    /// FM channels 1 through 4 (Bank A CH1/CH2, Bank B CH3/CH4).
    pub fm: [FmChannelSnapshot; 4],
    /// Committed CH2 (Bank A suffix 2) split pitches in O1, O2, O3 order.
    pub ch2_split_pitches: [FmPitchSnapshot; 3],
    pub ssg: SsgSnapshot,
    pub adpcm_a: AdpcmASnapshot,
    /// `Some` on cartridge boards (`CartOpnb`), `None` on Neo Geo CD (`Opnb`).
    pub adpcm_b: Option<AdpcmBSnapshot>,
}
