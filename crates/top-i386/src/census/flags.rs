// SPDX-License-Identifier: MPL-2.0
//! Flag reads and writes by completed instruction. See the 80386 Programmer's
//! Reference Manual, chapter 17, for flags defined by each instruction.

use crate::decode::Instruction;
use crate::regs::{AF, CF, OF, PF, Registers, SF, ZF, gpr};
use crate::table::Map;

const SZP: u32 = SF | ZF | PF;
const LAHF: u32 = SZP | AF | CF;
pub(super) const ALL: u32 = LAHF | OF;

/// Flags read by a condition, independent of the flag values.
const fn condition(opcode: u8) -> u32 {
    match (opcode & 15) >> 1 {
        0 => OF,
        1 => CF,
        2 => ZF,
        3 => CF | ZF,
        4 => SF,
        5 => PF,
        6 => SF | OF,
        _ => ZF | SF | OF,
    }
}

/// Read, defined, and undefined masks. Unlisted flags retain their status.
#[derive(Default)]
pub(super) struct Flags {
    pub read: u32,
    pub defined: u32,
    pub undefined: u32,
}

impl Flags {
    const fn new(read: u32, defined: u32, undefined: u32) -> Self {
        Self {
            read,
            defined,
            undefined,
        }
    }
}

const fn binary(op: u8) -> Flags {
    match op {
        1 | 4 | 6 => Flags::new(0, ALL & !AF, AF),
        2 | 3 => Flags::new(CF, ALL, 0),
        _ => Flags::new(0, ALL, 0),
    }
}

fn shift(i: &Instruction, before: &Registers, field: u8) -> Flags {
    let count = match (i.map, i.opcode) {
        (Map::One, 0xd0 | 0xd1) => 1,
        (Map::One, 0xd2 | 0xd3) | (Map::Two, 0xa5 | 0xad) => before.gpr[gpr::ECX],
        _ => i.immediate,
    } & 31;
    if count == 0 {
        return Flags::default();
    }
    let overflow = count != 1 || i.map == Map::Two;
    let (defined, undefined) = if overflow { (0, OF) } else { (OF, 0) };
    if i.map == Map::Two || field >= 4 {
        Flags::new(0, defined | SZP | CF, undefined | AF)
    } else {
        let read = if matches!(field, 2 | 3) { CF } else { 0 };
        Flags::new(read, defined | CF, undefined)
    }
}

pub(super) fn effects(i: &Instruction, before: &Registers, field: u8) -> Flags {
    match (i.map, i.opcode) {
        (Map::One, opcode @ (0x00..=0x3f)) if opcode & 7 < 6 => binary(opcode >> 3),
        (Map::One, 0x80..=0x83) => binary(field),
        (Map::One, 0x70..=0x7f) | (Map::Two, 0x80..=0x9f) => Flags::new(condition(i.opcode), 0, 0),
        (Map::One, 0x40..=0x4f) => Flags::new(0, ALL & !CF, 0),
        (Map::One, 0xfe | 0xff) if field < 2 => Flags::new(0, ALL & !CF, 0),
        (Map::One, 0x84 | 0x85 | 0xa8 | 0xa9) => binary(4),
        (Map::One, 0xf6 | 0xf7) => match field {
            0 | 1 => binary(4),
            3 => Flags::new(0, ALL, 0),
            4 | 5 => Flags::new(0, CF | OF, SZP | AF),
            6 | 7 => Flags::new(0, 0, ALL),
            _ => Flags::default(),
        },
        (Map::One, 0x69 | 0x6b) | (Map::Two, 0xaf) => Flags::new(0, CF | OF, SZP | AF),
        (Map::One, 0x27 | 0x2f) => Flags::new(AF | CF, ALL & !OF, OF),
        (Map::One, 0x37 | 0x3f) => Flags::new(AF, AF | CF, SZP | OF),
        (Map::One, 0xd4 | 0xd5) => Flags::new(0, SZP, OF | AF | CF),
        (Map::One, 0xc0 | 0xc1 | 0xd0..=0xd3) | (Map::Two, 0xa4 | 0xa5 | 0xac | 0xad) => {
            shift(i, before, field)
        }
        (Map::Two, 0xa3 | 0xab | 0xb3 | 0xba | 0xbb) => Flags::new(0, CF, ALL & !CF),
        // MOV with control, debug and test registers.
        (Map::Two, 0x20..=0x24 | 0x26) => Flags::new(0, 0, ALL),
        (Map::Two, 0xbc | 0xbd) => Flags::new(0, ZF, ALL & !ZF),
        (Map::One, 0xa6 | 0xa7 | 0xae | 0xaf) => {
            let mask = if i.address32 { u32::MAX } else { 0xffff };
            let compares = i.prefixes.repeat.is_none() || before.gpr[gpr::ECX] & mask != 0;
            Flags::new(0, if compares { ALL } else { 0 }, 0)
        }
        (Map::One, 0x63) | (Map::Two, 0x02 | 0x03) => Flags::new(0, ZF, 0),
        (Map::Two, 0x00) if matches!(field, 4 | 5) => Flags::new(0, ZF, 0),
        (Map::One, 0x9c) => Flags::new(ALL, 0, 0),
        (Map::One, 0x9d | 0xcf) => Flags::new(0, ALL, 0),
        (Map::One, 0x9e) => Flags::new(0, LAHF, 0),
        (Map::One, 0x9f) => Flags::new(LAHF, 0, 0),
        (Map::One, 0xce) => Flags::new(OF, 0, 0),
        (Map::One, 0xd6) => Flags::new(CF, 0, 0),
        (Map::One, 0xe0 | 0xe1) => Flags::new(ZF, 0, 0),
        (Map::One, 0xf5) => Flags::new(CF, CF, 0),
        (Map::One, 0xf8 | 0xf9) => Flags::new(0, CF, 0),
        _ => Flags::default(),
    }
}
