// SPDX-License-Identifier: MPL-2.0
//! The executor against models written another way: additions one bit at a
//! time, shifts one step at a time, divisions checked by multiplying back.

use super::std::{format, vec, vec::Vec};
use super::{
    ARITHMETIC, CODE_BASE, CODE_OFFSET, CODE_SEGMENT, DATA_SEGMENT, EXTRA_SEGMENT, STACK_SEGMENT,
    STACK_TOP, TestBus, arithmetic, data, extra, machine, run_with, stack,
};
use crate::{
    Cpu, Event, Queue, Registers, Seg, Step,
    regs::{AF, CF, DF, OF, PF, SF, ZF, gpr},
};

/// Words that sit on the edges of the signed and unsigned ranges.
const WORDS: [u16; 14] = [
    0x0000, 0x0001, 0x0002, 0x000f, 0x0010, 0x00ff, 0x0100, 0x1234, 0x7ffe, 0x7fff, 0x8000, 0x8001,
    0xfffe, 0xffff,
];

/// One processor and bus used again for every case.
struct Rig {
    cpu: Cpu,
    bus: TestBus,
}

impl Rig {
    fn new() -> Self {
        let (cpu, bus) = machine(&[]);
        Self { cpu, bus }
    }

    /// Run one instruction with the given arithmetic flags.
    fn run(&mut self, code: &[u8], flags: u16) -> Step {
        self.bus.load(CODE_BASE, code);
        self.bus.reads.clear();
        self.bus.writes.clear();
        self.cpu.regs.set_seg(Seg::Cs, CODE_SEGMENT);
        self.cpu.regs.ip = CODE_OFFSET;
        self.cpu.queue = Queue::EMPTY;
        self.cpu.regs.gpr[gpr::SP] = STACK_TOP;
        self.cpu.regs.set_flag(ARITHMETIC, false);
        self.cpu.regs.set_flag(flags, true);
        self.cpu.step(&mut self.bus, false)
    }

    /// `op reg, reg` on `BX` / `BL` and `CX` / `CL`. Returns the result in
    /// the first and the flags.
    fn pair(&mut self, code: &[u8], a: u16, b: u16, flags: u16) -> (u16, u16) {
        self.cpu.regs.gpr[gpr::BX] = a;
        self.cpu.regs.gpr[gpr::CX] = b;
        self.run(code, flags);
        (self.cpu.regs.gpr[gpr::BX], arithmetic(&self.cpu))
    }
}

fn when(condition: bool, flag: u16) -> u16 {
    if condition { flag } else { 0 }
}

/// Sign, zero and parity of a result of `bits` bits.
fn describe(value: u16, bits: u32) -> u16 {
    let ones = (0..8).filter(|bit| value >> bit & 1 != 0).count();
    when(value >> (bits - 1) & 1 != 0, SF) | when(value == 0, ZF) | when(ones % 2 == 0, PF)
}

/// Add with a chain of one-bit adders. Subtraction adds the complement and
/// turns the carries round.
fn ripple(a: u16, b: u16, carry: bool, subtract: bool, bits: u32) -> (u16, u16) {
    let mut chain = carry != subtract;
    let mut result = 0;
    let (mut half, mut into_top) = (false, false);
    for bit in 0..bits {
        let x = a >> bit & 1 != 0;
        let y = (b >> bit & 1 != 0) != subtract;
        if bit == 4 {
            half = chain;
        }
        if bit == bits - 1 {
            into_top = chain;
        }
        result |= when(x ^ y ^ chain, 1 << bit);
        chain = [x, y, chain].iter().filter(|&&one| one).count() >= 2;
    }
    let flags = describe(result, bits)
        | when(chain != subtract, CF)
        | when(half != subtract, AF)
        | when(chain != into_top, OF);
    (result, flags)
}

/// The eight operations of the arithmetic group.
fn group_one(op: u8, a: u16, b: u16, carry: bool, bits: u32) -> (u16, u16) {
    let logic = |value| (value, describe(value, bits));
    match op {
        0 => ripple(a, b, false, false, bits),
        1 => logic(a | b),
        2 => ripple(a, b, carry, false, bits),
        3 => ripple(a, b, carry, true, bits),
        4 => logic(a & b),
        5 => ripple(a, b, false, true, bits),
        6 => logic(a ^ b),
        _ => (a, ripple(a, b, false, true, bits).1),
    }
}

