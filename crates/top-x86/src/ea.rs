// SPDX-License-Identifier: MPL-2.0
//! Memory operands of the `ModRM` byte, 16-bit forms \[1].

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Base16 {
    None,
    Bx,
    Bp,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Index16 {
    None,
    Si,
    Di,
}

/// Displacement that follows the `ModRM` byte.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Disp16 {
    None,
    /// One byte, which the caller extends with its sign.
    Byte,
    Word,
}

impl Disp16 {
    /// Bytes of the displacement in the instruction.
    #[inline]
    #[must_use]
    pub const fn bytes(self) -> u8 {
        match self {
            Self::None => 0,
            Self::Byte => 1,
            Self::Word => 2,
        }
    }
}

/// A 16-bit memory operand.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Ea16 {
    pub base: Base16,
    pub index: Index16,
    pub disp: Disp16,
    /// `BP` takes part: the default segment is `SS`, not `DS`.
    pub stack: bool,
}

/// Memory operand of a `ModRM` byte, or `None` when it names a register
/// (mode 3).
#[inline]
#[must_use]
pub const fn ea16(modrm: u8) -> Option<Ea16> {
    let (mode, rm) = (modrm >> 6, modrm & 7);
    let disp = match mode {
        0 => Disp16::None,
        1 => Disp16::Byte,
        2 => Disp16::Word,
        _ => return None,
    };
    let (base, index) = match rm {
        0 => (Base16::Bx, Index16::Si),
        1 => (Base16::Bx, Index16::Di),
        2 => (Base16::Bp, Index16::Si),
        3 => (Base16::Bp, Index16::Di),
        4 => (Base16::None, Index16::Si),
        5 => (Base16::None, Index16::Di),
        6 if mode == 0 => {
            // A plain address takes the place of `[BP]`.
            return Some(Ea16 {
                base: Base16::None,
                index: Index16::None,
                disp: Disp16::Word,
                stack: false,
            });
        }
        6 => (Base16::Bp, Index16::None),
        _ => (Base16::Bx, Index16::None),
    };
    Some(Ea16 {
        base,
        index,
        disp,
        stack: matches!(base, Base16::Bp),
    })
}

impl Ea16 {
    /// Offset in the segment: the sum of the named registers and `disp`,
    /// modulo 65536. `disp` is zero when the operand has none.
    #[inline]
    #[must_use]
    pub const fn offset(self, bx: u16, bp: u16, si: u16, di: u16, disp: u16) -> u16 {
        let base = match self.base {
            Base16::None => 0,
            Base16::Bx => bx,
            Base16::Bp => bp,
        };
        let index = match self.index {
            Index16::None => 0,
            Index16::Si => si,
            Index16::Di => di,
        };
        base.wrapping_add(index).wrapping_add(disp)
    }

    /// The address is formed from two registers. Processors charge extra
    /// clocks for it.
    #[inline]
    #[must_use]
    pub const fn two_registers(self) -> bool {
        !matches!(self.base, Base16::None) && !matches!(self.index, Index16::None)
    }
}
