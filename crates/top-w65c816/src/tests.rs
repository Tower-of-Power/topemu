// SPDX-License-Identifier: MPL-2.0
extern crate std;

use std::{collections::BTreeMap, vec::Vec};

use crate::{
    Cpu, CycleCompletion, CycleKind, CycleProposal, Dormant, InterruptLines, Registers,
    alu::{C, D, I, M, N, V, X, Z},
};

type Ram = BTreeMap<u32, u8>;

fn seed(e: bool) -> Registers {
    Registers {
        a: 0,
        x: 0,
        y: 0,
        s: 0x1ff,
        d: 0,
        pc: 0x8000,
        k: 0,
        dbr: 0,
        p: if e { M | X } else { 0 },
        e,
    }
}

fn program(regs: Registers, code: &[u8], data: &[(u32, u8)]) -> Ram {
    let mut ram: Ram = data.iter().copied().collect();
    let mut pc = regs.pc;
    for &byte in code {
        ram.insert(Cpu::bank(regs.k, pc), byte);
        pc = pc.wrapping_add(1);
    }
    ram
}

fn cycle(
    cpu: &mut Cpu,
    ram: &mut Ram,
    before: InterruptLines,
    after: InterruptLines,
) -> CycleProposal {
    let cycle = cpu.propose_cycle(before).unwrap();
    assert_eq!((*cpu).propose_cycle(after), Some(cycle));
    let data = if cycle.is_write() {
        ram.insert(cycle.addr, cycle.data);
        0
    } else {
        ram.get(&cycle.addr).copied().unwrap_or_default()
    };
    assert!(cpu.complete_cycle(CycleCompletion { data, lines: after }));
    cycle
}

fn step(cpu: &mut Cpu, ram: &mut Ram, lines: InterruptLines) -> Vec<CycleProposal> {
    let mut trace = Vec::new();
    for _ in 0..10 {
        trace.push(cycle(cpu, ram, lines, lines));
        if cpu.at_instruction_boundary() {
            return trace;
        }
    }
    panic!("instruction failed to retire: {trace:?}");
}

fn execute(regs: Registers, code: &[u8], data: &[(u32, u8)]) -> (Registers, Vec<CycleProposal>) {
    let mut cpu = Cpu::from_registers(regs);
    let mut ram = program(regs, code, data);
    let trace = step(&mut cpu, &mut ram, InterruptLines::default());
    (cpu.registers(), trace)
}

#[test]
fn mode_width_matrix() {
    let regs = Registers {
        a: 0x1234,
        ..seed(true)
    };
    let code = [
        0xfb,
        0xc2,
        M | X,
        0xe2,
        M,
        0xaa,
        0xeb,
        0x38,
        0xfb,
        0xc2,
        M | X,
    ];
    let mut ram = program(regs, &code, &[]);
    let mut cpu = Cpu::from_registers(regs);
    let lines = InterruptLines::default();
    step(&mut cpu, &mut ram, lines); // XCE
    assert!(!cpu.registers().e);
    assert_ne!(cpu.registers().p & C, 0);
    step(&mut cpu, &mut ram, lines); // REP
    assert_eq!(cpu.registers().p & (M | X), 0);
    step(&mut cpu, &mut ram, lines); // SEP M
    step(&mut cpu, &mut ram, lines); // TAX
    assert_eq!(cpu.registers().x, 0x1234);
    step(&mut cpu, &mut ram, lines); // XBA
    assert_eq!(cpu.registers().a, 0x3412);
    step(&mut cpu, &mut ram, lines); // SEC
    step(&mut cpu, &mut ram, lines); // XCE
    assert!(cpu.registers().e);
    step(&mut cpu, &mut ram, lines); // REP ignored for M/X
    assert_eq!(cpu.registers().p & (M | X | C), M | X);
    assert_eq!(cpu.registers().x, 0x34);
    assert_eq!(cpu.registers().s & 0xff00, 0x0100);

    for p in [0, M, X, M | X] {
        let regs = Registers {
            a: 0xab00,
            p,
            ..seed(false)
        };
        let (r, trace) = execute(regs, &[0xa9, 0x56, 0x34], &[]);
        assert_eq!(r.a, if p & M == 0 { 0x3456 } else { 0xab56 });
        assert_eq!(trace.len(), if p & M == 0 { 3 } else { 2 });
        let (r, trace) = execute(regs, &[0xa2, 0x78, 0x12], &[]);
        assert_eq!(r.x, if p & X == 0 { 0x1278 } else { 0x78 });
        assert_eq!(trace.len(), if p & X == 0 { 3 } else { 2 });
    }
}

