// SPDX-License-Identifier: MPL-2.0

use top_x86::{AF, PF, SF, ZF};

use super::super::bench::{Bench, DATA, START};
use super::*;
use crate::exception::Exception;
use crate::regs::{DF, Seg};

const INITIAL: u32 = DF | AF | OF | SF | PF | ZF | 2;
const BIT_OPCODES: [u8; 4] = [0xa3, 0xab, 0xb3, 0xbb];

fn machine(width: Width, instruction: &[u8]) -> Bench {
    if width == Width::Dword {
        let mut bench = Bench::new(&[0x66]);
        bench.r.eip += 1;
        bench.code(instruction);
        bench.r.eip = START;
        bench
    } else {
        Bench::new(instruction)
    }
}

fn flag(on: bool, bit: u32) -> u32 {
    if on { bit } else { 0 }
}

fn result_flags(value: u32, width: Width) -> u32 {
    flag(value == 0, ZF)
        | flag(value & width.sign() != 0, SF)
        | flag((value as u8).count_ones() % 2 == 0, PF)
}

fn shift_reference(width: Width, op: u8, value: u32, count: u8, flags: u32) -> (u32, u32) {
    if count == 0 {
        return (value & width.mask(), flags);
    }

    // List the bits from low to high. For RCL/RCR the carry is the last
    // element of the ring.
    let mut bits = [false; 33];
    let len = width.bits() as usize;
    for (index, bit) in bits[..len].iter_mut().enumerate() {
        *bit = value & (1 << index) != 0;
    }
    bits[len] = flags & CF != 0;
    let mut carry = false;
    let mut overflow = false;
    for _ in 0..count {
        let old_sign = bits[len - 1];
        match op {
            0 => bits[..len].rotate_right(1),
            1 => bits[..len].rotate_left(1),
            2 => bits[..=len].rotate_right(1),
            3 => bits[..=len].rotate_left(1),
            4 | 6 => {
                bits.copy_within(..len - 1, 1);
                bits[0] = false;
            }
            5 | 7 => {
                carry = bits[0];
                bits.copy_within(1..len, 0);
                bits[len - 1] = op == 7 && old_sign;
            }
            _ => unreachable!(),
        }
        carry = match op {
            0 => bits[0],
            1 => bits[len - 1],
            2 | 3 => bits[len],
            4 | 6 => old_sign,
            _ => carry,
        };
        overflow = match op {
            1 | 3 => bits[len - 1] != bits[len - 2],
            _ => bits[len - 1] != old_sign,
        };
    }
    // A byte shifted out twice or three times over gives CF as at first.
    if width == Width::Byte && matches!(count, 16 | 24) {
        match op {
            4 | 6 => {
                carry = value & 1 != 0;
                overflow = carry;
            }
            5 => carry = value & 0x80 != 0,
            _ => {}
        }
    }
    let result = bits[..len]
        .iter()
        .rev()
        .fold(0, |value, &bit| (value << 1) | u32::from(bit));
    let mut out_flags = (flags & !(CF | OF)) | flag(carry, CF) | flag(overflow, OF);
    if op >= 4 {
        out_flags = (out_flags & !(SF | ZF | PF)) | AF | result_flags(result, width);
    }
    (result, out_flags)
}

#[test]
fn shift_and_rotate_counts() {
    for width in [Width::Byte, Width::Word, Width::Dword] {
        let full = u8::from(width != Width::Byte);
        let mut b = machine(width, &[]);
        let code_start = START + u32::from(width == Width::Dword);
        for op in 0..8 {
            for count in 0..32 {
                for flags in [INITIAL, INITIAL & !AF | CF] {
                    for value in [0, u32::MAX, 0x8123_8245, 0x5d00_1ffe] {
                        let (result, expected_flags) =
                            shift_reference(width, op, value, count, flags);
                        // Immediate and CL, including counts with high bits set.
                        for raw in [count, count + 224] {
                            for (code, len) in [
                                ([0xc0 + full, 0xc0 | (op << 3), raw], 3),
                                ([0xd2 + full, 0xc0 | (op << 3), 0], 2),
                            ] {
                                b.r.eip = code_start;
                                b.code(&code[..len]);
                                b.r.eip = START;
                                b.r.gpr[gpr::EAX] = value;
                                b.r.gpr[gpr::ECX] = 0xff00 | u32::from(raw);
                                b.r.eflags = flags;
                                b.done();
                                assert_eq!(b.r.eip, code_start + len as u32);
                                assert_eq!(b.r.gpr[gpr::EAX], value & !width.mask() | result);
                                assert_eq!(b.r.eflags, expected_flags, "{width:?} /{op}, {raw}");
                            }
                        }
                    }
                }
            }
        }
    }
}

