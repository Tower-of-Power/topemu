// SPDX-License-Identifier: MPL-2.0
//! The console and its run loop. Note numbers refer to the crate header.

use alloc::boxed::Box;

use top_core::av::{PixelCode, SourceId};
use top_gamecom::{
    board::{Board, Elapsed, FirmwareError, SerialPins, Unsupported},
    cartridge::Cartridge,
    input::Inputs,
    profile::Model,
};
use top_sm8521::{
    clock::{MAIN_CLOCK_HZ, SUB_CLOCK_HZ},
    lcd::{COLUMNS, LcdControl, ROWS},
};
use top_time::{GamecomTimebase, Time};

use crate::state::Parameters;

/// Ticks of the machine in one main-oscillator period.
pub const TICKS_PER_PERIOD: u64 = GamecomTimebase::MAIN_PERIOD;
/// Ticks in one second: twice the main oscillator (U-4420).
pub const TICKS_PER_SECOND: u64 = GamecomTimebase::TICKS_PER_SECOND;

// The board's input surface and the chip's scanout must agree, as must
// the reference clock and both oscillators.
const _: () = {
    assert!(COLUMNS == crate::SCREEN_WIDTH as usize && ROWS == crate::SCREEN_HEIGHT as usize);
    assert!(TICKS_PER_SECOND == MAIN_CLOCK_HZ as u64 * TICKS_PER_PERIOD);
    assert!(TICKS_PER_SECOND == SUB_CLOCK_HZ as u64 * GamecomTimebase::SUB_PERIOD);
};

/// Host pacing at the usual LCD settings (note 14), in reference ticks.
pub const NOMINAL_FIELD_TICKS: u64 = {
    let mut lcd = LcdControl::RESET;
    lcd.horizontal = 0x07;
    lcd.vertical = 0x27;
    lcd.line_ticks() as u64 * (lcd.lines() + lcd.blank_lines()) as u64 * TICKS_PER_PERIOD
};

/// Native source of every column on either model (note 14).
pub const LCD_SOURCE: SourceId = SourceId::GamecomLcd;

/// Tag a column from [`Sink::column`] for a native video consumer, in
/// top-to-bottom order. All five levels are driven, including white.
///
/// # Panics
/// Panics if a level is outside the panel's range of 0 through 4.
#[must_use]
pub fn lcd_pixels(levels: &[u8; ROWS]) -> [PixelCode; ROWS] {
    levels.map(|level| {
        assert!(level <= 4);
        PixelCode(LCD_SOURCE.pixel_tag() | u32::from(level))
    })
}

/// What the user supplies. A console starts only with both firmware
/// images; their digests are the caller's to check
/// ([`crate::FIRMWARE`]).
#[derive(Clone, Debug)]
pub struct Media {
    /// The 4 KiB ROM inside the microcomputer.
    pub internal_rom: Box<[u8]>,
    /// The 256 KiB system ROM.
    pub system_rom: Box<[u8]>,
    /// The cartridges, by slot.
    pub cartridges: [Option<Cartridge>; 2],
}

/// Why a console could not be assembled.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum LaunchError {
    /// A firmware image has the wrong length.
    Firmware(FirmwareError),
    /// The model has no slot for the cartridge.
    NoSlot(u8),
    /// The contents for the extended RAM have this wrong length.
    ExtendedRam(usize),
}

/// Receiver of picture, sound and serial output, in ticks since power-on.
/// The calls of one kind come in time order.
pub trait Sink {
    /// The panel drives one column, 0..=199, top to bottom, in grey levels
    /// from 0, the lightest, to 4, the darkest (notes 2 and 3). Use
    /// [`lcd_pixels`] for the tagged [`LCD_SOURCE`] samples.
    fn column(&mut self, tick: u64, column: usize, levels: &[u8; ROWS]);

    /// The picture is complete (note 2).
    fn picture(&mut self, tick: u64) {
        let _ = tick;
    }

    /// The sound output changed, to 0..=[`crate::MAX_LEVEL`].
    fn sound(&mut self, tick: u64, level: u16) {
        let _ = (tick, level);
    }

    /// The console changed its transmit level during a run (note 9).
    /// A timer edge at the end of one step can share a tick with a write
    /// at the start of the next. The last call gives that tick's level.
    /// Sample [`Machine::serial_pins`] on power-on, reset or state load.
    fn serial_tx(&mut self, tick: u64, high: bool) {
        let _ = (tick, high);
    }
}

/// A receiver of nothing.
impl Sink for () {
    fn column(&mut self, _: u64, _: usize, _: &[u8; ROWS]) {}
}

/// A Game.com or a Pocket Pro.
pub struct Machine {
    pub(crate) params: Parameters,
    pub(crate) board: Board,
    /// Ticks since power-on, at a step boundary.
    pub(crate) now: u64,
    /// The sound level the sink was last given.
    pub(crate) level: u16,
}

impl Machine {
    /// Assembles a console and switches it on.
    ///
    /// # Errors
    /// Refuses a firmware image of the wrong length and a cartridge in a
    /// slot that the model does not have.
    pub fn new(model: Model, media: Media) -> Result<Self, LaunchError> {
        Self::new_kept(model, media, None)
    }

