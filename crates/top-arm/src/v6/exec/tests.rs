// SPDX-License-Identifier: MPL-2.0
//! The added instructions on the core. Words are written as hex with their mnemonic and were
//! assembled with `llvm-mc`; expected values come from the pages named in the module headers.

use crate::arm::{Class, class_of};
use crate::bus::{Bus, Cycle};
use crate::coprocessor::CoprocessorCall;
use crate::cpu::{ArmCore, BIT_F, BIT_I, BIT_T, FLAG_C, Lines, Mode};
use crate::level::{Arch, V6};
use crate::tests::Ram;
use crate::v6::decode::{ARM_ROWS, Added, V6_TABLE, lookup_arm, place};
use crate::v6::psr;

type Core = ArmCore<V6>;

const NO_LINES: Lines = Lines {
    irq: false,
    fiq: false,
};

fn boot(ram: &mut Ram, thumb: bool) -> Core {
    let mut cpu = Core::new();
    cpu.switch_mode(Mode::System as u32);
    cpu.state.cpsr = Mode::System as u32 | if thumb { BIT_T } else { 0 };
    cpu.refill(ram, 0x100);
    ram.log.clear();
    cpu
}

/// Run `op` at 0x100 with the given registers.
fn run(op: u32, registers: &[(usize, u32)]) -> (Core, Ram) {
    let mut ram = Ram::new();
    ram.arm(0x100, &[op]);
    let mut cpu = boot(&mut ram, false);
    for &(n, value) in registers {
        cpu.state.r[n] = value;
    }
    cpu.step(&mut ram, NO_LINES);
    (cpu, ram)
}

fn run_thumb(op: u16, registers: &[(usize, u32)], memory: &[(u32, u32)]) -> (Core, Ram) {
    let mut ram = Ram::new();
    ram.thumb(0x100, &[op]);
    for &(at, value) in memory {
        ram.put32(at, value);
    }
    let mut cpu = boot(&mut ram, true);
    for &(n, value) in registers {
        cpu.state.r[n] = value;
    }
    cpu.step(&mut ram, NO_LINES);
    (cpu, ram)
}

fn unconditional(row: &crate::v6::decode::Row) -> bool {
    row.mask >> 28 == 0xF && row.value >> 28 == 0xF
}

#[test]
fn every_place_has_at_most_one_addition_and_is_undefined_on_armv4t() {
    for at in 0..4096_u32 {
        let word = ((at & 0xFF0) << 16) | ((at & 0xF) << 4);
        let mut found = Added::Nothing;
        for row in ARM_ROWS {
            if unconditional(row)
                || row.level > Arch::V6
                || at & place(row.mask) != place(row.value)
            {
                continue;
            }
            // The parallel row covers places that no instruction has.
            let sample = row.value | word | 0xE000_0000;
            if row.added == Added::Parallel && lookup_arm(sample, Arch::V6).is_none() {
                continue;
            }
            assert!(found == Added::Nothing || found == row.added, "{at:03x}");
            found = row.added;
        }
        assert_eq!(V6_TABLE[at as usize], found, "{at:03x}");
        if found != Added::Nothing {
            assert_eq!(class_of(word), Class::Undefined, "{at:03x}");
            assert_ne!(at >> 8, 0xE, "a place of the coprocessor port");
        }
    }
}

#[test]
fn the_core_runs_the_words_that_the_rows_name() {
    // Words inside each row and the same words with one bit changed. Coprocessor
    // memory (ADR-0072 §3 C3) and an unanswered coprocessor call trap.
    let runs = |added| {
        matches!(
            added,
            Added::LinkExchange
                | Added::Jazelle
                | Added::Clz
                | Added::Breakpoint
                | Added::Saturating
                | Added::MulHalf
                | Added::Double
                | Added::LinkExchangeImm
                | Added::Preload
                | Added::Exclusive
                | Added::Umaal
                | Added::Reverse
                | Added::SaturateHalves
                | Added::Select
                | Added::Extend
                | Added::Pack
                | Added::Saturate
                | Added::Parallel
                | Added::MulDual
                | Added::MulHigh
                | Added::Differences
                | Added::Endian
                | Added::ProcessorState
                | Added::ReturnState
        )
    };
    let mut seed = 0x1234_5678_u32;
    let mut random = || {
        seed ^= seed << 13;
        seed ^= seed >> 17;
        seed ^= seed << 5;
        seed
    };
    for row in ARM_ROWS {
        for _ in 0..64 {
            let mut word = row.value | (random() & !row.mask);
            if !unconditional(row) {
                word = (word & 0x0FFF_FFFF) | 0xE000_0000;
            }
            for op in [word, word ^ (1 << (random() % 28))] {
                let named = lookup_arm(op, Arch::V6).map(|row| row.added);
                let expected = match named {
                    Some(added) => runs(added),
                    None if op >> 28 == 0xF => false,
                    // Not an addition: either `ARMv4T` has it, or it is undefined.
                    None if class_of(op) == Class::Undefined => false,
                    None => continue,
                };
                let (cpu, _) = run(op, &[]);
                // `CPS #0x1B` enters Undefined mode without taking the trap vector, so check
                // the vector entry state rather than the mode bits alone.
                let trapped = cpu.mode() == Some(Mode::Undefined)
                    && cpu.next_address() == 0x04
                    && cpu.state.r[14] == 0x104
                    && cpu.spsr() == Some(Mode::System as u32);
                assert_eq!(!trapped, expected, "{op:08x} {named:?}");
            }
        }
    }
}

#[test]
fn an_addition_is_undefined_on_armv4t() {
    for op in [
        0xE12F_FF33_u32,
        0xE16F_0F11,
        0xE102_0051,
        0xE0C1_20D8,
        0xE192_1F9F,
        0xE183_1F92,
    ] {
        assert_eq!(class_of(op), Class::Undefined);
        let mut ram = Ram::new();
        ram.arm(0x100, &[op]);
        let mut cpu = crate::Cpu::new();
        cpu.switch_mode(Mode::System as u32);
        cpu.state.cpsr = Mode::System as u32;
        cpu.jump_to(&mut ram, 0x100);
        cpu.step(&mut ram, NO_LINES);
        assert_eq!(cpu.mode(), Some(Mode::Undefined), "{op:08x}");
    }
}

