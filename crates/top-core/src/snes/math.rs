// SPDX-License-Identifier: MPL-2.0
//! 5A22 bit-serial arithmetic continuation (board §4).

use top_state::pod_struct;

#[derive(Clone, Copy)]
pub(super) struct Math {
    pub(super) factor: u8,
    pub(super) dividend: u16,
    pub(super) quotient: u16,
    pub(super) product: u16,
    shift: u32,
    dividing: bool,
    remaining: u8,
}

pod_struct!(Math {
    1 => factor: u8, 2 => dividend: u16, 3 => quotient: u16, 4 => product: u16,
    5 => shift: u32, 6 => dividing: bool, 7 => remaining: u8,
});

impl Default for Math {
    fn default() -> Self {
        Self {
            factor: 0xff,
            dividend: 0xffff,
            quotient: 0,
            product: 0,
            shift: 0,
            dividing: false,
            remaining: 0,
        }
    }
}

impl Math {
    pub(super) const fn busy_state(self) -> (bool, u8) {
        (self.dividing, self.remaining)
    }

    pub(super) const fn valid(self) -> bool {
        self.remaining <= if self.dividing { 16 } else { 8 }
    }

    pub(super) fn idle(&mut self) {
        self.remaining = 0;
    }

    pub(super) fn tick(&mut self) -> bool {
        if self.remaining == 0 {
            return false;
        }
        self.remaining -= 1;
        if self.dividing {
            self.shift >>= 1;
            self.quotient <<= 1;
            if u32::from(self.product) >= self.shift {
                let [lo, hi, ..] = self.shift.to_le_bytes();
                self.product -= u16::from_le_bytes([lo, hi]);
                self.quotient |= 1;
            }
        } else {
            if self.quotient & 1 != 0 {
                let [lo, hi, ..] = self.shift.to_le_bytes();
                self.product = self.product.wrapping_add(u16::from_le_bytes([lo, hi]));
            }
            self.shift <<= 1;
            self.quotient >>= 1;
        }
        self.remaining == 0
    }

    pub(super) fn multiply(&mut self, value: u8, finished: bool) {
        self.product = 0;
        if self.remaining == 0 {
            self.quotient = u16::from_le_bytes([self.factor, value]);
            if !finished {
                self.shift = u32::from(value);
                self.dividing = false;
                self.remaining = 8;
            }
        }
    }

    pub(super) fn divide(&mut self, value: u8, finished: bool) {
        self.product = self.dividend;
        if self.remaining == 0 && !finished {
            self.shift = u32::from(value) << 16;
            self.dividing = true;
            self.remaining = 16;
        }
    }
}
