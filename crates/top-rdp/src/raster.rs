// SPDX-License-Identifier: MPL-2.0
//! The four pixel pipelines: from a line of a primitive to memory.
//!
//! The order of the stages is `doc-verified` \[5]. The rules here are
//! `reference` \[4] unless marked otherwise.
//!
//! 1. Drawing starts at the major edge. The attributes first move from the
//!    pixel under the edge to the first pixel inside the scissor.
//! 2. Shade has two fraction bits at the start of the pipeline and depth has
//!    three more than it keeps. Both are corrected to the first covered
//!    sample. Depth then saturates at 18 bits.
//! 3. The primitive depth register replaces the depth of all pixels.
//! 4. In one-cycle mode the second texel is the first texel of the next pixel
//!    (`doc-verified` \[6]). In two-cycle mode the second combiner cycle sees
//!    the second texel of this pixel as the first, and the first texel of the
//!    next pixel as the second (`doc-verified` \[6]).
//! 5. The pipeline goes from the last pixel of a line to the first one of the
//!    next. If the line has more than eight pixels, counted from the edge,
//!    the next line's coordinates follow the last ones. In shorter lines some
//!    of them are too late, and the pipeline sees an older coordinate or runs
//!    on past the end. Two-cycle mode needs more than three pixels. This
//!    matters for the level of detail and for the second texel.
//! 6. A pixel is written if it passes the depth test, the alpha comparison
//!    and the coverage rule.
//! 7. Fill mode writes the fill register to every pixel of the line. Fill
//!    mode on a 4-bit image, or with a depth or frame buffer read enabled,
//!    stops the chip, and so does copy mode on a 32-bit image. With depth
//!    writes from the pixel, fill mode stops after its first line.
//! 8. Copy mode moves eight bytes at a time and steps the coordinates once
//!    for them. It starts at the pixel under the edge even if the scissor
//!    cuts it off. The alpha comparison tests the lowest bit of each 16-bit
//!    pixel. On an 8-bit image it tests the last four bytes against the
//!    threshold, one for two pixels. On a 4-bit image nothing passes, and
//!    without the comparison zeros are written.

use crate::batch::{BandMemory, BatchQueue};
use crate::blend;
use crate::combine::{self, Color, adjust, clamp9, slot};
use crate::command::{CycleType, Image, other_modes as mode, primitive_color, primitive_depth};
use crate::coord::{LevelRules, Pair, largest_delta, project};
use crate::cost;
use crate::coverage::{self, Coverage};
use crate::depth::{self, Delta, Verdict};
use crate::dither::{self, Dither};
use crate::edge::{Line, Walker};
use crate::framebuffer::{self, Dram, WriteBuffer};
use crate::noise::Noise;
use crate::primitive::{ATTRIBUTES, DEPTH, Primitive, TEXTURE};
use crate::state::{Attributes, TILES, Tmem};
use crate::texel::{Rules, Sampler};
use top_bus::work::Workers;
use top_state::pod_struct;

/// The drawing half of the chip: the primitive in work and what stays in the
/// pipeline between pixels, lines and primitives.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Rasterizer {
    /// A mode combination stopped the chip. Only a reset helps.
    pub hung: bool,
    /// A primitive is in work.
    active: bool,
    walker: Walker,
    /// The line after the last one drawn; the pipeline looks ahead.
    next: Line,
    /// `next` holds a line.
    ahead: bool,
    buffer: WriteBuffer,
    /// Combiner result of the last pixel.
    combined: Color,
    /// Frame buffer colour of the last pixel.
    memory: Color,
    /// Level-of-detail fraction of the last pixel.
    level: i32,
    /// Stored depth delta of the last pixel, as logarithm.
    past_delta: i32,
    /// Moves on with the clocks that the lines cost.
    pub noise: Noise,
}

impl Default for Rasterizer {
    fn default() -> Self {
        Self::blank()
    }
}

impl Rasterizer {
    /// The value before anything has happened.
    fn blank() -> Self {
        Self {
            hung: false,
            active: false,
            walker: Walker::blank(),
            next: Line::blank(),
            ahead: false,
            buffer: WriteBuffer::blank(),
            combined: [0; 4],
            memory: [0; 4],
            level: 0,
            past_delta: 0,
            noise: Noise::default(),
        }
    }
}

/// Slopes of a primitive in the forms that the pipeline uses.
#[derive(Clone, Copy, Debug)]
struct Slopes {
    /// Change from one drawn pixel to the next.
    step: [i32; ATTRIBUTES],
    /// Change per pixel and per line for the correction in quarter pixels.
    across: [i32; ATTRIBUTES],
    down: [i32; ATTRIBUTES],
    /// Change of S, T and W per line for the level of detail.
    below: [i32; 3],
    delta: Delta,
}

/// Sign-extends the low `width` bits.
const fn sign(value: i32, width: u32) -> i32 {
    (value << (32 - width)) >> (32 - width)
}

impl Slopes {
    /// Values of the pixel after one with these values.
    fn next(&self, values: &[i32; ATTRIBUTES]) -> [i32; ATTRIBUTES] {
        core::array::from_fn(|index| values[index].wrapping_add(self.step[index]))
    }

