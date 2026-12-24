// SPDX-License-Identifier: MPL-2.0
//! The two controller ports and the `AppleJack`, the controller of the console.
//!
//! # Overview
//!
//! Both ports are on the one desktop bus of the Cuda. The `AppleJack` has a
//! trackball, a direction pad, two triggers and seven further buttons. It acts
//! as a mouse until the driver in the ROM selects the full form. The driver
//! keeps 18 switches (official \[1]); 13 of them are known (reference \[2]).
//!
//! # Register map
//!
//! Address 3 and handler ID `0x01` after a reset; the driver selects handler
//! ID `0x46` for the full form. (Reference \[2], U-5066.)
//!
//! ```text
//! 0  bit 31     left trigger, 0 while pressed
//!    bits 30-24 motion down, signed
//!    bit 23     right trigger, 0 while pressed
//!    bits 22-16 motion to the right, signed
//!    bits 15-0  switches 15 to 0, 0 while pressed: only with handler ID 0x46
//! 1  "appl", counts per inch (300), class 2 (trackball), 2 buttons
//! ```
//!
//! The switches have the numbers in [`switch`]. Four bytes in register 0, the
//! sense of the bits and the numbers 9, 14 and 15 are official (\[1]). The
//! other numbers and register 1 are reference (\[2]). No source has a switch
//! for the numbers 3 to 7; they read 1, released.
//!
//! # Behaviour and quirks
//!
//! 1. The full form always has four bytes (official \[1]). The reference
//!    sends the last two only when a switch has changed (U-5066).
//! 2. The controller answers when the ball has moved or a switch that the
//!    present form carries has changed. A report takes at most 63 counts each
//!    way and leaves the rest for the next one. (Reference \[2].)
//! 3. A Flush drops the motion. The switches are levels, and one that changed
//!    stays to be reported (`choice`). A `SendReset` does the same and counts
//!    every switch as released before, so that one that is held is reported.
//! 4. A trigger is the button that singles out a device (`choice`): Apple
//!    gives the triggers the role of the mouse button.
//! 5. A unit starts with the state of a reset when it is plugged in. The
//!    reset button does not reach it; the ROM sends a `SendReset`.
//!
//! # Known unknowns
//!
//! - `U-5066`: address, handler IDs, length of the report, resolution.
//!
//! # References
//!
//! - \[1] Apple, Pippin technical note on the `AppleJack` controller, as
//!   reproduced on the Pippin page of the Preterhuman wiki.
//! - \[2] `DingusPPC` `82aa59be`, `devices/common/adb/adbapplejack.cpp` and
//!   `adbmouse.cpp`, read for the values; `ClassicMac` has the same ones.

use top_adb::{ADDRESS_MOUSE, Data, Device, Link, Outcome, transact};
use top_state::Pod;

/// Switches of the `AppleJack`, as bits.
pub mod switch {
    pub const SQUARE: u32 = 1 << 0;
    pub const CIRCLE: u32 = 1 << 1;
    pub const TRIANGLE: u32 = 1 << 2;
    /// The button at the top.
    pub const BLUE: u32 = 1 << 8;
    /// The button at the left.
    pub const YELLOW: u32 = 1 << 9;
    pub const UP: u32 = 1 << 10;
    pub const LEFT: u32 = 1 << 11;
    pub const RIGHT: u32 = 1 << 12;
    pub const DOWN: u32 = 1 << 13;
    /// The button at the bottom.
    pub const RED: u32 = 1 << 14;
    /// The button at the right.
    pub const GREEN: u32 = 1 << 15;
    pub const RIGHT_TRIGGER: u32 = 1 << 16;
    pub const LEFT_TRIGGER: u32 = 1 << 17;
    /// Every switch that is known. Bits 3 to 7 have none.
    pub const ALL: u32 = 0x3_FF07;
}

/// Counts of the trackball in one inch.
pub const COUNTS_PER_INCH: u16 = 300;

const TRIGGERS: u32 = switch::LEFT_TRIGGER | switch::RIGHT_TRIGGER;

const MOUSE: u8 = 0x01;
const FULL: u8 = 0x46;

/// The most counts in one report.
const FURTHEST: i32 = 63;

/// Equal seeds would never separate two units on one bus.
const SEEDS: [u16; 2] = [0x5049, 0x4A32];

/// What the player does with a controller.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct Input {
    /// Switches that are held, of [`switch`]. Other bits have no effect.
    pub switches: u32,
    /// Counts since the last input, to the right.
    pub right: i32,
    /// Counts since the last input, down.
    pub down: i32,
}

/// What stands in a controller port.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum Unit {
    #[default]
    Empty,
    AppleJack,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Pod)]
struct AppleJack {
    #[id(1)]
    link: Link,
    #[id(2)]
    held: u32,
    /// The switches as the last report gave them.
    #[id(3)]
    reported: u32,
    /// Counts not reported yet.
    #[id(4)]
    right: i32,
    #[id(5)]
    down: i32,
}

impl AppleJack {
    const fn new(seed: u16) -> Self {
        Self {
            link: Link::new(ADDRESS_MOUSE, MOUSE, seed),
            held: 0,
            reported: 0,
            right: 0,
            down: 0,
        }
    }

    /// The switches that the present form carries.
    const fn carried(&self) -> u32 {
        if self.link.handler == FULL {
            switch::ALL
        } else {
            TRIGGERS
        }
    }

