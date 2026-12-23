// SPDX-License-Identifier: MPL-2.0
//! The code and data log of the playing session.
//!
//! The log is by storage: DRAM, VRAM, the ROM window, and the two DSPP
//! memories. It has the successful accesses of the ARM60 and the DSPP. What the
//! CEL engine and the DMA channels touch is not in it.
//!
//! The ARM60 gives bus addresses. The RAM behind them follows the sizing
//! register and the reset overlay, so RAM accesses are dropped from an interval
//! that changes either. Boot code does that once.
//!
//! A DSPP word that is fetched and never issued counts as an operand. That
//! includes the word after a taken branch, when it is not a legal delay slot.

use top_core::tdo::debug::{Access, Cpu, RamBlock, Space, Touch};
use top_host_api::{AddressSpace, CdlConfig, CdlFlags};

use super::debug::{ARM60_TRACE, DRAM, DSPP_DATA, DSPP_PROGRAM, DSPP_TRACE, ROM_WINDOW, VRAM};
use crate::debug::cdl::{PhysicalCdl, PhysicalCdlSpace};

pub(super) const ROM_BYTES: usize = 0x0010_0000;
const SPACES: [PhysicalCdlSpace; 5] = [
    PhysicalCdlSpace {
        space: DRAM,
        len: top_core::tdo::DRAM_LEN,
        writable: true,
    },
    PhysicalCdlSpace {
        space: VRAM,
        len: top_core::tdo::VRAM_LEN,
        writable: true,
    },
    PhysicalCdlSpace {
        space: ROM_WINDOW,
        len: ROM_BYTES,
        writable: false,
    },
    PhysicalCdlSpace {
        space: DSPP_PROGRAM,
        len: 0x800,
        writable: true,
    },
    PhysicalCdlSpace {
        space: DSPP_DATA,
        len: 0x800,
        writable: true,
    },
];

/// [`top_core::tdo::debug::DebugState::ram_map`] at one cut.
pub(super) type RamMap = [Option<(RamBlock, u32)>; 3];

pub(super) fn new(config: CdlConfig, epoch: u64) -> PhysicalCdl {
    PhysicalCdl::new(config, &SPACES, epoch)
}

/// Log the accesses of one interval. `ram` is the map that held all through it.
pub(super) fn record(log: &mut PhysicalCdl, touches: &[Touch], ram: Option<RamMap>) {
    let cpus = log.config().cpus;
    let mut touches = touches
        .iter()
        .filter(|touch| {
            cpus.contains(match touch.space.cpu() {
                Cpu::Arm => ARM60_TRACE,
                Cpu::Dspp => DSPP_TRACE,
            })
        })
        .peekable();
    while let Some(touch) = touches.next() {
        // The DSPP issues an instruction in the same step that fetches it.
        if touch.access == Access::Fetch
            && touches.peek().is_some_and(|next| {
                next.access == Access::Execute
                    && (next.space, next.address) == (touch.space, touch.address)
            })
        {
            continue;
        }
        let Some((space, start)) = place(touch, ram) else {
            continue;
        };
        let bytes = u64::from(touch.units) * if touch.space == Space::Arm { 1 } else { 2 };
        for offset in 0..bytes {
            let flags = match touch.access {
                Access::Execute if offset == 0 => CdlFlags::CODE,
                Access::Execute | Access::Fetch => CdlFlags::OPERAND,
                Access::Read => CdlFlags::DATA_READ,
                Access::Write => CdlFlags::DATA_WRITE,
            };
            log.mark(space, start + offset, flags, touch.access == Access::Write);
        }
    }
}

/// The storage behind the first byte of an access.
fn place(touch: &Touch, ram: Option<RamMap>) -> Option<(AddressSpace, u64)> {
    let address = touch.address;
    match touch.space {
        Space::Program => Some((DSPP_PROGRAM, u64::from(address) * 2)),
        Space::Data => Some((DSPP_DATA, u64::from(address) * 2)),
        Space::Arm => {
            let address = if touch.units == 4 {
                address & !3
            } else {
                address
            };
            let low = address & 0x000f_ffff;
            match address >> 20 {
                0x30 | 0x60 => Some((ROM_WINDOW, u64::from(low))),
                bank => {
                    let (block, base) = (*ram?.get(usize::try_from(bank).ok()?)?)?;
                    let space = match block {
                        RamBlock::Dram => DRAM,
                        RamBlock::Vram => VRAM,
                    };
                    Some((space, u64::from(base + low)))
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use alloc::vec::Vec;

    fn touch(space: Space, access: Access, units: u8, address: u32) -> Touch {
        Touch {
            space,
            access,
            units,
            address,
        }
    }

    #[test]
    fn accesses_land_on_the_storage_behind_them() {
        let map = [
            Some((RamBlock::Dram, 0)),
            Some((RamBlock::Dram, 0x0010_0000)),
            Some((RamBlock::Vram, 0)),
        ];
        let touches: Vec<_> = [
            (Space::Arm, Access::Execute, 4, 0x0010_0008),
            (Space::Arm, Access::Write, 1, 0x0010_0009),
            (Space::Arm, Access::Read, 4, 0x0020_0010),
            (Space::Arm, Access::Execute, 4, 0x0600_0020),
            (Space::Program, Access::Fetch, 1, 4),
            (Space::Program, Access::Execute, 1, 4),
            (Space::Program, Access::Fetch, 1, 5),
        ]
        .map(|(space, access, units, address)| touch(space, access, units, address))
        .into();
        let config = CdlConfig {
            cpus: ARM60_TRACE.union(DSPP_TRACE),
        };
        let mut log = new(config, 1);
        record(&mut log, &touches, Some(map));
        let code = CdlFlags::CODE;
        let operand = CdlFlags::OPERAND;
        assert_eq!(
            log.read(DRAM, 0x0010_0008, 4).unwrap(),
            [
                code,
                operand | CdlFlags::DATA_WRITE | CdlFlags::MODIFIED_CODE,
                operand,
                operand
            ]
        );
        assert_eq!(log.read(VRAM, 0x10, 1).unwrap(), [CdlFlags::DATA_READ]);
        assert_eq!(log.read(ROM_WINDOW, 0x20, 2).unwrap(), [code, operand]);
        assert_eq!(
            log.read(DSPP_PROGRAM, 8, 4).unwrap(),
            [code, operand, operand, operand]
        );

        // An unknown map drops the RAM accesses only.
        let mut log = new(CdlConfig { cpus: ARM60_TRACE }, 1);
        record(&mut log, &touches, None);
        assert_eq!(log.read(DRAM, 0x0010_0008, 1).unwrap(), [CdlFlags::NONE]);
        assert_eq!(log.read(ROM_WINDOW, 0x20, 1).unwrap(), [code]);
        assert_eq!(log.read(DSPP_PROGRAM, 8, 1).unwrap(), [CdlFlags::NONE]);
    }
}
