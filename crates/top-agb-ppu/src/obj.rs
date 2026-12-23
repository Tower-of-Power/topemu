// SPDX-License-Identifier: MPL-2.0
//! OBJ attributes, matrix reads and the independently scheduled tile engine.

use top_state::pod_struct;

use crate::{
    AgbPpu,
    memory::{OAM_BUSY, halfword, halfword_bytes},
};

/// Raw attributes and matrix cells for an object in physical OAM.
/// Regular objects have a zero matrix in this view.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct SpriteView {
    pub attr0: u16,
    pub attr1: u16,
    pub attr2: u16,
    pub matrix: [i16; 4],
}

pod_struct!(SpriteView {
    1 => attr0: u16,
    2 => attr1: u16,
    3 => attr2: u16,
    4 => matrix: [i16; 4],
});

const SHAPES: [[(u8, u8); 4]; 4] = [
    [(8, 8), (16, 16), (32, 32), (64, 64)],
    [(16, 8), (32, 8), (32, 16), (64, 32)],
    [(8, 16), (8, 32), (16, 32), (32, 64)],
    [(8, 8); 4],
];

impl SpriteView {
    /// Texture dimensions before affine bounding-box doubling.
    #[must_use]
    pub fn texture_size(&self) -> (u8, u8) {
        SHAPES[usize::from(self.attr0 >> 14)][usize::from(self.attr1 >> 14)]
    }

    fn affine(self) -> bool {
        self.attr0 & 0x100 != 0
    }

    fn bounds(self) -> (u8, u8) {
        let (w, h) = self.texture_size();
        let scale = if self.attr0 & 0x300 == 0x300 { 2 } else { 1 };
        (w * scale, h * scale)
    }

    fn x(self) -> i16 {
        let x = i16::from_le_bytes((self.attr1 & 0x1ff).to_le_bytes());
        if x >= 240 { x - 512 } else { x }
    }

    fn y(self) -> u8 {
        self.attr0.to_le_bytes()[0]
    }

    fn mode(self) -> u16 {
        (self.attr0 >> 10) & 3
    }

    fn depth8(self) -> bool {
        self.attr0 & 0x2000 != 0
    }

    fn matrix_addr(self) -> u32 {
        u32::from((self.attr1 >> 9) & 31) * 32 + 6
    }

    fn active_on(self, line: u8) -> bool {
        let (w, h) = self.bounds();
        let y = self.y();
        let end = y.wrapping_add(h);
        self.attr0 & 0x300 != 0x200
            && self.mode() != 3
            && (line >= y || end < y)
            && line < end
            && self.x() + i16::from(w) > 0
    }

    fn local_y(self, line: u8, mosaic_y: u8) -> u8 {
        let y = line.wrapping_sub(self.y());
        if self.attr0 & 0x1000 != 0 && self.mode() != 2 {
            y.saturating_sub(mosaic_y)
        } else {
            y
        }
    }

    fn texel_coords(self, pos: u8, line: u8, mosaic_y: u8) -> Option<(u8, u8)> {
        let (w, h) = self.texture_size();
        let y = self.local_y(line, mosaic_y);
        if self.affine() {
            let (bw, bh) = self.bounds();
            let dx = i32::from(pos) - i32::from(bw / 2);
            let dy = i32::from(y) - i32::from(bh / 2);
            let [pa, pb, pc, pd] = self.matrix.map(i32::from);
            let sx = (128 * i32::from(w) + pa * dx + pb * dy) >> 8;
            let sy = (128 * i32::from(h) + pc * dx + pd * dy) >> 8;
            let sx = u8::try_from(sx).ok()?;
            let sy = u8::try_from(sy).ok()?;
            (sx < w && sy < h).then_some((sx, sy))
        } else {
            let x = if self.attr1 & 0x1000 != 0 {
                (w - 1) ^ pos
            } else {
                pos
            };
            let y = if self.attr1 & 0x2000 != 0 {
                (h - 1) ^ y
            } else {
                y
            };
            Some((x, y))
        }
    }

    fn pattern_address(self, x: u8, y: u8, linear: bool) -> u32 {
        let base = u32::from(self.attr2 & 0x3ff);
        let (bx, by) = (u32::from(x / 8), u32::from(y / 8));
        let depth8 = self.depth8();
        let scale = if depth8 { 2 } else { 1 };
        let tile = if linear {
            (base + (by * u32::from(self.texture_size().0 / 8) + bx) * scale) & 0x3ff
        } else {
            let row = (base / 32 + by) & 31;
            let column_base = if depth8 { base & !1 } else { base };
            row * 32 + ((column_base + bx * scale) & 31)
        };
        let x = u32::from(x & 7);
        let y = u32::from(y & 7);
        let byte = if depth8 { y * 8 + x } else { y * 4 + x / 2 };
        // Keep the byte address in the OBJ aperture (U-2626).
        0x10000 + ((tile * 32 + byte) & 0x7fff)
    }
}