#[test]
fn shift_and_rotate_memory_count_forms() {
    for width in [Width::Byte, Width::Word, Width::Dword] {
        for op in 0..8 {
            let full = u8::from(width != Width::Byte);
            for (opcode, count) in [(0xc0, 3), (0xd0, 1), (0xd2, 2)] {
                let code = [opcode + full, (op << 3) | 7, count];
                let len = if opcode == 0xc0 { 3 } else { 2 };
                let mut b = machine(width, &code[..len]);
                b.r.gpr[gpr::EBX] = 0x300;
                b.r.gpr[gpr::ECX] = u32::from(count);
                b.r.eflags = INITIAL | CF;
                let value = 0xab12_89e7;
                b.poke(DATA, 0x300, value, Width::Dword);
                let (expected, flags) = shift_reference(width, op, value, count, INITIAL | CF);
                b.done();
                assert_eq!(
                    b.peek(DATA, 0x300, Width::Dword),
                    value & !width.mask() | expected
                );
                assert_eq!(b.r.eflags, flags);
            }
        }
    }
}

fn double_reference(width: Width, right: bool, count: u32, dst: u32, src: u32) -> (u32, u32) {
    if count == 0 {
        return (dst, INITIAL & !AF);
    }
    let bits = width.bits();
    let (dst, src) = (u64::from(dst), u64::from(src));
    let (result, previous, carry) = if right {
        let pair = (src << bits) + dst;
        (
            pair >> count,
            pair >> (count - 1),
            dst & (1 << (count - 1)) != 0,
        )
    } else {
        let pair = (dst << bits) + src;
        (
            (pair << count) >> bits,
            (pair << (count - 1)) >> bits,
            dst & (1 << (bits - count)) != 0,
        )
    };
    let value = result as u32 & width.mask();
    let overflow = (previous ^ result) & u64::from(width.sign()) != 0;
    (
        value,
        DF | AF | 2 | flag(carry, CF) | flag(overflow, OF) | result_flags(value, width),
    )
}

#[test]
fn double_shifts_at_every_defined_count() {
    for width in [Width::Word, Width::Dword] {
        for (opcode, right) in [(0xa4, false), (0xac, true)] {
            for count in 0..width.bits() {
                for (raw, cl_form) in [(count, false), (count + 224, false), (count + 224, true)] {
                    for (dst, src, carry) in [
                        (0x8102_8001, 0xc046_4002, false),
                        (0x8102_8001, 0xc046_4002, true),
                        (0x1234_0000, 0, false),
                        (0x1234_0000, 0, true),
                    ] {
                        let code = [0x0f, opcode + u8::from(cl_form), 0xd0, raw as u8];
                        let mut b = machine(width, &code[..if cl_form { 3 } else { 4 }]);
                        b.r.gpr[gpr::EAX] = dst;
                        b.r.gpr[gpr::EDX] = src;
                        b.r.gpr[gpr::ECX] = raw;
                        b.r.eflags = INITIAL & !AF | flag(carry, CF);
                        let (result, flags) = double_reference(
                            width,
                            right,
                            count,
                            dst & width.mask(),
                            src & width.mask(),
                        );
                        // Only a zero count keeps the old carry.
                        let flags = flags | flag(carry && count == 0, CF);
                        b.done();
                        assert_eq!(b.r.gpr[gpr::EAX], dst & !width.mask() | result);
                        assert_eq!(b.r.gpr[gpr::EDX], src);
                        assert_eq!(b.r.eflags, flags, "{width:?} {opcode:02x}, {raw}");
                    }
                }
            }
        }
    }
}