    fn new(primitive: &Primitive, attributes: &Attributes) -> Self {
        let register = attributes.other_modes & mode::Z_SOURCE != 0;
        let correction = |slope: i32, index: usize| {
            if index != DEPTH {
                sign(slope >> 14, 13)
            } else if register {
                0
            } else {
                sign(slope >> 10, 22)
            }
        };
        let mut dx = primitive.dx.map(|slope| slope & !0x1f);
        dx[DEPTH] = primitive.dx[DEPTH];
        let across = core::array::from_fn(|index| correction(dx[index], index));
        if register {
            dx[DEPTH] = 0;
        }
        Self {
            step: if primitive.left_major {
                dx
            } else {
                dx.map(i32::wrapping_neg)
            },
            across,
            down: core::array::from_fn(|index| correction(primitive.dy[index], index)),
            below: core::array::from_fn(|index| primitive.dy[TEXTURE + index] & !0x7fff),
            delta: Delta::new(if register {
                u32::from(primitive_depth(attributes.prim_depth).dz)
            } else {
                depth::delta(primitive.dx[DEPTH], primitive.dy[DEPTH])
            }),
        }
    }

    /// Shade at the first covered sample of a pixel (rule 2).
    fn shade(&self, values: &[i32; ATTRIBUTES], coverage: Coverage) -> Color {
        core::array::from_fn(|index| {
            let moved = coverage.x * self.across[index] + coverage.y * self.down[index];
            let moved = if coverage.count == 8 { 0 } else { moved };
            clamp9((((values[index] >> 14) << 2) + moved) >> 4 & 0x1ff)
        })
    }

    /// Depth at the first covered sample of a pixel, 18 bits (rule 2).
    fn depth(&self, value: i32, coverage: Coverage) -> i32 {
        let value = value >> 10 & 0x3f_ffff;
        let moved = coverage.x * self.across[DEPTH] + coverage.y * self.down[DEPTH];
        let moved = if coverage.count == 8 { 0 } else { moved };
        let value = ((value << 2) + moved) >> 5;
        match value >> 17 & 3 {
            2 => 0x3_ffff,
            3 => 0,
            _ => value & 0x3_ffff,
        }
    }
}

/// What the lines of a primitive share, kept from one line to the next. It is
/// not state: it counts only for the primitive and the attributes that it was
/// made from.
#[derive(Clone, Debug, Default)]
pub struct Prepared(Option<Kept>);

#[derive(Clone, Copy, Debug)]
struct Kept {
    primitive: Primitive,
    attributes: Attributes,
    setup: Setup,
}

impl Prepared {
    fn setup(&mut self, primitive: &Primitive, attributes: &Attributes) -> &Setup {
        let same = |kept: &Kept| kept.primitive == *primitive && kept.attributes == *attributes;
        if !self.0.as_ref().is_some_and(same) {
            self.0 = None;
        }
        let kept = self.0.get_or_insert_with(|| Kept {
            primitive: *primitive,
            attributes: *attributes,
            setup: Setup::new(primitive, attributes),
        });
        &kept.setup
    }
}

/// Everything that does not change inside a primitive.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Setup {
    modes: u64,
    pub(crate) cycle: CycleType,
    pub(crate) image: Image,
    pub(crate) depth_address: u32,
    pub(crate) left_major: bool,
    slopes: Slopes,
    texture: Rules,
    samplers: [Sampler; TILES],
    levels: LevelRules,
    /// The level of detail is needed.
    pub(crate) leveled: bool,
    combine: [combine::Selectors; 2],
    blend: [blend::Selectors; 2],
    constants: combine::Inputs,
    blend_color: Color,
    fog_color: Color,
    /// Depth that replaces that of the pixels (rule 3).
    depth: Option<i32>,
    fill_color: u32,
    dither: dither::Patterns,
}

impl Setup {
    fn new(primitive: &Primitive, attributes: &Attributes) -> Self {
        let modes = attributes.other_modes;
        let combine =
            [false, true].map(|second| combine::Selectors::of(attributes.combine, second));
        let cycle = attributes.cycle_type();
        let used = match cycle {
            CycleType::TwoCycle => &combine[..],
            CycleType::OneCycle => &combine[1..],
            _ => &[],
        };
        let color = |word: u32| word.to_be_bytes().map(i32::from);
        Self {
            modes,
            cycle,
            image: attributes.color_image(),
            depth_address: attributes.mask_image_address(),
            left_major: primitive.left_major,
            slopes: Slopes::new(primitive, attributes),
            texture: Rules::of(attributes),
            samplers: attributes.tiles.map(Sampler::of),
            levels: LevelRules {
                modes,
                first_tile: i32::from(primitive.tile),
                highest: i32::from(primitive.level),
                least: if cycle == CycleType::Copy {
                    0
                } else {
                    i32::from(primitive_color(attributes.prim_color).min_level & 31)
                },
            },
            leveled: modes & mode::TEXTURE_LOD != 0
                || used.iter().any(combine::Selectors::uses_level),
            combine,
            blend: [false, true].map(|second| blend::Selectors::of(modes, second)),
            constants: combine::Inputs::constants(attributes),
            blend_color: color(attributes.blend_color),
            fog_color: color(attributes.fog_color),
            depth: (modes & mode::Z_SOURCE != 0)
                .then(|| i32::from(primitive_depth(attributes.prim_depth).z & 0x7fff) << 16),
            fill_color: attributes.fill_color,
            dither: dither::Patterns::of(
                attributes,
                used.iter().any(combine::Selectors::uses_noise)
                    || modes & mode::ALPHA_COMPARE != 0 && modes & mode::DITHER_ALPHA != 0,
            ),
        }
    }

