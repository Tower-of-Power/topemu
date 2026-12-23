// SPDX-License-Identifier: MPL-2.0
//! Effective-address modes, their categories, and operand sizes.
//!
//! The low six bits of most operation words are a mode field (bits 5 to
//! 3) and a register field (bits 2 to 0). Mode 7 uses the register field
//! to select the modes that need no register. Each instruction allows a
//! category of modes. (Official \[2] section 2, the table "Effective
//! addressing modes and categories".)
//!
//! ```text
//! mode reg   syntax            data memory control alterable
//! 000  Dn    Dn                 x                     x
//! 001  An    An                                       x
//! 010  An    (An)               x     x      x        x
//! 011  An    (An)+              x     x               x
//! 100  An    -(An)              x     x               x
//! 101  An    (d16,An)           x     x      x        x
//! 110  An    (d8,An,Xn) / full  x     x      x        x
//! 111  000   (xxx).W            x     x      x        x
//! 111  001   (xxx).L            x     x      x        x
//! 111  010   (d16,PC)           x     x      x
//! 111  011   (d8,PC,Xn) / full  x     x      x
//! 111  100   #data              x     x
//! ```
//!
//! The indexed modes are followed by an extension word, decoded in
//! [`crate::ext`]; with the full format they also cover the base
//! displacement and memory indirect modes of the 68020.

/// An effective-address mode. The payload is the register number.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Mode {
    /// `Dn`.
    DataRegister(u8),
    /// `An`.
    AddressRegister(u8),
    /// `(An)`.
    Indirect(u8),
    /// `(An)+`.
    PostIncrement(u8),
    /// `-(An)`.
    PreDecrement(u8),
    /// `(d16,An)`.
    Displacement(u8),
    /// `(d8,An,Xn)` and the full-format modes based on `An`.
    Indexed(u8),
    /// `(xxx).W`.
    AbsoluteShort,
    /// `(xxx).L`.
    AbsoluteLong,
    /// `(d16,PC)`.
    PcDisplacement,
    /// `(d8,PC,Xn)` and the full-format modes based on `PC`.
    PcIndexed,
    /// `#data`.
    Immediate,
}

impl Mode {
    /// Decodes the six-bit field `mode:register`. `None` for the three
    /// mode-7 encodings no mode uses.
    #[must_use]
    pub const fn decode(field: u16) -> Option<Self> {
        let [_, low] = field.to_be_bytes();
        let register = low & 7;
        Some(match (low >> 3) & 7 {
            0 => Self::DataRegister(register),
            1 => Self::AddressRegister(register),
            2 => Self::Indirect(register),
            3 => Self::PostIncrement(register),
            4 => Self::PreDecrement(register),
            5 => Self::Displacement(register),
            6 => Self::Indexed(register),
            _ => match register {
                0 => Self::AbsoluteShort,
                1 => Self::AbsoluteLong,
                2 => Self::PcDisplacement,
                3 => Self::PcIndexed,
                4 => Self::Immediate,
                _ => return None,
            },
        })
    }

    /// Data category: everything but `An`.
    #[must_use]
    pub const fn is_data(self) -> bool {
        !matches!(self, Self::AddressRegister(_))
    }

    /// Memory category: everything but the two register-direct modes.
    #[must_use]
    pub const fn is_memory(self) -> bool {
        !matches!(self, Self::DataRegister(_) | Self::AddressRegister(_))
    }

    /// Control category: modes that name a memory address without a side
    /// effect.
    #[must_use]
    pub const fn is_control(self) -> bool {
        matches!(
            self,
            Self::Indirect(_)
                | Self::Displacement(_)
                | Self::Indexed(_)
                | Self::AbsoluteShort
                | Self::AbsoluteLong
                | Self::PcDisplacement
                | Self::PcIndexed
        )
    }

    /// Alterable category: everything but the program-counter relative
    /// modes and immediate data.
    #[must_use]
    pub const fn is_alterable(self) -> bool {
        !matches!(
            self,
            Self::PcDisplacement | Self::PcIndexed | Self::Immediate
        )
    }

    /// True when an extension word of [`crate::ext`] follows.
    #[must_use]
    pub const fn has_index_extension(self) -> bool {
        matches!(self, Self::Indexed(_) | Self::PcIndexed)
    }
}

/// An operand size.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Size {
    /// 8 bits.
    Byte,
    /// 16 bits.
    Word,
    /// 32 bits.
    Long,
}

impl Size {
    /// The size for the common two-bit size field (`00` byte, `01` word,
    /// `10` long). `None` for `11`, which selects another instruction.
    #[must_use]
    pub const fn from_field(bits: u16) -> Option<Self> {
        match bits & 3 {
            0 => Some(Self::Byte),
            1 => Some(Self::Word),
            2 => Some(Self::Long),
            _ => None,
        }
    }

    /// The size for the `MOVE` size field in bits 13 and 12 (`01` byte,
    /// `11` word, `10` long).
    #[must_use]
    pub const fn from_move_field(bits: u16) -> Option<Self> {
        match bits & 3 {
            1 => Some(Self::Byte),
            3 => Some(Self::Word),
            2 => Some(Self::Long),
            _ => None,
        }
    }

    /// Operand width in bytes.
    #[must_use]
    pub const fn bytes(self) -> u32 {
        match self {
            Self::Byte => 1,
            Self::Word => 2,
            Self::Long => 4,
        }
    }

    /// Mask of the operand bits within a long word.
    #[must_use]
    pub const fn mask(self) -> u32 {
        match self {
            Self::Byte => 0x0000_00FF,
            Self::Word => 0x0000_FFFF,
            Self::Long => 0xFFFF_FFFF,
        }
    }

    /// The sign bit of the operand within a long word.
    #[must_use]
    pub const fn sign_bit(self) -> u32 {
        match self {
            Self::Byte => 0x0000_0080,
            Self::Word => 0x0000_8000,
            Self::Long => 0x8000_0000,
        }
    }
}
