// SPDX-License-Identifier: MPL-2.0
//! Integer, branch, trap and memory instructions, one at a time. Expected
//! values follow the architecture's definitions, written out by hand.

use top_ppc::reg::{msr, spr, xer};
use top_ppc::{Exception, ProgramCause, Step};

use super::{CODE, END, Machine, TOP, d, x};

#[test]
fn sums_with_carry_and_overflow() {
    const CA: u32 = xer::CA;
    const OV: u32 = xer::OV | xer::SO;
    // Extended opcode, carry in, a, b, result, XER after the form with OE.
    let cases = [
        (266, 0, 0x7FFF_FFFF, 1, TOP, OV), // add
        (266, CA, u32::MAX, 1, 0, CA),     // add leaves CA alone
        (10, 0, u32::MAX, 1, 0, CA),       // addc
        (10, CA, 1, 1, 2, 0),
        (138, CA, u32::MAX, 0, 0, CA), // adde
        (138, 0, TOP, TOP, 0, CA | OV),
        (202, CA, 0x7FFF_FFFF, 9, TOP, OV),     // addze
        (234, 0, TOP, 9, 0x7FFF_FFFF, CA | OV), // addme
        (234, CA, 0, 9, 0, CA),
        (40, 0, 3, 5, 2, 0),           // subf: b - a
        (8, 0, 3, 5, 2, CA),           // subfc: no borrow
        (8, CA, 5, 3, 0xFFFF_FFFE, 0), // subfc: borrow
        (136, 0, 3, 5, 1, CA),         // subfe: b - a - 1
        (200, CA, 0, 9, 0, CA),        // subfze
        (232, CA, 0, 9, u32::MAX, CA), // subfme
        (104, 0, TOP, 9, TOP, OV),     // neg
        (104, CA, 1, 9, u32::MAX, CA),
    ];
    for (extended, carry, a, b, result, status) in cases {
        let mut m = Machine::with(&[(4, a), (5, b)]);
        m.cpu.reg.xer = carry;
        m.run(x(extended | 512, 3, 4, 5) | 1);
        assert_eq!(m.gpr(3), result, "{extended} {a:x} {b:x}");
        assert_eq!(m.cpu.reg.xer, status, "{extended} {a:x} {b:x}");
        let order = match result as i32 {
            0 => 2,
            n if n < 0 => 8,
            _ => 4,
        };
        assert_eq!(m.cpu.reg.cr >> 28, order | status >> 31);
        // Without OE and Rc: the same sum, no overflow, no CR0.
        let mut m = Machine::with(&[(4, a), (5, b)]);
        m.cpu.reg.xer = carry;
        m.run(x(extended, 3, 4, 5));
        assert_eq!((m.gpr(3), m.cpu.reg.cr), (result, 0));
        assert_eq!(m.cpu.reg.xer, status & CA);
    }
}

#[test]
fn immediate_sums() {
    let mut m = Machine::with(&[(0, 77), (4, 5)]);
    m.run(d(14, 3, 0, 0xFFFF)); // addi with rA = 0 uses zero, not r0
    assert_eq!(m.gpr(3), u32::MAX);
    m.run(d(15, 3, 4, 0x8000)); // addis
    assert_eq!(m.gpr(3), 0x8000_0005);
    m.run(d(12, 3, 4, 0xFFFB)); // addic
    assert_eq!((m.gpr(3), m.cpu.reg.xer, m.cpu.reg.cr), (0, xer::CA, 0));
    m.run(d(13, 3, 0, 1)); // addic. uses r0 itself
    assert_eq!((m.gpr(3), m.cpu.reg.xer), (78, 0));
    assert_eq!(m.cpu.reg.cr >> 28, 4);
    m.run(d(8, 3, 4, 4)); // subfic: 4 - 5
    assert_eq!((m.gpr(3), m.cpu.reg.xer), (u32::MAX, 0));
    m.run(d(7, 3, 4, 0xFFFD)); // mulli
    assert_eq!(m.gpr(3), (-15_i32) as u32);
}

