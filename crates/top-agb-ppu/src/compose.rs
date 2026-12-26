// SPDX-License-Identifier: MPL-2.0
//! Output-position window masks, mosaic, layer selection and two palette phases.
//!
//! **Proved.** With one text layer, no OBJ, windows or effects and unit
//! mosaic at phase zero, [`AgbPpu::select_layers`] and [`AgbPpu::finish_pixel`]
//! reduce to a palette lookup. Text zero selects the backdrop, also palette
//! index zero. Keep the even color and green swap, then run the last pixel
//! through both slots to leave all latches. Other spans use the general
//! compositor. Single-cycle advancement always uses the individual slots.
//! Window coverage can be cleared in bulk when both horizontal comparators
//! have equal zero endpoints and their flags are already clear.

use top_state::pod_struct;
use top_time::gba::MasterCycle;

use crate::{
    AgbPpu, WIDTH,
    affine::{is_affine, is_text},
    obj::ObjPixel,
    ports::AgbPixelSink,
};

#[derive(Clone, Copy)]
pub(super) struct Color {
    // 0 is transparent, 1..=512 select palette entries 0..=511, and bit
    // 16 marks a direct color, which retains all 16 bits until effects.
    code: u32,
}

pod_struct!(Color { 1 => code: u32 });

impl Color {
    /// Code zero, the pixel of a line buffer that nothing has drawn.
    pub(super) const TRANSPARENT: Self = Self { code: 0 };

    pub(super) const fn bg(index: u8) -> Self {
        Self {
            code: if index == 0 { 0 } else { index as u32 + 1 },
        }
    }

    pub(super) fn direct(word: u16) -> Self {
        Self {
            code: 0x1_0000 | u32::from(word),
        }
    }

    pub(super) fn valid(self) -> bool {
        self.code <= 512 || (0x1_0000..=0x1_ffff).contains(&self.code)
    }

    fn sample(self, ppu: &mut AgbPpu) -> u16 {
        let [lo, hi, ..] = self.code.to_le_bytes();
        let data = u16::from_le_bytes([lo, hi]);
        if self.code & 0x1_0000 == 0 {
            ppu.sample_palette(data - 1)
        } else {
            data
        }
    }
}

#[derive(Clone, Copy)]
struct Layer {
    color: Color,
    id: u8,
    priority: u8,
    alpha: bool,
}

impl Layer {
    /// Palette entry 0, behind every background and object.
    const BACKDROP: Self = Self {
        color: Color { code: 1 },
        id: 5,
        priority: 4,
        alpha: false,
    };
}

pod_struct!(Layer {
    1 => color: Color,
    2 => id: u8 => 0..6,
    3 => priority: u8 => 0..5,
    4 => alpha: bool,
});

#[derive(Clone, Copy)]
struct Mix {
    layers: [Layer; 2],
    window: u8,
    blank: bool,
}

pod_struct!(Mix {
    1 => layers: [Layer; 2],
    2 => window: u8 => 0..5,
    3 => blank: bool,
});

impl Mix {
    /// Backdrop only, before any layer of the pixel is found.
    const BACKDROP: Self = Self {
        layers: [Layer::BACKDROP; 2],
        window: 0,
        blank: false,
    };

    fn add(&mut self, layer: Layer) {
        if layer.color.code == 0 {
            return;
        }
        let [top, under] = &mut self.layers;
        if layer.priority < top.priority {
            *under = *top;
            *top = layer;
        } else if layer.priority < under.priority {
            *under = layer;
        }
    }
}

#[derive(Clone, Copy)]
pub(super) struct Composition {
    pub(super) bg_y: u8,
    pub(super) obj_y: u8,
    pub(super) obj_sample_y: u8,
    bg_x: u8,
    obj_x: u8,
    obj_latch: ObjPixel,
    // Bits 0 and 1 belong to WIN0 and WIN1.
    horizontal: u8,
    vertical: u8,
    coverage: [u8; WIDTH],
    mix: Mix,
}

impl Default for Composition {
    fn default() -> Self {
        Self {
            bg_y: 0,
            obj_y: 0,
            obj_sample_y: 0,
            bg_x: 0,
            obj_x: 0,
            obj_latch: ObjPixel::default(),
            horizontal: 0,
            vertical: 0,
            coverage: [0; WIDTH],
            mix: Mix::BACKDROP,
        }
    }
}

