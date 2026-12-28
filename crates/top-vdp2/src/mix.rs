// SPDX-License-Identifier: MPL-2.0
//! Which layer shows at each dot. The rules and their sources are in the
//! crate header, quirks 18 to 27. Extended calculation remains open.

use super::{Colour, Layer, PlaneDot, Registers, SpriteDot, SpriteKind, Vdp2, reg};

/// The most dots a line has.
pub const LINE_WIDTH: usize = 704;

/// The layers from the front to the back when their priority numbers are
/// equal. RBG1 takes the place of NBG0, and the external screen that of NBG1.
/// Official \[1] p. 225, table 11.1.
const ORDER: [Layer; 7] = [
    Layer::Sprite,
    Layer::Rbg0,
    Layer::Rbg1,
    Layer::Nbg0,
    Layer::Nbg1,
    Layer::Nbg2,
    Layer::Nbg3,
];

/// The front layer among `dots`, pairs of a layer and its priority number at
/// one dot. A priority number of 0 is transparent; the back screen shows when
/// nothing else does.
#[must_use]
pub fn front(dots: &[(Layer, u8)]) -> Layer {
    let mut best = (0, Layer::Back);
    for layer in ORDER {
        for &(_, priority) in dots.iter().filter(|(other, _)| *other == layer) {
            if priority > best.0 {
                best = (priority, layer);
            }
        }
    }
    best.1
}

impl Registers {
    /// Any requested colour calculation, including extended calculation
    /// and gradation (quirk 20). Independent of which layer wins a dot.
    #[must_use]
    pub const fn colour_calculation_enabled(&self) -> bool {
        self.get(reg::CCCTL) & 0x847F != 0
    }

    /// The priority number of a dot of normal plane `plane` or RBG0 (4), with the special
    /// priority function applied; 0 for a transparent dot.
    #[must_use]
    pub const fn plane_priority(&self, plane: u8, dot: &PlaneDot) -> u8 {
        if !dot.opaque {
            return 0;
        }
        let word = self.get(reg::PRINA + (plane as u32 & 6));
        let [_, number] = (word >> (8 * (plane & 1)) & 7).to_be_bytes();
        let low = match self.get(reg::SFPRMD) >> (2 * plane) & 3 {
            0 => return number,
            1 => dot.special_priority,
            2 => dot.special_priority && (self.direct(plane) || self.special_code(plane, dot.code)),
            _ => false,
        };
        number & 6 | low as u8
    }

    const fn direct(&self, plane: u8) -> bool {
        self.format(plane).direct()
    }

    /// The special function code that plane `plane` uses has the bit for the
    /// low four bits of a dot colour code. Official \[1] pp. 220 to 222.
    #[must_use]
    pub const fn special_code(&self, plane: u8, code: u8) -> bool {
        let second = self.get(reg::SFSEL) >> plane & 1;
        self.get(reg::SFCODE) >> (8 * second) >> (code >> 1 & 7) & 1 != 0
    }
}

/// A candidate for the two visible images. The screen number is the bit
/// index in CLOFEN, including 5 for BACK and 6 for sprites.
#[derive(Clone, Copy)]
struct Image {
    priority: u8,
    screen: u8,
    colour: Colour,
    ratio: u8,
    calculate: bool,
}

#[derive(Clone, Copy)]
struct Pair {
    top: Image,
    second: Image,
}

impl Pair {
    /// Insert front to back in tie order. Zero never displaces BACK.
    fn insert(&mut self, image: Image) {
        if image.priority > self.top.priority {
            self.second = self.top;
            self.top = image;
        } else if image.priority > self.second.priority {
            self.second = image;
        }
    }

    fn shadowed(self, registers: &Registers, sprite: &SpriteDot) -> bool {
        let control = registers.get(reg::SDCTL);
        match sprite.kind {
            SpriteKind::Transparent => return false,
            SpriteKind::Colour => {
                return self.top.screen == 6
                    && sprite.shadow
                    && registers.get(reg::SPCTL) & 0x10 == 0;
            }
            SpriteKind::BitShadow if control & 0x100 == 0 => return false,
            SpriteKind::NormalShadow | SpriteKind::BitShadow => {}
        }
        let priority = registers.sprite_priority(sprite.priority_register);
        priority != 0 && priority >= self.top.priority && control >> self.top.screen & 1 != 0
    }

    fn result(self, registers: &Registers, sprite: &SpriteDot) -> Colour {
        let control = registers.get(reg::CCCTL);
        let ratio = u16::from(if control & 0x200 == 0 {
            self.top.ratio
        } else {
            self.second.ratio
        });
        let mask = 1 << self.top.screen;
        let offset = if registers.get(reg::CLOFSL) & mask == 0 {
            reg::COAR
        } else {
            reg::COBR
        };
        let shift = u8::from(self.shadowed(registers, sprite));
        let channel = |a: u8, b: u8, component| {
            let mixed = if !self.top.calculate {
                a
            } else if control & 0x100 != 0 {
                a.saturating_add(b)
            } else {
                let sum = u16::from(a) * (31 - ratio) + u16::from(b) * (ratio + 1);
                (sum >> 5).to_le_bytes()[0]
            };
            if registers.get(reg::CLOFEN) & mask == 0 {
                return mixed >> shift;
            }
            let raw = registers.get(offset + component);
            let delta = i16::from_ne_bytes((raw << 7).to_ne_bytes()) >> 7;
            (i16::from(mixed) + delta).clamp(0, 255).to_le_bytes()[0] >> shift
        };
        let a = self.top.colour;
        let b = self.second.colour;
        Colour {
            red: channel(a.red, b.red, 0),
            green: channel(a.green, b.green, 2),
            blue: channel(a.blue, b.blue, 4),
            flag: a.flag,
        }
    }
}