#[test]
fn byte_arithmetic_over_all_operands() {
    let mut rig = Rig::new();
    for op in 0..8u8 {
        // op BL, CL.
        let code = [op * 8, 0xcb];
        for a in 0..=0xffu16 {
            for b in 0..=0xffu16 {
                for flags in [0, ARITHMETIC] {
                    let expected = group_one(op, a, b, flags & CF != 0, 8);
                    let actual = rig.pair(&code, a, b, flags);
                    assert_eq!(actual, expected, "op {op} {a:#x} {b:#x} {flags:#x}");
                }
            }
        }
    }
}

#[test]
fn word_arithmetic() {
    let mut rig = Rig::new();
    for op in 0..8u8 {
        for a in WORDS {
            for b in WORDS {
                for flags in [0, ARITHMETIC] {
                    let expected = group_one(op, a, b, flags & CF != 0, 16);
                    let actual = rig.pair(&[op * 8 + 1, 0xcb], a, b, flags);
                    assert_eq!(actual, expected, "op {op} {a:#x} {b:#x} {flags:#x}");
                    // The same through the immediate form.
                    let [low, high] = b.to_le_bytes();
                    let actual = rig.pair(&[0x81, 0xc3 | op << 3, low, high], a, 0, flags);
                    assert_eq!(actual, expected, "op {op} {a:#x}, imm {b:#x} {flags:#x}");
                }
            }
        }
    }
}

/// `INC`, `DEC`, `NEG`, `NOT` and `TEST` on bytes and words.
#[test]
fn one_operand_arithmetic() {
    let mut rig = Rig::new();
    let bytes = (0..=0xffu16).map(|value| (value, 8));
    for (value, bits) in bytes.chain(WORDS.map(|value| (value, 16))) {
        let wide = u8::from(bits == 16);
        let ones = if bits == 16 { 0xffff } else { 0xff };
        for flags in [0, ARITHMETIC] {
            for (field, subtract) in [(0, false), (1, true)] {
                let (result, new) = ripple(value, 1, false, subtract, bits);
                let expected = (result, new & !CF | flags & CF);
                let actual = rig.pair(&[0xfe + wide, 0xc3 | field << 3], value, 0, flags);
                assert_eq!(actual, expected, "INC/DEC {value:#x}");
            }
            let actual = rig.pair(&[0xf6 + wide, 0xdb], value, 0, flags);
            assert_eq!(
                actual,
                ripple(0, value, false, true, bits),
                "NEG {value:#x}"
            );
            let actual = rig.pair(&[0xf6 + wide, 0xd3], value, 0, flags);
            assert_eq!(actual, (value ^ ones, flags), "NOT {value:#x}");
            let actual = rig.pair(&[0x84 + wide, 0xcb], value, 0x5a5a & ones, flags);
            let expected = (value, describe(value & 0x5a5a & ones, bits));
            assert_eq!(actual, expected, "TEST {value:#x}");
        }
    }
}

/// One step at a time. The flags beyond the carry follow the reference
/// (U-4372).
fn shift_by_steps(op: u8, value: u16, count: u32, flags: u16, bits: u32) -> (u16, u16) {
    if op == 6 {
        return (0, flags);
    }
    let top = 1u16 << (bits - 1);
    let mut value = value;
    let mut carry = flags & CF != 0;
    for _ in 0..count {
        let (high, low) = (value & top != 0, value & 1 != 0);
        let left = matches!(op, 0 | 2 | 4);
        let entering = match op {
            0 => high,
            1 => low,
            2 | 3 => carry,
            4 | 5 => false,
            _ => high,
        };
        if left {
            value = (value & !top) << 1 | when(entering, 1);
            carry = high;
        } else {
            value = value >> 1 | when(entering, top);
            carry = low;
        }
    }
    let high = value & top != 0;
    let overflow = if matches!(op, 0 | 2 | 4) {
        high != carry
    } else {
        high != (value & top >> 1 != 0)
    };
    let new = when(carry, CF) | when(overflow, OF);
    if op >= 4 {
        (value, new | describe(value, bits))
    } else {
        (value, new | flags & (AF | SF | ZF | PF))
    }
}

