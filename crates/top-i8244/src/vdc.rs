// SPDX-License-Identifier: MPL-2.0
//! Chip state, register access, raster, the outputs to the processor and
//! the sound shifter. Note numbers refer to the crate header.

use top_state::{MemBlock, Pod, StateError, Stateful};

use crate::{
    CHARACTER_ROM_LEN, Y_HOLD,
    picture::{LineObjects, collisions, dot},
    regs::{Register, canonical, collision, control, decode, sound, status},
};

/// First half dot of horizontal blank (note 4).
pub const HBLANK_START: u16 = 366;
/// Last line of the picture; vertical blank starts inside it (note 4).
pub const LAST_PICTURE_LINE: u16 = 242;
/// First half dot at which status bit 0 reads 1 (note 4).
const ACTIVE_START: u16 = 225;

/// The two parts. They differ in the raster (note 2).
#[derive(Clone, Copy, Debug, Eq, PartialEq, Pod)]
#[repr(u8)]
pub enum Model {
    /// NTSC.
    I8244 = 0,
    /// PAL.
    I8245 = 1,
}

impl Model {
    /// Half dots per line.
    #[must_use]
    pub const fn half_dots(self) -> u16 {
        match self {
            Self::I8244 => 455,
            Self::I8245 => 456,
        }
    }

    /// Lines per frame (U-4182).
    #[must_use]
    pub const fn lines(self) -> u16 {
        match self {
            Self::I8244 => 263,
            Self::I8245 => 313,
        }
    }

    /// First half dot after horizontal blank.
    #[must_use]
    pub const fn hblank_end(self) -> u16 {
        match self {
            Self::I8244 => 453,
            Self::I8245 => 454,
        }
    }

    /// Half dot at which the beam Y register advances, X = `$CE–$CF`.
    #[must_use]
    pub const fn line_step(self) -> u16 {
        match self {
            Self::I8244 => 413,
            Self::I8245 => 414,
        }
    }

    /// Line in which vertical blank ends.
    const fn vblank_end(self) -> u16 {
        match self {
            Self::I8244 => 0,
            Self::I8245 => 312,
        }
    }

    /// Whether a position is inside vertical blank: from one half dot
    /// before horizontal blank of [`LAST_PICTURE_LINE`] to the same place
    /// in the line that ends it.
    #[must_use]
    pub const fn in_vblank(self, line: u16, half_dot: u16) -> bool {
        if line == LAST_PICTURE_LINE {
            return half_dot >= HBLANK_START - 1;
        }
        if line == self.vblank_end() {
            return half_dot < HBLANK_START;
        }
        // Line 0 closes the NTSC frame; the PAL frame has one more line.
        line > LAST_PICTURE_LINE && (self.vblank_end() == 0 || line < self.vblank_end())
    }
}

/// Contents of the character ROM, supplied by the owner of the chip
/// (note 9, U-4195). Bit 7 of a byte is the leftmost dot.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct CharacterRom(pub [u8; CHARACTER_ROM_LEN]);

