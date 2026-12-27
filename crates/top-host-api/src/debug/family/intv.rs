// SPDX-License-Identifier: MPL-2.0
//! Debugger extension of the Mattel Intellivision family.
//!
//! The video chip keeps the processor out of its registers and of the
//! character memories for most of a frame. This view has what they hold at any
//! time.

use alloc::vec::Vec;

use crate::{DebugError, Probe};

/// Cards in a row of the background.
pub const INTV_COLUMNS: usize = 20;
/// Card rows of the background.
pub const INTV_ROWS: usize = 12;
/// The first card of the character RAM. Smaller numbers are in the ROM.
pub const INTV_FIRST_RAM_CARD: u16 = 256;

/// What a word of the background table shows.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum IntvCell {
    /// A picture of 8 by 8 pixels.
    Card {
        /// Position in [`IntvSticView::cards`].
        card: u16,
        foreground: u8,
        /// The colour stack moves to its next entry before this card.
        advances: bool,
    },
    /// Blocks of 4 by 4 pixels: top left, top right, bottom left, bottom
    /// right. Colour 7 stands for the background colour.
    Squares([u8; 4]),
}

/// A word of the background table.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct IntvCellView {
    pub word: u16,
    pub cell: IntvCell,
    /// Background colour.
    pub background: u8,
}

/// One of the eight moving objects.
#[allow(clippy::struct_excessive_bools)] // Independent register bits.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct IntvObjectView {
    /// Position of the left edge. 8 is the first pixel of the picture, and 0
    /// switches the object off.
    pub x: u8,
    /// Position of the top edge. 8 is the first line of cards.
    pub y: u8,
    pub visible: bool,
    /// Takes part in collisions.
    pub interacts: bool,
    pub double_width: bool,
    /// Scan lines for each row of the picture: 1, 2, 4 or 8.
    pub row_lines: u8,
    pub mirror_x: bool,
    pub mirror_y: bool,
    /// The background covers the object.
    pub behind: bool,
    /// Colour number.
    pub colour: u8,
    /// Position of the upper card in [`IntvSticView::cards`].
    pub card: u16,
    /// Shows this card and the one after it.
    pub tall: bool,
    /// What the object has touched: bits 0 to 7 are the objects, 8 is the
    /// background and 9 the border.
    pub collisions: u16,
}

/// What the processor can reach.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum IntvSticWindow {
    /// The registers and the character memories.
    #[default]
    Registers,
    /// The character memories.
    Graphics,
    /// Neither.
    Display,
}

/// Where the chip is in its frame. Positions are machine cycles since the
/// interrupt request.
#[allow(clippy::struct_excessive_bools)] // Independent latches.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct IntvFrameView {
    pub cycle: u32,
    pub cycles_per_frame: u32,
    pub cycles_per_line: u16,
    pub window: IntvSticWindow,
    /// The registers close here, and the chip decides whether the frame has a
    /// picture.
    pub registers_end: u32,
    /// The character memories close here.
    pub graphics_end: u32,
    /// The chip asks for the bus here, once for each row of cards.
    pub rows: [u32; INTV_ROWS],
    /// Cycles a request for a row lasts.
    pub row_request: u8,
    /// The program asked for a picture in this frame.
    pub requested: bool,
    /// This frame has a picture. False until the registers close.
    pub picture: bool,
    pub interrupt: bool,
    /// Cycles left of the present bus request. Zero without one.
    pub request_left: u8,
    /// The processor gave the bus in time for the present request.
    pub granted: bool,
    /// The row of the picture drawn last.
    pub row: u8,
    /// The row of the background table that comes next. It falls behind the
    /// picture when the processor gives the bus too late.
    pub table_row: u8,
    /// The present entry of the colour stack.
    pub stack_index: u8,
    /// The words of the row drawn last.
    pub words: [u16; INTV_COLUMNS],
}

/// The video chip and what it reads, at a cut.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct IntvSticView {
    /// Red, green and blue by colour number, as the session shows them.
    pub palette: [[u8; 3]; 16],
    /// Every card, one byte for each line with the left pixel in bit 7: 256 of
    /// the character ROM and 64 of the character RAM.
    pub cards: Vec<[u8; 8]>,
    /// The words of the background table, row by row.
    pub cells: Vec<IntvCellView>,
    /// The background of a frame that started now: colour numbers of 160 by 96
    /// pixels, without objects, scrolling and borders.
    pub background: Vec<u8>,
    /// Background words have both colours. Otherwise the background colour
    /// comes from the colour stack.
    pub two_colours: bool,
    pub stack: [u8; 4],
    pub border: u8,
    /// Pixels the picture moves right and down.
    pub delay: [u8; 2],
    /// The border hides the first column and the first row of cards.
    pub extended: [bool; 2],
    pub objects: [IntvObjectView; 8],
    pub frame: IntvFrameView,
}

/// How an AY-3-8914 channel gets its volume level.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum IntvSoundLevel {
    /// Fixed level, 0..=15.
    Fixed(u8),
    /// Envelope generator output, shifted right by `shift` steps (0, 1 or 2).
    Envelope { shift: u8 },
}

impl Default for IntvSoundLevel {
    fn default() -> Self {
        Self::Fixed(0)
    }
}

