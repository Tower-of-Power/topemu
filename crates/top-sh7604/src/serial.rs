// SPDX-License-Identifier: MPL-2.0
//! SCI shifter, frame and status registers (H §13).
#[derive(Clone, Copy, Debug)]
pub struct Sci {
    regs: [u8; 6],
    seen: u8,
    tx: u16,
    left: u8,
    phase: u32,
    rx: u16,
    bits: u8,
}
top_state::pod_struct!(Sci {
    1 => regs: [u8; 6],
    2 => seen: u8,
    3 => tx: u16,
    4 => left: u8,
    5 => phase: u32,
    6 => rx: u16,
    7 => bits: u8,
});
impl Sci {
    pub(crate) const POWER: Self = Self {
        regs: [0, 0xff, 0, 0xff, 0x84, 0],
        seen: 0,
        tx: 0xffff,
        left: 0,
        phase: 0,
        rx: 0,
        bits: 0,
    };
    fn synchronous(self) -> bool {
        self.regs[0] & 128 != 0
    }
    fn width(self) -> u8 {
        if !self.synchronous() && self.regs[0] & 64 != 0 {
            7
        } else {
            8
        }
    }
    fn parity(self) -> bool {
        !self.synchronous() && self.regs[0] & 32 != 0
    }
    fn parity_bit(self, data: u16) -> u16 {
        u16::from(data.count_ones() & 1 != 0) ^ u16::from(self.regs[0] & 16 != 0)
    }
    fn frame(self) -> (u16, u8) {
        let width = self.width();
        let mut data = u16::from(self.regs[3]) & ((1 << width) - 1);
        if self.synchronous() {
            return (data, width);
        }
        let mut len = width;
        if self.parity() {
            data |= self.parity_bit(data) << len;
            len += 1;
        }
        data <<= 1;
        len += 1;
        let stops = 1 + u8::from(self.regs[0] & 8 != 0);
        data |= ((1 << stops) - 1) << len;
        (data, len + stops)
    }
    pub(crate) fn clocking(&self) -> bool {
        self.left != 0 && self.regs[2] & 2 == 0
    }
    pub(crate) fn next_bit(self) -> u64 {
        if !self.clocking() {
            return u64::MAX;
        }
        u64::from(self.period().saturating_sub(self.phase).max(1))
    }
    fn period(self) -> u32 {
        (u32::from(self.regs[1]) + 1)
            * (1 << (2 * (self.regs[0] & 3)))
            * if self.synchronous() { 16 } else { 128 }
    }
    pub(crate) fn advance(&mut self, clocks: u64) {
        if !self.clocking() {
            return;
        }
        let period = self.period();
        let time = clocks + u64::from(self.phase);
        self.phase = u32::try_from(time % u64::from(period)).unwrap_or(0);
        for _ in 0..(time / u64::from(period)).min(24) {
            self.shift();
        }
    }
    fn start(&mut self) {
        if self.left == 0 && self.regs[2] & 32 != 0 && self.regs[4] & 128 == 0 {
            (self.tx, self.left) = self.frame();
            self.regs[4] = (self.regs[4] | 128) & !4;
        }
    }
    fn shift(&mut self) {
        if self.left > 0 {
            self.tx = (self.tx >> 1) | 0x8000;
            self.left -= 1;
            if self.left == 0 {
                self.regs[4] |= 4;
                self.start();
            }
        }
    }
    /// Unwired Play has no bit clock or peer receiver. Finish any frame
    /// started by the status write, including the normal TEND transition.
    pub(crate) fn finish_unwired(&mut self) {
        while self.left != 0 {
            self.shift();
        }
    }
    #[must_use]
    pub fn txd(self) -> bool {
        self.left == 0 || self.tx & 1 != 0
    }
    /// Sample the peer's data pin at the receiver's bit centre.
    pub fn receive_bit(&mut self, high: bool) {
        if self.regs[2] & 16 == 0 {
            return;
        }
        let width = self.width();
        if !self.synchronous() && self.bits == 0 {
            if !high {
                self.rx = 0;
                self.bits = 1;
            }
            return;
        }
        let bit = self.bits - u8::from(!self.synchronous());
        if bit < width {
            if bit == 0 {
                self.rx = 0;
            }
            self.rx |= u16::from(high) << bit;
        } else if self.parity() && bit == width {
            if self.parity_bit(self.rx) != u16::from(high) {
                self.regs[4] |= 8;
            }
        } else if !high {
            self.regs[4] |= 16;
        }
        self.bits += 1;
        let end = if self.synchronous() {
            width
        } else {
            width + 2 + u8::from(self.parity()) + u8::from(self.regs[0] & 8 != 0)
        };
        if self.bits >= end {
            self.bits = 0;
            if self.regs[4] & 64 != 0 {
                self.regs[4] |= 32;
            } else {
                self.regs[5] = self.rx.to_le_bytes()[0];
                self.regs[4] |= 64;
            }
        }
    }
    pub fn external_clock(&mut self, high: bool) {
        if self.regs[2] & 2 != 0 {
            self.receive_bit(high);
            self.shift();
        }
    }
    pub(crate) fn dma_requests(&self) -> [bool; 2] {
        [self.regs[4] & 64 != 0, self.regs[4] & 128 != 0]
    }
    pub(crate) fn irq(self) -> Option<usize> {
        let status = self.regs[4];
        let ctrl = self.regs[2];
        // No interrupt enable is set (TIE, RIE, TEIE): nothing can request.
        if ctrl & 0xc4 == 0 {
            return None;
        }
        [
            ctrl & 64 != 0 && status & 0x38 != 0,
            ctrl & 64 != 0 && status & 64 != 0,
            ctrl & 128 != 0 && status & 128 != 0,
            ctrl & 4 != 0 && status & 4 != 0,
        ]
        .into_iter()
        .position(|v| v)
    }
    pub(crate) fn peek(&self, index: usize) -> u8 {
        self.regs.get(index).copied().unwrap_or(0)
    }

    pub(crate) fn access(&mut self, i: usize, write: bool, value: u8) -> u8 {
        if write {
            match i {
                0..=3 => {
                    self.regs[i] = value;
                    if i == 2 && value & 32 == 0 {
                        self.left = 0;
                        self.regs[4] |= 0x84;
                    }
                    if i == 0 || i == 2 {
                        self.bits = 0;
                    }
                }
                4 => {
                    self.regs[4] &= !(self.seen & !value & 0xf8);
                    self.seen &= self.regs[4];
                    self.start();
                }
                _ => {}
            }
        } else if i == 4 {
            self.seen = self.regs[4];
        }
        self.regs[i]
    }
}
