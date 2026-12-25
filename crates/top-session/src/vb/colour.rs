// SPDX-License-Identifier: MPL-2.0
//! Colours for the light of the two eyes.
//!
//! # Overview
//!
//! The console makes red light only. A player can look at it in other colours:
//! a row of colours by brightness, a colour for each of the four levels, or
//! colours by what drew each dot. The research note is
//! `docs/research/vb/colour.md`.
//!
//! # Behaviour
//!
//! 1. Nothing here is machine state or part of a digest. The machine hands
//!    over the levels and the light of each eye, and with automatic colours
//!    on also the origin of each dot ([`top_core::vb::Tap`]).
//! 2. **Fades.** The light of level 3 in a column, against the brightest that
//!    level 3 has been since power-on, dims the colours towards the
//!    background. So hues hold while a game fades. A level without light shows
//!    the background.
//! 3. **Automatic colours.** Backgrounds take a ramp by depth: the worlds
//!    used since power-on are spread from the farthest ramp to the nearest.
//!    Objects take a ramp by palette. A world that has lately stayed within
//!    [`FIGURE`] dots each way is a figure and takes its ramp as an object
//!    does.
//! 4. An origin counts only if its level is the one on the display: the
//!    processor can draw over the picture, and a loaded state brings another
//!    one. A dot of the left eye without an origin takes a ramp by its
//!    disparity ([`super::depth`]), and a neutral one if it has none.
//! 5. A frame that the debugger could stop in, and one that was drawn before
//!    the option was on, has no origins. It is shown in the picture colour.
//! 6. **Packs.** A pack ([`super::repaint`]) goes before the palette or the
//!    automatic colours, which colour the rest. Its colours are meant for the light it
//!    names, and behaviour 2 dims them against that.
//! 7. **Both eyes alike.** A dot of the right eye that has no origin, or that
//!    comes from a world or an object of the right eye alone and has no colour
//!    in the pack, takes the colour of the dot of the left eye that shows the
//!    same thing.

use alloc::{boxed::Box, vec, vec::Vec};
use core::array;

use top_core::vb::{
    Eye, Tap,
    debug::vip::{
        BLOCK_ROWS, DRAW_BLOCKS, OBJECTS, Vip,
        origin::{Origin, OriginBlock, Placed},
    },
};

use super::{HEIGHT, WIDTH, colour_pack::ColourPack, depth::Depth, repaint::Repaint};
use crate::video::stereo::light::Shades;

const DOTS: usize = WIDTH as usize;
const ROWS: usize = HEIGHT as usize;
const WORLDS: usize = 32;

/// The largest size of a figure (behaviour 3).
const FIGURE: u16 = 128;

/// Colours of levels 1 to 3, as XRGB8888.
type Ramp = [u32; 3];

/// Backgrounds, from the farthest to the nearest.
const DEPTHS: [Ramp; 4] = [
    [0x1c_2450, 0x54_64ac, 0xc4_d0f2], // dusk blue
    [0x40_2858, 0x94_60a4, 0xe8_ccec], // mauve
    [0x66_301e, 0xc6_7642, 0xf8_d8a4], // clay
    [0x42_4c1e, 0x9e_ae4a, 0xf0_f4b8], // moss
];
/// Objects, by palette.
const FIGURES: [Ramp; 4] = [
    [0x8c_1e28, 0xf0_6438, 0xff_ea9a], // red to yellow
    [0x16_3e90, 0x42_94f0, 0xcc_ecff], // blue
    [0x16_6440, 0x4a_c874, 0xd8_fac0], // green
    [0x70_227a, 0xd8_62c8, 0xff_d8f6], // violet
];
/// The disparity of the first and the last of [`DEPTHS`].
const RANGE: i32 = 16;
/// Dots without an origin and without a disparity.
const NEUTRAL: Ramp = [0x46_4c60, 0x90_98ac, 0xe6_eaf2];
const NIGHT: u32 = 0x06_070e;

/// How a level becomes a colour.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) enum Scheme {
    /// By brightness, from no light to full light.
    Gradient([u32; 5]),
    /// A colour for each level.
    Levels([u32; 4]),
}

