// SPDX-License-Identifier: MPL-2.0
use crate::tables::{DECODE, Operation};

/// Addressing and instruction encoding modes from the opcode extract.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mode {
    Imp,
    Acc,
    Imm,
    Zp,
    Zx,
    Zy,
    Abs,
    Ax,
    Ay,
    Ix,
    Zi,
    Iy,
    Iz,
    Izx,
    Ia,
    Iax,
    Ai,
    Axi,
    Rel,
    Zr,
    Blk,
    Pad,
}

/// Generated decode metadata shared with the listing.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Opcode {
    pub mnemonic: &'static str,
    pub mode: Mode,
    pub bytes: u8,
    /// Nominal base cycles including the fetch, before conditional work.
    pub cycles: u8,
    pub documented: bool,
}

#[must_use]
pub const fn opcode(byte: u8) -> Opcode {
    DECODE[byte as usize].opcode
}

#[derive(Clone, Copy)]
pub(crate) struct Decode {
    pub opcode: Opcode,
    pub operation: Operation,
    pub steps: &'static [Step],
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Micro {
    Fetch,
    O0,
    O1,
    O2,
    O3,
    O4,
    O5,
    Dummy,
    SpeedDummy,
    Idle,
    PointerLow,
    PointerHigh,
    ReadData,
    WriteData,
    WriteModified,
    TRead,
    TWrite,
    JumpLow,
    JumpHigh,
    PushPcHigh,
    PushPcLow,
    PushReturnHigh,
    PushReturnLow,
    PushBreak,
    PushInterrupt,
    PushRegister,
    PushX,
    PushY,
    PushA,
    PullRegister,
    PullStatus,
    PullLow,
    PullHigh,
    PullPcHigh,
    PullX,
    PullA,
    PullY,
    VectorLow,
    VectorHigh,
    Strobe,
    BlockRead,
    BlockWrite,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum Guard {
    Always,
    Taken,
    T,
    DecimalNoT,
    DecimalT,
}

#[derive(Clone, Copy)]
pub(crate) struct Step(pub Micro, pub Guard);

impl Micro {
    pub(crate) const fn operand(self) -> Option<usize> {
        match self {
            Self::O0 => Some(0),
            Self::O1 => Some(1),
            Self::O2 => Some(2),
            Self::O3 => Some(3),
            Self::O4 => Some(4),
            Self::O5 => Some(5),
            _ => None,
        }
    }
}
