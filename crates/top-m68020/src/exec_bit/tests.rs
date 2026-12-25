// SPDX-License-Identifier: MPL-2.0

use super::{BitExecError, execute_bit, execute_bitfield, memory_span_bytes};
use crate::decode::Mnemonic;
use crate::ea::Effective;
use crate::second::{BitField, FieldValue};
use crate::state::{CCR_C as C, CCR_N as N, CCR_V as V, CCR_X as X, CCR_Z as Z, Registers};

fn bit_by_bit_register(value: u32, offset: u32, width: u8) -> u32 {
    let mut out = 0u32;
    for step in 0..u32::from(width) {
        let pos = 31 - (offset.wrapping_add(step) % 32);
        out = (out << 1) | ((value >> pos) & 1);
    }
    out
}

fn bit_by_bit_replace_register(value: u32, offset: u32, width: u8, field: u32) -> u32 {
    let mut out = value;
    for step in 0..u32::from(width) {
        let pos = 31 - (offset.wrapping_add(step) % 32);
        let bit = (field >> (u32::from(width) - 1 - step)) & 1;
        out = (out & !(1 << pos)) | (bit << pos);
    }
    out
}

fn bit_by_bit_memory(mem: &[u8], base: usize, offset: i32, width: u8) -> u32 {
    let mut out = 0u32;
    let base_bit = i32::try_from(base).unwrap() * 8 + offset;
    for step in 0..i32::from(width) {
        let abs = base_bit + step;
        let byte_idx = usize::try_from(abs.div_euclid(8)).unwrap();
        let bit_pos = 7 - u32::try_from(abs.rem_euclid(8)).unwrap();
        out = (out << 1) | u32::from((mem[byte_idx] >> bit_pos) & 1);
    }
    out
}

fn bit_by_bit_replace_memory(mem: &mut [u8], base: usize, offset: i32, width: u8, field: u32) {
    let base_bit = i32::try_from(base).unwrap() * 8 + offset;
    for step in 0..width {
        let abs = base_bit + i32::from(step);
        let byte_idx = usize::try_from(abs.div_euclid(8)).unwrap();
        let bit_pos = 7 - u32::try_from(abs.rem_euclid(8)).unwrap();
        let bit = u8::from((field >> u32::from(width - 1 - step)) & 1 != 0);
        mem[byte_idx] = (mem[byte_idx] & !(1 << bit_pos)) | (bit << bit_pos);
    }
}

fn expected_flags(field: u32, width: u8, ccr: u16) -> u16 {
    let sign = 1u32 << (u32::from(width) - 1);
    let nz = if field == 0 {
        Z
    } else if field & sign != 0 {
        N
    } else {
        0
    };
    (ccr & X) | nz
}

fn no_bus(_addr: u32, _write: Option<u8>) -> u8 {
    panic!("unexpected bus access");
}

#[test]
fn single_bit_instructions_execute_static_and_dynamic_forms() {
    let mut regs = Registers::reset();
    regs.set_ccr(X | N | V | C);
    regs.d[1] = 35; // 35 mod 32 = 3; 35 mod 8 = 3
    regs.d[2] = 0b0000_0000;
    let mut mem = [0u8; 4];

    // Dynamic BSET Dn, Dm
    execute_bit(
        Mnemonic::Bset,
        0x03C2,
        None,
        Effective::DataRegister(2),
        &mut regs,
        no_bus,
    )
    .unwrap();
    assert_eq!(regs.d[2], 0b1000);
    assert_eq!(regs.sr & 0x1F, X | N | Z | V | C);

    // Static BTST #3, D2 (bit now set -> Z cleared)
    execute_bit(
        Mnemonic::Btst,
        0x0802,
        Some(3),
        Effective::DataRegister(2),
        &mut regs,
        no_bus,
    )
    .unwrap();
    assert_eq!(regs.sr & 0x1F, X | N | V | C);

    // Static BCHG #3, (addr) on memory
    let mut wrote = false;
    execute_bit(
        Mnemonic::Bchg,
        0x0850,
        Some(3),
        Effective::Memory(2),
        &mut regs,
        |a, write| match write {
            None => mem[a as usize],
            Some(v) => {
                wrote = true;
                mem[a as usize] = v;
                0
            }
        },
    )
    .unwrap();
    assert!(wrote);
    assert_eq!(mem[2], 0x08);
    assert_eq!(regs.sr & 0x1F, X | N | Z | V | C);

    // Dynamic BCLR D1, (addr)
    execute_bit(
        Mnemonic::Bclr,
        0x0390,
        None,
        Effective::Memory(2),
        &mut regs,
        |a, write| match write {
            None => mem[a as usize],
            Some(v) => {
                mem[a as usize] = v;
                0
            }
        },
    )
    .unwrap();
    assert_eq!(mem[2], 0x00);
    assert_eq!(regs.sr & 0x1F, X | N | V | C);
}

