// SPDX-License-Identifier: MPL-2.0

use super::super::bench::{Bench, DATA, EXTRA, START};
use super::*;
use crate::exception::Exception;
use crate::regs::{IF, OF};

const WIDTHS: [Width; 3] = [Width::Byte, Width::Word, Width::Dword];
const UPPER: u32 = 0x7654_3200;
const OFFSET: u32 = 0x20;

fn wide_opcode(width: Width) -> u8 {
    u8::from(width != Width::Byte)
}

fn machine(width: Width, instruction: &[u8]) -> Bench {
    if width == Width::Dword {
        let mut bytes = [0; 15];
        bytes[0] = 0x66;
        bytes[1..=instruction.len()].copy_from_slice(instruction);
        Bench::new(&bytes[..=instruction.len()])
    } else {
        Bench::new(instruction)
    }
}

fn preserved(width: Width, value: u32) -> u32 {
    (UPPER & !width.mask()) | value
}

const CASES: [(u32, u32); 8] = [
    (6, PF),
    (6, PF),
    (7, 0),
    (1, 0),
    (0, ZF | PF),
    (2, 0),
    (6, PF),
    (4, 0),
];

fn binary_result(b: &Bench, expected: u32, flags: u32, width: Width, memory: bool) {
    if memory {
        assert_eq!(b.peek(DATA, OFFSET, width), expected);
        assert_eq!(b.r.gpr[gpr::EAX], preserved(width, 2));
    } else {
        assert_eq!(b.r.gpr[gpr::EAX], preserved(width, expected));
    }
    assert_eq!(b.r.eflags, FLAGS_ONES | IF | flags);
}

#[test]
fn binary_register_memory_and_accumulator_forms() {
    for width in WIDTHS {
        let w = wide_opcode(width);
        for (op, (expected, flags)) in (0..8).zip(CASES) {
            let base = op << 3;
            // Each ModRM form uses both a register and a memory encoding.
            for (direction, modrm, memory) in [
                (0, 0xc8, false),
                (2, 0xc1, false),
                (0, 0x0e, true),
                (2, 0x06, false),
            ] {
                let mut b = machine(width, &[base | direction | w, modrm, 0x20, 0]);
                b.r.eflags |= CF | IF;
                b.r.gpr[gpr::EAX] = preserved(width, if memory { 2 } else { 4 });
                b.r.gpr[gpr::ECX] = preserved(width, 2);
                b.poke(DATA, OFFSET, if memory { 4 } else { 2 }, width);
                b.done();
                binary_result(&b, expected, flags, width, memory);
                if modrm == 0x06 {
                    assert_eq!(b.peek(DATA, OFFSET, width), 2);
                }
            }

            let mut b = machine(width, &[base | 4 | w, 2, 0, 0, 0]);
            b.r.eflags |= CF | IF;
            b.r.gpr[gpr::EAX] = preserved(width, 4);
            b.done();
            binary_result(&b, expected, flags, width, false);
            assert_eq!(
                b.r.eip,
                START + 1 + width.bytes() + u32::from(width == Width::Dword)
            );
        }
    }
}

#[test]
fn binary_immediates_and_signed_byte() {
    for width in WIDTHS {
        let encodings: &[u8] = if width == Width::Byte {
            &[0x80, 0x82]
        } else {
            &[0x81, 0x83]
        };
        for &opcode in encodings {
            for (op, (expected, flags)) in (0..8).zip(CASES) {
                for memory in [false, true] {
                    let field = op << 3;
                    let code = if memory {
                        [opcode, field | 6, 0x20, 0, 2, 0, 0, 0]
                    } else {
                        [opcode, field | 0xc0, 2, 0, 0, 0, 0, 0]
                    };
                    let mut b = machine(width, &code);
                    b.r.eflags |= CF | IF;
                    b.r.gpr[gpr::EAX] = preserved(width, if memory { 2 } else { 4 });
                    b.poke(DATA, OFFSET, 4, width);
                    b.done();
                    binary_result(&b, expected, flags, width, memory);
                }
            }
        }
        if width != Width::Byte {
            let mut b = machine(width, &[0x83, 0xc0, 0xff]);
            b.r.gpr[gpr::EAX] = preserved(width, 1);
            b.done();
            assert_eq!(b.r.gpr[gpr::EAX], preserved(width, 0));
            assert_eq!(b.r.eflags, FLAGS_ONES | CF | AF | ZF | PF);
        }
    }
}

