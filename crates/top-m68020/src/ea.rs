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
//!
//! Address calculation of the 68000 modes, the brief extension word
//! and the full extension word is in this module. Displacements are
//! sign-extended to 32 bits. A word index is sign-extended; a long
//! index is used as-is; the scale is 1, 2, 4 or 8. `(An)+` and `-(An)`
//! step by the operand size, except that a byte access through `A7`
//! steps by two. The program-counter value of a PC-relative mode is
//! the address of the extension word. Absolute short sign-extends the
//! 16-bit address. A suppressed base or index counts as zero. A null
//! displacement is zero. Memory indirect modes read a long pointer:
//! preindexed modes add the index before that read, postindexed modes
//! add it after, and an unindexed mode adds only the outer
//! displacement. A PC-relative indirect read is a program-space
//! reference. (Official \[2] sections 2.2.3 to 2.2.18.)
//!
//! The EC020 drives only `A23..A0`. Calculation keeps all 32 bits; the
//! bus unit masks the address when it opens a transfer. (Official \[1]
//! section 3.3.)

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

/// A resolved effective address.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Effective {
    /// The operand is `Dn`.
    DataRegister(u8),
    /// The operand is `An`.
    AddressRegister(u8),
    /// The operand is in memory at this 32-bit address.
    Memory(u32),
    /// The operand is immediate data, already masked to the size.
    Immediate(u32),
}

/// Bytes by which `(An)+` or `-(An)` steps. A byte access through the
/// stack pointer steps by two. (Official \[2] sections 2.2.4 and 2.2.5.)
#[must_use]
pub const fn step_bytes(register: u8, size: Size) -> u32 {
    if register == 7 && matches!(size, Size::Byte) {
        2
    } else {
        size.bytes()
    }
}

/// Sign-extends a 16-bit displacement or absolute short address.
#[must_use]
pub const fn sign_extend_word(word: u16) -> u32 {
    let [high, low] = word.to_be_bytes();
    let fill = if high & 0x80 != 0 { 0xFF } else { 0 };
    u32::from_be_bytes([fill, fill, high, low])
}

/// Words a full extension occupies after the extension word itself:
/// the base displacement, then the outer displacement of an indirect
/// mode. At most four.
#[must_use]
pub const fn full_extra_words(
    base: crate::ext::Displacement,
    indirect: crate::ext::Indirect,
) -> u8 {
    let outer = match indirect {
        crate::ext::Indirect::None => crate::ext::Displacement::Null,
        crate::ext::Indirect::PreIndexed(size)
        | crate::ext::Indirect::PostIndexed(size)
        | crate::ext::Indirect::Unindexed(size) => size,
    };
    displacement_words(base) + displacement_words(outer)
}

const fn displacement_words(size: crate::ext::Displacement) -> u8 {
    match size {
        crate::ext::Displacement::Null => 0,
        crate::ext::Displacement::Word => 1,
        crate::ext::Displacement::Long => 2,
    }
}

/// The outer displacement of an indirect mode, or null when the mode
/// does not indirect.
#[must_use]
pub const fn outer_displacement(indirect: crate::ext::Indirect) -> crate::ext::Displacement {
    match indirect {
        crate::ext::Indirect::None => crate::ext::Displacement::Null,
        crate::ext::Indirect::PreIndexed(size)
        | crate::ext::Indirect::PostIndexed(size)
        | crate::ext::Indirect::Unindexed(size) => size,
    }
}

/// Sign-extended displacement taken from `words` at `start`.
#[must_use]
pub fn take_displacement(
    words: &[u16],
    start: usize,
    size: crate::ext::Displacement,
) -> (u32, usize) {
    match size {
        crate::ext::Displacement::Null => (0, start),
        crate::ext::Displacement::Word => (sign_extend_word(words[start]), start + 1),
        crate::ext::Displacement::Long => (
            (u32::from(words[start]) << 16) | u32::from(words[start + 1]),
            start + 2,
        ),
    }
}

/// The scaled index of a brief extension word.
#[must_use]
pub fn scaled_index(index: crate::ext::Index, registers: &crate::state::Registers) -> u32 {
    let raw = if index.address {
        registers.a[usize::from(index.register)]
    } else {
        registers.d[usize::from(index.register)]
    };
    let value = if index.long {
        raw
    } else {
        let [_, _, high, low] = raw.to_be_bytes();
        sign_extend_word(u16::from_be_bytes([high, low]))
    };
    value.wrapping_shl(u32::from(index.scale))
}
