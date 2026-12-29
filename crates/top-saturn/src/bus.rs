// SPDX-License-Identifier: MPL-2.0
//! Routing of processor accesses: how a wide access is split for a 16-bit
//! device, how long the processor waits, and what a read returns where no
//! device answers. The decode itself is in [`crate::map`].
//!
//! 1. **Halves.** The boot ROM side of the CPU bus and everything behind the
//!    SCU but its registers are 16 bits wide. A long access is two halves, the
//!    upper one first. A read behind the SCU always takes both halves of the
//!    long word, whatever its size, and the processor picks its lanes. Writes
//!    take only the halves they need.
//! 2. **CD block.** In the upper half of CS2 only the first read reaches
//!    the device. The lower mirror passes both reads, so a long access to
//!    the transfer port takes two successive words. Single-source \[5], U-4801.
//! 3. **Write buffer.** A write to the B-bus ends for the processor after two
//!    cycles. The device takes longer, and the next B-bus access waits for
//!    it.
//! 4. **Work RAM high.** A write likewise ends early and delays the next
//!    access to that RAM.
//! 5. **A-bus.** CS0 and CS1 take their wait numbers from the A-bus set
//!    register of the SCU.
//!
//! All of it and every number in [`cost`] is a reading of reference 5 of the
//! crate header; the A-bus fields are official (SCU manual, A-bus set
//! register). Costs are in cycles of the system clock and are what an access
//! of a processor takes. A change of the processor on the bus is U-4803.
//!
//! 6. **DMA.** What the SCU waits for in a DMA is [`dma_cost`]. The two sides
//!    of a unit overlap, so the longer one counts (U-4831).

use crate::map::Region;

/// Size of an access.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Width {
    Byte,
    Word,
    Long,
}

/// One access of a processor.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Access {
    /// Aligned to `width`.
    pub address: u32,
    pub width: Width,
    pub write: bool,
}

impl Access {
    #[must_use]
    pub const fn read(address: u32, width: Width) -> Self {
        Self {
            address,
            width,
            write: false,
        }
    }

    #[must_use]
    pub const fn write(address: u32, width: Width) -> Self {
        Self {
            address,
            width,
            write: true,
        }
    }
}

/// The cost table, in cycles of the system clock.
pub mod cost {
    /// Each half of an access to the boot ROM, the backup RAM or the two
    /// signal areas.
    pub const SLOW: u32 = 8;
    /// Each half of an access to the work RAM low window.
    pub const WORK_RAM_LOW: u32 = 7;
    /// Each half of an access to the rest of the first chip select.
    pub const UNMAPPED: u32 = 4;
    /// The SMPC answers within the cycle that the processor counts itself.
    pub const SMPC: u32 = 0;
    pub const WORK_RAM_HIGH_READ: u32 = 7;
    pub const WORK_RAM_HIGH_WRITE: u32 = 2;
    /// How long the RAM is busy after a write.
    pub const WORK_RAM_HIGH_BUSY: u32 = 2;
    pub const SCU_READ: u32 = 8;
    pub const SCU_WRITE: u32 = 4;
    /// A gap behind the SCU, whole access.
    pub const GAP_READ: u32 = 7;
    pub const GAP_WRITE: u32 = 4;
    /// Each half of an access to the CD block.
    pub const CD_BLOCK: u32 = 8;
    /// An access to CS0 or CS1 with all wait numbers 0.
    pub const A_BUS: u32 = 5;
    /// A further half in a burst, and a read with prefetch.
    pub const A_BUS_NEXT: u32 = 2;
    /// Each half of a read.
    pub const VDP1_READ: u32 = 14;
    pub const VDP2_READ: u32 = 20;
    pub const SCSP_READ: u32 = 24;
    /// What a B-bus write costs the processor.
    pub const B_BUS_WRITE: u32 = 2;
    /// How long a device is busy after a write: the first half, and what a
    /// second one adds.
    pub const VDP1_BUSY: [u32; 2] = [9, 1];
    pub const VDP1_REGISTER_BUSY: [u32; 2] = [9, 0];
    pub const VDP2_BUSY: [u32; 2] = [3, 1];
    pub const SCSP_BUSY: [u32; 2] = [17, 13];
    /// Each half of a DMA access to VDP1 or VDP2, to the SCSP and to the
    /// unused A-bus area.
    pub const DMA_B_BUS: u32 = 1;
    pub const DMA_SCSP: u32 = 13;
    pub const DMA_DUMMY: u32 = 16;
}

