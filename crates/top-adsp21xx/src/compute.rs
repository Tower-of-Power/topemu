// SPDX-License-Identifier: MPL-2.0
use super::{Bank, INTEGER, LATCH, SAT, State, registers::signed};

const AZ: u16 = 1;
const AN: u16 = 2;
const AV: u16 = 4;
const AC: u16 = 8;
const AS: u16 = 16;
const AQ: u16 = 32;
const MV: u16 = 64;
const SS: u16 = 128;

fn low(v: i64) -> u16 {
    let b = v.to_le_bytes();
    u16::from_le_bytes([b[0], b[1]])
}
fn sx(v: u16) -> i64 {
    i64::from(signed(v, 16))
}

impl Bank {
    fn x(&self, op: u16, base: usize) -> u16 {
        let index = usize::from((op >> 8) & 7);
        self.r[if index < 2 { base + index } else { 8 + index }]
    }
    fn y(&self, op: u16, alu: bool) -> u16 {
        let pair = if alu { 4 } else { 6 };
        match (op >> 11) & 3 {
            0 => self.r[pair],
            1 => self.r[pair + 1],
            2 if alu => self.af,
            2 => self.mf,
            _ => 0,
        }
    }
    pub(super) fn mr(&self) -> i64 {
        (sx(self.r[13]) << 32) | (i64::from(self.r[12]) << 16) | i64::from(self.r[11])
    }
    fn set_mr(&mut self, v: i64) {
        self.r[11] = low(v);
        self.r[12] = low(v >> 16);
        self.r[13] = low((v << 24) >> 56);
    }
    pub(super) fn sr(&self) -> u32 {
        u32::from(self.r[14]) | (u32::from(self.r[15]) << 16)
    }
    fn set_sr(&mut self, value: u32) {
        let [a, b, c, d] = value.to_le_bytes();
        self.r[14] = u16::from_le_bytes([a, b]);
        self.r[15] = u16::from_le_bytes([c, d]);
    }
}

impl State {
    fn flag(&mut self, mask: u16, set: bool) {
        if set {
            self.astat |= mask;
        } else {
            self.astat &= !mask;
        }
    }
    pub(super) fn compute(&mut self, op: u32, feedback: bool) {
        let fields = low(i64::from(op));
        let function = (op >> 13) & 15;
        if op & 0x2_0000 != 0 {
            self.alu(fields, function, feedback);
        } else if function != 0 {
            self.mac(fields, function, feedback);
        }
    }

    fn alu(&mut self, op: u16, function: u32, feedback: bool) {
        let x = sx(self.bank().x(op, 0));
        let y = sx(self.bank().y(op, true));
        let carry = i64::from(self.astat & AC != 0);
        // Keep the signed result wide for AV. Carry/borrow uses the
        // corresponding unsigned operands, including an incoming carry.
        let ux = x & 65535;
        let uy = y & 65535;
        let (v, c) = match function {
            0 => (y, false),
            1 => (y + 1, uy == 65535),
            2 => (x + y + carry, ux + uy + carry > 65535),
            3 => (x + y, ux + uy > 65535),
            4 => (!y, false),
            5 => (-y, y == 0),
            6 => (x - y + carry - 1, ux + carry > uy),
            7 => (x - y, ux >= uy),
            8 => (y - 1, uy != 0),
            9 => (y - x, uy >= ux),
            10 => (y - x + carry - 1, uy + carry > ux),
            11 => (!x, false),
            12 => (x & y, false),
            13 => (x | y, false),
            14 => (x ^ y, false),
            _ => {
                self.flag(AS, x < 0);
                (x.abs(), false)
            }
        };
        let overflow = !(-32768..=32767).contains(&v);
        self.flag(AC, c);
        if overflow || self.mstat & LATCH == 0 {
            self.flag(AV, overflow);
        }
        self.flag(AZ, low(v) == 0);
        self.flag(AN, low(v) & 0x8000 != 0);
        if feedback {
            self.bank_mut().af = low(v);
        } else {
            self.bank_mut().r[10] = low(if self.mstat & SAT != 0 {
                v.clamp(-32768, 32767)
            } else {
                v
            });
        }
    }

