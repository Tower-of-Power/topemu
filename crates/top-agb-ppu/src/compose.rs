// SPDX-License-Identifier: MPL-2.0
//! Output-position window masks, mosaic, layer selection and two palette phases.

use top_state::pod_struct;
use top_time::gba::MasterCycle;

use crate::{
    AgbPpu, WIDTH,
    affine::{is_affine, is_text},
    obj::ObjPixel,
    ports::AgbPixelSink,
};

#[derive(Clone, Copy, Default)]
pub(super) struct Color {
    // 0 is transparent, 1..=512 select palette entries 0..=511, and bit
    // 16 marks a direct color, which retains all 16 bits until effects.
    code: u32,
}

pod_struct!(Color { 1 => code: u32 });

impl Color {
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

impl Default for Layer {
    fn default() -> Self {
        Self {
            color: Color { code: 1 },
            id: 5,
            priority: 4,
            alpha: false,
        }
    }
}

pod_struct!(Layer {
    1 => color: Color,
    2 => id: u8 => 0..6,
    3 => priority: u8 => 0..5,
    4 => alpha: bool,
});

#[derive(Clone, Copy, Default)]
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
            mix: Mix::default(),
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
        if cycle & 3 != 0 || cycle >= 1024 {
            return;
        }
        let x = (cycle / 4).to_le_bytes()[0];
        let regs = &self.state.base.regs;
        let compose = &mut self.state.compose;
        compose.horizontal = window_flags(compose.horizontal, [regs[32], regs[33]], x);
        if let Some(coverage) = compose.coverage.get_mut(usize::from(x)) {
            *coverage = compose.horizontal & compose.vertical;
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

    pub(super) fn composition_slot(&mut self, cycle: u16, out: &mut impl AgbPixelSink) {
        match cycle {
            // Top palette sample, labelled f and settled at f+1.
            47..=1003 if cycle & 3 == 3 => self.select_layers(usize::from((cycle - 47) / 4)),
            // Effect and optional second palette sample, f+2 settled at f+3.
            49..=1005 if cycle & 3 == 1 => self.finish_pixel((cycle - 49) / 4, out),
            _ => {}
        }
    }

    fn select_layers(&mut self, x: usize) {
        let obj = self.mosaic_object(x);
        if self.forced_blank() {
            self.state.compose.mix.blank = true;
            self.state.base.top_color = 0x7fff;
            return;
        }

        let mix = self.layers_at(x, obj, 0x1f, self.state.compose.bg_x);
        self.state.compose.mix = mix;
        self.state.base.top_color = mix.layers[0].color.sample(self);
    }

    fn layers_at(&self, x: usize, obj: ObjPixel, visibility: u8, bg_phase: u8) -> Mix {
        let window = self.window_at(x);
        let mask = self.window_mask(window) & visibility;
        let mut mix = Mix {
            window,
            ..Mix::default()
        };
        if obj.index != 0 && self.enabled(0x1000) && mask & 0x10 != 0 {
            mix.add(Layer {
                color: Color {
                    code: 257 + u32::from(obj.index),
                },
                id: 4,
                priority: obj.priority,
                alpha: obj.alpha,
            });
        }
        for bg in 0..4_u8 {
            if self.enabled(0x100 << bg) && mask & (1 << bg) != 0 {
                let (color, priority) = self.background_at(usize::from(bg), x, bg_phase);
                mix.add(Layer {
                    color,
                    id: bg,
                    priority,
                    alpha: false,
                });
            }
        }
        mix
    }

    fn background_at(&self, bg: usize, x: usize, phase: u8) -> (Color, u8) {
        let control = self.state.base.regs[4 + bg];
        let priority = control.to_le_bytes()[0] & 3;
        let phase = if control & 0x40 != 0 { phase } else { 0 };
        let Some(src) = x.checked_sub(usize::from(phase)) else {
            return (Color::default(), priority);
        };
        let mode = self.video_mode();
        let color = if is_text(mode, bg) {
            Color::bg(self.state.base.text[bg].pixels[src])
        } else if is_affine(mode, bg) {
            self.state.affine[bg - 2].pixels[src]
        } else {
            Color::default()
        };
        (color, priority)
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

    fn window_at(&self, x: usize) -> u8 {
        let enabled = self.state.base.regs[0] >> 13;
        let rectangles = enabled.to_le_bytes()[0] & self.state.compose.coverage[x];
        if rectangles & 1 != 0 {
            0
        } else if rectangles & 2 != 0 {
            1
        } else if enabled & 4 != 0 && self.enabled(0x1000) && self.state.base.obj_display[x].window
        {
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

    fn finish_pixel(&mut self, x: u16, out: &mut impl AgbPixelSink) {
        let color = self.effect();
        let bg_width = self.mosaic_dimension(0);
        let obj_width = self.mosaic_dimension(8);
        let compose = &mut self.state.compose;
        compose.bg_x = next_phase(compose.bg_x, bg_width);
        compose.obj_x = next_phase(compose.obj_x, obj_width);

        if x & 1 == 0 {
            self.state.base.even_color = color;
        } else {
            let at = MasterCycle(self.state.base.at);
            let y = u16::from(self.state.base.line);
            let even = self.state.base.even_color;
            let (even, odd) = if self.state.base.regs[1] & 1 != 0 {
                (
                    (even & !0x3e0) | (color & 0x3e0),
                    (color & !0x3e0) | (even & 0x3e0),
                )
            } else {
                (even, color)
            };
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
