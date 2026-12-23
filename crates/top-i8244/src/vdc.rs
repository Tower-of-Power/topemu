// SPDX-License-Identifier: MPL-2.0
//! Chip state, register access, raster counters, the outputs to the
//! processor and the sound shifter. Note numbers refer to the crate
//! header.

use top_state::{MemBlock, Pod, StateError, Stateful};

use crate::{
    CHARACTER_ROM_LEN, X_BLANK_FIRST, X_LAST, X_LINE_STEP, Y_HOLD,
    regs::{Register, control, decode, sound, status},
};

/// The two parts. They differ in the raster (overview).
#[derive(Clone, Copy, Debug, Eq, PartialEq, Pod)]
#[repr(u8)]
pub enum Model {
    /// NTSC: 262 lines, 22 in vertical blank.
    I8244 = 0,
    /// PAL: 312 lines, 72 in vertical blank.
    I8245 = 1,
}

impl Model {
    /// Lines per frame (U-4182).
    #[must_use]
    pub const fn lines(self) -> u16 {
        match self {
            Self::I8244 => 262,
            Self::I8245 => 312,
        }
    }

    /// Lines of vertical blank.
    #[must_use]
    pub const fn blank_lines(self) -> u16 {
        match self {
            Self::I8244 => 22,
            Self::I8245 => 72,
        }
    }

    /// Lines outside vertical blank: 240 on both parts.
    #[must_use]
    pub const fn active_lines(self) -> u16 {
        self.lines() - self.blank_lines()
    }
}

/// Contents of the character ROM, supplied by the owner of the chip
/// because the table is not in the documents read (note 9, U-4195).
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct CharacterRom(pub [u8; CHARACTER_ROM_LEN]);

/// Output levels after a clock.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
#[allow(clippy::struct_excessive_bools, reason = "independent output pins")]
pub struct Signals {
    /// The interrupt output is asserted (note 5).
    pub int_low: bool,
    /// Level of the blanking output wired to the processor's T1 (note 4).
    pub t1: bool,
    /// Horizontal blank (provisional window, U-4190).
    pub hblank: bool,
    /// Vertical blank.
    pub vblank: bool,
    /// Sound output level, 0 to 15 (note 7).
    pub sound: u8,
}

/// The complete state of the chip.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Pod)]
#[allow(clippy::struct_excessive_bools, reason = "independent chip latches")]
pub struct Registers {
    #[id(1)]
    pub model: Model,
    /// Object, shape and grid registers as last written, by address.
    /// Addresses with their own field below are not kept here.
    #[id(2)]
    pub file: [u8; 256],
    /// `$A0`.
    #[id(3)]
    pub control: u8,
    /// `$A2` as written: the objects to test.
    #[id(4)]
    pub collision_mask: u8,
    /// `$A2` as read: the objects met in the frame.
    #[id(5)]
    pub collision: u8,
    /// `$A3`.
    #[id(6)]
    pub colour: u8,
    /// Horizontal counter, `$00–$E3`.
    #[id(7)]
    pub x: u8,
    /// Line counter. Line 0 is the first line after vertical blank.
    #[id(8)]
    pub line: u16,
    /// Beam X latched by control b1 going from 1 to 0.
    #[id(9)]
    pub latched_x: u8,
    /// Beam Y latched by control b1 going from 1 to 0.
    #[id(10)]
    pub latched_y: u8,
    /// Sound shift register, 24 bits; `$A7` is the high byte (U-4188).
    #[id(11)]
    pub sound_shift: u32,
    /// `$AA`.
    #[id(12)]
    pub sound_control: u8,
    /// Lines since the last shift.
    #[id(13)]
    pub sound_lines: u8,
    /// Status b3 and the vertical blank interrupt request (note 5).
    #[id(14)]
    pub vblank_flag: bool,
    /// Horizontal blank interrupt request.
    #[id(15)]
    pub line_request: bool,
    /// Status b2 and the sound interrupt request. Never raised yet
    /// (U-4188).
    #[id(16)]
    pub sound_request: bool,
    /// Status b7. Never raised yet (plan ticket VDC4).
    #[id(17)]
    pub overlap: bool,
}

