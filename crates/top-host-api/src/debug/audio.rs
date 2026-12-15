// SPDX-License-Identifier: MPL-2.0
//! Stand-alone Mega Drive audio chip inspection.

use crate::Time;

/// Live chip state at the session's current canonical cut. Each value reflects
/// its chip's current pipeline stage. For example, a port write may still be
/// awaiting commit. Outputs here are chip-domain values before board mixing.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct MdAudioDebug {
    pub cut: Time,
    pub opn2: MdOpn2Debug,
    pub psg: MdPsgDebug,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct MdOpn2Debug {
    /// Channels 1 through 6 in order.
    pub channels: [MdFmChannel; 6],
    /// Committed CH3 split pitches in O1, O2, O3 order. O4 uses the normal
    /// channel pitch. The split pitches apply when `timer_control >> 6 != 0`.
    pub ch3_split_pitches: [MdFmPitch; 3],
    /// Next slot (0 through 23).
    pub next_slot: u8,
    /// Live busy latch, including when test mode substitutes diagnostic reads.
    pub busy: bool,
    pub dac: MdFmDac,
    pub timer_a: MdFmTimer,
    pub timer_b: MdFmTimer,
    /// Current $27 control latch. Clear strobes are transient.
    pub timer_control: u8,
    pub csm_pulse: bool,
    /// OPN2 IRQ pin level.
    pub irq: bool,
}

/// Committed pitch register pair.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct MdFmPitch {
    pub f_number: u16,
    pub block: u8,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct MdFmChannel {
    pub pitch: MdFmPitch,
    pub algorithm: u8,
    pub feedback: u8,
    /// Committed pan enables in left, right order.
    pub pan: [bool; 2],
    pub am_sensitivity: u8,
    pub pm_sensitivity: u8,
    /// Last published signed nine-bit FM result. CH6 continues publishing FM
    /// internally while DAC substitution is enabled.
    pub output: i16,
    /// Operators in O1, O2, O3, O4 order.
    pub operators: [MdFmOperator; 4],
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum MdFmEnvelopeStage {
    Attack,
    Decay,
    Sustain,
    Release,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct MdFmOperator {
    pub phase: u32,
    pub phase_increment: u32,
    pub output: i16,
    /// Requested key state from $28.
    pub manual_key: bool,
    /// Effective key used by the envelope pipeline, including CSM.
    pub key: bool,
    pub envelope_stage: MdFmEnvelopeStage,
    /// Raw ten-bit envelope attenuation. Zero is loudest.
    pub envelope_level: u16,
    /// Latched effective attenuation after the envelope output pipeline.
    pub effective_attenuation: u16,
    /// Committed masked register values for $30 through $90, in row order.
    pub registers: [u8; 7],
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct MdFmDac {
    /// CH6 DAC substitution enable ($2B bit 7).
    pub enabled: bool,
    /// Global DAC test override ($2C bit 5).
    pub test_override: bool,
    /// Signed nine-bit PCM code, including the test register's low bit.
    pub sample: i16,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct MdFmTimer {
    pub preload: u16,
    pub counter: u16,
    pub running: bool,
    /// Sticky overflow flag as used by normal status reads.
    pub overflow: bool,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct MdPsgDebug {
    /// Tone channels 0 through 2 in order.
    pub tones: [MdPsgTone; 3],
    pub noise: MdPsgNoise,
    /// Committed PSG register selection (0 through 7).
    pub latched_register: u8,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct MdPsgTone {
    /// Programmed ten-bit period.
    pub period: u16,
    pub counter: u16,
    /// Attenuation index. Zero is loudest and 15 is silent.
    pub attenuation: u8,
    pub polarity: bool,
    pub gated: bool,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct MdPsgNoise {
    /// Register 6. Bit 2 selects white noise when set. Bits 1:0 select
    /// a fixed rate (0 through 2) or the third tone channel (3).
    pub control: u8,
    /// Counter for the fixed noise clock.
    pub counter: u16,
    /// Attenuation index. Zero is loudest and 15 is silent.
    pub attenuation: u8,
    /// Shift register in the Sega model's left-shift convention.
    pub lfsr: u16,
    /// Sampled noise clock after source selection.
    pub clock: bool,
    pub output: bool,
    pub gated: bool,
}
