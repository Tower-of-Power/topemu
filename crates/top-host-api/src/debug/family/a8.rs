// SPDX-License-Identifier: MPL-2.0
//! Debugger extension of the Atari XEGS.

use alloc::vec::Vec;

use crate::{DebugError, LastWriter, Probe, Time};

/// Debugger methods of the Atari XEGS.
pub trait A8ProbeExt: Probe {
    /// The PIA and the memory map at the current cut. Reading it acknowledges
    /// no interrupt and strobes no mapper.
    ///
    /// # Errors
    /// `Refused` while the debugger is not admitted.
    fn a8_system(&self) -> Result<A8SystemView, DebugError>;

    /// Whether the guest-fault detectors run.
    fn a8_faults_tracking(&self) -> bool;

    /// Start or stop the detectors. Stopping drops the findings.
    ///
    /// # Errors
    /// `Refused` while the debugger is not admitted.
    fn set_a8_faults(&mut self, enabled: bool) -> Result<(), DebugError>;

    /// The findings so far.
    ///
    /// # Errors
    /// `Unavailable` when the detectors are off.
    fn a8_faults_view(&self) -> Result<A8FaultsView, DebugError>;

    /// Drop the findings and keep the detectors running.
    ///
    /// # Errors
    /// `Unavailable` when the detectors are off.
    fn clear_a8_faults(&mut self) -> Result<(), DebugError>;
}

/// A guest-fault rule of the Atari XEGS.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum A8FaultKind {
    /// A write to an address where the OS ROM covers the DRAM.
    OsRomWrite,
    /// SALLY started a `JAM` opcode and halted.
    Jam,
}

impl A8FaultKind {
    /// A stable identifier for logs and prompts.
    #[must_use]
    pub const fn id(self) -> &'static str {
        match self {
            Self::OsRomWrite => "a8-os-rom-write",
            Self::Jam => "a8-jam",
        }
    }

    /// The spec statement behind the rule.
    #[must_use]
    pub const fn evidence(self) -> &'static str {
        match self {
            Self::OsRomWrite => {
                "XEGS memory map: PORTB bit 0 maps the OS ROM at $C000-$CFFF and \
                 $D800-$FFFF, and bit 7 clear adds the self-test window at $5000-$57FF. \
                 A write there reaches neither the ROM nor the DRAM below it."
            }
            Self::Jam => {
                "6502 opcode table: the twelve JAM encodings stop SALLY until a reset. \
                 No interrupt resumes it."
            }
        }
    }
}

/// One rule's finding since the detectors started or were last cleared.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct A8Finding {
    pub kind: A8FaultKind,
    pub first: Time,
    pub last: Time,
    pub count: u64,
    /// The instruction of the first occurrence, when known.
    pub pc: Option<u16>,
    /// The address written, or the address of the opcode.
    pub address: u16,
    /// The byte written, or the opcode.
    pub value: u8,
}

/// What the detectors found.
#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct A8FaultsView {
    pub found: Vec<A8Finding>,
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
pub enum A8Command {
    /// Start or stop the guest-fault detectors.
    Faults(bool),
    ClearFaults,
}

impl A8Command {
    /// Whether the command is admitted only at a stable pause. Neither
    /// command needs one.
    #[must_use]
    pub const fn requires_pause(&self) -> bool {
        match self {
            Self::Faults(_) | Self::ClearFaults => false,
        }
    }

    /// Apply the command to a session that implements the extension.
    ///
    /// # Errors
    /// Forwards the session's debugger admission errors.
    pub fn apply(self, probe: &mut dyn A8ProbeExt) -> Result<(), DebugError> {
        match self {
            Self::Faults(enabled) => probe.set_a8_faults(enabled),
            Self::ClearFaults => probe.clear_a8_faults(),
        }
    }
}
