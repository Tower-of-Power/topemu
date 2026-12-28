// SPDX-License-Identifier: MPL-2.0
//! Z80 static operands (official, Zilog UM0080 opcode groups). The last
//! DD/FD selects the index, ED cancels it, and indexed CB consumes its
//! displacement before the terminal byte. Relative jumps start at the
//! sequential PC. Block repeats rewind only the ED pair (consensus).
//!
//! Local references: `top-z80/src/lib.rs:124-166,796-800,874-875`,
//! `top-z80/src/engine.rs:1154-1176,1515-1534`.
use super::{Cpu, Cursor, Operands, Z80};
use crate::flow::{
    AccessRole::{self, Compare, ControlTarget, Read, ReadModifyWrite, Write},
    ControlFlow, EffectiveAddress as Ea, Register, Target, Update,
    Width::{Byte, Word},
};
use alloc::{
    format,
    string::{String, ToString},
};
use core::fmt::Write as _;

#[derive(Clone, Copy)]
#[allow(clippy::upper_case_acronyms)]
pub(super) enum Space {
    Base,
    CB,
    ED,
    DD,
    FD,
    DDCB,
    FDCB,
}
pub(super) struct ZForm {
    pub(super) name: &'static str,
    pub(super) text: &'static str,
    pub(super) next: Option<Space>,
}

fn terminal(c: &mut Cursor<'_>) -> Option<(Space, u8, Option<u8>)> {
    let mut space = Space::Base;
    let mut displacement = None;
    loop {
        let opcode = c.byte()?;
        let form = &Z80[space as usize][usize::from(opcode)];
        let Some(next) = form.next else {
            return Some((space, opcode, displacement));
        };
        if matches!(next, Space::DDCB | Space::FDCB) {
            displacement = Some(c.byte()?);
        }
        space = next;
    }
}

pub(super) fn instruction(pc: u32, c: &mut Cursor<'_>) -> Option<(&'static str, String)> {
    let (space, opcode, displacement) = terminal(c)?;
    let form = &Z80[space as usize][usize::from(opcode)];
    let mut text = form.text.to_string();
    if text.contains("+d") {
        let d = i8::from_ne_bytes([displacement.or_else(|| c.byte())?]);
        text = text.replace("+d", &format!("{d:+}"));
    }
    if text.contains("nn") {
        let n = u16::from_le_bytes([c.byte()?, c.byte()?]);
        text = text.replace("nn", &format!("${n:04X}"));
    } else if text.contains('n') {
        text = text.replace('n', &format!("${:02X}", c.byte()?));
    } else if text.ends_with('e') {
        let d = i8::from_ne_bytes([c.byte()?]);
        let end = pc.wrapping_add(u32::try_from(c.pos & 0xffff).ok()?);
        text.pop();
        write!(text, "${:04X}", c.relative(end, i32::from(d), 0xffff)).ok()?;
    }
    Some((form.name, text))
}

/// Decode bytes from a full 16-bit address space, including instructions
/// spanning its wrap and repeated index prefixes. Examining one full
/// revolution is enough to detect an unterminated prefix train.
pub fn read_instruction(pc: u16, mut read: impl FnMut(u16) -> u8) -> (alloc::vec::Vec<u8>, bool) {
    let mut bytes = alloc::vec::Vec::new();
    let mut addresses = (0..=u16::MAX).map(|offset| read(pc.wrapping_add(offset)));
    let mut end = 16;
    loop {
        bytes.extend(addresses.by_ref().take(end - bytes.len()));
        if let Some(row) = super::decode(super::Cpu::Z80, u32::from(pc), &bytes) {
            bytes.truncate(row.bytes.len());
            return (bytes, true);
        }
        if end == 65_536 {
            return (bytes, false);
        }
        end *= 2;
    }
}

fn absolute(address: u32) -> Ea {
    Ea::Absolute {
        address,
        raw: address,
    }
}

fn word(c: &mut Cursor<'_>) -> Option<u32> {
    Some(u32::from(u16::from_le_bytes([c.byte()?, c.byte()?])))
}

fn indirect(register: Register, displacement: u8, update: Update) -> Ea {
    Ea::Indirect {
        register,
        displacement: i32::from(i8::from_ne_bytes([displacement])),
        index: None,
        update,
    }
}

fn block(c: &Cursor<'_>, operands: &mut Operands, op: u8) -> ControlFlow {
    let update = if op & 8 == 0 {
        Update::PostIncrement
    } else {
        Update::PostDecrement
    };
    let mem = indirect(Register::Hl, 0, update);
    match op & 3 {
        0 => {
            operands.add(mem, Byte, Read);
            operands.add(indirect(Register::De, 0, update), Byte, Write);
        }
        1 => operands.add(mem, Byte, Compare),
        2 => {
            operands.add(
                Ea::PortBc {
                    decrement_b_first: false,
                },
                Byte,
                Read,
            );
            operands.add(mem, Byte, Write);
        }
        _ => {
            operands.add(mem, Byte, Read);
            operands.add(
                Ea::PortBc {
                    decrement_b_first: true,
                },
                Byte,
                Write,
            );
        }
    }
    if op & 0x10 == 0 {
        return ControlFlow::Fallthrough;
    }
    relative(c, operands, -2, true)
}