#[derive(Clone, Copy)]
pub(super) struct ObjPixel {
    pub(super) index: u8,
    pub(super) priority: u8,
    pub(super) window: bool,
    pub(super) alpha: bool,
    pub(super) mosaic: bool,
}

impl Default for ObjPixel {
    fn default() -> Self {
        Self {
            index: 0,
            priority: 3,
            window: false,
            alpha: false,
            mosaic: false,
        }
    }
}

pod_struct!(ObjPixel {
    1 => index: u8,
    2 => priority: u8 => 0..4,
    3 => window: bool,
    4 => alpha: bool,
    5 => mosaic: bool,
});

#[derive(Clone, Copy, Default)]
struct Draw {
    sprite: SpriteView,
    pos: u8,
    delay: bool,
}

pod_struct!(Draw {
    1 => sprite: SpriteView,
    2 => pos: u8 => 0..128,
    3 => delay: bool,
});

#[derive(Clone, Copy)]
pub(super) struct ObjEngine {
    target: u8,
    free: bool,
    next_entry: u8,
    pending: Option<SpriteView>,
    matrix_cells_due: u8,
    overlap: bool,
    hold: u8,
    draw: Option<Draw>,
}

pod_struct!(ObjEngine {
    1 => target: u8 => 0..160,
    2 => free: bool,
    3 => next_entry: u8 => 0..129,
    4 => pending: Option<SpriteView>,
    5 => matrix_cells_due: u8 => 0..5,
    6 => overlap: bool,
    7 => hold: u8,
    8 => draw: Option<Draw>,
});

impl AgbPpu {
    /// Inspect one OAM entry and its selected affine matrix.
    #[must_use]
    pub fn sprite(&self, index: u8) -> Option<SpriteView> {
        if index >= 128 {
            return None;
        }
        let addr = u32::from(index) * 8;
        let mut sprite = self.attributes(addr);
        sprite.attr2 = halfword(&self.oam, addr + 4);
        if sprite.affine() {
            let base = sprite.matrix_addr();
            for j in 0..4_u8 {
                sprite.matrix[usize::from(j)] =
                    i16::from_le_bytes(halfword_bytes(&self.oam, base + 8 * u32::from(j)));
            }
        }
        Some(sprite)
    }

    /// Texture preview in untransformed OBJ coordinates. Index zero is transparent.
    #[must_use]
    pub fn sprite_color(&self, sprite: SpriteView, x: u8, y: u8) -> Option<u16> {
        let (width, height) = sprite.texture_size();
        if x >= width || y >= height {
            return None;
        }
        let addr = sprite.pattern_address(x, y, self.state.base.regs[0] & 0x40 != 0);
        if addr < self.object_tile_base() {
            return None;
        }
        let byte = self.vram.get(usize::try_from(addr).ok()?)?;
        let (bank, index) = if sprite.depth8() {
            (0, byte)
        } else {
            (
                sprite.attr2.to_le_bytes()[1] & 0xf0,
                (byte >> ((x & 1) * 4)) & 15,
            )
        };
        (index != 0).then(|| self.palette_color(true, bank | index))
    }

    /// Uncapped OBJ evaluation demand for a line using the current OAM.
    /// Returns master cycles and the available budget. Mid-line writes can
    /// change actual demand. Evaluation and drawing overlap as in `ObjEngine`.
    #[must_use]
    pub fn object_line_cost(&self, line: u8) -> (u16, u16) {
        let free = self.state.base.regs[0] & 0x20 != 0;
        let mut engine = ObjEngine {
            target: line,
            free,
            ..ObjEngine::IDLE
        };
        let mut cycles = 0;
        while engine.next_entry < 128 || engine.pending.is_some() || engine.draw.is_some() {
            engine.draw = engine.draw.and_then(Draw::next);
            self.evaluate_slot(&mut engine);
            cycles += 2;
        }
        (cycles, engine.budget())
    }

    fn attributes(&self, addr: u32) -> SpriteView {
        SpriteView {
            attr0: halfword(&self.oam, addr),
            attr1: halfword(&self.oam, addr + 2),
            ..SpriteView::default()
        }
    }