#[test]
fn single_bit_instructions_check_immediate_and_invalid_targets() {
    let mut regs = Registers::reset();
    regs.set_ccr(X | N | V | C);
    regs.d[1] = 35; // 35 mod 8 = 3

    // Dynamic BTST D1, #0x08 (immediate operand allowed for dynamic BTST only)
    execute_bit(
        Mnemonic::Btst,
        0x033C,
        None,
        Effective::Immediate(0x0008),
        &mut regs,
        no_bus,
    )
    .unwrap();
    assert_eq!(regs.sr & 0x1F, X | N | V | C);

    assert_eq!(
        execute_bit(
            Mnemonic::Btst,
            0x0800,
            None,
            Effective::DataRegister(0),
            &mut regs,
            |_, _| 0,
        ),
        Err(BitExecError::MissingBitNumber)
    );
    assert_eq!(
        execute_bit(
            Mnemonic::Btst,
            0x083C,
            Some(1),
            Effective::Immediate(1),
            &mut regs,
            |_, _| 0,
        ),
        Err(BitExecError::InvalidTarget)
    );
    assert_eq!(
        execute_bit(
            Mnemonic::Bset,
            0x08C8,
            Some(0),
            Effective::AddressRegister(0),
            &mut regs,
            |_, _| 0,
        ),
        Err(BitExecError::InvalidTarget)
    );
}

fn assert_register_bitfield_case(
    mnemonic: Mnemonic,
    original: u32,
    inserted: u32,
    offset: u32,
    width: u8,
) {
    let incoming = X | V | C;
    let enc_width = if width == 32 { 0 } else { width };
    let field = BitField {
        register: 3,
        offset: FieldValue::Register(4),
        width: FieldValue::Immediate(enc_width),
    };
    let model = bit_by_bit_register(original, offset, width);
    let mask = u32::MAX >> (32 - u32::from(width));
    let mut regs = Registers::reset();
    regs.set_ccr(incoming);
    regs.d[2] = original;
    regs.d[3] = inserted;
    regs.d[4] = offset;
    execute_bitfield(
        mnemonic,
        field,
        Effective::DataRegister(2),
        &mut regs,
        no_bus,
    )
    .unwrap();
    match mnemonic {
        Mnemonic::Bftst => {
            assert_eq!(regs.d[2], original);
            assert_eq!(regs.sr & 0x1F, expected_flags(model, width, incoming));
        }
        Mnemonic::Bfextu => {
            assert_eq!(regs.d[3], model);
            assert_eq!(regs.sr & 0x1F, expected_flags(model, width, incoming));
        }
        Mnemonic::Bfexts => {
            let sign = 1u32 << (u32::from(width) - 1);
            let expected = if model & sign != 0 {
                model | !mask
            } else {
                model
            };
            assert_eq!(regs.d[3], expected);
            assert_eq!(regs.sr & 0x1F, expected_flags(model, width, incoming));
        }
        Mnemonic::Bfchg => {
            assert_eq!(
                regs.d[2],
                bit_by_bit_replace_register(original, offset, width, !model & mask)
            );
            assert_eq!(regs.sr & 0x1F, expected_flags(model, width, incoming));
        }
        Mnemonic::Bfclr => {
            assert_eq!(
                regs.d[2],
                bit_by_bit_replace_register(original, offset, width, 0)
            );
            assert_eq!(regs.sr & 0x1F, expected_flags(model, width, incoming));
        }
        Mnemonic::Bfset => {
            assert_eq!(
                regs.d[2],
                bit_by_bit_replace_register(original, offset, width, mask)
            );
            assert_eq!(regs.sr & 0x1F, expected_flags(model, width, incoming));
        }
        Mnemonic::Bfffo => {
            let mut first = u32::from(width);
            for step in 0..u32::from(width) {
                if (model >> (u32::from(width) - 1 - step)) & 1 != 0 {
                    first = step;
                    break;
                }
            }
            assert_eq!(regs.d[3], offset.wrapping_add(first));
            assert_eq!(regs.sr & 0x1F, expected_flags(model, width, incoming));
        }
        Mnemonic::Bfins => {
            let low = inserted & mask;
            assert_eq!(
                regs.d[2],
                bit_by_bit_replace_register(original, offset, width, low)
            );
            assert_eq!(regs.sr & 0x1F, expected_flags(low, width, incoming));
        }
        _ => unreachable!(),
    }
}

#[test]
fn all_eight_bitfield_ops_in_registers_match_bit_model() {
    let original = 0x96a3_c87b_u32;
    let inserted = 0xa53c_f021_u32;
    for width in 1..=32u8 {
        for offset in 0..32u32 {
            for mnemonic in [
                Mnemonic::Bftst,
                Mnemonic::Bfextu,
                Mnemonic::Bfexts,
                Mnemonic::Bfchg,
                Mnemonic::Bfclr,
                Mnemonic::Bfset,
                Mnemonic::Bfffo,
                Mnemonic::Bfins,
            ] {
                assert_register_bitfield_case(mnemonic, original, inserted, offset, width);
            }
        }
    }
}