impl Registers {
    /// State at power-on. The documents do not describe one; everything
    /// starts at zero so that a run is reproducible.
    #[must_use]
    pub const fn power_on(model: Model) -> Self {
        Self {
            model,
            file: [0; 256],
            control: 0,
            collision_mask: 0,
            collision: 0,
            colour: 0,
            x: 0,
            line: 0,
            latched_x: 0,
            latched_y: 0,
            sound_shift: 0,
            sound_control: 0,
            sound_lines: 0,
            vblank_flag: false,
            line_request: false,
            sound_request: false,
            overlap: false,
        }
    }
}

/// An 8244 or 8245.
pub struct I8244 {
    model: Model,
    rom: CharacterRom,
    state: Registers,
}

impl I8244 {
    /// Builds a chip in its power-on state.
    #[must_use]
    pub const fn new(model: Model, rom: CharacterRom) -> Self {
        Self {
            model,
            rom,
            state: Registers::power_on(model),
        }
    }

    /// The part this chip models.
    #[must_use]
    pub const fn model(&self) -> Model {
        self.model
    }

    /// The current state.
    #[must_use]
    pub const fn registers(&self) -> &Registers {
        &self.state
    }

    /// The character ROM.
    #[must_use]
    pub const fn character_rom(&self) -> &CharacterRom {
        &self.rom
    }

    /// Replaces the state.
    ///
    /// # Errors
    /// Rejects a state of the other model or one the chip cannot be in.
    pub fn restore(&mut self, state: &Registers) -> Result<(), StateError> {
        Self::validate(state, &self.model)?;
        self.state = *state;
        Ok(())
    }

    /// Advances one chip clock and returns the output levels.
    pub fn clock(&mut self) -> Signals {
        self.state.x = if self.state.x == X_LAST {
            0
        } else {
            self.state.x + 1
        };
        if self.state.x == X_BLANK_FIRST && self.state.control & control::LINE_INTERRUPT != 0 {
            self.state.line_request = true;
        }
        if self.state.x == X_LINE_STEP {
            self.next_line();
        }
        self.signals()
    }

    /// The output levels at the current position.
    #[must_use]
    pub const fn signals(&self) -> Signals {
        let s = &self.state;
        let hblank = s.x >= X_BLANK_FIRST;
        let vblank = s.line >= self.model.active_lines();
        let sound = if s.sound_control & sound::ENABLE != 0 && s.sound_shift & 1 != 0 {
            s.sound_control & sound::VOLUME_MASK
        } else {
            0
        };
        Signals {
            int_low: s.vblank_flag || s.line_request || s.sound_request,
            t1: hblank || vblank,
            hblank,
            vblank,
            sound,
        }
    }

    /// The beam Y register (note 2).
    #[must_use]
    pub fn beam_y(&self) -> u8 {
        if self.state.line >= self.model.active_lines() {
            Y_HOLD
        } else {
            u8::try_from(self.state.line).map_or(Y_HOLD, |line| line.min(Y_HOLD))
        }
    }

    /// Reads a register. Reading the status register releases the
    /// interrupt output (note 5); reading the collision register clears
    /// it (provisional, U-4186).
    pub fn read(&mut self, address: u8) -> u8 {
        let following = self.state.control & control::BEAM_FOLLOW != 0;
        match decode(address) {
            Register::Control => self.state.control,
            Register::Status => {
                let value = self.status();
                self.state.vblank_flag = false;
                self.state.line_request = false;
                self.state.sound_request = false;
                value
            }
            Register::Collision => {
                let value = self.state.collision;
                self.state.collision = 0;
                value
            }
            Register::Colour => self.state.colour,
            Register::BeamY => {
                if following {
                    self.beam_y()
                } else {
                    self.state.latched_y
                }
            }
            Register::BeamX => {
                if following {
                    self.state.x
                } else {
                    self.state.latched_x
                }
            }
            Register::SoundShift(byte) => {
                let [low, middle, high, _] = self.state.sound_shift.to_le_bytes();
                match byte {
                    0 => high,
                    1 => middle,
                    _ => low,
                }
            }
            Register::SoundControl => self.state.sound_control,
            // Locked object registers read back garbage on hardware
            // (U-4184); the stored byte is returned here.
            _ => self.state.file[usize::from(address)],
        }
    }