pod_struct!(Composition {
    1 => bg_y: u8 => 0..16,
    2 => obj_y: u8 => 0..16,
    3 => obj_sample_y: u8 => 0..16,
    4 => bg_x: u8 => 0..16,
    5 => obj_x: u8 => 0..16,
    6 => obj_latch: ObjPixel,
    7 => horizontal: u8 => 0..4,
    8 => vertical: u8 => 0..4,
    9 => coverage: [u8; WIDTH],
    10 => mix: Mix,
});

/// Composition state carried from pixel to pixel.
struct Phases {
    obj_latch: ObjPixel,
    bg_x: u8,
    obj_x: u8,
    even_color: u16,
}

impl Phases {
    fn emit(&mut self, x: usize, color: u16, swap: bool, pair: &mut impl FnMut(u16, [u16; 2])) {
        if x & 1 == 0 {
            self.even_color = color;
        } else {
            let x = u16::try_from(x).unwrap_or_default();
            pair(x, green_swap(self.even_color, color, swap));
        }
    }
}

#[derive(Clone, Copy, Default)]
struct Background {
    id: u8,
    priority: u8,
    mosaic: bool,
    text: bool,
}

/// Register decode shared by the composition slots until the next write or
/// raster edge.
pub(super) struct Compositor {
    blank: bool,
    objects: bool,
    /// Displayed layers, foremost first.
    backgrounds: [Background; 4],
    count: usize,
    /// Horizontal BG and OBJ mosaic sizes.
    mosaic: [u8; 2],
}

impl Compositor {
    pub(super) fn new(ppu: &AgbPpu) -> Self {
        let mode = ppu.video_mode();
        let mut backgrounds = [Background::default(); 4];
        let mut count = 0;
        for bg in 0..4_u8 {
            let index = usize::from(bg);
            let text = is_text(mode, index);
            if ppu.enabled(0x100 << bg) && (text || is_affine(mode, index)) {
                let [control, _] = ppu.state.base.regs[4 + index].to_le_bytes();
                let layer = Background {
                    id: bg,
                    priority: control & 3,
                    mosaic: control & 0x40 != 0,
                    text,
                };
                let at = backgrounds[..count]
                    .iter()
                    .position(|other| other.priority > layer.priority)
                    .unwrap_or(count);
                backgrounds.copy_within(at..count, at + 1);
                backgrounds[at] = layer;
                count += 1;
            }
        }
        Self {
            blank: ppu.forced_blank(),
            objects: ppu.enabled(0x1000),
            backgrounds,
            count,
            mosaic: [ppu.mosaic_dimension(0), ppu.mosaic_dimension(8)],
        }
    }
}

impl Composition {
    pub(super) fn valid(&self) -> bool {
        self.mix
            .layers
            .iter()
            .all(|layer| layer.color.valid() && layer.color.code != 0)
    }
}

impl AgbPpu {
    pub(super) fn mosaic_dimension(&self, shift: u8) -> u8 {
        ((self.state.base.regs[38] >> shift).to_le_bytes()[0] & 15) + 1
    }

    pub(super) fn begin_window_line(&mut self, line: u8) {
        let regs = &self.state.base.regs;
        self.state.compose.vertical =
            window_flags(self.state.compose.vertical, [regs[34], regs[35]], line);
        self.state.compose.bg_x = 0;
        self.state.compose.obj_x = 0;
    }

    pub(super) fn window_slot(&mut self, cycle: u16) {
        self.window_span(cycle, cycle);
    }

    /// Run the horizontal comparators of cycles `first..=last`.
    pub(super) fn window_span(&mut self, first: u16, last: u16) {
        let bounds = [self.state.base.regs[32], self.state.base.regs[33]];
        let compose = &mut self.state.compose;
        if first < last && bounds == [0; 2] && compose.horizontal == 0 {
            let start = usize::from(first.div_ceil(4)).min(WIDTH);
            let end = usize::from(last / 4 + 1).min(WIDTH);
            compose.coverage[start..end].fill(0);
            return;
        }
        for x in first.div_ceil(4)..(last / 4 + 1).min(256) {
            let x = x.to_le_bytes()[0];
            compose.horizontal = window_flags(compose.horizontal, bounds, x);
            if let Some(coverage) = compose.coverage.get_mut(usize::from(x)) {
                *coverage = compose.horizontal & compose.vertical;
            }
        }
    }

