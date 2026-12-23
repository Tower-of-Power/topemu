// SPDX-License-Identifier: MPL-2.0
//! Effective-address extension words of the indexed modes.
//!
//! Modes `(d8,An,Xn)` and `(d8,PC,Xn)` are followed by an extension word.
//! On the 68020 bit 8 of that word selects between the brief format of
//! the 68000, extended with a scale factor, and the full format, which
//! adds base and outer displacements, suppression of the base register
//! and of the index, and memory indirection. (Official \[2] section 2.2;
//! \[1] section 2.)
//!
//! ```text
//! brief  15 D/A | 14-12 register | 11 W/L | 10-9 scale | 8 = 0 | 7-0 d8
//! full   15 D/A | 14-12 register | 11 W/L | 10-9 scale | 8 = 1 |
//!        7 BS | 6 IS | 5-4 BD size | 3 = 0 | 2-0 I/IS
//! ```
//!
//! The 68000 ignores the scale bits and bit 8; software written for it
//! that leaves them set behaves differently here.

/// Size of a displacement that follows a full-format extension word.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Displacement {
    /// No words follow; the displacement is zero.
    Null,
    /// One word follows, sign-extended.
    Word,
    /// Two words follow.
    Long,
}

impl Displacement {
    /// Extension words this displacement occupies.
    #[must_use]
    pub const fn words(self) -> u32 {
        match self {
            Self::Null => 0,
            Self::Word => 1,
            Self::Long => 2,
        }
    }

    const fn from_bits(bits: u16) -> Option<Self> {
        match bits & 3 {
            1 => Some(Self::Null),
            2 => Some(Self::Word),
            3 => Some(Self::Long),
            _ => None,
        }
    }
}

/// The index operand both formats share.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Index {
    /// True for an address register, false for a data register.
    pub address: bool,
    /// Register number, 0 to 7.
    pub register: u8,
    /// True to use all 32 bits; false to sign-extend the low word.
    pub long: bool,
    /// Left shift applied to the index: 0 to 3 for factors 1, 2, 4, 8.
    pub scale: u8,
}

impl Index {
    const fn from_word(word: u16) -> Self {
        let [high, _] = word.to_be_bytes();
        Self {
            address: high & 0x80 != 0,
            register: (high >> 4) & 7,
            long: high & 0x08 != 0,
            scale: (high >> 1) & 3,
        }
    }
}

/// Memory indirection of the full format.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Indirect {
    /// No indirection: the address is base plus index.
    None,
    /// The index is added before the intermediate address is read.
    PreIndexed(Displacement),
    /// The index is added to the value read from memory.
    PostIndexed(Displacement),
    /// Indirection with the index suppressed.
    Unindexed(Displacement),
}

/// A decoded extension word.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Extension {
    /// Brief format: index and an 8-bit displacement.
    Brief {
        /// The index operand.
        index: Index,
        /// The displacement, sign-extended by the user.
        displacement: i8,
    },
    /// Full format.
    Full {
        /// The index operand; `None` when suppressed.
        index: Option<Index>,
        /// True when the base register is suppressed (taken as zero).
        base_suppressed: bool,
        /// Size of the base displacement.
        base_displacement: Displacement,
        /// Memory indirection and the size of the outer displacement.
        indirect: Indirect,
    },
}

impl Extension {
    /// Decodes an extension word. `None` marks a reserved combination
    /// (base displacement size 0, bit 3 set, or a reserved `I/IS` value),
    /// which takes the illegal instruction exception by the manual; the
    /// behaviour of the part itself on reserved values is not recorded.
    #[must_use]
    pub const fn decode(word: u16) -> Option<Self> {
        let index = Index::from_word(word);
        if word & 0x0100 == 0 {
            let [_, low] = word.to_be_bytes();
            return Some(Self::Brief {
                index,
                displacement: i8::from_be_bytes([low]),
            });
        }
        if word & 0x0008 != 0 {
            return None;
        }
        let Some(base_displacement) = Displacement::from_bits(word >> 4) else {
            return None;
        };
        let index_suppressed = word & 0x0040 != 0;
        let Some(indirect) = Self::indirect(word & 7, index_suppressed) else {
            return None;
        };
        Some(Self::Full {
            index: if index_suppressed { None } else { Some(index) },
            base_suppressed: word & 0x0080 != 0,
            base_displacement,
            indirect,
        })
    }

    const fn indirect(select: u16, index_suppressed: bool) -> Option<Indirect> {
        if select == 0 {
            return Some(Indirect::None);
        }
        let Some(outer) = Displacement::from_bits(select) else {
            return None;
        };
        if index_suppressed {
            if select < 4 {
                Some(Indirect::Unindexed(outer))
            } else {
                None
            }
        } else if select < 4 {
            Some(Indirect::PreIndexed(outer))
        } else {
            Some(Indirect::PostIndexed(outer))
        }
    }
}
