// SPDX-License-Identifier: MPL-2.0
//! Exception vectors and stack frames.
//!
//! Every exception stacks at least the status register, the program
//! counter and a format word. The format word holds a 4-bit frame format
//! in bits 15 to 12 and the vector offset (vector number times four) in
//! bits 11 to 0; `RTE` reads it to know how much to unstack and takes the
//! format error exception for a format it does not know. A format error
//! during `RTE` leaves the rejected frame intact and stacks the address
//! of `RTE`. A privilege violation stacks the address of the first word
//! of the privileged instruction. Vectors are read from `VBR + 4 *
//! number`, except the two reset vectors, which are read from address 0.
//! (Official \[1] sections 6.1.6, 6.1.8 and 6.1.12, and table 6-5.)
//!
//! Section 6.1.8 says a format error saves a short bus-fault frame.
//! Table 6-5 lists format error with the four-word frame. Which frame
//! the processor writes is `U-4970`. This crate currently writes the
//! four-word frame.

/// An exception vector number.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Vector(pub u8);

impl Vector {
    /// Reset: initial interrupt stack pointer.
    pub const RESET_SP: Self = Self(0);
    /// Reset: initial program counter.
    pub const RESET_PC: Self = Self(1);
    /// Bus error.
    pub const BUS_ERROR: Self = Self(2);
    /// Address error (an odd instruction address).
    pub const ADDRESS_ERROR: Self = Self(3);
    /// Illegal instruction.
    pub const ILLEGAL: Self = Self(4);
    /// Integer divide by zero.
    pub const ZERO_DIVIDE: Self = Self(5);
    /// `CHK` and `CHK2`.
    pub const CHK: Self = Self(6);
    /// `TRAPcc`, `TRAPV` and coprocessor trap-on-condition.
    pub const TRAPCC: Self = Self(7);
    /// Privilege violation.
    pub const PRIVILEGE: Self = Self(8);
    /// Trace.
    pub const TRACE: Self = Self(9);
    /// Line `1010` emulator.
    pub const LINE_A: Self = Self(10);
    /// Line `1111` emulator.
    pub const LINE_F: Self = Self(11);
    /// Coprocessor protocol violation.
    pub const COPROCESSOR_PROTOCOL: Self = Self(13);
    /// Format error.
    pub const FORMAT_ERROR: Self = Self(14);
    /// Uninitialized interrupt.
    pub const UNINITIALIZED_INTERRUPT: Self = Self(15);
    /// Spurious interrupt.
    pub const SPURIOUS_INTERRUPT: Self = Self(24);

    /// The autovector of interrupt level `level` (1 to 7): vectors 25 to
    /// 31. Other values are masked into that range.
    #[must_use]
    pub const fn autovector(level: u8) -> Self {
        Self(24 + (level & 7))
    }

    /// The vector of `TRAP #number` (0 to 15): vectors 32 to 47.
    #[must_use]
    pub const fn trap(number: u8) -> Self {
        Self(32 + (number & 15))
    }

    /// The vector offset stored in the format word.
    #[must_use]
    pub fn offset(self) -> u16 {
        u16::from(self.0) * 4
    }
}

/// A stack frame format the 68020 creates.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Frame {
    /// `$0`: four words. Interrupts, format error, `TRAP #n`, illegal
    /// instruction, line A and F, privilege violation.
    Short,
    /// `$1`: four words on the interrupt stack, created after a frame on
    /// the master stack when an interrupt arrives with `M` set.
    Throwaway,
    /// `$2`: six words, adding the address of the faulting instruction.
    /// `CHK`, `CHK2`, `TRAPcc`, `TRAPV`, trace, zero divide.
    InstructionAddress,
    /// `$9`: ten words, coprocessor mid-instruction.
    CoprocessorMid,
    /// `$A`: sixteen words, bus or address error at an instruction
    /// boundary.
    ShortBusFault,
    /// `$B`: forty-six words, bus or address error inside an instruction.
    LongBusFault,
}

impl Frame {
    /// The 4-bit format code.
    #[must_use]
    pub const fn code(self) -> u16 {
        match self {
            Self::Short => 0x0,
            Self::Throwaway => 0x1,
            Self::InstructionAddress => 0x2,
            Self::CoprocessorMid => 0x9,
            Self::ShortBusFault => 0xA,
            Self::LongBusFault => 0xB,
        }
    }

    /// Frame size in 16-bit words, status register included.
    #[must_use]
    pub const fn words(self) -> u32 {
        match self {
            Self::Short | Self::Throwaway => 4,
            Self::InstructionAddress => 6,
            Self::CoprocessorMid => 10,
            Self::ShortBusFault => 16,
            Self::LongBusFault => 46,
        }
    }

    /// The frame for a format code, or `None` for a code `RTE` rejects
    /// with a format error.
    #[must_use]
    pub const fn from_code(code: u16) -> Option<Self> {
        match code & 0xF {
            0x0 => Some(Self::Short),
            0x1 => Some(Self::Throwaway),
            0x2 => Some(Self::InstructionAddress),
            0x9 => Some(Self::CoprocessorMid),
            0xA => Some(Self::ShortBusFault),
            0xB => Some(Self::LongBusFault),
            _ => None,
        }
    }

    /// The format word for this frame and `vector`.
    #[must_use]
    pub fn format_word(self, vector: Vector) -> u16 {
        (self.code() << 12) | vector.offset()
    }
}