#[test]
fn branches_with_exchange() {
    // blx r3, to Thumb and to ARM; bxj r3 keeps the link register.
    let (cpu, _) = run(0xE12F_FF33, &[(3, 0x201)]);
    assert_eq!((cpu.next_address(), cpu.state.r[14]), (0x200, 0x104));
    assert_ne!(cpu.state.cpsr & BIT_T, 0);
    let (cpu, _) = run(0xE12F_FF33, &[(3, 0x200)]);
    assert_eq!(cpu.state.cpsr & BIT_T, 0);
    let (cpu, _) = run(0xE12F_FF23, &[(3, 0x201), (14, 9)]);
    assert_eq!((cpu.next_address(), cpu.state.r[14]), (0x200, 9));
    // blx lr goes to the old value of the register.
    let (cpu, _) = run(0xE12F_FF3E, &[(14, 0x300)]);
    assert_eq!((cpu.next_address(), cpu.state.r[14]), (0x300, 0x104));
    // blx #0x20a, with the halfword bit; and the largest step back.
    let (cpu, _) = run(0xFB00_0082, &[]);
    assert_eq!((cpu.next_address(), cpu.state.r[14]), (0x312, 0x104));
    assert_ne!(cpu.state.cpsr & BIT_T, 0);
    let (cpu, _) = run(0xFA80_0000, &[]);
    assert_eq!(cpu.next_address(), 0x108_u32.wrapping_sub(0x0200_0000));
}

#[test]
fn thumb_branches_with_exchange() {
    let (cpu, _) = run_thumb(0x4798, &[(3, 0x200)], &[]); // blx r3
    assert_eq!((cpu.next_address(), cpu.state.r[14]), (0x200, 0x103));
    assert_eq!(cpu.state.cpsr & BIT_T, 0);

    // The pair F000 E808 at 0x100: 0x104 plus 0x10, in ARM state.
    let mut ram = Ram::new();
    ram.thumb(0x100, &[0xF000, 0xE808]);
    let mut cpu = boot(&mut ram, true);
    cpu.step(&mut ram, NO_LINES);
    cpu.step(&mut ram, NO_LINES);
    assert_eq!((cpu.next_address(), cpu.state.r[14]), (0x114, 0x105));
    assert_eq!(cpu.state.cpsr & BIT_T, 0);
    // A suffix with bit 0 set does not exist.
    let (cpu, _) = run_thumb(0xE801, &[], &[]);
    assert_eq!(cpu.mode(), Some(Mode::Undefined));
}

#[test]
fn loads_into_r15_exchange_and_moves_do_not() {
    for (op, thumb) in [
        (0xE591_F000, true),  // ldr pc,[r1]
        (0xE891_8004, true),  // ldm r1,{r2,pc}
        (0xE1A0_F003, false), // mov pc,r3
    ] {
        let mut ram = Ram::new();
        ram.arm(0x100, &[op]);
        ram.arm(0x400, &[0x201, 0x201]);
        let mut cpu = boot(&mut ram, false);
        cpu.state.r[1] = 0x400;
        cpu.state.r[3] = 0x200;
        cpu.step(&mut ram, NO_LINES);
        assert_eq!(cpu.next_address(), 0x200, "{op:08x}");
        assert_eq!(cpu.state.cpsr & BIT_T != 0, thumb, "{op:08x}");
    }
    let (cpu, _) = run_thumb(0xBD00, &[(13, 0x400)], &[(0x400, 0x200)]); // pop {pc}
    assert_eq!(cpu.next_address(), 0x200);
    assert_eq!(cpu.state.cpsr & BIT_T, 0);
}

#[test]
fn a_breakpoint_is_a_prefetch_abort() {
    let (cpu, _) = run(0xE120_0071, &[]);
    assert_eq!(cpu.mode(), Some(Mode::Abort));
    assert_eq!((cpu.next_address(), cpu.state.r[14]), (0x0C, 0x104));
    assert_eq!(cpu.spsr(), Some(Mode::System as u32));
    let masks = BIT_I | BIT_F | psr::A;
    assert_eq!(cpu.state.cpsr & masks, BIT_I | psr::A);
    let (cpu, _) = run_thumb(0xBE01, &[], &[]);
    assert_eq!(cpu.mode(), Some(Mode::Abort));
    assert_eq!((cpu.next_address(), cpu.state.r[14]), (0x0C, 0x104));
}

