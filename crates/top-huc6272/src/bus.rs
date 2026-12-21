// SPDX-License-Identifier: MPL-2.0
//! Asynchronous SCSI signals between KING and the CD target. See KING note 7.

/// Target phase, with the three asserted phase lines packed as MSG, C/D, I/O.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
#[repr(u8)]
pub enum ScsiPhase {
    /// Target has released BSY.
    #[default]
    BusFree = 8,
    /// Host supplies a data byte.
    DataOut = 0,
    /// Target supplies a data byte.
    DataIn = 1,
    /// Host supplies a command byte.
    Command = 2,
    /// Target supplies a status byte.
    Status = 3,
    /// Host supplies a message byte.
    MessageOut = 6,
    /// Target supplies a message byte.
    MessageIn = 7,
}

impl ScsiPhase {
    /// Asserted MSG, C/D and I/O in the layout used by KING R03.
    #[must_use]
    pub const fn code(self) -> u8 {
        self as u8 & 7
    }
}

/// Initiator-driven signals. True denotes asserted, independent of wire polarity.
#[expect(
    clippy::struct_excessive_bools,
    reason = "RST, SEL, ATN and ACK are independent signal lines"
)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ScsiInitiator {
    pub rst: bool,
    pub sel: bool,
    pub atn: bool,
    pub ack: bool,
    /// Driven DB byte, or high impedance when absent.
    pub data: Option<u8>,
}

/// Target-driven signals, sampled together.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ScsiTarget {
    pub phase: ScsiPhase,
    pub req: bool,
    /// Driven DB byte, or high impedance when absent.
    pub data: Option<u8>,
}

/// Signal-level target boundary. Device clocks and media are supplied separately.
pub trait ScsiBus {
    /// Sample target lines without causing a bus effect.
    fn target(&self) -> ScsiTarget;

    /// Apply initiator lines together and settle the target's handshake response.
    /// Reapplying identical levels must be idempotent.
    fn drive(&mut self, initiator: ScsiInitiator);
}