    pub(super) fn begin_objects(&mut self, line: u8) {
        self.state.base.obj_next.fill(ObjPixel::default());
        self.state.compose.obj_sample_y = self.state.compose.obj_y;
        self.state.base.objects = ObjEngine {
            target: line,
            free: self.state.base.regs[0] & 0x20 != 0,
            ..ObjEngine::IDLE
        };
    }

    pub(super) fn object_slot(&mut self, s: u16) {
        self.object_span(s, s + 1);
    }

    /// Run the even slots from `first`, which is even, up to `end`.
    pub(super) fn object_span(&mut self, first: u16, end: u16) {
        let mut engine = self.state.base.objects;
        let end = end.min(engine.budget());
        let mut s = first;
        while s < end {
            if s == 1192 {
                self.advance_obj_y(engine.target);
            }
            let held = engine.held_slots();
            if held > 1 {
                let until = if s < 1192 { end.min(1192) } else { end };
                let slots = (until - s).div_ceil(2).min(held);
                if let Some(draw) = engine.draw {
                    engine.draw = self.draw_slots(draw, engine.target, slots);
                }
                engine.hold = engine
                    .hold
                    .saturating_sub(u8::try_from(slots).unwrap_or(u8::MAX));
                s += 2 * slots;
                continue;
            }
            if let Some(draw) = engine.draw {
                engine.draw = self.draw_slot(draw, engine.target);
            }
            if self.evaluate_slot(&mut engine) {
                self.state.base.busy |= OAM_BUSY;
            }
            s += 2;
        }
        self.state.base.objects = engine;
    }

    /// Tile slots of one object while the evaluator is held. Leaves the busy
    /// flag of a slot in the middle of the run, so the caller settles the
    /// next cycle.
    fn draw_slots(&mut self, mut draw: Draw, line: u8, slots: u16) -> Option<Draw> {
        let sprite = draw.sprite;
        let mut slots = slots;
        if !sprite.affine() || draw.delay {
            while slots > 0 {
                draw = self.draw_slot(draw, line)?;
                slots -= 1;
                if sprite.affine() {
                    break;
                }
            }
            if slots == 0 {
                return Some(draw);
            }
        }

        // The transform is linear in the box position.
        let (width, height) = sprite.texture_size();
        let (box_width, box_height) = sprite.bounds();
        let row = sprite.local_y(line, self.state.compose.obj_sample_y);
        let dx = i32::from(draw.pos) - i32::from(box_width / 2);
        let dy = i32::from(row) - i32::from(box_height / 2);
        let [pa, pb, pc, pd] = sprite.matrix.map(i32::from);
        let mut across = 128 * i32::from(width) + pa * dx + pb * dy;
        let mut down = 128 * i32::from(height) + pc * dx + pd * dy;
        let linear = self.state.base.regs[0] & 0x40 != 0;
        let depth8 = sprite.depth8();
        let end = box_width.min(
            draw.pos
                .saturating_add(u8::try_from(slots).unwrap_or(u8::MAX)),
        );
        for pos in draw.pos..end {
            if let (Ok(x), Ok(y)) = (u8::try_from(across >> 8), u8::try_from(down >> 8)) {
                if x < width && y < height {
                    let addr = sprite.pattern_address(x, y, linear);
                    let [byte, _] = self.sample_obj_pattern(addr, false).to_le_bytes();
                    let raw = if depth8 {
                        byte
                    } else {
                        (byte >> ((x & 1) * 4)) & 15
                    };
                    self.plot_object(sprite, pos, raw);
                }
            }
            across += pa;
            down += pc;
        }
        draw.pos = end;
        (end < box_width).then_some(draw)
    }

    fn evaluate_slot(&self, engine: &mut ObjEngine) -> bool {
        if engine.overlap {
            engine.overlap = false;
        } else if engine.hold != 0 {
            engine.hold -= 1;
            return false;
        }

        if let Some(mut pending) = engine.pending {
            if engine.matrix_cells_due == 0 {
                pending.attr2 = halfword(&self.oam, (u32::from(engine.next_entry) - 1) * 8 + 4);
                if pending.affine() {
                    engine.matrix_cells_due = 4;
                    engine.pending = Some(pending);
                    return true;
                }
            } else {
                let j = 4 - engine.matrix_cells_due;
                let addr = pending.matrix_addr() + 8 * u32::from(j);
                pending.matrix[usize::from(j)] =
                    i16::from_le_bytes(halfword_bytes(&self.oam, addr));
                engine.matrix_cells_due -= 1;
                if engine.matrix_cells_due != 0 {
                    engine.pending = Some(pending);
                    return true;
                }
            }
            engine.start_draw(pending);
        } else if engine.next_entry < 128 {
            let attrs = self.attributes(u32::from(engine.next_entry) * 8);
            engine.next_entry += 1;
            engine.pending = attrs.active_on(engine.target).then_some(attrs);
        } else {
            return false;
        }
        true
    }