    /// Switches on with the console memory from a previous run, or with
    /// zeroed RAM for a new console (note 8).
    ///
    /// # Errors
    /// As for [`Self::new`]. A supplied image must contain exactly
    /// [`crate::EXTENDED_RAM_LEN`] bytes.
    pub fn new_kept(
        model: Model,
        media: Media,
        extended_ram: Option<&[u8]>,
    ) -> Result<Self, LaunchError> {
        let params = Parameters::new(model, &media);
        let mut board = Board::new(model, media.internal_rom, media.system_rom)
            .map_err(LaunchError::Firmware)?;
        for (slot, cartridge) in (0..).zip(media.cartridges) {
            if cartridge.is_some() && !board.set_cartridge(slot, cartridge) {
                return Err(LaunchError::NoSlot(slot));
            }
        }
        if let Some(kept) = extended_ram {
            let ram = &mut board.memory.extended;
            if kept.len() != ram.len() || !ram.write(0, kept) {
                return Err(LaunchError::ExtendedRam(kept.len()));
            }
        }
        Ok(Self {
            params,
            board,
            now: 0,
            level: 0,
        })
    }

    /// The console memory in address order for the next power-on (note 8).
    #[must_use]
    pub fn extended_ram(&self) -> &[u8] {
        self.board.memory.extended.bytes()
    }

    /// The model.
    #[must_use]
    pub const fn model(&self) -> Model {
        self.params.model()
    }

    /// The board, to look at.
    #[must_use]
    pub const fn board(&self) -> &Board {
        &self.board
    }

    /// The time of the step boundary the machine is at.
    #[must_use]
    pub const fn now(&self) -> Time {
        Time::gamecom(self.now)
    }

    /// What the player holds from now on.
    pub fn set_inputs(&mut self, inputs: Inputs) {
        self.board.memory.inputs = inputs;
    }

    /// The logic levels at the serial connector at [`Self::now`].
    #[must_use]
    pub const fn serial_pins(&self) -> SerialPins {
        self.board.serial_pins()
    }

    /// Drive the receive line from this boundary on, or release it with `None`.
    pub fn set_serial_rx(&mut self, drive: Option<bool>) {
        self.board.set_serial_rx(drive);
    }

    /// The reset button. Memory keeps its content and time goes on.
    pub fn reset(&mut self) {
        self.board.reset();
    }

    /// Runs steps until the first boundary at or after `tick` (note 5).
    ///
    /// # Errors
    /// Stops at an instruction that no source explains (note 6). Every
    /// further run stops there too, until a reset.
    pub fn run_until(
        &mut self,
        tick: u64,
        sink: &mut (impl Sink + ?Sized),
    ) -> Result<(), Unsupported> {
        while self.now < tick {
            self.step(self.budget(tick), sink)?;
        }
        Ok(())
    }

    /// Main-oscillator periods from now to a later tick, rounded up.
    pub(crate) fn budget(&self, tick: u64) -> u32 {
        let left = (tick - self.now).div_ceil(TICKS_PER_PERIOD);
        u32::try_from(left).unwrap_or(u32::MAX)
    }

    /// Runs one step of the board and gives what it put out.
    pub(crate) fn step(
        &mut self,
        budget: u32,
        sink: &mut (impl Sink + ?Sized),
    ) -> Result<(), Unsupported> {
        let start = self.now;
        let elapsed = self.step_except_timer0(budget, sink)?;
        if elapsed.main {
            self.timer0(start, elapsed.periods, sink);
        }
        Ok(())
    }

    pub(crate) fn timer0(&mut self, start: u64, periods: u32, sink: &mut (impl Sink + ?Sized)) {
        self.board
            .memory
            .registers
            .run_timer0(periods, |offset, high| {
                sink.serial_tx(start + TICKS_PER_PERIOD * u64::from(offset), high);
            });
    }

    pub(crate) fn step_except_timer0(
        &mut self,
        budget: u32,
        sink: &mut (impl Sink + ?Sized),
    ) -> Result<Elapsed, Unsupported> {
        let start = self.now;
        let waves = self.board.memory.registers.wave_data();
        let elapsed = self
            .board
            .step_except_timer0(budget, |high| sink.serial_tx(start, high))?;
        self.now = start + TICKS_PER_PERIOD * u64::from(elapsed.periods);
        let memory = &mut self.board.memory;

        // A reset takes the output to zero without playing.
        if memory.registers.sound.output() != self.level {
            self.level = memory.registers.sound.output();
            sink.sound(start, self.level);
        }
        let (from, periods) = if elapsed.main {
            (start, elapsed.periods)
        } else {
            (self.now, 0)
        };
        let level = &mut self.level;
        memory.registers.play_from(&waves, periods, |offset, new| {
            *level = new;
            sink.sound(from + TICKS_PER_PERIOD * u64::from(offset), new);
        });

        let lcd = memory.registers.lcd;
        let end = lcd.lines() % (lcd.lines() + lcd.blank_lines());
        for (offset, line) in lcd.begun(periods) {
            let at = from + TICKS_PER_PERIOD * u64::from(offset);
            if line == end {
                sink.picture(at);
            }
            let column = line as usize;
            if line < lcd.lines() && column < COLUMNS {
                sink.column(at, column, &lcd.column(memory.video.bytes(), column));
            }
        }
        Ok(elapsed)
    }
}