#[test]
fn shifts_over_all_counts() {
    let mut rig = Rig::new();
    for op in 0..8u8 {
        for count in 0..64u8 {
            let bytes = (0..=0xffu16).map(|value| (value, 8));
            for (value, bits) in bytes.chain(WORDS.map(|value| (value, 16))) {
                let wide = u8::from(bits == 16);
                for flags in [0, ARITHMETIC] {
                    let expected = shift_by_steps(op, value, u32::from(count & 31), flags, bits);
                    let code = [0xc0 + wide, 0xc3 | op << 3, count];
                    let actual = rig.pair(&code, value, 0, flags);
                    assert_eq!(actual, expected, "op {op} {value:#x} by {count} {flags:#x}");
                }
            }
        }
    }
    // By one and by CL are the same operation.
    for op in 0..8u8 {
        for value in WORDS {
            let expected = shift_by_steps(op, value, 1, CF, 16);
            assert_eq!(rig.pair(&[0xd1, 0xc3 | op << 3], value, 0, CF), expected);
            assert_eq!(rig.pair(&[0xd3, 0xc3 | op << 3], value, 1, CF), expected);
        }
    }
}

/// Product by shifting and adding, on the magnitudes when signed.
fn product(a: u32, b: u32, bits: u32, signed: bool) -> u32 {
    let sign = 1 << (bits - 1);
    let full = 1u32 << bits;
    let magnitude = |value: u32| {
        if signed && value & sign != 0 {
            full - value
        } else {
            value
        }
    };
    let (x, y) = (magnitude(a), magnitude(b));
    let sum = (0..=bits)
        .filter(|bit| y >> bit & 1 != 0)
        .fold(0u32, |sum, bit| sum.wrapping_add(x << bit));
    let negative = signed && (a ^ b) & sign != 0;
    let sum = if negative { sum.wrapping_neg() } else { sum };
    if bits == 8 { sum & 0xffff } else { sum }
}

/// The carry of a multiply: the upper half holds more than the extension.
fn spills(product: u32, bits: u32, signed: bool) -> bool {
    let low = product & ((1 << bits) - 1);
    let upper = product >> bits;
    let extension = if signed && low >> (bits - 1) != 0 {
        if bits == 8 { 0xff } else { 0xffff }
    } else {
        0
    };
    upper != extension
}

#[test]
fn multiplies() {
    let mut rig = Rig::new();
    let bytes = (0..=0xffffu32).map(|pair| (pair & 0xff, pair >> 8, 8));
    let words = WORDS
        .iter()
        .flat_map(|&a| WORDS.map(|b| (u32::from(a), u32::from(b), 16)));
    for (a, b, bits) in bytes.chain(words) {
        let wide = u8::from(bits == 16);
        for signed in [false, true] {
            rig.cpu.regs.gpr[gpr::AX] = a as u16;
            rig.cpu.regs.gpr[gpr::DX] = 0;
            // MUL or IMUL by BL or BX.
            let code = [0xf6 + wide, if signed { 0xeb } else { 0xe3 }];
            let (_, flags) = rig.pair(&code, b as u16, 0, ARITHMETIC);
            let high = u32::from(rig.cpu.regs.gpr[gpr::DX]) << 16;
            let actual = high | u32::from(rig.cpu.regs.gpr[gpr::AX]);
            let expected = product(a, b, bits, signed);
            assert_eq!(actual, expected, "{a:#x} * {b:#x} signed {signed}");
            let carry = when(spills(expected, bits, signed), CF | OF);
            assert_eq!(flags, carry | ZF, "{a:#x} * {b:#x} signed {signed}");
        }
        if bits == 16 {
            // IMUL BX, CX, imm16 keeps the lower half.
            let [low, high] = (b as u16).to_le_bytes();
            let (value, flags) = rig.pair(&[0x69, 0xd9, low, high], 0, a as u16, 0);
            let expected = product(a, b, 16, true);
            assert_eq!(value, expected as u16);
            assert_eq!(flags, when(spills(expected, 16, true), CF | OF) | ZF);
        }
    }
}

