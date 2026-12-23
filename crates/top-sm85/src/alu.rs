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