    /// Address of the depth of a pixel.
    fn depth_at(&self, pixel: u32) -> u32 {
        (self.depth_address & !1).wrapping_add(pixel << 1) & 0xff_ffff
    }

    /// Whether the coverage lets a pixel through.
    fn covers(&self, covered: Coverage, count: i32) -> bool {
        if self.has(mode::ANTIALIAS) {
            count != 0
        } else {
            covered.corner
        }
    }

    pub(crate) const fn has(&self, bit: u64) -> bool {
        self.modes & bit != 0
    }

    /// Whether lines of this primitive are independent and eligible for
    /// horizontal-band batching with identical bytes (ADR-0068 §5.2).
    pub(crate) fn can_batch(&self) -> bool {
        if self.image.width == 0 {
            return false;
        }
        match self.image.size {
            2 if self.image.address & 1 == 0 => {}
            3 if self.image.address.trailing_zeros() >= 2 => {}
            _ => return false,
        }
        match self.cycle {
            CycleType::Copy => false,
            CycleType::Fill => {
                !self.has(mode::IMAGE_READ | mode::Z_COMPARE)
                    && (!self.has(mode::Z_UPDATE) || self.has(mode::Z_SOURCE))
            }
            CycleType::OneCycle => {
                !self.combine[1].uses_combined()
                    && (self.has(mode::IMAGE_READ) || !self.blend[0].uses_memory_color())
            }
            CycleType::TwoCycle => {
                !self.combine[0].uses_combined()
                    && !self.blend[0].uses_memory_color()
                    && !self.blend[0].uses_memory_alpha()
                    && (self.has(mode::IMAGE_READ) || !self.blend[1].uses_memory_color())
            }
        }
    }

    /// Whether pixels read or write the depth buffer.
    pub(crate) const fn uses_depth(&self) -> bool {
        matches!(self.cycle, CycleType::OneCycle | CycleType::TwoCycle)
            && self.has(mode::Z_COMPARE | mode::Z_UPDATE)
    }

    /// Whether pixels write the depth buffer.
    pub(crate) const fn writes_depth(&self) -> bool {
        matches!(self.cycle, CycleType::OneCycle | CycleType::TwoCycle) && self.has(mode::Z_UPDATE)
    }

    /// Bytes in one row of the colour image (only valid for 16-bit and 32-bit).
    pub(crate) const fn color_row_bytes(&self) -> u32 {
        (self.image.width as u32) << (self.image.size as u32 - 1)
    }

    /// Bytes in one row of the 16-bit depth buffer.
    pub(crate) const fn depth_row_bytes(&self) -> u32 {
        (self.image.width as u32) << 1
    }

    /// Number of a pixel in the images.
    fn pixel(&self, x: i32, y: i32) -> u32 {
        u32::from(self.image.width)
            .wrapping_mul(y as u32)
            .wrapping_add(x as u32)
    }

    /// Inputs of the blender without the changing ones.
    fn blend_inputs(&self, pixel: Color, memory: Color, shade_alpha: i32) -> blend::Inputs {
        blend::Inputs {
            pixel,
            memory,
            blend: self.blend_color,
            fog: self.fog_color,
            shade_alpha,
        }
    }
}

/// The pixels of a line, in drawing order.
struct Span<'a> {
    setup: &'a Setup,
    /// The next line, if it has pixels.
    next: Option<&'a Line>,
    /// Attribute values of the first pixel.
    values: [i32; ATTRIBUTES],
    /// Number of the last pixel.
    last: i32,
    /// Pixels from the edge to the end, without the first one.
    length: i32,
    /// Coordinates of the last pixels asked for, by the low bits of their
    /// numbers. The level of detail needs those of a pixel up to three times.
    seen: [(i32, Pair); 4],
}

/// Texels of a pixel and its level-of-detail fraction.
#[derive(Clone, Copy, Default)]
struct Texels {
    first: Color,
    second: Color,
    level: i32,
}

impl<'a> Span<'a> {
    fn new(setup: &'a Setup, line: &Line, next: Option<&'a Line>) -> Self {
        let (last, skipped) = if setup.left_major {
            (line.last - line.first, line.first - line.origin)
        } else {
            (line.first - line.last, line.origin - line.first)
        };
        let skipped = skipped & 0xfff;
        let values = core::array::from_fn(|index| {
            line.values[index].wrapping_add(setup.slopes.step[index].wrapping_mul(skipped))
        });
        Self {
            setup,
            next,
            values,
            last,
            length: last + skipped,
            seen: [(i32::MIN, [0; 2]); 4],
        }
    }

    /// Attribute values of a pixel; numbers past the end are allowed.
    fn at(&self, number: i32) -> [i32; ATTRIBUTES] {
        core::array::from_fn(|index| {
            self.values[index].wrapping_add(self.setup.slopes.step[index].wrapping_mul(number))
        })
    }

