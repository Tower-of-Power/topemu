// SPDX-License-Identifier: MPL-2.0
//! Side-effect-free `ARMv3` disassembly using the execution decoder.

use ::core::fmt;

use super::{Armv3Class, class_of};

/// An `ARMv3` instruction and its logical byte address.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct ArmInstruction {
    pub opcode: u32,
    pub address: u32,
}

impl ArmInstruction {
    /// Target of an immediate ARM branch.
    #[must_use]
    pub fn branch_target(self) -> Option<u32> {
        (class_of(self.opcode) == Armv3Class::Branch && self.opcode >> 28 != 15).then(|| {
            let displacement = (self.opcode << 2) & 0x03ff_fffc;
            let sign = displacement & 0x0200_0000;
            self.address
                .wrapping_add(8)
                .wrapping_add((displacement ^ sign).wrapping_sub(sign))
        })
    }
}

fn index4(op: u32, shift: u32) -> usize {
    usize::from(op.wrapping_shr(shift).to_le_bytes()[0] & 15)
}

fn reg(op: u32, shift: u32) -> &'static str {
    const REG: [&str; 16] = [
        "r0", "r1", "r2", "r3", "r4", "r5", "r6", "r7", "r8", "r9", "r10", "r11", "r12", "sp",
        "lr", "pc",
    ];
    REG[index4(op, shift)]
}

const fn bit(op: u32, index: u32) -> bool {
    op & (1 << index) != 0
}

const fn immediate(op: u32) -> u32 {
    (op & 0xff).rotate_right(((op >> 8) & 15) * 2)
}

fn shifted(f: &mut fmt::Formatter<'_>, op: u32) -> fmt::Result {
    let shifts = ["lsl", "lsr", "asr", "ror"];
    let kind = usize::from(op.to_le_bytes()[0] >> 5 & 3);
    f.write_str(reg(op, 0))?;
    if bit(op, 4) {
        return write!(f, ", {} {}", shifts[kind], reg(op, 8));
    }
    let amount = (op >> 7) & 31;
    match (kind, amount) {
        (0, 0) => Ok(()),
        (3, 0) => f.write_str(", rrx"),
        (_, 0) => write!(f, ", {} #32", shifts[kind]),
        _ => write!(f, ", {} #{amount}", shifts[kind]),
    }
}

fn data_processing(f: &mut fmt::Formatter<'_>, op: u32, cond: &str) -> fmt::Result {
    let names = [
        "and", "eor", "sub", "rsb", "add", "adc", "sbc", "rsc", "tst", "teq", "cmp", "cmn", "orr",
        "mov", "bic", "mvn",
    ];
    let alu = index4(op, 21);
    let test = (8..=11).contains(&alu);
    let flags = if bit(op, 20) && !test { "s" } else { "" };
    write!(f, "{}{cond}{flags} ", names[alu])?;
    if !test {
        write!(f, "{}, ", reg(op, 12))?;
    }
    if !matches!(alu, 13 | 15) {
        write!(f, "{}, ", reg(op, 16))?;
    }
    if bit(op, 25) {
        write!(f, "#{:#x}", immediate(op))
    } else {
        shifted(f, op)
    }
}

fn single_transfer(f: &mut fmt::Formatter<'_>, op: u32, cond: &str) -> fmt::Result {
    let name = if bit(op, 20) { "ldr" } else { "str" };
    let byte = if bit(op, 22) { "b" } else { "" };
    let pre = bit(op, 24);
    let unprivileged = if !pre && bit(op, 21) { "t" } else { "" };
    let writeback = if pre && bit(op, 21) { "!" } else { "" };
    let sign = if bit(op, 23) { "" } else { "-" };
    write!(
        f,
        "{name}{cond}{byte}{unprivileged} {}, [{}",
        reg(op, 12),
        reg(op, 16)
    )?;
    if !pre {
        f.write_str("]")?;
    }
    let offset = op & 0xfff;
    if bit(op, 25) {
        write!(f, ", {sign}")?;
        shifted(f, op)?;
    } else if offset != 0 || !pre {
        write!(f, ", #{sign}{offset:#x}")?;
    }
    if pre {
        write!(f, "]{writeback}")?;
    }
    Ok(())
}

fn block_transfer(f: &mut fmt::Formatter<'_>, op: u32, cond: &str) -> fmt::Result {
    let name = if bit(op, 20) { "ldm" } else { "stm" };
    let increment = if bit(op, 23) { "i" } else { "d" };
    let index = if bit(op, 24) { "b" } else { "a" };
    let writeback = if bit(op, 21) { "!" } else { "" };
    write!(
        f,
        "{name}{cond}{increment}{index} {}{writeback}, {{",
        reg(op, 16)
    )?;
    let mut separator = "";
    for register in 0..16 {
        if bit(op, register) {
            write!(f, "{separator}{}", reg(register, 0))?;
            separator = ", ";
        }
    }
    write!(f, "}}{}", if bit(op, 22) { "^" } else { "" })
}

