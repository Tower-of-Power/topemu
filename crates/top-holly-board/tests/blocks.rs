// SPDX-License-Identifier: MPL-2.0
//! The cached blocks rest on the longest step of the processor. This measures
//! it on the part by part model of the board.

use top_holly_board::{BOUNDARY_GUARD_CYCLES, BoardProfile, HollyBoard, SyntheticEndpoints};

const PROGRAM: u32 = 0xAC00_1000;
const DATA: u32 = 0xAC00_4000;

/// Every instruction word alone and in the slot of a delayed branch, with single
/// and with pair moves of the FPU. Each part is one core clock.
#[test]
fn no_step_has_more_parts_than_the_boundary_guard() {
    const BRA: u16 = 0xA000;
    const RTE: u16 = 0x002B;
    const SZ: u32 = 1 << 20;
    const LIMIT: u64 = 16;
    let mut board = HollyBoard::power_on(BoardProfile::ATOMISWAVE);
    let mut ep = SyntheticEndpoints::new(0x1000, 0x1000);
    let cpu = &mut board.sh4_mut().cpu;
    cpu.regs.pc = PROGRAM;
    cpu.regs.spc = PROGRAM;
    cpu.regs.gbr = DATA;
    cpu.regs.r = [DATA; 16];
    cpu.regs.r[0] = 0x40;
    let single = cpu.regs.fpscr & !SZ;
    let mut longest = (0, 0, 0);
    for pairs in [false, true] {
        let regs = &mut board.sh4_mut().cpu.regs;
        regs.set_fpscr(if pairs { single | SZ } else { single });
        let start = *board.sh4();
        for branch in [None, Some(BRA), Some(RTE)] {
            for word in 0..=u16::MAX {
                let code = [branch.unwrap_or(word), word, 0x0009];
                let bytes: Vec<u8> = code.iter().flat_map(|word| word.to_le_bytes()).collect();
                assert!(board.main_ram_mut().write(0x1000, &bytes));
                *board.sh4_mut() = start;
                let parts = (1..=LIMIT)
                    .find(|_| board.part_cpu(&mut ep).is_some())
                    .expect("a step ends");
                longest = longest.max((parts, code[0], code[1]));
            }
        }
    }
    let (parts, first, second) = longest;
    assert_eq!(parts, BOUNDARY_GUARD_CYCLES, "{first:04X} {second:04X}");
}