#[test]
fn cmp_and_test_only_need_read_permission() {
    for width in WIDTHS {
        let w = wide_opcode(width);
        for code in [
            [0x38 | w, 0x06, 0x20, 0, 0, 0, 0, 0],
            [0x80 | w, 0x3e, 0x20, 0, 4, 0, 0, 0],
            [0x84 | w, 0x06, 0x20, 0, 0, 0, 0, 0],
            [0xf6 | w, 0x0e, 0x20, 0, 4, 0, 0, 0],
        ] {
            let mut b = machine(width, &code);
            b.r.seg[Seg::Ds as usize].access &= !2;
            b.r.gpr[gpr::EAX] = 4;
            b.poke(DATA, OFFSET, 4, width);
            b.done();
            assert_eq!(b.peek(DATA, OFFSET, width), 4);
            assert_eq!(b.r.gpr[gpr::EAX], 4);
            let flags = if code[0] < 0x84 { ZF | PF } else { 0 };
            assert_eq!(b.r.eflags, FLAGS_ONES | flags);
        }
    }
}

#[test]
fn test_register_and_immediate_forms() {
    for width in WIDTHS {
        let w = wide_opcode(width);
        for code in [
            [0x84 | w, 0xc8, 0, 0, 0, 0],
            [0xa8 | w, 2, 0, 0, 0, 0],
            [0xf6 | w, 0xc0, 2, 0, 0, 0],
            [0xf6 | w, 0xc8, 2, 0, 0, 0],
        ] {
            let mut b = machine(width, &code);
            b.r.eflags |= CF | OF | AF | IF | SF;
            b.r.gpr[gpr::EAX] = preserved(width, 1);
            b.r.gpr[gpr::ECX] = 2;
            b.done();
            assert_eq!(b.r.eflags, FLAGS_ONES | IF | ZF | PF);
            assert_eq!(b.r.gpr[gpr::EAX], preserved(width, 1));
        }
        let mut b = machine(width, &[0xf6 | w, 0x06, 0x20, 0, 1, 0, 0, 0]);
        b.poke(DATA, OFFSET, 2, width);
        b.done();
        assert_eq!(b.r.eflags, FLAGS_ONES | ZF | PF);
        assert_eq!(b.peek(DATA, OFFSET, width), 2);
    }
}

#[test]
fn increment_decrement_and_unary_group() {
    for width in WIDTHS {
        let w = wide_opcode(width);
        for (opcode, field, initial, expected, flags) in [
            (
                0xfe | w,
                0,
                width.sign() - 1,
                width.sign(),
                CF | OF | AF | SF,
            ),
            (0xfe | w, 1, width.sign(), width.sign() - 1, CF | OF | AF),
            (0xf6 | w, 2, 0, width.mask(), CF),
            (0xf6 | w, 3, 1, width.mask(), CF | SF | PF | AF),
        ] {
            let parity = if opcode >= 0xfe && width != Width::Byte {
                PF
            } else {
                0
            };
            for memory in [false, true] {
                let modrm = (field << 3) | if memory { 6 } else { 0xc0 };
                let mut b = machine(width, &[opcode, modrm, 0x20, 0]);
                b.r.eflags |= CF;
                b.r.gpr[gpr::EAX] = preserved(width, initial);
                b.poke(DATA, OFFSET, initial, width);
                b.done();
                if memory {
                    assert_eq!(b.peek(DATA, OFFSET, width), expected);
                    assert_eq!(b.r.gpr[gpr::EAX], preserved(width, initial));
                } else {
                    assert_eq!(b.r.gpr[gpr::EAX], preserved(width, expected));
                }
                assert_eq!(b.r.eflags, FLAGS_ONES | flags | parity);
            }
        }
        if width != Width::Byte {
            let mut b = machine(width, &[0x41]);
            b.r.gpr[gpr::ECX] = preserved(width, 0);
            b.r.eflags |= CF;
            b.done();
            assert_eq!(b.r.gpr[gpr::ECX], preserved(width, 1));
            assert_eq!(b.r.eflags, FLAGS_ONES | CF);
            // The second instruction uses the same operand width.
            b.code(if width == Width::Dword {
                &[0x66, 0x49]
            } else {
                &[0x49]
            });
            b.done();
            assert_eq!(b.r.gpr[gpr::ECX], preserved(width, 0));
            assert_eq!(b.r.eflags, FLAGS_ONES | CF | ZF | PF);
        }
    }
}

