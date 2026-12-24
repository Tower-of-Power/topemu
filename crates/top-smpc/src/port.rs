// SPDX-License-Identifier: MPL-2.0
//! The two control ports: what a peripheral is on the wires, and who drives
//! them. The rules are in the crate header, quirks 9 and 10.

use crate::{Smpc, SmpcState};

/// Pin 6 of a port (TH): select output, or the light gun input.
pub const TH: u8 = 0x40;
/// Pin 5 (TR): select or request output.
pub const TR: u8 = 0x20;
/// Pin 4 (TL): acknowledge from the peripheral.
pub const TL: u8 = 0x10;
/// Every pin.
pub const PINS: u8 = 0x7F;

/// A device on the seven signal pins of a control port.
pub trait Peripheral {
    /// The levels that the device puts on the pins. `driven` holds the levels
    /// of the console on the pins in `outputs` and 1 on the others. It is
    /// called for each change, so a device may count edges. The levels it
    /// returns for pins in `outputs` are not used.
    fn pins(&mut self, driven: u8, outputs: u8) -> u8;
}

/// A port with nothing attached: every input is pulled up.
#[derive(Clone, Copy, Debug, Default)]
pub struct Unplugged;

impl Peripheral for Unplugged {
    fn pins(&mut self, _: u8, _: u8) -> u8 {
        PINS
    }
}

/// What is attached to the two control ports. A pair of devices is the usual
/// form: port 1 first, then port 2.
pub trait Ports {
    /// [`Peripheral::pins`] of the device on `port`, 0 for port 1 and 1 for
    /// port 2.
    fn pins(&mut self, port: usize, driven: u8, outputs: u8) -> u8;
}

impl<A: Peripheral, B: Peripheral> Ports for (&mut A, &mut B) {
    fn pins(&mut self, port: usize, driven: u8, outputs: u8) -> u8 {
        if port == 0 {
            self.0.pins(driven, outputs)
        } else {
            self.1.pins(driven, outputs)
        }
    }
}

impl SmpcState {
    /// Put the levels of whoever controls `port` on its pins.
    pub(crate) fn drive(&mut self, port: usize, ports: &mut impl Ports) {
        let (levels, outputs) = if self.iosel >> port & 1 != 0 {
            (self.pdr[port], self.ddr[port])
        } else {
            (self.own_pdr[port], self.own_ddr[port])
        };
        let device = ports.pins(port, (levels | !outputs) & PINS, outputs);
        self.pins[port] = (levels & outputs | device & !outputs) & PINS;
    }
}

impl Smpc {
    /// Ask both devices for their levels again. The board calls it when a
    /// device changes its pins by itself, as a light gun does, or is plugged
    /// in or removed.
    pub fn refresh_ports(&mut self, ports: &mut impl Ports) {
        for port in 0..2 {
            self.state.drive(port, ports);
        }
    }

    /// The external latch signal to the VDP2 and the pad interrupt of the
    /// SCU: pin 6 is low on a port with its EXLE bit set. The counters are
    /// taken when it becomes true.
    #[must_use]
    pub fn external_latch(&self) -> bool {
        let s = &self.state;
        (0..2).any(|port| s.exle >> port & 1 != 0 && s.pins[port] & TH == 0)
    }
}