    pub(super) fn end_mosaic_line(&mut self) {
        let height = self.mosaic_dimension(4);
        let y = &mut self.state.compose.bg_y;
        match self.state.base.line {
            0..=158 => *y = next_phase(*y, height),
            159 => *y = 0,
            _ => {}
        }
    }

    pub(super) fn advance_obj_y(&mut self, target: u8) {
        let height = self.mosaic_dimension(12);
        let y = &mut self.state.compose.obj_y;
        *y = if target >= 159 {
            0
        } else {
            next_phase(*y, height)
        };
    }

    pub(super) fn composition_slot(
        &mut self,
        cycle: u16,
        at: MasterCycle,
        compositor: &Compositor,
        out: &mut impl AgbPixelSink,
    ) {
        match cycle {
            // Top palette sample, labelled f and settled at f+1.
            47..=1003 if cycle & 3 == 3 => {
                self.select_layers(usize::from((cycle - 47) / 4), compositor);
            }
            // Effect and optional second palette sample, f+2 settled at f+3.
            49..=1005 if cycle & 3 == 1 => {
                self.finish_pixel((cycle - 49) / 4, at, compositor, out);
            }
            _ => {}
        }
    }

    /// Both slots of the whole pixels `first..=last`. The cycle count of the
    /// line's start is `edge`. Same result as the single slots.
    pub(super) fn composition_run(
        &mut self,
        first: u16,
        last: u16,
        edge: u64,
        compositor: &Compositor,
        out: &mut impl AgbPixelSink,
    ) {
        let at = |x: u16| MasterCycle(edge.wrapping_add(u64::from(49 + 4 * x)));
        if !compositor.blank {
            let last = usize::from(last);
            let done = self.compose_pixels(usize::from(first)..last, compositor, |x, pair| {
                let y = u16::from(self.state.base.line);
                out.pixel(at(x), x - 1, y, pair[0]);
                out.pixel(at(x), x, y, pair[1]);
            });
            let compose = &mut self.state.compose;
            (compose.obj_latch, compose.bg_x, compose.obj_x) =
                (done.obj_latch, done.bg_x, done.obj_x);
            self.state.base.even_color = done.even_color;
        }
        // The last pixel leaves the latches of both slots.
        let first = if compositor.blank { first } else { last };
        for x in first..=last {
            self.select_layers(usize::from(x), compositor);
            self.finish_pixel(x, at(x), compositor, out);
        }
    }

    fn compose_text(
        &self,
        range: core::ops::Range<usize>,
        compositor: &Compositor,
        phases: &mut Phases,
        pair: &mut impl FnMut(u16, [u16; 2]),
    ) -> bool {
        let regs = &self.state.base.regs;
        let [bg] = &compositor.backgrounds[..compositor.count] else {
            return false;
        };
        if !bg.text
            || compositor.objects
            || regs[0] >> 13 != 0
            || regs[40] & 0xc0 != 0
            || compositor.mosaic != [1, 1]
            || phases.bg_x != 0
            || phases.obj_x != 0
        {
            return false;
        }
        let pixels = &self.state.base.text[usize::from(bg.id)].pixels;
        let palette = self.palette.bytes();
        let swap = regs[1] & 1 != 0;
        // At phase zero every pixel replaces the object latch, including
        // the final pixel that composition_run handles in the model.
        for x in range {
            let i = 2 * usize::from(pixels[x]);
            let color = u16::from_le_bytes([palette[i], palette[i + 1]]);
            phases.emit(x, color & 0x7fff, swap, pair);
        }
        true
    }