impl Scheme {
    const fn background(&self) -> u32 {
        match self {
            Self::Gradient(stops) => stops[0],
            Self::Levels(colours) => colours[0],
        }
    }
}

/// `from` moved towards `to` by `part` of 256.
fn mix(from: u32, to: u32, part: u32) -> u32 {
    let part = part.min(256);
    [16, 8, 0].iter().fold(0, |colour, shift| {
        let [from, to] = [from, to].map(|colour| (colour >> shift) & 0xff);
        colour | (from * (256 - part) + to * part + 128) >> 8 << shift
    })
}

/// The colour at `level` of 255 on a row of five.
fn along(stops: &[u32; 5], level: u8) -> u32 {
    let at = u32::from(level) * 4 * 256 / 255;
    let first = (at / 256).min(3);
    let index = first as usize;
    mix(stops[index], stops[index + 1], at - first * 256)
}

/// The levels and the light of one eye of the last frame.
struct Lit {
    /// The run handed over this eye for the frame that is kept.
    ready: bool,
    pair: usize,
    levels: Vec<u8>,
    /// For each column, the light of each level.
    light: Vec<[u16; 4]>,
}

/// What drew a frame-buffer pair.
struct Drawn {
    /// Every block since the pass started is here.
    whole: bool,
    eyes: [Vec<Origin>; 2],
    /// Worlds and objects that only the right eye sees.
    right_worlds: u32,
    right_objects: Vec<bool>,
}

/// How large the picture of a world has lately been.
#[derive(Clone, Copy, Default)]
struct Extent(u16);

pub(super) struct Colours {
    lit: [Lit; 2],
    drawn: [Drawn; 2],
    /// The brightest light of level 3 since power-on (behaviour 2).
    full: u16,
    /// Worlds that have drawn a background since power-on, a bit each.
    seen: u32,
    extents: [Extent; WORLDS],
    pack: Option<Box<Repaint>>,
    depth: Depth,
}

/// The ramp at `at`, in 256ths of the way from one of [`DEPTHS`] to the next.
fn depth_ramp(at: usize) -> Ramp {
    let first = (at / 256).min(DEPTHS.len() - 2);
    let part = u32::try_from(at - first * 256).unwrap_or(256);
    array::from_fn(|level| mix(DEPTHS[first][level], DEPTHS[first + 1][level], part))
}

/// The ramp for a disparity: the near side is below zero.
fn disparity_ramp(disparity: i32) -> Ramp {
    let near = usize::try_from(RANGE - disparity.clamp(-RANGE, RANGE)).unwrap_or(0);
    depth_ramp(near * (DEPTHS.len() - 1) * 256 / 32)
}

impl Colours {
    pub(super) fn new() -> Self {
        Self {
            lit: array::from_fn(|_| Lit {
                ready: false,
                pair: 0,
                levels: vec![0; DOTS * ROWS],
                light: vec![[0; 4]; DOTS],
            }),
            drawn: array::from_fn(|_| Drawn {
                whole: false,
                eyes: array::from_fn(|_| vec![Origin::default(); DOTS * ROWS]),
                right_worlds: 0,
                right_objects: vec![false; OBJECTS],
            }),
            full: 0,
            seen: 0,
            extents: [Extent::default(); WORLDS],
            pack: None,
            depth: Depth::new(),
        }
    }

    /// Use a pack from the next drawing pass on.
    pub(super) fn use_pack(&mut self, pack: Option<ColourPack>) {
        self.pack = pack.map(|pack| Box::new(Repaint::new(pack)));
        // The pack has not seen the characters of these.
        for drawn in &mut self.drawn {
            drawn.whole = false;
        }
    }

    pub(super) const fn has_pack(&self) -> bool {
        self.pack.is_some()
    }

    /// Forget what was learned about the game.
    pub(super) fn power_on(&mut self) {
        self.begin();
        self.full = 0;
        self.seen = 0;
        self.extents = [Extent::default(); WORLDS];
        for drawn in &mut self.drawn {
            drawn.whole = false;
        }
        if let Some(pack) = &mut self.pack {
            pack.power_on();
        }
        self.depth.forget();
    }

