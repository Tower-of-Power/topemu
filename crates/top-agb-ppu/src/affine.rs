// SPDX-License-Identifier: MPL-2.0
//! Affine origin latches and independent map, pattern and bitmap slots.
//!
//! **Proved.** [`AgbPpu::affine_dots`] groups complete tiled dots by layer
//! when no other BG slots intervene. The map address wraps to 16 bits and
//! the largest pattern address is 0xc000 + 255 * 64 + 63. Both always read
//! VRAM, never a previous BG latch. Only the last dot's samples can survive,
//! so run that dot through [`AgbPpu::affine_map`] and
//! [`AgbPpu::affine_pattern`] in BG3, BG2 order. Partial dots, mixed text
//! and single cycles keep [`AgbPpu::affine_fetch`].

use top_state::pod_struct;

use crate::{
    AgbPpu, HEIGHT, WIDTH,
    compose::{Color, next_phase},
};

#[derive(Clone, Copy)]
pub(super) struct AffineBg {
    origin: [i32; 2],
    current: [i32; 2],
    reload: u8,
    packet: Option<MapSample>,
    pub(super) pixels: [Color; WIDTH],
}

impl Default for AffineBg {
    fn default() -> Self {
        Self {
            origin: [0; 2],
            current: [0; 2],
            reload: 3,
            packet: None,
            pixels: [Color::TRANSPARENT; WIDTH],
        }
    }
}

pod_struct!(AffineBg {
    1 => origin: [i32; 2],
    2 => current: [i32; 2],
    3 => reload: u8 => 0..4,
    4 => packet: Option<MapSample>,
    5 => pixels: [Color; WIDTH],
});

#[derive(Clone, Copy, Default)]
struct MapSample {
    tile: u8,
    texel: u8,
    in_bounds: bool,
}

pod_struct!(MapSample {
    1 => tile: u8,
    2 => texel: u8 => 0..64,
    3 => in_bounds: bool,
});

pub(super) fn is_text(mode: u8, bg: usize) -> bool {
    mode == 0 || (mode == 1 && bg < 2)
}

pub(super) fn is_affine(mode: u8, bg: usize) -> bool {
    mode == 2 && bg >= 2 || (1..=5).contains(&mode) && bg == 2
}

impl AffineBg {
    pub(super) fn valid(&self) -> bool {
        self.reload < 4
            && self.packet.is_none_or(|packet| packet.texel < 64)
            && self.pixels.iter().all(|color| color.valid())
    }
}

impl AgbPpu {
    pub(super) fn mark_reference_write(&mut self, reg: u16) {
        let local = reg & 15;
        if (0x20..0x40).contains(&reg) && local >= 8 {
            let layer = usize::from((reg - 0x20) / 16);
            self.state.affine[layer].reload |= 1 << ((local - 8) / 4);
        }
    }

    pub(super) fn begin_affine_line(&mut self) {
        for (layer, affine) in self.state.affine.iter_mut().enumerate() {
            for axis in 0..2 {
                if self.state.base.line == 0 || affine.reload & (1 << axis) != 0 {
                    let reg = 20 + 8 * layer + 2 * axis;
                    let raw = u32::from(self.state.base.regs[reg])
                        | (u32::from(self.state.base.regs[reg + 1]) << 16);
                    affine.origin[axis] = i32::from_ne_bytes((raw << 4).to_ne_bytes()) >> 4;
                }
            }
            affine.reload = 0;
            affine.current = affine.origin;
            affine.packet = None;
            affine.pixels.fill(Color::TRANSPARENT);
        }
    }

    pub(super) fn end_affine_line(&mut self) {
        if self.state.base.line >= HEIGHT {
            return;
        }
        let mode = self.video_mode();
        let phase = self.state.compose.bg_y;
        let height = self.mosaic_dimension(4);
        for bg in 2..4 {
            if !is_affine(mode, bg) || !self.enabled(0x100 << bg) {
                continue;
            }
            let mut rows = 1;
            if self.state.base.regs[4 + bg] & 0x40 != 0 {
                if next_phase(phase, height) != 0 {
                    continue;
                }
                rows = i32::from(height);
            }
            let layer = bg - 2;
            let affine = &mut self.state.affine[layer];
            for axis in 0..2 {
                let reg = self.state.base.regs[17 + 8 * layer + 2 * axis];
                let step = i32::from(i16::from_le_bytes(reg.to_le_bytes()));
                affine.origin[axis] = affine.origin[axis].wrapping_add(step * rows);
            }
        }
    }

    pub(super) fn affine_slot(&mut self, cycle: u16) {
        let mode = self.video_mode();
        let bg = if cycle & 2 == 0 { 3 } else { 2 };
        if is_affine(mode, bg) && self.enabled(0x100 << bg) {
            self.affine_fetch(mode, bg, cycle);
        }
    }