#[test]
fn arithmetic_additions() {
    let (cpu, _) = run(0xE16F_0F11, &[(1, 0x0001_0000)]); // clz r0,r1
    assert_eq!(cpu.state.r[0], 15);

    // qadd r0,r1,r2: Q is set and stays; the condition flags do not move.
    let (cpu, _) = run(0xE102_0051, &[(1, 0x7FFF_FFFF), (2, 1)]);
    assert_eq!(cpu.state.r[0], 0x7FFF_FFFF);
    assert_eq!(cpu.state.cpsr, Mode::System as u32 | psr::Q);
    let (cpu, _) = run(0xE102_0051, &[(1, 5), (2, 6)]);
    assert_eq!((cpu.state.r[0], cpu.state.cpsr & psr::Q), (11, 0));
    // qdsub r0,r1,r2: r1 less twice r2.
    let (cpu, _) = run(0xE162_0051, &[(1, 100), (2, 30)]);
    assert_eq!(cpu.state.r[0], 40);

    let registers = [(1, 0x0003_0002), (2, 0x0007_0005), (3, 1000)];
    // smlabt r0,r1,r2,r3: 2 * 7 + 1000. smultt r0,r1,r2: 3 * 7.
    assert_eq!(run(0xE100_32C1, &registers).0.state.r[0], 1014);
    assert_eq!(run(0xE160_02E1, &registers).0.state.r[0], 21);
    // smlawb r0,r1,r2,r3 and smulwt r0,r1,r2 take bits 47:16 of 0x30002 times 5 and 7.
    assert_eq!(run(0xE120_3281, &registers).0.state.r[0], 1015);
    assert_eq!(run(0xE120_02E1, &registers).0.state.r[0], 21);
    // smlaltb r4,r5,r1,r2: 3 * 5 with a carry into the high word.
    let mut more = registers.to_vec();
    more.extend([(4, 0xFFFF_FFFF), (5, 9)]);
    let (cpu, _) = run(0xE145_42A1, &more);
    assert_eq!((cpu.state.r[4], cpu.state.r[5]), (14, 10));
    // smlabt with an overflowing sum sets Q and wraps.
    let (cpu, _) = run(0xE100_32C1, &[(1, 1), (2, 0x1_0000), (3, 0x7FFF_FFFF)]);
    assert_eq!(cpu.state.r[0], 0x8000_0000);
    assert_ne!(cpu.state.cpsr & psr::Q, 0);
}

#[test]
fn double_transfers() {
    let mut ram = Ram::new();
    // ldrd r2,r3,[r1],#8; strd r2,r3,[r1,r4]; ldrd r2,r3,[r1,#-8]!
    ram.arm(0x100, &[0xE0C1_20D8, 0xE181_20F4, 0xE161_20D8]);
    ram.arm(0x400, &[0x11, 0x22]);
    let mut cpu = boot(&mut ram, false);
    cpu.state.r[1] = 0x400;
    cpu.state.r[4] = 0x20;
    cpu.step(&mut ram, NO_LINES);
    assert_eq!(cpu.state.r[1..4], [0x408, 0x11, 0x22]);
    cpu.step(&mut ram, NO_LINES);
    assert_eq!((ram.get32(0x428), ram.get32(0x42C)), (0x11, 0x22));
    assert_eq!(cpu.state.r[1], 0x408);
    cpu.state.r[2] = 0;
    cpu.step(&mut ram, NO_LINES);
    assert_eq!(cpu.state.r[1..4], [0x400, 0x11, 0x22]);
}

#[test]
fn a_multiply_leaves_the_carry_alone() {
    for op in [0xE010_0291, 0xE095_4291] {
        // muls r0,r1,r2; umulls r4,r5,r1,r2
        let mut ram = Ram::new();
        ram.arm(0x100, &[op]);
        let mut cpu = boot(&mut ram, false);
        cpu.state.cpsr |= FLAG_C;
        cpu.step(&mut ram, NO_LINES);
        assert_ne!(cpu.state.cpsr & FLAG_C, 0, "{op:08x}");
    }
    let mut ram = Ram::new();
    ram.thumb(0x100, &[0x4348]); // muls r0,r1,r0
    let mut cpu = boot(&mut ram, true);
    cpu.state.cpsr |= FLAG_C;
    cpu.step(&mut ram, NO_LINES);
    assert_ne!(cpu.state.cpsr & FLAG_C, 0);
}

#[test]
fn status_writes_keep_to_their_masks() {
    // msr cpsr_fsxc,r1 with every bit but those of the mode.
    let all = 0xFFFF_FFE0;
    let (cpu, _) = run(0xE12F_F001, &[(1, all | Mode::Supervisor as u32)]);
    // Privileged: not T, not J, not the unallocated bits.
    assert_eq!(cpu.state.cpsr, 0xF80F_03C0 | Mode::Supervisor as u32);

    let mut ram = Ram::new();
    ram.arm(0x100, &[0xE12F_F001]);
    let mut cpu = boot(&mut ram, false);
    cpu.state.cpsr = Mode::User as u32;
    cpu.state.r[1] = all | Mode::Supervisor as u32;
    cpu.step(&mut ram, NO_LINES);
    assert_eq!(cpu.state.cpsr, 0xF80F_0200 | Mode::User as u32);

    // msr spsr_fsxc,r1 may write T and J.
    let mut ram = Ram::new();
    ram.arm(0x100, &[0xE16F_F001]);
    let mut cpu = boot(&mut ram, false);
    cpu.switch_mode(Mode::Supervisor as u32);
    cpu.state.r[1] = u32::MAX;
    cpu.step(&mut ram, NO_LINES);
    assert_eq!(cpu.spsr(), Some(0xF90F_03FF));
}

#[test]
fn exception_entry_sets_the_new_fields() {
    let mut ram = Ram::new();
    let mut cpu = boot(&mut ram, false);
    cpu.state.cpsr |= psr::E | psr::Q | psr::with_ge(0, 5);
    let before = cpu.state.cpsr;
    let irq = Lines {
        irq: true,
        fiq: false,
    };
    cpu.step(&mut ram, irq);
    assert_eq!(cpu.spsr(), Some(before));
    assert_eq!(cpu.state.cpsr & (psr::A | psr::E), psr::A);
    assert_eq!(cpu.state.cpsr & psr::Q, psr::Q);
    // SWI does not mask imprecise aborts, and reset does.
    let (cpu, _) = run(0xEF00_0000, &[]);
    assert_eq!(cpu.state.cpsr & psr::A, 0);
    let mut cpu = Core::new();
    cpu.reset(&mut ram);
    assert_ne!(cpu.state.cpsr & psr::A, 0);
}

/// Answers every coprocessor question with two fixed words.
struct Port(Ram, Option<CoprocessorCall>);

impl Bus for Port {
    fn cycle(&mut self, c: Cycle, value: u32) -> u32 {
        self.0.cycle(c, value)
    }
    fn coprocessor(&mut self, call: CoprocessorCall) -> Option<[u32; 2]> {
        self.1 = Some(call);
        Some([0xAA, 0xBB])
    }
}