    /// Another frame starts.
    pub(super) fn begin(&mut self) {
        for lit in &mut self.lit {
            lit.ready = false;
        }
    }

    /// Whether both eyes of the kept frame are here.
    pub(super) fn ready(&self) -> bool {
        self.lit.iter().all(|lit| lit.ready)
    }

    /// Whether the origins of the kept frame are here too.
    pub(super) fn traced(&self) -> bool {
        self.lit
            .iter()
            .all(|lit| lit.ready && self.drawn[lit.pair].whole)
    }

    /// The origin of a dot on the display, if it still holds (behaviour 4).
    fn held(&self, right: usize, at: usize) -> Option<Origin> {
        let lit = &self.lit[right];
        let origin = self.drawn[lit.pair].eyes[right][at];
        (origin.level() == lit.levels[at]).then_some(origin)
    }

    /// The same, if an opaque pixel drew the dot.
    fn origin(&self, right: usize, at: usize) -> Option<(Origin, Placed)> {
        let origin = self.held(right, at)?;
        let placed = origin.placed()?;
        (origin.value() != 0).then_some((origin, placed))
    }

    /// Learn from a finished frame which worlds the game uses, how large they
    /// are, and what the pack looks for.
    pub(super) fn survey(&mut self) {
        if !self.traced() {
            return;
        }
        if let Some(mut pack) = self.pack.take() {
            let pairs = self.lit.each_ref().map(|lit| lit.pair);
            pack.mark(pairs, |right, at| self.origin(right, at));
            self.pack = Some(pack);
        }
        let mut bounds = [None::<[usize; 4]>; WORLDS];
        for right in 0..2 {
            for at in 0..DOTS * ROWS {
                let Some((origin, Placed::Map(_))) = self.origin(right, at) else {
                    continue;
                };
                let [x, y] = [at % DOTS, at / DOTS];
                let [left, top, end, bottom] =
                    bounds[usize::from(origin.world())].get_or_insert([x, y, x, y]);
                *left = x.min(*left);
                *top = y.min(*top);
                *end = x.max(*end);
                *bottom = y.max(*bottom);
            }
        }
        for (world, (extent, bounds)) in self.extents.iter_mut().zip(bounds).enumerate() {
            if let Some([left, top, end, bottom]) = bounds {
                self.seen |= 1 << world;
                let size = (end - left).max(bottom - top) + 1;
                let size = u16::try_from(size).unwrap_or(u16::MAX);
                // It shrinks slowly, so that a colour does not flicker.
                extent.0 = size.max(extent.0.saturating_sub(1));
            }
        }
        if (0..2).any(|right| (0..DOTS * ROWS).any(|at| self.alone(right, at))) {
            self.depth
                .update(self.lit.each_ref().map(|lit| &*lit.levels));
        }
    }

    /// Whether a dot has nothing that both eyes share (behaviour 7).
    fn alone(&self, right: usize, at: usize) -> bool {
        let drawn = &self.drawn[self.lit[right].pair];
        let Some(origin) = self.held(right, at) else {
            return self.lit[right].levels[at] != 0;
        };
        match origin.placed().filter(|_| origin.value() != 0) {
            None => false,
            Some(Placed::Map(_)) => drawn.right_worlds >> origin.world() & 1 != 0,
            Some(Placed::Object(object)) => drawn.right_objects[usize::from(object)],
        }
    }

    const fn figure(&self, world: usize) -> bool {
        self.extents[world].0 <= FIGURE
    }

    /// The ramp of each world by its depth (behaviour 3).
    fn depths(&self) -> [Ramp; WORLDS] {
        let scenery =
            (0..WORLDS).filter(|&world| self.seen >> world & 1 != 0 && !self.figure(world));
        let (near, far) = scenery.fold((WORLDS, 0), |(near, far), world| {
            (near.min(world), far.max(world))
        });
        array::from_fn(|world| {
            let steps = far.saturating_sub(near).max(1);
            // In 256ths of the way from one ramp to the next.
            let at = far.saturating_sub(world).min(steps) * (DEPTHS.len() - 1) * 256 / steps;
            let at = if far > near { at } else { 384 };
            depth_ramp(at)
        })
    }

