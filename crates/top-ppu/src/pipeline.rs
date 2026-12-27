// SPDX-License-Identifier: MPL-2.0
//! Ricoh 2C02-family PPU dot pipeline: background fetch/shift registers,
//! scroll updates and collision handling, sprite evaluation/fetch/mux,
//! `VBlank`/NMI latches, NTSC odd-frame skip, and `FrameSink` dot emission
//! (`S-NES-PPU` §§1–10, ADR-0029 §§4–5).

use top_bus::av::{FrameSink, PixelCode, Span};

use crate::{
    bus::{DotEvent, PpuBus, PpuRevision},
    evidence::{DotClass, encode_pixel_code, normalize_emphasis},
    regs::{
        copy_horizontal, copy_vertical, increment_coarse_x, increment_y, palette_index, peek_reg,
        read_reg, write_reg,
    },
    sprites::{
        apply_prerender_oam_row_copy, sample_sprite_pixel, step_evaluation, step_sprite_fetch,
    },
    state::{
        FFLAG_FRAME_START_PAL_V, FFLAG_IN_PAL_REFRESH, FFLAG_LAST_SHORT_FRAME, FLAG_NMI_LOW,
        FLAG_OVERFLOW, FLAG_SPRITE0, FLAG_SUPPRESS_VBL, FLAG_VBLANK, FLAG_WARM_UP, PpuState,
        RFLAG_ACTIVE_SPRITE0, RFLAG_EVAL_SPRITE0_NEXT, RFLAG_PAL_V_POLARITY, RFLAG_PENDING_SPRITE0,
        RFLAG_SKIP_DUMMY_NT,
    },
};

/// Stateless facade grouping the Ricoh 2C02-family PPU operations over [`PpuState`].
pub struct Ppu;

impl Ppu {
    /// CPU read of a PPU register (`$2000–$3FFF`, mirrored every 8 bytes).
    pub fn read_reg(
        state: &mut PpuState,
        addr: u16,
        revision: PpuRevision,
        bus: &mut impl PpuBus,
    ) -> u8 {
        read_reg(state, addr, revision, bus)
    }

    /// CPU write to a PPU register (`$2000–$3FFF`, mirrored every 8 bytes).
    pub fn write_reg(
        state: &mut PpuState,
        addr: u16,
        value: u8,
        revision: PpuRevision,
        bus: &mut impl PpuBus,
    ) {
        write_reg(state, addr, value, revision, bus);
    }

    /// Side-effect-free peek of a CPU-facing PPU register (`$2000–$3FFF`).
    #[must_use]
    pub fn peek_reg(state: &PpuState, addr: u16, bus: &impl PpuBus) -> u8 {
        peek_reg(state, addr, bus)
    }

    /// Execute one PPU dot `(state.line, state.dot)` at absolute NES tick `at_tick`,
    /// driving external bus fetches, internal sprite/BG pipelines, status/NMI latches,
    /// carrier phase, and canonical [`FrameSink`] output (`S-NES-PPU` §§1–10).
    pub fn tick_dot(
        state: &mut PpuState,
        revision: PpuRevision,
        at_tick: u64,
        bus: &mut impl PpuBus,
        sink: &mut impl FrameSink,
    ) -> DotEvent {
        let line = state.line;
        Self::tick_dot_with(state, revision, bus, |code| {
            emit_dot(sink, line, at_tick, revision, code);
        })
    }