    /// Coordinates at an offset from the values of some pixel.
    fn project(&self, values: &[i32; ATTRIBUTES], lines: i32) -> Pair {
        let below = &self.setup.slopes.below;
        let [s, t, w] = core::array::from_fn(|index| {
            values[TEXTURE + index].wrapping_add(below[index].wrapping_mul(lines))
        });
        project(self.setup.has(mode::PERSPECTIVE), s, t, w)
    }

    /// Coordinates of a pixel of this line.
    fn here(&mut self, number: i32) -> Pair {
        let place = (number & 3) as usize;
        let (kept, pair) = self.seen[place];
        if kept == number {
            return pair;
        }
        let pair = self.project(&self.at(number), 0);
        self.seen[place] = (number, pair);
        pair
    }

    /// Coordinates of a pixel of the next line, from its edge on.
    fn there(&self, next: &Line, number: i32) -> Pair {
        let step = &self.setup.slopes.step;
        let values = core::array::from_fn(|index| {
            next.values[index].wrapping_add(step[index].wrapping_mul(number))
        });
        self.project(&values, 0)
    }

    /// The two coordinates that follow a pixel in one-cycle mode (rule 5).
    fn following(&mut self, number: i32) -> [Pair; 2] {
        let mut second = 2;
        if let Some(next) = self.next {
            let from = |first: i32| [self.there(next, first), self.there(next, first + 1)];
            match (number - self.last, self.length) {
                (-1, 8..) | (0, 7) | (1, 6) => second = -1,
                (0, 8..) | (1, 7) => return from(0),
                (1, 8..) => return from(1),
                _ => {}
            }
        }
        [self.here(number + 1), self.here(number + second)]
    }

    /// Texel of a pixel in one-cycle mode. `level` is the last fraction.
    fn one_cycle(&mut self, tmem: &Tmem, number: i32, level: i32) -> Texels {
        let setup = self.setup;
        let at = match self.next {
            Some(next) if number > self.last && self.length > 7 => self.there(next, 0),
            _ if setup.leveled => self.here(number),
            _ => self.project(&self.at(number), 0),
        };
        let (tile, level) = if setup.leveled {
            let [near, far] = self.following(number);
            let found = setup.levels.level(largest_delta(near, &[far]));
            (setup.levels.tiles(&found)[0], found.fraction)
        } else {
            (setup.levels.first_tile as usize & 7, level)
        };
        Texels {
            first: setup.samplers[tile].sample(&setup.texture, tmem, at, None),
            second: [0; 4],
            level,
        }
    }

    /// Texels of a pixel in two-cycle mode.
    fn two_cycle(&mut self, tmem: &Tmem, number: i32, level: i32) -> Texels {
        let setup = self.setup;
        let sample = |tile: usize, at: Pair, first: Option<&Color>| {
            setup.samplers[tile].sample(&setup.texture, tmem, at, first)
        };
        let values = self.at(number);
        let at = if setup.leveled {
            self.here(number)
        } else {
            self.project(&values, 0)
        };
        let rules = &setup.levels;
        if let Some(next) = self.next.filter(|_| number > self.last && self.length > 2) {
            // The second texel comes from the next line, and so does the
            // level of detail of both.
            let other = self.there(next, 0);
            let mut tiles = [rules.first_tile as usize & 7; 2];
            let mut fraction = level;
            if setup.leveled {
                let below = self.project(&next.values, 1);
                let first = rules.level(largest_delta(other, &[below]));
                let second = rules.level(largest_delta(other, &[below, self.there(next, 1)]));
                tiles = [rules.tiles(&first)[0], rules.tiles(&second)[0]];
                fraction = first.fraction;
            }
            return Texels {
                first: sample(tiles[0], at, None),
                second: sample(tiles[1], other, None),
                level: fraction,
            };
        }
        let (tiles, level) = if setup.leveled {
            let around = [self.here(number + 1), self.project(&values, 1)];
            let found = rules.level(largest_delta(at, &around));
            (rules.tiles(&found), found.fraction)
        } else {
            let first = rules.first_tile;
            ([first, first + 1].map(|tile| (tile & 7) as usize), level)
        };
        let first = sample(tiles[0], at, None);
        Texels {
            first,
            second: sample(tiles[1], at, Some(&first)),
            level,
        }
    }
}

impl combine::Inputs {
    fn set_texels(&mut self, texels: &Texels) {
        self.set_color(slot::TEXEL0, &texels.first);
        self.set_color(slot::TEXEL1, &texels.second);
        self.set(slot::LEVEL, texels.level);
    }
}

/// Shade alpha as the blender sees it.
fn shade_alpha(shade: &Color, dither: &Dither) -> i32 {
    (shade[3] + dither.alpha).min(255)
}

impl Rasterizer {
    /// Starts the primitive of a command, given with all its words. Returns
    /// `false` if the command draws nothing or the chip has stopped.
    pub fn start(&mut self, attributes: &Attributes, words: &[u64]) -> bool {
        let cycle = attributes.cycle_type();
        let Some(primitive) = Primitive::decode(words, cycle).filter(|_| !self.hung) else {
            return false;
        };
        let copy = cycle == CycleType::Copy;
        self.walker = Walker::new(primitive, attributes.scissor, copy);
        self.buffer.start(attributes.color_image());
        self.advance();
        self.active = true;
        true
    }