    /// Writes a register, subject to the write locks (note 1).
    pub fn write(&mut self, address: u8, data: u8) {
        let register = decode(address);
        let current = self.state.control;
        if (register.locked_by_foreground() && current & control::FOREGROUND != 0)
            || (register.locked_by_grid() && current & control::GRID != 0)
        {
            return;
        }
        match register {
            Register::Control => {
                // A change of b1 from 1 to 0 latches the beam position
                // (note 3).
                if current & control::BEAM_FOLLOW != 0 && data & control::BEAM_FOLLOW == 0 {
                    self.state.latched_x = self.state.x;
                    self.state.latched_y = self.beam_y();
                }
                self.state.control = data;
            }
            Register::Collision => self.state.collision_mask = data,
            Register::Colour => self.state.colour = data,
            Register::SoundShift(byte) => {
                let [low, middle, high, _] = self.state.sound_shift.to_le_bytes();
                let bytes = match byte {
                    0 => [low, middle, data, 0],
                    1 => [low, data, high, 0],
                    _ => [data, middle, high, 0],
                };
                self.state.sound_shift = u32::from_le_bytes(bytes);
            }
            Register::SoundControl => self.state.sound_control = data,
            // Read-only and undocumented addresses ignore writes.
            Register::Status | Register::BeamY | Register::BeamX | Register::Unmapped => {}
            _ => self.state.file[usize::from(address)] = data,
        }
    }

    /// The status register (map in the crate header).
    const fn status(&self) -> u8 {
        let s = &self.state;
        let mut value = 0;
        if s.x < X_BLANK_FIRST {
            value |= status::ACTIVE;
        }
        if s.control & control::BEAM_FOLLOW != 0 {
            value |= status::BEAM_FOLLOW;
        }
        if s.sound_request {
            value |= status::SOUND;
        }
        if s.vblank_flag {
            value |= status::VBLANK;
        }
        if s.overlap {
            value |= status::CHARACTER_OVERLAP;
        }
        value
    }

    /// Starts the next line: vertical blank flag and the sound shifter.
    fn next_line(&mut self) {
        let lines = self.model.lines();
        let active = self.model.active_lines();
        let s = &mut self.state;
        s.line = if s.line + 1 >= lines { 0 } else { s.line + 1 };
        if s.line == active {
            s.vblank_flag = true;
        }
        let period = if s.sound_control & sound::FAST == 0 {
            sound::LINES_SLOW
        } else {
            sound::LINES_FAST
        };
        s.sound_lines += 1;
        if s.sound_lines >= period {
            s.sound_lines = 0;
            // Whether the register shifts while sound is disabled is part
            // of U-4188; it does not here.
            if s.sound_control & sound::ENABLE != 0 {
                let out = s.sound_shift & 1;
                s.sound_shift >>= 1;
                if s.sound_control & sound::RECIRCULATE != 0 {
                    s.sound_shift |= out << 23;
                }
            }
        }
    }
}

impl Stateful for I8244 {
    type Scalars = Registers;
    type Config = Model;
    const CHUNK: [u8; 4] = *b"I824";
    const VERSION: u16 = 1;

    fn config(&self) -> &Model {
        &self.model
    }
    fn save_scalars(&self, out: &mut Registers) {
        *out = self.state;
    }
    fn load_scalars(&mut self, src: &Registers) {
        self.state = *src;
    }
    fn blocks<F: FnMut(&MemBlock)>(&self, _f: F) {}
    fn blocks_mut<F: FnMut(&mut MemBlock)>(&mut self, _f: F) {}

    fn validate(s: &Registers, model: &Model) -> Result<(), StateError> {
        if s.model != *model {
            return Err(StateError::Identity);
        }
        if s.x > X_LAST
            || s.line >= model.lines()
            || s.sound_shift & !sound::SHIFT_MASK != 0
            || s.sound_lines >= sound::LINES_SLOW
        {
            return Err(StateError::InvalidScalar);
        }
        Ok(())
    }
}