/// One tone channel of an AY-3-8914 sound chip.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct IntvSoundChannelView {
    /// Raw 12-bit period register (`0..=4095`).
    pub raw_period: u16,
    /// Effective period (`4096` when raw is `0` on the AY-3-8914).
    pub period: u16,
    /// Tone frequency in millihertz.
    pub pitch_millihz: u64,
    /// Tone square wave mixed into this channel.
    pub tone_enabled: bool,
    /// Noise generator mixed into this channel.
    pub noise_enabled: bool,
    /// Current square-wave output level.
    pub tone_high: bool,
    /// Raw 6-bit level register (`R8..R10`).
    pub level_register: u8,
    /// Decoded level source.
    pub level: IntvSoundLevel,
    /// Current digital DAC output (`0..=32_767`).
    pub output: u16,
}

/// State of one AY-3-8914 sound chip.
#[allow(clippy::struct_excessive_bools)] // Independent chip flags.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct IntvPsgView {
    /// Base bus address (`$01F0` on the console board).
    pub base_address: u16,
    /// Input clock rate in hertz.
    pub clock_hz: u32,
    /// Register bytes in machine bus address order (`base + 0..=15`).
    pub registers: [u8; 16],
    /// Channels A, B and C.
    pub channels: [IntvSoundChannelView; 3],
    /// Raw 5-bit noise period (`0..=31`).
    pub noise_raw_period: u8,
    /// Effective noise period (`1..=31`).
    pub noise_period: u8,
    /// Current 17-bit noise LFSR word.
    pub noise_lfsr: u32,
    /// Raw 16-bit envelope period (`R11 | (R12 << 8)`).
    pub envelope_period: u16,
    /// Envelope shape register (`R13`, bits 3:0).
    pub envelope_shape: u8,
    /// Current envelope level (`0..=15`).
    pub envelope_level: u8,
    /// Whether the envelope generator is currently rising.
    pub envelope_rising: bool,
    /// Whether the envelope generator is held.
    pub envelope_holding: bool,
    /// Port A is configured as an output (`R7` bit 6).
    pub port_a_output: bool,
    /// Port B is configured as an output (`R7` bit 7).
    pub port_b_output: bool,
    /// Port A at base + 14, the right controller when configured for input.
    pub port_a: u8,
    /// Port B at base + 15, the left controller when configured for input.
    pub port_b: u8,
    /// Combined channel sum (`0..=98_301`).
    pub mix: u32,
}

/// Sound chips of the Intellivision at a cut.
#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct IntvSoundView {
    /// The console board's AY-3-8914 at `$01F0..$01FF`.
    pub main: IntvPsgView,
    /// The optional ECS AY-3-8917 at `$00F0..$00FF`.
    pub ecs: Option<IntvPsgView>,
}

/// One cut of the optional Intellivoice module.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct IntvSpeechView {
    /// CP1610 status words at `$0080` (command pending) and `$0081` (FIFO full).
    pub ports: [u16; 2],
    /// ALD latch, present only until the sequencer accepts the command.
    pub pending_command: Option<u8>,
    /// No phrase running and no command waiting.
    pub standby: bool,
    /// Serial bus address of the next fetch, in bytes.
    pub address: u16,
    /// Next bit in the addressed byte, or `None` when the FIFO supplies it.
    pub rom_bit: Option<u8>,
    /// Saved serial address while executing a subroutine.
    pub return_address: Option<u16>,
    /// Ten-bit words, oldest first, including any partly consumed word.
    pub fifo: Vec<u16>,
    /// Bits consumed from the first word (0 to 9), zero when empty.
    pub fifo_bit: u8,
    /// SP0256 parameter registers in load order.
    pub parameters: [u8; 16],
    /// Held converter sample before the board mix.
    pub output: i8,
}

/// Debugger methods of the Intellivision family.
pub trait IntvProbeExt: Probe {
    /// The video chip and what it reads, without side effects.
    ///
    /// # Errors
    /// Returns `Unavailable` when the session has no chip to show.
    fn intv_stic(&self) -> Result<IntvSticView, DebugError>;

    /// The sound chips and their registers in bus address order, without side
    /// effects.
    ///
    /// # Errors
    /// Returns `Unavailable` when the session has no chip to show.
    fn intv_sound(&self) -> Result<IntvSoundView, DebugError>;

    /// Whether the console has an Intellivoice, without capturing the FIFO.
    fn intv_speech_attached(&self) -> bool;

    /// Inspect the speech processor and queue without consuming any bits.
    ///
    /// # Errors
    /// Returns [`DebugError::Unavailable`] when the module is absent.
    fn intv_speech(&self) -> Result<IntvSpeechView, DebugError>;
}

/// Debugger commands of the Intellivision family.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum IntvCommand {}

impl IntvCommand {
    /// Whether the command is admitted only at a stable pause.
    #[must_use]
    pub const fn requires_pause(&self) -> bool {
        match *self {}
    }

    /// Apply the command to a session that implements the extension.
    ///
    /// # Errors
    /// Forwards the session's debugger admission errors.
    pub fn apply(self, _probe: &mut dyn IntvProbeExt) -> Result<(), DebugError> {
        match self {}
    }
}