    pub(super) fn divide(&mut self, op: u16, first: bool) {
        let x = self.bank().x(op, 0);
        let y = if first {
            self.bank().y(op, true)
        } else {
            self.bank().af
        };
        let bottom = self.bank().r[4];
        let rem = if first {
            y
        } else if self.astat & AQ != 0 {
            y.wrapping_add(x)
        } else {
            y.wrapping_sub(x)
        };
        let q = (rem ^ x) & 0x8000 != 0;
        self.flag(AQ, q);
        self.bank_mut().af = (rem << 1) | (bottom >> 15);
        self.bank_mut().r[4] = (bottom << 1) | u16::from(q == first);
    }

    fn mac(&mut self, op: u16, function: u32, feedback: bool) {
        let x = self.bank().x(op, 2);
        let y = self.bank().y(op, false);
        let round = function < 4;
        let left = if round || function & 2 == 0 {
            sx(x)
        } else {
            i64::from(x)
        };
        let right = if round || function & 1 == 0 {
            sx(y)
        } else {
            i64::from(y)
        };
        let product = (left * right) << u32::from(self.mstat & INTEGER == 0);
        let mut v = match function {
            2 | 8..=11 => self.bank().mr() + product,
            3 | 12..=15 => self.bank().mr() - product,
            _ => product,
        };
        if round {
            let tie = low(v) == 0x8000;
            v += 0x8000;
            if tie {
                v &= !0x1_0000;
            }
        }
        if feedback {
            self.bank_mut().mf = low(v >> 16);
        } else {
            self.flag(MV, i32::try_from(v).is_err());
            self.bank_mut().set_mr(v);
        }
    }
    pub(super) fn saturate(&mut self) {
        if self.astat & MV != 0 {
            let limit = if self.bank().mr() < 0 {
                i32::MIN
            } else {
                i32::MAX
            };
            self.bank_mut().set_mr(i64::from(limit));
        }
    }

    pub(super) fn shift(&mut self, op: u16, immediate: bool, parallel: bool) {
        let function = (op >> 11) & if parallel { 7 } else { 15 };
        let x = self.bank().x(op, 8);
        let count = signed(if immediate { op } else { self.bank().r[9] }, 8);
        if function >= 12 {
            self.exponent(function, x);
            return;
        }
        let hi = function & 2 == 0;
        let norm = function >= 8;
        let arithmetic = (4..8).contains(&function);
        let mut v = if arithmetic || (norm && hi) {
            sx(x)
        } else {
            i64::from(x)
        };
        if hi {
            v <<= 16;
        }
        let amount = if norm { -count } else { count };
        if amount < 0 {
            if norm && hi {
                // The first right shift brings AC into bit 31.
                v = (v & 0xffff_ffff) | (i64::from(self.astat & AC != 0) << 32);
            }
            v >>= amount.unsigned_abs().min(63);
        } else {
            v <<= amount.min(63);
        }
        let mut result = u32::try_from(v & 0xffff_ffff).unwrap_or_default();
        if function & 1 != 0 {
            result |= self.bank().sr();
        }
        self.bank_mut().set_sr(result);
    }

    fn exponent(&mut self, function: u16, x: u16) {
        let negative = x & 0x8000 != 0;
        let leading = |value: u16| i16::try_from(value.leading_zeros()).unwrap_or_default();
        let exp = 1 - leading(if negative { !x } else { x });
        let se = match function {
            13 if self.astat & AV != 0 => {
                self.flag(SS, !negative);
                1
            }
            12 | 13 => {
                self.flag(SS, negative);
                exp
            }
            14 => {
                if signed(self.bank().r[9], 8) != -15 {
                    return;
                }
                -15 - leading(if self.astat & SS != 0 { !x } else { x })
            }
            _ => {
                self.bank_mut().sb = self.bank().sb.max(exp);
                return;
            }
        };
        self.bank_mut().r[9] = u16::from_ne_bytes(se.to_ne_bytes());
    }
}
