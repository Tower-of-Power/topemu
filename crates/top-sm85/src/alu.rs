// SPDX-License-Identifier: MPL-2.0
//! Byte arithmetic and logic (crate header, quirk 6).
//!
//! The data book defines each flag \[1] p. 79 and gives no table of which
//! instruction changes which flag. The rules here apply those definitions
//! in the usual way and are `inferred` until the reference read (U-4423).

use crate::{state::flag, table::Mnemonic};

const ARITHMETIC: u8 = flag::C | flag::Z | flag::S | flag::V | flag::D | flag::H;

/// The result of a two-operand byte operation.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) struct Outcome {
    pub value: u8,
    pub ps1: u8,
    /// False for CMP, which keeps the destination.
    pub store: bool,
}

fn sign_zero(value: u8) -> u8 {
    let mut flags = 0;
    if value == 0 {
        flags |= flag::Z;
    }
    if value & 0x80 != 0 {
        flags |= flag::S;
    }
    flags
}

fn add(dst: u8, src: u8, carry: bool, ps1: u8) -> (u8, u8) {
    let carry = u16::from(carry);
    let [value, high] = (u16::from(dst) + u16::from(src) + carry).to_le_bytes();
    let mut flags = (ps1 & !ARITHMETIC) | sign_zero(value);
    if high != 0 {
        flags |= flag::C;
    }
    if (dst ^ value) & (src ^ value) & 0x80 != 0 {
        flags |= flag::V;
    }
    if u16::from(dst & 15) + u16::from(src & 15) + carry > 15 {
        flags |= flag::H;
    }
    (value, flags)
}

fn sub(dst: u8, src: u8, borrow: bool, ps1: u8) -> (u8, u8) {
    let borrow = u16::from(borrow);
    let [value, high] = u16::from(dst)
        .wrapping_sub(u16::from(src))
        .wrapping_sub(borrow)
        .to_le_bytes();
    // D records that the last operation was a subtract [1] p. 79.
    let mut flags = (ps1 & !ARITHMETIC) | flag::D | sign_zero(value);
    if high != 0 {
        flags |= flag::C;
    }
    if (dst ^ src) & (dst ^ value) & 0x80 != 0 {
        flags |= flag::V;
    }
    if u16::from(dst & 15) < u16::from(src & 15) + borrow {
        flags |= flag::H;
    }
    (value, flags)
}

/// Logic operations change Z and S only. Whether they also clear V or
/// touch C, D and H is not documented (U-4423).
fn logic(value: u8, ps1: u8) -> (u8, u8) {
    (value, (ps1 & !(flag::Z | flag::S)) | sign_zero(value))
}

/// Run one of the eight operations of [`crate::table::ALU`].
///
/// Returns `None` for any other mnemonic.
pub(crate) fn byte(operation: Mnemonic, dst: u8, src: u8, ps1: u8) -> Option<Outcome> {
    let carry = ps1 & flag::C != 0;
    let ((value, ps1), store) = match operation {
        Mnemonic::Cmp => (sub(dst, src, false, ps1), false),
        Mnemonic::Add => (add(dst, src, false, ps1), true),
        Mnemonic::Sub => (sub(dst, src, false, ps1), true),
        Mnemonic::Adc => (add(dst, src, carry, ps1), true),
        Mnemonic::Sbc => (sub(dst, src, carry, ps1), true),
        Mnemonic::And => (logic(dst & src, ps1), true),
        Mnemonic::Or => (logic(dst | src, ps1), true),
        Mnemonic::Xor => (logic(dst ^ src, ps1), true),
        _ => return None,
    };
    Some(Outcome { value, ps1, store })
}

const WORD: u8 = flag::C | flag::Z | flag::S | flag::V | flag::D;

/// The result of a two-operand word operation.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) struct WordOutcome {
    pub value: u16,
    pub ps1: u8,
    /// False for CMPW, which keeps the destination.
    pub store: bool,
}

fn sign_zero_word(value: u16) -> u8 {
    let mut flags = 0;
    if value == 0 {
        flags |= flag::Z;
    }
    if value & 0x8000 != 0 {
        flags |= flag::S;
    }
    flags
}

/// Word add. H is left alone: which bit a word half carry would come
/// from is not documented (U-4423).
fn add_word(dst: u16, src: u16, carry: bool, ps1: u8) -> (u16, u8) {
    let (partial, first) = dst.overflowing_add(src);
    let (value, second) = partial.overflowing_add(u16::from(carry));
    let mut flags = (ps1 & !WORD) | sign_zero_word(value);
    if first || second {
        flags |= flag::C;
    }
    if (dst ^ value) & (src ^ value) & 0x8000 != 0 {
        flags |= flag::V;
    }
    (value, flags)
}

