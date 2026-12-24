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
    // Words inside each row and the same words with one bit changed. The step 5 classes are
    // still undefined; a coprocessor that nobody answers is too.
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
                let trapped = cpu.mode() == Some(Mode::Undefined);
                assert_eq!(!trapped, expected, "{op:08x} {named:?}");
            }
        }
    }
}

#[test]
fn an_addition_is_undefined_on_armv4t() {
    for op in [0xE12F_FF33_u32, 0xE16F_0F11, 0xE102_0051, 0xE0C1_20D8] {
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