    /// Compose pixels without the layer latches in between.
    fn compose_pixels(
        &self,
        range: core::ops::Range<usize>,
        compositor: &Compositor,
        mut pair: impl FnMut(u16, [u16; 2]),
    ) -> Phases {
        let regs = &self.state.base.regs;
        let effects = [regs[40], regs[41], regs[42]];
        let effect = (effects[0] >> 6) & 3;
        let swap = regs[1] & 1 != 0;
        let palette = self.palette.bytes();
        let sample = |color: Color| {
            let [lo, hi, direct, _] = color.code.to_le_bytes();
            let data = u16::from_le_bytes([lo, hi]);
            if direct == 0 {
                let at = 2 * usize::from(data - 1);
                u16::from_le_bytes([palette[at], palette[at + 1]])
            } else {
                data
            }
        };
        let compose = &self.state.compose;
        let mut phases = Phases {
            obj_latch: compose.obj_latch,
            bg_x: compose.bg_x,
            obj_x: compose.obj_x,
            even_color: self.state.base.even_color,
        };
        if self.compose_text(range.clone(), compositor, &mut phases, &mut pair) {
            return phases;
        }
        let backgrounds = &compositor.backgrounds[..compositor.count];
        for x in range {
            let obj = mosaic_object(
                phases.obj_latch,
                self.state.base.obj_display[x],
                phases.obj_x,
            );
            phases.obj_latch = obj;
            let window = self.window_at(x, compositor.objects);
            let mask = self.window_mask(window);

            // The two foremost layers, or one if nothing can blend with it.
            let mut object =
                (obj.index != 0 && compositor.objects && mask & 0x10 != 0).then(|| Layer {
                    color: Color {
                        code: 257 + u32::from(obj.index),
                    },
                    id: 4,
                    priority: obj.priority,
                    alpha: obj.alpha,
                });
            let mut mix = Mix {
                window,
                ..Mix::BACKDROP
            };
            let mut found = 0;
            let wanted = if effect == 1 || obj.alpha { 2 } else { 1 };
            for bg in backgrounds {
                if let Some(layer) = object.take_if(|layer| layer.priority <= bg.priority) {
                    mix.layers[found] = layer;
                    found += 1;
                    if found == wanted {
                        break;
                    }
                }
                if mask & (1 << bg.id) == 0 {
                    continue;
                }
                let color = self.background_at(*bg, x, phases.bg_x);
                if color.code != 0 {
                    mix.layers[found] = Layer {
                        color,
                        id: bg.id,
                        priority: bg.priority,
                        alpha: false,
                    };
                    found += 1;
                    if found == wanted {
                        break;
                    }
                }
            }
            if let Some(layer) = object.filter(|_| found < wanted) {
                mix.layers[found] = layer;
            }

            let top = sample(mix.layers[0].color);
            let color = if effect == 0 && !mix.layers[0].alpha {
                top & 0x7fff
            } else {
                apply_effect(mix, top, mask, effects, sample)
            };
            let [bg_width, obj_width] = compositor.mosaic;
            phases.bg_x = next_phase(phases.bg_x, bg_width);
            phases.obj_x = next_phase(phases.obj_x, obj_width);
            phases.emit(x, color, swap, &mut pair);
        }
        phases
    }

    fn select_layers(&mut self, x: usize, compositor: &Compositor) {
        let obj = self.mosaic_object(x);
        if compositor.blank {
            self.state.compose.mix.blank = true;
            self.state.base.top_color = 0x7fff;
            return;
        }

        let mix = self.layers_at(x, obj, 0x1f, self.state.compose.bg_x, compositor);
        self.state.compose.mix = mix;
        self.state.base.top_color = mix.layers[0].color.sample(self);
    }

    fn layers_at(
        &self,
        x: usize,
        obj: ObjPixel,
        visibility: u8,
        bg_phase: u8,
        compositor: &Compositor,
    ) -> Mix {
        let window = self.window_at(x, compositor.objects);
        let mask = self.window_mask(window) & visibility;
        let mut mix = Mix {
            window,
            ..Mix::BACKDROP
        };
        if obj.index != 0 && compositor.objects && mask & 0x10 != 0 {
            mix.add(Layer {
                color: Color {
                    code: 257 + u32::from(obj.index),
                },
                id: 4,
                priority: obj.priority,
                alpha: obj.alpha,
            });
        }
        for bg in &compositor.backgrounds[..compositor.count] {
            // The rest are no closer than the two layers already found.
            if bg.priority >= mix.layers[1].priority {
                break;
            }
            if mask & (1 << bg.id) != 0 {
                mix.add(Layer {
                    color: self.background_at(*bg, x, bg_phase),
                    id: bg.id,
                    priority: bg.priority,
                    alpha: false,
                });
            }
        }
        mix
    }