/// A division is right when the quotient times the divisor plus the
/// remainder gives the dividend back and the remainder is small and has the
/// sign of the dividend. It is refused when the quotient does not fit.
fn check_division(rig: &mut Rig, dividend: u32, divisor: u16, bits: u32, signed: bool) {
    let wide = bits == 16;
    rig.cpu.regs.gpr[gpr::AX] = dividend as u16;
    rig.cpu.regs.gpr[gpr::DX] = (dividend >> 16) as u16;
    rig.cpu.regs.gpr[gpr::BX] = divisor;
    let code = [0xf6 + u8::from(wide), if signed { 0xfb } else { 0xf3 }];
    let event = rig.run(&code, 0).event;
    let (ax, dx) = (rig.cpu.regs.gpr[gpr::AX], rig.cpu.regs.gpr[gpr::DX]);
    let (quotient, remainder) = if wide { (ax, dx) } else { (ax & 0xff, ax >> 8) };
    // Read a value of `width` bits as a number.
    let number = |value: u32, width: u32| {
        let value = i64::from(value);
        if signed && value >> (width - 1) & 1 != 0 {
            value - (1 << width)
        } else {
            value
        }
    };
    let n = number(dividend, bits * 2);
    let d = number(u32::from(divisor), bits);
    let limit = if signed { 1 << (bits - 1) } else { 1 << bits };
    let fits = n.abs() < limit * d.abs();
    let context = format!("{dividend:#x} / {divisor:#x} bits {bits} signed {signed}");
    if fits {
        assert_eq!(event, Event::Executed, "{context}");
        let q = number(u32::from(quotient), bits);
        let r = number(u32::from(remainder), bits);
        assert_eq!(q * d + r, n, "{context}");
        assert!(r.abs() < d.abs(), "{context}");
        assert!(r == 0 || (r < 0) == (n < 0), "{context}");
    } else if signed && d == 0 && n == -(1 << (bits * 2 - 1)) {
        assert_eq!(event, Event::Executed, "{context}");
    } else {
        assert_eq!(event, Event::Interrupt(0), "{context}");
        assert_eq!(rig.bus.word(stack(STACK_TOP - 6)), CODE_OFFSET + 2);
    }
}

#[test]
fn divisions() {
    let mut rig = Rig::new();
    for signed in [false, true] {
        for divisor in [0, 1, 2, 3, 7, 0x10, 0x7f, 0x80, 0x81, 0xfe, 0xff] {
            for dividend in 0..=0xffff {
                check_division(&mut rig, dividend, divisor, 8, signed);
            }
        }
        for divisor in WORDS {
            for high in WORDS {
                for low in WORDS {
                    let dividend = u32::from(high) << 16 | u32::from(low);
                    check_division(&mut rig, dividend, divisor, 16, signed);
                }
            }
        }
    }
}

/// `DAA`, `DAS`, `AAA` and `AAS` for every `AL` and both carries in.
#[test]
fn decimal_adjustments() {
    let mut rig = Rig::new();
    for al in 0..=0xffu16 {
        for flags in [0, AF, CF, AF | CF] {
            for (opcode, subtract) in [(0x27, false), (0x2f, true)] {
                rig.cpu.regs.gpr[gpr::AX] = 0x5500 | al;
                rig.run(&[opcode], flags);
                let low = al & 15 > 9 || flags & AF != 0;
                let high = al > 0x99 || flags & CF != 0;
                let (mut value, mut overflow) = (al, 0);
                for amount in [when(low, 0x06), when(high, 0x60)] {
                    let (next, new) = ripple(value, amount, false, subtract, 8);
                    value = next;
                    overflow |= new & OF;
                }
                let expected = when(low, AF) | when(high, CF) | overflow | describe(value, 8);
                assert_eq!(
                    rig.cpu.regs.gpr[gpr::AX],
                    0x5500 | value,
                    "{opcode:#x} {al:#x}"
                );
                assert_eq!(
                    arithmetic(&rig.cpu),
                    expected,
                    "{opcode:#x} {al:#x} {flags:#x}"
                );
            }
            for (opcode, high) in [(0x37, 0x56), (0x3f, 0x54)] {
                rig.cpu.regs.gpr[gpr::AX] = 0x5500 | al;
                rig.run(&[opcode], flags);
                let adjust = al & 15 > 9 || flags & AF != 0;
                // Six more (or less) in the low digit.
                let six = if opcode == 0x37 { 6 } else { 10 };
                let (high, digit, new) = if adjust {
                    (high, (al + six) & 15, AF | CF | ZF)
                } else {
                    (0x55, al & 15, SF)
                };
                assert_eq!(rig.cpu.regs.gpr[gpr::AX], high << 8 | digit, "{al:#x}");
                assert_eq!(arithmetic(&rig.cpu), new | PF, "{opcode:#x} {al:#x}");
            }
        }
    }
}