    /// Whether a primitive is in work.
    #[must_use]
    pub const fn is_active(&self) -> bool {
        self.active
    }

    /// Whether a run can leave this state. A saved state is checked with this.
    #[must_use]
    pub fn is_valid(&self) -> bool {
        self.next.is_valid()
    }

    fn advance(&mut self) {
        let line = self.walker.next_line();
        self.ahead = line.is_some();
        self.next = line.unwrap_or_default();
    }

    /// Draws one line, or queues it in `batch` when eligible and `workers` has
    /// more than one slot. Returns its cost in RCP clocks, or `None` when the
    /// primitive has no more lines.
    #[allow(
        clippy::too_many_arguments,
        reason = "internal pipeline-to-queue handoff"
    )]
    pub(crate) fn step_queued(
        &mut self,
        attributes: &Attributes,
        tmem: &Tmem,
        memory: &mut impl BandMemory,
        prepared: &mut Prepared,
        batch: &mut BatchQueue,
        workers: &dyn Workers,
    ) -> Option<u32> {
        if !self.active || self.hung {
            return None;
        }
        if !self.ahead {
            self.active = false;
            return None;
        }
        let setup = *prepared.setup(&self.walker.primitive, attributes);
        let line = self.next;
        self.advance();
        if !line.visible {
            let clocks = cost::line(setup.cycle, setup.image.size, 0);
            self.noise.pass(u64::from(clocks));
            return Some(clocks);
        }
        let next = self.next;
        let next_visible = next.visible.then_some(next);
        let last = if setup.left_major {
            line.last - line.first
        } else {
            line.first - line.last
        };
        let width = i32::from(setup.image.width);
        let in_row = last >= 0
            && line.y >= 0
            && line.first >= 0
            && line.last >= 0
            && line.first < width
            && line.last < width;
        let pixels = (last + 1).max(0) as u32;
        let clocks = cost::line(setup.cycle, setup.image.size, pixels);
        if setup.can_batch()
            && in_row
            && batch.try_push_line(
                self,
                &setup,
                line,
                next_visible,
                self.noise,
                pixels,
                tmem,
                memory,
                workers,
            )
        {
            self.noise.pass(match setup.cycle {
                CycleType::OneCycle => u64::from(pixels) + 1,
                CycleType::TwoCycle => 2 * u64::from(pixels) + 1,
                CycleType::Copy | CycleType::Fill => u64::from(clocks),
            });
            return Some(clocks);
        }
        batch.flush(self, memory, workers);
        self.draw_visible_line(&setup, &line, next_visible.as_ref(), tmem, memory);
        self.noise.pass(match setup.cycle {
            CycleType::OneCycle | CycleType::TwoCycle => 1,
            CycleType::Copy | CycleType::Fill => u64::from(clocks),
        });
        Some(clocks)
    }

    /// Draws one line of a queued primitive inside a band job.
    pub(crate) fn draw_band_line(
        &mut self,
        setup: &Setup,
        line: &Line,
        next: Option<&Line>,
        noise: Noise,
        tmem: &Tmem,
        memory: &mut impl Dram,
    ) {
        self.noise = noise;
        self.draw_visible_line(setup, line, next, tmem, memory);
    }

    /// Carried combiner colour of the last drawn line.
    pub(crate) const fn combined_color(&self) -> Color {
        self.combined
    }

    /// Carried frame-buffer colour of the last drawn line.
    pub(crate) const fn memory_color(&self) -> Color {
        self.memory
    }

    /// Carried depth delta logarithm of the last drawn line.
    pub(crate) const fn past_delta(&self) -> i32 {
        self.past_delta
    }

    /// Carried level-of-detail fraction of the last drawn line.
    pub(crate) const fn level_fraction(&self) -> i32 {
        self.level
    }

    /// Merges the final carried values of a finished batch.
    pub(crate) fn apply_band_merge(
        &mut self,
        hidden_seq: &[u32; 8],
        hidden_val: [u8; 8],
        pixel: Option<(Color, i32, i32)>,
        memory_rgb: Option<[i32; 3]>,
        level: Option<i32>,
    ) {
        self.buffer.clear_waiting();
        for slot in 0..8 {
            if hidden_seq[slot] != 0 {
                self.buffer.set_hidden(slot, hidden_val[slot]);
            }
        }
        if let Some((combined, memory_alpha, past_delta)) = pixel {
            self.combined = combined;
            self.memory[3] = memory_alpha;
            self.past_delta = past_delta;
        }
        if let Some([r, g, b]) = memory_rgb {
            self.memory[0] = r;
            self.memory[1] = g;
            self.memory[2] = b;
        }
        if let Some(level) = level {
            self.level = level;
        }
    }

    fn draw_visible_line(
        &mut self,
        setup: &Setup,
        line: &Line,
        next: Option<&Line>,
        tmem: &Tmem,
        memory: &mut impl Dram,
    ) {
        let mut span = Span::new(setup, line, next);
        match setup.cycle {
            CycleType::OneCycle => self.one_cycle(&mut span, line, tmem, memory),
            CycleType::TwoCycle => self.two_cycle(&mut span, line, tmem, memory),
            CycleType::Copy => self.copy(&span, line, tmem, memory),
            CycleType::Fill => self.fill(&span, line, memory),
        }
    }

    /// Draws one line. Returns its cost in RCP clocks, or `None` when the
    /// primitive has no more lines.
    pub fn step(
        &mut self,
        attributes: &Attributes,
        tmem: &Tmem,
        memory: &mut impl Dram,
        prepared: &mut Prepared,
    ) -> Option<u32> {
        if !self.active || self.hung {
            return None;
        }
        let setup = prepared.setup(&self.walker.primitive, attributes);
        self.line(setup, tmem, memory)
    }

    /// Draws a whole primitive. Returns its cost without that of its words.
    pub fn draw(
        &mut self,
        attributes: &Attributes,
        tmem: &Tmem,
        memory: &mut impl Dram,
        words: &[u64],
    ) -> u32 {
        if !self.start(attributes, words) {
            return 0;
        }
        self.finish(attributes, tmem, memory)
    }

    /// Draws what is left of the primitive in work and returns its cost.
    pub(crate) fn finish(
        &mut self,
        attributes: &Attributes,
        tmem: &Tmem,
        memory: &mut impl Dram,
    ) -> u32 {
        let setup = Setup::new(&self.walker.primitive, attributes);
        let mut clocks = 0;
        while let Some(cost) = self.line(&setup, tmem, memory) {
            clocks += cost;
        }
        clocks
    }

    fn line(&mut self, setup: &Setup, tmem: &Tmem, memory: &mut impl Dram) -> Option<u32> {
        if !self.ahead || self.hung {
            self.active = false;
            return None;
        }
        let line = self.next;
        self.advance();
        if !line.visible {
            let clocks = cost::line(setup.cycle, setup.image.size, 0);
            self.noise.pass(u64::from(clocks));
            return Some(clocks);
        }
        let next = self.next;
        let mut span = Span::new(setup, &line, Some(&next).filter(|line| line.visible));
        match setup.cycle {
            CycleType::OneCycle => self.one_cycle(&mut span, &line, tmem, memory),
            CycleType::TwoCycle => self.two_cycle(&mut span, &line, tmem, memory),
            CycleType::Copy => self.copy(&span, &line, tmem, memory),
            CycleType::Fill => self.fill(&span, &line, memory),
        }
        let pixels = (span.last + 1).max(0) as u32;
        let clocks = cost::line(setup.cycle, setup.image.size, pixels);
        // The pixels of the first two modes have made their own steps.
        self.noise.pass(match setup.cycle {
            CycleType::OneCycle | CycleType::TwoCycle => 1,
            CycleType::Copy | CycleType::Fill => u64::from(clocks),
        });
        Some(clocks)
    }

    /// Frame buffer read and depth test of one pixel.
    fn test(
        &mut self,
        setup: &Setup,
        memory: &mut impl Dram,
        number: u32,
        z: i32,
        count: i32,
    ) -> (Color, i32, Verdict) {
        let (color, stored) = framebuffer::read(memory, setup.image, setup.modes, number);
        let [r, g, b] = color.unwrap_or([self.memory[0], self.memory[1], self.memory[2]]);
        let old = setup
            .has(mode::Z_COMPARE)
            .then(|| memory.read_half(setup.depth_at(number)));
        let verdict = depth::compare(
            setup.modes,
            old,
            z,
            setup.slopes.delta,
            count,
            stored,
            &mut self.past_delta,
        );
        ([r, g, b, stored << 5], stored, verdict)
    }

    /// The comparison of a pixel's alpha with the threshold.
    fn alpha_passes(setup: &Setup, alpha: i32, dither: &Dither) -> bool {
        !setup.has(mode::ALPHA_COMPARE) || alpha >= Self::threshold(setup, dither.threshold)
    }

    fn threshold(setup: &Setup, noise: i32) -> i32 {
        if setup.has(mode::DITHER_ALPHA) {
            noise
        } else {
            setup.blend_color[3]
        }
    }

    /// Dithers a pixel and writes it with its depth.
    fn write(&mut self, setup: &Setup, memory: &mut impl Dram, pixel: &Finished, dither: &Dither) {
        let [r, g, b] = core::array::from_fn(|channel| {
            dither::apply(pixel.color[channel], dither.color[channel])
        });
        let coverage = coverage::stored(
            (setup.modes >> mode::COVERAGE_DEST_SHIFT & 3) as u32,
            pixel.verdict.blend,
            pixel.verdict.count,
            pixel.stored,
        );
        framebuffer::write(
            memory,
            &mut self.buffer,
            setup.image,
            pixel.number,
            [r, g, b, 0],
            coverage,
        );
        if setup.has(mode::Z_UPDATE) {
            let delta = setup.slopes.delta.own;
            let word = depth::compress(pixel.z) << 2 | delta >> 2;
            memory.write_half(setup.depth_at(pixel.number), word as u16, (delta & 3) as u8);
        }
    }

    fn one_cycle(&mut self, span: &mut Span, line: &Line, tmem: &Tmem, memory: &mut impl Dram) {
        let setup = span.setup;
        let direction = if setup.left_major { 1 } else { -1 };
        let (combiner, blender) = (&setup.combine[1], &setup.blend[0]);
        let second = combiner.uses_texel(1);
        let textured = second || combiner.uses_texel(0) || combiner.uses_level();
        let mut inputs = setup.constants;
        let mut texels = Texels::default();
        if textured {
            texels = span.one_cycle(tmem, 0, self.level);
        }
        let inside = line.inside(setup.left_major);
        let mut following = span.values;
        for number in 0..=span.last {
            let x = line.first + direction * number;
            let values = following;
            following = setup.slopes.next(&values);
            let covered = line.covered(&inside, x, setup.left_major);
            inputs.set(slot::LEVEL, texels.level);
            inputs.set_color(slot::TEXEL0, &texels.first);
            if textured && (second || number < span.last) {
                texels = span.one_cycle(tmem, number + 1, texels.level);
                inputs.set_color(slot::TEXEL1, &texels.first);
            }
            let shade = setup.slopes.shade(&values, covered);
            inputs.set_color(slot::SHADE, &shade);
            inputs.set_color(slot::COMBINED, &self.combined);
            let z = setup
                .slopes
                .depth(setup.depth.unwrap_or(values[DEPTH]), covered);
            let dither = Dither::new(setup.dither, &self.noise, x, line.y);
            self.noise.step();
            inputs.set(slot::NOISE, dither.noise);

            let output = combiner.run(&inputs);
            let (pixel, count) =
                combiner.finish(setup.modes, &inputs, &output, covered.count, dither.alpha);
            self.combined = output.color();

            let index = setup.pixel(x, line.y);
            let (color, stored, verdict) = self.test(setup, memory, index, z, count);
            self.memory = color;
            if !verdict.pass
                || !Self::alpha_passes(setup, pixel[3], &dither)
                || !setup.covers(covered, verdict.count)
            {
                continue;
            }
            let inputs = setup.blend_inputs(pixel, color, shade_alpha(&shade, &dither));
            let color = blender.finish(
                setup.modes,
                &inputs,
                verdict.shifts,
                verdict.blend,
                verdict.wraps,
            );
            let pixel = Finished {
                number: index,
                color,
                z,
                stored,
                verdict,
            };
            self.write(setup, memory, &pixel, &dither);
        }
        self.level = inputs.get(slot::LEVEL);
    }

    fn two_cycle(&mut self, span: &mut Span, line: &Line, tmem: &Tmem, memory: &mut impl Dram) {
        let setup = span.setup;
        let direction = if setup.left_major { 1 } else { -1 };
        let textured = setup.combine.iter().any(|selectors| {
            selectors.uses_texel(0) || selectors.uses_texel(1) || selectors.uses_level()
        });
        let fetch = |span: &mut Span, number: i32, level: i32| {
            if textured {
                span.two_cycle(tmem, number, level)
            } else {
                Texels::default()
            }
        };
        let mut inputs = setup.constants;
        let mut texels = fetch(span, 0, self.level);
        let inside = line.inside(setup.left_major);
        let mut covered = line.covered(&inside, line.first, setup.left_major);
        let mut dither = Dither::new(setup.dither, &self.noise, line.first, line.y);
        let mut values = span.values;
        let mut shade = setup.slopes.shade(&values, covered);
        inputs.set_color(slot::SHADE, &shade);
        inputs.set_texels(&texels);
        inputs.set_color(slot::COMBINED, &self.combined);
        inputs.set(slot::NOISE, dither.noise);
        let mut combined = setup.combine[0].run(&inputs).color();
        inputs.set_color(slot::COMBINED, &combined);
        for number in 0..=span.last {
            let x = line.first + direction * number;
            let z = setup
                .slopes
                .depth(setup.depth.unwrap_or(values[DEPTH]), covered);
            // Second combiner cycle, with the texels of rule 4.
            let ahead = fetch(span, number + 1, texels.level);
            inputs.set_color(slot::TEXEL0, &texels.second);
            inputs.set_color(slot::TEXEL1, &ahead.first);
            let output = setup.combine[1].run(&inputs);
            let (mut pixel, count) =
                setup.combine[1].finish(setup.modes, &inputs, &output, covered.count, dither.alpha);
            inputs.set_color(slot::COMBINED, &output.color());

            let index = setup.pixel(x, line.y);
            let (color, stored, verdict) = self.test(setup, memory, index, z, count);
            let mut drawn = verdict.pass && setup.covers(covered, verdict.count);
            // First blender cycle, with the memory colour of the last pixel.
            let first = setup.blend_inputs(pixel, self.memory, shade_alpha(&shade, &dither));
            if drawn {
                let mixed = setup.blend[0].mix(&first, verdict.past_shifts, false);
                pixel[..3].copy_from_slice(&mixed);
            }
            self.memory = color;

            // First combiner cycle of the next pixel.
            covered = if number < span.last {
                line.covered(&inside, x + direction, setup.left_major)
            } else {
                Coverage::default()
            };
            values = setup.slopes.next(&values);
            shade = setup.slopes.shade(&values, covered);
            inputs.set_color(slot::SHADE, &shade);
            inputs.set_texels(&ahead);
            texels = ahead;
            let output = setup.combine[0].run(&inputs);
            combined = output.color();
            inputs.set_color(slot::COMBINED, &combined);
            let (alpha, _) = adjust(setup.modes, output.alpha(), covered.count, dither.alpha);
            drawn = drawn && Self::alpha_passes(setup, alpha, &dither);
            if drawn {
                let second = setup.blend_inputs(pixel, color, shade_alpha(&shade, &dither));
                let color = setup.blend[1].finish(
                    setup.modes,
                    &second,
                    verdict.shifts,
                    verdict.blend,
                    verdict.wraps,
                );
                let pixel = Finished {
                    number: index,
                    color,
                    z,
                    stored,
                    verdict,
                };
                self.write(setup, memory, &pixel, &dither);
            }
            // Two clocks for a pixel.
            self.noise.step();
            self.noise.step();
            dither = Dither::new(setup.dither, &self.noise, x + direction, line.y);
            inputs.set(slot::NOISE, dither.noise);
        }
        self.combined = combined;
        self.level = texels.level;
    }

    /// Rule 7.
    fn fill(&mut self, span: &Span, line: &Line, memory: &mut impl Dram) {
        let setup = span.setup;
        if setup.image.size == 0 || setup.has(mode::IMAGE_READ | mode::Z_COMPARE) {
            self.hung = true;
            return;
        }
        let direction = if setup.left_major { 1 } else { -1 };
        for number in 0..=span.last {
            let index = setup.pixel(line.first + direction * number, line.y);
            framebuffer::fill(
                memory,
                &mut self.buffer,
                setup.image,
                index,
                setup.fill_color,
            );
        }
        self.hung = setup.has(mode::Z_UPDATE) && !setup.has(mode::Z_SOURCE);
    }

    /// Which of eight bytes pass the alpha comparison of copy mode, one bit
    /// for each, the first byte in bit 7 (rule 8).
    fn copy_mask(setup: &Setup, bytes: [u8; 8], noise: &Noise) -> u8 {
        if !setup.has(mode::ALPHA_COMPARE) {
            return 0xff;
        }
        let mut mask = 0;
        match setup.image.size {
            2 => {
                for pair in 0..4 {
                    if bytes[2 * pair + 1] & 1 != 0 {
                        mask |= 0xc0 >> (2 * pair);
                    }
                }
            }
            1 => {
                let threshold = Self::threshold(setup, noise.threshold()) as u8;
                for pair in 0..4 {
                    // The noise turns by two bits for each pixel pair.
                    let turn = if setup.has(mode::DITHER_ALPHA) {
                        2 * pair as u32
                    } else {
                        0
                    };
                    if bytes[4 + pair] >= threshold.rotate_right(turn) {
                        mask |= 0xc0 >> (2 * pair);
                    }
                }
            }
            _ => {}
        }
        mask
    }

    /// Rule 8.
    fn copy(&mut self, span: &Span, line: &Line, tmem: &Tmem, memory: &mut impl Dram) {
        let setup = span.setup;
        let size = u32::from(setup.image.size);
        if size == 3 {
            self.hung = true;
            return;
        }
        let bytes_before = |pixels: u32| pixels << size.saturating_sub(1);
        let address = |x: i32| {
            setup
                .image
                .address
                .wrapping_add(bytes_before(setup.pixel(x, line.y)))
        };
        let start = address(line.first);
        let total = bytes_before((span.last + 1).max(0) as u32);
        let mut at = line.values;
        let mut noise = self.noise;
        for group in 0..total.div_ceil(8) {
            let tile = if setup.has(mode::TEXTURE_LOD) {
                let mut ahead = [Pair::default(); 2];
                let mut values = at;
                for pair in &mut ahead {
                    values = setup.slopes.next(&values);
                    *pair = span.project(&values, 0);
                }
                let found = setup.levels.level(largest_delta(ahead[0], &ahead[1..]));
                setup.levels.tiles(&found)[0]
            } else {
                setup.levels.first_tile as usize & 7
            };
            let sampler = &setup.samplers[tile];
            let bytes = if size == 0 {
                [0; 8]
            } else {
                sampler.copy(&setup.texture, tmem, span.project(&at, 0))
            };
            let mask = Self::copy_mask(setup, bytes, &noise);
            noise.step();
            for (offset, byte) in bytes.into_iter().enumerate() {
                let distance = 8 * group + offset as u32;
                if distance >= total {
                    break;
                }
                if mask & 0x80 >> offset != 0 {
                    let address = if setup.left_major {
                        start.wrapping_add(distance)
                    } else {
                        start.wrapping_sub(distance)
                    };
                    self.buffer.byte(memory, address, byte);
                }
            }
            at = setup.slopes.next(&at);
        }
    }
}

/// A pixel that passed all tests.
struct Finished {
    number: u32,
    color: [i32; 3],
    z: i32,
    /// Coverage read from the frame buffer.
    stored: i32,
    verdict: Verdict,
}

pod_struct!(Rasterizer {
    1 => hung: bool, 2 => active: bool, 3 => walker: Walker, 4 => next: Line, 5 => ahead: bool,
    6 => buffer: WriteBuffer, 7 => combined: [i32; 4], 8 => memory: [i32; 4], 9 => level: i32,
    10 => past_delta: i32, 11 => noise: Noise,
});