#[test]
fn word_double_shift_counts_at_and_above_width() {
    for (opcode, count, value, carry, overflow) in [
        (0xa4, 16, 0x4002, true, true),
        (0xa4, 17, 0x8004, false, true),
        (0xa4, 31, 0x2001, true, true),
        (0xac, 16, 0x4002, true, true),
        (0xac, 17, 0x2001, false, false),
        (0xac, 31, 0x8004, true, true),
    ] {
        for old in [0, CF] {
            let mut b = Bench::new(&[0x0f, opcode, 0xd0, count]);
            b.r.gpr[gpr::EAX] = 0x8765_8001;
            b.r.gpr[gpr::EDX] = 0xfedc_4002;
            b.r.eflags = INITIAL | old;
            b.done();
            assert_eq!(b.r.gpr[gpr::EAX], 0x8765_0000 | value);
            assert_eq!(
                b.r.eflags,
                DF | AF
                    | 2
                    | flag(carry, CF)
                    | flag(overflow, OF)
                    | result_flags(value, Width::Word)
            );
        }
    }
}

#[test]
fn double_shift_memory_forms() {
    for width in [Width::Word, Width::Dword] {
        for opcode in [0xa4, 0xa5, 0xac, 0xad] {
            for old in [0, CF] {
                let code = [0x0f, opcode, 0x17, 3];
                let mut b = machine(width, &code[..if opcode & 1 == 0 { 4 } else { 3 }]);
                b.r.gpr[gpr::EDX] = 0xfedc_ba98;
                b.r.gpr[gpr::EBX] = 0x300;
                b.r.gpr[gpr::ECX] = 3;
                b.r.eflags = INITIAL | old;
                let dst = 0x8123_4567;
                b.poke(DATA, 0x300, dst, Width::Dword);
                let (value, flags) = double_reference(
                    width,
                    opcode & 8 != 0,
                    3,
                    dst & width.mask(),
                    0xfedc_ba98 & width.mask(),
                );
                b.done();
                assert_eq!(
                    b.peek(DATA, 0x300, Width::Dword),
                    dst & !width.mask() | value
                );
                assert_eq!(b.r.eflags, flags);
            }
        }
    }
}

#[test]
fn bit_tests_on_registers_and_immediate_indexed_memory() {
    for width in [Width::Word, Width::Dword] {
        let mask = width.sign();
        for (operation, opcode) in BIT_OPCODES.into_iter().enumerate() {
            for immediate in [false, true] {
                for memory in [false, true] {
                    if memory && !immediate {
                        continue; // Covered by the signed bit-string tests.
                    }
                    let place = if memory { 7 } else { 0xc0 };
                    let code = if immediate {
                        [0x0f, 0xba, place | (((operation as u8) + 4) << 3), 0xff]
                    } else {
                        [0x0f, opcode, place | 0x10, 0]
                    };
                    for old in [false, true] {
                        let mut b = machine(width, &code[..if immediate { 4 } else { 3 }]);
                        let initial = 0x8765_0001 & !mask | flag(old, mask);
                        b.r.gpr[gpr::EAX] = initial;
                        b.r.gpr[gpr::EDX] = u32::MAX;
                        b.r.gpr[gpr::EBX] = 0x300;
                        b.r.eflags = INITIAL | flag(!old, CF);
                        b.poke(DATA, 0x300, initial, Width::Dword);
                        b.poke(DATA, 0x304, 0xdead_beef, Width::Dword);
                        b.done();
                        let new = [old, true, false, !old][operation];
                        let result = if memory {
                            assert_eq!(b.peek(DATA, 0x304, Width::Dword), 0xdead_beef);
                            b.peek(DATA, 0x300, Width::Dword)
                        } else {
                            b.r.gpr[gpr::EAX]
                        };
                        assert_eq!(result, initial & !mask | flag(new, mask));
                        // The two bits below the tested one are equal: no OF.
                        assert_eq!(b.r.eflags, INITIAL & !OF | flag(old, CF));
                        if operation == 0 && memory {
                            assert_eq!(b.ram.accesses, width.bytes() as usize / 2);
                        }
                    }
                }
            }
        }
    }
}

