// SPDX-License-Identifier: MPL-2.0

use super::{Bus, GsuScalars, PIXEL, RAN, Sliver};

const fn plane_offset(plane: u8) -> u32 {
    u32::from_le_bytes([((plane >> 1) << 4) + (plane & 1), 0, 0, 0])
}

impl GsuScalars {
    pub(super) fn load_color(&mut self, data: u8) {
        self.color = match self.por & 0x0c {
            4 | 12 => (self.color & 0xf0) | (data >> 4),
            8 => (self.color & 0xf0) | (data & 15),
            _ => data,
        };
    }

    pub(super) const fn bpp(mode: u8) -> u8 {
        match mode & 3 {
            0 => 2,
            3 => 8,
            _ => 4,
        }
    }

    fn row(&self, x: u8, y: u8) -> u32 {
        let x = u32::from(x);
        let y = u32::from(y);
        let tile = match self.pixel_mode >> 2 {
            0 => ((x & 0xf8) << 1) + (y >> 3),
            1 => (x >> 3) * 20 + (y >> 3),
            2 => (x >> 3) * 24 + (y >> 3),
            _ => ((y & 0x80) << 2) + ((x & 0x80) << 1) + ((y & 0x78) << 1) + ((x & 0x78) >> 3),
        };
        (u32::from(self.scbr) << 10)
            + tile * u32::from(Self::bpp(self.pixel_mode)) * 8
            + (y & 7) * 2
    }

    fn xy(&self) -> (u8, u8) {
        (self.r[1].to_le_bytes()[0], self.r[2].to_le_bytes()[0])
    }

    pub(super) fn start_pixel(&mut self, read: bool) {
        let height = if self.por & 16 != 0 {
            3
        } else {
            ((self.scmr >> 4) & 2) | ((self.scmr >> 2) & 1)
        };
        self.pixel_mode = (height << 2) | (self.scmr & 3);
        if !read {
            let mask = match Self::bpp(self.pixel_mode) {
                2 => 3,
                8 if self.por & 8 == 0 => 255,
                _ => 15,
            };
            if self.por & 1 == 0 && self.color & mask == 0 {
                self.r[1] = self.r[1].wrapping_add(1);
                self.finish(false, false);
                return;
            }
            let (x, y) = self.xy();
            let same_sliver = (x & 0xf8, y) == (self.primary.x, self.primary.y);
            let fills = self.primary.valid | (1 << ((x & 7) ^ 7)) == 255;
            if self.secondary.valid == 0 || (same_sliver && !fills) {
                self.plot();
                return;
            }
        }
        self.phase = PIXEL;
        self.pixel_read = read;
        self.pixel_stage = 0;
        self.pixel_plane = 0;
        self.pixel_value = 0;
    }

    fn plot(&mut self) {
        let (x, y) = self.xy();
        let bit = (x & 7) ^ 7;
        if (x & 0xf8, y) != (self.primary.x, self.primary.y) {
            self.secondary = self.primary;
            self.primary = Sliver {
                x: x & 0xf8,
                y,
                ..Sliver::default()
            };
        }
        let mut color = self.color;
        if self.por & 2 != 0 && Self::bpp(self.pixel_mode) != 8 {
            if (x ^ y) & 1 != 0 {
                color >>= 4;
            }
            color &= 15;
        }
        self.primary.colors[usize::from(bit)] = color;
        self.primary.valid |= 1 << bit;
        if self.primary.valid == 255 {
            self.secondary = self.primary;
            self.primary.valid = 0;
        }
        self.r[1] = self.r[1].wrapping_add(1);
        self.finish(false, false);
    }

    pub(super) fn pixel_tick(&mut self, bus: &mut impl Bus) {
        if self.scmr & RAN == 0 || self.write_left != 0 {
            return;
        }
        let flushing = loop {
            let sliver = match self.pixel_stage {
                0 => self.secondary,
                1 => self.primary,
                _ => break None,
            };
            if sliver.valid != 0 {
                break Some(sliver);
            }
            self.pixel_stage += 1;
        };
        if !self.pixel_read && flushing.is_none() {
            self.plot();
            return;
        }
        if self.clocks == 0 {
            self.clocks = self.external_clocks();
            if flushing.is_some_and(|sliver| sliver.valid != 255) {
                self.clocks *= 2;
            }
        }
        self.clocks -= 1;
        let plane = self.pixel_plane;
        if let Some(sliver) =
            flushing.filter(|sliver| sliver.valid != 255 && self.clocks == self.external_clocks())
        {
            let addr = self.row(sliver.x, sliver.y) + plane_offset(plane);
            self.pixel_old = bus.ram_byte(addr) & !sliver.valid;
        }
        if self.clocks != 0 {
            return;
        }
        if let Some(sliver) = flushing {
            let addr = self.row(sliver.x, sliver.y) + plane_offset(plane);
            let mut value = if sliver.valid == 255 {
                0
            } else {
                self.pixel_old
            };
            for (bit, color) in sliver.colors.iter().enumerate() {
                if color & (1 << plane) != 0 {
                    value |= (1 << bit) & sliver.valid;
                }
            }
            bus.write_ram(addr, value);
        } else {
            let (x, y) = self.xy();
            let byte = bus.ram_byte(self.row(x, y) + plane_offset(plane));
            self.pixel_value |= ((byte >> ((x & 7) ^ 7)) & 1) << plane;
        }
        self.pixel_plane += 1;
        if self.pixel_plane == Self::bpp(self.pixel_mode) {
            self.pixel_plane = 0;
            match self.pixel_stage {
                0 => {
                    self.secondary.valid = 0;
                    if self.pixel_read {
                        self.pixel_stage = 1;
                    } else {
                        self.plot();
                    }
                }
                1 => {
                    self.primary.valid = 0;
                    self.pixel_stage = 2;
                }
                _ => {
                    let jumped = self.result(u16::from(self.pixel_value));
                    self.finish(jumped, false);
                }
            }
        }
    }
}