/// `AAM` and `AAD` for every `AL` and every operand.
#[test]
fn digit_split_and_join() {
    let mut rig = Rig::new();
    for al in 0..=0xffu16 {
        for base in 1..=0xffu16 {
            rig.cpu.regs.gpr[gpr::AX] = 0xaa00 | al;
            rig.run(&[0xd4, base as u8], ARITHMETIC);
            let ax = rig.cpu.regs.gpr[gpr::AX];
            assert_eq!((ax >> 8) * base + (ax & 0xff), al, "AAM {al:#x} {base:#x}");
            assert!(ax & 0xff < base);
            assert_eq!(arithmetic(&rig.cpu), describe(ax & 0xff, 8));
            // AAD with the split digits puts the number back together.
            rig.run(&[0xd5, base as u8], 0);
            assert_eq!(rig.cpu.regs.gpr[gpr::AX], al, "AAD {al:#x} {base:#x}");
            let split = ((ax >> 8) * base, ax & 0xff);
            assert_eq!(
                arithmetic(&rig.cpu),
                ripple(split.0, split.1, false, false, 8).1
            );
        }
    }
}

// --- Addressing ----------------------------------------------------------

/// Every memory form, with every segment prefix and with sums that wrap at
/// 64 KiB.
#[test]
fn every_memory_operand() {
    // Base registers of each `rm` and whether the stack segment is default.
    let parts: [(&[usize], bool); 8] = [
        (&[gpr::BX, gpr::SI], false),
        (&[gpr::BX, gpr::DI], false),
        (&[gpr::BP, gpr::SI], true),
        (&[gpr::BP, gpr::DI], true),
        (&[gpr::SI], false),
        (&[gpr::DI], false),
        (&[gpr::BP], true),
        (&[gpr::BX], false),
    ];
    let prefixes: [(&[u8], Option<u16>); 5] = [
        (&[], None),
        (&[0x26], Some(EXTRA_SEGMENT)),
        (&[0x2e], Some(CODE_SEGMENT)),
        (&[0x36], Some(STACK_SEGMENT)),
        (&[0x3e], Some(DATA_SEGMENT)),
    ];
    let mut rig = Rig::new();
    for scale in [0x0101u16, 0x7ff3] {
        for (index, value) in (3u16..).zip([gpr::BX, gpr::BP, gpr::SI, gpr::DI]) {
            rig.cpu.regs.gpr[value] = scale.wrapping_mul(index);
        }
        for modrm in 0..0xc0u8 {
            let (mode, rm) = (modrm >> 6, usize::from(modrm & 7));
            for (prefix, replaced) in prefixes {
                let direct = mode == 0 && rm == 6;
                let (registers, on_stack) = if direct { (&[][..], false) } else { parts[rm] };
                let displacement: u16 = match mode {
                    0 if direct => 0xf0f1,
                    0 => 0,
                    1 => 0xffb2,
                    _ => 0xf0b2,
                };
                let offset = registers.iter().fold(displacement, |sum, &r| {
                    sum.wrapping_add(rig.cpu.regs.gpr[r])
                });
                let default = if on_stack {
                    STACK_SEGMENT
                } else {
                    DATA_SEGMENT
                };
                let segment = replaced.unwrap_or(default);
                // TEST [operand], AL reads one byte and stores nothing.
                let mut code = Vec::from(prefix);
                code.extend([0x84, modrm & 0xc7]);
                code.extend(displacement.to_le_bytes());
                rig.run(&code, 0);
                assert_eq!(
                    rig.bus.reads.last(),
                    Some(&Registers::physical(segment, offset)),
                    "modrm {modrm:#x} prefix {prefix:x?}"
                );
            }
        }
    }
}

/// The second byte of a word stays in the segment, and a segment near the
/// top of memory runs on from address zero.
#[test]
fn words_wrap() {
    // MOV AX, [0xffff].
    let (_, bus, _) = run_with(&[0xa1, 0xff, 0xff], |_, _| {});
    assert_eq!(bus.reads[..], [data(0xffff), data(0)]);
    let (_, bus, _) = run_with(&[0xa3, 0x0f, 0x00], |cpu, _| {
        cpu.regs.set_seg(Seg::Ds, 0xffff);
        cpu.regs.gpr[gpr::AX] = 0x1234;
    });
    assert_eq!(bus.writes, [(0xf_ffff, 0x34), (0, 0x12)]);
}

// --- Moves ---------------------------------------------------------------

