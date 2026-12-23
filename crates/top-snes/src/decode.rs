// SPDX-License-Identifier: MPL-2.0
//! S-CPU address decode: bus speed, system area, WRAM mirrors and the ranges
//! that DMA cannot reach. The specification is the header of [`super::board`].

use super::{
    Board,
    board::{BusSpeed, CpuStepping},
};
use top_w65c816::CycleProposal;

impl From<BusSpeed> for u8 {
    fn from(value: BusSpeed) -> Self {
        value as Self
    }
}

pub fn speed(pins: CycleProposal, fastrom: bool) -> BusSpeed {
    if !pins.valid_address() {
        return BusSpeed::Fast;
    }
    let reg = offset(pins.addr);
    if system_bank(pins.addr) {
        match reg {
            0x4000..=0x41ff => return BusSpeed::ExtraSlow,
            0x2000..=0x5fff => return BusSpeed::Fast,
            _ => {}
        }
    }
    if fastrom && (pins.addr >= 0xc0_0000 || pins.addr >= 0x80_8000 && reg >= 0x8000) {
        BusSpeed::Fast
    } else {
        BusSpeed::Slow
    }
}

pub fn system_bank(address: u32) -> bool {
    address & 0x40_0000 == 0
}

pub fn offset(address: u32) -> u16 {
    let [lo, hi, ..] = address.to_le_bytes();
    u16::from_le_bytes([lo, hi])
}

pub fn wram_index(address: u32) -> usize {
    let [lo, hi, top, _] = address.to_le_bytes();
    (usize::from(top & 1) << 16) | usize::from(u16::from_le_bytes([lo, hi]))
}

pub fn wram_offset(address: u32) -> Option<usize> {
    (matches!(address >> 16, 0x7e | 0x7f) || system_bank(address) && offset(address) < 0x2000).then(
        || {
            wram_index(
                address
                    & if system_bank(address) {
                        0xffff
                    } else {
                        0x1ffff
                    },
            )
        },
    )
}

pub fn blocked(address: u32) -> bool {
    system_bank(address)
        && matches!(offset(address), 0x2100..=0x21ff | 0x420b | 0x420c | 0x4300..=0x437f)
}

pub fn refresh_offset(board: Board, line_start: u64) -> u16 {
    if board.cpu() == CpuStepping::SCpuRev1 {
        530
    } else {
        538 - u16::from(line_start.to_le_bytes()[0] & 7)
    }
}
