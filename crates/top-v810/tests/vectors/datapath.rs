// SPDX-License-Identifier: MPL-2.0

use super::{Asm, Board, Machine, START, Vector, check_vector, compare_cuts, load};
use top_v810::{BusResult, Lock, Op, Space, Width, WordBus, decode, instruction_len, psw::*};

#[test]
#[expect(
    clippy::too_many_lines,
    reason = "keep the complete vector table with its assertions"
)]
fn primary_map_and_selector_lengths_are_total() {
    use Op::*;
    let forms = [
        Mov,
        Add,
        Sub,
        Cmp,
        Shl,
        Shr,
        Jmp,
        Sar,
        Mul,
        Div,
        Mulu,
        Divu,
        Or,
        And,
        Xor,
        Not,
        MovImm,
        AddImm,
        Setf,
        CmpImm,
        ShlImm,
        ShrImm,
        IllegalShort,
        SarImm,
        Trap,
        Reti,
        Halt,
        IllegalShort,
        Ldsr,
        Stsr,
        IllegalShort,
        Sch0bsu,
        Bcond,
        Bcond,
        Bcond,
        Bcond,
        Bcond,
        Bcond,
        Bcond,
        Bcond,
        Movea,
        Addi,
        Jr,
        Jal,
        Ori,
        Andi,
        Xori,
        Movhi,
        LdB,
        LdH,
        IllegalShort,
        LdW,
        StB,
        StH,
        IllegalShort,
        StW,
        InB,
        InH,
        Caxi,
        InW,
        OutB,
        OutH,
        Cmpf,
        OutW,
    ];
    for (p, expected) in (0u16..).zip(forms) {
        let a = p << 10;
        assert_eq!(decode(a, 0).op, expected);
        assert_eq!(
            instruction_len(a),
            if p < 0x28 || [0x32, 0x36].contains(&p) {
                2
            } else {
                4
            }
        );
    }
    for selector in 0..64 {
        for ignored in [0, 0x3ff] {
            let expected = match selector {
                0 => Cmpf,
                2 => CvtWs,
                3 => CvtSw,
                4 => Addf,
                5 => Subf,
                6 => Mulf,
                7 => Divf,
                11 => TrncSw,
                _ => IllegalLong,
            };
            assert_eq!(decode(0xfbff, (selector << 10) | ignored).op, expected);
        }
    }
    for selector in 0..32 {
        let expected = match selector {
            0 => Sch0bsu,
            1 => Sch0bsd,
            2 => Sch1bsu,
            3 => Sch1bsd,
            8 => Orbsu,
            9 => Andbsu,
            10 => Xorbsu,
            11 => Movbsu,
            12 => Ornbsu,
            13 => Andnbsu,
            14 => Xornbsu,
            15 => Notbsu,
            _ => IllegalShort,
        };
        assert_eq!(decode(0x7fe0 | selector, 0xabcd).op, expected);
    }
    assert_eq!(decode(0x8b01, 0).branch_target(0), Some(0xffff_ff00));
    assert_eq!(decode(0x8aff, 0).branch_target(0), Some(254));
    assert_eq!(decode(0xaa00, 1).branch_target(0), Some(0xfe00_0000));
    assert_eq!(decode(0xa9ff, 0xffff).branch_target(0), Some(0x01ff_fffe));
}