/// Both directions and sizes of the register and memory moves.
#[test]
fn moves() {
    let mut rig = Rig::new();
    let start = [
        0x1110, 0x2221, 0x3332, 0x0400, 0x0800, 0x5554, 0x6665, 0x7776,
    ];
    for field in 0..8u8 {
        for wide in [false, true] {
            let bit = u8::from(wide);
            let read = |cpu: &Cpu, index: u8| {
                if wide {
                    cpu.regs.reg16(index)
                } else {
                    u16::from(cpu.regs.reg8(index))
                }
            };
            for rm in 0..8u8 {
                let register = 0xc0 | field << 3 | rm;
                rig.cpu.regs.gpr = start;
                let (source, other) = (read(&rig.cpu, field), read(&rig.cpu, rm));
                rig.run(&[0x88 + bit, register], 0);
                assert_eq!(read(&rig.cpu, rm), source, "MOV r/m, r {register:#x}");
                rig.cpu.regs.gpr = start;
                rig.run(&[0x8a + bit, register], 0);
                assert_eq!(read(&rig.cpu, field), other, "MOV r, r/m {register:#x}");
                rig.cpu.regs.gpr = start;
                rig.run(&[0x86 + bit, register], 0);
                assert_eq!(read(&rig.cpu, rm), source, "XCHG {register:#x}");
                assert_eq!(read(&rig.cpu, field), other, "XCHG {register:#x}");
            }
            // To and from [0x0010].
            let direct = field << 3 | 6;
            rig.cpu.regs.gpr = start;
            let source = read(&rig.cpu, field);
            rig.bus.set_word(data(0x0010), 0xeeee);
            rig.run(&[0x88 + bit, direct, 0x10, 0], 0);
            let stored = if wide { source } else { 0xee00 | source };
            assert_eq!(rig.bus.word(data(0x0010)), stored);
            rig.bus.set_word(data(0x0010), 0xc3a5);
            rig.run(&[0x8a + bit, direct, 0x10, 0], 0);
            let loaded = if wide { 0xc3a5 } else { 0x00a5 };
            assert_eq!(read(&rig.cpu, field), loaded);
            // Immediates.
            rig.run(&[0xb0 + 8 * bit + field, 0x5a, 0x3c], 0);
            let immediate = if wide { 0x3c5a } else { 0x005a };
            assert_eq!(read(&rig.cpu, field), immediate);
        }
        // XCHG AX, register.
        rig.cpu.regs.gpr = start;
        rig.run(&[0x90 + field], 0);
        assert_eq!(rig.cpu.regs.gpr[usize::from(field)], start[0]);
        assert_eq!(rig.cpu.regs.gpr[0], start[usize::from(field)]);
    }
    // Segment registers, except loads of CS, which move the program.
    for (field, segment) in [(0, Seg::Es), (2, Seg::Ss), (3, Seg::Ds)] {
        let (cpu, _, _) = run_with(&[0x8e, 0xc3 | field << 3], |cpu, _| {
            cpu.regs.gpr[gpr::BX] = 0x4321;
        });
        assert_eq!(cpu.regs.seg(segment), 0x4321);
        let (cpu, _, _) = run_with(&[0x8c, 0xc3 | field << 3], |cpu, _| {
            cpu.regs.set_seg(segment, 0x8765);
        });
        assert_eq!(cpu.regs.gpr[gpr::BX], 0x8765);
    }
}

/// Every register and segment register pushed and popped.
#[test]
fn pushes_and_pops() {
    for index in 0..8u8 {
        if usize::from(index) != gpr::SP {
            let (cpu, bus, _) = run_with(&[0x50 + index], |cpu, _| {
                cpu.regs.set_reg16(index, 0x4321);
            });
            assert_eq!(bus.word(stack(STACK_TOP - 2)), 0x4321);
            assert_eq!(cpu.regs.gpr[gpr::SP], STACK_TOP - 2);
        }
        let (cpu, _, _) = run_with(&[0x58 + index], |_, bus| {
            bus.set_word(stack(STACK_TOP), 0x4321);
        });
        assert_eq!(cpu.regs.reg16(index), 0x4321);
    }
    for (code, segment) in [(0x06, Seg::Es), (0x16, Seg::Ss), (0x1e, Seg::Ds)] {
        let (cpu, bus, _) = run_with(&[code], |_, _| {});
        let value = cpu.regs.seg(segment);
        assert_eq!(bus.word(stack(STACK_TOP - 2)), value);
        let (cpu, _, _) = run_with(&[code + 1], |_, bus| {
            bus.set_word(stack(STACK_TOP), 0x4321);
        });
        assert_eq!(cpu.regs.seg(segment), 0x4321);
    }
    // PUSH imm8 extends the sign; PUSH imm16; PUSH CS.
    for (code, value) in [
        (vec![0x6a, 0x80], 0xff80),
        (vec![0x68, 0x34, 0x12], 0x1234),
        (vec![0x0e], CODE_SEGMENT),
    ] {
        let (_, bus, _) = run_with(&code, |_, _| {});
        assert_eq!(bus.word(stack(STACK_TOP - 2)), value);
    }
}