#[test]
fn products_and_quotients() {
    const OV: u32 = xer::OV | xer::SO;
    let minus = |n: i32| n.wrapping_neg() as u32;
    let cases = [
        (235, minus(3), 5, minus(15), 0), // mullw
        (235, 0x1_0000, 0x8000, TOP, OV),
        (491, minus(7), 2, minus(3), 0), // divw truncates
        (491, 7, minus(2), minus(3), 0),
        (459, minus(7), 2, 0x7FFF_FFFC, 0), // divwu
        // Undefined quotients are zero here (U-5009).
        (491, 7, 0, 0, OV),
        (491, TOP, u32::MAX, 0, OV),
        (459, 7, 0, 0, OV),
        (459, TOP, u32::MAX, 0, 0),
    ];
    for (extended, a, b, result, status) in cases {
        let mut m = Machine::with(&[(4, a), (5, b)]);
        m.run(x(extended | 512, 3, 4, 5));
        assert_eq!((m.gpr(3), m.cpu.reg.xer), (result, status), "{extended}");
    }
    let mut m = Machine::with(&[(4, u32::MAX), (5, 2)]);
    m.run(x(75, 3, 4, 5)); // mulhw
    m.run(x(11, 6, 4, 5)); // mulhwu
    assert_eq!((m.gpr(3), m.gpr(6)), (u32::MAX, 1));
}

#[test]
fn logic() {
    let (s, b) = (0xF0F0_00FF, 0xFF00_F00F);
    let cases = [
        (28, 0xF000_000F),  // and
        (60, 0x00F0_00F0),  // andc
        (444, 0xFFF0_F0FF), // or
        (412, 0xF0FF_0FFF), // orc
        (316, 0x0FF0_F0F0), // xor
        (124, 0x000F_0F00), // nor
        (476, 0x0FFF_FFF0), // nand
        (284, 0xF00F_0F0F), // eqv
        (922, 0x0000_00FF), // extsh
        (954, 0xFFFF_FFFF), // extsb
        (26, 0),            // cntlzw
    ];
    for (extended, result) in cases {
        let mut m = Machine::with(&[(3, s), (5, b)]);
        m.run(x(extended, 3, 4, 5));
        assert_eq!((m.gpr(4), m.cpu.reg.cr), (result, 0), "{extended}");
    }
    for (value, zeros) in [(0, 32), (1, 31), (0x0080_0000, 8)] {
        let mut m = Machine::with(&[(3, value)]);
        m.run(x(26, 3, 4, 0));
        assert_eq!(m.gpr(4), zeros);
    }
    for (opcode, result) in [
        (24, 0xF0F0_81FF),
        (25, 0xF1F1_00FF),
        (26, 0xF0F0_817E),
        (27, 0x7171_00FF),
        (28, 0x0000_0081),
        (29, 0x8080_0000),
    ] {
        let mut m = Machine::with(&[(3, s)]);
        m.run(d(opcode, 3, 4, 0x8181));
        assert_eq!(m.gpr(4), result, "{opcode}");
        assert_eq!(m.cpu.reg.cr != 0, opcode >= 28, "{opcode}");
    }
}