#[test]
fn integer_register_and_immediate_vectors() {
    // Each tuple gives the encoding, original r2/r1, new r2 and ALU flags.
    let rows = [
        (0x00, 1, None, 7, 9, 9, CY | OV),
        (0x01, 1, None, u32::MAX, 1, 0, CY | Z),
        (0x01, 1, None, 0x7fff_ffff, 1, 0x8000_0000, S | OV),
        (0x02, 1, None, 0, 1, u32::MAX, CY | S),
        (0x03, 1, None, 0x8000_0000, 1, 0x8000_0000, OV),
        (0x04, 1, None, 3, 31, 0x8000_0000, S | CY),
        (0x05, 1, None, 0x8000_0000, 32, 0x8000_0000, S),
        (0x07, 1, None, 0xc000_0000, 31, u32::MAX, CY | S),
        (0x0c, 1, None, 0x8000_0000, 1, 0x8000_0001, CY | S),
        (0x0d, 1, None, 2, 1, 0, CY | Z),
        (0x0e, 1, None, 6, 3, 5, CY),
        (0x0f, 1, None, 6, 0, u32::MAX, CY | S),
        (0x10, 31, None, 12, 0, u32::MAX, CY | OV),
        (0x11, 16, None, 16, 0, 0, CY | Z),
        (0x12, 17, None, 3, 0, 1, CY | OV),
        (0x13, 31, None, 0, 0, 0, CY),
        (0x14, 31, None, 1, 0, 0x8000_0000, S),
        (0x15, 1, None, 1, 0, 0, CY | Z),
        (0x17, 1, None, 0x8000_0001, 0, 0xc000_0000, CY | S),
        (0x28, 1, Some(0xffff), 8, 1, 0, CY | OV),
        (0x29, 1, Some(1), 8, 0x7fff_ffff, 0x8000_0000, S | OV),
        (0x2c, 1, Some(0x7e00), 8, 0x8000_0001, 0x8000_7e01, CY | S),
        (0x2d, 1, Some(0xffff), 8, 0x8000_0001, 1, CY),
        (0x2e, 1, Some(0xffff), 8, 0x0000_ffff, 0, CY | Z),
        (0x2f, 1, Some(0xffff), 8, 0x0001_0001, 1, CY | OV),
    ];
    for (op, x, tail, a, b, result, flags) in rows {
        check_vector(
            Machine::one(op, x, 2, tail, a, b, CY | OV | FUD),
            &Vector {
                next_pc: START + if tail.is_some() { 6 } else { 4 },
                psw: flags | FUD,
                exception: None,
                registers: &[(2, result), (0, 0)],
                clocks: Some(if tail.is_some() { 3 } else { 1 }),
                beats: None,
            },
        );
    }
    let mut r0 = Machine::one(1, 1, 0, None, 0, 0x8000_0000, CY | OV);
    r0.retire();
    assert_eq!((r0.reg(0), r0.status()), (0, S));
}

#[test]
fn multiply_divide_timing_overflow_and_aliases() {
    for (op, a, b, result, r30, flags, clocks) in [
        (8, 0x8000_0000, 2, 0, u32::MAX, CY | OV | Z, 13),
        (10, u32::MAX, 2, 0xffff_fffe, 1, CY | OV | S, 13),
        (9, 0xffff_fff9, 3, 0xffff_fffe, u32::MAX, CY | S, 38),
        (9, 0x8000_0000, u32::MAX, 0x8000_0000, 0, CY | OV | S, 38),
        (11, u32::MAX, 2, 0x7fff_ffff, 1, CY, 36),
    ] {
        let machine = Machine::one(op, 1, 2, None, a, b, CY);
        check_vector(
            machine.clone(),
            &Vector {
                next_pc: START + 4,
                psw: flags,
                exception: None,
                registers: &[(2, result), (30, r30)],
                clocks: Some(clocks),
                beats: None,
            },
        );
        compare_cuts(machine);
    }
    for (op, clocks) in [(9, 38), (11, 36)] {
        let mut machine = Machine::one(op, 1, 2, None, 21, 0, CY | S);
        assert!(machine.cpu.set_register(30, 0x1234));
        check_vector(
            machine,
            &Vector {
                next_pc: 0xffff_ff80,
                psw: CY | S | EP | ID,
                exception: Some(0xff80),
                registers: &[(2, 21), (30, 0x1234)],
                clocks: Some(clocks),
                beats: None,
            },
        );
    }
    let mut machine = Machine::one(9, 30, 30, None, 0, 0, 0);
    assert!(machine.cpu.set_register(30, 7));
    machine.retire();
    assert_eq!(machine.reg(30), 1);
}