    fn draw_slot(&mut self, draw: Draw, line: u8) -> Option<Draw> {
        if draw.delay {
            return draw.next();
        }
        let sprite = draw.sprite;
        if let Some((x, y)) = sprite.texel_coords(draw.pos, line, self.state.compose.obj_sample_y) {
            let depth8 = sprite.depth8();
            let affine = sprite.affine();
            let addr = sprite.pattern_address(x, y, self.state.base.regs[0] & 0x40 != 0);
            let addr = if depth8 && !affine { addr & !1 } else { addr };
            let word = self.sample_obj_pattern(addr, depth8 && !affine);
            let [lo, hi] = word.to_le_bytes();
            let (first, second) = if depth8 { (lo, hi) } else { (lo & 15, lo >> 4) };
            let (first, second) = if x & 1 != 0 && !affine {
                (second, first)
            } else if x & 1 != 0 && !depth8 {
                (second, 0)
            } else {
                (first, second)
            };
            self.plot_object(sprite, draw.pos, first);
            if !affine {
                self.plot_object(sprite, draw.pos + 1, second);
            }
        }
        draw.next()
    }

    fn plot_object(&mut self, sprite: SpriteView, pos: u8, raw: u8) {
        let x = sprite.x() + i16::from(pos);
        let Some(pixel) = usize::try_from(x)
            .ok()
            .and_then(|x| self.state.base.obj_next.get_mut(x))
        else {
            return;
        };
        if sprite.mode() == 2 {
            pixel.window |= raw != 0;
            return;
        }
        let attr2_hi = sprite.attr2.to_le_bytes()[1];
        let priority = (attr2_hi >> 2) & 3;
        if priority < pixel.priority || pixel.index == 0 {
            pixel.priority = priority;
            pixel.mosaic = sprite.attr0 & 0x1000 != 0;
            if raw != 0 {
                let bank = if sprite.depth8() { 0 } else { attr2_hi & 0xf0 };
                pixel.index = bank | raw;
                pixel.alpha = sprite.mode() == 1;
            }
        }
    }
}

impl Draw {
    fn next(mut self) -> Option<Self> {
        if self.delay {
            self.delay = false;
        } else {
            self.pos += if self.sprite.affine() { 1 } else { 2 };
        }
        (self.pos < self.sprite.bounds().0).then_some(self)
    }
}

impl ObjEngine {
    /// Engine at OAM entry 0 with nothing fetched or drawn. Every line start
    /// builds the engine from this state.
    pub(super) const IDLE: Self = Self {
        target: 0,
        free: false,
        next_entry: 0,
        pending: None,
        matrix_cells_due: 0,
        overlap: false,
        hold: 0,
        draw: None,
    };

    fn budget(self) -> u16 {
        if self.free { 964 } else { 1232 }
    }

    /// Slots on which the evaluator does nothing. Unlimited after the last
    /// entry.
    fn held_slots(&self) -> u16 {
        if self.overlap {
            0
        } else if self.hold != 0 {
            u16::from(self.hold)
        } else if self.pending.is_none() && self.next_entry >= 128 {
            u16::MAX
        } else {
            0
        }
    }

    fn start_draw(&mut self, sprite: SpriteView) {
        let affine = sprite.affine();
        let clipped = u8::try_from((-sprite.x()).max(0)).unwrap_or(u8::MAX);
        let pos = if affine { clipped } else { clipped & !1 };
        let width = sprite.bounds().0;
        debug_assert!(pos < width);
        let remaining = width.saturating_sub(pos);
        self.pending = None;
        self.overlap = true;
        self.hold = if affine {
            remaining.saturating_sub(1)
        } else {
            (remaining / 2).saturating_sub(2)
        };
        self.draw = Some(Draw {
            sprite,
            pos,
            delay: affine,
        });
    }

    pub(super) fn valid(&self) -> bool {
        self.pending.is_none_or(|sprite| {
            self.next_entry > 0
                && sprite.active_on(self.target)
                && (self.matrix_cells_due == 0 || sprite.affine())
        }) && (self.pending.is_some() || self.matrix_cells_due == 0)
            && self.draw.is_none_or(|draw| {
                draw.sprite.active_on(self.target)
                    && draw.pos < draw.sprite.bounds().0
                    && (draw.sprite.affine() || draw.pos & 1 == 0)
            })
    }
}
