// SPDX-License-Identifier: MPL-2.0
//! Intel 8255A Mode 0 and cabinet wiring. Board references [1], [2], [5].

use crate::Board;
use top_state::Pod;

#[derive(Clone, Copy, Default)]
pub struct Inputs {
    /// Up, down, left and right in bits 0 through 3, pressed = 1.
    pub directions: [u8; 2],
    pub start: [bool; 2],
    pub coin: [bool; 2],
    pub service: bool,
}

impl Inputs {
    pub(super) fn contacts(self) -> [u8; 3] {
        let [one, two] = self.directions;
        let horizontal = |d: u8| (d & 4) << 3 | (d & 8) << 1;
        let pair = |[a, b]: [bool; 2]| u8::from(a) << 7 | u8::from(b) << 6;
        [
            pair(self.coin) | horizontal(one) | u8::from(self.service) << 2 | (two & 1),
            pair(self.start) | horizontal(two),
            (one & 2) << 5 | (one & 1) << 4 | (two & 2) >> 1,
        ]
    }
}

#[derive(Clone, Copy, Pod)]
pub(super) struct Ppi {
    #[id(1)]
    mode: u8,
    #[id(2)]
    latch: [u8; 3],
}

impl Ppi {
    pub const RESET: Self = Self {
        mode: 0x9b,
        latch: [0; 3],
    };

    pub fn valid(self) -> bool {
        self.mode & 0xe4 == 0x80
    }

    pub fn read(self, port: usize, pins: u8) -> u8 {
        let input = |bit| if self.mode & bit != 0 { 0xff } else { 0 };
        let mask = match port {
            0 => input(16),
            1 => input(2),
            2 => input(8) & 0xf0 | input(1) & 15,
            _ => return 0xff,
        };
        (pins & mask) | (self.latch[port] & !mask)
    }

    pub fn write(&mut self, port: usize, data: u8) {
        if port < 3 {
            self.latch[port] = data;
        } else if data & 0x80 == 0 {
            let bit = 1 << ((data >> 1) & 7);
            self.latch[2] = (self.latch[2] & !bit) | ((data & 1) * bit);
        } else if data & 0x64 == 0 {
            self.mode = data;
            self.latch = [0; 3];
        }
    }
}

impl Board {
    fn cabinet(&self) -> [u8; 3] {
        let [a, b, c] = self.regs.contacts.map(|v| !v);
        let dip = self.config.dip;
        [a, (b & !3) | (dip & 3), (c & !0x0e) | ((dip >> 1) & 0x0e)]
    }

    pub(super) fn main_read(&mut self, addr: usize) -> u8 {
        match addr {
            0..=0x3fff => self.regions.main[addr],
            0x8000..=0x87ff => self.work.bytes()[addr & 2047],
            0x8800..=0x8fff => {
                self.regs.watchdog = 0;
                0xff
            }
            0xa800..=0xafff => self.tiles.bytes()[addr & 1023],
            0xb000..=0xb7ff => self.objects.bytes()[addr & 255],
            0xc000..=0xffff => {
                let port = (addr >> 1) & 3;
                let mut value = 0xff;
                if addr & 0x1000 != 0 {
                    value &= self.regs.sound.read(port, 0xff);
                }
                if addr & 0x2000 != 0 {
                    let pins = self.cabinet().as_slice().get(port).copied().unwrap_or(0xff);
                    value &= self.regs.input.read(port, pins);
                }
                value
            }
            _ => 0xff,
        }
    }

    pub(super) fn main_write(&mut self, addr: usize, data: u8) {
        let r = &mut self.regs;
        let on = data & 1 != 0;
        match addr {
            0x8000..=0x87ff => assert!(self.work.set(addr & 2047, data)),
            0xa800..=0xafff => assert!(self.tiles.set(addr & 1023, data)),
            0xb000..=0xb7ff => assert!(self.objects.set(addr & 255, data)),
            0xb800..=0xbfff => match addr & 0x1c {
                8 => {
                    r.enabled = on;
                    r.nmi &= on;
                }
                12 => r.flip_y = on,
                16 => r.flip_x = on,
                24 | 28 => {
                    let slot = (addr >> 2) & 1;
                    if on && !r.meter_lines[slot] {
                        r.meters[slot] = r.meters[slot].wrapping_add(1);
                    }
                    r.meter_lines[slot] = on;
                }
                _ => {}
            },
            0xc000..=0xffff => {
                let port = (addr >> 1) & 3;
                if addr & 0x1000 != 0 {
                    let old = r.sound.read(1, 0);
                    r.sound.write(port, data);
                    r.irq |= old & !r.sound.read(1, 0) & 8 != 0;
                }
                if addr & 0x2000 != 0 {
                    r.input.write(port, data);
                }
            }
            _ => {}
        }
    }
}