impl Registers {
    /// Ordinary two-image calculation, without windows,
    /// extended calculation, gradation or high-resolution restrictions.
    #[must_use]
    pub fn colour_supported(&self) -> bool {
        if !self.colour_calculation_enabled() {
            return true;
        }
        let control = self.get(reg::CCCTL);
        let windows = self.get(reg::WCTLD) & 0x2A00;
        if control & 0x8400 != 0
            || windows != 0
            || self.high_resolution()
            || self.exclusive_monitor()
        {
            return false;
        }
        // Special mode 2 requires a palette colour code (quirk 23).
        let active = control & self.get(reg::BGON);
        !(0..=4).any(|plane| {
            active >> plane & 1 != 0
                && self.get(reg::SFCCMD) >> (2 * plane) & 3 == 2
                && self.direct(plane)
        })
    }

    fn ratio(&self, base: u32, number: u8) -> u8 {
        let pair = self.get(base + u32::from(number & 6));
        (pair >> (8 * (number & 1)) & 31).to_le_bytes()[0]
    }

    fn scroll_image(&self, plane: u8, dot: PlaneDot) -> Image {
        let calculate = self.get(reg::CCCTL) >> plane & 1 != 0
            && match self.get(reg::SFCCMD) >> (2 * plane) & 3 {
                0 => true,
                1 => dot.special_colour,
                2 => {
                    dot.special_colour && !self.direct(plane) && self.special_code(plane, dot.code)
                }
                _ => self.direct(plane) || dot.colour.flag,
            };
        Image {
            priority: self.plane_priority(plane, &dot),
            screen: plane,
            colour: dot.colour,
            ratio: self.ratio(reg::CCRNA, plane),
            calculate,
        }
    }

    fn sprite_image(&self, dot: &SpriteDot) -> Image {
        let control = self.get(reg::SPCTL);
        let priority = self.sprite_priority(dot.priority_register);
        let threshold = (control >> 8 & 7).to_le_bytes()[0];
        let calculate = self.get(reg::CCCTL) & 0x40 != 0
            && match control >> 12 & 3 {
                0 => priority <= threshold,
                1 => priority == threshold,
                2 => priority >= threshold,
                _ => dot.direct || dot.colour.flag,
            };
        Image {
            priority,
            screen: 6,
            colour: dot.colour,
            ratio: self.ratio(reg::CCRSA, dot.ratio_register),
            calculate,
        }
    }
}

impl Vdp2 {
    /// Resolve priority, colour calculation, offset and shadow
    /// over `back`. `sprites` and `bytes` are as for [`Vdp2::draw_sprites`].
    /// Returns the number of dots drawn.
    pub fn draw_line(
        &self,
        sprites: &[u16],
        bytes: bool,
        back: Colour,
        line: &mut [Colour; LINE_WIDTH],
    ) -> usize {
        let registers = &self.state.registers;
        let width = registers.width() as usize;
        let base = Image {
            priority: 0,
            screen: 5,
            colour: back,
            ratio: registers.ratio(reg::CCRLB, 1),
            calculate: false,
        };
        let mut pairs = [Pair {
            top: base,
            second: base,
        }; LINE_WIDTH];
        let mut sprite_line = [SpriteDot::default(); LINE_WIDTH];
        self.draw_sprites(sprites, bytes, &mut sprite_line[..width]);
        for (pair, sprite) in pairs.iter_mut().zip(&sprite_line[..width]) {
            if sprite.kind == SpriteKind::Colour {
                pair.insert(registers.sprite_image(sprite));
            }
        }
        let mut dots = [PlaneDot::default(); LINE_WIDTH];
        for plane in [4, 0, 1, 2, 3] {
            if plane == 4 {
                if !registers.enabled(Layer::Rbg0) {
                    continue;
                }
                self.draw_rotation(&mut dots[..width]);
            } else {
                if !registers.plane_displayed(plane) {
                    continue;
                }
                self.draw_plane(plane, &mut dots[..width]);
            }
            for (pair, dot) in pairs.iter_mut().zip(&dots[..width]) {
                if dot.opaque {
                    pair.insert(registers.scroll_image(plane, *dot));
                }
            }
        }
        let insert = registers.get(reg::LNCLEN) & 0x3F;
        if insert != 0 {
            let colour = self.line_colour();
            let ratio = registers.ratio(reg::CCRLB, 0);
            for pair in &mut pairs[..width] {
                // LNCLEN has no BACK field. Its sprite bit is one lower.
                let bit = match pair.top.screen {
                    5 => continue,
                    6 => 5,
                    plane => plane,
                };
                if insert >> bit & 1 != 0 {
                    pair.second.colour = colour;
                    pair.second.ratio = ratio;
                }
            }
        }
        for ((colour, pair), sprite) in line[..width].iter_mut().zip(&pairs).zip(&sprite_line) {
            *colour = pair.result(registers, sprite);
        }
        width
    }
}
