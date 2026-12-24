// SPDX-License-Identifier: MPL-2.0
//! Lisa as one chip: her registers and the state of her parts.
//!
//! Data that DMA brings has up to 64 bits, by `FMODE`, and comes through
//! [`Lisa::plane_data`] and [`Lisa::sprite_data`]. Every other write has one
//! word and comes through [`Lisa::write`].
//!
//! # Behaviour and quirks
//!
//! 1. `LISAID` reads `$F8` in the low byte. The high byte comes from the
//!    serial mouse bus, which this console does not use; it is 0 here.
//!    (Official \[2]; single source \[9] `custom.cpp:2339-2351` for the 0.)
//! 2. A write to a data register of a sprite or a plane by the processor or the
//!    Copper repeats its word through the width of the register, quirk 9 of
//!    [`super::shift`] and quirk 8 of [`super::sprite`].
//!
//! A write takes effect at once. The delays from a write to the picture, which
//! are in the table of [`super`], and the pixels themselves are not here yet:
//! tickets L-12 and L-15.
//!
//! References are numbered in the crate header.

use top_state::pod_struct;

use super::collision::Collision;
use super::shift::{self, Shifters};
use super::sprite::{self, Sprites};
use super::window::Window;
use super::{BPLCON3_RESET, BPLCON4_RESET, Palette};
use crate::joy::JoyCounters;
use crate::regs::Reg;

/// `LISAID` of this chip (quirk 1).
pub const IDENTIFICATION: u16 = 0x00F8;

/// The state of the chip.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Lisa {
    /// The chipset revision, 2 for this chip. Other revisions are not modelled.
    pub revision: u8,
    /// `BPLCON0` to `BPLCON4`.
    pub control: [u16; 5],
    /// `FMODE`.
    pub fmode: u16,
    /// The colour table.
    pub palette: Palette,
    /// The bit planes.
    pub shifters: Shifters,
    /// The sprites.
    pub sprites: Sprites,
    /// The collision registers.
    pub collision: Collision,
    /// The display window.
    pub window: Window,
    /// The counters of the controller ports.
    pub joy: JoyCounters,
}

pod_struct!(Lisa {
    1 => revision: u8 => 2..3,
    2 => control: [u16; 5],
    3 => fmode: u16,
    4 => palette: Palette,
    5 => shifters: Shifters,
    6 => sprites: Sprites,
    7 => collision: Collision,
    8 => window: Window,
    9 => joy: JoyCounters,
});

impl Default for Lisa {
    fn default() -> Self {
        Self::new()
    }
}

impl Lisa {
    /// The chip after reset.
    #[must_use]
    pub fn new() -> Self {
        Self {
            revision: 2,
            control: [0, 0, 0, BPLCON3_RESET, BPLCON4_RESET],
            fmode: 0,
            palette: Palette::black(),
            shifters: Shifters::default(),
            sprites: Sprites::default(),
            collision: Collision::default(),
            window: Window::default(),
            joy: JoyCounters::default(),
        }
    }

    /// Data of `plane` (0 to 7) from DMA, from the highest bit on.
    pub fn plane_data(&mut self, plane: u8, data: u64) {
        self.shifters.write(plane, data, self.fmode);
        if plane == 0 {
            self.window.planes = true;
            self.window.sprites = true;
        }
    }

    /// Image data of `sprite` from DMA: `SPRxDATA`, or `SPRxDATB` with
    /// `second`.
    pub fn sprite_data(&mut self, sprite: u8, second: bool, data: u64) {
        self.sprites.write_data(sprite, second, data);
        if !second {
            self.sprites.arm(sprite);
        }
    }

    /// A register read, or `None` when Lisa does not drive the bus.
    pub fn read(&mut self, reg: Reg) -> Option<u16> {
        Some(match reg {
            Reg::JOY0DAT => self.joy.read(0),
            Reg::JOY1DAT => self.joy.read(1),
            Reg::CLXDAT => self.collision.read(),
            Reg::LISAID => IDENTIFICATION,
            _ if (0x180..0x1C0).contains(&reg.offset()) => {
                let [.., low] = reg.rga().to_be_bytes();
                return self
                    .palette
                    .read(self.control[2], self.control[3], low & 31);
            }
            _ => return None,
        })
    }

