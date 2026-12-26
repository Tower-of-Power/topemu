// SPDX-License-Identifier: MPL-2.0
use top_softfloat::{Env, F32, Flags, Rounding, ToInt};
use top_state::pod_struct;

use crate::registers::{NEGATIVE, Registers, ZERO};

const FP: Env = Env::new();
const SIGN: u32 = 1 << 31;

/// Floating results awaiting retirement. Absent destinations keep their
/// post-transfer contents.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct Writeback {
    pub d: Option<u32>,
    pub product: Option<u32>,
    /// Replacement sign/zero bits (status mask 0x0a), if updated.
    pub condition: Option<u8>,
    /// Diagnostic flags in the same encoding as [`Registers::exceptions`].
    pub exceptions: u16,
}

pod_struct!(Writeback {
    1 => d: Option<u32>,
    2 => product: Option<u32>,
    3 => condition: Option<u8>,
    4 => exceptions: u16 => 0..32,
});

fn condition(bits: u32, floating: bool) -> u8 {
    if bits == 0 || (floating && bits == SIGN) {
        ZERO
    } else if bits & SIGN != 0 {
        NEGATIVE
    } else {
        0
    }
}

impl Writeback {
    pub(super) fn valid(self) -> bool {
        let shape = match (self.d, self.product, self.condition) {
            (Some(d), _, Some(cc)) => cc == condition(d, true),
            (None, None, Some(0 | ZERO | NEGATIVE)) | (None, Some(_), None) => true,
            _ => false,
        };
        shape && self.exceptions < 32
    }

    pub(super) fn apply(self, regs: &mut Registers) {
        if let Some(bits) = self.d {
            regs.d = bits;
        }
        if let Some(bits) = self.product {
            regs.p = bits;
        }
        if let Some(cc) = self.condition {
            regs.condition = cc;
        }
        regs.exceptions = self.exceptions;
    }
}

// A binary32 halfway value has exponent -1..22 and exactly the high
// fractional bit set below the units place. Only ties need a directed
// rounding override. Adding 0.5 in binary32 would double-round near ties.
fn to_integer(value: F32, mode: u16) -> (u32, Flags) {
    let exponent = (value.0 >> 23) & 0xff;
    let halfway = (126..=149).contains(&exponent)
        && (value.0 | 0x0080_0000).trailing_zeros() == 149 - exponent;
    let direction = match (mode >> 1) & 3 {
        0 if !halfway => Rounding::Nearest,
        0 if value.0 & SIGN != 0 => Rounding::Down,
        0 | 1 => Rounding::Up,
        2 => Rounding::Down,
        _ => Rounding::Zero,
    };
    let (result, flags) = FP.with_rounding(direction).to_signed(value, 32);
    let bits = match result {
        ToInt::Value(n) => u32::from_ne_bytes(
            i32::try_from(n)
                .expect("signed 32-bit conversion")
                .to_ne_bytes(),
        ),
        ToInt::Nan | ToInt::OutOfRange { .. } => SIGN,
    };
    (bits, flags)
}

/// Compute from the issue-time operands. Integer and conversion results
/// go into the tentative registers. The floating unit has a separate latch.
pub(super) fn execute(op: u8, regs: &mut Registers, late: &mut Option<Writeback>) -> Option<()> {
    if op == 0 {
        return Some(());
    }
    let (a, b, d, p) = (F32(regs.a), F32(regs.b), F32(regs.d), F32(regs.p));
    let shift = u32::from(regs.shift);
    if matches!(op, 0x05..=0x14) && regs.mode & 1 == 0 {
        return None;
    }
    let (bits, flags) = match op {
        1 => (d.0 & a.0, Flags::NONE),
        2 => (d.0 | a.0, Flags::NONE),
        3 => (d.0 ^ a.0, Flags::NONE),
        4 => (!d.0, Flags::NONE),
        0x0e => {
            let (value, flags) =
                FP.from_signed::<F32>(i64::from(i32::from_ne_bytes(d.0.to_ne_bytes())));
            (value.0, flags)
        }
        0x0f => to_integer(d, regs.mode),
        0x16 => (d.0.checked_shr(shift)?, Flags::NONE),
        0x17 | 0x19 => (d.0.checked_shl(shift)?, Flags::NONE),
        0x18 => (
            u32::from_ne_bytes(
                i32::from_ne_bytes(d.0.to_ne_bytes())
                    .checked_shr(shift)?
                    .to_ne_bytes(),
            ),
            Flags::NONE,
        ),
        0x1a => (d.0.wrapping_add(a.0), Flags::NONE),
        0x1b => (d.0.wrapping_sub(a.0), Flags::NONE),
        _ => {
            *late = Some(floating(op, a, b, d, p)?);
            return Some(());
        }
    };
    regs.d = bits;
    regs.condition = condition(bits, false);
    regs.exceptions = flags.intersection(Flags::IEEE).bits();
    Some(())
}

fn floating(op: u8, a: F32, b: F32, d: F32, p: F32) -> Option<Writeback> {
    let (result, mut flags): (F32, Flags) = match op {
        0x05 | 0x07 => FP.sub(d, a),
        0x06 => FP.add(d, a),
        0x08 => (d, Flags::NONE),
        0x09 | 0x0c => FP.add(d, p),
        0x0a => FP.sub(d, p),
        0x0b => (F32(d.0 & !SIGN), Flags::NONE),
        0x0d => (p, Flags::NONE),
        0x10 => FP.div(d, a),
        0x11 => (F32(if d.0 == 0 { 0 } else { d.0 ^ SIGN }), Flags::NONE),
        0x13 => FP.add(b, a),
        0x14 => FP.sub(b, a),
        _ => return None,
    };
    let product = matches!(op, 0x08..=0x0a | 0x0d).then(|| {
        let (next, exceptions) = FP.mul::<_, F32>(a, b);
        flags = flags | exceptions;
        next.0
    });
    Some(Writeback {
        d: (!matches!(op, 0x05 | 0x08)).then_some(result.0),
        product,
        condition: (op != 0x08).then(|| condition(result.0, true)),
        exceptions: flags.intersection(Flags::IEEE).bits(),
    })
}
