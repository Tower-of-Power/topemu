// SPDX-License-Identifier: MPL-2.0
//! Instruction text in the manufacturer's assembler notation (crate header,
//! "Instruction set").
//!
//! Numbers are written the way the F8 manuals write them, `H'2A'`. Scratchpad
//! registers 0 to 11 are decimal; `S`, `I` and `D` are the register named by
//! ISAR, unchanged, incremented and decremented. Branches show the test mask
//! and the target address, not the displacement, and the always-taken form
//! of `BF` is written `BR`. The named aliases of the other branch masks are
//! left to the debugger.

use core::fmt;

use crate::decode::{Op, Reg, decode};

/// One instruction as it lies in memory.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Hash)]
pub struct Instruction {
    /// The address of the opcode byte.
    pub address: u16,
    /// The opcode and the two bytes after it; bytes beyond the instruction's
    /// length are ignored.
    pub bytes: [u8; 3],
}

impl Instruction {
    /// The decoded opcode.
    #[must_use]
    pub const fn op(self) -> Op {
        decode(self.bytes[0])
    }

    /// The instruction's length in bytes.
    #[must_use]
    pub const fn length(self) -> u8 {
        self.op().length()
    }

    /// The target of a relative branch: the displacement is a signed byte
    /// added to the address of the displacement byte itself.
    #[must_use]
    pub fn branch_target(self) -> u16 {
        let displacement = i16::from(i8::from_ne_bytes([self.bytes[1]]));
        self.address
            .wrapping_add(1)
            .wrapping_add_signed(displacement)
    }

    const fn word(self) -> u16 {
        u16::from_be_bytes([self.bytes[1], self.bytes[2]])
    }
}

struct Name(Reg);

impl fmt::Display for Name {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self.0 {
            Reg::Direct(12) => f.write_str("KU"),
            Reg::Direct(13) => f.write_str("KL"),
            Reg::Direct(14) => f.write_str("QU"),
            Reg::Direct(15) => f.write_str("QL"),
            Reg::Direct(number) => write!(f, "{number}"),
            Reg::Isar => f.write_str("S"),
            Reg::IsarInc => f.write_str("I"),
            Reg::IsarDec => f.write_str("D"),
        }
    }
}

impl fmt::Display for Instruction {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let byte = self.bytes[1];
        let word = self.word();
        let target = self.branch_target();
        match self.op() {
            Op::LoadA(reg) => write!(f, "LR A,{}", Name(reg)),
            Op::StoreA(reg) => write!(f, "LR {},A", Name(reg)),
            Op::LrKP => f.write_str("LR K,P"),
            Op::LrPK => f.write_str("LR P,K"),
            Op::LrAIs => f.write_str("LR A,IS"),
            Op::LrIsA => f.write_str("LR IS,A"),
            Op::Pk => f.write_str("PK"),
            Op::LrP0Q => f.write_str("LR P0,Q"),
            Op::LrQDc => f.write_str("LR Q,DC"),
            Op::LrDcQ => f.write_str("LR DC,Q"),
            Op::LrDcH => f.write_str("LR DC,H"),
            Op::LrHDc => f.write_str("LR H,DC"),
            Op::Sr1 => f.write_str("SR 1"),
            Op::Sl1 => f.write_str("SL 1"),
            Op::Sr4 => f.write_str("SR 4"),
            Op::Sl4 => f.write_str("SL 4"),
            Op::Lm => f.write_str("LM"),
            Op::St => f.write_str("ST"),
            Op::Com => f.write_str("COM"),
            Op::Lnk => f.write_str("LNK"),
            Op::Di => f.write_str("DI"),
            Op::Ei => f.write_str("EI"),
            Op::Pop => f.write_str("POP"),
            Op::LrWJ => f.write_str("LR W,J"),
            Op::LrJW => f.write_str("LR J,W"),
            Op::Inc => f.write_str("INC"),
            Op::Li => write!(f, "LI H'{byte:02X}'"),
            Op::Ni => write!(f, "NI H'{byte:02X}'"),
            Op::Oi => write!(f, "OI H'{byte:02X}'"),
            Op::Xi => write!(f, "XI H'{byte:02X}'"),
            Op::Ai => write!(f, "AI H'{byte:02X}'"),
            Op::Ci => write!(f, "CI H'{byte:02X}'"),
            Op::In => write!(f, "IN H'{byte:02X}'"),
            Op::Out => write!(f, "OUT H'{byte:02X}'"),
            Op::Pi => write!(f, "PI H'{word:04X}'"),
            Op::Jmp => write!(f, "JMP H'{word:04X}'"),
            Op::Dci => write!(f, "DCI H'{word:04X}'"),
            Op::Nop => f.write_str("NOP"),
            Op::Xdc => f.write_str("XDC"),
            Op::Ds(reg) => write!(f, "DS {}", Name(reg)),
            Op::Lisu(digit) => write!(f, "LISU {digit}"),
            Op::Lisl(digit) => write!(f, "LISL {digit}"),
            Op::Lis(value) => write!(f, "LIS H'{value:X}'"),
            Op::Bt(mask) => write!(f, "BT {mask},H'{target:04X}'"),
            Op::Am => f.write_str("AM"),
            Op::Amd => f.write_str("AMD"),
            Op::Nm => f.write_str("NM"),
            Op::Om => f.write_str("OM"),
            Op::Xm => f.write_str("XM"),
            Op::Cm => f.write_str("CM"),
            Op::Adc => f.write_str("ADC"),
            Op::Br7 => write!(f, "BR7 H'{target:04X}'"),
            Op::Bf(0) => write!(f, "BR H'{target:04X}'"),
            Op::Bf(mask) => write!(f, "BF H'{mask:X}',H'{target:04X}'"),
            Op::Ins(port) => write!(f, "INS {port}"),
            Op::Outs(port) => write!(f, "OUTS {port}"),
            Op::As(reg) => write!(f, "AS {}", Name(reg)),
            Op::Asd(reg) => write!(f, "ASD {}", Name(reg)),
            Op::Xs(reg) => write!(f, "XS {}", Name(reg)),
            Op::Ns(reg) => write!(f, "NS {}", Name(reg)),
            Op::Undefined => write!(f, "DC H'{:02X}'", self.bytes[0]),
        }
    }
}
