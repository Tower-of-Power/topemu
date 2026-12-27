// SPDX-License-Identifier: MPL-2.0
//! ARM and Thumb disassembly for debuggers. [`Instruction`] selects the additions at a
//! given level before falling back to [`Arm7Instruction`] or [`Thumb`]. The two original
//! formatters retain the GBA's decode, including its aliases. Presentation only.
//!
//! [`Thumb`] formats one 16-bit opcode with the address it was fetched from, so that
//! PC-relative loads and branches show their absolute target. The long branch with link is
//! two opcodes: each half is shown on its own (`bl.hi` carries the upper offset, `bl.lo` the
//! lower), and a caller that pairs them can form the target as the first half's address plus
//! 4 plus its sign-extended offset shifted left by 12 plus the second half's offset times 2.

use core::fmt;

use crate::arm::{Class, class_of};
pub use crate::armv3::Arm7Instruction;
use crate::v6::{decode, disasm};
use crate::{Arch, ArmCore, Level};

/// One opcode at a known architecture level. Thumb uses the low halfword.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Instruction {
    pub opcode: u32,
    pub address: u32,
    pub thumb: bool,
    pub level: Arch,
}

impl<L: Level> ArmCore<L> {
    /// Disassemble the next prefetched opcode without reading the bus.
    #[must_use]
    pub fn disassemble(&self) -> Instruction {
        Instruction {
            opcode: self.state.pipe[0],
            address: self.next_address(),
            thumb: self.thumb(),
            level: L::ARCH,
        }
    }
}

impl fmt::Display for Instruction {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let Self {
            opcode,
            address,
            thumb,
            level,
        } = *self;
        if thumb {
            let opcode = opcode as u16;
            if let Some(row) = decode::lookup_thumb(opcode, level) {
                return disasm::Thumb { opcode, level }.fmt_row(f, row);
            }
            return Thumb { opcode, address }.fmt(f);
        }
        if let Some(row) = decode::lookup_arm(opcode, level) {
            return disasm::Arm {
                opcode,
                address,
                level,
            }
            .fmt_row(f, row);
        }
        if level >= Arch::V5T && opcode >> 28 != 15 && (opcode >> 24) & 15 == 14 {
            return disasm::Arm::coprocessor(f, opcode);
        }
        // A missing addition must not be reinterpreted by the GBA's coarser
        // decoder (e.g. LDRD with an odd destination would look like STRH).
        if opcode >> 28 == 15 {
            return f.write_str("undefined");
        }
        match class_of(opcode) {
            Class::Undefined => f.write_str("undefined"),
            Class::MsrReg | Class::MsrImm => disasm::Arm::msr(f, opcode),
            _ => Arm7Instruction { opcode, address }.fmt(f),
        }
    }
}

/// One Thumb opcode and the address it sits at.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Thumb {
    pub opcode: u16,
    pub address: u32,
}

const REGISTERS: [&str; 16] = [
    "r0", "r1", "r2", "r3", "r4", "r5", "r6", "r7", "r8", "r9", "r10", "r11", "r12", "sp", "lr",
    "pc",
];
const ALU: [&str; 16] = [
    "and", "eor", "lsl", "lsr", "asr", "adc", "sbc", "ror", "tst", "neg", "cmp", "cmn", "orr",
    "mul", "bic", "mvn",
];
const CONDITIONS: [&str; 14] = [
    "eq", "ne", "cs", "cc", "mi", "pl", "vs", "vc", "hi", "ls", "ge", "lt", "gt", "le",
];
const MEMORY: [&str; 8] = [
    "str", "strh", "strb", "ldrsb", "ldr", "ldrh", "ldrb", "ldrsh",
];

fn reg(n: u16) -> &'static str {
    REGISTERS[usize::from(n & 15)]
}

fn list(f: &mut fmt::Formatter<'_>, bits: u16, extra: Option<&str>) -> fmt::Result {
    f.write_str("{")?;
    let mut first = true;
    for r in 0..8 {
        if bits & (1 << r) != 0 {
            if !first {
                f.write_str(", ")?;
            }
            first = false;
            f.write_str(reg(r))?;
        }
    }
    if let Some(name) = extra {
        if !first {
            f.write_str(", ")?;
        }
        f.write_str(name)?;
    }
    f.write_str("}")
}

fn signed(value: u16, bits: u32) -> i32 {
    let shift = 32 - bits;
    (i32::from(value) << shift) >> shift
}