    /// The same dot as [`Self::tick_dot`] for a board collecting a contiguous
    /// span. Deliver the code once, before shifting, even on blanking dots.
    pub fn tick_dot_with(
        state: &mut PpuState,
        revision: PpuRevision,
        bus: &mut impl PpuBus,
        emit: impl FnOnce(PixelCode),
    ) -> DotEvent {
        let line = state.line;
        let dot = state.dot;
        let vbl_line = revision.vblank_start_line();
        let pre_line = revision.pre_render_line();
        let rendering = state.effective_rendering();
        let on_render_line = line < 240 || line == pre_line;

        // Latch sprite-0 hit from previous pixel (RP2C02 latches x=0 at dot 2, S-NES-PPU §6).
        if state.has_render_flag(RFLAG_PENDING_SPRITE0) {
            state.set_flag(FLAG_SPRITE0, true);
            state.set_render_flag(RFLAG_PENDING_SPRITE0, false);
        }

        // RP2C07 forced OAM refresh window covers lines 265..=310 even with rendering off.
        let in_pal_refresh = revision.has_forced_oam_refresh() && (265..=310).contains(&line);
        state.set_frame_flag(FFLAG_IN_PAL_REFRESH, in_pal_refresh);
        if in_pal_refresh {
            state.oam_read_latch = 0xff;
        }

        // Decrement 6-dot repeated $2007 read suppression counter (S-NES-PPU §4).
        if state.ppudata_read_cooldown > 0 {
            state.ppudata_read_cooldown -= 1;
        }

        // Warm-up write inhibition releases on first pre-render dot 0 (S-NES-PPU §3).
        if line == pre_line && dot == 0 && state.in_warm_up() {
            state.set_flag(FLAG_WARM_UP, false);
        }

        // Update VBlank / NMI / pre-render status latches and capture field phase origin.
        let frame_cut = step_status_and_nmi(state, line, dot, vbl_line, pre_line);

        // Emit canonical pixel/blanking sample BEFORE mutating shifters for this dot.
        let pixel_code = resolve_dot_output(state, revision, line, dot, rendering, bus);
        emit(pixel_code);

        // Run BG fetch/shift, scroll clocks, sprite evaluation/fetch, and bus release.
        let mut v_write_committed = false;
        if on_render_line && rendering {
            v_write_committed = step_rendering_dot(state, line, dot, pre_line, bus);
        } else {
            if line == 240 && dot == 1 {
                // Ordinary post-render address takeover returns external bus to v (S-NES-PPU §9).
                bus.observe_addr(state.v & 0x3fff);
            }
            if state.has_render_flag(RFLAG_SKIP_DUMMY_NT) && line == 0 && dot == 0 {
                state.set_render_flag(RFLAG_SKIP_DUMMY_NT, false);
            }
        }

        // Commit delayed 2nd $2006 `t -> v` transfer if not already handled during
        // a scroll-collision dot inside `step_rendering_dot` (S-NES-PPU §5).
        if !v_write_committed && state.v_update_delay > 0 {
            state.v_update_delay -= 1;
            if state.v_update_delay == 0 {
                let prev_addr = state.v & 0x3fff;
                state.v = state.pending_v;
                let next_addr = state.v & 0x3fff;
                if !(on_render_line && rendering) && next_addr != prev_addr {
                    bus.observe_addr(next_addr);
                }
            }
        }

        // Advance 1-dot delayed PPUMASK rendering transition (S-NES-PPU §1).
        if state.mask_delay > 0 {
            state.mask_delay -= 1;
        }

        // Advance carrier phase modulo 12 and raster coordinates (with NTSC odd-frame skip).
        let odd_frame_skipped = advance_raster_and_phase(state, revision, line, dot, pre_line);

        DotEvent {
            line_start: (dot == 0).then_some(line),
            frame_cut,
            odd_frame_skipped,
        }
    }
}

