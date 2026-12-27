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
//! 6. Either port also takes a keyboard or a one-button mouse through
//!    a passive adapter (secondary [3]). All units share one address
//!    space. A port determines the seed, never the address. See [4] for
//!    the device registers and U-5067 for the limits of these models.
//!
//! # Known unknowns
//!
//! - `U-5066`: address, handler IDs, length of the report, resolution.
//! - `U-5067`: keyboard and mouse variants.
//!
//! # References
//!
//! - \[1] Apple, Pippin technical note on the `AppleJack` controller, as
//!   reproduced on the Pippin page of the Preterhuman wiki.
//! - \[2] `DingusPPC` `82aa59be`, `devices/common/adb/adbapplejack.cpp` and
//!   `adbmouse.cpp`, read for the values; `ClassicMac` has the same ones.
//! - \[3] Pippin research note, `docs/research/pippin/README.md:161-162`.
//! - \[4] `crates/top-adb/src/keyboard.rs:1-45` and
//!   `crates/top-adb/src/mouse.rs:1-30`.

use top_adb::{ADDRESS_MOUSE, Data, Device, Keyboard, Link, Mouse, Outcome, transact};
use top_state::{Pod, file};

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
    Keyboard,
    Mouse,
}

/// Resolution of the one-button mouse.
pub const MOUSE_COUNTS_PER_INCH: u16 = Mouse::COUNTS_PER_INCH;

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

/// The first port layout knew only the original controller.
#[derive(Clone, Copy, Pod)]
struct PortV1 {
    #[id(1)]
    plugged: bool,
    #[id(2)]
    unit: AppleJack,
}

/// A controller port with exactly one active unit when plugged in.
/// The original controller stays at its initial state for other units.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Pod)]
pub(crate) struct Port {
    #[id(1)]
    plugged: bool,
    #[id(2)]
    unit: AppleJack,
    #[id(3)]
    keyboard: Option<Keyboard>,
    #[id(4)]
    mouse: Option<Mouse>,
}

impl Port {
    const fn empty(index: usize) -> Self {
        Self {
            plugged: false,
            unit: AppleJack::new(SEEDS[index]),
            keyboard: None,
            mouse: None,
        }
    }

    pub(crate) fn migrate(prior: file::Prior<'_>, port: &mut Self) -> Result<(), file::Error> {
        let mut old = PortV1 {
            plugged: false,
            unit: port.unit,
        };
        prior.decode(
            &file::Schema {
                tag: *b"PNPT",
                version: 1,
                previous: None,
            },
            &mut old,
        )?;
        *port = Self {
            plugged: old.plugged,
            unit: old.unit,
            keyboard: None,
            mouse: None,
        };
        Ok(())
    }

    const fn kind(&self) -> Unit {
        if !self.plugged {
            Unit::Empty
        } else if self.keyboard.is_some() {
            Unit::Keyboard
        } else if self.mouse.is_some() {
            Unit::Mouse
        } else {
            Unit::AppleJack
        }
    }

    /// Whether the port with this index can have this state.
    pub(crate) fn is_valid(&self, index: usize) -> bool {
        let idle = self.unit == AppleJack::new(SEEDS[index]);
        match (&self.keyboard, &self.mouse) {
            (Some(_), Some(_)) => false,
            (Some(keys), None) => self.plugged && idle && keys.is_valid(),
            (None, Some(mouse)) => self.plugged && idle && mouse.is_valid(),
            (None, None) if self.plugged => self.unit.is_valid(),
            (None, None) => idle,
        }
    }
}

// Only plugged ports participate. Forward the whole Device contract so
// the bus can arbitrate even between different kinds at the same address.
macro_rules! dispatch {
    ($port:ident, $method:ident($($arg:ident),*)) => {
        match $port {
            Port { keyboard: Some(part), .. } => part.$method($($arg),*),
            Port { mouse: Some(part), .. } => part.$method($($arg),*),
            Port { unit, .. } => unit.$method($($arg),*),
        }
    };
}

impl Device for Port {
    fn link(&self) -> &Link {
        dispatch!(self, link())
    }

    fn link_mut(&mut self) -> &mut Link {
        dispatch!(self, link_mut())
    }

    fn reset(&mut self) {
        dispatch!(self, reset());
    }

    fn flush(&mut self) {
        dispatch!(self, flush());
    }

    fn talk(&self, register: u8) -> Option<Data> {
        dispatch!(self, talk(register))
    }