#[test]
#[expect(
    clippy::too_many_lines,
    reason = "keep the complete vector table with its assertions"
)]
fn ordered_data_memory_and_io_vectors() {
    use BusResult::{Read, Written};
    for (op, address, width, value, space, store, split, cycles) in [
        (
            0x30,
            0x2001,
            Width::Byte,
            0xffff_ff80,
            Space::Memory,
            false,
            false,
            3,
        ),
        (
            0x31,
            0x2000,
            Width::Half,
            0xffff_8025,
            Space::Memory,
            false,
            false,
            3,
        ),
        (
            0x33,
            0x2000,
            Width::Word,
            0xc137_8025,
            Space::Memory,
            false,
            true,
            5,
        ),
        (
            0x34,
            0x2001,
            Width::Byte,
            0x78,
            Space::Memory,
            true,
            false,
            1,
        ),
        (
            0x35,
            0x2000,
            Width::Half,
            0x5678,
            Space::Memory,
            true,
            false,
            1,
        ),
        (
            0x37,
            0x2000,
            Width::Word,
            0x1234_5678,
            Space::Memory,
            true,
            true,
            1,
        ),
        (0x38, 0x2001, Width::Byte, 0x80, Space::Io, false, false, 3),
        (
            0x39,
            0x2000,
            Width::Half,
            0x8025,
            Space::Io,
            false,
            false,
            3,
        ),
        (
            0x3b,
            0x2000,
            Width::Word,
            0xc137_8025,
            Space::Io,
            false,
            true,
            5,
        ),
        (0x3c, 0x2001, Width::Byte, 0x78, Space::Io, true, false, 1),
        (0x3d, 0x2000, Width::Half, 0x5678, Space::Io, true, false, 1),
        (
            0x3f,
            0x2000,
            Width::Word,
            0x1234_5678,
            Space::Io,
            true,
            true,
            1,
        ),
    ] {
        let mut machine = Machine::one(op, 1, 2, Some(0), 0x1234_5678, address, CY | Z);
        machine.board.word(0x2000, 0xc137_8025);
        load(
            &mut machine.board.io,
            0x2000,
            &0xc137_8025_u32.to_le_bytes(),
        );
        if split {
            machine.board.read = WordBus::Split16;
            machine.board.write = WordBus::Split16;
        }
        machine.board.wait = 7;
        let mut beats = vec![
            (
                Space::Fetch,
                START + 2,
                Width::Half,
                None,
                Read(u32::from(op) << 10 | 0x41),
            ),
            (Space::Fetch, START + 4, Width::Half, None, Read(0)),
        ];
        if split {
            for (offset, shift) in [(0, 0), (2, 16)] {
                let half = value >> shift & 0xffff;
                beats.push((
                    space,
                    address + offset,
                    Width::Half,
                    store.then_some(half),
                    if store { Written } else { Read(half) },
                ));
            }
        } else {
            let mask = if width == Width::Byte { 0xff } else { 0xffff };
            beats.push((
                space,
                address,
                width,
                store.then_some(value),
                if store { Written } else { Read(value & mask) },
            ));
        }
        check_vector(
            machine.clone(),
            &Vector {
                next_pc: START + 6,
                psw: CY | Z,
                exception: None,
                registers: &[(2, if store { 0x1234_5678 } else { value })],
                clocks: Some(cycles + 2),
                beats: Some(&beats),
            },
        );
        let result = compare_cuts(machine);
        assert_eq!(result.now, cycles + 2 + 7 * beats.len() as u64);
    }
    for (op, address, result) in [(0x39, 0x2001, 0xffff), (0x3b, 0x2002, u32::MAX)] {
        let mut machine = Machine::one(op, 1, 2, Some(0), 0, address, 0);
        machine.retire();
        assert_eq!(
            (machine.clocks, machine.reg(2), machine.board.effects.len()),
            (5, result, 2)
        );
    }
}

#[test]
fn caxi_mixed_widths_write_even_on_compare_failure() {
    for equal in [true, false] {
        let mut m = Machine::one(0x3a, 1, 30, Some(3), 0, 0x2000, 0);
        assert!(m.cpu.set_register(30, 0x40));
        let old = if equal { 0x40 } else { 0x41 };
        m.board.word(0x2000, old);
        m.board.write = WordBus::Split16;
        let m = compare_cuts(m);
        assert_eq!(
            (m.reg(30), m.board.inspect(0x2000), m.clocks),
            (old, old, 28)
        );
        assert_eq!(m.status(), if equal { Z } else { CY | S });
        let beats: Vec<_> = m
            .board
            .effects
            .iter()
            .skip(2)
            .map(|&(time, b, _)| (time, b.address, b.width, b.write, b.lock))
            .collect();
        assert_eq!(
            beats,
            [
                (28, 0x2000, Width::Word, None, Lock::Held),
                (28, 0x2000, Width::Half, Some(old), Lock::Held),
                (28, 0x2002, Width::Half, Some(0), Lock::Release)
            ]
        );
    }
    let mut m = Machine::one(0x3a, 1, 2, Some(0), 7, 0x2000, 0);
    assert!(m.cpu.set_register(30, 0xdead_beef));
    m.board.word(0x2000, 7);
    m.retire();
    assert_eq!((m.reg(2), m.board.inspect(0x2000)), (7, 0xdead_beef));
}

#[test]
fn producer_classes_select_pipeline_charges() {
    let mut asm = Asm::new();
    asm.op16(8, 1, 2);
    for op in [0x33, 0x33, 0x37, 0x34, 0x37, 0x3c, 0x3f] {
        asm.op32(op, 1, 2, 0);
    }
    let mut m = Machine::new(asm, &[(1, 0x2000)]);
    m.board = Board {
        read: WordBus::Split16,
        write: WordBus::Split16,
        ..m.board
    };
    let mut clocks = Vec::new();
    for _ in 0..8 {
        let before = m.clocks;
        m.retire();
        clocks.push(m.clocks - before);
    }
    assert_eq!(clocks, [13, 3, 6, 3, 4, 6, 3, 6]);
}