#[test]
fn exchange_values_and_bus_hold() {
    for width in WIDTHS {
        let opcode = 0x86 | wide_opcode(width);
        let mut b = machine(width, &[opcode, 0x0e, 0x20, 0]);
        b.r.gpr[gpr::EAX] = preserved(width, 7);
        b.r.gpr[gpr::ECX] = preserved(width, 1);
        b.poke(DATA, OFFSET, 2, width);
        b.r.eflags |= CF | OF;
        b.done();
        assert_eq!(b.peek(DATA, OFFSET, width), 1);
        assert_eq!(b.r.gpr[gpr::ECX], preserved(width, 2));
        assert_eq!(b.ram.holds, 2);
        let code = [0x66, opcode, 0xc8];
        b.code(&code[usize::from(width != Width::Dword)..]);
        b.done();
        assert_eq!(b.r.gpr[gpr::EAX], preserved(width, 2));
        assert_eq!(b.r.gpr[gpr::ECX], preserved(width, 7));
        assert_eq!(b.ram.holds, 2);
        assert_eq!(b.r.eflags, FLAGS_ONES | CF | OF);
        if width != Width::Byte {
            let mut b = machine(width, &[0x91]);
            b.r.gpr[gpr::EAX] = preserved(width, 9);
            b.r.gpr[gpr::ECX] = preserved(width, 4);
            b.done();
            assert_eq!(b.r.gpr[gpr::EAX], preserved(width, 4));
            assert_eq!(b.r.gpr[gpr::ECX], preserved(width, 9));
            assert_eq!(b.ram.holds, 0);
            b.code(&[0x90]);
            let mut expected = b.r;
            expected.eip += 1;
            b.done();
            assert_eq!(b.r, expected);
        }
    }
}

#[test]
fn a_lock_prefix_holds_the_bus_until_the_instruction_ends() {
    let mut b = Bench::new(&[0xf0, 0x01, 0x06, 0x20, 0]);
    b.r.gpr[gpr::EAX] = 3;
    b.poke(DATA, OFFSET, 4, Width::Word);
    b.done();
    assert_eq!(b.peek(DATA, OFFSET, Width::Word), 7);
    assert_eq!((b.ram.holds, b.ram.kept), (2, false));
    assert_eq!((b.ram.accesses, b.ram.kept_accesses), (2, 2));

    let mut b = Bench::new(&[0xf0, 0x01, 0x06, 0xff, 0xff]);
    b.faults(Exception::GeneralProtection);
    assert_eq!(b.ram.holds, 2);
}