#[test]
fn direct_page_low_penalty_and_wrap() {
    for e in [false, true] {
        for opcode in [0xa5, 0xb5, 0xb6, 0xb2, 0xa1, 0xb1, 0xa7, 0xb7, 0xd4] {
            let regs = Registers {
                d: 0x1200,
                p: M | X,
                ..seed(e)
            };
            let (_, aligned) = execute(regs, &[opcode, 0x11], &[]);
            for dl in 1..=0xff {
                let (_, misaligned) = execute(
                    Registers {
                        d: regs.d | dl,
                        ..regs
                    },
                    &[opcode, 0x11],
                    &[],
                );
                assert_eq!(aligned.len() + 1, misaligned.len(), "{opcode:02x}, E={e}");
                assert_eq!(misaligned[2].kind, CycleKind::Internal);
            }
        }
        let regs = Registers {
            d: 0x1201,
            a: 0x9900,
            p: M | X,
            ..seed(e)
        };
        let (r, trace) = execute(
            regs,
            &[0xa1, 0xfe],
            &[
                (0x12ff, 0x23),
                (0x1200, 0x10),
                (0x1300, 0x20),
                (0x1023, 0x46),
                (0x2023, 0x57),
            ],
        );
        assert_eq!(trace[5].addr, 0x1300);
        assert_eq!(r.a, 0x9957);

        let regs_aligned = Registers {
            d: 0x1200,
            x: 1,
            a: 0x9900,
            p: M | X,
            ..seed(e)
        };
        let (r_aligned, trace_aligned) = execute(
            regs_aligned,
            &[0xa1, 0xfe],
            &[
                (0x12ff, 0x23),
                (0x1200, 0x10),
                (0x1300, 0x20),
                (0x1023, 0x46),
                (0x2023, 0x57),
            ],
        );
        assert_eq!(trace_aligned[4].addr, if e { 0x1200 } else { 0x1300 });
        assert_eq!(r_aligned.a, if e { 0x9946 } else { 0x9957 });
    }
    let regs = Registers {
        d: 0x1200,
        pc: 0xffff,
        k: 0x27,
        ..seed(true)
    };
    let (_, short) = execute(regs, &[0xb2, 0xff], &[]);
    let (_, long) = execute(regs, &[0xa7, 0xff], &[]);
    let (_, pei) = execute(regs, &[0xd4, 0xff], &[]);
    assert_eq!(short[1].addr, 0x27_0000);
    assert_eq!(short[3].addr, 0x1200);
    assert_eq!(long[3].addr, 0x1300);
    assert_eq!(pei[3].addr, 0x1300);
}