    /// A write of one word. Registers of the other chips are ignored.
    pub fn write(&mut self, reg: Reg, value: u16) {
        match reg {
            Reg::BPLCON0 => self.control[0] = value,
            Reg::BPLCON1 => self.control[1] = value,
            Reg::BPLCON2 => self.control[2] = value,
            Reg::BPLCON3 => self.control[3] = value,
            Reg::BPLCON4 => self.control[4] = value,
            Reg::FMODE => self.fmode = value,
            Reg::DIWSTRT => self.window.write_start(value),
            Reg::DIWSTOP => self.window.write_stop(value),
            Reg::DIWHIGH => self.window.write_high(value),
            Reg::CLXCON => self.collision.write_control(value),
            Reg::CLXCON2 => self.collision.write_control2(value),
            Reg::JOYTEST => self.joy.write_test(value),
            _ => {
                let [.., low] = reg.rga().to_be_bytes();
                match reg.offset() {
                    0x110..=0x11E => {
                        self.plane_data(low & 7, shift::repeated(value, self.fmode));
                    }
                    0x140..=0x17E => {
                        let sprite = (low >> 2) & 7;
                        match low & 3 {
                            0 => self.sprites.write_position(sprite, value),
                            1 => self.sprites.write_control(sprite, value),
                            field => {
                                let data = sprite::repeated(value, self.fmode);
                                self.sprite_data(sprite, field == 3, data);
                            }
                        }
                    }
                    0x180..=0x1BE => {
                        self.palette
                            .write(self.control[2], self.control[3], low & 31, value);
                    }
                    _ => {}
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::lisa::{LOCT, RDRAM};
    use crate::regs::SpriteField;

    #[test]
    fn writes_reach_their_parts() {
        let mut lisa = Lisa::new();
        assert_eq!(lisa.read(Reg::LISAID), Some(0x00F8));
        lisa.write(Reg::BPLCON3, 3 << 13);
        lisa.write(Reg::color(31), 0x0123);
        lisa.write(Reg::BPLCON3, 3 << 13 | LOCT);
        lisa.write(Reg::color(31), 0x0456);
        assert_eq!(lisa.palette.rgb(3 * 32 + 31), 0x0014_2536);
        assert_eq!(lisa.read(Reg::color(31)), None);
        lisa.write(Reg::BPLCON2, RDRAM);
        assert_eq!(lisa.read(Reg::color(31)), Some(0x0456));

        lisa.write(Reg::FMODE, 0x0001);
        lisa.write(Reg::bitplane_data(7), 0x8001);
        assert_eq!(lisa.shifters.data[7], 0x8001_8001_0000_0000);
        assert!(!lisa.window.planes);
        lisa.write(Reg::bitplane_data(0), 1);
        assert!(lisa.window.planes && lisa.window.sprites);

        lisa.write(Reg::sprite(5, SpriteField::Position), 0x2C40);
        lisa.write(Reg::sprite(5, SpriteField::Control), 0x3081);
        assert_eq!(lisa.sprites.position[5], 0x40 << 3 | 4);
        assert_eq!(lisa.sprites.attached, 1 << 5);
        lisa.write(Reg::sprite(5, SpriteField::DataB), 0xF00F);
        assert_eq!(lisa.sprites.armed, 0);
        lisa.write(Reg::sprite(5, SpriteField::DataA), 0x0FF0);
        assert_eq!(lisa.sprites.armed, 1 << 5);
        assert_eq!(lisa.sprites.data_a[5], 0x0FF0 << 48);
        assert_eq!(lisa.sprites.data_b[5], 0xF00F << 48);
    }

    #[test]
    fn a_read_of_the_collisions_clears_them() {
        let mut lisa = Lisa::new();
        lisa.collision.data = 3;
        assert_eq!(lisa.read(Reg::CLXDAT), Some(0x8003));
        assert_eq!(lisa.read(Reg::CLXDAT), Some(0x8000));
        assert_eq!(lisa.read(Reg::BPLCON0), None);
    }
}