#[test]
fn shifts_and_rotates() {
    // srw, slw, sraw by a register: only the low six bits count.
    let value = 0x8000_0101;
    for (count, left, right, algebraic, carry) in [
        (0, value, value, value, false),
        (1, 0x0000_0202, 0x4000_0080, 0xC000_0080, true),
        (31, TOP, 1, u32::MAX, true),
        (32, 0, 0, u32::MAX, true),
        (63, 0, 0, u32::MAX, true),
        (64, value, value, value, false),
    ] {
        let mut m = Machine::with(&[(3, value), (5, count)]);
        m.run(x(24, 3, 6, 5));
        m.run(x(536, 3, 7, 5));
        m.run(x(792, 3, 8, 5));
        let results = [m.gpr(6), m.gpr(7), m.gpr(8)];
        assert_eq!(results, [left, right, algebraic], "{count}");
        assert_eq!(m.cpu.reg.carry() != 0, carry, "{count}");
    }
    // Positive numbers and exact shifts never set the carry.
    for (value, result) in [(0x7FFF_FFFF, 0x07FF_FFFF), (0xFFFF_FFF0, u32::MAX)] {
        let mut m = Machine::with(&[(3, value)]);
        m.cpu.reg.xer = xer::CA;
        m.run(x(824, 3, 4, 4)); // srawi
        assert_eq!((m.gpr(4), m.cpu.reg.xer), (result, 0));
    }
    let rotate = |opcode: u32, shift: u32, begin: u32, end: u32| {
        opcode << 26 | 3 << 21 | 4 << 16 | shift << 11 | begin << 6 | end << 1
    };
    for (word, result) in [
        (rotate(21, 8, 24, 31), 0x12),       // the top byte
        (rotate(21, 0, 28, 3), 0x1000_0008), // a mask that wraps
        (rotate(20, 8, 8, 23), 0xAA56_78AA), // insert into rA
        (rotate(23, 5, 0, 31), 0x7812_3456), // rlwnm by r5 = 0x38
    ] {
        let mut m = Machine::with(&[(3, 0x1234_5678), (4, 0xAAAA_AAAA), (5, 0x38)]);
        m.run(word);
        assert_eq!(m.gpr(4), result, "{word:08x}");
    }
}

#[test]
fn compares_and_condition_register() {
    // Signed and unsigned order differ for negative numbers.
    let mut m = Machine::with(&[(4, u32::MAX), (5, 1)]);
    m.cpu.reg.xer = xer::SO;
    m.run(x(0, 2 << 2, 4, 5)); // cmpw cr2
    m.run(x(32, 3 << 2, 4, 5)); // cmplw cr3
    m.run(d(11, 4 << 2, 4, 0xFFFF)); // cmpwi cr4,r4,-1
    m.run(d(10, 5 << 2, 4, 0xFFFF)); // cmplwi cr5,r4,0xffff
    assert_eq!(m.cpu.reg.cr, 0x0095_3500);

    let logic = |extended: u32| 19 << 26 | 3 << 21 | 4 << 16 | 5 << 11 | extended << 1;
    // Results for (a, b) = 00, 01, 10, 11, first pair in the lowest bit.
    for (extended, truth) in [
        (257, 0b1000), // crand
        (449, 0b1110), // cror
        (193, 0b0110), // crxor
        (225, 0b0111), // crnand
        (33, 0b0001),  // crnor
        (289, 0b1001), // creqv
        (129, 0b0100), // crandc
        (417, 0b1101), // crorc
    ] {
        for pair in 0..4_u32 {
            let mut m = Machine::new();
            m.cpu.reg.cr = (pair >> 1) << 27 | (pair & 1) << 26;
            let before = m.cpu.reg.cr;
            m.run(logic(extended));
            let bit = truth >> pair & 1;
            assert_eq!(m.cpu.reg.cr, before | bit << 28, "{extended} {pair}");
        }
    }

    let mut m = Machine::with(&[(3, 0x1234_5678)]);
    m.run(x(144, 3, 0, 0) | 0x81 << 12); // mtcrf 0x81,r3
    assert_eq!(m.cpu.reg.cr, 0x1000_0008);
    m.run(19 << 26 | 2 << 23 | 7 << 18); // mcrf cr2,cr7
    assert_eq!(m.cpu.reg.cr, 0x1080_0008);
    m.run(x(19, 6, 0, 0)); // mfcr
    assert_eq!(m.gpr(6), 0x1080_0008);
    m.cpu.reg.xer = xer::SO | xer::CA | 5;
    m.run(x(512, 1 << 2, 0, 0)); // mcrxr cr1
    assert_eq!((m.cpu.reg.cr, m.cpu.reg.xer), (0x1A80_0008, 5));
}