fn step_status_and_nmi(
    state: &mut PpuState,
    line: u16,
    dot: u16,
    vbl_line: u16,
    pre_line: u16,
) -> bool {
    if line == vbl_line && dot == 1 {
        // Snapshot carrier phase origin and PAL V polarity for the new field opening here.
        state.frame_phase_origin_mod12 = state.phase_mod12;
        state.set_frame_flag(FFLAG_FRAME_START_PAL_V, state.pal_v_polarity());

        if (state.flags & FLAG_SUPPRESS_VBL) == 0 {
            state.set_flag(FLAG_VBLANK, true);
        }
        state.set_flag(FLAG_SUPPRESS_VBL, false);
        return true;
    }

    if line == vbl_line && dot == 2 {
        // /NMI pin asserts one dot after VBlank set so $2002 reads on dots 1..=2
        // shorten/suppress /NMI before CPU φ2 recognition (S-NES-PPU §2).
        let assert_nmi = state.vblank() && (state.ctrl & 0x80) != 0;
        state.set_flag(FLAG_NMI_LOW, assert_nmi);
    } else if line == pre_line && dot == 1 {
        state.set_flag(FLAG_VBLANK, false);
        state.set_flag(FLAG_SPRITE0, false);
        state.set_flag(FLAG_OVERFLOW, false);
        state.set_flag(FLAG_SUPPRESS_VBL, false);
        state.set_flag(FLAG_NMI_LOW, false);
        state.set_render_flag(RFLAG_PENDING_SPRITE0, false);
        state.set_render_flag(RFLAG_EVAL_SPRITE0_NEXT, false);
        state.set_render_flag(RFLAG_ACTIVE_SPRITE0, false);
        state.eval_sec_count = 0;
        state.active_sprite_count = 0;
        state.secondary_oam.fill(0xff);
    }
    false
}

/// Step all rendering-active pipelines for one dot on a visible (`0..=239`) or
/// pre-render (`pre_line`) scanline.
///
/// Returns `true` if `v_update_delay` was decremented and committed here (for
/// scroll-collision handling at dot 257 / 8-dot boundaries, `S-NES-PPU` §5).
fn step_rendering_dot(
    state: &mut PpuState,
    line: u16,
    dot: u16,
    pre_line: u16,
    bus: &mut impl PpuBus,
) -> bool {
    let is_visible = line < 240;

    if line == pre_line && dot == 1 {
        apply_prerender_oam_row_copy(state, bus);
    }

    // Dot 0: if NTSC odd-frame skip occurred on the previous frame, complete the
    // pending dummy nametable read; keep OAM read latch at secondary_oam[0].
    if dot == 0 {
        state.oam_read_latch = state.secondary_oam[0];
        if state.has_render_flag(RFLAG_SKIP_DUMMY_NT) {
            state.set_render_flag(RFLAG_SKIP_DUMMY_NT, false);
            let nt_addr = 0x2000 | (state.v & 0x0fff);
            state.fetch_addr = nt_addr;
            bus.observe_addr(nt_addr);
            let _ = bus.read_vram(nt_addr);
        }
        return false;
    }

    // Visible-line sprite evaluation (dots 1..=256).
    if is_visible && (1..=256).contains(&dot) {
        step_evaluation(state, line, dot, bus);
    }

    // Background fetch & shift pipeline (dots 1..=256 and 321..=336).
    if (1..=256).contains(&dot) || (321..=336).contains(&dot) {
        if dot >= 321 {
            state.oam_read_latch = state.secondary_oam[0];
        }
        return step_bg_fetch_and_shift(state, dot, bus);
    }

    // Sprite fetch window (dots 257..=320), including dot-257 horizontal reload
    // and pre-render dots 280..=304 vertical reload.
    if (257..=320).contains(&dot) {
        let mut committed = false;
        if dot == 257 {
            #[allow(
                clippy::cast_possible_truncation,
                reason = "low 8 bits of v intentionally captured for mixed dot-257 address"
            )]
            {
                state.v_before_copy_lo = (state.v & 0x00ff) as u8;
            }
            copy_horizontal(state);
            committed = commit_delayed_v_with_collision(state, 0x7fff);
        } else if line == pre_line && (280..=304).contains(&dot) {
            copy_vertical(state);
        }
        step_sprite_fetch(state, line, dot, bus);
        return committed;
    }

    // Two unused nametable reads at dots 337..=340 (preserved for MMC5 scanline detection).
    if (337..=340).contains(&dot) {
        state.oam_read_latch = state.secondary_oam[0];
        if dot == 337 || dot == 339 {
            let nt_addr = 0x2000 | (state.v & 0x0fff);
            state.fetch_addr = nt_addr;
            bus.observe_addr(nt_addr);
        } else {
            let _ = bus.read_vram(state.fetch_addr);
        }
    }
    false
}