#[test]
fn coprocessor_additions() {
    let ask = |op| {
        let mut port = Port(Ram::new(), None);
        port.0.arm(0x100, &[op]);
        let mut cpu = Core::new();
        cpu.switch_mode(Mode::System as u32);
        cpu.state.cpsr = Mode::System as u32;
        cpu.refill(&mut port, 0x100);
        (cpu.state.r[2], cpu.state.r[3]) = (7, 8);
        cpu.step(&mut port, NO_LINES);
        assert_eq!(cpu.next_address(), 0x104, "{op:08x}");
        (cpu, port.1.unwrap())
    };
    let (cpu, call) = ask(0xEC43_2F37); // mcrr p15,#3,r2,r3,c7
    assert!(call.is_pair() && call.is_write() && !call.is_read());
    assert_eq!((call.number(), call.operation1(), call.crm()), (15, 3, 7));
    assert_eq!(call.sent, [7, 8]);
    assert_eq!((cpu.state.r[2], cpu.state.r[3]), (7, 8));
    let (cpu, call) = ask(0xEC53_2F37); // mrrc p15,#3,r2,r3,c7
    assert!(call.is_pair() && call.is_read() && !call.is_write());
    assert_eq!((cpu.state.r[2], cpu.state.r[3]), (0xAA, 0xBB));
    let (cpu, call) = ask(0xFE33_2FB4); // mrc2 p15,#1,r2,c3,c4,#5
    assert!(!call.is_pair() && call.is_read());
    assert_eq!((call.crn(), call.crm(), call.operation2()), (3, 4, 5));
    assert_eq!((cpu.state.r[2], cpu.state.r[3]), (0xAA, 8));
}

#[test]
fn armv6_byte_extend_pack_and_select() {
    // rev, rev16, revsh
    assert_eq!(
        run(0xE6BF_0F31, &[(1, 0x1234_5678)]).0.state.r[0],
        0x7856_3412
    );
    assert_eq!(
        run(0xE6BF_0FB1, &[(1, 0x1234_5678)]).0.state.r[0],
        0x3412_7856
    );
    assert_eq!(
        run(0xE6FF_0FB1, &[(1, 0x1234_5680)]).0.state.r[0],
        0xFFFF_8056
    );

    // sxtb/sxth/uxtb/uxth/sxtb16/uxtb16 and accumulate forms with rotation
    assert_eq!(
        run(0xE6AF_0872, &[(2, 0x0080_0000)]).0.state.r[0],
        0xFFFF_FF80
    );
    assert_eq!(
        run(0xE6A1_0472, &[(1, 10), (2, 0x0000_FE00)]).0.state.r[0],
        8
    );
    assert_eq!(
        run(0xE6BF_0072, &[(2, 0x1234_8001)]).0.state.r[0],
        0xFFFF_8001
    );
    assert_eq!(
        run(0xE6EF_0072, &[(2, 0x1234_56FE)]).0.state.r[0],
        0x0000_00FE
    );
    assert_eq!(
        run(0xE6F1_0072, &[(1, 0x100), (2, 0xABCD_0023)]).0.state.r[0],
        0x0123
    );
    assert_eq!(
        run(0xE6CF_0072, &[(2, 0x1122_3344)]).0.state.r[0],
        0x0022_0044
    );
    assert_eq!(
        run(0xE6C1_0472, &[(1, 0x0010_0020), (2, 0x1122_3344)])
            .0
            .state
            .r[0],
        0x0021_0053
    );

    // pkhbt and pkhtb (including asr #0 meaning asr #32)
    assert_eq!(
        run(0xE681_0412, &[(1, 0xAAAA_1234), (2, 0x0056_0000)])
            .0
            .state
            .r[0],
        0x5600_1234
    );
    assert_eq!(
        run(0xE681_0052, &[(1, 0x1234_AAAA), (2, 0x8000_0000)])
            .0
            .state
            .r[0],
        0x1234_FFFF
    );
    assert_eq!(
        run(0xE681_0252, &[(1, 0x1234_AAAA), (2, 0x000F_0000)])
            .0
            .state
            .r[0],
        0x1234_F000
    );

    // sel picks bytes from Rn where GE[i] == 1, from Rm otherwise.
    let mut ram = Ram::new();
    ram.arm(0x100, &[0xE681_0FB2]);
    let mut cpu = boot(&mut ram, false);
    cpu.state.cpsr = psr::with_ge(cpu.state.cpsr, 0b1010);
    cpu.state.r[1] = 0xAA00_CC00;
    cpu.state.r[2] = 0x00BB_00DD;
    cpu.step(&mut ram, NO_LINES);
    assert_eq!(cpu.state.r[0], 0xAABB_CCDD);
}