/// Output levels after a half dot.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
#[allow(clippy::struct_excessive_bools, reason = "independent output pins")]
pub struct Signals {
    /// The interrupt output is asserted (note 5).
    pub int_low: bool,
    /// Level of the blanking output wired to the processor's T1 (note 4).
    pub t1: bool,
    /// Horizontal blank.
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
    /// Object, shape and grid registers by address, without the bits the
    /// chip does not have (note 10). Registers with their own field
    /// below are not kept here.
    #[id(2)]
    pub file: [u8; 256],
    /// `$A0`.
    #[id(3)]
    pub control: u8,
    /// `$A2` as written: the objects to test.
    #[id(4)]
    pub collision_mask: u8,
    /// `$A2` as read: the objects met since the last read.
    #[id(5)]
    pub collision: u8,
    /// `$A3`.
    #[id(6)]
    pub colour: u8,
    /// Position in the line, in half dots.
    #[id(7)]
    pub half_dot: u16,
    /// Line of the frame. Line 0 is the one in which the 8244 leaves
    /// vertical blank.
    #[id(8)]
    pub line: u16,
    /// Beam X latched by control b1 going from 1 to 0.
    #[id(9)]
    pub latched_x: u8,
    /// Beam Y latched by control b1 going from 1 to 0.
    #[id(10)]
    pub latched_y: u8,
    /// Sound shift register, 24 bits; `$A7` is the high byte (note 7).
    #[id(11)]
    pub sound_shift: u32,
    /// `$AA`.
    #[id(12)]
    pub sound_control: u8,
    /// Free-running line count of the sound prescaler.
    #[id(13)]
    pub sound_lines: u8,
    /// Shifts since the last sound service.
    #[id(14)]
    pub sound_shifts: u8,
    /// The prescaler asked for a shift that is still to be done.
    #[id(15)]
    pub sound_pending: bool,
    /// The shift register was written since the last line.
    #[id(16)]
    pub sound_written: bool,
    /// The bit shifted out last.
    #[id(17)]
    pub sound_output: bool,
    /// The interrupt output is asserted (note 5).
    #[id(18)]
    pub interrupt: bool,
    /// The latched status bits: sound, vertical blank and overlap.
    #[id(19)]
    pub status: u8,
    /// Collision classes of the previous half dot (note 11).
    #[id(20)]
    pub previous_classes: u8,
}

/// The status bits that stay set until the register is read.
const LATCHED: u8 =
    status::SOUND | status::VBLANK | status::CHARACTER_OVERLAP | status::EXTERNAL_OVERLAP;

impl Registers {
    /// The level the sound output drives, 0 to 15 (note 7).
    #[must_use]
    pub const fn sound_level(&self) -> u8 {
        if self.sound_control & sound::ENABLE != 0 && self.sound_output {
            self.sound_control & sound::VOLUME_MASK
        } else {
            0
        }
    }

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
            half_dot: 0,
            line: 0,
            latched_x: 0,
            latched_y: 0,
            sound_shift: 0,
            sound_control: 0,
            sound_lines: 0,
            sound_shifts: 0,
            sound_pending: false,
            sound_written: false,
            sound_output: false,
            interrupt: false,
            status: 0,
            previous_classes: 0,
        }
    }
}

/// An 8244 or 8245.
pub struct I8244 {
    model: Model,
    rom: CharacterRom,
    state: Registers,
    objects: LineObjects,
}