#[test]
fn page_cross_and_branches() {
    for (load, store) in [(0xbd, 0x9d), (0xb9, 0x99), (0xb1, 0x91)] {
        for narrow in [false, true] {
            for cross in [false, true] {
                let base = if cross { 0xff } else { 0xfe };
                let regs = Registers {
                    x: 1,
                    y: 1,
                    p: M | if narrow { X } else { 0 },
                    ..seed(false)
                };
                let data = [(u32::from(base), base), (u32::from(base) + 1, 0x20)];
                let (_, read) = execute(regs, &[load, base, 0x20], &data);
                let (_, write) = execute(regs, &[store, base, 0x20], &data);
                let base_cycles = if load == 0xb1 { 5 } else { 4 };
                assert_eq!(read.len(), base_cycles + usize::from(!narrow || cross));
                assert_eq!(write.len(), base_cycles + 1);
            }
        }
    }
    for e in [false, true] {
        let regs = Registers {
            pc: 0x80fc,
            ..seed(e)
        };
        for opcode in [0x80, 0xd0] {
            let (r, trace) = execute(regs, &[opcode, 3], &[]);
            assert_eq!(r.pc, 0x8101);
            assert_eq!(trace.len(), 3 + usize::from(e));
        }
        let (_, trace) = execute(regs, &[0xd0, 3], &[]);
        let (_, untaken) = execute(
            Registers {
                p: regs.p | Z,
                ..regs
            },
            &[0xd0, 3],
            &[],
        );
        assert!(trace.len() > untaken.len());
        assert_eq!(execute(regs, &[0x82, 5, 0], &[]).1.len(), 4);
    }
    let regs = Registers {
        x: 1,
        y: 1,
        p: M,
        ..seed(false)
    };
    let (_, abs_long) = execute(regs, &[0xbf, 0xff, 0xff, 0xff], &[]);
    let (_, ind_long) = execute(
        regs,
        &[0xb7, 0x10],
        &[(0x10, 0xff), (0x11, 0xff), (0x12, 0xff)],
    );
    assert_eq!((abs_long.len(), ind_long.len()), (5, 6));
    assert_eq!(abs_long[4].addr, 0);
    assert_eq!(ind_long[5].addr, 0);
}

#[test]
fn rmw_write_order_and_lock() {
    for opcode in [0x06, 0x46, 0x26, 0x66, 0xe6, 0xc6, 0x04, 0x14] {
        for e in [false, true] {
            let regs = Registers {
                a: 0x1122,
                ..seed(e)
            };
            let (_, trace) = execute(regs, &[opcode, 0x10], &[(0x10, 0x81), (0x11, 0x40)]);
            assert!(trace[..2].iter().all(|row| !row.mlb));
            assert!(trace[2..].iter().all(|row| row.mlb));
            if e {
                assert_eq!(trace.len(), 5);
                assert_eq!(
                    (trace[3].kind, trace[3].addr, trace[3].data),
                    (CycleKind::DummyWrite, 0x10, 0x81)
                );
                assert!(!trace[3].valid_address());
                assert!(trace[3].dummy());
            } else {
                assert_eq!(trace.len(), 7);
                assert_eq!(trace[4].kind, CycleKind::Internal);
                assert_eq!((trace[5].addr, trace[6].addr), (0x11, 0x10));
                assert!(trace[5].is_write() && trace[6].is_write());
            }
        }
    }
}

fn decimal_oracle(a: u16, b: u16, status: u8, subtract: bool, digits: u32) -> (u16, u8) {
    // Work in signed base-16 digits so a borrow is explicit.
    let mut carry = i32::from(status & C != 0);
    let mut adjusted = 0i32;
    let mut top_before_adjustment = 0;
    for digit in 0..digits {
        let power = 16_i32.pow(digit);
        let lhs = i32::from(a) / power % 16;
        let rhs = i32::from(b) / power % 16;
        let sum = if subtract {
            lhs - rhs + carry - 1
        } else {
            lhs + rhs + carry
        };
        top_before_adjustment = sum;
        let corrected = if subtract {
            if sum < 0 { sum - 6 } else { sum }
        } else if sum >= 10 {
            sum + 6
        } else {
            sum
        };
        carry = i32::from(if subtract { sum >= 0 } else { corrected >= 16 });
        adjusted += corrected.rem_euclid(16) * power;
    }
    let result = u16::try_from(adjusted).unwrap();
    let sign_bit = 8 * 16_i32.pow(digits - 1);
    let negative = adjusted & sign_bit != 0;
    let signed_overflow = (top_before_adjustment & 8 != 0) != (i32::from(a) & sign_bit != 0)
        && ((a ^ b) & u16::try_from(sign_bit).unwrap() == 0) != subtract;
    let flags = (u8::from(negative) * N)
        | (u8::from(result == 0) * Z)
        | (u8::from(signed_overflow) * V)
        | (u8::try_from(carry).unwrap() * C);
    (result, flags)
}