    /// One slot of an enabled affine or bitmap layer.
    pub(super) fn affine_fetch(&mut self, mode: u8, bg: usize, cycle: u16) {
        if !(32..=1006).contains(&cycle) {
            return;
        }
        let x = usize::from((cycle - 32) / 4);
        let layer = bg - 2;
        if mode >= 3 {
            if cycle & 1 != 0 {
                let point = self.step_affine(layer);
                let pixel = self.bitmap_pixel(mode, point);
                if x < WIDTH {
                    self.state.affine[layer].pixels[x] = pixel;
                }
            }
        } else if cycle & 1 == 0 {
            self.affine_map(layer);
        } else {
            let pixel = self.affine_pattern(layer);
            if x < WIDTH {
                self.state.affine[layer].pixels[x] = pixel;
            }
        }
    }

    /// The four slots of whole dots `first..=last`, dot `n` being cycles
    /// `4n` to `4n + 3`, for the tiled layers enabled in `on` (BG3, BG2).
    /// Dot 251 is cut short by HBlank and belongs to the per-cycle path.
    pub(super) fn affine_dots(&mut self, on: [bool; 2], first: u16, last: u16) {
        let (first, last) = (first.max(8), last.min(250));
        if first > last {
            return;
        }
        for (slot, layer) in [(0, 1), (1, 0)] {
            if !on[slot] {
                continue;
            }
            let control = self.state.base.regs[6 + layer];
            let vram = self.vram.bytes();
            let step = self.affine_delta(layer);
            let affine = &mut self.state.affine[layer];
            for dot in first..last {
                let point = advance(&mut affine.current, step);
                let x = usize::from(dot - 8);
                if x < WIDTH {
                    let (addr, texel, visible) = map_point(control, point);
                    let tile = vram[usize::from(addr)];
                    let index = vram[pattern_address(control, tile, texel) as usize];
                    affine.pixels[x] = Color::bg(if visible { index } else { 0 });
                }
            }
            self.affine_map(layer);
            let pixel = self.affine_pattern(layer);
            let x = usize::from(last - 8);
            if x < WIDTH {
                self.state.affine[layer].pixels[x] = pixel;
            }
        }
    }

    fn affine_delta(&self, layer: usize) -> [i32; 2] {
        core::array::from_fn(|axis| {
            let reg = self.state.base.regs[16 + 8 * layer + 2 * axis];
            i32::from(i16::from_le_bytes(reg.to_le_bytes()))
        })
    }

    fn step_affine(&mut self, layer: usize) -> [i32; 2] {
        let step = self.affine_delta(layer);
        advance(&mut self.state.affine[layer].current, step)
    }

    fn affine_map(&mut self, layer: usize) {
        let control = self.state.base.regs[6 + layer];
        let (addr, texel, in_bounds) = map_point(control, self.step_affine(layer));
        let tile = self.sample_bg_byte(u32::from(addr));
        self.state.affine[layer].packet = Some(MapSample {
            tile,
            texel,
            in_bounds,
        });
    }

    fn affine_pattern(&mut self, layer: usize) -> Color {
        let Some(packet) = self.state.affine[layer].packet.take() else {
            return Color::TRANSPARENT;
        };
        let control = self.state.base.regs[6 + layer];
        let index = self.sample_bg_byte(pattern_address(control, packet.tile, packet.texel));
        Color::bg(if packet.in_bounds { index } else { 0 })
    }
}

fn advance(pos: &mut [i32; 2], step: [i32; 2]) -> [i32; 2] {
    let integer = pos.map(|axis| axis >> 8);
    for (value, delta) in pos.iter_mut().zip(step) {
        *value = value.wrapping_add(delta);
    }
    integer
}

fn map_point(control: u16, [u, v]: [i32; 2]) -> (u16, u8, bool) {
    let size = 128 << (control >> 14);
    let wrap = control & 0x2000 != 0;
    let in_bounds = wrap || ((0..size).contains(&u) && (0..size).contains(&v));
    let [u, v] = if wrap {
        [u & (size - 1), v & (size - 1)]
    } else {
        [u, v]
    };
    let screen = i32::from((control >> 8) & 31) * 0x800;
    let addr = (screen + (v >> 3) * (size / 8) + (u >> 3)).to_le_bytes();
    let texel = (((v & 7) * 8) + (u & 7)).to_le_bytes()[0];
    (u16::from_le_bytes([addr[0], addr[1]]), texel, in_bounds)
}

fn pattern_address(control: u16, tile: u8, texel: u8) -> u32 {
    u32::from(control & 0x0c) * 0x1000 + u32::from(tile) * 64 + u32::from(texel)
}