fn step_bg_fetch_and_shift(state: &mut PpuState, dot: u16, bus: &mut impl PpuBus) -> bool {
    // Shift BG pattern and attribute registers left by 1 pixel.
    state.bg_pat_lo <<= 1;
    state.bg_pat_hi <<= 1;
    state.bg_attr_lo <<= 1;
    state.bg_attr_hi <<= 1;

    let phase = (dot - 1) & 7;
    match phase {
        0 => {
            let addr = 0x2000 | (state.v & 0x0fff);
            state.fetch_addr = addr;
            bus.observe_addr(addr);
        }
        1 => {
            state.nt_latch = bus.read_background(state.fetch_addr);
        }
        2 => {
            let addr =
                0x23c0 | (state.v & 0x0c00) | ((state.v >> 4) & 0x0038) | ((state.v >> 2) & 0x0007);
            state.fetch_addr = addr;
            bus.observe_addr(addr);
        }
        3 => {
            let at_byte = bus.read_vram(state.fetch_addr);
            let shift = ((state.v & 0x0040) >> 4) | (state.v & 0x0002);
            state.at_latch = (at_byte >> shift) & 0x03;
        }
        4 => {
            let bg_base: u16 = if (state.ctrl & 0x10) != 0 {
                0x1000
            } else {
                0x0000
            };
            let fine_y = (state.v >> 12) & 0x0007;
            let addr = bg_base | (u16::from(state.nt_latch) << 4) | fine_y;
            state.fetch_addr = addr;
            bus.observe_addr(addr);
        }
        5 => {
            state.bg_lo_latch = bus.read_background(state.fetch_addr);
        }
        6 => {
            let addr = (state.fetch_addr.wrapping_add(8)) & 0x3fff;
            state.fetch_addr = addr;
            bus.observe_addr(addr);
        }
        7 => {
            state.bg_hi_latch = bus.read_background(state.fetch_addr);
            // Reload BG shifters with the completed 8-pixel tile.
            state.bg_pat_lo = (state.bg_pat_lo & 0xff00) | u16::from(state.bg_lo_latch);
            state.bg_pat_hi = (state.bg_pat_hi & 0xff00) | u16::from(state.bg_hi_latch);
            state.bg_attr_lo = (state.bg_attr_lo & 0xff00)
                | if (state.at_latch & 0x01) != 0 {
                    0x00ff
                } else {
                    0x0000
                };
            state.bg_attr_hi = (state.bg_attr_hi & 0xff00)
                | if (state.at_latch & 0x02) != 0 {
                    0x00ff
                } else {
                    0x0000
                };

            increment_coarse_x(state);
            let collision_mask = if dot == 256 {
                increment_y(state);
                0x7fff
            } else {
                0x041f
            };
            return commit_delayed_v_with_collision(state, collision_mask);
        }
        _ => unreachable!("phase is masked to 0..=7"),
    }
    false
}

/// Handle a delayed 2nd `$2006` `t -> v` transfer maturing on a scheduled scroll
/// clock dot (`S-NES-PPU` §5, `U-1114`).
fn commit_delayed_v_with_collision(state: &mut PpuState, collision_mask: u16) -> bool {
    if state.v_update_delay == 0 {
        return false;
    }
    state.v_update_delay -= 1;
    if state.v_update_delay == 0 {
        let conflicting = (state.v & state.pending_v) & collision_mask;
        let non_conflicting = state.pending_v & !collision_mask;
        state.v = conflicting | non_conflicting;
        state.t = (state.t & !collision_mask) | conflicting;
    }
    true
}

