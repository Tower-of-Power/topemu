// SPDX-License-Identifier: MPL-2.0
//! Debugger extension of the Atari XEGS.

use alloc::vec::Vec;

use crate::{DebugError, LastWriter, Probe};

/// Debugger methods of the Atari XEGS.
pub trait A8ProbeExt: Probe {
    /// The PIA and the memory map at the current cut. Reading it acknowledges
    /// no interrupt and strobes no mapper.
    ///
    /// # Errors
    /// `Refused` while the debugger is not admitted.
    fn a8_system(&self) -> Result<A8SystemView, DebugError>;
}

/// The PIA and the memory map PORTB and the cartridge select.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct A8SystemView {
    /// Port A, then port B.
    pub pia: [A8PiaPort; 2],
    /// PORTB as the memory mapper senses it. An input pin reads high.
    pub mapping: u8,
    /// The last write to `$D301`, whether it reached the output latch or the
    /// direction register. `None` while last-writer tracking is off.
    pub portb_writer: Option<LastWriter>,
    /// The whole address space in order. SALLY and ANTIC share this map.
    pub ranges: Vec<A8MapRange>,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct A8PiaPort {
    /// What a read of the port address returns now. Bit 2 of `control` clear
    /// selects the direction register instead of the pins.
    pub read: u8,
    /// The output latch.
    pub output: u8,
    /// Data direction. A set bit is an output.
    pub direction: u8,
    pub control: u8,
    pub irq: bool,
}

/// Contiguous addresses that reach one storage.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct A8MapRange {
    pub first: u16,
    pub last: u16,
    pub storage: A8Storage,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum A8Storage {
    Ram,
    Os,
    SelfTest,
    Basic,
    Game,
    /// Cartridge ROM. No bank when the unit drives no single byte of its ROM.
    Cartridge {
        bank: Option<u8>,
    },
    /// The mapper strobes at `$D500–D5FF`.
    CartridgeControl,
    Gtia,
    Pokey,
    Pia,
    Antic,
    Expansion,
}

/// Debugger commands of the Atari XEGS.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum A8Command {}

impl A8Command {
    /// Whether the command is admitted only at a stable pause.
    #[must_use]
    pub const fn requires_pause(&self) -> bool {
        match *self {}
    }

    /// Apply the command to a session that implements the extension.
    ///
    /// # Errors
    /// Forwards the session's debugger admission errors.
    pub fn apply(self, _probe: &mut dyn A8ProbeExt) -> Result<(), DebugError> {
        match self {}
    }
}
