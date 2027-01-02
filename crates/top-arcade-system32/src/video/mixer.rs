// SPDX-License-Identifier: MPL-2.0
//! System 32 colour RAM and layer mixer.
//!
//! ## Overview and register map
//! 600000 holds RGB555 and 608000 presents the same bits rearranged.
//! At 610000 the 16 group controls precede six plane words (20), backdrop
//! (2C), blend words (30), fade selection (3E), offsets (40,46), group
//! mode (4C) and shared colour control (4E) \[1]\[2].
//!
//! ## Behaviour and quirks
//! 1. Paired palette writes merge each addressed byte in its own view.
//! 2. A tied sprite normally wins. Pen priority can yield to bit 3.
//! 3. Forward blending compares group. Reverse compares priority and
//!    excludes the unconditional mode. Fade precedes alpha and shadow.
//!
//! ## Known unknowns
//! - U-5732 covers grayscale, highlight, ties and rounding.
//!
//! ## References
//! Single-source, docs/research/system32/README.md:413-474.
//! - \[1] MAME ec9abd86c6c9029f67e9cf4908ef5426b78d3eab,
//!   src/mame/sega/segas32.cpp:1027-1135.
//! - \[2] MAME 163c0f30944484b8689670514e2d4e06ffbf1f40,
//!   src/mame/sega/segas32_v.cpp:1790-1828,1838-1984,2038-2195.

use super::{Video, signed, word};

fn alternate(rgb: u16) -> u16 {
    let mut value = rgb & 0x8000;
    for i in 0..3 {
        let c = (rgb >> (i * 5)) & 31;
        value |= (c >> 1) << (i * 4) | (c & 1) << (12 + i);
    }
    value
}

fn native(value: u16) -> u16 {
    let mut rgb = value & 0x8000;
    for i in 0..3 {
        let c = ((value >> (i * 4)) & 15) << 1 | (value >> (12 + i) & 1);
        rgb |= c << (i * 5);
    }
    rgb
}

const SPRITE: usize = 6;
pub(super) const BACK: usize = 7;
/// Stands for no lower pixel. Its priority is zero.
pub(super) const EMPTY: usize = 8;

#[derive(Clone, Copy)]
pub(super) struct Pixel {
    plane: usize,
    index: u16,
    priority: u16,
    lookup: u16,
    blend: u16,
    group: u16,
    reverse: bool,
}

/// How a plane turns an index into colour: palette window and fade.
#[derive(Clone, Copy)]
struct Tint {
    base: u16,
    shift: u16,
    add: [i32; 3],
}

/// Fields of an object pixel under the current group mode.
struct Groups {
    shift: u16,
    select: u16,
    mask: u16,
    /// Bit 15 clear marks a shadow.
    marked: bool,
    reverse: u8,
    lookup: [u16; 16],
}

/// Everything the mixer reads from its registers, decoded once.
pub(super) struct Mixer<'a> {
    palette: &'a [u8],
    control: u16,
    planes: [Pixel; 9],
    tints: [Tint; 9],
    groups: Groups,
}

impl Pixel {
    fn accepts(self, value: u16, reverse: bool) -> bool {
        let limit = self.blend & 15;
        match (self.blend >> 4) & 3 {
            0 => value == limit,
            1 => value <= limit,
            2 => value >= limit,
            _ => !reverse,
        }
    }

    fn blends(self, lower: Self) -> bool {
        if self.plane == SPRITE {
            self.reverse && lower.blend & 0x1000 != 0 && lower.accepts(self.priority, true)
        } else {
            self.blend & (64 << lower.plane) != 0
                && (lower.plane != SPRITE || self.accepts(lower.group, false))
        }
    }
}

impl Video {
    pub(crate) fn colour(&self, addr: usize) -> u8 {
        let rgb = word(self.palette.bytes(), addr & 0x7ffe);
        let value = if addr & 0x8000 == 0 {
            rgb
        } else {
            alternate(rgb)
        };
        value.to_le_bytes()[addr & 1]
    }