impl I8244 {
    /// Builds a chip in its power-on state.
    #[must_use]
    pub const fn new(model: Model, rom: CharacterRom) -> Self {
        Self {
            model,
            rom,
            state: Registers::power_on(model),
            objects: LineObjects::new(),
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
        self.load_scalars(state);
        Ok(())
    }

    /// Advances half a dot (half a chip clock).
    ///
    /// Returns the colour index of the half dot, bit 0 red, bit 1 green,
    /// bit 2 blue, bit 3 bright, or `None` during blanking. The board adds
    /// its luminance line (note 8).
    pub fn half_clock(&mut self) -> Option<u8> {
        self.state.half_dot += 1;
        if self.state.half_dot == self.model.half_dots() {
            self.state.half_dot = 0;
            self.state.line += 1;
            if self.state.line == self.model.lines() {
                self.state.line = 0;
            }
        }
        let (line, half_dot) = (self.state.line, self.state.half_dot);
        if line == LAST_PICTURE_LINE && half_dot == HBLANK_START - 1 {
            self.state.status |= status::VBLANK;
            self.state.interrupt = true;
        }
        if half_dot == HBLANK_START {
            self.sound_line();
        }
        if half_dot >= HBLANK_START || line > LAST_PICTURE_LINE {
            self.state.previous_classes = 0;
            return None;
        }
        self.objects.prepare(&self.state, &self.rom, line);
        let dot = dot(&self.state, &self.objects, half_dot);
        let previous = if half_dot == 0 {
            0
        } else {
            self.state.previous_classes
        };
        if dot.classes != 0 && self.state.collision_mask != 0 {
            self.state.collision |= collisions(self.state.collision_mask, &dot, previous);
        }
        if dot.overlap {
            self.state.status |= status::CHARACTER_OVERLAP;
        }
        self.state.previous_classes = dot.classes;
        Some(dot.colour)
    }

    /// Assert CX for the half dot just evaluated by [`Self::half_clock`]
    /// (note 13). The stored classes include hidden objects.
    pub const fn assert_cx(&mut self) {
        let s = &mut self.state;
        let objects = s.previous_classes;
        if objects & s.collision_mask != 0 {
            s.collision |= collision::EXTERNAL;
        }
        if s.collision_mask & collision::EXTERNAL != 0 {
            s.collision |= objects;
        }
        if objects != 0 && s.control & control::EXTERNAL != 0 {
            s.status |= status::EXTERNAL_OVERLAP;
            s.interrupt = true;
        }
    }

    /// The output levels at the current position.
    #[must_use]
    pub const fn signals(&self) -> Signals {
        let s = &self.state;
        let hblank = s.half_dot >= HBLANK_START && s.half_dot < self.model.hblank_end();
        let vblank = self.model.in_vblank(s.line, s.half_dot);
        Signals {
            int_low: s.interrupt,
            t1: hblank || vblank,
            hblank,
            vblank,
            sound: s.sound_level(),
        }
    }

    /// The beam Y register while it follows (note 2).
    #[must_use]
    pub fn beam_y(&self) -> u8 {
        let s = &self.state;
        // Line 0 still shows the end of vertical blank until its own
        // horizontal blank.
        let line = if s.line == 0 && s.half_dot < HBLANK_START {
            self.model.lines()
        } else {
            s.line
        };
        let line = line + u16::from(s.half_dot >= self.model.line_step());
        u8::try_from(line).map_or(Y_HOLD, |line| line.min(Y_HOLD))
    }

    /// The beam X register while it follows: whole dots.
    #[must_use]
    pub fn beam_x(&self) -> u8 {
        // Fewer than 512 half dots per line, so the shift fits.
        (self.state.half_dot >> 1).to_le_bytes()[0]
    }

    /// What [`I8244::read`] returns, without its side effects.
    #[must_use]
    pub fn peek(&self, address: u8) -> u8 {
        let s = &self.state;
        let following = s.control & control::BEAM_FOLLOW != 0;
        let register = decode(address);
        if self.locked(register) {
            return 0;
        }
        match register {
            Register::Control => s.control,
            Register::Status => self.status(),
            Register::Collision => s.collision,
            Register::BeamY if following => self.beam_y(),
            Register::BeamY => s.latched_y,
            Register::BeamX if following => self.beam_x(),
            Register::BeamX => s.latched_x,
            Register::SoundControl => s.sound_control,
            // Write-only registers (note 10).
            Register::Colour
            | Register::SoundShift(_)
            | Register::Sprite { field: 2, .. }
            | Register::Unmapped => 0,
            _ => s.file[usize::from(canonical(address))],
        }
    }

    /// Reads a register. Reading the status register releases the
    /// interrupt output and clears the latched bits (note 5); reading the
    /// collision register clears it (note 11).
    pub fn read(&mut self, address: u8) -> u8 {
        let value = self.peek(address);
        match decode(address) {
            Register::Status => {
                self.state.interrupt = false;
                self.state.status = 0;
            }
            Register::Collision => self.state.collision = 0,
            _ => {}
        }
        value
    }

    /// Whether the control register locks a register (note 1).
    const fn locked(&self, register: Register) -> bool {
        (register.locked_by_foreground() && self.state.control & control::FOREGROUND != 0)
            || (register.locked_by_grid() && self.state.control & control::GRID != 0)
    }

    /// Writes a register, subject to the locks (note 1). The next half
    /// dot is the first one drawn with the new value (U-4191).
    pub fn write(&mut self, address: u8, data: u8) {
        let register = decode(address);
        if self.locked(register) {
            return;
        }
        let file = usize::from(canonical(address));
        match register {
            Register::Control => {
                // A change of b1 from 1 to 0 latches the beam position
                // (note 3).
                if self.state.control & control::BEAM_FOLLOW != 0
                    && data & control::BEAM_FOLLOW == 0
                {
                    self.state.latched_x = self.beam_x();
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
                self.state.sound_written = true;
            }
            Register::SoundControl => self.state.sound_control = data & !sound::RECIRCULATE,
            // Read-only, unused and undocumented addresses.
            Register::Status
            | Register::BeamY
            | Register::BeamX
            | Register::Sprite { field: 3, .. }
            | Register::Unmapped => return,
            // Bits the chip does not have read back as 0 (note 10).
            Register::Character { field: 0, .. } | Register::Quad { field: 0, .. } => {
                self.state.file[file] = data & !1;
            }
            Register::Character { field: 3, .. } | Register::Quad { field: 3, .. } => {
                self.state.file[file] = data & 0x0f;
            }
            Register::GridHorizontalNinth(_) => self.state.file[file] = data & 1,
            _ => self.state.file[file] = data,
        }
        self.objects.invalidate();
    }

    /// The status register (map in the crate header).
    fn status(&self) -> u8 {
        let s = &self.state;
        let mut value = s.status | (s.control & control::BEAM_FOLLOW);
        if (ACTIVE_START..self.model.line_step()).contains(&s.half_dot)
            && u16::from(self.beam_y()) <= LAST_PICTURE_LINE
        {
            value |= status::ACTIVE;
        }
        value
    }

    /// The sound shifter, once per line at the start of horizontal blank
    /// (note 7).
    const fn sound_line(&mut self) {
        let s = &mut self.state;
        s.sound_lines = s.sound_lines.wrapping_add(1);
        let period = if s.sound_control & sound::FAST == 0 {
            sound::LINES_SLOW
        } else {
            sound::LINES_FAST
        };
        if s.sound_lines & (period - 1) == 0 {
            s.sound_pending = true;
        }
        if s.sound_written {
            // A write holds a due shift back to the next line and starts
            // a new count of 24.
            s.sound_written = false;
            s.sound_shifts = 0;
            return;
        }
        if !s.sound_pending {
            return;
        }
        s.sound_pending = false;
        let before = s.sound_shift;
        let mut feedback = before & 1;
        s.sound_output = feedback != 0;
        let mut shifted = before >> 1;
        if s.sound_control & sound::NOISE != 0 {
            // The register becomes a 16-bit generator with taps on bits
            // 0 and 5.
            feedback ^= (before >> 5) & 1;
            shifted = (shifted & !(1 << 15)) | (feedback << 15);
        }
        s.sound_shift = shifted | (feedback << 23);
        s.sound_shifts += 1;
        if s.sound_shifts == sound::SHIFTS_PER_SERVICE {
            s.sound_shifts = 0;
            if s.control & control::SOUND_INTERRUPT != 0 {
                s.status |= status::SOUND;
                s.interrupt = true;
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
        self.objects.invalidate();
    }
    fn blocks<F: FnMut(&MemBlock)>(&self, _f: F) {}
    fn blocks_mut<F: FnMut(&mut MemBlock)>(&mut self, _f: F) {}

    fn validate(s: &Registers, model: &Model) -> Result<(), StateError> {
        if s.model != *model {
            return Err(StateError::Identity);
        }
        if s.half_dot >= model.half_dots()
            || s.line >= model.lines()
            || s.sound_shift & !sound::SHIFT_MASK != 0
            || s.sound_control & sound::RECIRCULATE != 0
            || s.sound_shifts >= sound::SHIFTS_PER_SERVICE
            || s.status & !LATCHED != 0
        {
            return Err(StateError::InvalidScalar);
        }
        Ok(())
    }
}