/// Resolve pixel priority, sprite-0 hit, forced-blank palette drive, border
/// backdrop, dot-326 grayscale pulse, and blanking intervals (`S-NES-PPU` §§8, 10).
fn resolve_dot_output(
    state: &mut PpuState,
    revision: PpuRevision,
    line: u16,
    dot: u16,
    rendering: bool,
    bus: &mut impl PpuBus,
) -> PixelCode {
    let grey_mask: u8 = if (state.mask & 0x01) != 0 { 0x30 } else { 0x3f };
    let emphasis = normalize_emphasis(state.mask, revision);

    // Evaluate picture pixel and sprite-0 hit on visible lines 0..=239, dots 1..=256,
    // independent of the RP2C07 scanout black-border gate (S-NES-PPU §10).
    let active_pixel = if line < 240 && (1..=256).contains(&dot) {
        let screen_x = dot - 1;
        if rendering {
            let pal_idx = resolve_picture_pixel(state, screen_x);
            let color = bus.read_palette_mut(pal_idx) & grey_mask;
            Some((color, DotClass::ActiveDriven))
        } else {
            // Forced blank within picture aperture: drive palette[v] if v in $3F00-$3FFF,
            // else backdrop $3F00 (S-NES-PPU §8, §10).
            let vaddr = state.v & 0x3fff;
            let pal_idx = if vaddr >= 0x3f00 {
                palette_index(vaddr)
            } else {
                0
            };
            let color = bus.read_palette_mut(pal_idx) & grey_mask;
            Some((color, DotClass::BackdropDriven))
        }
    } else {
        None
    };

    if revision.uses_pal_black_border_gate() {
        // RP2C07 (and provisional UA6538) black border encoder gate covers line 0,
        // outer two picture pixels on each side (x < 2 || x >= 254), and all borders.
        if let Some((color, class)) =
            active_pixel.filter(|_| (1..240).contains(&line) && (3..=254).contains(&dot))
        {
            return encode_pixel_code(color, emphasis, class);
        }
        return encode_pixel_code(0, 0, DotClass::Blanking);
    }

    // NTSC RP2C02G encoder geometry (S-NES-PPU §10):
    // - Lines 0..=239: dot 0 left border, 1..=256 picture, 257..=267 right border,
    //   268..=325 HBlank/sync/burst, dot 326 grayscale backdrop pulse, 327..=340 left border.
    // - Lines 240..=241: backdrop on 0..=267 and 327..=340, dot 326 pulse, 268..=325 blank.
    // - Lines 242..=260: full vertical blanking / VSync (lines 245..=247).
    // - Pre-render line 261: 0..=325 blank, dot 326 pulse, 327..=340 left border for line 0.
    if let Some((color, class)) = active_pixel {
        return encode_pixel_code(color, emphasis, class);
    }

    let backdrop = bus.read_palette_mut(0) & grey_mask;
    if line <= 241 {
        if dot == 326 {
            encode_pixel_code(backdrop, emphasis, DotClass::GrayscaleBorderPulse)
        } else if (268..=325).contains(&dot) {
            encode_pixel_code(0, 0, DotClass::Blanking)
        } else {
            encode_pixel_code(backdrop, emphasis, DotClass::BackdropDriven)
        }
    } else if line == revision.pre_render_line() {
        if dot == 326 {
            encode_pixel_code(backdrop, emphasis, DotClass::GrayscaleBorderPulse)
        } else if dot >= 327 {
            encode_pixel_code(backdrop, emphasis, DotClass::BackdropDriven)
        } else {
            encode_pixel_code(0, 0, DotClass::Blanking)
        }
    } else {
        encode_pixel_code(0, 0, DotClass::Blanking)
    }
}