#[test]
fn decimal_adc_sbc() {
    for (a, b) in (0..=255).flat_map(|a| (0..=255).map(move |b| (a, b))) {
        check_decimal(a, b, true);
    }
    for (a, b) in [
        (0x9999, 1),
        (0x0000, 1),
        (0x0000, 0),
        (0x8000, 0x7fff),
        (0x4999, 0x3001),
        (0x7fff, 0x0fff),
        (0xffff, 0xffff),
        (0x0010, 1),
    ] {
        check_decimal(a, b, false);
    }
}

fn check_decimal(a: u16, b: u16, narrow: bool) {
    for subtract in [false, true] {
        for carry in [0, C] {
            let a_full = a | if narrow { 0x5a00 } else { 0 };
            let p = D | carry | if narrow { M } else { 0 };
            let regs = Registers {
                a: a_full,
                p,
                ..seed(false)
            };
            let [lo, hi] = b.to_le_bytes();
            let (r, trace) = execute(regs, &[if subtract { 0xe9 } else { 0x69 }, lo, hi], &[]);
            let (value, flags) = decimal_oracle(a, b, p, subtract, if narrow { 2 } else { 4 });
            assert_eq!(
                (r.a, r.p & (N | V | Z | C)),
                (value | (a_full ^ a), flags),
                "{a:04x} {b:04x} {carry} {subtract}"
            );
            assert_eq!(trace.len(), if narrow { 2 } else { 3 });
        }
    }
}

#[test]
fn stack_wrap_old_and_new() {
    let regs = Registers {
        s: 0x100,
        ..seed(true)
    };
    for code in [&[0x48][..], &[0x20, 0, 0], &[0x00, 0]] {
        let (_, trace) = execute(regs, code, &[]);
        assert!(
            trace
                .iter()
                .filter(|row| row.is_write())
                .all(|row| row.addr >> 8 == 1)
        );
    }
    for code in [
        &[0x22, 0, 0, 0][..],
        &[0xfc, 0, 0],
        &[0x0b],
        &[0xf4, 0, 0],
        &[0xd4, 0],
        &[0x62, 0, 0],
    ] {
        let (r, trace) = execute(regs, code, &[]);
        assert!(trace.iter().any(|row| row.is_write() && row.addr == 0xff));
        assert_eq!(r.s >> 8, 1);
    }
    for opcode in [0x60, 0x40, 0x6b, 0x2b, 0xab] {
        let (_, trace) = execute(seed(true), &[opcode], &[]);
        assert_eq!(
            trace[3].addr,
            if matches!(opcode, 0x60 | 0x40) {
                0x100
            } else {
                0x200
            }
        );
    }
    let regs = Registers {
        s: 0xffff,
        ..seed(false)
    };
    for opcode in [0xa3, 0xb3] {
        let (_, trace) = execute(regs, &[opcode, 0], &[]);
        assert_eq!((trace[3].addr, trace[4].addr), (0xffff, 0));
    }
    let regs = Registers {
        dbr: 0xff,
        ..seed(false)
    };
    let (_, trace) = execute(regs, &[0xad, 0xff, 0xff], &[]);
    assert_eq!((trace[3].addr, trace[4].addr), (0xff_ffff, 0));
}

