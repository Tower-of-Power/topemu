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

/// Circuit that requested a local VDC memory transfer.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum VideoOwner {
    Display,
    CpuPort,
    VramDma,
    SatbDma,
}

/// What a raster viewer needs from one VDC when a line starts. `line` in the
/// matching `Raster` fact is the VCE line.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct VdcLine {
    /// The raster counter before the comparator's `$40` bias.
    pub relative: u16,
    /// The RCR, CR, BXR and BYR registers.
    pub rcr: u16,
    pub cr: u16,
    pub bxr: u16,
    pub byr: u16,
    /// The vertical display phase is active.
    pub display: bool,
    /// Burst mode is latched.
    pub burst: bool,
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
    /// Registers and display state of one VDC (0 or 1) at the start of a
    /// line, after the matching `Raster` fact.
    VdcLine {
        chip: u8,
        line: VdcLine,
    },
    /// Completed transfer on the single VDC word bus. Absent storage denotes
    /// an unpopulated address. A populated write covers both byte lanes.
    VideoBus {
        owner: VideoOwner,
        address: u16,
        word: u16,
        write: bool,
        storage: Option<MemId>,
    },
    /// VDC status bits newly latched since the preceding master edge.
    VideoStatus(u8),
    /// Newly set status bits on the second VDC.
    VideoStatus1(u8),
    /// Clock select and colorburst control after a VCE control strobe.
    VceControl(u8),
    ControllerPins(u8),
    Host {
        ordinal: u64,
        buttons: Option<u8>,
    },
    Reset,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct PceObservation {
    pub at: Time,
    pub fact: PceFact,
}