    const fn has_news(&self) -> bool {
        self.right != 0 || self.down != 0 || (self.held ^ self.reported) & self.carried() != 0
    }

    /// One of the first two bytes.
    const fn motion(&self, trigger: u32, counts: i32) -> u8 {
        let released = if self.held & trigger == 0 { 0x80 } else { 0 };
        let [.., low] = step(counts).to_be_bytes();
        released | low & 0x7F
    }

    const fn is_valid(&self) -> bool {
        let [address, handler] = self.link.default;
        address == ADDRESS_MOUSE
            && handler == MOUSE
            && matches!(self.link.handler, MOUSE | FULL)
            && self.link.random != 0
            && (self.held | self.reported) & !switch::ALL == 0
    }
}

/// The part of the counts that goes into the next report.
const fn step(counts: i32) -> i32 {
    if counts > FURTHEST {
        FURTHEST
    } else if counts < -FURTHEST {
        -FURTHEST
    } else {
        counts
    }
}

impl Device for AppleJack {
    fn link(&self) -> &Link {
        &self.link
    }

    fn link_mut(&mut self) -> &mut Link {
        &mut self.link
    }

    fn reset(&mut self) {
        self.flush();
        self.reported = 0;
    }

    fn flush(&mut self) {
        (self.right, self.down) = (0, 0);
    }

    fn talk(&self, register: u8) -> Option<Data> {
        match register {
            0 if self.has_news() => {
                let [high, low] = (!self.held as u16).to_be_bytes();
                let report = [
                    self.motion(switch::LEFT_TRIGGER, self.down),
                    self.motion(switch::RIGHT_TRIGGER, self.right),
                    high,
                    low,
                ];
                let length = if self.link.handler == FULL { 4 } else { 2 };
                Data::new(&report[..length])
            }
            1 => {
                let [high, low] = COUNTS_PER_INCH.to_be_bytes();
                Data::new(&[b'a', b'p', b'p', b'l', high, low, 2, 2])
            }
            _ => None,
        }
    }

    fn sent(&mut self, register: u8) {
        if register == 0 {
            self.right -= step(self.right);
            self.down -= step(self.down);
            let carried = self.carried();
            self.reported = self.reported & !carried | self.held & carried;
        }
    }

    fn listen(&mut self, _: u8, _: &Data) {}

    fn wants_service(&self) -> bool {
        self.has_news()
    }

    fn knows_handler(&self, handler: u8) -> bool {
        matches!(handler, MOUSE | FULL)
    }

    fn activator_pressed(&self) -> bool {
        self.held & TRIGGERS != 0
    }
}

/// A controller port with what stands in it.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Pod)]
pub(crate) struct Port {
    /// Something is plugged in.
    #[id(1)]
    plugged: bool,
    /// In an empty port, a unit nobody has touched.
    #[id(2)]
    unit: AppleJack,
}

impl Port {
    const fn empty(index: usize) -> Self {
        Self {
            plugged: false,
            unit: AppleJack::new(SEEDS[index]),
        }
    }

    /// Whether the port with this index can have this state.
    pub(crate) fn is_valid(&self, index: usize) -> bool {
        if self.plugged {
            self.unit.is_valid()
        } else {
            *self == Self::empty(index)
        }
    }
}

/// Both ports, by index from 0.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Ports(pub(crate) [Port; 2]);

impl Ports {
    pub(crate) const fn new() -> Self {
        Self([Port::empty(0), Port::empty(1)])
    }

    /// What stands in a port. `None` for a port that does not exist.
    #[must_use]
    pub fn unit(&self, port: usize) -> Option<Unit> {
        self.0.as_slice().get(port).map(|port| {
            if port.plugged {
                Unit::AppleJack
            } else {
                Unit::Empty
            }
        })
    }

    /// The switches that are held on the unit in a port.
    #[must_use]
    pub fn switches(&self, port: usize) -> Option<u32> {
        self.0
            .as_slice()
            .get(port)
            .filter(|port| port.plugged)
            .map(|port| port.unit.held)
    }

    /// Takes out what stands in a port and plugs a new unit in. The unit that
    /// is there already stays as it is. Returns `false` for a port that does
    /// not exist.
    pub(crate) fn plug(&mut self, index: usize, unit: Unit) -> bool {
        let Some(present) = self.unit(index) else {
            return false;
        };
        if present != unit {
            self.0[index] = Port {
                plugged: unit == Unit::AppleJack,
                ..Port::empty(index)
            };
        }
        true
    }

    /// Returns `false` for a port without a unit.
    pub(crate) fn input(&mut self, index: usize, input: Input) -> bool {
        let Some(port) = self.0.get_mut(index).filter(|port| port.plugged) else {
            return false;
        };
        let unit = &mut port.unit;
        unit.held = input.switches & switch::ALL;
        unit.right = unit.right.saturating_add(input.right);
        unit.down = unit.down.saturating_add(input.down);
        true
    }

    /// Runs one transaction with the units on the bus.
    pub(crate) fn transact(&mut self, command: u8, data: Option<Data>) -> Outcome {
        let mut units = self
            .0
            .iter_mut()
            .filter(|port| port.plugged)
            .map(|port| &mut port.unit);
        match (units.next(), units.next()) {
            (Some(first), Some(second)) => transact(&mut [first, second], command, data),
            (Some(only), _) => transact(&mut [only], command, data),
            (None, _) => transact::<AppleJack>(&mut [], command, data),
        }
    }
}

#[cfg(test)]
#[path = "applejack_tests.rs"]
mod tests;
