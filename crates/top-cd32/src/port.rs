// SPDX-License-Identifier: MPL-2.0
//! The two controller ports: which side holds each pin at which level.
//!
//! ```text
//! pin  console side                        idle    joystick   mouse   pad
//! 1    Lisa, input                         high    up         V       up
//! 2    Lisa, input                         high    down       H       down
//! 3    Lisa, input                         high    left       VQ      left
//! 4    Lisa, input                         high    right      HQ      right
//! 5    Paula, input or output, capacitor   keeps   third      third   mode
//! 6    CIA-A port A, input or output       high    fire       left    red, clock
//! 7    +5 V
//! 8    ground
//! 9    Paula, input or output, capacitor   keeps   second     right   blue, data
//! ```
//!
//! Port 0 is the connector that the manual calls port 1: `JOY0DAT`,
//! `POT0DAT` and bit 6 of the CIA port. Port 1 uses `JOY1DAT`, `POT1DAT` and
//! bit 7. (Official \[1] chapter 8 and appendix E, crate header.)
//!
//! [`connect`] brings all pins to the levels that both sides give them. The
//! machine calls it after a write to `POTGO` or to CIA-A port A, after a
//! change of a controller, and once in every line.
//!
//! # Behaviour and quirks
//!
//! 1. A switch shorts its pin to ground and wins over an output that is high.
//!    (Consensus \[6] `inputdevice.cpp:3984-4024`; official \[1] for the
//!    switches.)
//! 2. Pin 6 has a pull-up on the console: an open pin reads high. (Official
//!    \[1] chapter 8, "1 means switch open".)
//! 3. Pins 5 and 9 have a capacitor and no pull-up on the console, so an open
//!    pin keeps its level. Software drives them high before it reads a
//!    joystick. (Official \[1] chapter 8.) With nothing connected they read
//!    high only after that. The levels are in [`top_paula::pot`].
//! 4. The mouse pulls its button pins up. (Single source \[6]
//!    `inputdevice.cpp:3957-3963`, which says that mice of other makers may
//!    not.)
//! 5. The pad pulls its mode pin up, so that it is a two-button joystick when
//!    nothing drives the pin. While Paula discharges the capacitors after a
//!    start of the pot counters, the pin is low and the pad shifts.
//!    (Consensus \[5]\[6]; the last sentence is \[6]
//!    `inputdevice.cpp:3900-3912`.)
//! 6. In shift mode the pad leaves pin 6 to the console. Its red button is
//!    then only in the serial data. (Consensus \[5]\[6].)
//!
//! A controller can be changed at any time with [`Port::plug`]. It starts in
//! its idle state. The counts of Lisa stay, but their two lowest bits follow
//! the new pins.
//!
//! # Known unknowns
//!
//! - `U-4930`: the clock edge and the last bits of the pad.
//! - `U-4966`: the time a pin with a capacitor needs to change.
//! - `U-4969`: which controllers pull their button pins up.

#[cfg(test)]
mod tests;

use top_aga::joy::{JoyCounters, PINS_IDLE};
use top_paula::pot::{Outside, Pots};
use top_state::pod_struct;

use crate::mouse::Mouse;
use crate::pad::{Buttons, Pad};

/// [`Port::device`]: nothing connected.
const EMPTY: u8 = 0;
/// [`Port::device`]: a CD32 pad.
const PAD: u8 = 1;
/// [`Port::device`]: a joystick with up to three buttons.
const JOYSTICK: u8 = 2;
/// [`Port::device`]: a mouse with up to three buttons.
const MOUSE: u8 = 3;

/// What can be connected to a port.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Device {
    /// The CD32 pad.
    Pad,
    /// A digital joystick.
    Joystick,
    /// The Amiga mouse.
    Mouse,
}

/// Direction switches of [`Held::directions`], in the order of the pins.
pub mod direction {
    /// Pin 1.
    pub const UP: u8 = 0x01;
    /// Pin 2.
    pub const DOWN: u8 = 0x02;
    /// Pin 3.
    pub const LEFT: u8 = 0x04;
    /// Pin 4.
    pub const RIGHT: u8 = 0x08;
}

/// What the player holds.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Held {
    /// Bits of [`direction`]; not used by a mouse.
    pub directions: u8,
    /// The buttons. A joystick has fire as [`Buttons::RED`], its second
    /// button as [`Buttons::BLUE`] and its third as [`Buttons::YELLOW`]. A
    /// mouse has left, right and middle there.
    pub buttons: Buttons,
}

impl Held {
    /// Nothing.
    pub const NOTHING: Self = Self {
        directions: 0,
        buttons: Buttons(0),
    };

    const fn holds(self, button: u8) -> bool {
        self.buttons.0 & button != 0
    }
}

/// One controller port with the state of the device in it.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Port {
    /// The kind of device, a private number.
    device: u8,
    /// The pad, idle when another device is connected.
    pad: Pad,
    /// The mouse, at rest when another device is connected.
    mouse: Mouse,
}