#[test]
fn bit_tests_set_overflow_from_the_two_bits_below() {
    for (width, value, bit, overflow) in [
        (Width::Word, 0x0010, 5, true),
        (Width::Word, 0x0010, 6, true),
        (Width::Word, 0x0018, 5, false),
        (Width::Word, 0x0010, 4, false),
        (Width::Word, 0x8000, 0, true),
        (Width::Word, 0x8000, 1, true),
        (Width::Word, 0xc000, 0, false),
        (Width::Dword, 0x8000, 0, false),
        (Width::Dword, 0x8000_0000, 1, true),
        (Width::Dword, 0x4000_0000, 0, true),
    ] {
        for operation in 4..8 {
            for old in [0, OF] {
                let mut b = machine(width, &[0x0f, 0xba, 0xc0 | (operation << 3), bit]);
                b.r.gpr[gpr::EAX] = value;
                b.r.eflags = INITIAL & !OF | old;
                b.done();
                assert_eq!(b.r.flag(OF), overflow, "{width:?} {value:x} {bit}");
            }
        }
    }
}

#[test]
fn an_immediate_bit_offset_wraps_at_the_operand_width() {
    for (width, value) in [(Width::Word, 1), (Width::Dword, 0x1_0000)] {
        let mut b = machine(width, &[0x0f, 0xba, 0xe0, 16]); // BT AX/EAX, 16
        b.r.gpr[gpr::EAX] = value;
        b.r.eflags = INITIAL;
        b.done();
        assert!(b.r.flag(CF), "{width:?}");
    }
}

#[test]
fn signed_bit_string_offsets() {
    for width in [Width::Word, Width::Dword] {
        let bits = width.bits() as i32;
        let bytes = width.bytes();
        for (offset, start, bit) in [
            (-1, 0x300 - bytes, bits - 1),
            (-bits, 0x300 - bytes, 0),
            (-bits - 1, 0x300 - 2 * bytes, bits - 1),
            (bits, 0x300 + bytes, 0),
            (bits + 1, 0x300 + bytes, 1),
        ] {
            for (operation, opcode) in BIT_OPCODES.into_iter().enumerate() {
                let mut b = machine(width, &[0x0f, opcode, 0x17]); // [BX], DX/EDX
                b.r.gpr[gpr::EBX] = 0x300;
                b.r.gpr[gpr::EDX] = offset as u32;
                b.r.eflags = INITIAL | CF;
                let old = operation == 2;
                let mask = 1 << bit;
                b.poke(DATA, start, flag(old, mask), width);
                b.poke(DATA, 0x300, 0x5aa5_5aa5, width);
                let left = b.peek(DATA, start - 1, Width::Byte);
                let right = b.peek(DATA, start + bytes, Width::Byte);
                b.done();
                assert_eq!(
                    b.peek(DATA, start, width),
                    flag(matches!(operation, 1 | 3), mask)
                );
                assert_eq!(b.peek(DATA, 0x300, width), 0x5aa5_5aa5 & width.mask());
                assert_eq!(b.r.eflags, INITIAL & !OF | flag(old, CF));
                assert_eq!(b.peek(DATA, start - 1, Width::Byte), left);
                assert_eq!(b.peek(DATA, start + bytes, Width::Byte), right);
            }
        }
    }
}

#[test]
fn bit_string_address_wrap_and_large_offsets() {
    for (width, wide, base, index, at, expected) in [
        (Width::Word, false, 0, u32::MAX, 0xfffe, 0x8000),
        (Width::Word, false, 0xfffe, 17, 0, 2),
        (Width::Word, false, 0xffff, 16, 1, 1), // Only the adjusted operand must fit.
        (Width::Word, false, 0x200, 0x7fff, 0x11fe, 0x8000),
        (Width::Word, false, 0x200, 0x8000, 0xf200, 1),
        (Width::Dword, true, 0x1000_0300, 0x8000_0021, 0x304, 2),
        (Width::Dword, true, 0xf000_0300, 0x7fff_ffe0, 0x2fc, 1),
    ] {
        let code = [0x67, 0x0f, 0xab, if wide { 0x13 } else { 0x17 }];
        let mut b = machine(width, &code[usize::from(!wide)..]);
        b.r.gpr[gpr::EBX] = base;
        b.r.gpr[gpr::EDX] = index;
        b.done();
        assert_eq!(b.peek(DATA, at, width), expected);
        assert!(!b.r.flag(CF));
    }
}