#[test]
fn general_moves() {
    for width in WIDTHS {
        let w = wide_opcode(width);
        for (code, memory, load) in [
            ([0x88 | w, 0xc1, 0, 0, 0], false, false),
            ([0x8a | w, 0xc1, 0, 0, 0], false, true),
            ([0x88 | w, 0x06, 0x20, 0, 0], true, false),
            ([0x8a | w, 0x06, 0x20, 0, 0], true, true),
            ([0xa0 | w, 0x20, 0, 0, 0], true, true),
            ([0xa2 | w, 0x20, 0, 0, 0], true, false),
        ] {
            let mut b = machine(width, &code);
            b.r.gpr[gpr::EAX] = preserved(width, 7);
            b.r.gpr[gpr::ECX] = preserved(width, 3);
            b.poke(DATA, OFFSET, 3, width);
            b.r.eflags |= CF | OF;
            b.done();
            assert_eq!(
                b.r.gpr[gpr::EAX],
                preserved(width, if load { 3 } else { 7 })
            );
            let other = if memory {
                b.peek(DATA, OFFSET, width)
            } else {
                b.r.gpr[gpr::ECX]
            };
            let expected = if load { 3 } else { 7 };
            assert_eq!(
                other,
                if memory {
                    expected
                } else {
                    preserved(width, expected)
                }
            );
            assert_eq!(b.r.eflags, FLAGS_ONES | CF | OF);
        }
        for (code, memory) in [
            (
                [if w == 0 { 0xb0 } else { 0xb8 }, 7, 0, 0, 0, 0, 0, 0],
                false,
            ),
            ([0xc6 | w, 0xc0, 7, 0, 0, 0, 0, 0], false),
            ([0xc6 | w, 0x06, 0x20, 0, 7, 0, 0, 0], true),
        ] {
            let mut b = machine(width, &code);
            b.r.gpr[gpr::EAX] = preserved(width, 1);
            b.done();
            assert_eq!(
                b.r.gpr[gpr::EAX],
                preserved(width, if memory { 1 } else { 7 })
            );
            assert_eq!(b.peek(DATA, OFFSET, width), if memory { 7 } else { 0 });
        }
    }
    let mut b = Bench::new(&[0x26, 0x67, 0xa0, 0x20, 0, 0, 0]);
    b.poke(EXTRA, OFFSET, 0xc5, Width::Byte);
    b.done();
    assert_eq!(b.r.gpr[gpr::EAX], 0xc5);
}

#[test]
fn segment_moves_transfer_words_and_zero_extend_into_a_register() {
    for operand in [Width::Word, Width::Dword] {
        let mut b = machine(operand, &[0x8c, 0xd8]);
        b.r.gpr[gpr::EAX] = 0x9876_1234;
        b.done();
        let high = 0x9876_0000 & !operand.mask();
        assert_eq!(b.r.gpr[gpr::EAX], high | 0x0800);
        b.code(&[0x8e, 0xc0]);
        b.done();
        assert_eq!(b.r.seg[Seg::Es as usize].selector, DATA);
        assert_eq!(b.r.seg[Seg::Es as usize].base, 0x8000);

        let mut b = machine(operand, &[0x8c, 0x06, 0xfe, 0xff]);
        b.poke(DATA, 0xfffe, 0xffff, Width::Word);
        b.done();
        assert_eq!(b.peek(DATA, 0xfffe, Width::Word), u32::from(EXTRA));
        let code: &[u8] = if operand == Width::Word {
            &[0x8e, 0x26, 0xfe, 0xff]
        } else {
            &[0x66, 0x8e, 0x26, 0xfe, 0xff]
        };
        b.code(code);
        b.done();
        assert_eq!(b.r.seg[Seg::Fs as usize].selector, EXTRA);
    }
}

#[test]
fn lea_obeys_both_sizes_without_accessing_memory() {
    for (code, expected) in [
        (&[0x8d, 0x40, 4][..], 0x7654_0002),
        (&[0x66, 0x8d, 0x40, 4], 2),
        (&[0x67, 0x8d, 0x43, 4], 0x7654_0000),
        (&[0x66, 0x67, 0x8d, 0x43, 4], 0x1235_0000),
    ] {
        let mut b = Bench::new(code);
        b.r.gpr[gpr::EAX] = UPPER;
        b.r.gpr[gpr::EBX] = 0x1234_fffc;
        b.r.gpr[gpr::ESI] = 2;
        b.r.seg[Seg::Ds as usize].access = 0;
        b.done();
        assert_eq!(b.r.gpr[gpr::EAX], expected);
        assert_eq!(b.ram.accesses, 0);
    }
}

