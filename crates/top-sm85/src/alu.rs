// SPDX-License-Identifier: MPL-2.0
//! Arithmetic, logic and flags (crate header, quirk 6).
//!
//! The data book defines each flag \[1] p. 79 and does not say which
//! instruction changes which flag. The sets below are
//! `single-source (MAME)` \[5]. Where that source contradicts itself or
//! the data book's definition of V, the definition wins; the cases are
//! listed in U-4423.

use crate::{state::flag, table::Mnemonic};

const RESULT: u8 = flag::Z | flag::S | flag::V;

/// The operand width of an operation.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum Width {
    Byte,
    Word,
}

impl Width {
    const fn mask(self) -> u16 {
        match self {
            Self::Byte => 0x00ff,
            Self::Word => 0xffff,
        }
    }

    const fn sign(self) -> u16 {
        match self {
            Self::Byte => 0x0080,
            Self::Word => 0x8000,
        }
    }

    fn sign_zero(self, value: u16) -> u8 {
        when(value == 0, flag::Z) | when(value & self.sign() != 0, flag::S)
    }
}

/// The result of a two-operand operation.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) struct Outcome {
    pub value: u16,
    pub ps1: u8,
    /// False for a compare, which keeps the destination.
    pub store: bool,
}

const fn when(condition: bool, mask: u8) -> u8 {
    if condition { mask } else { 0 }
}

/// Add. C, Z, S, V and H follow the result and D is cleared. H is the
/// carry from bit 3 for words too.
fn add(width: Width, dst: u16, src: u16, carry: bool, ps1: u8) -> (u16, u8) {
    let wide = u32::from(dst) + u32::from(src) + u32::from(carry);
    let [low, high, ..] = wide.to_le_bytes();
    let value = u16::from_le_bytes([low, high]) & width.mask();
    let flags = width.sign_zero(value)
        | when(wide > u32::from(width.mask()), flag::C)
        | when((dst ^ value) & (src ^ value) & width.sign() != 0, flag::V)
        | when((dst ^ src ^ value) & 0x10 != 0, flag::H);
    let kept = ps1 & (flag::B | flag::I);
    (value, kept | flags)
}

/// Subtract. As [`add`], with C as the borrow and D set.
fn sub(width: Width, dst: u16, src: u16, borrow: bool, ps1: u8) -> (u16, u8) {
    let value = dst.wrapping_sub(src).wrapping_sub(u16::from(borrow)) & width.mask();
    let flags = width.sign_zero(value)
        | flag::D
        | when(u32::from(dst) < u32::from(src) + u32::from(borrow), flag::C)
        | when((dst ^ src) & (dst ^ value) & width.sign() != 0, flag::V)
        | when((dst ^ src ^ value) & 0x10 != 0, flag::H);
    let kept = ps1 & (flag::B | flag::I);
    (value, kept | flags)
}

/// Logic clears V and sets Z. A byte operation also sets S; a word
/// operation leaves S alone.
fn logic(width: Width, value: u16, ps1: u8) -> (u16, u8) {
    let changed = match width {
        Width::Byte => RESULT,
        Width::Word => flag::Z | flag::V,
    };
    (value, (ps1 & !changed) | (width.sign_zero(value) & changed))
}

/// Run one of the operations of [`crate::table::ALU`] or
/// [`crate::table::ALU_WORD`]. Returns `None` for any other mnemonic.
pub(crate) fn binary(
    operation: Mnemonic,
    width: Width,
    dst: u16,
    src: u16,
    ps1: u8,
) -> Option<Outcome> {
    use Mnemonic as M;
    let carry = ps1 & flag::C != 0;
    let (value, ps1) = match operation {
        M::Cmp | M::Cmpw => {
            // A compare leaves D and H as they were.
            let (value, flags) = sub(width, dst, src, false, ps1);
            let kept = flag::D | flag::H;
            (value, (flags & !kept) | (ps1 & kept))
        }
        M::Add | M::Addw => add(width, dst, src, false, ps1),
        M::Sub | M::Subw => sub(width, dst, src, false, ps1),
        M::Adc | M::Adcw => add(width, dst, src, carry, ps1),
        M::Sbc | M::Sbcw => sub(width, dst, src, carry, ps1),
        M::And | M::Andw => logic(width, dst & src, ps1),
        M::Or | M::Orw => logic(width, dst | src, ps1),
        M::Xor | M::Xorw => logic(width, dst ^ src, ps1),
        _ => return None,
    };
    Some(Outcome {
        value,
        ps1,
        store: !matches!(operation, M::Cmp | M::Cmpw),
    })
}

