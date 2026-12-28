// SPDX-License-Identifier: MPL-2.0
//! Which layer shows at each dot. The rules and their sources are in the
//! crate header, quirks 18 to 22. Colour calculation, shadow and the back
//! screen table are later tickets of the plan.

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

impl Vdp2 {
    /// Draw the current line without colour calculation: the front layer at
    /// each dot of the picture, over `back`. `sprites` and `bytes` are as for
    /// [`Vdp2::draw_sprites`]. Returns the number of dots drawn.
    pub fn draw_line(
        &self,
        sprites: &[u16],
        bytes: bool,
        back: Colour,
        line: &mut [Colour; LINE_WIDTH],
    ) -> usize {
        let registers = &self.state.registers;
        let width = registers.width() as usize;
        // The priority number and the colour of each plane at each dot.
        let mut planes = [[(0, Colour::default()); LINE_WIDTH]; 4];
        let mut dots = [PlaneDot::default(); LINE_WIDTH];
        for (plane, shown) in (0..).zip(&mut planes) {
            self.draw_plane(plane, &mut dots[..width]);
            for (shown, dot) in shown[..width].iter_mut().zip(&dots) {
                *shown = (registers.plane_priority(plane, dot), dot.colour);
            }
        }
        self.draw_rotation(&mut dots[..width]);
        let mut sprite_line = [SpriteDot::default(); LINE_WIDTH];
        self.draw_sprites(sprites, bytes, &mut sprite_line[..width]);
        for (x, colour) in line[..width].iter_mut().enumerate() {
            let sprite = &sprite_line[x];
            let priority = if sprite.kind == SpriteKind::Colour {
                registers.sprite_priority(sprite.priority_register)
            } else {
                0
            };
            *colour = match front(&[
                (Layer::Sprite, priority),
                (Layer::Rbg0, registers.plane_priority(4, &dots[x])),
                (Layer::Nbg0, planes[0][x].0),
                (Layer::Nbg1, planes[1][x].0),
                (Layer::Nbg2, planes[2][x].0),
                (Layer::Nbg3, planes[3][x].0),
            ]) {
                Layer::Sprite => sprite.colour,
                Layer::Nbg0 => planes[0][x].1,
                Layer::Nbg1 => planes[1][x].1,
                Layer::Nbg2 => planes[2][x].1,
                Layer::Nbg3 => planes[3][x].1,
                Layer::Rbg0 => dots[x].colour,
                Layer::Rbg1 | Layer::Back => back,
            };
        }
        width
    }
}
