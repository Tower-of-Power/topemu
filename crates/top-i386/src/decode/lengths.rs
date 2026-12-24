// SPDX-License-Identifier: MPL-2.0
//! Length of every encoding. The expected length comes from the operand codes
//! of the opcode maps \[1, appendix A] and the address tables \[1, tables 17-2
//! to 17-4], written here a second time and not taken from `table.rs`.

use super::tests::run;
use super::*;

/// Bytes after the opcode that are not part of the address: whether a `ModRM`
/// byte follows, and the size of the immediates. `z` is the operand size and
/// `a` the address size in bytes.
fn operands(map: Map, opcode: u8, field: u8, z: usize, a: usize) -> (bool, usize) {
    if map == Map::Two {
        return match opcode {
            // PUSH and POP of FS and GS, CLTS, 286 LOADALL form.
            0x06 | 0x07 | 0xa0 | 0xa1 | 0xa8 | 0xa9 => (false, 0),
            0x80..=0x8f => (false, z),
            // SHLD and SHRD by an immediate, bit tests by an immediate.
            0xa4 | 0xac | 0xba => (true, 1),
            _ => (true, 0),
        };
    }
    match opcode {
        // The eight operations: four with ModRM, two with the accumulator, two
        // one-byte instructions.
        0x00..=0x3f => match opcode & 7 {
            0..=3 => (true, 0),
            4 => (false, 1),
            5 => (false, z),
            _ => (false, 0),
        },
        0x62 | 0x63 | 0x84..=0x8f | 0xd0..=0xd3 | 0xd8..=0xdf | 0xfe | 0xff => (true, 0),
        0xc4 | 0xc5 => (true, 0),
        0x68 | 0xa9 | 0xb8..=0xbf | 0xe8 | 0xe9 => (false, z),
        0x69 | 0x81 | 0xc7 => (true, z),
        0x6b | 0x80 | 0x82 | 0x83 | 0xc0 | 0xc1 | 0xc6 => (true, 1),
        0x6a | 0x70..=0x7f | 0xa8 | 0xb0..=0xb7 | 0xcd => (false, 1),
        0xd4 | 0xd5 | 0xe0..=0xe7 | 0xeb => (false, 1),
        0xa0..=0xa3 => (false, a),
        0xc2 | 0xca => (false, 2),
        0xc8 => (false, 3),
        0x9a | 0xea => (false, z + 2),
        // TEST takes an immediate; the other operations of the group do not.
        0xf6 => (true, usize::from(field < 2)),
        0xf7 => (true, if field < 2 { z } else { 0 }),
        _ => (false, 0),
    }
}

/// Bytes of an address after the `ModRM` byte.
fn address(modrm: u8, sib: u8, wide: bool) -> usize {
    let (mode, rm) = (modrm >> 6, modrm & 7);
    match (mode, wide) {
        (3, _) => 0,
        (0, false) => 2 * usize::from(rm == 6),
        (1, false) => 1,
        (_, false) => 2,
        (_, true) => {
            let has_sib = rm == 4;
            let base = if has_sib { sib & 7 } else { rm };
            usize::from(has_sib)
                + match mode {
                    0 => 4 * usize::from(base == 5),
                    1 => 1,
                    _ => 4,
                }
        }
    }
}

#[test]
fn every_encoding_has_the_length_of_the_manual() {
    let mut decoded = 0;
    for case in 0..8u8 {
        let (big, flip_operand, flip_address) = (case & 1 != 0, case & 2 != 0, case & 4 != 0);
        let (wide_operand, wide) = (big != flip_operand, big != flip_address);
        let (z, a) = (if wide_operand { 4 } else { 2 }, if wide { 4 } else { 2 });
        for (map, opcode) in [Map::One, Map::Two]
            .into_iter()
            .flat_map(|map| (0..=255u8).map(move |opcode| (map, opcode)))
        {
            if matches!(form(map, opcode), Form::Prefix | Form::Escape) {
                continue;
            }
            let mut bytes = [0; 20];
            let mut at = 0;
            for (used, prefix) in [
                (flip_operand, 0x66),
                (flip_address, 0x67),
                (map == Map::Two, 0x0f),
            ] {
                if used {
                    bytes[at] = prefix;
                    at += 1;
                }
            }
            bytes[at] = opcode;
            at += 1;

            let (has_modrm, _) = operands(map, opcode, 0, z, a);
            for modrm in 0..=if has_modrm { 255 } else { 0u8 } {
                let has_sib = has_modrm && wide && modrm < 0xc0 && modrm & 7 == 4;
                for sib in 0..=if has_sib { 255 } else { 0u8 } {
                    bytes[at] = modrm;
                    bytes[at + 1] = sib;
                    let result = run(&bytes, big);
                    let field = modrm >> 3 & 7;
                    let defined = form(map, opcode) != Form::Undefined
                        && (!has_modrm
                            || field_defined(map, opcode, field)
                                && (modrm < 0xc0 || !memory_only(map, opcode, field)));
                    if !defined {
                        assert_eq!(result, Err(Stop::Undefined), "{map:?} {opcode:02x}");
                        continue;
                    }
                    let (_, immediate) = operands(map, opcode, field, z, a);
                    // MOV with special registers ignores the mode field.
                    let special = map == Map::Two && matches!(opcode, 0x20..=0x26);
                    let mut length = at + immediate;
                    if has_modrm {
                        length += 1;
                        if !special {
                            length += address(modrm, sib, wide);
                        }
                    }
                    assert_eq!(
                        usize::from(result.unwrap().length),
                        length,
                        "{map:?} {opcode:02x} {modrm:02x} {sib:02x} case {case}"
                    );
                    decoded += 1;
                }
            }
        }
    }
    assert!(decoded > 1_000_000, "{decoded}");
}