#[test]
fn branches() {
    let next = CODE + 4;
    let mut m = Machine::new();
    m.run(0x4BFF_FFF9); // bl .-8
    assert_eq!((m.cpu.reg.pc, m.cpu.reg.lr), (CODE - 8, next));
    m.run(0x4800_0102); // ba 0x100
    assert_eq!(m.cpu.reg.pc, CODE);
    // BO: counter before, condition bit, taken, counter after.
    for (bo, counter, condition, taken, after) in [
        (20, 5, false, true, 5),
        (12, 5, true, true, 5),
        (12, 5, false, false, 5),
        (4, 5, false, true, 5),
        (4, 5, true, false, 5),
        (16, 2, false, true, 1),
        (16, 1, false, false, 0),
        (16, 0, false, true, u32::MAX),
        (18, 1, false, true, 0),
        (18, 2, false, false, 1),
        (8, 2, true, true, 1),
        (8, 2, false, false, 1),
        (0, 2, false, true, 1),
        (0, 1, false, false, 0),
        (10, 1, true, true, 0),
        (2, 1, true, false, 0),
    ] {
        let mut m = Machine::new();
        m.cpu.reg.ctr = counter;
        m.cpu.reg.cr = if condition { TOP >> 6 } else { 0 };
        m.run(16 << 26 | bo << 21 | 6 << 16 | 0xFFF0 | 1); // bcl bo,6,.-16
        let target = if taken { CODE - 16 } else { next };
        assert_eq!((m.cpu.reg.pc, m.cpu.reg.ctr), (target, after), "{bo}");
        assert_eq!(m.cpu.reg.lr, next);
    }
    // blrl jumps to the old link register; its low bits are ignored.
    let mut m = Machine::new();
    m.cpu.reg.lr = 0x203;
    m.run(0x4E80_0021);
    assert_eq!((m.cpu.reg.pc, m.cpu.reg.lr), (0x200, next));
    let mut m = Machine::new();
    m.cpu.reg.ctr = 0x300;
    m.run(0x4E80_0420); // bctr
    assert_eq!((m.cpu.reg.pc, m.cpu.reg.ctr), (0x300, 0x300));
}

#[test]
fn traps() {
    let taken = Step::Exception(Exception::Program(ProgramCause::Trap));
    // TO bits: signed less, signed greater, equal, unsigned less, greater.
    for (a, b, hits) in [
        (1, 2, 0b10010),
        (u32::MAX, 2, 0b10001),
        (2, u32::MAX, 0b01010),
        (2, 2, 0b00100),
    ] {
        for bit in 0..5 {
            let to = 1 << bit;
            let mut m = Machine::with(&[(4, a), (5, b)]);
            let step = m.step(x(4, to, 4, 5));
            assert_eq!(step == taken, hits & to != 0, "{a:x} {b:x} {to:05b}");
            if step == taken {
                assert_eq!((m.cpu.reg.srr0, m.cpu.reg.pc), (CODE, 0x700));
            }
        }
    }
    let mut m = Machine::with(&[(4, u32::MAX)]);
    assert_eq!(m.step(d(3, 4, 4, 0xFFFF)), taken); // twi 4,r4,-1
}

#[test]
fn loads_and_stores() {
    let base = 0x1000_u32;
    let data = [0x81, 0x82, 0x83, 0x84];
    // D-form opcode, X-form extended opcode, whether it updates, result.
    for (opcode, extended, update, result) in [
        (34, 87, false, 0x81),
        (35, 119, true, 0x81),
        (40, 279, false, 0x8182),
        (41, 311, true, 0x8182),
        (42, 343, false, 0xFFFF_8182),
        (43, 375, true, 0xFFFF_8182),
        (32, 23, false, 0x8182_8384),
        (33, 55, true, 0x8182_8384),
    ] {
        for word in [d(opcode, 3, 4, 0xFFF0), x(extended, 3, 4, 5)] {
            let mut m = Machine::with(&[(4, base + 16), (5, (-16_i32) as u32)]);
            m.ram.0[0x1000..0x1004].copy_from_slice(&data);
            m.run(word);
            assert_eq!(m.gpr(3), result, "{word:08x}");
            assert_eq!(m.gpr(4), if update { base } else { base + 16 });
        }
    }
    for (opcode, extended, update, memory) in [
        (38, 215, false, 0x4400_0000),
        (39, 247, true, 0x4400_0000),
        (44, 407, false, 0x3344_0000),
        (45, 439, true, 0x3344_0000),
        (36, 151, false, 0x1122_3344),
        (37, 183, true, 0x1122_3344),
    ] {
        for word in [d(opcode, 3, 4, 0xFFF0), x(extended, 3, 4, 5)] {
            let registers = [(3, 0x1122_3344), (4, base + 16), (5, (-16_i32) as u32)];
            let mut m = Machine::with(&registers);
            m.run(word);
            assert_eq!(m.word(0x1000), memory, "{word:08x}");
            assert_eq!(m.gpr(4), if update { base } else { base + 16 });
        }
    }
    let mut m = Machine::with(&[(3, 0x1122_3344), (5, base)]);
    m.run(x(662, 3, 0, 5)); // stwbrx
    assert_eq!(m.word(0x1000), 0x4433_2211);
    m.run(x(534, 6, 0, 5)); // lwbrx
    m.run(x(790, 7, 0, 5)); // lhbrx
    assert_eq!((m.gpr(6), m.gpr(7)), (0x1122_3344, 0x3344));
    m.run(x(918, 6, 0, 5)); // sthbrx
    assert_eq!(m.word(0x1000), 0x4433_2211);
}

