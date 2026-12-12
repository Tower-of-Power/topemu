// SPDX-License-Identifier: MPL-2.0
//! Master, resource, bus, and composition ids.
//!
//! Touch sets follow Fable §2.2 / §2.4 as a static capability table. They are
//! a prototype choice. Same-edge priority among these ids is **not** a
//! hardware result (U-0059).

use crate::tables::{M68K_CLOCK_TICKS, SH2_CLOCK_TICKS, Z80_CLOCK_TICKS};

pub const N_MASTER: usize = 6;
pub const N_BUS: usize = 3;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[repr(u8)]
pub enum MasterId {
    M68k = 0,
    Z80 = 1,
    Sub = 2,
    Sh2M = 3,
    Sh2S = 4,
    Dma = 5,
}

impl MasterId {
    pub const ALL: [MasterId; N_MASTER] = [
        MasterId::M68k,
        MasterId::Z80,
        MasterId::Sub,
        MasterId::Sh2M,
        MasterId::Sh2S,
        MasterId::Dma,
    ];

    pub fn ix(self) -> usize {
        self as u8 as usize
    }

    pub fn from_ix(ix: usize) -> Option<Self> {
        Self::ALL.get(ix).copied()
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[repr(u8)]
pub enum ResourceId {
    MdBus = 0,
    Z80Lines = 1,
    SdramBus = 2,
    Sh2MLines = 3,
    Sh2SLines = 4,
    WordRam = 5,
    GaRegs = 6,
    SubLines = 7,
    /// Present so the review's resource list is representable. The stub models
    /// sub-CPU local PRG work as private, not as traffic on this id.
    PrgRam = 8,
    /// Exact mode only: the collapsed global resource.
    Global = 9,
}

impl ResourceId {
    pub fn from_u8(v: u8) -> Option<Self> {
        Some(match v {
            0 => Self::MdBus,
            1 => Self::Z80Lines,
            2 => Self::SdramBus,
            3 => Self::Sh2MLines,
            4 => Self::Sh2SLines,
            5 => Self::WordRam,
            6 => Self::GaRegs,
            7 => Self::SubLines,
            8 => Self::PrgRam,
            9 => Self::Global,
            _ => return None,
        })
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[repr(u8)]
pub enum BusId {
    Md = 0,
    Sdram = 1,
    Cd = 2,
}

impl BusId {
    pub const ALL: [BusId; N_BUS] = [BusId::Md, BusId::Sdram, BusId::Cd];

    pub fn ix(self) -> usize {
        self as u8 as usize
    }

    pub fn from_u8(v: u8) -> Option<Self> {
        match v {
            0 => Some(Self::Md),
            1 => Some(Self::Sdram),
            2 => Some(Self::Cd),
            _ => None,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[repr(u8)]
pub enum Domain {
    Md = 0,
    Cd = 1,
}

impl Domain {
    pub fn from_u8(v: u8) -> Option<Self> {
        match v {
            0 => Some(Self::Md),
            1 => Some(Self::Cd),
            _ => None,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Composition {
    /// 68000 + Z80 + VDP-DMA stub.
    Md,
    /// Adds both SH-2s.
    Md32x,
    /// Adds the sub-68000 on the nominal CD domain.
    MdMcd,
    /// Five CPUs plus the DMA stub.
    Md32xMcd,
}

impl Composition {
    pub const ALL: [Composition; 4] = [
        Composition::Md,
        Composition::Md32x,
        Composition::MdMcd,
        Composition::Md32xMcd,
    ];

    pub fn name(self) -> &'static str {
        match self {
            Self::Md => "md",
            Self::Md32x => "md+32x",
            Self::MdMcd => "md+mcd",
            Self::Md32xMcd => "md+32x+mcd",
        }
    }

    pub fn has_sh2(self) -> bool {
        matches!(self, Self::Md32x | Self::Md32xMcd)
    }

    pub fn has_cd(self) -> bool {
        matches!(self, Self::MdMcd | Self::Md32xMcd)
    }

    pub fn master_present(self, id: MasterId) -> bool {
        match id {
            MasterId::M68k | MasterId::Z80 | MasterId::Dma => true,
            MasterId::Sub => self.has_cd(),
            MasterId::Sh2M | MasterId::Sh2S => self.has_sh2(),
        }
    }
}

/// Bit `master as u8` is set when that master can touch `resource`.
/// Same table as [`can_touch`].
#[inline(always)]
pub const fn touch_mask(resource: ResourceId) -> u8 {
    match resource {
        ResourceId::MdBus => (1 << 0) | (1 << 1) | (1 << 5),
        ResourceId::Z80Lines => (1 << 0) | (1 << 1),
        ResourceId::SdramBus => (1 << 3) | (1 << 4),
        ResourceId::Sh2MLines => (1 << 0) | (1 << 3),
        ResourceId::Sh2SLines => (1 << 0) | (1 << 4),
        ResourceId::WordRam | ResourceId::GaRegs | ResourceId::SubLines => (1 << 0) | (1 << 2),
        ResourceId::PrgRam => 1 << 2,
        ResourceId::Global => (1 << N_MASTER) - 1,
    }
}

/// Static capability: "can touch", not "next action touches".
/// Absent masters are filtered by the caller.
pub fn can_touch(master: MasterId, resource: ResourceId) -> bool {
    use MasterId::*;
    use ResourceId::*;
    match resource {
        MdBus => matches!(master, M68k | Z80 | Dma),
        Z80Lines => matches!(master, M68k | Z80),
        SdramBus => matches!(master, Sh2M | Sh2S),
        Sh2MLines => matches!(master, M68k | Sh2M),
        Sh2SLines => matches!(master, M68k | Sh2S),
        WordRam | GaRegs | SubLines => matches!(master, M68k | Sub),
        PrgRam => matches!(master, Sub),
        Global => true,
    }
}

pub fn master_domain(id: MasterId) -> Domain {
    match id {
        MasterId::Sub => Domain::Cd,
        _ => Domain::Md,
    }
}

/// Grid quantum in domain edge units. MD edges are Fable ticks.
pub fn master_quantum(id: MasterId) -> u64 {
    match id {
        MasterId::M68k | MasterId::Dma => M68K_CLOCK_TICKS,
        MasterId::Z80 => Z80_CLOCK_TICKS,
        MasterId::Sh2M | MasterId::Sh2S => SH2_CLOCK_TICKS,
        MasterId::Sub => 1,
    }
}

pub fn master_clock_ticks(id: MasterId) -> u64 {
    master_quantum(id)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn touch_mask_matches_can_touch() {
        for resource in [
            ResourceId::MdBus,
            ResourceId::Z80Lines,
            ResourceId::SdramBus,
            ResourceId::Sh2MLines,
            ResourceId::Sh2SLines,
            ResourceId::WordRam,
            ResourceId::GaRegs,
            ResourceId::SubLines,
            ResourceId::PrgRam,
            ResourceId::Global,
        ] {
            let mask = touch_mask(resource);
            for master in MasterId::ALL {
                let bit = ((mask >> master.ix()) & 1) == 1;
                assert_eq!(bit, can_touch(master, resource), "{master:?} {resource:?}");
            }
        }
    }
}