#[test]
fn extends_the_accumulator_or_fills_the_high_register() {
    for (width, opcode, acc, expected_acc, expected_dx) in [
        (Width::Word, 0x98, 0x1234_0081, 0x1234_ff81, UPPER),
        (Width::Dword, 0x98, 0xa5a5_8001, 0xffff_8001, UPPER),
        (Width::Word, 0x99, 0x1234_8001, 0x1234_8001, 0x7654_ffff),
        (Width::Dword, 0x99, 0x8000_0001, 0x8000_0001, u32::MAX),
        (Width::Word, 0x99, 1, 1, 0x7654_0000),
        (Width::Dword, 0x99, 1, 1, 0),
    ] {
        let mut b = machine(width, &[opcode]);
        b.r.gpr[gpr::EAX] = acc;
        b.r.gpr[gpr::EDX] = UPPER;
        b.r.eflags |= CF | OF;
        b.done();
        assert_eq!(b.r.gpr[gpr::EAX], expected_acc);
        assert_eq!(b.r.gpr[gpr::EDX], expected_dx);
        assert_eq!(b.r.eflags, FLAGS_ONES | CF | OF);
    }
}

#[test]
fn status_transfers_and_flag_controls() {
    let mut b = Bench::new(&[0x9e, 0x9f, 0xf5, 0xf9, 0xf8, 0xfd, 0xfc]);
    b.r.gpr[gpr::EAX] = 0x9876_ff12;
    b.r.eflags |= IF | OF;
    b.done();
    assert_eq!(b.r.eflags, FLAGS_ONES | IF | OF | STATUS);
    b.done();
    assert_eq!(b.r.gpr[gpr::EAX], 0x9876_d712);
    for status in [
        STATUS & !CF,
        STATUS,
        STATUS & !CF,
        (STATUS & !CF) | DF,
        STATUS & !CF,
    ] {
        b.done();
        assert_eq!(b.r.eflags, FLAGS_ONES | IF | OF | status);
    }
    for carry in [false, true] {
        let mut b = Bench::new(&[0xd6]);
        b.r.gpr[gpr::EAX] = 0x9876_1234;
        b.r.eflags |= IF | u32::from(carry);
        let flags = b.r.eflags;
        b.done();
        assert_eq!(
            b.r.gpr[gpr::EAX],
            if carry { 0x9876_12ff } else { 0x9876_1200 }
        );
        assert_eq!(b.r.eflags, flags);
    }
}

const FAR_LOADS: [(&[u8], Seg); 5] = [
    (&[0xc4, 0x06], Seg::Es),
    (&[0xc5, 0x06], Seg::Ds),
    (&[0x0f, 0xb2, 0x06], Seg::Ss),
    (&[0x0f, 0xb4, 0x06], Seg::Fs),
    (&[0x0f, 0xb5, 0x06], Seg::Gs),
];

#[test]
fn far_loads_commit_both_registers() {
    for (opcode, seg) in FAR_LOADS {
        for width in [Width::Word, Width::Dword] {
            let mut bytes = [0; 5];
            bytes[..opcode.len()].copy_from_slice(opcode);
            bytes[opcode.len()] = 0x20;
            let mut b = machine(width, &bytes);
            b.poke(DATA, OFFSET, 0xfedc_ba98, width);
            b.poke(DATA, OFFSET + width.bytes(), 0x456, Width::Word);
            b.r.gpr[gpr::EAX] = UPPER;
            b.done();
            let expected = if width == Width::Word {
                0x7654_ba98
            } else {
                0xfedc_ba98
            };
            assert_eq!(b.r.gpr[gpr::EAX], expected);
            assert_eq!(b.r.seg[seg as usize].selector, 0x456);
            assert_eq!(b.r.seg[seg as usize].base, 0x4560);
        }
    }
}