    fn background_at(&self, bg: Background, x: usize, phase: u8) -> Color {
        let phase = if bg.mosaic { phase } else { 0 };
        let Some(src) = x.checked_sub(usize::from(phase)) else {
            return Color::TRANSPARENT;
        };
        let index = usize::from(bg.id);
        if bg.text {
            Color::bg(self.state.base.text[index].pixels[src])
        } else {
            self.state.affine[index - 2].pixels[src]
        }
    }

    fn mosaic_object(&mut self, x: usize) -> ObjPixel {
        let compose = &mut self.state.compose;
        compose.obj_latch = mosaic_object(
            compose.obj_latch,
            self.state.base.obj_display[x],
            compose.obj_x,
        );
        compose.obj_latch
    }

    fn window_at(&self, x: usize, objects: bool) -> u8 {
        let enabled = self.state.base.regs[0] >> 13;
        let rectangles = enabled.to_le_bytes()[0] & self.state.compose.coverage[x];
        if rectangles & 1 != 0 {
            0
        } else if rectangles & 2 != 0 {
            1
        } else if enabled & 4 != 0 && objects && self.state.base.obj_display[x].window {
            3
        } else if enabled == 0 {
            4
        } else {
            2
        }
    }

    fn window_mask(&self, group: u8) -> u8 {
        let regs = &self.state.base.regs;
        match group {
            0 => regs[36].to_le_bytes()[0],
            1 => regs[36].to_le_bytes()[1],
            2 => regs[37].to_le_bytes()[0],
            3 => regs[37].to_le_bytes()[1],
            _ => 0x3f,
        }
    }

    fn finish_pixel(
        &mut self,
        x: u16,
        at: MasterCycle,
        compositor: &Compositor,
        out: &mut impl AgbPixelSink,
    ) {
        let color = self.effect();
        let [bg_width, obj_width] = compositor.mosaic;
        let compose = &mut self.state.compose;
        compose.bg_x = next_phase(compose.bg_x, bg_width);
        compose.obj_x = next_phase(compose.obj_x, obj_width);

        if x & 1 == 0 {
            self.state.base.even_color = color;
        } else {
            let y = u16::from(self.state.base.line);
            let swap = self.state.base.regs[1] & 1 != 0;
            let [even, odd] = green_swap(self.state.base.even_color, color, swap);
            out.pixel(at, x - 1, y, even);
            out.pixel(at, x, y, odd);
        }
    }

    fn effect(&mut self) -> u16 {
        let mix = self.state.compose.mix;
        let color = self.state.base.top_color;
        if mix.blank {
            return color & 0x7fff;
        }
        let regs = &self.state.base.regs;
        apply_effect(
            mix,
            color,
            self.window_mask(mix.window),
            [regs[40], regs[41], regs[42]],
            |under| under.sample(self),
        )
    }

    /// Recompose settled pixels of the visible line from the current fetch
    /// buffers and palette. Visibility applies only to this preview.
    #[must_use]
    pub fn preview_line(&self, visibility: u8) -> [Option<u16>; WIDTH] {
        let (line, cycle) = self.raster();
        let mut latch = ObjPixel::default();
        let bg_width = usize::from(self.mosaic_dimension(0));
        let obj_width = usize::from(self.mosaic_dimension(8));
        let regs = &self.state.base.regs;
        let compositor = Compositor::new(self);
        let sample = |color: Color| {
            let code = color.code;
            let [lo, hi, ..] = code.to_le_bytes();
            if code >= 0x1_0000 {
                u16::from_le_bytes([lo, hi])
            } else {
                let index = code - 1;
                self.palette_color(index >= 256, index.to_le_bytes()[0])
            }
        };
        core::array::from_fn(|x| {
            if line >= crate::HEIGHT || usize::from(cycle) < 49 + 4 * x {
                return None;
            }
            if self.forced_blank() {
                return Some(0x7fff);
            }
            latch = mosaic_object(
                latch,
                self.state.base.obj_display[x],
                u8::try_from(x % obj_width).unwrap_or_default(),
            );
            let mix = self.layers_at(
                x,
                latch,
                visibility,
                u8::try_from(x % bg_width).unwrap_or_default(),
                &compositor,
            );
            Some(apply_effect(
                mix,
                sample(mix.layers[0].color),
                self.window_mask(mix.window),
                [regs[40], regs[41], regs[42]],
                sample,
            ))
        })
    }