fn sub_word(dst: u16, src: u16, borrow: bool, ps1: u8) -> (u16, u8) {
    let (partial, first) = dst.overflowing_sub(src);
    let (value, second) = partial.overflowing_sub(u16::from(borrow));
    let mut flags = (ps1 & !WORD) | flag::D | sign_zero_word(value);
    if first || second {
        flags |= flag::C;
    }
    if (dst ^ src) & (dst ^ value) & 0x8000 != 0 {
        flags |= flag::V;
    }
    (value, flags)
}

fn logic_word(value: u16, ps1: u8) -> (u16, u8) {
    (value, (ps1 & !(flag::Z | flag::S)) | sign_zero_word(value))
}

/// Run one of the eight operations of [`crate::table::ALU_WORD`].
///
/// Returns `None` for any other mnemonic.
pub(crate) fn word(operation: Mnemonic, dst: u16, src: u16, ps1: u8) -> Option<WordOutcome> {
    let carry = ps1 & flag::C != 0;
    let ((value, ps1), store) = match operation {
        Mnemonic::Cmpw => (sub_word(dst, src, false, ps1), false),
        Mnemonic::Addw => (add_word(dst, src, false, ps1), true),
        Mnemonic::Subw => (sub_word(dst, src, false, ps1), true),
        Mnemonic::Adcw => (add_word(dst, src, carry, ps1), true),
        Mnemonic::Sbcw => (sub_word(dst, src, carry, ps1), true),
        Mnemonic::Andw => (logic_word(dst & src, ps1), true),
        Mnemonic::Orw => (logic_word(dst | src, ps1), true),
        Mnemonic::Xorw => (logic_word(dst ^ src, ps1), true),
        _ => return None,
    };
    Some(WordOutcome { value, ps1, store })
}

/// A rotate or shift result: C takes the bit that left the byte, Z and S
/// follow the result, the other flags stay (`inferred`, U-4423).
fn shifted(value: u8, carry_out: bool, ps1: u8) -> (u8, u8) {
    let mut flags = (ps1 & !(flag::C | flag::Z | flag::S)) | sign_zero(value);
    if carry_out {
        flags |= flag::C;
    }
    (value, flags)
}

/// INC and DEC: Z and S follow the result and V marks the signed wrap;
/// C, D and H stay (`inferred`, U-4423).
fn stepped(value: u8, overflow: bool, ps1: u8) -> (u8, u8) {
    let mut flags = (ps1 & !(flag::Z | flag::S | flag::V)) | sign_zero(value);
    if overflow {
        flags |= flag::V;
    }
    (value, flags)
}

/// Run a one-operand byte operation. The results are the data book's
/// definitions \[1] p. 134; RL is the plain rotate, the name the copy read
/// lost from its table.
///
/// Returns `None` for DA, whose adjustment rule is not documented in what
/// was read (U-4423), and for any mnemonic that is not a one-operand
/// byte operation.
pub(crate) fn unary(operation: Mnemonic, value: u8, ps1: u8) -> Option<(u8, u8)> {
    let carry = u8::from(ps1 & flag::C != 0);
    let high = value & 0x80 != 0;
    let low = value & 1 != 0;
    Some(match operation {
        Mnemonic::Neg => sub(0, value, false, ps1),
        Mnemonic::Com => logic(!value, ps1),
        Mnemonic::Inc => stepped(value.wrapping_add(1), value == 0x7f, ps1),
        Mnemonic::Dec => stepped(value.wrapping_sub(1), value == 0x80, ps1),
        Mnemonic::Rl => shifted(value.rotate_left(1), high, ps1),
        Mnemonic::Rlc => shifted((value << 1) | carry, high, ps1),
        Mnemonic::Rr => shifted(value.rotate_right(1), low, ps1),
        Mnemonic::Rrc => shifted((value >> 1) | (carry << 7), low, ps1),
        Mnemonic::Sll => shifted(value << 1, high, ps1),
        Mnemonic::Srl => shifted(value >> 1, low, ps1),
        Mnemonic::Sra => shifted((value >> 1) | (value & 0x80), low, ps1),
        Mnemonic::Swap => logic(value.rotate_left(4), ps1),
        _ => return None,
    })
}
