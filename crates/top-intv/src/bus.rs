// SPDX-License-Identifier: MPL-2.0
//! The shared address latch, driven by the processor's bus phases.
//!
//! Each real device keeps its own latch; they all hold the same value, so
//! the board models one.

use top_cp1610::Phase;
use top_state::Pod;

/// What the devices must do in a machine cycle.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Hash)]
pub enum Access {
    /// Nothing is read or stored.
    None,
    /// The device at this address drives the bus. Report the value with
    /// [`Latch::finish`].
    Read(u16),
    /// The device at `address` stores `data`.
    Write { address: u16, data: u16 },
    /// The board drives the reset or interrupt address. Report it with
    /// [`Latch::finish`].
    Vector,
}

/// The address latch and the last value on the bus.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Hash, Pod)]
pub struct Latch {
    #[id(1)]
    pub address: u16,
    /// The value most recently driven by anyone.
    #[id(2)]
    pub data: u16,
    #[id(3)]
    pub phase: Phase,
}

impl Latch {
    /// The latch before the first cycle.
    pub const COLD: Self = Self {
        address: 0,
        data: 0,
        phase: Phase::Nact,
    };

    /// Starts one machine cycle. `driven` is the processor's value in a
    /// phase it drives.
    pub fn begin(&mut self, phase: Phase, driven: u16) -> Access {
        self.phase = phase;
        match phase {
            Phase::Nact => Access::None,
            Phase::Bar | Phase::Intak => {
                self.address = driven;
                self.data = driven;
                Access::None
            }
            Phase::Adar | Phase::Dtb => Access::Read(self.address),
            Phase::Dw => {
                self.data = driven;
                Access::None
            }
            Phase::Dws => {
                self.data = driven;
                Access::Write {
                    address: self.address,
                    data: driven,
                }
            }
            Phase::Iab => Access::Vector,
        }
    }

    /// Ends a cycle in which a device or the board drove `value`. In the
    /// `Adar` phase the value becomes the new address.
    pub fn finish(&mut self, value: u16) {
        self.data = value;
        if self.phase == Phase::Adar {
            self.address = value;
        }
    }
}
