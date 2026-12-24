// SPDX-License-Identifier: MPL-2.0
//! Apple AWACS, "Audio Waveform Amplifier and Converter": a stereo codec with
//! the register block that an I/O controller puts before it.
//!
//! # Used in
//!
//! Any machine with this codec. The owner places the registers, moves the
//! samples by DMA, and calls the codec once for each sample.
//!
//! # Overview
//!
//! The codec turns 16-bit stereo samples into sound. The program picks one of
//! eight rates in the control register and reaches seven more registers of
//! the codec itself, of 12 bits, through a command register. The clock is
//! [`CLOCK_HZ`]; [`Awacs::sample_clocks`] says how long a sample takes.
//!
//! # Register map
//!
//! Words of 32 bits, little-endian on the bus:
//!
//! ```text
//! 0 control      bits 3-0, 7-4   subframe of input and output
//!                bits 10-8       rate
//!                bit 11 error    bit 12 port change: writing 1 clears them
//!                bits 13, 14     their interrupts
//!                bits 16-15      subframe of status
//! 1 command      bit 24          busy
//!                bits 23-22      subframe
//!                bits 21-12      number of the codec register
//!                bits 11-0       value
//! 2 status       bit 22 valid    bits 21, 20 overflow, left and right
//!                bits 19-16 error code
//!                bits 15-12 revision     bits 11-8 maker, 1 is Crystal
//!                bits 3-0        plugs: headphones, line out, line in, microphone
//! 3 clip count
//! 4 byte swap    1: samples are little-endian
//!
//! codec register
//! 0 input        bits 11-9 line, microphone, CD   bits 7-4, 3-0 gain
//! 1 switches     bit 9 mute output A   bit 7 mute output C   bit 6 loop
//!                bits 5-3 rate         bits 11, 10 pins
//! 2 output A     bits 9-6 left, bits 3-0 right: attenuation
//! 4 output C     the same
//! ```
//!
//! Reference \[1]. \[2] and \[3] have the same bits, as far as they use them.
//!
//! # Behaviour and quirks
//!
//! 1. The rates are the clock divided by 512, 768, 1024, 1280, 1536, 2048,
//!    2560 and 3072: 44,100 Hz down to 7,350 Hz. (Reference \[1], \[2], \[3].)
//!    The rate in the control register counts, not the one in codec register
//!    1 (reference \[2], \[3]; \[1] writes both).
//! 2. A sample is four bytes, left before right, big-endian unless byte swap
//!    is set. (Reference \[1], \[2]. \[1] knows machines without byte swap.)
//! 3. A command is through at once: the busy bit reads 0 (`choice`; \[1] waits
//!    for it). Only the low three bits of the number
//!    count (reference \[2], \[3]).
//! 4. A step of attenuation is 1.5 dB, so the lowest level is -22.5 dB
//!    (`choice`: the step of the separate codecs of this maker). In \[2] the
//!    steps are linear and the last one is silence.
//! 5. Without a sample from DMA the output is silent (`choice`).
//! 6. The inputs are silent, nothing is plugged in, and there is no error, so
//!    this model never asks for an interrupt. The clip count stays at what the
//!    program wrote (`choice`; in \[3] a read clears it).
//! 7. At power-on nothing is muted (`choice`). \[2] mutes the codec until the
//!    program sets it up; without DMA both are silent.
//!
//! # Known unknowns
//!
//! - `U-5050`: quirks 3 to 5, what the outputs are joined to, the plugs, the
//!   loop from input to output, and the subframes.
//!
//! # References
//!
//! - \[1] Linux v6.6, `sound/ppc/awacs.{h,c}` and `sound/ppc/pmac.c`, a driver
//!   that ran on the hardware.
//! - \[2] MAME `43299ee9`, `src/mame/apple/awacs_macrisc.cpp`.
//! - \[3] `DingusPPC` `82aa59be`, `devices/sound/awacs.{h,cpp}`.
//!
//! Research provenance: the behaviour was written down from what \[1] expects
//! of the hardware, and \[2] and \[3] were compared with it.
#![no_std]
#![forbid(unsafe_code)]
#![deny(clippy::float_arithmetic)]

#[cfg(test)]
mod tests;

use top_state::Pod;

pub const CLOCK_HZ: u32 = 22_579_200;
/// Revision of the first codec of this name.
pub const REVISION_AWACS: u8 = 2;
/// Clocks of a sample for each rate.
const DIVIDERS: [u16; 8] = [512, 768, 1024, 1280, 1536, 2048, 2560, 3072];
/// Bits of the control register that the program can set.
const CONTROL: u32 = 0x1_E7FF;
const VALID: u32 = 1 << 22;
const CRYSTAL: u32 = 1 << 8;

/// Codec registers.
const SWITCHES: usize = 1;
const OUTPUT_A: usize = 2;
const OUTPUT_C: usize = 4;
const MUTE_A: u16 = 1 << 9;
const MUTE_C: u16 = 1 << 7;