    /// Colour one eye. With `automatic`, by origin where there is one, and
    /// first of all by the pack if there is one. The right one takes the
    /// `left` one, painted before it.
    pub(super) fn paint(
        &self,
        left: Option<&[u32]>,
        scheme: &Scheme,
        automatic: bool,
        shades: &Shades,
        pixels: &mut Vec<u32>,
    ) {
        let right = left.is_some();
        let eye = usize::from(right);
        let lit = &self.lit[eye];
        let levels = self.lit.each_ref().map(|lit| &*lit.levels);
        let depths = self.depths();
        let background = if automatic {
            NIGHT
        } else {
            scheme.background()
        };
        let pack = self.pack.as_deref().filter(|_| self.traced());
        let full = pack.map_or(self.full.into(), Repaint::reference);
        let full = u32::from(shades.of(full)).max(1);
        let mut painted = pack.map(|pack| pack.eye(right, lit.pair));
        let fades: Vec<u32> = lit
            .light
            .iter()
            .map(|light| u32::from(shades.of(light[3].into())) * 256 / full)
            .collect();
        pixels.clear();
        pixels.extend(lit.levels.iter().enumerate().map(|(at, &level)| {
            let column = at % DOTS;
            let light = lit.light[column][usize::from(level)];
            // Level 0 has no light of its own and hides nothing.
            if (level == 0 || light != 0)
                && let Some(eye_paint) = &mut painted
                && let Some(origin) = self.held(eye, at)
                && let Some(colour) = eye_paint.colour(at, origin, |at| self.held(eye, at))
            {
                return mix(background, colour, fades[column]);
            }
            let Some(drawn) = level.checked_sub(1).filter(|_| light != 0) else {
                return background;
            };
            let drawn = usize::from(drawn);
            if (automatic || pack.is_some())
                && let Some(left) = left
                && self.alone(eye, at)
                && let Some(same) = self.depth.left_of(at, levels)
            {
                return left[same];
            }
            let colour = if automatic {
                match self.origin(eye, at) {
                    Some((origin, Placed::Map(_))) if !self.figure(origin.world().into()) => {
                        depths[usize::from(origin.world())][drawn]
                    }
                    Some((origin, _)) => FIGURES[usize::from(origin.palette())][drawn],
                    None => match self.depth.at(at).filter(|_| !right && self.alone(eye, at)) {
                        Some(disparity) => disparity_ramp(disparity)[drawn],
                        None => NEUTRAL[drawn],
                    },
                }
            } else {
                match scheme {
                    Scheme::Levels(colours) => colours[drawn + 1],
                    Scheme::Gradient(stops) => return along(stops, shades.of(light.into())),
                }
            };
            mix(background, colour, fades[column])
        }));
    }

    fn eye(&mut self, eye: &Eye<'_>) {
        let lit = &mut self.lit[usize::from(eye.right)];
        lit.ready = true;
        lit.pair = usize::from(eye.pair & 1);
        for (x, column) in eye.columns().enumerate() {
            lit.light[x] = column.light;
            self.full = self.full.max(column.light[3]);
            for (y, row) in (0..).zip(lit.levels.chunks_exact_mut(DOTS)) {
                row[x] = column.level(y);
            }
        }
    }
}

/// Takes the levels of a run and no origins.
pub(super) struct Levels<'a>(pub &'a mut Colours);

impl Tap for Levels<'_> {
    const ORIGINS: bool = false;

    fn pass(&mut self, _: u8, _: &Vip) {}
    fn origins(&mut self, _: u8, _: bool, _: u8, _: &OriginBlock) {}

    fn eye(&mut self, eye: &Eye<'_>) {
        // This run draws pictures that nothing here knows about.
        for drawn in &mut self.0.drawn {
            drawn.whole = false;
        }
        self.0.eye(eye);
    }
}

/// Takes the levels and the origins of a run.
pub(super) struct Origins<'a>(pub &'a mut Colours);