    pub(crate) fn write_colour(&mut self, addr: usize, value: u8) {
        let paired = self.control.mix(0x4e) & 0x880 != 0;
        for offset in [addr, addr ^ 0x4000] {
            let at = offset & 0x7ffe;
            let mut rgb = word(self.palette.bytes(), at);
            if offset & 0x8000 != 0 {
                rgb = alternate(rgb);
            }
            let mut bytes = rgb.to_le_bytes();
            bytes[offset & 1] = value;
            let encoded = u16::from_le_bytes(bytes);
            let result = if offset & 0x8000 == 0 {
                encoded
            } else {
                native(encoded)
            };
            assert!(self.palette.write(at, &result.to_le_bytes()));
            if !paired {
                break;
            }
        }
    }

    fn groups(&self) -> Groups {
        let mode = self.control.mix(0x4c);
        let high = match mode & 15 {
            0..=3 => 15,
            4..=11 => 14,
            _ => 13,
        };
        let shift = high - (mode & 3);
        let lookup = core::array::from_fn(|group| {
            let lookup = self.control.mix(group * 2);
            if mode & 3 == 3 {
                (lookup & !0xf0) | (mode & 0xf0)
            } else {
                lookup
            }
        });
        Groups {
            shift,
            select: (2 << (mode & 3)) - 1,
            mask: ((1_u16 << shift) - 1).min(0x3fff),
            marked: mode & 4 != 0,
            reverse: if high == 13 { 0xc0 } else { 0x80 },
            lookup,
        }
    }

    /// Objects have no fixed lookup, so their entry only holds the fade.
    fn tint(&self, pixel: Pixel) -> Tint {
        let mode = self.control.mix(0x3e);
        let bit = if pixel.plane == BACK { 8 } else { pixel.plane };
        let select = (mode >> 14 & 2) | (mode >> bit & 1);
        let flag = match pixel.plane {
            SPRITE => self.control.mix(0x4c) & 0x8000 != 0,
            BACK => mode & 0x4000 != 0,
            _ => pixel.blend & 0x4000 != 0,
        };
        let add = core::array::from_fn(|i| {
            if select == 1 || (select == 2 && !flag) {
                0
            } else {
                let base = if flag { 0x40 } else { 0x46 };
                signed(self.control.mix(base + i * 2), 6)
            }
        });
        Tint {
            add,
            ..Tint::window(pixel.lookup)
        }
    }

    pub(super) fn mixer(&self) -> Mixer<'_> {
        let planes = core::array::from_fn(|plane| {
            let back = plane >= BACK;
            let lookup = match plane {
                BACK | EMPTY => self.control.mix(0x2c),
                SPRITE => 0,
                _ => self.control.mix(0x20 + plane * 2),
            };
            Pixel {
                plane: plane.min(BACK),
                index: 0,
                priority: if back {
                    u16::from(plane == BACK)
                } else {
                    lookup & 15
                },
                lookup,
                blend: if plane < SPRITE {
                    self.control.mix(0x30 + plane * 2)
                } else {
                    0
                },
                group: 0,
                reverse: false,
            }
        });
        Mixer {
            palette: self.palette.bytes(),
            control: self.control.mix(0x4e),
            planes,
            tints: planes.map(|plane| self.tint(plane)),
            groups: self.groups(),
        }
    }

    pub(super) fn compose(
        &self,
        planes: [Option<u16>; 6],
        backdrop: u16,
        object: (u16, u8),
    ) -> [u8; 3] {
        let mixer = self.mixer();
        let mut top = mixer.pixel(BACK, backdrop);
        let mut next = mixer.pixel(EMPTY, backdrop);
        for (plane, index) in planes.into_iter().enumerate().rev() {
            let Some(index) = index else { continue };
            let pixel = mixer.pixel(plane, index);
            if pixel.priority == 0 || pixel.priority < next.priority {
                continue;
            }
            next = pixel;
            if pixel.priority >= top.priority {
                core::mem::swap(&mut top, &mut next);
            }
        }
        mixer.mix(top, next, object)
    }
}

impl Tint {
    const fn window(lookup: u16) -> Self {
        Self {
            base: (lookup & 0xf0) << 6,
            shift: lookup >> 8 & 3,
            add: [0; 3],
        }
    }