    /// Window rectangle geometry and the sampled OBJ window on the current line.
    #[must_use]
    pub fn preview_window(&self, x: u8, y: u8) -> u8 {
        let regs = &self.state.base.regs;
        let enabled = regs[0] >> 13;
        for i in 0..2 {
            if enabled & (1 << i) != 0 && in_window(regs[32 + i], x) && in_window(regs[34 + i], y) {
                return u8::try_from(i).unwrap_or_default();
            }
        }
        if enabled & 4 != 0
            && y == self.raster().0
            && self.enabled(0x1000)
            && self
                .state
                .base
                .obj_display
                .get(usize::from(x))
                .is_some_and(|obj| obj.window)
        {
            3
        } else if enabled == 0 {
            4
        } else {
            2
        }
    }
}

fn green_swap(even: u16, odd: u16, swap: bool) -> [u16; 2] {
    if swap {
        [
            (even & !0x3e0) | (odd & 0x3e0),
            (odd & !0x3e0) | (even & 0x3e0),
        ]
    } else {
        [even, odd]
    }
}

fn in_window(bounds: u16, position: u8) -> bool {
    let [end, start] = bounds.to_le_bytes();
    if start <= end {
        (start..end).contains(&position)
    } else {
        position >= start || position < end
    }
}

fn mosaic_object(latch: ObjPixel, current: ObjPixel, phase: u8) -> ObjPixel {
    if phase == 0 || !current.mosaic || !latch.mosaic || current.priority < latch.priority {
        current
    } else {
        latch
    }
}

fn apply_effect(
    mix: Mix,
    color: u16,
    mask: u8,
    [control, alpha, brightness]: [u16; 3],
    sample: impl FnOnce(Color) -> u16,
) -> u16 {
    let [top, under] = mix.layers;
    let effect = (control >> 6) & 3;
    let top_target = control & (1 << top.id) != 0;
    let under_target = control & (0x100 << under.id) != 0;
    let enabled = mask & 0x20 != 0 && top_target;
    if under_target && (top.alpha || (enabled && effect == 1)) {
        let second = sample(under.color);
        let [a, b] = alpha.to_le_bytes().map(coefficient);
        mix_components(color, second, |v, w, max| {
            ((v * a + w * b + 8) / 16).min(max)
        })
    } else if enabled && effect >= 2 {
        let y = coefficient(brightness.to_le_bytes()[0]);
        mix_components(color, 0, |v, _, max| {
            if effect == 2 {
                v + ((max - v) * y + 8) / 16
            } else {
                v - (v * y + 7) / 16
            }
        })
    } else {
        color & 0x7fff
    }
}

fn window_flags(mut flags: u8, bounds: [u16; 2], position: u8) -> u8 {
    for (i, bound) in bounds.into_iter().enumerate() {
        let [end, start] = bound.to_le_bytes();
        if position == start {
            flags |= 1 << i;
        }
        if position == end {
            flags &= !(1 << i);
        }
    }
    flags
}

pub(super) fn next_phase(phase: u8, size: u8) -> u8 {
    let next = phase + 1;
    if next == size { 0 } else { next & 15 }
}

fn coefficient(value: u8) -> u16 {
    u16::from((value & 31).min(16))
}

fn mix_components(color: u16, second: u16, f: impl Fn(u16, u16, u16) -> u16) -> u16 {
    let red = f(color & 31, second & 31, 31);
    let green = f(
        ((color >> 4) & 0x3e) | (color >> 15),
        ((second >> 4) & 0x3e) | (second >> 15),
        63,
    );
    let blue = f((color >> 10) & 31, (second >> 10) & 31, 31);
    red | ((green >> 1) << 5) | (blue << 10)
}