#[test]
fn bit_scans_select_an_index_or_keep_destination() {
    for width in [Width::Word, Width::Dword] {
        for opcode in [0xbc, 0xbd] {
            for memory in [false, true] {
                let top = width.bits() - 1;
                let high = flag(width == Width::Dword, SF);
                // The value, then index and flags of BSF and of BSR.
                for (value, forward, reverse) in [
                    (0, (0, ZF | PF), (0, ZF | PF)),
                    (1, (0, SF | AF | PF), (0, SF | AF | PF | OF)),
                    (3, (0, SF | AF | CF), (1, SF | AF | CF | OF)),
                    (6, (1, 0), (2, SF | AF | PF | CF | OF)),
                    (7, (0, SF | AF | PF | CF), (2, SF | AF | PF | CF)),
                    (8, (3, PF), (3, SF | AF)),
                    (0x8080, (7, 0), (15, high)),
                    (width.sign() | 1, (0, AF | PF | OF), (top, AF | PF)),
                    (width.sign() | 4, (2, 0), (top, AF | PF)),
                ] {
                    let mut b = machine(width, &[0x0f, opcode, if memory { 7 } else { 0xc2 }]);
                    let old = 0xdead_beef;
                    b.r.gpr[gpr::EAX] = old;
                    b.r.gpr[gpr::EBX] = 0x300;
                    b.r.gpr[gpr::EDX] = value | (0xface_0000 & !width.mask());
                    b.r.eflags = (INITIAL & !ZF) | flag(value != 0, ZF) | CF;
                    b.poke(DATA, 0x300, value, width);
                    b.done();
                    let (index, flags) = if opcode == 0xbc { forward } else { reverse };
                    assert_eq!(
                        b.r.gpr[gpr::EAX],
                        if value == 0 {
                            old
                        } else {
                            old & !width.mask() | index
                        }
                    );
                    assert_eq!(b.r.eflags, DF | 2 | flags, "{opcode:x} {value:x}");
                }
            }
        }
    }
}

fn operand_fault(b: &mut Bench, exception: Exception) {
    b.r.eflags = INITIAL | CF;
    b.poke(DATA, 0xfffc, 0xface_cafe, Width::Dword);
    b.faults(exception);
    assert_eq!(b.ram.accesses, 0);
    assert_eq!(b.peek(DATA, 0xfffc, Width::Dword), 0xface_cafe);
}

#[test]
fn shift_rotate_and_double_shift_fault_before_data_access() {
    for width in [Width::Byte, Width::Word, Width::Dword] {
        let full = u8::from(width != Width::Byte);
        for op in 0..8 {
            for (opcode, count) in [(0xc0, 1), (0xc0, 32), (0xd0, 1), (0xd2, 1), (0xd2, 32)] {
                let code = [opcode + full, (op << 3) | 7, count];
                let mut b = machine(width, &code[..if opcode == 0xc0 { 3 } else { 2 }]);
                b.r.gpr[gpr::EBX] = 0xffff;
                b.r.gpr[gpr::ECX] = u32::from(count);
                if width == Width::Byte {
                    b.r.seg[Seg::Ds as usize].limit = 0xfffe;
                }
                operand_fault(&mut b, Exception::GeneralProtection);
            }
        }
    }
    for width in [Width::Word, Width::Dword] {
        for opcode in [0xa4, 0xa5, 0xac, 0xad] {
            for count in [1, 32] {
                let code = [0x0f, opcode, 0x56, 0, count]; // SS:[BP+0], DX/EDX
                let mut b = machine(width, &code[..if opcode & 1 == 0 { 5 } else { 4 }]);
                b.r.gpr[gpr::EBP] = 0xffff;
                b.r.gpr[gpr::ECX] = u32::from(count);
                operand_fault(&mut b, Exception::Stack);
            }
        }
    }
}