#[test]
fn interrupt_frames_and_sampling() {
    let clear = InterruptLines::default();
    for e in [false, true] {
        let regs = Registers {
            k: 0x72,
            p: seed(e).p | D,
            ..seed(e)
        };
        for (opcode, vector) in [
            (0, if e { 0xfffe } else { 0xffe6 }),
            (2, if e { 0xfff4 } else { 0xffe4 }),
        ] {
            let (r, trace) = execute(regs, &[opcode, 0xfe], &[(vector, 0x67), (vector + 1, 0x45)]);
            assert_eq!(trace.len(), if e { 7 } else { 8 });
            assert_eq!(trace[trace.len() - 3].data, regs.p);
            assert_eq!((r.k, r.pc, r.p & (I | D)), (0, 0x4567, I));
        }
        for (lines, vector) in [
            (
                InterruptLines { nmi: true, ..clear },
                if e { 0xfffa } else { 0xffea },
            ),
            (
                InterruptLines { irq: true, ..clear },
                if e { 0xfffe } else { 0xffee },
            ),
        ] {
            let mut cpu = Cpu::from_registers(regs);
            let mut ram = program(regs, &[0xea], &[]);
            let nop = step(&mut cpu, &mut ram, lines);
            assert_eq!(
                (nop[1].kind, nop[1].addr),
                (CycleKind::DummyRead, 0x72_8001)
            );
            let trace = step(&mut cpu, &mut ram, lines);
            assert_eq!(trace.len(), if e { 7 } else { 8 });
            assert_eq!(trace[trace.len() - 2].addr, vector);
            assert_eq!(
                trace[trace.len() - 3].data,
                if e { regs.p & !X } else { regs.p }
            );
        }

        let mut cpu = Cpu::from_registers(regs);
        let mut ram = program(regs, &[0xad, 0x34, 0x12], &[]);
        cycle(&mut cpu, &mut ram, clear, clear);
        cycle(
            &mut cpu,
            &mut ram,
            clear,
            InterruptLines {
                abort: true,
                ..clear
            },
        );
        let trace = step(&mut cpu, &mut ram, clear);
        assert_eq!(trace.len(), if e { 7 } else { 8 });
        assert_eq!(trace[0].addr, 0x72_8000);
        assert_eq!(trace[trace.len() - 2].addr, if e { 0xfff8 } else { 0xffe8 });
        assert_eq!(trace[trace.len() - 4].data, 0);

        let mut cpu = Cpu::from_registers(regs);
        let mut ram = Ram::new();
        let trace = step(
            &mut cpu,
            &mut ram,
            InterruptLines {
                reset: true,
                ..clear
            },
        );
        assert_eq!(trace.len(), 7);
        assert!(
            trace[2..5]
                .iter()
                .all(|row| row.kind == CycleKind::DummyRead)
        );
        assert_eq!(trace[5].addr, 0xfffc);
        assert!(cpu.registers().e);
        assert_eq!(cpu.registers().p & (M | X | I | D), M | X | I);
    }

    let irq = InterruptLines { irq: true, ..clear };
    let regs = Registers {
        p: I,
        ..seed(false)
    };
    let mut cpu = Cpu::from_registers(regs);
    let mut ram = program(regs, &[0x58, 0xea], &[]);
    assert_eq!(step(&mut cpu, &mut ram, irq)[1].kind, CycleKind::Internal);
    assert_eq!(step(&mut cpu, &mut ram, irq)[1].kind, CycleKind::DummyRead);
    assert_eq!(step(&mut cpu, &mut ram, irq)[6].addr, 0xffee);

    let regs = seed(false);
    let mut cpu = Cpu::from_registers(regs);
    let mut ram = program(regs, &[0x78], &[]);
    assert_eq!(step(&mut cpu, &mut ram, irq)[1].kind, CycleKind::DummyRead);
    assert_eq!(step(&mut cpu, &mut ram, irq)[6].addr, 0xffee);
}

