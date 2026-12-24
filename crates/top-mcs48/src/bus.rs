// SPDX-License-Identifier: MPL-2.0
//! The board side of the processor: program fetches, external data
//! strobes, ports, the expander and the input pins.
//!
//! [`crate::Mcs48::cycle`] calls these methods during the machine cycle in
//! which the real part drives the corresponding strobe. The crate
//! constants [`crate::SAMPLE_STATES`] and [`crate::EXTERNAL_STATES`], and
//! the `states` arguments, give the position inside the cycle in states of
//! three oscillator periods (note 13).

/// Why a program byte is read.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Fetch {
    /// First byte of an instruction.
    Opcode,
    /// Second byte of a two-byte instruction.
    Operand,
    /// Data read by `MOVP A,@A`, `MOVP3 A,@A` or `JMPP @A`.
    Table,
}

/// Where a program byte comes from.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ProgramSource {
    /// The part's own ROM. No `PSEN` strobe; port 2 keeps its latch.
    Internal,
    /// External program memory: `PSEN` strobes, `BUS` carries address
    /// bits 0–7 and port 2 bits 0–3 carry address bits 8–11 for the
    /// fetch (crate note 9).
    External,
}

/// The two quasi-bidirectional ports.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Port {
    P1,
    P2,
}

/// Operation sent to an 8243 expander on port 2 bits 3–2 (crate note 10).
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ExpanderOp {
    /// `MOVD A,Pp`.
    Read,
    /// `MOVD Pp,A`.
    Write,
    /// `ORLD Pp,A`.
    Or,
    /// `ANLD Pp,A`.
    And,
}

/// Levels of the input pins during one machine cycle.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct Inputs {
    /// Level of T0.
    pub t0: bool,
    /// Level of T1.
    pub t1: bool,
    /// `INT` is asserted (the pin is low).
    pub int_low: bool,
}

/// Everything outside the part.
pub trait Bus {
    /// Returns the pin levels for the machine cycle that is starting, as
    /// they are after [`crate::SAMPLE_STATES`] states. In the second cycle
    /// of `MOVX` and of an expander access this call follows the access.
    fn inputs(&mut self) -> Inputs;

    /// Reads one program byte at a 12-bit address.
    ///
    /// The board supplies the bytes of the internal ROM too, so that the
    /// firmware image has one owner; `source` tells it which strobes the
    /// part drives.
    fn program(&mut self, address: u16, kind: Fetch, source: ProgramSource) -> u8;

    /// `MOVX A,@Ri`: the address is latched from `BUS` by `ALE`, then `RD`
    /// strobes.
    fn read_external(&mut self, address: u8) -> u8;

    /// `MOVX @Ri,A`: the address is latched from `BUS` by `ALE`, then `WR`
    /// strobes with the data.
    fn write_external(&mut self, address: u8, data: u8);

    /// `INS A,BUS`: `RD` strobes without an address phase.
    fn read_bus(&mut self) -> u8;

    /// `OUTL BUS,A`, `ANL BUS,#n`, `ORL BUS,#n`: the `BUS` latch changes
    /// and `WR` strobes, `states` states into the cycle.
    fn write_bus(&mut self, data: u8, states: u8);

    /// Returns the level outside the port pins, all ones where nothing
    /// pulls a line low. The processor ANDs it with its latch.
    fn read_port(&mut self, port: Port) -> u8;

    /// The latch of a port changed, `states` states into the cycle.
    fn write_port(&mut self, port: Port, latch: u8, states: u8);

    /// One access to an 8243 expander port (4 to 7) with a 4-bit value.
    /// Returns the nibble read for [`ExpanderOp::Read`]; the result is
    /// ignored for the other operations.
    fn expander(&mut self, op: ExpanderOp, port: u8, data: u8) -> u8;

    /// `ENT0 CLK` was executed: T0 now outputs the state clock until
    /// reset.
    fn t0_clock_enabled(&mut self) {}
}
