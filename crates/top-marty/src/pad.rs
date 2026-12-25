// SPDX-License-Identifier: MPL-2.0
//! The two pad ports \[1, section 10] (quirks 82 to 84): ports `04D0h` and
//! `04D2h`, the outputs at port `04D6h`, and the units that a player can plug
//! into either of them.
//!
//! A port has four data lines, two trigger lines that go both ways, a common
//! line that the console drives, and nothing else. A held direction or trigger
//! button pulls its line to zero; Zoom is the exception and lets a line go.

use top_state::{Pod, StateError};

pub use mouse::Mouse;

mod mouse;

const PORT_1: u16 = 0x04d0;
const PORT_2: u16 = 0x04d2;
const OUTPUT: u16 = 0x04d6;

/// Bits of a pad port: data lines, trigger lines, common line.
const DATA: u8 = 0x0f;
const TRIGGER_A: u8 = 0x10;
const TRIGGER_B: u8 = 0x20;
const TRIGGERS: u8 = TRIGGER_A | TRIGGER_B;
const COMMON: u8 = 0x40;
/// Always set with a six-button pad (U-4754).
const SIX_BUTTONS: u8 = 0x80;

/// Buttons that the player holds.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Pod)]
pub struct Buttons {
    /// One bit each.
    #[id(1)]
    bits: u16,
}

impl Buttons {
    const fn from_bits(bits: u16) -> Self {
        Self { bits }
    }

    /// Nothing is held.
    pub const NONE: Self = Self::from_bits(0);
    pub const UP: Self = Self::from_bits(0x0001);
    pub const DOWN: Self = Self::from_bits(0x0002);
    pub const LEFT: Self = Self::from_bits(0x0004);
    pub const RIGHT: Self = Self::from_bits(0x0008);
    pub const A: Self = Self::from_bits(0x0010);
    pub const B: Self = Self::from_bits(0x0020);
    pub const RUN: Self = Self::from_bits(0x0040);
    pub const SELECT: Self = Self::from_bits(0x0080);
    /// Console pad only.
    pub const ZOOM: Self = Self::from_bits(0x0100);
    /// Six-button pad only, like the next three.
    pub const C: Self = Self::from_bits(0x0200);
    pub const X: Self = Self::from_bits(0x0400);
    pub const Y: Self = Self::from_bits(0x0800);
    pub const Z: Self = Self::from_bits(0x1000);
    const ALL: u16 = 0x1fff;

    /// Both sets of buttons.
    #[must_use]
    pub const fn with(self, other: Self) -> Self {
        Self::from_bits(self.bits | other.bits)
    }

    /// At least one of these is held.
    #[must_use]
    pub const fn any(self, of: Self) -> bool {
        self.bits & of.bits != 0
    }

    /// Check a loaded copy.
    ///
    /// # Errors
    /// When a bit has no button.
    pub fn validate(self) -> Result<(), StateError> {
        if self.bits & !Self::ALL == 0 {
            Ok(())
        } else {
            Err(StateError::InvalidScalar)
        }
    }

    /// Bits of the four data lines that these four buttons pull to zero, the
    /// first on bit 0.
    fn pulled(self, lines: [Self; 4]) -> u8 {
        (0..4)
            .filter(|&line| self.any(lines[line]))
            .fold(0, |bits, line| bits | 1 << line)
    }

    /// Data lines with the directions. Run and Select close two opposite
    /// directions each.
    fn directions(self) -> u8 {
        DATA & !self.pulled([
            Self::UP.with(Self::SELECT),
            Self::DOWN.with(Self::SELECT),
            Self::LEFT.with(Self::RUN),
            Self::RIGHT.with(Self::RUN),
        ])
    }

    /// Trigger lines with buttons A and B.
    fn triggers(self) -> u8 {
        let a = if self.any(Self::A) { TRIGGER_A } else { 0 };
        let b = if self.any(Self::B) { TRIGGER_B } else { 0 };
        TRIGGERS & !(a | b)
    }
}

/// What is plugged into a pad port.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Unit {
    /// Nothing.
    Empty,
    /// The pad of the console, with Zoom.
    Console(Buttons),
    /// The pad with six buttons: A, B, C, X, Y and Z.
    SixButton(Buttons),
    /// The mouse.
    Mouse(Mouse),
}