#[test]
fn armv6_saturate_and_parallel() {
    // ssat r0, #8, r2 (sat_imm = 7 -> -128..127)
    let (cpu, _) = run(0xE6A7_0012, &[(2, 200)]);
    assert_eq!((cpu.state.r[0], cpu.state.cpsr & psr::Q), (127, psr::Q));
    let (cpu, _) = run(0xE6A7_0052, &[(2, 0x8000_0000)]);
    assert_eq!((cpu.state.r[0], cpu.state.cpsr & psr::Q), (0xFFFF_FFFF, 0));

    // usat r0, #8, r2, lsl #2 (0..255)
    let (cpu, _) = run(0xE6E8_0112, &[(2, 100)]);
    assert_eq!((cpu.state.r[0], cpu.state.cpsr & psr::Q), (255, psr::Q));
    let (cpu, _) = run(0xE6E8_0112, &[(2, 0xFFFF_FFFF)]);
    assert_eq!((cpu.state.r[0], cpu.state.cpsr & psr::Q), (0, psr::Q));

    // ssat16 r0, #8, r1; usat16 r0, #8, r1
    let (cpu, _) = run(0xE6A7_0F31, &[(1, 0x0100_FF00)]);
    assert_eq!(
        (cpu.state.r[0], cpu.state.cpsr & psr::Q),
        (0x007F_FF80, psr::Q)
    );
    let (cpu, _) = run(0xE6E8_0F31, &[(1, 0x0100_FFFF)]);
    assert_eq!(
        (cpu.state.r[0], cpu.state.cpsr & psr::Q),
        (0x00FF_0000, psr::Q)
    );

    // sadd16 writes GE; usub8 writes per-byte GE (1 when no borrow)
    let (cpu, _) = run(0xE611_0F12, &[(1, 0xFFFF_0001), (2, 0x0000_0002)]);
    assert_eq!(
        (cpu.state.r[0], psr::ge(cpu.state.cpsr)),
        (0xFFFF_0003, 0b0011)
    );
    let (cpu, _) = run(0xE651_0FF2, &[(1, 0x0A01_0505), (2, 0x0502_0506)]);
    assert_eq!(
        (cpu.state.r[0], psr::ge(cpu.state.cpsr)),
        (0x05FF_00FF, 0b1010)
    );

    // qadd16 saturates without setting Q or modifying GE.
    let mut ram = Ram::new();
    ram.arm(0x100, &[0xE621_0F12]);
    let mut cpu = boot(&mut ram, false);
    cpu.state.cpsr = psr::with_ge(cpu.state.cpsr, 0b0101);
    cpu.state.r[1] = 0x7FFF_8000;
    cpu.state.r[2] = 0x0001_FFFF;
    cpu.step(&mut ram, NO_LINES);
    assert_eq!(cpu.state.r[0], 0x7FFF_8000);
    assert_eq!(cpu.state.cpsr & psr::Q, 0);
    assert_eq!(psr::ge(cpu.state.cpsr), 0b0101);

    // shsub16 and uhasx (quirk 7: unsigned halving exchanging add/sub)
    assert_eq!(
        run(0xE631_0F72, &[(1, 0x0002_FFFC), (2, 0x0006_0002)])
            .0
            .state
            .r[0],
        0xFFFE_FFFD
    );
    assert_eq!(
        run(0xE671_0F32, &[(1, 0x0004_0006), (2, 0x0002_0008)])
            .0
            .state
            .r[0],
        0x0006_0002
    );
}

#[test]
fn armv6_multiplies_and_differences() {
    // umaal r2, r3, r4, r5: (0xFFFF_FFFF)^2 + 0xFFFF_FFFF + 0xFFFF_FFFF = 0xFFFF_FFFF_FFFF_FFFF
    let (cpu, _) = run(
        0xE043_2594,
        &[
            (2, 0xFFFF_FFFF),
            (3, 0xFFFF_FFFF),
            (4, 0xFFFF_FFFF),
            (5, 0xFFFF_FFFF),
        ],
    );
    assert_eq!((cpu.state.r[2], cpu.state.r[3]), (0xFFFF_FFFF, 0xFFFF_FFFF));

    // smuad, smlad, smladx, smusd, smlsdx
    let regs = [(1, 0x0003_0002), (2, 0x0007_0005), (3, 100)];
    assert_eq!(run(0xE700_F211, &regs).0.state.r[0], 31); // 2*5 + 3*7
    assert_eq!(run(0xE700_3211, &regs).0.state.r[0], 131);
    assert_eq!(run(0xE700_3231, &regs).0.state.r[0], 129); // 2*7 + 3*5 + 100
    assert_eq!(run(0xE700_F251, &regs).0.state.r[0], 0xFFFF_FFF5); // 10 - 21
    assert_eq!(run(0xE700_3271, &regs).0.state.r[0], 99); // 14 - 15 + 100

    // smlad sets Q on signed 32-bit overflow.
    let (cpu, _) = run(0xE700_3211, &[(1, 1), (2, 1), (3, 0x7FFF_FFFF)]);
    assert_eq!(
        (cpu.state.r[0], cpu.state.cpsr & psr::Q),
        (0x8000_0000, psr::Q)
    );

    // smlald and smlsldx
    let (cpu, _) = run(
        0xE745_4211,
        &[(1, 0x0003_0002), (2, 0x0007_0005), (4, 0xFFFF_FFF0), (5, 1)],
    );
    assert_eq!((cpu.state.r[4], cpu.state.r[5]), (15, 2));
    let (cpu, _) = run(
        0xE745_4271,
        &[(1, 0x0003_0002), (2, 0x0007_0005), (4, 0), (5, 1)],
    );
    assert_eq!((cpu.state.r[4], cpu.state.r[5]), (0xFFFF_FFFF, 0));

    // smmul, smmulr, smmla, smmlar, smmls, smmlsr
    assert_eq!(
        run(0xE750_F211, &[(1, 0x4000_0000), (2, 4)]).0.state.r[0],
        1
    );
    assert_eq!(
        run(0xE750_F231, &[(1, 0x8000_0000), (2, 1)]).0.state.r[0],
        0
    );
    assert_eq!(
        run(0xE750_3211, &[(1, 0x4000_0000), (2, 4), (3, 10)])
            .0
            .state
            .r[0],
        11
    );
    assert_eq!(
        run(0xE750_3231, &[(1, 0x4000_0000), (2, 2), (3, 10)])
            .0
            .state
            .r[0],
        11
    );
    assert_eq!(
        run(0xE750_32D1, &[(1, 0x4000_0000), (2, 4), (3, 10)])
            .0
            .state
            .r[0],
        9
    );
    assert_eq!(
        run(0xE750_32F1, &[(1, 0x4000_0000), (2, 2), (3, 10)])
            .0
            .state
            .r[0],
        10
    );

    // usad8 and usada8
    let dregs = [(1, 0x1002_05FF), (2, 0x0005_05FB), (3, 100)];
    assert_eq!(run(0xE780_F211, &dregs).0.state.r[0], 23);
    assert_eq!(run(0xE780_3211, &dregs).0.state.r[0], 123);
}

