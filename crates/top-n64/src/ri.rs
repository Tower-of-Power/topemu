// SPDX-License-Identifier: MPL-2.0
//! RDRAM interface: the controller of the memory channel (`doc-verified`
//! \[11]). Registers start at `0x0470_0000`, four bytes apart.
//!
//! 1. The channel works once a current value was loaded and the signal
//!    timing in the select register is one of two that work on a console,
//!    [`SELECT_BOOT`] and [`SELECT_ALTERNATE`]. Others crash a console soon.
//!    Here the memory does not answer with them.
//! 2. The current load register is made for writing. A read gives bits of
//!    other registers: the missing-acknowledge error, two ones, the receive
//!    stop bit and the lowest transmit select bit.
//! 3. A write to the error register clears it, and a write to the bank
//!    register marks all banks as closed and dirty.
//!
//! The interface follows the open row of the lower eight banks. That, the
//! refresh and its bank bit, and the unexpected-acknowledge error have no
//! model: they change time, not data.

use top_state::pod_struct;

/// Signal timing that the boot code selects.
pub const SELECT_BOOT: u32 = 0x14;

/// The other signal timing that is known to work.
pub const SELECT_ALTERNATE: u32 = 0x28;

/// Bits of the error register.
pub mod error {
    /// No module acknowledged a request.
    pub const MISSING_ACK: u32 = 1 << 0;
    /// A request was not acknowledged although its row was held to be open.
    pub const UNEXPECTED_NACK: u32 = 1 << 1;
    /// An address from [`super::OVER_RANGE`] on was used.
    pub const OVER_RANGE: u32 = 1 << 2;
}

/// First memory address that sets [`error::OVER_RANGE`], even with memory
/// there.
pub const OVER_RANGE: u32 = 0x0080_0000;

const MODE: u32 = 0;
const CURRENT_LOAD: u32 = 2;
const SELECT: u32 = 3;
const LATENCY: u32 = 5;
const ERROR: u32 = 6;
const BANKS: u32 = 7;

/// Bits that exist, for each register.
const BITS: [u32; 8] = [0xf, 0x7f, 0, 0xff, 0x007f_ffff, 0xf, 7, 0xffff];

/// State of the interface.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Ri {
    registers: [u32; 8],
    /// A current value was loaded since power-up.
    loaded: bool,
}

impl Default for Ri {
    /// Power-up: both clock stops are on and the latency field is full. The
    /// other bits have no documented value and start clear.
    fn default() -> Self {
        let mut registers = [0; 8];
        registers[MODE as usize] = 0xc;
        registers[LATENCY as usize] = 0xf;
        Self {
            registers,
            loaded: false,
        }
    }
}

impl Ri {
    /// The state that the boot code leaves (\[12], "Initialization
    /// Sequence"), with one bit in the refresh register for each module.
    #[must_use]
    pub fn booted(modules: u32) -> Self {
        let refresh = 0x0006_3634 | ((1 << modules) - 1) << 19;
        Self {
            registers: [0xe, 0x40, 0, SELECT_BOOT, refresh, 0xf, 0, 0],
            loaded: true,
        }
    }

    /// Whether requests reach the modules (rule 1).
    #[must_use]
    pub const fn active(&self) -> bool {
        self.loaded
            && matches!(
                self.registers[SELECT as usize],
                SELECT_BOOT | SELECT_ALTERNATE
            )
    }

    /// Reads a register; `address` is any address of the interface.
    #[must_use]
    pub const fn read(&self, address: u32) -> u32 {
        let index = address >> 2 & 7;
        if index == CURRENT_LOAD {
            return self.registers[ERROR as usize] & error::MISSING_ACK
                | 6
                | self.registers[MODE as usize] & 8
                | self.registers[SELECT as usize] & 0x10;
        }
        self.registers[index as usize]
    }

    /// Writes a register; `address` is any address of the interface.
    pub fn write(&mut self, address: u32, value: u32) {
        let index = address >> 2 & 7;
        self.registers[index as usize] = match index {
            ERROR => 0,
            BANKS => 0xff00,
            _ => value & BITS[index as usize],
        };
        self.loaded |= index == CURRENT_LOAD;
    }

    /// Sets bits of the error register.
    pub fn report(&mut self, errors: u32) {
        self.registers[ERROR as usize] |= errors;
    }
}

pod_struct!(Ri { 1 => registers: [u32; 8], 2 => loaded: bool });