#[test]
fn a_faulting_update_leaves_the_base_register() {
    for word in [
        d(33, 3, 4, 8),
        d(37, 3, 4, 8),
        x(55, 3, 4, 5),
        x(183, 3, 4, 5),
    ] {
        let mut m = Machine::with(&[(3, 7), (4, END), (5, 8)]);
        assert_eq!(m.step(word), Step::Exception(Exception::MachineCheck));
        assert_eq!((m.gpr(3), m.gpr(4)), (7, END), "{word:08x}");
    }
}

#[test]
fn multiple_and_string_transfers() {
    let registers: Vec<_> = (0..32).map(|n| (n, 0x0101_0101 * n as u32)).collect();
    let mut m = Machine::with(&registers);
    m.cpu.reg.gpr[4] = 0x1000;
    m.run(d(47, 30, 4, 0)); // stmw r30
    assert_eq!((m.word(0x1000), m.word(0x1004)), (0x1E1E_1E1E, 0x1F1F_1F1F));
    m.run(d(46, 29, 4, 0xFFFC)); // lmw r29,-4(r4)
    assert_eq!(
        [m.gpr(29), m.gpr(30), m.gpr(31)],
        [0, 0x1E1E_1E1E, 0x1F1F_1F1F]
    );

    let bytes: Vec<u8> = (1..=32).collect();
    for (count, expected) in [
        (1, [0x0100_0000, 9]),
        (4, [0x0102_0304, 9]),
        (5, [0x0102_0304, 0x0500_0000]),
    ] {
        // lswi, and lswx with the count in XER; r31 is followed by r0.
        for immediate in [true, false] {
            let mut m = Machine::with(&[(0, 9), (4, 0x1000), (5, 0)]);
            m.ram.0[0x1000..0x1020].copy_from_slice(&bytes);
            if immediate {
                m.run(x(597, 31, 4, count));
            } else {
                m.cpu.reg.xer = count;
                m.run(x(533, 31, 4, 5));
            }
            assert_eq!([m.gpr(31), m.gpr(0)], expected, "{count}");
        }
    }
    // A count field of 0 moves 32 bytes; a count of 0 in XER moves none.
    let mut m = Machine::with(&[(4, 0x1000), (5, 0)]);
    m.ram.0[0x1000..0x1020].copy_from_slice(&bytes);
    m.run(x(597, 8, 4, 0));
    assert_eq!((m.gpr(8), m.gpr(15)), (0x0102_0304, 0x1D1E_1F20));
    m.run(x(533, 16, 4, 5));
    assert_eq!(m.gpr(16), 0);
    m.cpu.reg.gpr[4] = 0x1100;
    m.run(x(725, 15, 4, 6)); // stswi r15,r4,6
    assert_eq!((m.word(0x1100), m.word(0x1104)), (0x1D1E_1F20, 0));
    m.cpu.reg.xer = 3;
    m.run(x(661, 8, 4, 5)); // stswx
    assert_eq!(m.word(0x1100), 0x0102_0320);
    // A fault in the middle keeps what was already loaded.
    let mut m = Machine::with(&[(4, END - 4), (9, 7)]);
    m.ram.0[0x1FFC..].copy_from_slice(&[1, 2, 3, 4]);
    let step = m.step(x(597, 8, 4, 8));
    assert_eq!(step, Step::Exception(Exception::MachineCheck));
    assert_eq!((m.gpr(8), m.gpr(9)), (0x0102_0304, 7));
}

