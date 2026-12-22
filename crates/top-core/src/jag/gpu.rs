// SPDX-License-Identifier: MPL-2.0
//! GPU host aperture (S-JAG-SYS 5).

use top_jrisc::Cpu;

use super::bus::Beat;

pub(super) const CHUNK: ([u8; 4], [u8; 4]) = (*b"JRIS", [3, 1, 0, 0]);
const CTRL: u32 = 0xf0_2114;

pub(super) fn selected(addr: u32) -> bool {
    matches!(addr, 0xf0_2000..=0xf0_211f | 0xf0_3000..=0xf0_3fff | 0xf0_a100..=0xf0_a11f | 0xf0_b000..=0xf0_bfff)
}

pub(super) fn host(cpu: &mut Cpu, beat: Beat, write: bool) -> Option<u64> {
    let addr = beat.addr;
    if write {
        if beat.len == 4 {
            cpu.write_local(
                addr,
                u32::from_be_bytes([beat.data[0], beat.data[1], beat.data[2], beat.data[3]]),
            );
        } else if beat.len == 2 && addr < 0xf0_a000 {
            cpu.host_write_word(addr, beat.word().0);
        }
        None
    } else if addr < 0xf0_a000 {
        cpu.host_read_word(addr & !1)
            .map(|word| beat.select_word(word))
    } else {
        None
    }
}

/// `BUS_HOG` retains a normal-priority request in external fetch gaps. A
/// local fetch or stopped core releases the reservation.
pub(super) fn held_rank(cpu: &Cpu) -> Option<u8> {
    (cpu.running()
        && !matches!(cpu.pc(), 0xf0_3000..=0xf0_3fff)
        && cpu
            .read_local(CTRL)
            .is_some_and(|ctrl| ctrl & (1 << 11) != 0))
    .then_some(9)
}