impl Tap for Origins<'_> {
    const ORIGINS: bool = true;

    fn pass(&mut self, pair: u8, vip: &Vip) {
        let pair = usize::from(pair & 1);
        let drawn = &mut self.0.drawn[pair];
        drawn.whole = true;
        drawn.right_worlds = (0..32).fold(0, |only, index| {
            let world = vip.world(index);
            only | u32::from(world.right() && !world.left()) << index
        });
        for (index, only) in (0..).zip(&mut drawn.right_objects) {
            let object = vip.object(index);
            *only = object.right() && !object.left();
        }
        if let Some(pack) = &mut self.0.pack {
            pack.pass(pair, vip);
        }
    }

    fn origins(&mut self, pair: u8, right: bool, block: u8, rows: &OriginBlock) {
        debug_assert!(block < DRAW_BLOCKS);
        let start = usize::from(block) * BLOCK_ROWS * DOTS;
        let dots = rows.as_flattened();
        let eye = &mut self.0.drawn[usize::from(pair & 1)].eyes[usize::from(right)];
        eye[start..start + dots.len()].copy_from_slice(dots);
    }

    fn eye(&mut self, eye: &Eye<'_>) {
        self.0.eye(eye);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::video::stereo::light::VB_LIGHT;
    use top_core::vb::debug::vip::Cell;

    const BACK: u16 = 0x0001;
    const BLUE: [u32; 4] = [0x10, 0x20_0000, 0x40_0000, 0x80_0000];

    /// Both eyes show pair 0, whose light is `light` in every column.
    fn picture(light: [u16; 4]) -> Colours {
        let mut colours = Colours::new();
        for lit in &mut colours.lit {
            lit.ready = true;
            lit.light.fill(light);
        }
        colours.full = 128;
        colours.drawn[0].whole = true;
        colours
    }

    /// World `world` or an object of it draws `size` rows and columns of
    /// `level` from `at`.
    fn draw(
        colours: &mut Colours,
        at: usize,
        size: usize,
        cell: u16,
        level: u8,
        world: u8,
        placed: Placed,
    ) {
        for right in 0..2 {
            for y in 0..size {
                let row = at + y * DOTS;
                let origin = Origin::new(Cell(cell), 0, level, level, world, placed);
                colours.drawn[0].eyes[right][row..row + size].fill(origin);
                colours.lit[right].levels[row..row + size].fill(level);
            }
        }
    }

    fn painted(colours: &Colours, scheme: &Scheme, automatic: bool) -> Vec<u32> {
        let mut pixels = Vec::new();
        colours.paint(None, scheme, automatic, &VB_LIGHT.shades(), &mut pixels);
        pixels
    }

    #[test]
    fn a_colour_for_each_level_holds_its_hue_in_a_fade() {
        let mut colours = picture([0, 32, 64, 128]);
        draw(&mut colours, 0, 1, BACK, 1, 31, Placed::Map(0));
        draw(&mut colours, 1, 1, BACK, 3, 31, Placed::Map(0));
        let scheme = Scheme::Levels(BLUE);
        assert_eq!(
            painted(&colours, &scheme, false)[..3],
            [BLUE[1], BLUE[3], BLUE[0]]
        );
        // The game halves the light: 188 of 255 on the display.
        for lit in &mut colours.lit {
            lit.light.fill([0, 16, 32, 64]);
        }
        let half = painted(&colours, &scheme, false);
        assert_eq!(half[0] >> 16, 0x18);
        assert_eq!(half[1] >> 16, 0x5e);
        // It switches level 1 off.
        for lit in &mut colours.lit {
            lit.light.fill([0, 0, 64, 128]);
        }
        assert_eq!(painted(&colours, &scheme, false)[0], BLUE[0]);
    }

    #[test]
    fn a_gradient_goes_by_brightness() {
        let stops = [0, 0x40, 0x80, 0xc0, 0xff];
        assert_eq!(along(&stops, 0), 0);
        assert_eq!(along(&stops, 255), 0xff);
        assert!((0..255).all(|level| along(&stops, level) <= along(&stops, level + 1)));
        let mut colours = picture([0, 0, 0, 64]);
        draw(&mut colours, 0, 1, BACK, 3, 31, Placed::Map(0));
        let pixels = painted(&colours, &Scheme::Gradient(stops), false);
        assert_eq!(pixels[..2], [along(&stops, 188), 0]);
    }

    #[test]
    fn automatic_colours_go_by_depth_and_palette() {
        let mut colours = picture([0, 32, 64, 128]);
        draw(&mut colours, 0, 200, BACK, 1, 31, Placed::Map(0));
        draw(&mut colours, 0, 150, BACK, 2, 20, Placed::Map(9));
        draw(&mut colours, 0, 4, 0x4000, 3, 10, Placed::Object(3));
        draw(&mut colours, 8, 4, 0x8000, 3, 9, Placed::Map(3));
        colours.survey();
        let scheme = Scheme::Levels(BLUE);
        let pixels = painted(&colours, &scheme, true);
        assert_eq!(pixels[199 * DOTS], DEPTHS[0][0]);
        assert_eq!(pixels[149 * DOTS], DEPTHS[3][1]);
        assert_eq!(pixels[0], FIGURES[1][2]);
        assert_eq!(pixels[8], FIGURES[2][2], "a small world is a figure");
        assert_eq!(pixels[DOTS - 1], NIGHT);
        // The processor draws over the picture.
        colours.lit[0].levels[0] = 1;
        assert_eq!(painted(&colours, &scheme, true)[0], NEUTRAL[0]);
    }

    /// The right eye with automatic colours.
    fn right_eye(colours: &Colours) -> [Vec<u32>; 2] {
        let scheme = Scheme::Levels(BLUE);
        let left = painted(colours, &scheme, true);
        let mut pixels = Vec::new();
        let shades = VB_LIGHT.shades();
        colours.paint(Some(&left), &scheme, true, &shades, &mut pixels);
        [left, pixels]
    }

    #[test]
    fn dots_of_the_processor_go_by_their_distance() {
        let mut colours = picture([0, 32, 64, 128]);
        let at = 100 * DOTS + 160;
        // Lines at two distances: 8 dots in front and 16 behind.
        for (row, right) in [(at, at - 8), (at + 64 * DOTS, at + 64 * DOTS + 16)] {
            for y in (0..32).map(|y| y * DOTS) {
                for x in [0, 3, 10, 21] {
                    colours.lit[0].levels[row + y + x] = 2;
                    colours.lit[1].levels[right + y + x] = 2;
                }
            }
        }
        colours.survey();
        let [left, right] = right_eye(&colours);
        assert_eq!(left[at], disparity_ramp(-8)[1]);
        assert_eq!(left[at + 64 * DOTS], DEPTHS[0][1]);
        assert_eq!(right[at - 8], left[at]);
        assert_eq!(right[at + 64 * DOTS + 16], left[at + 64 * DOTS]);
    }

    #[test]
    fn a_world_for_the_right_eye_looks_like_that_of_the_left() {
        let mut colours = picture([0, 32, 64, 128]);
        draw(&mut colours, 0, 200, BACK, 2, 31, Placed::Map(0));
        draw(&mut colours, 0, 180, BACK, 3, 20, Placed::Map(0));
        // The right eye has world 19 there.
        let nineteen = Origin::new(Cell(BACK), 0, 3, 3, 19, Placed::Map(0));
        for y in 0..180 {
            colours.drawn[0].eyes[1][y * DOTS..y * DOTS + 180].fill(nineteen);
        }
        colours.survey();
        let [left, right] = right_eye(&colours);
        assert_ne!(right[100], left[100]);
        colours.drawn[0].right_worlds = 1 << 19;
        colours.survey();
        let [left, right] = right_eye(&colours);
        assert_eq!(right[100], left[100]);
    }

    #[test]
    fn origins_are_dropped_when_a_run_does_not_bring_them() {
        let mut colours = picture([0, 32, 64, 128]);
        assert!(colours.ready() && colours.traced());
        colours.begin();
        assert!(!colours.ready() && !colours.traced());
        for lit in &mut colours.lit {
            lit.ready = true;
        }
        colours.power_on();
        assert!(!colours.drawn[0].whole);
    }
}