#[test]
fn xlat_uses_address_size_unsigned_index_and_segment_override() {
    for (code, base, expected, seg) in [
        (&[0xd7][..], 0x1234_ff80, 1, DATA),
        (&[0x67, 0xd7], 0xffff_ff80, 1, DATA),
        (&[0x26, 0x67, 0xd7], 0x100, 0x181, EXTRA),
    ] {
        let mut b = Bench::new(code);
        b.r.gpr[gpr::EBX] = base;
        b.r.gpr[gpr::EAX] = 0x1234_5681;
        b.r.eflags |= DF | OF;
        b.poke(seg, expected, 0x7d, Width::Byte);
        b.done();
        assert_eq!(b.r.gpr[gpr::EAX], 0x1234_567d);
        assert_eq!(b.r.gpr[gpr::EBX], base);
        assert_eq!(b.r.eflags, FLAGS_ONES | DF | OF);
    }
}

#[test]
fn setcc_all_conditions() {
    for bits in 0..32 {
        let carry = bits & 1 != 0;
        let parity = bits & 2 != 0;
        let zero = bits & 4 != 0;
        let sign = bits & 8 != 0;
        let overflow = bits & 16 != 0;
        let mut flags = FLAGS_ONES | IF;
        for (set, flag) in [
            (carry, CF),
            (parity, PF),
            (zero, ZF),
            (sign, SF),
            (overflow, OF),
        ] {
            if set {
                flags |= flag;
            }
        }
        // SETNG and SETNLE in the SETcc table agree with Appendix D.
        // The SETLE and SETG rows have exchanged the AND and OR operators.
        let expected = [
            overflow,
            !overflow,
            carry,
            !carry,
            zero,
            !zero,
            carry || zero,
            !carry && !zero,
            sign,
            !sign,
            parity,
            !parity,
            sign != overflow,
            sign == overflow,
            zero || sign != overflow,
            !zero && sign == overflow,
        ];
        for (opcode, result) in (0x90..=0x9f).zip(expected) {
            let mut b = Bench::new(&[0x66, 0x0f, opcode, 0xc4]);
            b.r.eflags = flags;
            b.r.gpr[gpr::EAX] = 0x1234_5678;
            b.done();
            assert_eq!(
                b.r.gpr[gpr::EAX],
                0x1234_0078 | (u32::from(result) << 8),
                "{opcode:x}, {bits}"
            );
            assert_eq!(b.r.eflags, flags);

            b.code(&[0x0f, opcode, 0x06, 0x20, 0]);
            b.poke(DATA, OFFSET, 0xfee1, Width::Word);
            b.done();
            assert_eq!(
                b.peek(DATA, OFFSET, Width::Word),
                0xfe00 | u32::from(result)
            );
            assert_eq!(b.r.eflags, flags);
        }
    }
}

#[test]
fn extending_moves_use_the_source_width() {
    for (opcode, operand, input, expected) in [
        (0xb6, Width::Word, 0x8180, 0x7654_0080),
        (0xbe, Width::Word, 0x8180, 0x7654_ff80),
        (0xb6, Width::Dword, 0x8180, 0x80),
        (0xbe, Width::Dword, 0x8180, 0xffff_ff80),
        (0xb7, Width::Dword, 0x8180, 0x8180),
        (0xbf, Width::Dword, 0x8180, 0xffff_8180),
    ] {
        for modrm in [0xc1, 0x06] {
            let mut b = machine(operand, &[0x0f, opcode, modrm, 0x20, 0]);
            b.r.gpr[gpr::EAX] = UPPER;
            b.r.gpr[gpr::ECX] = 0xffff_0000 | input;
            b.poke(DATA, OFFSET, input, Width::Word);
            b.r.eflags |= CF | ZF;
            b.done();
            assert_eq!(b.r.gpr[gpr::EAX], expected);
            assert_eq!(b.r.gpr[gpr::ECX], 0xffff_0000 | input);
            assert_eq!(b.r.eflags, FLAGS_ONES | CF | ZF);
        }
    }
}