impl Unit {
    /// The port's value for the levels that the console drives: the common
    /// line, and the trigger lines in their place.
    fn read(self, common: bool, triggers: u8) -> u8 {
        let returned = if common { COMMON } else { 0 };
        match self {
            Self::Empty => DATA | triggers | returned,
            Self::Console(held) => {
                // Zoom opens the switch that holds the line at zero.
                let zoom = if held.any(Buttons::ZOOM) { returned } else { 0 };
                held.directions() | held.triggers() & triggers | zoom
            }
            Self::SixButton(held) => {
                let data = if common {
                    DATA & !held.pulled([Buttons::Z, Buttons::Y, Buttons::X, Buttons::C])
                } else {
                    held.directions()
                };
                data | held.triggers() | returned | SIX_BUTTONS
            }
            Self::Mouse(mouse) => mouse.data() | mouse.buttons.triggers() & triggers | returned,
        }
    }
}

/// A unit in a state file. What the unit does not have is as in
/// [`Self::EMPTY`].
#[derive(Clone, Copy, Debug, PartialEq, Eq, Pod)]
pub struct UnitState {
    /// The unit, by its place in [`Unit`].
    #[id(1)]
    kind: u8,
    #[id(2)]
    held: Buttons,
    #[id(3)]
    mouse: Mouse,
}

impl UnitState {
    /// An empty port.
    pub const EMPTY: Self = Self {
        kind: 0,
        held: Buttons::NONE,
        mouse: Mouse::IDLE,
    };

    /// The unit of a state at the time `now`.
    ///
    /// # Errors
    /// No unit has the state.
    pub fn unit(self, now: u64) -> Result<Unit, StateError> {
        self.held.validate()?;
        self.mouse.validate(now)?;
        let unit = match self.kind {
            0 => Unit::Empty,
            1 => Unit::Console(self.held),
            2 => Unit::SixButton(self.held),
            3 => Unit::Mouse(self.mouse),
            _ => return Err(StateError::InvalidScalar),
        };
        if Self::from(unit) == self {
            Ok(unit)
        } else {
            Err(StateError::InvalidScalar)
        }
    }
}

impl From<Unit> for UnitState {
    fn from(unit: Unit) -> Self {
        let pad = |kind, held| Self {
            kind,
            held,
            ..Self::EMPTY
        };
        match unit {
            Unit::Empty => Self::EMPTY,
            Unit::Console(held) => pad(1, held),
            Unit::SixButton(held) => pad(2, held),
            Unit::Mouse(mouse) => Self {
                kind: 3,
                mouse,
                ..Self::EMPTY
            },
        }
    }
}

/// The two ports.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PadPorts {
    /// Port `04D6h`: bits 0 and 1 are the trigger lines of the first port, bits
    /// 2 and 3 those of the second, bits 4 and 5 the common lines.
    output: u8,
    /// The units, first port first.
    pub units: [Unit; 2],
}

impl PadPorts {
    /// Outputs after power-on and a reset of the board.
    const RELEASED: u8 = 0x0f;

    /// At power-on, with these units.
    #[must_use]
    pub const fn new(units: [Unit; 2]) -> Self {
        Self {
            output: Self::RELEASED,
            units,
        }
    }

    /// A reset of the board. A processor reset does not come here.
    pub fn reset(&mut self) {
        self.output = Self::RELEASED;
        for unit in &mut self.units {
            if let Unit::Mouse(mouse) = unit {
                mouse.reset();
            }
        }
    }

    /// The last write to port `04D6h`, for the machine state.
    #[must_use]
    pub const fn output(&self) -> u8 {
        self.output
    }

    /// Read a port. It has no effect. Port `04D6h` can only be written.
    #[must_use]
    pub fn read(&self, port: u16) -> u8 {
        let index = match port {
            PORT_1 => 0,
            PORT_2 => 1,
            _ => return 0xff,
        };
        let common = self.output >> (4 + index) & 1 != 0;
        let triggers = (self.output >> (2 * index) & 3) << 4;
        self.units[index].read(common, triggers)
    }

    /// Write a port at this time.
    pub fn write(&mut self, port: u16, value: u8, now: u64) {
        if port != OUTPUT {
            return;
        }
        let changed = self.output ^ value;
        self.output = value;
        for (index, unit) in self.units.iter_mut().enumerate() {
            if let Unit::Mouse(mouse) = unit {
                if changed >> (4 + index) & 1 != 0 {
                    mouse.common_edge(now);
                }
            }
        }
    }

    /// Take the last write from a loaded state. No unit sees an edge.
    pub fn restore(&mut self, output: u8) {
        self.output = output;
    }
}

#[cfg(test)]
mod tests;
