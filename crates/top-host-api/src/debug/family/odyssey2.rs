// SPDX-License-Identifier: MPL-2.0
//! Debugger extension of the Magnavox Odyssey² / Philips Videopac family.
//!
//! The video chip locks its object and grid registers while it shows them, so
//! the memory view reads zeros there. This view has what the chip holds.

use alloc::vec::Vec;

use crate::{DebugError, Probe, Rule};

/// One of the four sprites.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct Odyssey2SpriteView {
    pub x: u8,
    pub y: u8,
    /// Red, green and blue as the session shows them.
    pub rgb: [u8; 3],
    pub double_size: bool,
    /// Every row starts half a pixel later.
    pub shifted: bool,
    /// The shift is inverted in rows 0, 2, 4 and 6.
    pub even_shifted: bool,
    /// Rows from the top. Bit 0 is the left pixel.
    pub shape: [u8; 8],
}

/// One character, alone or in a quad.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct Odyssey2CharacterView {
    pub x: u8,
    pub y: u8,
    /// Position in the character ROM, 9 bits, before the chip adds the line.
    pub pointer: u16,
    pub rgb: [u8; 3],
}

/// The switches of the chip's control register that the picture shows.
#[allow(clippy::struct_excessive_bools)] // Four independent register bits.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct Odyssey2VideoSwitches {
    /// Sprites, characters and quads are on, and their registers locked.
    pub objects: bool,
    /// The grid is on, and its registers locked.
    pub grid: bool,
    pub grid_dots: bool,
    pub grid_fill: bool,
}

/// The sound generator.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct Odyssey2SoundView {
    pub enabled: bool,
    pub noise: bool,
    /// The register shifts every 4 lines, not every 16.
    pub fast: bool,
    pub volume: u8,
    /// Shift register, 24 bits.
    pub shift: u32,
}

/// The video and sound chip at a cut.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct Odyssey2VideoView {
    pub sprites: [Odyssey2SpriteView; 4],
    pub characters: [Odyssey2CharacterView; 12],
    /// Four characters with one position.
    pub quads: [[Odyssey2CharacterView; 4]; 4],
    /// Horizontal grid segments by column. Bit n is line n, from the top.
    pub horizontal: [u16; 9],
    /// Vertical grid segments by grid line. Bit n is row n, from the top.
    pub vertical: [u8; 10],
    pub switches: Odyssey2VideoSwitches,
    pub background: [u8; 3],
    pub grid: [u8; 3],
    pub control: u8,
    /// What a read of the status register would give. The view clears nothing.
    pub status: u8,
    /// Objects whose collisions the chip tests, and those met since the last
    /// read. Bits 0 to 3 are the sprites, 4 the vertical and 5 the horizontal
    /// grid, 6 an external signal and 7 the characters.
    pub collision_mask: u8,
    pub collisions: u8,
    /// The chip asserts its interrupt output.
    pub interrupt: bool,
    pub sound: Odyssey2SoundView,
}

/// What the 8048's timer register counts.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum Odyssey2TimerMode {
    #[default]
    Stopped,
    /// Machine cycles, 32 to a step.
    Cycles,
    /// Falling edges of T1, which has the blanking signals.
    Blanks,
}

/// One level of the 8048's stack.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct Odyssey2StackEntry {
    /// Where the level is in the internal RAM.
    pub ram: u8,
    /// Where a return goes, 12 bits.
    pub address: u16,
    /// Bits 4 to 7 of the program status word that `RETR` brings back.
    pub status: u8,
}

/// The cartridge as the program sees it.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct Odyssey2BankView {
    pub bank: u8,
    pub banks: u8,
    /// Where the next instruction is in the cartridge image. `None` in the
    /// firmware.
    pub next: Option<u32>,
}

/// The Voice between console and cartridge, at the same cut as the 8048.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct Odyssey2VoiceView {
    /// Data bit 5 of the last selected write held the processor in reset.
    pub reset: bool,
    /// High while the load request is inactive, even before a phrase starts.
    pub t0: bool,
    /// Next bit to read on the serial speech bus, as byte address and bit.
    pub address: u16,
    pub bit: u8,
}