/// How a region is attached.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum Side {
    /// 16 bits, on the CPU bus.
    Narrow,
    /// 16 bits, behind the SCU.
    BehindScu,
    /// 32 bits.
    Full,
}

const fn side(region: Region) -> Side {
    match region {
        Region::BootRom(_)
        | Region::Smpc(_)
        | Region::BackupRam(_)
        | Region::WorkRamLow(_)
        | Region::Minit
        | Region::Sinit
        | Region::WorkRamLowGap
        | Region::Unmapped => Side::Narrow,
        Region::ScuRegisters(_) | Region::WorkRamHigh(_) | Region::Gap => Side::Full,
        _ => Side::BehindScu,
    }
}

/// The addresses of the halves of an access, in order. A device with 32 bits
/// gets one address. The second address is `None` when there is one half.
#[must_use]
pub const fn halves(region: Region, access: Access) -> (u32, Option<u32>) {
    let word = access.address & !1;
    match side(region) {
        Side::Full => (access.address, None),
        Side::BehindScu if !access.write => {
            let first = access.address & !3;
            (first, Some(first | 2))
        }
        _ if matches!(access.width, Width::Long) => (word, Some(word | 2)),
        _ => (word, None),
    }
}

/// A read where nothing answers: the 32 bits on the data lines. `last` is what
/// the last access left there, the unmapped rule of this board. The upper half
/// of the work RAM low window reads as ones on the first boards; a later one
/// mirrors the RAM (not modelled). Undriven B-bus reads give 0.
#[must_use]
pub const fn undriven(region: Region, address: u32, last: u32) -> u32 {
    match region {
        Region::WorkRamLowGap => 0xFFFF_FFFF,
        Region::Gap if address & 0x07FF_FFFF < 0x05FC_0000 => 0,
        _ => last,
    }
}

/// Which signal pulses, for a write to one of the two signal areas. A byte
/// write does nothing; a long write is two halves and pulses twice, which the
/// input capture sees as one because the counter does not move between them.
#[must_use]
pub const fn pulses(region: Region, access: Access) -> bool {
    access.write
        && !matches!(access.width, Width::Byte)
        && matches!(region, Region::Minit | Region::Sinit)
}

/// The waiting times that outlive an access. Saved by the machine.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct BusTiming {
    /// Cycles until the B-bus has taken the last write.
    pub b_bus_busy: u32,
    /// Cycles until the work RAM high has taken the last write.
    pub ram_busy: u32,
}

impl BusTiming {
    /// `cycles` went by without an access.
    pub const fn elapse(&mut self, cycles: u32) {
        self.b_bus_busy = self.b_bus_busy.saturating_sub(cycles);
        self.ram_busy = self.ram_busy.saturating_sub(cycles);
    }

