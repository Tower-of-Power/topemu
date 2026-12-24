// SPDX-License-Identifier: MPL-2.0
//! Instruction text in the manufacturer's assembler notation (crate
//! reference \[1] ch. 4).
//!
//! Numbers are written the way the MCS-48 assembler takes them: hexadecimal
//! with the suffix `H` and a leading zero in front of a letter, `0FFH`. Jumps
//! show the whole target address. Bit 11 of `JMP` and `CALL` is not in the
//! instruction (note 3), so the reader says which bank it assumes. An opcode
//! without a documented instruction (U-4199) is shown as `DB`.

use core::fmt;

use crate::table::{Entry, Mnemonic, Operand, decode};

/// One instruction as it lies in program memory.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Hash)]
pub struct Instruction {
    /// The address of the opcode, 12 bits.
    pub address: u16,
    /// The opcode and the byte after it. The second is ignored when the
    /// instruction has one byte.
    pub bytes: [u8; 2],
    /// Bit 11 that `JMP` and `CALL` take: the memory bank flip-flop, or
    /// `false` while an interrupt is in service (note 3).
    pub upper_bank: bool,
}

impl Instruction {
    /// The decoded opcode.
    #[must_use]
    pub const fn entry(self) -> Entry {
        decode(self.bytes[0])
    }

    /// The instruction's length in bytes.
    #[must_use]
    pub const fn length(self) -> u8 {
        self.entry().bytes
    }

    /// The address of the next instruction in memory. The program counter
    /// wraps inside a 2 KiB bank (note 3).
    #[must_use]
    pub const fn next(self) -> u16 {
        self.after(self.length() as u16)
    }

    /// The address a jump or call names. `None` for other instructions and
    /// for `JMPP`, whose target is in program memory.
    #[must_use]
    pub fn target(self) -> Option<u16> {
        let low = u16::from(self.bytes[1]);
        match self.entry().operand {
            Operand::Addr11(high) => {
                Some((u16::from(self.upper_bank) << 11) | (u16::from(high) << 8) | low)
            }
            // The page is that of the operand byte (note 4, U-4201).
            Operand::Addr8 | Operand::BitAddr8(_) | Operand::RegAddr(_) => {
                Some((self.after(1) & 0x0f00) | low)
            }
            _ => None,
        }
    }

    /// Whether the instruction stores a return address.
    #[must_use]
    pub const fn is_call(self) -> bool {
        matches!(self.entry().mnemonic, Mnemonic::Call)
    }

    const fn after(self, bytes: u16) -> u16 {
        (self.address & 0x0800) | (self.address.wrapping_add(bytes) & 0x07ff)
    }
}

/// A number with the suffix `H` and the zero that a leading letter needs.
struct Hex(u16, usize);

impl fmt::Display for Hex {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let Self(value, digits) = *self;
        if (value >> (4 * (digits - 1))) & 0x0f > 9 {
            f.write_str("0")?;
        }
        write!(f, "{value:0digits$X}H")
    }
}

impl fmt::Display for Instruction {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let entry = self.entry();
        if !entry.is_defined() {
            return write!(f, "DB {}", Hex(u16::from(self.bytes[0]), 2));
        }
        f.write_str(entry.mnemonic.name())?;
        // The bit number is part of the mnemonic: JB0 to JB7.
        if !matches!(entry.operand, Operand::None | Operand::BitAddr8(_)) {
            f.write_str(" ")?;
        }
        let byte = Hex(u16::from(self.bytes[1]), 2);
        let target = Hex(self.target().unwrap_or(0), 3);
        match entry.operand {
            Operand::None => Ok(()),
            Operand::A => f.write_str("A"),
            Operand::AReg(r) => write!(f, "A,R{r}"),
            Operand::AInd(i) => write!(f, "A,@R{i}"),
            Operand::AImm => write!(f, "A,#{byte}"),
            Operand::RegA(r) => write!(f, "R{r},A"),
            Operand::IndA(i) => write!(f, "@R{i},A"),
            Operand::RegImm(r) => write!(f, "R{r},#{byte}"),
            Operand::IndImm(i) => write!(f, "@R{i},#{byte}"),
            Operand::Reg(r) => write!(f, "R{r}"),
            Operand::Ind(i) => write!(f, "@R{i}"),
            Operand::RegAddr(r) => write!(f, "R{r},{target}"),
            Operand::Addr8 | Operand::Addr11(_) => write!(f, "{target}"),
            Operand::BitAddr8(bit) => write!(f, "{bit} {target}"),
            Operand::ATimer => f.write_str("A,T"),
            Operand::TimerA => f.write_str("T,A"),
            Operand::APsw => f.write_str("A,PSW"),
            Operand::PswA => f.write_str("PSW,A"),
            Operand::ABus => f.write_str("A,BUS"),
            Operand::BusA => f.write_str("BUS,A"),
            Operand::BusImm => write!(f, "BUS,#{byte}"),
            Operand::APort(p) | Operand::AExpander(p) => write!(f, "A,P{p}"),
            Operand::PortA(p) | Operand::ExpanderA(p) => write!(f, "P{p},A"),
            Operand::PortImm(p) => write!(f, "P{p},#{byte}"),
            Operand::AAtA => f.write_str("A,@A"),
            Operand::AtA => f.write_str("@A"),
            Operand::Carry => f.write_str("C"),
            Operand::F0 => f.write_str("F0"),
            Operand::F1 => f.write_str("F1"),
            Operand::I => f.write_str("I"),
            Operand::Tcnti => f.write_str("TCNTI"),
            Operand::Timer => f.write_str("T"),
            Operand::Counter => f.write_str("CNT"),
            Operand::Tcnt => f.write_str("TCNT"),
            Operand::Clk => f.write_str("CLK"),
            Operand::RegisterBank(bank) => write!(f, "RB{bank}"),
            Operand::MemoryBank(bank) => write!(f, "MB{bank}"),
        }
    }
}
