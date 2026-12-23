// SPDX-License-Identifier: MPL-2.0
//! Optional presentation of the sprites that the eight-per-line limit drops.
//!
//! The hardware copies the first eight in-range sprites of a line to secondary
//! OAM and never fetches the others (module header §7). [`ExtraSprites`] finds
//! those others and draws them over the emitted dot. It is not hardware: the
//! host turns it on, and it is a machine-altering option in ADR-0029 §9.
//!
//! Rules:
//!
//! 1. The guest sees nothing. Evaluation, the overflow flag, sprite-0 hit, the
//!    external address bus and the timing come from the unchanged pipeline.
//!    Patterns are read with a side-effect-free peek.
//! 2. An extra sprite shows only where none of the eight real sprites has an
//!    opaque pixel. Among themselves they keep OAM order. An extra sprite
//!    behind the background blocks the later ones, as a real one does.
//! 3. Nothing here is saved. The list covers one line and is rebuilt on every
//!    line, so a restore in the middle of a line leaves the extra sprites out
//!    until the next line.
//! 4. A line whose evaluation starts at a misaligned `OAMADDR` gets no extra
//!    sprites, because its secondary OAM does not hold whole sprites.
//! 5. A game that fills the eight slots to hide other sprites, on purpose,
//!    shows them while the option is on.

use top_bus::av::PixelCode;

use crate::{
    bus::PpuRevision,
    evidence::{DotClass, encode_pixel_code, normalize_emphasis},
    pipeline::background_pixel,
    sprites::{pattern_low_addr, sample_sprite_pixel, sprite_in_range},
    state::PpuState,
};

const OAM_SPRITES: u8 = 64;
const HARDWARE_LIMIT: u8 = 8;
/// Sprites a line can lose: all of OAM less the hardware limit.
const CAPACITY: usize = 64 - 8;

#[derive(Clone, Copy, Debug, Default)]
struct ExtraSprite {
    x: u8,
    attr: u8,
    pattern_lo: u8,
    pattern_hi: u8,
}

/// Sprites beyond the eighth on the line being drawn. Host presentation only.
#[derive(Clone, Debug)]
pub struct ExtraSprites {
    /// Dot about to run and whether rendering is on, latched by
    /// [`Self::before_dot`].
    line: u16,
    dot: u16,
    rendering: bool,
    /// First OAM sprite of the current evaluation, once it is known.
    scan_start: Option<u8>,
    /// Line that `sprites[..count]` belongs to.
    target_line: u16,
    count: usize,
    sprites: [ExtraSprite; CAPACITY],
}

impl ExtraSprites {
    #[must_use]
    pub fn new() -> Self {
        Self {
            line: 0,
            dot: 0,
            rendering: false,
            scan_start: None,
            target_line: 0,
            count: 0,
            sprites: [ExtraSprite::default(); CAPACITY],
        }
    }

    /// Forget the current line, after the PPU state was replaced.
    pub fn clear(&mut self) {
        self.scan_start = None;
        self.count = 0;
    }

    /// Call right before [`crate::Ppu::tick_dot`]. Returns the pixel that
    /// replaces the emitted one when an extra sprite is visible at this dot.
    pub fn before_dot(
        &mut self,
        state: &PpuState,
        revision: PpuRevision,
        palette: impl FnOnce(usize) -> u8,
    ) -> Option<PixelCode> {
        self.line = state.line;
        self.dot = state.dot;
        self.rendering = state.effective_rendering();
        if self.count == 0
            || !self.rendering
            || self.line != self.target_line
            || !(1..=256).contains(&self.dot)
            || (revision.uses_pal_black_border_gate() && !(3..=254).contains(&self.dot))
        {
            return None;
        }
        let index = self.palette_index(state, self.dot - 1)?;
        let grey_mask = if (state.mask & 0x01) != 0 { 0x30 } else { 0x3f };
        Some(encode_pixel_code(
            palette(index) & grey_mask,
            normalize_emphasis(state.mask, revision),
            DotClass::ActiveDriven,
        ))
    }

    /// Call right after [`crate::Ppu::tick_dot`]. `oam` and `pattern` must be
    /// free of side effects.
    pub fn after_dot(
        &mut self,
        state: &PpuState,
        oam: impl Fn(u8) -> u8,
        pattern: impl Fn(u16) -> u8,
    ) {
        match self.dot {
            64 => {
                let evaluating = self.rendering && self.line < 240 && state.eval_m == 0;
                self.scan_start = evaluating.then_some(state.eval_n);
            }
            320 => {
                self.count = 0;
                let start = self.scan_start.take();
                // Line 239 selects sprites for a line that is not drawn.
                if self.rendering
                    && self.line < 239
                    && state.eval_sec_count >= HARDWARE_LIMIT
                    && let Some(start) = start
                {
                    self.target_line = self.line + 1;
                    self.collect(state, start, oam, pattern);
                }
            }
            _ => {}
        }
    }

    fn collect(
        &mut self,
        state: &PpuState,
        start: u8,
        oam: impl Fn(u8) -> u8,
        pattern: impl Fn(u16) -> u8,
    ) {
        let height = if (state.ctrl & 0x20) != 0 { 16 } else { 8 };
        let dropped = (start..OAM_SPRITES)
            .map(|sprite| sprite * 4)
            .filter(|&base| sprite_in_range(self.line, oam(base), height))
            .skip(usize::from(HARDWARE_LIMIT));
        for (slot, base) in self.sprites.iter_mut().zip(dropped) {
            let attr = oam(base + 2) & 0xe3;
            let addr = pattern_low_addr(state.ctrl, self.line, oam(base), oam(base + 1), attr);
            let row = |addr: u16| {
                let bits = pattern(addr);
                if (attr & 0x40) != 0 {
                    bits.reverse_bits()
                } else {
                    bits
                }
            };
            *slot = ExtraSprite {
                x: oam(base + 3),
                attr,
                pattern_lo: row(addr),
                pattern_hi: row(addr + 8),
            };
            self.count += 1;
        }
    }

    /// Palette RAM index of the extra sprite visible at column `screen_x`.
    fn palette_index(&self, state: &PpuState, screen_x: u16) -> Option<usize> {
        let shown = (state.mask & 0x10) != 0 && (screen_x >= 8 || (state.mask & 0x04) != 0);
        if !shown {
            return None;
        }
        let (pixel, attr) = self.sprites[..self.count].iter().find_map(|sprite| {
            let dx = screen_x.checked_sub(u16::from(sprite.x))?;
            if dx >= 8 {
                return None;
            }
            let bit = 7 - dx;
            let pixel = (((sprite.pattern_hi >> bit) & 1) << 1) | ((sprite.pattern_lo >> bit) & 1);
            (pixel != 0).then_some((pixel, sprite.attr))
        })?;
        if sample_sprite_pixel(state, screen_x).pixel != 0 {
            return None;
        }
        let behind_background = (attr & 0x20) != 0 && background_pixel(state, screen_x).0 != 0;
        (!behind_background).then(|| usize::from(0x10 | ((attr & 0x03) << 2) | pixel))
    }
}

impl Default for ExtraSprites {
    fn default() -> Self {
        Self::new()
    }
}