#[test]
fn reservations() {
    let store = x(150, 3, 0, 5) | 1;
    let mut m = Machine::with(&[(3, 0xCAFE), (5, 0x1000)]);
    m.run(store);
    assert_eq!((m.word(0x1000), m.cpu.reg.cr), (0, 0));
    m.run(x(20, 6, 0, 5)); // lwarx
    m.run(store);
    assert_eq!((m.word(0x1000), m.cpu.reg.cr), (0xCAFE, 2 << 28));
    // The store consumed the reservation.
    m.cpu.reg.gpr[3] = 1;
    m.run(store);
    assert_eq!((m.word(0x1000), m.cpu.reg.cr), (0xCAFE, 0));
}

#[test]
fn special_registers_and_privilege() {
    let field = |number: u32| (number & 31) << 16 | (number >> 5) << 11;
    let to = |number| x(467, 3, 0, 0) | field(number);
    let from = |number| x(339, 4, 0, 0) | field(number);
    let plain = [
        spr::LR,
        spr::CTR,
        spr::DSISR,
        spr::DAR,
        spr::DEC,
        spr::SDR1,
        spr::SRR0,
        spr::SRR1,
        spr::EAR,
        spr::DMISS,
        spr::DCMP,
        spr::HASH1,
        spr::HASH2,
        spr::IMISS,
        spr::ICMP,
        spr::RPA,
        spr::HID0,
        spr::IABR,
    ];
    let user = |m: &mut Machine| m.cpu.reg.set_msr(msr::ME | msr::PR);
    let privileged = Step::Exception(Exception::Program(ProgramCause::Privileged));
    let illegal = Step::Exception(Exception::Program(ProgramCause::Illegal));
    let banks = (spr::SPRG0..=spr::SPRG3).chain(spr::IBAT0U..spr::DBAT0U + 8);
    for number in plain.into_iter().chain(banks) {
        let mut m = Machine::with(&[(3, 0x8765_4321)]);
        m.run(to(number));
        m.run(from(number));
        assert_eq!(m.gpr(4), 0x8765_4321, "{number}");
        if number != spr::LR && number != spr::CTR {
            for word in [to(number), from(number)] {
                let mut m = Machine::new();
                user(&mut m);
                assert_eq!(m.step(word), privileged, "{number}");
            }
        }
    }
    // XER keeps its implemented bits only; PVR cannot be written.
    let mut m = Machine::with(&[(3, u32::MAX)]);
    m.run(to(spr::XER));
    m.run(from(spr::XER));
    assert_eq!(m.gpr(4), 0xE000_007F);
    m.run(from(spr::PVR));
    assert_eq!(m.gpr(4) >> 16, 3);
    for word in [to(spr::PVR), from(1023)] {
        assert_eq!(Machine::new().step(word), illegal);
    }
    // The time base: written through one pair of numbers, read by mftb.
    let mut m = Machine::with(&[(3, 0x1234_5678)]);
    m.run(to(spr::TBU_WRITE));
    m.cpu.advance_timebase(9);
    m.run(x(371, 4, 0, 0) | field(spr::TBU_READ));
    m.run(x(371, 5, 0, 0) | field(spr::TBL_READ));
    assert_eq!((m.gpr(4), m.gpr(5)), (0x1234_5678, 9));
    // mfmsr, mtmsr, rfi, mtsr and tlbie need the supervisor state.
    for word in [
        x(83, 3, 0, 0),
        x(146, 3, 0, 0),
        0x4C00_0064,
        x(210, 3, 0, 0),
        x(306, 0, 0, 3),
    ] {
        let mut m = Machine::new();
        user(&mut m);
        assert_eq!(m.step(word), privileged, "{word:08x}");
    }
}