impl fmt::Display for Thumb {
    #[allow(
        clippy::too_many_lines,
        clippy::similar_names,
        reason = "one arm per Thumb format, with the register fields named as in the manual"
    )]
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let op = self.opcode;
        let rd = op & 7;
        let rs = (op >> 3) & 7;
        let rn = (op >> 6) & 7;
        let rd8 = (op >> 8) & 7;
        let imm8 = op & 0xff;
        let pc = self.address.wrapping_add(4);
        match op >> 11 {
            0..=2 => {
                let name = ["lsl", "lsr", "asr"][usize::from(op >> 11)];
                let mut amount = (op >> 6) & 0x1f;
                if amount == 0 && op >> 11 != 0 {
                    amount = 32;
                }
                write!(f, "{name} {}, {}, #{amount}", reg(rd), reg(rs))
            }
            3 => {
                let name = if op & 0x0200 == 0 { "add" } else { "sub" };
                if op & 0x0400 == 0 {
                    write!(f, "{name} {}, {}, {}", reg(rd), reg(rs), reg(rn))
                } else {
                    write!(f, "{name} {}, {}, #{rn}", reg(rd), reg(rs))
                }
            }
            4..=7 => {
                let name = ["mov", "cmp", "add", "sub"][usize::from((op >> 11) & 3)];
                write!(f, "{name} {}, #{imm8}", reg(rd8))
            }
            8 if op & 0x0400 == 0 => {
                write!(
                    f,
                    "{} {}, {}",
                    ALU[usize::from((op >> 6) & 15)],
                    reg(rd),
                    reg(rs)
                )
            }
            8 => {
                let high_d = rd | ((op >> 4) & 8);
                let high_s = (op >> 3) & 15;
                match (op >> 8) & 3 {
                    0 => write!(f, "add {}, {}", reg(high_d), reg(high_s)),
                    1 => write!(f, "cmp {}, {}", reg(high_d), reg(high_s)),
                    2 => write!(f, "mov {}, {}", reg(high_d), reg(high_s)),
                    _ => write!(f, "bx {}", reg(high_s)),
                }
            }
            9 => {
                let target = (pc & !3).wrapping_add(u32::from(imm8) * 4);
                write!(
                    f,
                    "ldr {}, [pc, #{}] ; 0x{target:08x}",
                    reg(rd8),
                    u32::from(imm8) * 4
                )
            }
            10 | 11 => write!(
                f,
                "{} {}, [{}, {}]",
                MEMORY[usize::from((op >> 9) & 7)],
                reg(rd),
                reg(rs),
                reg(rn)
            ),
            12..=15 => {
                let load = op & 0x0800 != 0;
                let byte = op & 0x1000 != 0;
                let offset = u32::from((op >> 6) & 0x1f) * if byte { 1 } else { 4 };
                let name = match (load, byte) {
                    (false, false) => "str",
                    (true, false) => "ldr",
                    (false, true) => "strb",
                    (true, true) => "ldrb",
                };
                write!(f, "{name} {}, [{}, #{offset}]", reg(rd), reg(rs))
            }
            16 | 17 => {
                let name = if op & 0x0800 == 0 { "strh" } else { "ldrh" };
                write!(
                    f,
                    "{name} {}, [{}, #{}]",
                    reg(rd),
                    reg(rs),
                    ((op >> 6) & 0x1f) * 2
                )
            }
            18 | 19 => {
                let name = if op & 0x0800 == 0 { "str" } else { "ldr" };
                write!(f, "{name} {}, [sp, #{}]", reg(rd8), imm8 * 4)
            }
            20 | 21 => {
                let base = if op & 0x0800 == 0 { "pc" } else { "sp" };
                write!(f, "add {}, {base}, #{}", reg(rd8), imm8 * 4)
            }
            22 => {
                if op & 0x0f00 == 0 {
                    let name = if op & 0x80 == 0 { "add" } else { "sub" };
                    write!(f, "{name} sp, #{}", (op & 0x7f) * 4)
                } else if op & 0x0600 == 0x0400 {
                    f.write_str("push ")?;
                    list(f, imm8, (op & 0x0100 != 0).then_some("lr"))
                } else {
                    f.write_str("undefined")
                }
            }
            23 => {
                if op & 0x0600 == 0x0400 {
                    f.write_str("pop ")?;
                    list(f, imm8, (op & 0x0100 != 0).then_some("pc"))
                } else {
                    f.write_str("undefined")
                }
            }
            24 | 25 => {
                let name = if op & 0x0800 == 0 { "stmia" } else { "ldmia" };
                write!(f, "{name} {}!, ", reg(rd8))?;
                list(f, imm8, None)
            }
            26 | 27 => {
                let cond = (op >> 8) & 15;
                match cond {
                    15 => write!(f, "swi #{imm8}"),
                    14 => f.write_str("undefined"),
                    _ => {
                        let target = pc.wrapping_add_signed(signed(imm8, 8) * 2);
                        write!(f, "b{} 0x{target:08x}", CONDITIONS[usize::from(cond)])
                    }
                }
            }
            28 => {
                let target = pc.wrapping_add_signed(signed(op & 0x7ff, 11) * 2);
                write!(f, "b 0x{target:08x}")
            }
            30 => write!(f, "bl.hi #{}", signed(op & 0x7ff, 11)),
            31 => write!(f, "bl.lo #{}", op & 0x7ff),
            _ => f.write_str("undefined"),
        }
    }
}

#[cfg(test)]
mod tests {
    extern crate alloc;
    use alloc::format;

    use super::*;

    fn at(opcode: u16, address: u32) -> alloc::string::String {
        format!("{}", Thumb { opcode, address })
    }

    #[test]
    fn common_formats_read_back() {
        assert_eq!(at(0x2105, 0), "mov r1, #5");
        assert_eq!(at(0x1888, 0), "add r0, r1, r2");
        assert_eq!(at(0x4770, 0), "bx lr");
        assert_eq!(at(0x46c0, 0), "mov r8, r8");
        assert_eq!(at(0xb510, 0), "push {r4, lr}");
        assert_eq!(at(0xbd10, 0), "pop {r4, pc}");
        assert_eq!(at(0x6848, 0), "ldr r0, [r1, #4]");
        assert_eq!(at(0xe7fe, 0x100), "b 0x00000100");
        assert_eq!(at(0xd0fe, 0x100), "beq 0x00000100");
        assert_eq!(at(0x4800, 0x100), "ldr r0, [pc, #0] ; 0x00000104");
    }
}