// --- Strings -------------------------------------------------------------

/// Every string instruction in both sizes and directions: what it reads and
/// writes, how the indexes move, and which segment a prefix replaces.
#[test]
fn strings() {
    const SOURCE: u16 = 0x0100;
    const TARGET: u16 = 0x0200;
    let reads_source = |op: u8| matches!(op, 0xa4 | 0xa6 | 0xac | 0x6e);
    let uses_target = |op: u8| matches!(op, 0xa4 | 0xa6 | 0xaa | 0xae | 0x6c);
    for op in [0xa4, 0xa6, 0xaa, 0xac, 0xae, 0x6c, 0x6e] {
        for wide in [false, true] {
            for down in [false, true] {
                for prefixed in [false, true] {
                    // SS: before the instruction, or nothing.
                    let code = [0x36, op + u8::from(wide)];
                    let code = if prefixed { &code[..] } else { &code[1..] };
                    let source = if prefixed {
                        stack(SOURCE)
                    } else {
                        data(SOURCE)
                    };
                    let (cpu, bus, _) = run_with(code, |cpu, bus| {
                        cpu.regs.gpr[gpr::AX] = 0xa1b2;
                        cpu.regs.gpr[gpr::DX] = 0x0040;
                        cpu.regs.gpr[gpr::SI] = SOURCE;
                        cpu.regs.gpr[gpr::DI] = TARGET;
                        cpu.regs.set_flag(DF, down);
                        bus.set_word(source, 0xc3d4);
                        bus.set_word(extra(TARGET), 0xe5f6);
                        bus.ports[0x40..0x42].copy_from_slice(&[0x18, 0x07]);
                    });
                    let size = if wide { 2 } else { 1 };
                    let moved = |start: u16, used: bool| {
                        let delta = if used { size } else { 0 };
                        if down { start - delta } else { start + delta }
                    };
                    let context = format!("{op:#x} wide {wide} down {down}");
                    let (si, di) = (cpu.regs.gpr[gpr::SI], cpu.regs.gpr[gpr::DI]);
                    assert_eq!(si, moved(SOURCE, reads_source(op)), "{context}");
                    assert_eq!(di, moved(TARGET, uses_target(op)), "{context}");
                    // The low byte alone, or the word.
                    let merge = |old: u16, new: u16| {
                        if wide { new } else { old & 0xff00 | new & 0xff }
                    };
                    let target = match op {
                        0xa4 => merge(0xe5f6, 0xc3d4),
                        0xaa => merge(0xe5f6, 0xa1b2),
                        0x6c => merge(0xe5f6, 0x0718),
                        _ => 0xe5f6,
                    };
                    assert_eq!(bus.word(extra(TARGET)), target, "{context}");
                    let ax = if op == 0xac {
                        merge(0xa1b2, 0xc3d4)
                    } else {
                        0xa1b2
                    };
                    assert_eq!(cpu.regs.gpr[gpr::AX], ax, "{context}");
                    let limit = if wide { 0xffff } else { 0xff };
                    let bits = if wide { 16 } else { 8 };
                    let flags = match op {
                        0xa6 => ripple(0xc3d4 & limit, 0xe5f6 & limit, false, true, bits).1,
                        0xae => ripple(0xa1b2 & limit, 0xe5f6 & limit, false, true, bits).1,
                        _ => 0,
                    };
                    assert_eq!(arithmetic(&cpu), flags, "{context}");
                    let sent = [(0x40, 0xd4), (0x41, 0xc3)];
                    let sent = if op == 0x6e {
                        &sent[..usize::from(size)]
                    } else {
                        &[]
                    };
                    assert_eq!(bus.port_writes, sent, "{context}");
                }
            }
        }
    }
}