fn condition_suffix(op: u32) -> &'static str {
    const CONDITIONS: [&str; 16] = [
        "eq", "ne", "cs", "cc", "mi", "pl", "vs", "vc", "hi", "ls", "ge", "lt", "gt", "le", "",
        "nv",
    ];
    CONDITIONS[index4(op, 28)]
}

/// ARM7TDMI instructions in ARM state, using the GBA execution decoder for
/// encodings that differ from `ARMv3`.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Arm7Instruction {
    pub opcode: u32,
    pub address: u32,
}

impl fmt::Display for Arm7Instruction {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        use crate::arm::{Class, gba_class_of};

        let op = self.opcode;
        let cond = condition_suffix(op);
        if cond == "nv" {
            return write!(f, ".word {op:#010x}");
        }
        match gba_class_of(op) {
            Class::Undefined => write!(f, ".word {op:#010x}"),
            Class::Bx => write!(f, "bx{cond} {}", reg(op, 0)),
            Class::MulLong => {
                let sign = if bit(op, 22) { "s" } else { "u" };
                let kind = if bit(op, 21) { "mlal" } else { "mull" };
                let flags = if bit(op, 20) { "s" } else { "" };
                write!(
                    f,
                    "{sign}{kind}{cond}{flags} {}, {}, {}, {}",
                    reg(op, 12),
                    reg(op, 16),
                    reg(op, 0),
                    reg(op, 8)
                )
            }
            Class::Half => {
                let name = match (bit(op, 20), (op >> 5) & 3) {
                    (false, _) => "strh",
                    (true, 1) => "ldrh",
                    (true, 2) => "ldrsb",
                    (true, _) => "ldrsh",
                };
                let pre = bit(op, 24);
                let sign = if bit(op, 23) { "" } else { "-" };
                write!(
                    f,
                    "{name}{cond} {}, [{}{}",
                    reg(op, 12),
                    reg(op, 16),
                    if pre { "" } else { "]" }
                )?;
                if bit(op, 22) {
                    let offset = ((op >> 4) & 0xf0) | (op & 15);
                    if offset != 0 || !pre {
                        write!(f, ", #{sign}{offset:#x}")?;
                    }
                } else {
                    write!(f, ", {sign}{}", reg(op, 0))?;
                }
                if pre {
                    write!(f, "]{}", if bit(op, 21) { "!" } else { "" })?;
                }
                Ok(())
            }
            _ => ArmInstruction {
                opcode: op,
                address: self.address,
            }
            .fmt(f),
        }
    }
}

impl fmt::Display for ArmInstruction {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        use Armv3Class as C;
        let op = self.opcode;
        let cond = condition_suffix(op);
        let psr = if bit(op, 22) { "spsr" } else { "cpsr" };
        match class_of(op) {
            C::DpImm | C::DpReg => data_processing(f, op, cond),
            C::Mrs if op & 0x0fbf_0fff == 0x010f_0000 => {
                write!(f, "mrs{cond} {}, {psr}", reg(op, 12))
            }
            C::MsrReg if op & 0x0fb0_fff0 == 0x0120_f000 => {
                write!(f, "msr{cond} {psr}, {}", reg(op, 0))
            }
            C::MsrImm if op & 0x0fb0_f000 == 0x0320_f000 => {
                write!(f, "msr{cond} {psr}, #{:#x}", immediate(op))
            }
            C::Mul => {
                let accumulate = bit(op, 21);
                let name = if accumulate { "mla" } else { "mul" };
                let flags = if bit(op, 20) { "s" } else { "" };
                write!(
                    f,
                    "{name}{cond}{flags} {}, {}, {}",
                    reg(op, 16),
                    reg(op, 0),
                    reg(op, 8)
                )?;
                if accumulate {
                    write!(f, ", {}", reg(op, 12))?;
                }
                Ok(())
            }
            C::Swp if op & 0x0fb0_0ff0 == 0x0100_0090 => {
                let byte = if bit(op, 22) { "b" } else { "" };
                write!(
                    f,
                    "swp{cond}{byte} {}, {}, [{}]",
                    reg(op, 12),
                    reg(op, 0),
                    reg(op, 16)
                )
            }
            C::Single => single_transfer(f, op, cond),
            C::Block => block_transfer(f, op, cond),
            C::Branch => {
                let link = if bit(op, 24) { "l" } else { "" };
                if let Some(target) = self.branch_target() {
                    write!(f, "b{link}{cond} {target:#010x}")
                } else {
                    write!(f, ".word {op:#010x}")
                }
            }
            C::Swi => write!(f, "swi{cond} #{:#x}", op & 0xff_ffff),
            _ => write!(f, ".word {op:#010x}"),
        }
    }
}