    fn sent(&mut self, register: u8) {
        dispatch!(self, sent(register));
    }

    fn listen(&mut self, register: u8, data: &Data) {
        dispatch!(self, listen(register, data));
    }

    fn wants_service(&self) -> bool {
        dispatch!(self, wants_service())
    }

    fn knows_handler(&self, handler: u8) -> bool {
        dispatch!(self, knows_handler(handler))
    }

    fn activator_pressed(&self) -> bool {
        dispatch!(self, activator_pressed())
    }

    fn self_test(&mut self) {
        dispatch!(self, self_test());
    }
}

/// Both ports, by index from 0.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Ports(pub(crate) [Port; 2]);

impl Ports {
    pub(crate) const fn new() -> Self {
        Self([Port::empty(0), Port::empty(1)])
    }

    fn port(&self, index: usize) -> Option<&Port> {
        self.0.as_slice().get(index)
    }

    /// What stands in a port. `None` for a port that does not exist.
    #[must_use]
    pub fn unit(&self, port: usize) -> Option<Unit> {
        self.port(port).map(Port::kind)
    }

    /// Live address and handler, and whether the unit has a report waiting.
    /// An empty port has no link on the bus.
    #[must_use]
    pub fn link(&self, port: usize) -> Option<(&Link, bool)> {
        let device = self.port(port).filter(|slot| slot.plugged)?;
        Some((device.link(), device.wants_service()))
    }

    /// The switches held on an `AppleJack`.
    #[must_use]
    pub fn switches(&self, port: usize) -> Option<u32> {
        self.port(port)
            .filter(|p| p.kind() == Unit::AppleJack)
            .map(|p| p.unit.held)
    }

    /// Held ADB contacts by seven-bit code, low word first.
    #[must_use]
    pub fn keys(&self, port: usize) -> Option<[u64; 2]> {
        Some(self.port(port)?.keyboard.as_ref()?.held())
    }

    /// The current mouse button level.
    #[must_use]
    pub fn mouse_button(&self, port: usize) -> Option<bool> {
        Some(self.port(port)?.mouse.as_ref()?.pressed())
    }

    /// Repeating the same attachment preserves the device and its link.
    pub(crate) fn plug(&mut self, index: usize, unit: Unit) -> bool {
        let Some(present) = self.unit(index) else {
            return false;
        };
        if present != unit {
            let mut port = Port::empty(index);
            port.plugged = unit != Unit::Empty;
            match unit {
                Unit::Keyboard => port.keyboard = Some(Keyboard::new(SEEDS[index])),
                Unit::Mouse => port.mouse = Some(Mouse::new(SEEDS[index])),
                Unit::Empty | Unit::AppleJack => {}
            }
            self.0[index] = port;
        }
        true
    }

    pub(crate) fn input(&mut self, index: usize, input: Input) -> bool {
        let Some(port) = self
            .0
            .get_mut(index)
            .filter(|p| p.kind() == Unit::AppleJack)
        else {
            return false;
        };
        let unit = &mut port.unit;
        unit.held = input.switches & switch::ALL;
        unit.right = unit.right.saturating_add(input.right);
        unit.down = unit.down.saturating_add(input.down);
        true
    }

    pub(crate) fn set_keys(&mut self, index: usize, down: [u64; 2]) -> bool {
        self.0
            .get_mut(index)
            .and_then(|p| p.keyboard.as_mut())
            .is_some_and(|keyboard| keyboard.set_keys(down))
    }

    pub(crate) fn mouse(&mut self, index: usize, pressed: bool, right: i32, down: i32) -> bool {
        let Some(mouse) = self.0.get_mut(index).and_then(|p| p.mouse.as_mut()) else {
            return false;
        };
        mouse.input(pressed, right, down);
        true
    }

    /// Runs one transaction with the units on the bus.
    pub(crate) fn transact(&mut self, command: u8, data: Option<Data>) -> Outcome {
        let [first, second] = &mut self.0;
        match (first.plugged, second.plugged) {
            (true, true) => transact(&mut self.0, command, data),
            (true, false) => transact(core::slice::from_mut(first), command, data),
            (false, true) => transact(core::slice::from_mut(second), command, data),
            (false, false) => transact::<Port>(&mut [], command, data),
        }
    }
}

#[cfg(test)]
#[path = "applejack_tests.rs"]
mod tests;