fn extended(c: &mut Cursor<'_>, operands: &mut Operands, op: u8) -> Option<ControlFlow> {
    match op {
        0xa0..=0xa3 | 0xa8..=0xab | 0xb0..=0xb3 | 0xb8..=0xbb => {
            return Some(block(c, operands, op));
        }
        0x67 | 0x6f => operands.add(
            indirect(Register::Hl, 0, Update::None),
            Byte,
            ReadModifyWrite,
        ),
        _ if op & 0xc6 == 0x40 => {
            let role = if op & 1 == 0 { Read } else { Write };
            operands.add(
                Ea::PortBc {
                    decrement_b_first: false,
                },
                Byte,
                role,
            );
        }
        _ if op & 0xc7 == 0x43 => {
            let role = if op & 8 == 0 { Write } else { Read };
            operands.add(absolute(word(c)?), Word, role);
        }
        _ if op & 0xc7 == 0x45 => return Some(ControlFlow::Return { conditional: false }),
        _ => {}
    }
    Some(ControlFlow::Fallthrough)
}

fn relative(
    c: &Cursor<'_>,
    operands: &mut Operands,
    displacement: i32,
    conditional: bool,
) -> ControlFlow {
    let base = c.address(Cpu::Z80).wrapping_add_signed(displacement) & Cpu::Z80.mask();
    operands.add(
        Ea::Relative {
            base,
            displacement,
            index: None,
        },
        Byte,
        ControlTarget,
    );
    ControlFlow::Branch {
        target: Target::Direct(base),
        conditional,
    }
}

fn base_memory_role(op: u8) -> Option<AccessRole> {
    match op {
        0x34 | 0x35 => Some(ReadModifyWrite),
        0x36 | 0x70..=0x75 | 0x77 => Some(Write),
        0xbe => Some(Compare),
        0x40..=0xbf if op & 7 == 6 && op != 0x76 => Some(Read),
        _ => None,
    }
}

fn data(c: &mut Cursor<'_>, operands: &mut Operands, op: u8, hl: Register) -> Option<()> {
    if let Some(role) = base_memory_role(op) {
        let displacement = if hl == Register::Hl { 0 } else { c.byte()? };
        operands.add(indirect(hl, displacement, Update::None), Byte, role);
    }
    match op {
        0x02 | 0x0a | 0x12 | 0x1a => {
            let reg = if op & 0x10 == 0 {
                Register::Bc
            } else {
                Register::De
            };
            let role = if op & 8 == 0 { Write } else { Read };
            operands.add(indirect(reg, 0, Update::None), Byte, role);
        }
        0x22 | 0x2a | 0x32 | 0x3a => {
            let width = if op & 0x10 == 0 { Word } else { Byte };
            let role = if op & 8 == 0 { Write } else { Read };
            operands.add(absolute(word(c)?), width, role);
        }
        0x01 | 0x11 | 0x21 | 0x31 => {
            let reg = [Register::Bc, Register::De, hl, Register::Sp][usize::from(op >> 4)];
            operands.add(Ea::Register(reg), Word, Write);
            operands.add(Ea::Immediate(word(c)?), Word, Read);
        }
        0xd3 | 0xdb => {
            let role = if op == 0xdb { Read } else { Write };
            operands.add(Ea::PortImmediate(c.byte()?), Byte, role);
        }
        0xe3 => operands.add(
            indirect(Register::Sp, 0, Update::None),
            Word,
            ReadModifyWrite,
        ),
        _ if op & 0xc7 == 0x06 || op & 0xc7 == 0xc6 => {
            let role = if op == 0xfe { Compare } else { Read };
            operands.add(Ea::Immediate(u32::from(c.byte()?)), Byte, role);
        }
        _ => {}
    }
    Some(())
}

pub(super) fn facts(c: &mut Cursor<'_>, operands: &mut Operands) -> Option<ControlFlow> {
    let (space, op, displacement) = terminal(c)?;
    let hl = match space {
        Space::DD | Space::DDCB => Register::Ix,
        Space::FD | Space::FDCB => Register::Iy,
        _ => Register::Hl,
    };
    match space {
        Space::ED => return extended(c, operands, op),
        Space::CB | Space::DDCB | Space::FDCB => {
            if displacement.is_some() || op & 7 == 6 {
                let role = if op >> 6 == 1 { Read } else { ReadModifyWrite };
                operands.add(
                    indirect(hl, displacement.unwrap_or(0), Update::None),
                    Byte,
                    role,
                );
            }
            return Some(ControlFlow::Fallthrough);
        }
        Space::Base | Space::DD | Space::FD => {}
    }
    Some(match op {
        0x76 => ControlFlow::Stop,
        0x10 | 0x18 | 0x20 | 0x28 | 0x30 | 0x38 => {
            let offset = i8::from_ne_bytes([c.byte()?]);
            relative(c, operands, i32::from(offset), op != 0x18)
        }
        0xe9 => {
            operands.add(Ea::Register(hl), Word, ControlTarget);
            ControlFlow::Jump {
                target: Target::Indirect,
                conditional: false,
            }
        }
        _ if op == 0xc9 || op & 0xc7 == 0xc0 => ControlFlow::Return {
            conditional: op != 0xc9,
        },
        _ if op & 0xc7 == 0xc7 => {
            let vector = u32::from(op & 0x38);
            operands.add(absolute(vector), Word, ControlTarget);
            ControlFlow::Call {
                target: Target::Direct(vector),
                conditional: false,
            }
        }
        _ if op == 0xc3 || op & 0xc7 == 0xc2 => {
            let address = word(c)?;
            operands.add(absolute(address), Word, ControlTarget);
            ControlFlow::Jump {
                target: Target::Direct(address),
                conditional: op != 0xc3,
            }
        }
        _ if op == 0xcd || op & 0xc7 == 0xc4 => {
            let address = word(c)?;
            operands.add(absolute(address), Word, ControlTarget);
            ControlFlow::Call {
                target: Target::Direct(address),
                conditional: op != 0xcd,
            }
        }
        _ => {
            data(c, operands, op, hl)?;
            ControlFlow::Fallthrough
        }
    })
}