#[test]
fn armv6_setend_cps_srs_and_rfe() {
    // setend be / le work in both User and System modes.
    let mut ram = Ram::new();
    ram.arm(0x100, &[0xF101_0200, 0xF101_0000]);
    let mut cpu = boot(&mut ram, false);
    cpu.state.cpsr = Mode::User as u32;
    cpu.step(&mut ram, NO_LINES);
    assert_ne!(cpu.state.cpsr & psr::E, 0);
    cpu.step(&mut ram, NO_LINES);
    assert_eq!(cpu.state.cpsr & psr::E, 0);

    // cpsid if, cpsie aif, cps #svc in System mode
    let mut ram = Ram::new();
    ram.arm(0x100, &[0xF10C_00C0, 0xF108_01C0, 0xF102_0013]);
    let mut cpu = boot(&mut ram, false);
    cpu.state.cpsr = Mode::System as u32 | psr::A;
    cpu.step(&mut ram, NO_LINES);
    assert_eq!(
        cpu.state.cpsr & (psr::A | BIT_I | BIT_F),
        psr::A | BIT_I | BIT_F
    );
    cpu.step(&mut ram, NO_LINES);
    assert_eq!(cpu.state.cpsr & (psr::A | BIT_I | BIT_F), 0);
    cpu.step(&mut ram, NO_LINES);
    assert_eq!(cpu.mode(), Some(Mode::Supervisor));

    // cps is a NOP in User mode.
    let mut ram = Ram::new();
    ram.arm(0x100, &[0xF10C_00C0, 0xF102_0013]);
    let mut cpu = boot(&mut ram, false);
    cpu.state.cpsr = Mode::User as u32;
    cpu.step(&mut ram, NO_LINES);
    cpu.step(&mut ram, NO_LINES);
    assert_eq!(cpu.state.cpsr, Mode::User as u32);

    // srsdb sp!, #0x13 from IRQ mode writes LR_irq and SPSR_irq to SVC stack.
    let mut ram = Ram::new();
    ram.arm(0x100, &[0xF96D_0513]);
    let mut cpu = boot(&mut ram, false);
    cpu.switch_mode(Mode::Irq as u32);
    cpu.set_reg_in(Mode::Supervisor, 13, 0x500);
    cpu.state.r[14] = 0x201;
    let saved_cpsr = Mode::User as u32 | BIT_T;
    cpu.set_spsr(saved_cpsr);
    cpu.step(&mut ram, NO_LINES);
    assert_eq!(cpu.reg_in(Mode::Supervisor, 13), 0x4F8);
    assert_eq!((ram.get32(0x4F8), ram.get32(0x4FC)), (0x201, saved_cpsr));

    // rfeia r3! restores PC, CPSR (including Thumb state) and writes back r3.
    let mut ram = Ram::new();
    ram.arm(0x100, &[0xF8B3_0A00]);
    let mut cpu = boot(&mut ram, false);
    cpu.switch_mode(Mode::Supervisor as u32);
    cpu.state.r[3] = 0x4F8;
    ram.put32(0x4F8, 0x200);
    ram.put32(0x4FC, saved_cpsr);
    cpu.step(&mut ram, NO_LINES);
    assert_eq!(cpu.reg_in(Mode::Supervisor, 3), 0x500);
    assert_eq!(cpu.mode(), Some(Mode::User));
    assert_ne!(cpu.state.cpsr & BIT_T, 0);
    assert_eq!(cpu.next_address(), 0x200);
}

#[test]
fn armv6_thumb_additions() {
    assert_eq!(
        run_thumb(0xB208, &[(1, 0x1234_8001)], &[]).0.state.r[0],
        0xFFFF_8001
    ); // sxth
    assert_eq!(
        run_thumb(0xB248, &[(1, 0x1234_5681)], &[]).0.state.r[0],
        0xFFFF_FF81
    ); // sxtb
    assert_eq!(
        run_thumb(0xB288, &[(1, 0x1234_8001)], &[]).0.state.r[0],
        0x0000_8001
    ); // uxth
    assert_eq!(
        run_thumb(0xB2C8, &[(1, 0x1234_5681)], &[]).0.state.r[0],
        0x0000_0081
    ); // uxtb
    assert_eq!(
        run_thumb(0xBA08, &[(1, 0x1234_5678)], &[]).0.state.r[0],
        0x7856_3412
    ); // rev
    assert_eq!(
        run_thumb(0xBA48, &[(1, 0x1234_5678)], &[]).0.state.r[0],
        0x3412_7856
    ); // rev16
    assert_eq!(
        run_thumb(0xBAC8, &[(1, 0x1234_5680)], &[]).0.state.r[0],
        0xFFFF_8056
    ); // revsh
    assert_eq!(
        run_thumb(0x4608, &[(1, 0xDEAD_BEEF)], &[]).0.state.r[0],
        0xDEAD_BEEF
    ); // cpy
    assert_eq!(run_thumb(0xBA88, &[], &[]).0.mode(), Some(Mode::Undefined));

    let (cpu, _) = run_thumb(0xB658, &[], &[]); // setend be
    assert_ne!(cpu.state.cpsr & psr::E, 0);
    let (cpu, _) = run_thumb(0xB650, &[], &[]); // setend le
    assert_eq!(cpu.state.cpsr & psr::E, 0);

    let mut ram = Ram::new();
    ram.thumb(0x100, &[0xB677, 0xB663]); // cpsid aif; cpsie if
    let mut cpu = boot(&mut ram, true);
    cpu.step(&mut ram, NO_LINES);
    assert_eq!(
        cpu.state.cpsr & (psr::A | BIT_I | BIT_F),
        psr::A | BIT_I | BIT_F
    );
    cpu.step(&mut ram, NO_LINES);
    assert_eq!(cpu.state.cpsr & (psr::A | BIT_I | BIT_F), psr::A);

    // Thumb CPS is a NOP in User mode.
    let mut ram = Ram::new();
    ram.thumb(0x100, &[0xB677]);
    let mut cpu = boot(&mut ram, true);
    cpu.state.cpsr = Mode::User as u32 | BIT_T;
    cpu.step(&mut ram, NO_LINES);
    assert_eq!(cpu.state.cpsr, Mode::User as u32 | BIT_T);

    // Thumb ARMv6 instructions stay undefined on ARMv4T.
    for op in [0xB208_u16, 0xBA08, 0xB658, 0xB677] {
        let mut ram = Ram::new();
        ram.thumb(0x100, &[op]);
        let mut cpu = crate::Cpu::new();
        cpu.switch_mode(Mode::System as u32);
        cpu.state.cpsr = Mode::System as u32 | BIT_T;
        cpu.jump_to(&mut ram, 0x100);
        cpu.step(&mut ram, NO_LINES);
        assert_eq!(cpu.mode(), Some(Mode::Undefined), "{op:04x}");
    }
}