#[test]
fn masked_zero_shift_writes_the_value_back_and_keeps_the_flags() {
    for code in [&[0xc1, 0x27, 32][..], &[0x0f, 0xac, 0x17, 32][..]] {
        let mut b = Bench::new(code);
        b.r.gpr[gpr::EBX] = 0x300;
        b.r.eflags = INITIAL | CF;
        b.poke(DATA, 0x300, 0xcafe, Width::Word);
        b.done();
        assert_eq!(b.ram.accesses, 2);
        assert_eq!(b.r.eflags, INITIAL | CF);
        assert_eq!(b.peek(DATA, 0x300, Width::Word), 0xcafe);

        let mut b = Bench::new(code);
        b.r.gpr[gpr::EBX] = 0x300;
        b.r.seg[Seg::Ds as usize].access &= !2;
        operand_fault(&mut b, Exception::GeneralProtection);
    }
}

#[test]
fn bit_test_and_scan_fault_before_data_access() {
    for width in [Width::Word, Width::Dword] {
        for (operation, opcode) in BIT_OPCODES.into_iter().enumerate() {
            let mut b = machine(width, &[0x0f, opcode, 0x17]);
            b.r.gpr[gpr::EBX] = 0x100;
            b.r.gpr[gpr::EDX] = 0x100;
            b.r.seg[Seg::Ds as usize].limit = 0x11f; // Base fits, adjusted unit at 0x120 does not.
            operand_fault(&mut b, Exception::GeneralProtection);

            let mut b = machine(
                width,
                &[0x0f, 0xba, (((operation as u8) + 4) << 3) | 7, 0xff],
            );
            b.r.gpr[gpr::EBX] = 0xffff;
            operand_fault(&mut b, Exception::GeneralProtection);
        }
        for opcode in [0xbc, 0xbd] {
            let mut b = machine(width, &[0x0f, opcode, 7]);
            b.r.gpr[gpr::EBX] = 0xffff;
            operand_fault(&mut b, Exception::GeneralProtection);
        }
    }
}

#[test]
fn only_bt_can_use_a_read_only_bit_string() {
    for (operation, opcode) in BIT_OPCODES.into_iter().enumerate() {
        let mut b = Bench::new(&[0x0f, opcode, 0x17]);
        b.r.seg[Seg::Ds as usize].access &= !2;
        b.r.gpr[gpr::EBX] = 0x300;
        b.poke(DATA, 0x300, 1, Width::Word);
        if operation == 0 {
            b.done();
            assert!(b.r.flag(CF));
            assert_eq!(b.ram.accesses, 1);
        } else {
            operand_fault(&mut b, Exception::GeneralProtection);
        }
    }
}

#[test]
fn reads_need_no_writable_segment() {
    // BSF, BSR and BT with an immediate offset on [BX].
    for code in [
        [0x0f, 0xbc, 0x07, 0],
        [0x0f, 0xbd, 0x07, 0],
        [0x0f, 0xba, 0x27, 4],
    ] {
        let mut b = Bench::new(&code);
        b.r.seg[Seg::Ds as usize].access &= !2;
        b.r.gpr[gpr::EBX] = 0x300;
        b.r.eflags = INITIAL;
        b.poke(DATA, 0x300, 0x10, Width::Word);
        b.done();
        if code[1] == 0xba {
            assert!(b.r.flag(CF));
        } else {
            assert_eq!(b.r.gpr[gpr::EAX] & 0xffff, 4);
        }
    }
}

#[test]
fn implicit_one_can_target_a_high_byte() {
    let mut b = Bench::new(&[0xd0, 0xe4]); // SHL AH, 1
    b.r.gpr[gpr::EAX] = 0xdead_c155;
    b.r.eflags = INITIAL;
    b.done();
    assert_eq!(b.r.gpr[gpr::EAX], 0xdead_8255);
    assert_eq!(b.r.eflags, DF | AF | SF | PF | CF | 2);
}