/// 65,536 times the level after each step of attenuation of 1.5 dB.
const LEVELS: [i32; 16] = [
    65_536, 55_142, 46_396, 39_037, 32_846, 27_636, 23_253, 19_565, 16_462, 13_851, 11_654, 9_806,
    8_250, 6_942, 5_841, 4_915,
];

/// A register of the block.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Register {
    Control,
    Command,
    Status,
    ClipCount,
    ByteSwap,
}

impl Register {
    /// The register with a number, 0 to 4.
    #[must_use]
    pub const fn from_number(number: u32) -> Option<Self> {
        Some(match number {
            0 => Self::Control,
            1 => Self::Command,
            2 => Self::Status,
            3 => Self::ClipCount,
            4 => Self::ByteSwap,
            _ => return None,
        })
    }
}

/// The two stereo outputs.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct Levels {
    pub a: [i16; 2],
    pub c: [i16; 2],
}

/// The codec with its register block.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Pod)]
pub struct Awacs {
    #[id(1)]
    revision: u8,
    #[id(2)]
    control: u32,
    /// The last command.
    #[id(3)]
    command: u32,
    #[id(4)]
    clip_count: u32,
    #[id(5)]
    byte_swap: bool,
    #[id(6)]
    registers: [u16; 8],
}

impl Awacs {
    /// A codec after power-on, which reports `revision`.
    #[must_use]
    pub const fn new(revision: u8) -> Self {
        Self {
            revision,
            control: 0,
            command: 0,
            clip_count: 0,
            byte_swap: false,
            registers: [0; 8],
        }
    }

    /// The reset line of the machine.
    pub const fn reset(&mut self) {
        *self = Self::new(self.revision);
    }

    /// Reads a register. It changes nothing.
    #[must_use]
    pub const fn read(&self, register: Register) -> u32 {
        match register {
            Register::Control => self.control,
            Register::Command => self.command,
            Register::Status => VALID | CRYSTAL | (self.revision as u32) << 12,
            Register::ClipCount => self.clip_count,
            Register::ByteSwap => self.byte_swap as u32,
        }
    }

    /// Writes a register.
    pub fn write(&mut self, register: Register, value: u32) {
        match register {
            Register::Control => self.control = value & CONTROL,
            Register::Command => {
                self.command = value & 0x00FF_FFFF;
                self.registers[(value >> 12 & 7) as usize] = (value & 0xFFF) as u16;
            }
            Register::Status => {}
            Register::ClipCount => self.clip_count = value,
            Register::ByteSwap => self.byte_swap = value & 1 != 0,
        }
    }

    /// Clocks from one sample to the next.
    #[must_use]
    pub const fn sample_clocks(&self) -> u32 {
        DIVIDERS[(self.control >> 8 & 7) as usize] as u32
    }

    /// A register of the codec itself, for a debugger.
    #[must_use]
    pub const fn codec_register(&self, number: u8) -> u16 {
        self.registers[(number & 7) as usize]
    }

    /// Turns the four bytes of a sample, in the order of the memory, into the
    /// levels of the outputs. `None` when DMA had no sample.
    #[must_use]
    pub fn play(&self, sample: Option<[u8; 4]>) -> Levels {
        let Some([a, b, c, d]) = sample else {
            return Levels::default();
        };
        let sample = if self.byte_swap {
            [i16::from_le_bytes([a, b]), i16::from_le_bytes([c, d])]
        } else {
            [i16::from_be_bytes([a, b]), i16::from_be_bytes([c, d])]
        };
        let output = |mute: u16, register: usize| {
            if self.registers[SWITCHES] & mute != 0 {
                return [0; 2];
            }
            let steps = self.registers[register];
            [
                attenuate(sample[0], steps >> 6),
                attenuate(sample[1], steps),
            ]
        };
        Levels {
            a: output(MUTE_A, OUTPUT_A),
            c: output(MUTE_C, OUTPUT_C),
        }
    }

    /// The four bytes that the input gives to DMA for each sample.
    #[must_use]
    pub const fn record(&self) -> [u8; 4] {
        [0; 4]
    }

    /// Whether the codec can be in this state.
    #[must_use]
    pub fn is_valid(&self) -> bool {
        self.revision < 16
            && self.control & !CONTROL == 0
            && self.command >> 24 == 0
            && self
                .registers
                .as_slice()
                .iter()
                .all(|&value| value < 0x1000)
    }
}

#[expect(
    clippy::cast_possible_truncation,
    reason = "a level of at most 1 keeps the range of the sample"
)]
fn attenuate(sample: i16, steps: u16) -> i16 {
    let level = LEVELS[usize::from(steps & 15)];
    ((i64::from(sample) * i64::from(level) + 0x8000) >> 16) as i16
}