    /// Components of a colour with the fade, before the output limits.
    #[inline]
    fn rgb(&self, palette: &[u8], index: u16) -> [i32; 3] {
        let pen = index & 15;
        let colour = (index >> self.shift) & !15;
        let address = (self.base + (colour | pen)) & 0x3fff;
        let rgb = word(palette, usize::from(address) * 2);
        [
            i32::from(rgb & 31) + self.add[0],
            i32::from(rgb >> 5 & 31) + self.add[1],
            i32::from(rgb >> 10 & 31) + self.add[2],
        ]
    }
}

impl Groups {
    /// Whether an object pixel only darkens what is under it.
    #[inline]
    const fn shade(&self, raw: u16) -> bool {
        raw & self.mask >= self.mask - 1 || (self.marked && raw & 0x8000 == 0)
    }

    #[inline]
    fn pixel(&self, raw: u16, flags: u8) -> Option<(Pixel, bool)> {
        if raw & 0x7fff == 0x7fff {
            return None;
        }
        let group = (raw >> self.shift) & self.select;
        let index = raw & self.mask;
        let lookup = self.lookup[usize::from(group & 15)];
        Some((
            Pixel {
                plane: SPRITE,
                index,
                priority: lookup & 15,
                lookup,
                blend: 0,
                group,
                reverse: flags & self.reverse == 0,
            },
            self.shade(raw),
        ))
    }
}

impl Mixer<'_> {
    /// Planes that can show, from the lowest to the highest. An equal
    /// priority goes to the lower plane number, as in [`Video::compose`].
    pub fn order(&self) -> impl Iterator<Item = usize> {
        let priority = |plane: usize| self.planes[plane].priority;
        let mut order = [5, 4, 3, 2, 1, 0];
        order.sort_by_key(|&plane| priority(plane));
        order.into_iter().filter(move |&plane| priority(plane) != 0)
    }

    #[inline]
    pub fn pixel(&self, plane: usize, index: u16) -> Pixel {
        Pixel {
            index,
            ..self.planes[plane]
        }
    }

    /// Whether an object pixel covers the best plane.
    fn covers(&self, sprite: Pixel, top: Pixel) -> bool {
        let wins_tie = self.control & 0x1000 == 0 || top.index & 8 == 0;
        sprite.priority > top.priority || (sprite.priority == top.priority && wins_tie)
    }

    #[inline]
    fn rgb(&self, pixel: Pixel) -> [i32; 3] {
        let Tint {
            mut base,
            mut shift,
            add,
        } = self.tints[pixel.plane];
        if pixel.plane == SPRITE {
            Tint { base, shift, .. } = Tint::window(pixel.lookup);
        }
        Tint { base, shift, add }.rgb(self.palette, pixel.index)
    }

    /// Insert the object pixel among the two best planes, then blend, fade
    /// and shade.
    pub fn mix(&self, mut top: Pixel, mut next: Pixel, object: (u16, u8)) -> [u8; 3] {
        let mut shadow = false;
        if let Some((sprite, shade)) = self.groups.pixel(object.0, object.1) {
            if self.covers(sprite, top) {
                shadow = shade;
                if !shade {
                    next = top;
                    top = sprite;
                }
            } else if !shade && sprite.priority >= next.priority && sprite.priority != 0 {
                next = sprite;
            }
        }
        let mut rgb = self.rgb(top);
        if self.control & 0x800 != 0 && next.priority != 0 && top.blends(next) {
            let below = self.rgb(next);
            let weight = i32::from(self.control >> 8 & 7) + 1;
            for (c, lower) in rgb.iter_mut().zip(below) {
                *c = (*c * (8 - weight) + lower * weight) >> 3;
            }
        }
        drive(rgb, shadow)
    }
}

/// Output levels of a colour.
#[inline]
fn drive(rgb: [i32; 3], shadow: bool) -> [u8; 3] {
    rgb.map(|c| u8::try_from((c >> u32::from(shadow)).clamp(0, 31) << 3).unwrap_or_default())
}

