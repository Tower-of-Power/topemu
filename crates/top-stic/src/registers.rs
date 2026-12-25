// SPDX-License-Identifier: MPL-2.0
//! The register file: implemented bits, read-back and the two strobes.

use top_state::{Pod, StateError};

/// Number of register addresses.
pub const REGISTER_COUNT: usize = 0x40;
/// The chip's data path is 14 bits wide.
pub const DATA_MASK: u16 = 0x3fff;

/// First object X register.
pub const OBJECT_X: u8 = 0x00;
/// First object Y register.
pub const OBJECT_Y: u8 = 0x08;
/// First object attribute register.
pub const OBJECT_ATTRIBUTE: u8 = 0x10;
/// First object collision register.
pub const OBJECT_COLLISION: u8 = 0x18;
/// Display enable strobe.
pub const DISPLAY_ENABLE: u8 = 0x20;
/// Mode select strobe.
pub const MODE_SELECT: u8 = 0x21;
/// First colour stack register.
pub const COLOUR_STACK: u8 = 0x28;
/// Border colour register.
pub const BORDER_COLOUR: u8 = 0x2c;
/// Horizontal delay register.
pub const HORIZONTAL_DELAY: u8 = 0x30;
/// Vertical delay register.
pub const VERTICAL_DELAY: u8 = 0x31;
/// Border extension register.
pub const BORDER_EXTENSION: u8 = 0x32;

/// Collision bit: the background.
pub const COLLISION_BACKGROUND: u16 = 1 << 8;
/// Collision bit: the border.
pub const COLLISION_BORDER: u16 = 1 << 9;

/// The bits a register address stores (lib.rs register map).
#[must_use]
pub const fn implemented(index: u8) -> u16 {
    match index & 0x3f {
        0x00..=0x07 => 0x07ff,
        0x08..=0x0f => 0x0fff,
        0x10..=0x17 => 0x3fff,
        0x18..=0x1f => 0x03ff,
        0x28..=0x2c => 0x000f,
        0x30 | 0x31 => 0x0007,
        0x32 => 0x0003,
        _ => 0,
    }
}

/// The bits a write to a register address can set: the stored bits, except
/// that the collision bit of an object with itself is always zero.
#[must_use]
pub const fn writable(index: u8) -> u16 {
    match index & 0x3f {
        0x18..=0x1f => 0x03ff & !(1 << (index & 7)),
        _ => implemented(index),
    }
}

/// The background mode chosen by the access at the mode-select address.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Hash, Pod)]
#[repr(u8)]
pub enum Mode {
    /// Selected by a read.
    ColourStack = 0,
    /// Selected by a write.
    ForegroundBackground = 1,
}

/// The register file and the two latches its strobes set.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Hash, Pod)]
pub struct Registers {
    /// Stored bits of every address. Unimplemented bits are zero here.
    #[id(1)]
    pub raw: [u16; REGISTER_COUNT],
    #[id(2)]
    pub mode: Mode,
    /// The display-enable strobe arrived in the current register window.
    #[id(3)]
    pub display_enable: bool,
}

impl Registers {
    /// Deterministic power-on contents (U-4309).
    pub const COLD: Self = Self {
        raw: [0; REGISTER_COUNT],
        mode: Mode::ColourStack,
        display_enable: false,
    };

    /// A processor write inside the register window. The caller has
    /// checked the window and resolved the address alias.
    pub fn write(&mut self, index: u8, value: u16) {
        let index = index & 0x3f;
        match index {
            DISPLAY_ENABLE => self.display_enable = true,
            MODE_SELECT => self.mode = Mode::ForegroundBackground,
            _ => self.raw[usize::from(index)] = value & writable(index),
        }
    }

    /// A processor read inside the register window. Reading the mode-select
    /// address has a side effect.
    pub fn read(&mut self, index: u8) -> u16 {
        if index & 0x3f == MODE_SELECT {
            self.mode = Mode::ColourStack;
        }
        self.peek(index)
    }

    /// The value a read returns, without side effects: stored bits, and
    /// ones in the unimplemented bits of the 14-bit path (lib.rs note 10).
    #[must_use]
    pub fn peek(&self, index: u8) -> u16 {
        let index = index & 0x3f;
        self.raw[usize::from(index)] | (!implemented(index) & DATA_MASK)
    }

    /// The value the chip drives for a read at `address` in `$00..=$7F`
    /// outside the register window (lib.rs note 10).
    #[must_use]
    pub const fn closed_read(address: u16) -> u16 {
        address & 0x000e
    }

    /// Sets collision bits of object `object` (0..=7). An object never
    /// reports itself.
    pub fn collide(&mut self, object: u8, bits: u16) {
        let object = object & 7;
        let own = 1u16 << object;
        self.raw[usize::from(OBJECT_COLLISION + object)] |= bits & 0x03ff & !own;
    }

    /// Checks the invariants a restored state must satisfy.
    ///
    /// # Errors
    /// Returns [`StateError::InvalidScalar`] when a register holds a bit it
    /// cannot store.
    pub fn validate(&self) -> Result<(), StateError> {
        for index in 0u8..0x40 {
            if self.raw[usize::from(index)] & !writable(index) != 0 {
                return Err(StateError::InvalidScalar);
            }
        }
        Ok(())
    }
}