/// A rotate or shift: C takes the bit that left the byte, Z and S follow
/// the result and V is given.
fn shifted(value: u8, carry_out: bool, overflow: bool, ps1: u8) -> (u8, u8) {
    let flags = Width::Byte.sign_zero(u16::from(value))
        | when(carry_out, flag::C)
        | when(overflow, flag::V);
    (value, (ps1 & !(flag::C | RESULT)) | flags)
}

/// INC, DEC, INCW and DECW: Z, S and V. V is the signed overflow.
pub(crate) fn step(width: Width, value: u16, down: bool, ps1: u8) -> (u16, u8) {
    let (result, limit) = if down {
        (value.wrapping_sub(1) & width.mask(), width.sign())
    } else {
        (value.wrapping_add(1) & width.mask(), width.sign() - 1)
    };
    let flags = width.sign_zero(result) | when(value == limit, flag::V);
    (result, (ps1 & !RESULT) | flags)
}

/// Decimal adjust after an add or a subtract. D says which it was.
///
/// After a subtract the borrows select what is taken away. After an add
/// each digit above nine, or with a carry out of it, gets six more. C is
/// set by a carry the adjustment finds and is never cleared; V stays.
fn decimal_adjust(value: u8, ps1: u8) -> (u8, u8) {
    let carry = ps1 & flag::C != 0;
    let half = ps1 & flag::H != 0;
    let (result, carry) = if ps1 & flag::D != 0 {
        let amount = when(half, 0x06) + when(carry, 0x60);
        (value.wrapping_sub(amount), carry)
    } else {
        let low = half || value & 0x0f > 9;
        let high = carry || value > if half { 0x9f } else { 0x99 };
        (value.wrapping_add(when(low, 0x06) + when(high, 0x60)), high)
    };
    let flags = Width::Byte.sign_zero(u16::from(result)) | when(carry, flag::C);
    (result, (ps1 & !(flag::C | flag::Z | flag::S)) | flags)
}

/// Run a one-operand byte operation that reads and writes its operand.
///
/// Returns `None` for CLR, PUSH and POP, which are not of that kind, and
/// for any other mnemonic.
pub(crate) fn unary(operation: Mnemonic, value: u8, ps1: u8) -> Option<(u8, u8)> {
    let carry = u8::from(ps1 & flag::C != 0);
    let high = value & 0x80 != 0;
    let low = value & 1 != 0;
    // Left rotates mark any change of sign, right rotates only a change
    // from minus to plus, and shifts clear V.
    let left = |result: u8| shifted(result, high, (value ^ result) & 0x80 != 0, ps1);
    let right = |result: u8| shifted(result, low, high && result & 0x80 == 0, ps1);
    Some(match operation {
        Mnemonic::Neg => {
            // C is the carry of `!value + 1`, so it is set only for zero.
            let result = value.wrapping_neg();
            shifted(result, result == 0, result == 0x80, ps1)
        }
        Mnemonic::Com => {
            let (result, flags) = logic(Width::Byte, u16::from(!value), ps1);
            (result.to_le_bytes()[0], flags)
        }
        Mnemonic::Inc | Mnemonic::Dec => {
            let down = operation == Mnemonic::Dec;
            let (result, flags) = step(Width::Byte, u16::from(value), down, ps1);
            (result.to_le_bytes()[0], flags)
        }
        Mnemonic::Rl => left(value.rotate_left(1)),
        Mnemonic::Rlc => left((value << 1) | carry),
        Mnemonic::Rr => right(value.rotate_right(1)),
        Mnemonic::Rrc => right((value >> 1) | (carry << 7)),
        Mnemonic::Sll => shifted(value << 1, high, false, ps1),
        Mnemonic::Srl => shifted(value >> 1, low, false, ps1),
        Mnemonic::Sra => shifted((value >> 1) | (value & 0x80), low, false, ps1),
        Mnemonic::Da => decimal_adjust(value, ps1),
        Mnemonic::Swap => (value.rotate_left(4), ps1),
        _ => return None,
    })
}
