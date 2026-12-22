// SPDX-License-Identifier: MPL-2.0
//! PC Engine board facts, on the reference grid of ADR-0033.

use top_state::MemId;
use top_time::Time;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct StorageByte {
    pub id: MemId,
    pub offset: u32,
    pub lane: u8,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum AccessRole {
    Opcode,
    Operand,
    Dummy,
    Data,
    Stack,
    Vector,
    ResetVector,
    BlockRead,
    BlockWrite,
    St,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Address {
    Mapped { logical: u16, physical: u32 },
    St(u8),
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum TransferPhase {
    Request,
    Retry,
    Strobe {
        data: u8,
        open_bus: bool,
        storage: Option<StorageByte>,
    },
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum PceFact {
    Transfer {
        seq: u32,
        address: Address,
        role: AccessRole,
        write: bool,
        phase: TransferPhase,
    },
    Mpr([u8; 8]),
    IrqPins {
        levels: u8,
    },
    IrqSample {
        raw: u8,
        masked: u8,
    },
    IrqAccept,
    Handler {
        vector: u16,
        pc: u16,
    },
    Raster {
        field: u64,
        line: u16,
    },
    ControllerPins(u8),
    Host {
        ordinal: u64,
        buttons: Option<u8>,
    },
    /// A port topology admitted a device change. `code` and `data` are the
    /// `PCIO` v2 event encoding, `motion` the mouse delta.
    Device {
        ordinal: u64,
        slot: u8,
        code: u8,
        data: u16,
        motion: [i16; 2],
    },
    Reset,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct PceObservation {
    pub at: Time,
    pub fact: PceFact,
}