#[test]
fn wai_stp_and_interrupted_block_move() {
    let clear = InterruptLines::default();
    let irq = InterruptLines { irq: true, ..clear };
    let nmi = InterruptLines { nmi: true, ..clear };
    for (p, lines, vector) in [
        (I, irq, None),
        (0, irq, Some(0xffee)),
        (I, nmi, Some(0xffea)),
    ] {
        let regs = Registers { p, ..seed(false) };
        let mut cpu = Cpu::from_registers(regs);
        let mut ram = program(regs, &[0xcb, 0xea], &[]);
        assert_eq!(step(&mut cpu, &mut ram, clear).len(), 3);
        assert_eq!(cpu.dormant(), Dormant::WaitingForInterrupt);
        assert!(cpu.propose_cycle(clear).is_none());
        assert_eq!(step(&mut cpu, &mut ram, lines)[0].kind, CycleKind::Internal);
        if let Some(vector) = vector {
            assert_eq!(step(&mut cpu, &mut ram, clear)[6].addr, vector);
        } else {
            assert_eq!(step(&mut cpu, &mut ram, clear)[0].addr, 0x8001);
        }
    }

    let regs = seed(true);
    let mut cpu = Cpu::from_registers(regs);
    let mut ram = program(regs, &[0xdb], &[]);
    assert_eq!(step(&mut cpu, &mut ram, clear).len(), 3);
    assert_eq!(cpu.dormant(), Dormant::Stopped);
    assert!(cpu.propose_cycle(irq).is_none());
    assert!(cpu.propose_cycle(nmi).is_none());
    assert_eq!(
        step(
            &mut cpu,
            &mut ram,
            InterruptLines {
                reset: true,
                ..clear
            }
        )
        .len(),
        7
    );

    for (opcode, second) in [(0x54, 2), (0x44, 0)] {
        let regs = Registers {
            a: 1,
            x: 1,
            y: 1,
            ..seed(false)
        };
        let mut cpu = Cpu::from_registers(regs);
        let mut ram = program(
            regs,
            &[opcode, 0x70, 0x60],
            &[
                (0x60_0001, 0x65),
                (0x60_0000 + second, 0x43),
                (0xffee, 0),
                (0xffef, 0x90),
                (0x9000, 0x40),
            ],
        );
        assert_eq!(step(&mut cpu, &mut ram, irq).len(), 7);
        assert_eq!(cpu.registers().pc, 0x8000);
        assert_eq!(step(&mut cpu, &mut ram, clear).len(), 8);
        assert_eq!(step(&mut cpu, &mut ram, clear).len(), 7); // RTI
        assert_eq!(cpu.registers().pc, 0x8000);
        assert_eq!(step(&mut cpu, &mut ram, clear).len(), 7);
        assert_eq!(cpu.registers().pc, 0x8003);
        assert_eq!(cpu.registers().a, 0xffff);
        assert_eq!(ram[&0x70_0001], 0x65);
        assert_eq!(ram[&(0x70_0000 + second)], 0x43);
    }
}

#[test]
fn binary_adc_sbc() {
    for (p, opcode, a, b, result, flags) in [
        (M, 0x69, 0xcc7f, 0x0001, 0xcc80, N | V),
        (M | C, 0xe9, 0xcc00, 0x0001, 0xccff, N),
        (M | C, 0xe9, 0xcc80, 0x0001, 0xcc7f, V | C),
        (0, 0x69, 0xffff, 0x0001, 0x0000, Z | C),
        (C, 0xe9, 0x8000, 0x0001, 0x7fff, V | C),
    ] {
        let regs = Registers {
            a,
            p,
            ..seed(false)
        };
        let [lo, hi] = u16::to_le_bytes(b);
        let (r, trace) = execute(regs, &[opcode, lo, hi], &[]);
        assert_eq!((r.a, r.p & (N | V | Z | C)), (result, flags));
        assert_eq!(trace.len(), if p & M != 0 { 2 } else { 3 });
    }
}

#[test]
fn abort_before_write_and_nmi_during_interrupt_entry() {
    let clear = InterruptLines::default();
    let abort = InterruptLines {
        abort: true,
        ..clear
    };
    let nmi = InterruptLines { nmi: true, ..clear };
    let regs = Registers {
        a: 0x4567,
        ..seed(false)
    };
    let mut cpu = Cpu::from_registers(regs);
    let mut ram = program(
        regs,
        &[0x8d, 0x34, 0x12],
        &[(0xffe8, 0), (0xffe9, 0x90), (0x9000, 0xea)],
    );
    for _ in 0..3 {
        cycle(&mut cpu, &mut ram, clear, clear);
    }
    let entry = cycle(&mut cpu, &mut ram, abort, nmi);
    assert_eq!((entry.kind, entry.addr), (CycleKind::DummyRead, 0x8000));
    assert_eq!(step(&mut cpu, &mut ram, clear).len(), 7);
    assert!(!ram.contains_key(&0x1234));
    assert_eq!(cpu.registers().a, 0x4567);
    assert_eq!(
        step(&mut cpu, &mut ram, clear)[1].kind,
        CycleKind::DummyRead
    );
    assert_eq!(step(&mut cpu, &mut ram, clear)[6].addr, 0xffea);
}