#[test]
fn faults_before_memory_access_and_register_commit() {
    // All eight ALU operations can fault in either ModRM direction or with
    // an immediate. A word at FFFFh fails even though its first byte fits.
    for op in 0..8 {
        for code in [
            [(op << 3) | 1, 0x06, 0xff, 0xff, 0, 0],
            [(op << 3) | 3, 0x06, 0xff, 0xff, 0, 0],
            [0x81, (op << 3) | 6, 0xff, 0xff, 0, 0],
        ] {
            fault_without_access(&code, Exception::GeneralProtection);
        }
    }
    for code in [
        &[0x85, 0x06, 0xff, 0xff][..], // TEST
        &[0x87, 0x06, 0xff, 0xff],     // XCHG
        &[0x89, 0x06, 0xff, 0xff],     // MOV store
        &[0x8b, 0x06, 0xff, 0xff],     // MOV load
        &[0xa1, 0xff, 0xff],
        &[0xa3, 0xff, 0xff],
        &[0xc7, 0x06, 0xff, 0xff, 0, 0],
        &[0x8c, 0x06, 0xff, 0xff],
        &[0x8e, 0x06, 0xff, 0xff],
        &[0xf7, 0x06, 0xff, 0xff, 0, 0],       // TEST immediate
        &[0xf7, 0x16, 0xff, 0xff],             // NOT
        &[0xf7, 0x1e, 0xff, 0xff],             // NEG
        &[0xff, 0x06, 0xff, 0xff],             // INC
        &[0xff, 0x0e, 0xff, 0xff],             // DEC
        &[0x67, 0xfe, 0x05, 0, 0, 1, 0],       // byte INC
        &[0x67, 0xfe, 0x0d, 0, 0, 1, 0],       // byte DEC
        &[0x67, 0x0f, 0x95, 0x05, 0, 0, 1, 0], // SETcc
        &[0x67, 0x0f, 0xb6, 0x05, 0, 0, 1, 0], // byte MOVZX
        &[0x0f, 0xb7, 0x06, 0xff, 0xff],
        &[0x67, 0x0f, 0xbe, 0x05, 0, 0, 1, 0], // byte MOVSX
        &[0x0f, 0xbf, 0x06, 0xff, 0xff],
        &[0x66, 0x89, 0x06, 0xfd, 0xff], // dword with three bytes in range
    ] {
        fault_without_access(code, Exception::GeneralProtection);
    }
    fault_without_access(&[0x36, 0x89, 0x06, 0xff, 0xff], Exception::Stack);

    let mut b = Bench::new(&[0x67, 0xd7]);
    b.r.gpr[gpr::EBX] = 0xffff;
    b.r.gpr[gpr::EAX] = 1;
    b.faults(Exception::GeneralProtection);
    assert_eq!(b.ram.accesses, 0);
}

#[test]
fn far_load_reads_the_offset_before_it_checks_the_selector() {
    for (opcode, _) in FAR_LOADS {
        for (width, start, cycles) in [(Width::Word, 0xfffd, 2), (Width::Dword, 0xfffb, 3)] {
            let mut bytes = [0; 5];
            bytes[..opcode.len()].copy_from_slice(opcode);
            bytes[opcode.len()..][..2].copy_from_slice(&u16::to_le_bytes(start));
            let mut b = machine(width, &bytes);
            b.faults(Exception::GeneralProtection);
            assert_eq!(b.ram.accesses, cycles);
        }
    }
}

#[test]
fn far_load_wraps_a_16_bit_address_between_its_parts() {
    let mut b = Bench::new(&[0xc4, 0x06, 0xfe, 0xff]); // LES AX, [FFFEh]
    b.poke(DATA, 0xfffe, 0x1234, Width::Word);
    b.poke(DATA, 0, 0x0456, Width::Word);
    b.done();
    assert_eq!(b.r.gpr[gpr::EAX] & 0xffff, 0x1234);
    assert_eq!(b.r.seg[Seg::Es as usize].selector, 0x0456);
}

fn fault_without_access(code: &[u8], exception: Exception) {
    let mut b = Bench::new(code);
    b.r.gpr[gpr::EAX] = UPPER;
    b.r.eflags |= CF | OF;
    b.faults(exception);
    assert_eq!(b.ram.accesses, 0);
}
