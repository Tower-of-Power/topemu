// SPDX-License-Identifier: MPL-2.0
//! What this crate takes from the shared 8086-family library. Until
//! `top-x86` exists, this module holds the part in use, with the names and
//! signatures of `docs/research/marty/plan.md`, section 2.1; then it becomes a
//! re-export. No other module may call the library directly.

/// Base register of a 16-bit address.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Base16 {
    /// No base.
    None,
    /// `BX`.
    Bx,
    /// `BP`.
    Bp,
}

/// Index register of a 16-bit address.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Index16 {
    /// No index.
    None,
    /// `SI`.
    Si,
    /// `DI`.
    Di,
}

/// Displacement that follows the `ModRM` byte.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Disp16 {
    /// No displacement.
    None,
    /// Signed byte.
    Byte,
    /// Word.
    Word,
}

/// 16-bit address form \[1, table 17-2].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Ea16 {
    /// Base register.
    pub base: Base16,
    /// Index register.
    pub index: Index16,
    /// Displacement.
    pub disp: Disp16,
    /// The stack segment is the default.
    pub stack: bool,
}

/// Address form of a `ModRM` byte; none when it names a register.
pub const fn ea16(modrm: u8) -> Option<Ea16> {
    let (mode, rm) = (modrm >> 6, modrm & 7);
    if mode == 3 {
        return None;
    }
    let absolute = mode == 0 && rm == 6;
    let (base, index) = match rm {
        0 => (Base16::Bx, Index16::Si),
        1 => (Base16::Bx, Index16::Di),
        2 => (Base16::Bp, Index16::Si),
        3 => (Base16::Bp, Index16::Di),
        4 => (Base16::None, Index16::Si),
        5 => (Base16::None, Index16::Di),
        6 if absolute => (Base16::None, Index16::None),
        6 => (Base16::Bp, Index16::None),
        _ => (Base16::Bx, Index16::None),
    };
    Some(Ea16 {
        base,
        index,
        disp: match mode {
            0 if absolute => Disp16::Word,
            0 => Disp16::None,
            1 => Disp16::Byte,
            _ => Disp16::Word,
        },
        stack: matches!(base, Base16::Bp),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn forms_of_the_table() {
        for modrm in 0..=255u8 {
            let Some(ea) = ea16(modrm) else {
                assert!(modrm >= 0xc0);
                continue;
            };
            let absolute = modrm & 0xc7 == 6;
            assert_eq!(ea.stack, matches!(modrm & 7, 2 | 3 | 6) && !absolute);
            assert_eq!(ea.disp == Disp16::Word, absolute || modrm >> 6 == 2);
            assert_eq!(ea.disp == Disp16::Byte, modrm >> 6 == 1);
            assert_eq!(ea.index == Index16::None, modrm & 7 >= 6);
        }
    }
}