#[test]
fn armv6_legacy_aligned_and_unaligned_le_data() {
    assert_eq!(
        core::mem::size_of::<crate::Cpu>(),
        core::mem::size_of::<crate::State>()
    );
    assert!(!Core::new().unaligned());

    // U = 0, E = 0: legacy rotation on misaligned LDR and LDRH; LDRSH returns byte at addr.
    let mut ram = Ram::new();
    ram.arm(0x100, &[0xE591_0000, 0xE1D1_00B0, 0xE1D1_00F0]);
    ram.put32(0x400, 0x4433_8211);
    let mut cpu = boot(&mut ram, false);
    cpu.state.r[1] = 0x401;
    cpu.step(&mut ram, NO_LINES);
    assert_eq!(cpu.state.r[0], 0x1144_3382);
    // Misaligned LDRH rotates the 32-bit zero-extended halfword read (ARM7TDMI convention).
    cpu.step(&mut ram, NO_LINES);
    assert_eq!(cpu.state.r[0], 0x1100_0082);
    cpu.step(&mut ram, NO_LINES);
    assert_eq!(cpu.state.r[0], 0xFFFF_FF82);

    // U = 1, E = 0: unaligned ARM & Thumb LDR/STR/LDRH/STRH/LDRSH cross word boundaries.
    let mut ram = Ram::new();
    ram.arm(
        0x100,
        &[
            0xE591_0000,
            0xE581_2000,
            0xE1D1_30B0,
            0xE1D1_40F0,
            0xE1C1_50B0,
        ],
    );
    ram.put32(0x400, 0x4433_2211);
    ram.put32(0x404, 0x8877_6655);
    let mut cpu = boot(&mut ram, false).with_unaligned(true);
    assert!(cpu.unaligned());
    cpu.state.r[1] = 0x403;
    cpu.state.r[2] = 0xDEAD_BEEF;
    cpu.state.r[5] = 0x8055;
    cpu.step(&mut ram, NO_LINES);
    assert_eq!(cpu.state.r[0], 0x7766_5544);
    cpu.step(&mut ram, NO_LINES);
    assert_eq!(
        (ram.get32(0x400), ram.get32(0x404)),
        (0xEF33_2211, 0x88DE_ADBE)
    );
    cpu.step(&mut ram, NO_LINES);
    assert_eq!(cpu.state.r[3], 0x0000_BEEF);
    cpu.step(&mut ram, NO_LINES);
    assert_eq!(cpu.state.r[4], 0xFFFF_BEEF);
    cpu.step(&mut ram, NO_LINES);
    assert_eq!(ram.mem[0x403..0x405], [0x55, 0x80]);

    // U = 1, E = 0 in Thumb state.
    let (cpu, _) = run_thumb_unaligned(
        0x6808,
        &[(1, 0x401)],
        &[(0x400, 0x4433_2211), (0x404, 0x8877_6655)],
        false,
    );
    assert_eq!(cpu.state.r[0], 0x5544_3322);
    let (cpu, _) = run_thumb_unaligned(
        0x5E88,
        &[(1, 0x403), (2, 0)],
        &[(0x400, 0x8033_2211), (0x404, 0x8877_6685)],
        false,
    );
    assert_eq!(cpu.state.r[0], 0xFFFF_8580);
}

#[test]
fn armv6_big_endian_aligned_and_legacy_data() {
    // U = 0, E = 1: BE-8 aligned LDR/STR/LDRH/STRH/LDRSH, SWP.
    // Instruction fetch stays little-endian.
    let mut ram = Ram::new();
    ram.arm(
        0x100,
        &[
            0xE591_0000,
            0xE581_2000,
            0xE1D1_30B0,
            0xE1D1_40F0,
            0xE101_5096,
        ],
    );
    ram.mem[0x400..0x404].copy_from_slice(&[0x11, 0x22, 0x33, 0x44]);
    let mut cpu = boot(&mut ram, false);
    cpu.state.cpsr |= psr::E;
    cpu.state.r[1] = 0x400;
    cpu.state.r[2] = 0xAABB_CCDD;
    cpu.state.r[6] = 0x8012_3456;
    cpu.step(&mut ram, NO_LINES);
    assert_eq!(cpu.state.r[0], 0x1122_3344);
    cpu.step(&mut ram, NO_LINES);
    assert_eq!(ram.mem[0x400..0x404], [0xAA, 0xBB, 0xCC, 0xDD]);
    cpu.step(&mut ram, NO_LINES);
    assert_eq!(cpu.state.r[3], 0x0000_AABB);
    cpu.step(&mut ram, NO_LINES);
    assert_eq!(cpu.state.r[4], 0xFFFF_AABB);
    cpu.step(&mut ram, NO_LINES);
    assert_eq!(cpu.state.r[5], 0xAABB_CCDD);
    assert_eq!(ram.mem[0x400..0x404], [0x80, 0x12, 0x34, 0x56]);

    // U = 0, E = 1 misaligned LDR rotates BE-8 word; LDRSH returns byte at address.
    let mut ram = Ram::new();
    ram.arm(0x100, &[0xE591_0000, 0xE1D1_20F0]);
    ram.mem[0x400..0x404].copy_from_slice(&[0x11, 0x82, 0x33, 0x44]);
    let mut cpu = boot(&mut ram, false);
    cpu.state.cpsr |= psr::E;
    cpu.state.r[1] = 0x401;
    cpu.step(&mut ram, NO_LINES);
    assert_eq!(cpu.state.r[0], 0x4411_8233);
    cpu.step(&mut ram, NO_LINES);
    assert_eq!(cpu.state.r[2], 0xFFFF_FF82);
}

