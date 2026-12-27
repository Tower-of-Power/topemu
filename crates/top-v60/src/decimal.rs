// SPDX-License-Identifier: MPL-2.0
//! Two-digit packed arithmetic and zoned conversions (crate note 8).

use crate::{CY, State, Z};

fn valid_pair(packed: u8) -> bool {
    packed & 15 < 10 && packed >> 4 < 10
}

/// Propagate carry or borrow through two decimal digits, units first.
fn arithmetic(left: u8, right: u8, subtract: bool, mut carry: bool) -> (u8, bool) {
    let mut result = 0;
    for shift in [0_u32, 4] {
        let digit = |pair: u8| ((pair >> shift) & 15) as i8;
        let incoming = digit(right) + i8::from(carry);
        let value = digit(left) + if subtract { -incoming } else { incoming };
        carry = !(0..10).contains(&value);
        result |= (value.rem_euclid(10) as u8) << shift;
    }
    (result, carry)
}

impl State {
    pub(super) fn decimal(&mut self) {
        let [source, target] = self.flight.args;
        let sub = self.flight.format & 31;
        let pattern = target.length;
        let byte = source.value as u8;
        let (result, clear_zero) = match sub {
            0..=2 if pattern == 0 => {
                let accumulator = target.value as u8;
                if !valid_pair(byte) || !valid_pair(accumulator) {
                    return self.stop();
                }
                let (left, right) = if sub == 2 {
                    (byte, accumulator)
                } else {
                    (accumulator, byte)
                };
                let (packed, carry) = arithmetic(left, right, sub != 0, self.regs.psw & CY != 0);
                self.regs.psw = (self.regs.psw & !CY) | (u32::from(carry) * CY);
                (u16::from(packed), packed != 0 || carry)
            }
            0x10 if pattern & !0xf0 == 0 && valid_pair(byte) => {
                let zone = pattern as u8;
                let pair = [zone | (byte >> 4), zone | (byte & 15)];
                (u16::from_le_bytes(pair), byte != 0)
            }
            0x18 => {
                let [tens, units] = (source.value as u16).to_le_bytes();
                let packed = (tens << 4) | (units & 15);
                if u32::from(tens & 0xf0) != pattern
                    || u32::from(units & 0xf0) != pattern
                    || !valid_pair(packed)
                {
                    return self.stop();
                }
                (u16::from(packed), packed != 0)
            }
            _ => return self.stop(),
        };
        if clear_zero {
            self.regs.psw &= !Z;
        }
        self.write_result(u64::from(result));
    }
}