    /// The cycles that an access takes, with the time in it. `a_bus_set` is
    /// the first A-bus set register of the SCU (CS0 in the upper half).
    pub fn charge(&mut self, region: Region, access: Access, a_bus_set: u32) -> u32 {
        let parts = if halves(region, access).1.is_some() {
            2
        } else {
            1
        };
        let mut ram_busy = 0;
        let mut b_bus_busy = 0;
        let pick = |read, write| if access.write { write } else { read };
        let mut b_bus = |read: u32, busy: [u32; 2]| {
            if access.write {
                b_bus_busy = busy[0] + if parts == 2 { busy[1] } else { 0 };
                self.b_bus_busy + cost::B_BUS_WRITE
            } else {
                self.b_bus_busy + parts * read
            }
        };
        let cycles = match region {
            Region::BootRom(_) | Region::BackupRam(_) | Region::Minit | Region::Sinit => {
                parts * cost::SLOW
            }
            Region::Smpc(_) => parts * cost::SMPC,
            Region::WorkRamLow(_) | Region::WorkRamLowGap => parts * cost::WORK_RAM_LOW,
            Region::Unmapped => parts * cost::UNMAPPED,
            Region::WorkRamHigh(_) => {
                ram_busy = pick(0, cost::WORK_RAM_HIGH_BUSY);
                self.ram_busy + pick(cost::WORK_RAM_HIGH_READ, cost::WORK_RAM_HIGH_WRITE)
            }
            Region::ScuRegisters(_) => pick(cost::SCU_READ, cost::SCU_WRITE),
            Region::Gap => pick(cost::GAP_READ, cost::GAP_WRITE),
            // The time of a dummy access is not known.
            Region::AbusDummy(_) => 0,
            Region::CdBlock(_) => parts * cost::CD_BLOCK,
            Region::AbusCs0(_) => a_bus(a_bus_set >> 16, access.write, parts),
            Region::AbusCs1(_) => a_bus(a_bus_set, access.write, parts),
            Region::Vdp1Vram(_) | Region::Vdp1FrameBuffer(_) => {
                b_bus(cost::VDP1_READ, cost::VDP1_BUSY)
            }
            Region::Vdp1Registers(_) => b_bus(cost::VDP1_READ, cost::VDP1_REGISTER_BUSY),
            Region::Vdp2Vram(_) | Region::Vdp2ColourRam(_) | Region::Vdp2Registers(_) => {
                b_bus(cost::VDP2_READ, cost::VDP2_BUSY)
            }
            Region::SoundRam(_) | Region::ScspRegisters(_) => {
                b_bus(cost::SCSP_READ, cost::SCSP_BUSY)
            }
        };
        self.elapse(cycles);
        self.b_bus_busy += b_bus_busy;
        self.ram_busy += ram_busy;
        cycles
    }
}

/// The cycles that one side of an SCU DMA takes for an access. The work RAM
/// adds none, because the other side is always slower.
#[must_use]
pub const fn dma_cost(region: Region, access: Access, a_bus_set: u32) -> u32 {
    let parts = if halves(region, access).1.is_some() {
        2
    } else {
        1
    };
    match region {
        // Without the prefetch, which serves the processors.
        Region::AbusCs0(_) => a_bus(a_bus_set >> 16 & 0x7FFF, access.write, parts),
        Region::AbusCs1(_) => a_bus(a_bus_set & 0x7FFF, access.write, parts),
        Region::AbusDummy(_) => parts * cost::DMA_DUMMY,
        Region::CdBlock(_) => parts * cost::CD_BLOCK,
        Region::SoundRam(_) | Region::ScspRegisters(_) => parts * cost::DMA_SCSP,
        Region::Vdp1Vram(_)
        | Region::Vdp1FrameBuffer(_)
        | Region::Vdp1Registers(_)
        | Region::Vdp2Vram(_)
        | Region::Vdp2ColourRam(_)
        | Region::Vdp2Registers(_)
        | Region::Gap => parts * cost::DMA_B_BUS,
        _ => 0,
    }
}

/// The time of `parts` halves on CS0 or CS1. `set` has the settings of the
/// chip select in its lower half: bit 15 read prefetch, bits 14 and 13 one
/// more cycle for writes and reads, bits 11..8 the wait number in a burst,
/// bits 7..4 the normal one, bits 3..2 the burst length (0 = none).
const fn a_bus(set: u32, write: bool, parts: u32) -> u32 {
    if !write && set & 0x8000 != 0 {
        return parts * cost::A_BUS_NEXT;
    }
    let extra = if write { set >> 14 & 1 } else { set >> 13 & 1 };
    let single = cost::A_BUS + (set >> 4 & 0xF) + extra;
    let next = if set & 0xC == 0 {
        single
    } else {
        cost::A_BUS_NEXT + (set >> 8 & 0xF)
    };
    single + (parts - 1) * next
}
