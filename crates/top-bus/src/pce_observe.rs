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

/// Additional retained facts whose collection can be enabled independently.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum CaptureDetail {
    Timing,
    Instruction,
    ActivePalette,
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
    /// Completion of a deferred device write, after the initiating port
    /// access or DMA beat. The board does not retain the initiating CPU PC.
    StorageWrite {
        storage: StorageByte,
        data: u8,
    },
    Mpr([u8; 8]),
    IrqPins {
        levels: u8,
        changed: u8,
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
    /// The drive delivered a sector: a data sector into its FIFO, or the
    /// first sample pair of a CD-DA sector.
    CdSector {
        lba: u32,
        audio: bool,
    },
    /// The ADPCM decoder consumed one nibble of the byte at `address`.
    AdpcmNibble {
        address: u16,
        nibble: u8,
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
    /// Internal timer request transition. Unlike the external pins, this
    /// latch can change as a CPU phase clocks or performs an I/O write.
    IrqTimer(bool),
    /// A palette data write while the VCE had an active dot at the strobe edge.
    ActivePaletteWrite,
    /// End of a video access's fixed extra CPU cycle. For writes this is
    /// after the strobe, for reads it accompanies the completed transfer.
    VideoWaitEnd {
        seq: u32,
        master_clocks: u8,
    },
    InstructionStart {
        cpu: CpuSample,
        cycle_master_clocks: u8,
    },
    /// The retirement edge and the resulting logical PC. Hardware interrupt
    /// entry, when selected by this instruction, follows this edge.
    InstructionRetired {
        pc: u16,
        opcode: u8,
        next_pc: u16,
    },
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct PceObservation {
    pub at: Time,
    pub fact: PceFact,
}

/// A physical CPU address before the board resolves any mirror or mapper window.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Ord, PartialOrd)]
pub struct BankAddress {
    bank: u8,
    offset: u16,
}

impl BankAddress {
    #[must_use]
    pub const fn new(bank: u8, offset: u16) -> Option<Self> {
        if offset < 0x2000 {
            Some(Self { bank, offset })
        } else {
            None
        }
    }

    #[must_use]
    pub const fn from_physical(address: u32) -> Option<Self> {
        if address < 0x20_0000 {
            Some(Self {
                bank: (address >> 13).to_le_bytes()[0],
                offset: (address & 0x1fff) as u16,
            })
        } else {
            None
        }
    }

    #[must_use]
    pub const fn bank(self) -> u8 {
        self.bank
    }

    #[must_use]
    pub const fn offset(self) -> u16 {
        self.offset
    }

    #[must_use]
    pub const fn physical(self) -> u32 {
        ((self.bank as u32) << 13) | self.offset as u32
    }
}

impl core::fmt::Display for BankAddress {
    fn fmt(&self, out: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        write!(out, "{:02X}:{:04X}", self.bank, self.offset)
    }
}

/// Architectural operands sampled at an instruction or bus probe.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct CpuSample {
    pub a: u8,
    pub x: u8,
    pub y: u8,
    pub s: u8,
    pub p: u8,
    pub pc: u16,
    pub mpr: [u8; 8],
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct AccessSample {
    pub address: Address,
    pub data: Option<u8>,
    pub status: Option<crate::CycleStatus>,
    pub storage: Option<StorageByte>,
}
