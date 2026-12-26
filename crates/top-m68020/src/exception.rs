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
//!
//! # Entry and return on the 68EC020
//!
//! 1. Entry stacks the old SR and PC on the supervisor stack selected by
//!    M. It disables trace, reads a supervisor data long at VBR plus
//!    the vector offset, then fills all three instruction stages.
//!    (Official \[1] §6.1, pp. 6-1–6-3 and table 6-5, pp. 6-26–6-27.)
//! 2. An interrupt updates the live mask to its level. With M set, it
//!    writes a normal or midinstruction frame to MSP before clearing M.
//!    ISP then gets format $1 with the same PC and vector offset and
//!    the original SR with S forced on. (Official \[1] §6.1.9, p. 6-16.)
//! 3. RTE pops a throwaway frame, installs only its SR and repeats on
//!    the newly selected stack. Formats $0 and $2 restore SR and PC
//!    and release eight and twelve bytes respectively. (Official \[1]
//!    §6.1.12, pp. 6-19–6-21, fig. 6-7 and \[2] p. 6-84.)
//! 4. Format $9 stacks the scan PC at +2 and the opcode address at +8.
//!    The internal word at +12, opcode at +14 and EA at +16 let RTE
//!    resume by reading the response CIR. BERR there is a bus fault
//!    during execution. Only the initial CIR access can fault to
//!    vector 11. (Official \[1] §§6.1.2, 6.1.12, 7.4.19 and 7.5.2.8,
//!    pp. 6-6, 6-20, 7-47–7-48 and 7-57, fig. 7-43.)
//!
//! # References
//!
//! - \[1] Motorola, *MC68020 / MC68EC020 Microprocessors User's Manual*,
//!   M68020UM/AD Rev. 2.
//! - \[2] Motorola, *M68000 Family Programmer's Reference Manual*,
//!   M68000PM/AD Rev. 1.

/// Suspended instruction in a format $9 frame. The processor carries
/// the opaque internal word unchanged (UM fig. 7-43).
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct CoprocessorFrame {
    /// Next instruction-stream word to read.
    pub scan_pc: u32,
    /// Address of the suspended F-line opcode.
    pub instruction_address: u32,
    /// Internal register at SP + $0C.
    pub internal: u16,
    /// Suspended F-line opcode.
    pub opcode: u16,
    /// Evaluated operand address.
    pub effective_address: u32,
}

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
        self.code_byte() as u16
    }

    /// Format nibble in the saved exception state.
    pub(crate) const fn code_byte(self) -> u8 {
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
        self.word_count() as u32
    }

    /// The remaining-word counter in the saved exception state.
    pub(crate) const fn word_count(self) -> u8 {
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