#[test]
fn armv6_big_endian_multi_and_unaligned_data() {
    // BE-8 STM/LDM and STRD/LDRD swap bytes within each word.
    let mut ram = Ram::new();
    ram.arm(0x100, &[0xE881_000C, 0xE891_0030, 0xE1C1_20F0, 0xE1C1_40D0]);
    let mut cpu = boot(&mut ram, false);
    cpu.state.cpsr |= psr::E;
    cpu.state.r[1] = 0x400;
    cpu.state.r[2] = 0x0102_0304;
    cpu.state.r[3] = 0x0506_0708;
    cpu.step(&mut ram, NO_LINES);
    assert_eq!(ram.mem[0x400..0x408], [1, 2, 3, 4, 5, 6, 7, 8]);
    cpu.step(&mut ram, NO_LINES);
    assert_eq!((cpu.state.r[4], cpu.state.r[5]), (0x0102_0304, 0x0506_0708));
    cpu.state.r[2] = 0x1122_3344;
    cpu.state.r[3] = 0x5566_7788;
    cpu.step(&mut ram, NO_LINES);
    assert_eq!(
        ram.mem[0x400..0x408],
        [0x11, 0x22, 0x33, 0x44, 0x55, 0x66, 0x77, 0x88]
    );
    cpu.step(&mut ram, NO_LINES);
    assert_eq!((cpu.state.r[4], cpu.state.r[5]), (0x1122_3344, 0x5566_7788));

    // BE-8 SRSDB and RFEIA swap bytes within LR/SPSR words.
    let mut ram = Ram::new();
    ram.arm(0x100, &[0xF96D_0513, 0xF8B3_0A00]);
    let mut cpu = boot(&mut ram, false);
    cpu.switch_mode(Mode::Irq as u32);
    cpu.state.cpsr |= psr::E;
    cpu.set_reg_in(Mode::Supervisor, 13, 0x500);
    cpu.state.r[14] = 0x0000_0200;
    let saved_cpsr = Mode::User as u32 | psr::E;
    cpu.set_spsr(saved_cpsr);
    cpu.step(&mut ram, NO_LINES);
    assert_eq!(ram.mem[0x4F8..0x4FC], [0x00, 0x00, 0x02, 0x00]);
    assert_eq!(ram.mem[0x4FC..0x500], saved_cpsr.to_be_bytes());
    cpu.state.r[3] = 0x4F8;
    cpu.step(&mut ram, NO_LINES);
    assert_eq!((cpu.mode(), cpu.next_address()), (Some(Mode::User), 0x200));
    assert_ne!(cpu.state.cpsr & psr::E, 0);

    // U = 1, E = 1: unaligned big-endian word and halfword load/store.
    let mut ram = Ram::new();
    ram.arm(0x100, &[0xE581_0000, 0xE591_2000, 0xE1C1_30B0, 0xE1D1_40B0]);
    let mut cpu = boot(&mut ram, false).with_unaligned(true);
    cpu.state.cpsr |= psr::E;
    cpu.state.r[1] = 0x403;
    cpu.state.r[0] = 0x1234_5678;
    cpu.state.r[3] = 0x9ABC;
    cpu.step(&mut ram, NO_LINES);
    assert_eq!(ram.mem[0x403..0x407], [0x12, 0x34, 0x56, 0x78]);
    cpu.step(&mut ram, NO_LINES);
    assert_eq!(cpu.state.r[2], 0x1234_5678);
    cpu.step(&mut ram, NO_LINES);
    assert_eq!(ram.mem[0x403..0x405], [0x9A, 0xBC]);
    cpu.step(&mut ram, NO_LINES);
    assert_eq!(cpu.state.r[4], 0x0000_9ABC);

    // U = 1, E = 1 in Thumb state, and address wrapping past 0xFFFF_FFFF.
    let (cpu, _) = run_thumb_unaligned(
        0x6808,
        &[(1, 0x401)],
        &[(0x400, 0x4433_2211), (0x404, 0x8877_6655)],
        true,
    );
    assert_eq!(cpu.state.r[0], 0x2233_4455);

    let mut ram = Ram::new();
    ram.arm(0x100, &[0xE591_0000]);
    ram.mem[0xFFFF] = 0xAA;
    ram.mem[0] = 0xBB;
    ram.mem[1] = 0xCC;
    ram.mem[2] = 0xDD;
    let mut cpu = boot(&mut ram, false).with_unaligned(true);
    cpu.state.r[1] = 0xFFFF_FFFF;
    cpu.step(&mut ram, NO_LINES);
    assert_eq!(cpu.state.r[0], 0xDDCC_BBAA);
}

fn run_thumb_unaligned(
    op: u16,
    registers: &[(usize, u32)],
    memory: &[(u32, u32)],
    big_endian: bool,
) -> (Core, Ram) {
    let mut ram = Ram::new();
    ram.thumb(0x100, &[op]);
    for &(at, value) in memory {
        ram.put32(at, value);
    }
    let mut cpu = boot(&mut ram, true).with_unaligned(true);
    if big_endian {
        cpu.state.cpsr |= psr::E;
    }
    for &(n, value) in registers {
        cpu.state.r[n] = value;
    }
    cpu.step(&mut ram, NO_LINES);
    (cpu, ram)
}

mod cost;
mod monitor;