#[test]
fn memory_bitfields_cover_five_byte_spans_and_negative_offsets() {
    assert_eq!(memory_span_bytes(0, 32), 4);
    assert_eq!(memory_span_bytes(1, 32), 5);
    assert_eq!(memory_span_bytes(7, 32), 5);
    assert_eq!(memory_span_bytes(7, 0), 5);
    assert_eq!(memory_span_bytes(7, 1), 1);
    assert_eq!(memory_span_bytes(7, 2), 2);

    let initial: [u8; 24] = [
        0x12, 0x34, 0x56, 0x78, 0x9a, 0xbc, 0xde, 0xf0, 0x0f, 0xed, 0xcb, 0xa9, 0x87, 0x65, 0x43,
        0x21, 0xaa, 0x55, 0x00, 0xff, 0x13, 0x57, 0x9b, 0xdf,
    ];
    let inserted = 0xc396_5a0f_u32;
    let base = 12usize;
    let incoming = X | V | C;

    for width in 1..=32u8 {
        let mask = u32::MAX >> (32 - u32::from(width));
        for offset in -40..=40i32 {
            let field = BitField {
                register: 0,
                offset: FieldValue::Register(1),
                width: FieldValue::Register(2),
            };
            let model = bit_by_bit_memory(&initial, base, offset, width);
            let mut regs = Registers::reset();
            regs.set_ccr(incoming);
            regs.d[0] = inserted;
            regs.d[1] = u32::from_be_bytes(offset.to_be_bytes());
            regs.d[2] = if width == 32 { 0 } else { u32::from(width) };

            let mut mem = initial;
            let mut expected_mem = initial;
            execute_bitfield(
                Mnemonic::Bfins,
                field,
                Effective::Memory(u32::try_from(base).unwrap()),
                &mut regs,
                |addr, write| match write {
                    None => mem[addr as usize],
                    Some(byte) => {
                        mem[addr as usize] = byte;
                        0
                    }
                },
            )
            .unwrap();
            bit_by_bit_replace_memory(&mut expected_mem, base, offset, width, inserted & mask);
            assert_eq!(mem, expected_mem, "BFINS width={width} offset={offset}");
            assert_eq!(
                regs.sr & 0x1F,
                expected_flags(inserted & mask, width, incoming)
            );

            // Check BFEXTS on the original buffer for the same offset and width.
            let mut regs2 = Registers::reset();
            regs2.set_ccr(incoming);
            regs2.d[1] = u32::from_be_bytes(offset.to_be_bytes());
            regs2.d[2] = if width == 32 { 0 } else { u32::from(width) };
            execute_bitfield(
                Mnemonic::Bfexts,
                field,
                Effective::Memory(u32::try_from(base).unwrap()),
                &mut regs2,
                |addr, write| {
                    assert!(write.is_none(), "unexpected write");
                    initial[addr as usize]
                },
            )
            .unwrap();
            let sign = 1u32 << (u32::from(width) - 1);
            let expected = if model & sign != 0 {
                model | !mask
            } else {
                model
            };
            assert_eq!(regs2.d[0], expected, "BFEXTS width={width} offset={offset}");
            assert_eq!(regs2.sr & 0x1F, expected_flags(model, width, incoming));
        }
    }
}

#[test]
fn bfins_with_aliased_registers_reads_inputs_before_writing() {
    let mut regs = Registers::reset();
    regs.d[0] = 0x0000_000a; // used as src, offset (10), width (10), and dst
    let field = BitField {
        register: 0,
        offset: FieldValue::Register(0),
        width: FieldValue::Register(0),
    };
    execute_bitfield(
        Mnemonic::Bfins,
        field,
        Effective::DataRegister(0),
        &mut regs,
        no_bus,
    )
    .unwrap();
    let expected = bit_by_bit_replace_register(0x0000_000a, 10, 10, 0x0000_000a);
    assert_eq!(regs.d[0], expected);
    assert_eq!(regs.sr & 0x1F, 0);
}

#[test]
fn memory_bitfield_wraps_at_u32_max_and_preserves_original_bfffo_offset() {
    let mut regs = Registers::reset();
    regs.d[1] = u32::from_be_bytes((-1i32).to_be_bytes());
    let field = BitField {
        register: 2,
        offset: FieldValue::Register(1),
        width: FieldValue::Immediate(4),
    };
    let mut seen = [0u32; 2];
    let mut count = 0usize;
    // base = 0, offset = -1 => byte_disp = -1 => start_addr = u32::MAX, start_bit = 7, span = 2
    execute_bitfield(
        Mnemonic::Bfffo,
        field,
        Effective::Memory(0),
        &mut regs,
        |addr, write| {
            assert!(write.is_none(), "unexpected write");
            seen[count] = addr;
            count += 1;
            if addr == u32::MAX { 0x00 } else { 0x20 }
        },
    )
    .unwrap();
    assert_eq!(count, 2);
    assert_eq!(seen, [u32::MAX, 0]);
    // Bits are [0, 0, 0, 1] starting at bit 7 of byte u32::MAX => first 1 is at step 3 => -1 + 3 = 2
    assert_eq!(regs.d[2], 2);
    assert_eq!(regs.sr & 0x1F, 0);
}