/// Background pixel value and palette at `screen_x` (`0..=255`), `(0, 0)` where
/// the layer is off or clipped.
#[inline]
pub(crate) fn background_pixel(state: &PpuState, screen_x: u16) -> (u8, u8) {
    let bg_enabled = (state.mask & 0x08) != 0;
    let bg_left_allowed = screen_x >= 8 || (state.mask & 0x02) != 0;
    if !bg_enabled || !bg_left_allowed {
        return (0, 0);
    }
    let tap = 15 - state.fine_x;
    let lo = u8::try_from((state.bg_pat_lo >> tap) & 1).unwrap_or(0);
    let hi = u8::try_from((state.bg_pat_hi >> tap) & 1).unwrap_or(0);
    let attr_lo = u8::try_from((state.bg_attr_lo >> tap) & 1).unwrap_or(0);
    let attr_hi = u8::try_from((state.bg_attr_hi >> tap) & 1).unwrap_or(0);
    ((hi << 1) | lo, (attr_hi << 1) | attr_lo)
}

/// Resolve the 5-bit palette index for active picture pixel `screen_x` (`0..=255`)
/// and schedule a 1-dot-delayed sprite-0 hit latch when overlap rules match
/// (`S-NES-PPU` §§6, 8).
fn resolve_picture_pixel(state: &mut PpuState, screen_x: u16) -> usize {
    let (bg_pixel, bg_pal) = background_pixel(state, screen_x);
    let spr = sample_sprite_pixel(state, screen_x);

    // Sprite-0 hit: both layers enabled, both opaque, x != 255, left-8 clip respected
    // (already enforced by bg_pixel / spr.pixel masking above), before palette lookup.
    if spr.is_sprite0 && spr.pixel != 0 && bg_pixel != 0 && screen_x < 255 && !state.sprite0_hit() {
        state.set_render_flag(RFLAG_PENDING_SPRITE0, true);
    }

    match (bg_pixel != 0, spr.pixel != 0) {
        (false, false) => 0,
        (false, true) => usize::from(0x10 | (spr.palette << 2) | spr.pixel),
        (true, false) => usize::from((bg_pal << 2) | bg_pixel),
        (true, true) => {
            if spr.behind_bg {
                usize::from((bg_pal << 2) | bg_pixel)
            } else {
                usize::from(0x10 | (spr.palette << 2) | spr.pixel)
            }
        }
    }
}

fn emit_dot(
    sink: &mut impl FrameSink,
    line: u16,
    at_tick: u64,
    revision: PpuRevision,
    code: PixelCode,
) {
    sink.span(
        Span {
            raster: line,
            start: at_tick,
            period: revision.dot_ticks(),
        },
        &[code],
    );
}

fn advance_raster_and_phase(
    state: &mut PpuState,
    revision: PpuRevision,
    line: u16,
    dot: u16,
    pre_line: u16,
) -> bool {
    let total_lines = revision.lines_per_frame();
    let dots_per_line = revision.dots_per_line();

    // Advance colour-subcarrier phase modulo 12 by this emitted dot's duration.
    state.phase_mod12 = (state.phase_mod12 + revision.dot_phase_advance()) % 12;

    // NTSC odd-frame skip: on odd pre-render line with rendering enabled, jump
    // directly from (261, 339) to (0, 0); omitted dot contributes 0 phase ticks.
    let skip_odd = revision.has_odd_frame_skip()
        && line == pre_line
        && dot == 339
        && (state.frame_count & 1) == 1
        && state.effective_rendering();

    if skip_odd {
        state.line = 0;
        state.dot = 0;
        state.frame_count = state.frame_count.wrapping_add(1);
        state.set_frame_flag(FFLAG_LAST_SHORT_FRAME, true);
        state.set_render_flag(RFLAG_SKIP_DUMMY_NT, true);
        state.set_render_flag(RFLAG_PAL_V_POLARITY, !state.pal_v_polarity());
        return true;
    }

    if dot + 1 >= dots_per_line {
        state.dot = 0;
        state.set_render_flag(RFLAG_PAL_V_POLARITY, !state.pal_v_polarity());
        if line + 1 >= total_lines {
            state.line = 0;
            state.frame_count = state.frame_count.wrapping_add(1);
            state.set_frame_flag(FFLAG_LAST_SHORT_FRAME, false);
        } else {
            state.line = line + 1;
        }
    } else {
        state.dot = dot + 1;
    }
    false
}