/// The 8048 at a cut, beyond its registers.
#[allow(clippy::struct_excessive_bools)] // Independent flip-flops.
#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct Odyssey2ProcessorView {
    /// Working registers R0 to R7 of both banks.
    pub registers: [[u8; 8]; 2],
    pub second_bank: bool,
    /// `JMP` and `CALL` go to the upper half of program memory.
    pub upper_memory: bool,
    /// Levels in use, newest first. All eight in use read as none: the
    /// pointer has three bits.
    pub stack: Vec<Odyssey2StackEntry>,
    pub timer_mode: Odyssey2TimerMode,
    pub timer: u8,
    /// Machine cycles since the last step in the cycle mode. `None` right
    /// after the start.
    pub prescaler: Option<u8>,
    pub timer_flag: bool,
    pub timer_interrupt: bool,
    pub timer_request: bool,
    pub external_interrupt: bool,
    /// The video chip asserts the interrupt input.
    pub external_request: bool,
    pub in_service: bool,
    /// Output latches of ports 1 and 2.
    pub ports: [u8; 2],
    /// Levels on the port 2 pins, where the keyboard answers.
    pub port2_pins: u8,
    /// Present only when the speech module is plugged in.
    pub voice: Option<Odyssey2VoiceView>,
    /// `None` without a cartridge.
    pub cartridge: Option<Odyssey2BankView>,
}

/// A write to a register of the video chip.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct Odyssey2VideoWrite {
    /// Where the beam draws the first half dot with the new value. Lines from
    /// 243 on are below the picture, half dots from 366 on beside it.
    pub line: u16,
    pub half_dot: u16,
    /// The instruction.
    pub pc: Option<u16>,
    /// Register address without its mirrors.
    pub register: u8,
    pub value: u8,
    /// The chip took no notice: objects cannot change while objects are
    /// shown, nor the grid while the grid is.
    pub ignored: bool,
}

/// The writes to the video chip in the present or the last field, and the
/// objects of its picture. A log that was started inside a field has the rest
/// of that field only.
#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct Odyssey2VideoLogView {
    /// Oldest first.
    pub writes: Vec<Odyssey2VideoWrite>,
    /// Half dots of a line.
    pub columns: u16,
    pub lines: u16,
    /// What is lit at each half dot, line by line, with the bits of a
    /// collision register. Zero is the background, or not drawn yet.
    pub classes: Vec<u8>,
}

/// Debugger methods of the Odyssey² family.
pub trait Odyssey2ProbeExt: Probe {
    /// The video and sound chip, read without side effects.
    ///
    /// # Errors
    /// Returns `Unavailable` when the session has no chip to show.
    fn odyssey2_video(&self) -> Result<Odyssey2VideoView, DebugError>;

    /// The log of writes to the video chip. `None` while it is off.
    fn odyssey2_video_log(&self) -> Option<Odyssey2VideoLogView>;

    /// Start or stop that log. Starting forgets the earlier writes.
    ///
    /// # Errors
    /// Returns `Unsupported` when the session cannot observe the chip.
    fn set_odyssey2_video_log(&mut self, on: bool) -> Result<(), DebugError>;

    /// The processor's stack, timer, interrupts and ports, and the bank.
    ///
    /// # Errors
    /// Returns `Unavailable` when the session has no processor to show.
    fn odyssey2_processor(&self) -> Result<Odyssey2ProcessorView, DebugError>;

    /// The rule that stops before the next instruction, in its bank only.
    ///
    /// # Errors
    /// Returns `Unavailable` when that instruction is not in a cartridge.
    fn odyssey2_bank_rule(&self) -> Result<Rule, DebugError>;
}

/// Debugger commands of the Odyssey² family.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum Odyssey2Command {
    /// Start or stop the log of writes to the video chip.
    VideoLog(bool),
}

impl Odyssey2Command {
    /// Whether the command is admitted only at a stable pause.
    #[must_use]
    pub const fn requires_pause(&self) -> bool {
        match self {
            Self::VideoLog(_) => false,
        }
    }

    /// Apply the command to a session that implements the extension.
    ///
    /// # Errors
    /// Forwards the session's debugger admission errors.
    pub fn apply(self, probe: &mut dyn Odyssey2ProbeExt) -> Result<(), DebugError> {
        match self {
            Self::VideoLog(on) => probe.set_odyssey2_video_log(on),
        }
    }
}