pod_struct!(Port {
    1 => device: u8 => 0..4,
    2 => pad: Pad,
    3 => mouse: Mouse,
});

impl Port {
    /// The state after reset.
    pub const RESET: Self = Self {
        device: 0,
        pad: Pad::new(),
        mouse: Mouse::RESET,
    };
}

impl Default for Port {
    fn default() -> Self {
        Self::RESET
    }
}

impl Port {
    /// Connects `device`, or leaves the port empty. The device before it is
    /// taken out. Call [`connect`] after it.
    pub fn plug(&mut self, device: Option<Device>) {
        *self = Self {
            device: match device {
                None => EMPTY,
                Some(Device::Pad) => PAD,
                Some(Device::Joystick) => JOYSTICK,
                Some(Device::Mouse) => MOUSE,
            },
            ..Self::default()
        };
    }

    /// The device in the port.
    #[must_use]
    pub const fn device(&self) -> Option<Device> {
        match self.device {
            PAD => Some(Device::Pad),
            JOYSTICK => Some(Device::Joystick),
            MOUSE => Some(Device::Mouse),
            _ => None,
        }
    }

    /// The hand moves the mouse by some counts, right and down positive.
    /// Without a mouse nothing happens.
    pub fn move_mouse(&mut self, movement: [i16; 2]) {
        if self.device == MOUSE {
            self.mouse.push(movement);
        }
    }

    /// The end of a video line. Call [`connect`] after it.
    pub fn line(&mut self) {
        if self.device == MOUSE {
            self.mouse.line();
        }
    }

    /// Levels of pins 1 to 4, bit 0 for pin 1.
    fn direction_pins(&self, held: Held) -> u8 {
        match self.device {
            PAD | JOYSTICK => PINS_IDLE & !held.directions,
            MOUSE => self.mouse.pins(),
            _ => PINS_IDLE,
        }
    }

    /// What the device does to pin 5.
    fn pin_5(&self, held: Held) -> Outside {
        match self.device {
            JOYSTICK | MOUSE if held.holds(Buttons::YELLOW) => Outside::Ground,
            PAD | MOUSE => Outside::PullUp,
            _ => Outside::Open,
        }
    }

    /// The device sees the levels of pin 5 and of the output of the console
    /// on pin 6. Returns the level of pin 6 and what the device does to pin 9.
    fn buttons(&mut self, held: Held, select: bool, fire: Option<bool>) -> (bool, Outside) {
        // The level the console gives pin 6 when no switch closes it.
        let open = fire.unwrap_or(true);
        match self.device {
            PAD => {
                let lines = self.pad.update(held.buttons, select, open);
                let data = if lines.data {
                    Outside::PullUp
                } else {
                    Outside::Ground
                };
                // In shift mode the pad does not hold pin 6 (quirk 6).
                (open && (lines.fire || !select), data)
            }
            JOYSTICK | MOUSE => {
                let second = if held.holds(Buttons::BLUE) {
                    Outside::Ground
                } else if self.device == MOUSE {
                    Outside::PullUp
                } else {
                    Outside::Open
                };
                (open && !held.holds(Buttons::RED), second)
            }
            _ => (open, Outside::Open),
        }
    }
}

/// CIA-A port A as the ports see it.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct CiaPort {
    /// The data register.
    pub data: u8,
    /// The direction register: a set bit is an output.
    pub direction: u8,
}

/// Brings the pins of both ports to their levels: the counters of Lisa and
/// the pot pins of Paula. Returns bits 6 and 7 of CIA-A port A as levels, the
/// other bits zero.
pub fn connect(
    ports: &mut [Port; 2],
    held: [Held; 2],
    cia: CiaPort,
    counters: &mut JoyCounters,
    paula: &mut Pots,
) -> u8 {
    // The pad must see the level of pin 5 before it gives one to pin 9.
    // Pin 9 keeps what it had, until the second step.
    let [first, second] = [0, 1].map(|index| ports[index].pin_5(held[index]));
    let before = paula.levels;
    paula.settle([first, Outside::Open, second, Outside::Open]);
    let select = [paula.levels & 0x01 != 0, paula.levels & 0x04 != 0];
    paula.levels = (paula.levels & 0x05) | (before & 0x0A);

    let mut fire = 0;
    let mut data = [Outside::Open; 2];
    for (index, port) in ports.iter_mut().enumerate() {
        let bit = 0x40 << index;
        let driven = (cia.direction & bit != 0).then_some(cia.data & bit != 0);
        let (level, pin_9) = port.buttons(held[index], select[index], driven);
        if level {
            fire |= bit;
        }
        data[index] = pin_9;
        counters.set_pins(index, port.direction_pins(held[index]));
    }
    paula.settle([first, data[0], second, data[1]]);
    fire
}