/// What a dot of one plane, or of one object group, needs for its colour.
#[derive(Clone, Copy)]
struct Ink {
    tint: Tint,
    /// The priority in steps of 16, which leaves room for a tie.
    rank: u16,
    /// Planes that it blends with when they are under it, one bit for each.
    below: u16,
    /// The same for the object groups.
    groups: u16,
}

/// The mixer with everything that is fixed for a whole span worked out.
///
/// Which pixels blend depends only on the two planes, or on the plane and
/// the object group. So [`Pixel::blends`] answers once for each pair.
pub(super) struct Paint<'a> {
    palette: &'a [u8],
    groups: &'a Groups,
    planes: [Ink; 9],
    /// One for each object group.
    objects: [Ink; 16],
    /// Share of the lower pixel in a blend, in eighths.
    weight: i32,
    /// Pen bit that lets a plane win a tie with an object pixel.
    tie: u16,
}

impl<'a> Paint<'a> {
    pub fn new(mixer: &'a Mixer<'a>) -> Self {
        let mut live = 0;
        if mixer.control & 0x800 != 0 {
            for (plane, pixel) in mixer.planes.iter().enumerate() {
                live |= u16::from(pixel.priority != 0) << plane;
            }
        }
        let mut planes: [Ink; 9] = core::array::from_fn(|plane| Ink {
            tint: mixer.tints[plane],
            rank: mixer.planes[plane].priority * 16,
            below: mixer.planes[plane].blend >> 6 & live,
            groups: 0,
        });
        let mut objects = mixer.groups.lookup.map(|lookup| Ink {
            tint: Tint {
                add: mixer.tints[SPRITE].add,
                ..Tint::window(lookup)
            },
            rank: (lookup & 15) * 16,
            below: 0,
            groups: 0,
        });
        for (plane, pixel) in mixer.planes.iter().enumerate() {
            if live >> plane & 1 == 0 || pixel.blend & (64 << SPRITE) == 0 {
                continue;
            }
            for (group, object) in (0..).zip(&mut objects) {
                let sprite = Pixel {
                    plane: SPRITE,
                    priority: object.rank / 16,
                    group,
                    reverse: true,
                    ..*pixel
                };
                object.below |= u16::from(sprite.blends(*pixel)) << plane;
                planes[plane].groups |= u16::from(pixel.blends(sprite)) << group;
            }
        }
        Self {
            palette: mixer.palette,
            groups: &mixer.groups,
            planes,
            objects,
            weight: i32::from(mixer.control >> 8 & 7) + 1,
            tie: if mixer.control & 0x1000 == 0 { 0 } else { 8 },
        }
    }

    /// Colour of a dot from its two best planes and its object pixel.
    #[inline]
    pub fn dot(&self, top: (usize, u16), next: (usize, u16), object: (u16, u8)) -> [u8; 3] {
        let (plane, raw) = (top.0, object.0);
        let mut blends = self.planes[plane].below >> next.0 & 1 != 0;
        let mut top = (&self.planes[plane], top.1);
        let mut next = (&self.planes[next.0], next.1);
        let mut shadow = false;
        if raw & 0x7fff != 0x7fff {
            let groups = self.groups;
            let group = usize::from(raw >> groups.shift & groups.select & 15);
            let sprite = (&self.objects[group], raw & groups.mask);
            let shade = groups.shade(raw);
            if sprite.0.rank >= top.0.rank + (top.1 & self.tie) {
                if shade {
                    shadow = true;
                } else {
                    blends = object.1 & groups.reverse == 0 && sprite.0.below >> plane & 1 != 0;
                    (top, next) = (sprite, top);
                }
            } else if !shade && sprite.0.rank != 0 && sprite.0.rank >= next.0.rank {
                blends = top.0.groups >> group & 1 != 0;
                next = sprite;
            }
        }
        let mut rgb = top.0.tint.rgb(self.palette, top.1);
        if blends {
            let below = next.0.tint.rgb(self.palette, next.1);
            for (c, lower) in rgb.iter_mut().zip(below) {
                *c = (*c * (8 - self.weight) + lower * self.weight) >> 3;
            }
        }
        drive(rgb, shadow)
    }
}
