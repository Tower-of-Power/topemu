// SPDX-License-Identifier: MPL-2.0
use crate::grid::BoardGrid;
use top_state::pod_struct;

pub const DOTS: usize = 384;
pub const LINES: usize = 264;
pub const FIRST_VISIBLE_LINE: usize = 24;
pub const FIRST_VISIBLE_DOT: usize = 28;
pub const FIELD_CUT_LINE: usize = 248;
/// Starting 9-bit `RASTERC` counter value in NTSC (`VMODE = 0`).
pub const NTSC_V_START: u16 = 0x0f8;
/// Total scanlines per field in PAL (`VMODE = 1`, `RASTERC` `$0C8..=$1FF`).
pub const PAL_LINES: usize = 312;
/// First active scanline in PAL physical line coordinates (`V = $100`).
pub const PAL_FIRST_VISIBLE_LINE: usize = 56;
/// Physical line index of the PAL field cut (`V = $0C8`, start of VBlank).
pub const PAL_FIELD_CUT_LINE: usize = 0;
/// Starting 9-bit `RASTERC` counter value in PAL (`VMODE = 1`).
pub const PAL_V_START: u16 = 0x0c8;
/// Inclusive start physical line of the PAL `VSYNC` pulse (`~$0D8`, U-2469).
pub const PAL_VSYNC_START_LINE: usize = 16;
/// Exclusive end physical line of the PAL `VSYNC` pulse (`~$0E0`, U-2469).
pub const PAL_VSYNC_END_LINE: usize = 24;
/// Inclusive start physical line of the die-traced PAL `REG_TIMERSTOP` window (`$0D0`, U-2469).
pub const PAL_TIMER_STOP_START_LINE: usize = 8;
/// Exclusive end physical line of the die-traced PAL `REG_TIMERSTOP` window (`$100`, U-2469).
pub const PAL_TIMER_STOP_END_LINE: usize = 56;
/// Active timer dots per field in PAL when `REG_TIMERSTOP` pauses 48 lines (`264 * 384`).
const PAL_ACTIVE_DOTS_PER_FIELD: u64 =
    (PAL_LINES - (PAL_TIMER_STOP_END_LINE - PAL_TIMER_STOP_START_LINE)) as u64 * DOTS as u64;
const PAL_FIELD_DOTS: u64 = PAL_LINES as u64 * DOTS as u64;
/// The render and reload slot of the Neo Geo CD grid, in ticks. Other boards
/// read [`BoardGrid::line_sample`].
pub const LINE_SAMPLE: u64 = BoardGrid::NGCD.line_sample();
/// The readable V advance of the Neo Geo CD grid, in ticks. Other boards read
/// [`BoardGrid::v_advance`].
pub const V_ADVANCE: u64 = BoardGrid::NGCD.v_advance();
/// Dots a zero timer reload takes to expire (2^32).
pub(crate) const WRAP_DOTS: u64 = 1 << 32;

#[derive(Clone, Copy)]
pub(crate) struct Raster {
    pub(crate) mode: u16,
    reload: u32,
    pub(crate) expiry: u64,
    pub(crate) animation: u8,
    divider: u8,
}

pod_struct!(Raster {
    1 => mode: u16, 2 => reload: u32, 3 => expiry: u64,
    4 => animation: u8 => 0..8, 5 => divider: u8,
});

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Events {
    pub timer: bool,
    pub vblank: bool,
}

impl Raster {
    pub(crate) fn new(grid: BoardGrid, at: u64) -> Self {
        Self {
            mode: 0,
            reload: 0,
            expiry: deadline(grid, at, WRAP_DOTS),
            animation: 0,
            divider: 0,
        }
    }

    fn load(&mut self, grid: BoardGrid, at: u64) {
        self.load_with_stop(grid, at, false);
    }

    pub(crate) fn load_with_stop(&mut self, grid: BoardGrid, at: u64, timer_stop: bool) {
        let dots = if self.reload == 0 {
            WRAP_DOTS
        } else {
            u64::from(self.reload)
        };
        self.expiry = deadline_with_stop(grid, at, dots, timer_stop);
    }

    pub(crate) fn mode_write(&mut self, grid: BoardGrid, at: u64, mode: u16) {
        self.mode_write_with_stop(grid, at, mode, false);
    }

    pub(crate) fn mode_write_with_stop(
        &mut self,
        grid: BoardGrid,
        at: u64,
        mode: u16,
        timer_stop: bool,
    ) {
        let in_vblank = if grid.is_pal() {
            readable_v(grid, at) < 0x100
        } else {
            readable_v(grid, at) >= 0x1f0
        };
        if self.mode & 0x40 == 0 && mode & 0x40 != 0 && in_vblank {
            self.load_with_stop(grid, at, timer_stop);
        }
        self.mode = mode;
    }

    /// Re-project the live timer deadline when PAL `REG_TIMERSTOP` (`$3C000E` bit 0)
    /// changes while a countdown is in flight.
    #[cfg_attr(not(test), allow(dead_code))]
    pub(crate) fn timer_stop_changed(
        &mut self,
        grid: BoardGrid,
        at: u64,
        old_stop: bool,
        new_stop: bool,
    ) {
        if !grid.is_pal() || old_stop == new_stop || self.expiry == u64::MAX || at >= self.expiry {
            return;
        }
        let remaining = remaining_active_dots(grid, at, self.expiry, old_stop);
        if remaining != 0 {
            self.expiry = deadline_with_stop(grid, at, remaining, new_stop);
        }
    }

    pub(crate) fn mode_read(self, grid: BoardGrid, at: u64) -> u16 {
        (readable_v(grid, at) << 7) | (u16::from(grid.is_pal()) << 3) | u16::from(self.animation)
    }

    /// The field divider countdown. A debugger peek: the counter itself is not a port.
    pub(crate) const fn animation_divider(self) -> u8 {
        self.divider
    }

    pub(crate) fn timer_high(&mut self, value: u16) {
        self.reload = (self.reload & 0xffff) | (u32::from(value) << 16);
    }

    pub(crate) fn timer_low(&mut self, grid: BoardGrid, at: u64, value: u16) {
        self.timer_low_with_stop(grid, at, value, false);
    }

    pub(crate) fn timer_low_with_stop(
        &mut self,
        grid: BoardGrid,
        at: u64,
        value: u16,
        timer_stop: bool,
    ) {
        self.reload = (self.reload & 0xffff_0000) | u32::from(value);
        if self.mode & 0x20 != 0 {
            self.load_with_stop(grid, at, timer_stop);
        }
    }

    pub(crate) fn next(self, grid: BoardGrid, from: u64, video_enabled: bool) -> u64 {
        let mut next = field_slot(grid, from, grid.vblank_slot())
            .min(field_slot(grid, from, grid.animation_slot()))
            .min(self.expiry);
        if self.mode & 0x40 != 0 {
            next = next.min(field_slot(grid, from, grid.line_sample()));
        }
        if video_enabled {
            let phase = from % grid.field();
            let candidate = phase.div_euclid(grid.line()) * grid.line() + grid.line_sample();
            let candidate = candidate + u64::from(candidate < phase) * grid.line();
            let render = if candidate <= grid.last_render() {
                from.saturating_add(candidate.max(grid.first_render()) - phase)
            } else {
                field_slot(grid, from, grid.first_render())
            };
            next = next.min(render);
        }
        next
    }

    pub(crate) fn service<T>(
        &mut self,
        grid: BoardGrid,
        at: u64,
        timing_scope: impl FnOnce() -> T,
    ) -> Events {
        self.service_with_stop(grid, at, false, timing_scope)
    }

    pub(crate) fn service_with_stop<T>(
        &mut self,
        grid: BoardGrid,
        at: u64,
        timer_stop: bool,
        timing_scope: impl FnOnce() -> T,
    ) -> Events {
        let phase = at % grid.field();
        let expired = at == self.expiry;
        let reload = phase == grid.line_sample() && self.mode & 0x40 != 0;
        let animation = phase == grid.animation_slot();
        let vblank = phase == grid.vblank_slot();
        let _scope = (expired || reload || animation || vblank).then(timing_scope);
        let timer = expired && self.mode & 0x10 != 0;
        if expired {
            if self.mode & 0x80 != 0 {
                self.load_with_stop(grid, at, timer_stop);
            } else {
                self.expiry = deadline_with_stop(grid, at, WRAP_DOTS, timer_stop);
            }
        }
        if reload {
            self.load_with_stop(grid, at, timer_stop);
        } else if animation {
            if self.divider == 0 {
                self.animation = (self.animation + 1) & 7;
                self.divider = self.mode.to_be_bytes()[0];
            } else {
                self.divider -= 1;
            }
        }
        Events { timer, vblank }
    }
}

fn deadline(grid: BoardGrid, at: u64, dots: u64) -> u64 {
    (at - at % grid.dot()).saturating_add(dots * grid.dot())
}

pub(crate) fn deadline_with_stop(grid: BoardGrid, at: u64, dots: u64, timer_stop: bool) -> u64 {
    if !grid.is_pal() || !timer_stop {
        return deadline(grid, at, dots);
    }
    let start_dot = at / grid.dot();
    advance_active_dots(grid, start_dot, dots)
        .checked_mul(grid.dot())
        .unwrap_or(u64::MAX)
}

/// Returns the dot index on which the `dots`-th active decrement completes,
/// skipping `[timer_stop_start_dot, timer_stop_end_dot)` inside every PAL field.
fn advance_active_dots(grid: BoardGrid, start_dot: u64, dots: u64) -> u64 {
    let pause_start = grid.timer_stop_start_dot();
    let pause_end = grid.timer_stop_end_dot();
    let pause_len = pause_end - pause_start;
    let mut cur = start_dot;
    let field_dot = cur % PAL_FIELD_DOTS;
    if field_dot >= pause_start && field_dot < pause_end {
        cur = cur.saturating_add(pause_end - field_dot);
    }
    let full_fields = dots / PAL_ACTIVE_DOTS_PER_FIELD;
    let mut rem = dots % PAL_ACTIVE_DOTS_PER_FIELD;
    cur = cur.saturating_add(full_fields.saturating_mul(PAL_FIELD_DOTS));
    if rem == 0 {
        // Land on the last active dot rather than the start of a trailing pause.
        let pos = cur % PAL_FIELD_DOTS;
        if pos == pause_end {
            cur = cur.saturating_sub(pause_len);
        }
        return cur;
    }
    let pos = cur % PAL_FIELD_DOTS;
    if pos < pause_start {
        let before = pause_start - pos;
        if rem <= before {
            return cur.saturating_add(rem);
        }
        rem -= before;
        cur = cur.saturating_add(before + pause_len);
    } else {
        let after = PAL_FIELD_DOTS - pos;
        if rem <= after {
            return cur.saturating_add(rem);
        }
        rem -= after;
        cur = cur.saturating_add(after);
        // Next field begins at dot 0 (active up to `pause_start`).
        if rem <= pause_start {
            return cur.saturating_add(rem);
        }
        rem -= pause_start;
        cur = cur.saturating_add(pause_start + pause_len);
    }
    cur.saturating_add(rem)
}

/// Counts active decrements in `[start_dot, end_dot)` under `timer_stop`.
fn remaining_active_dots(grid: BoardGrid, at: u64, expiry: u64, timer_stop: bool) -> u64 {
    let start_dot = at / grid.dot();
    let end_dot = expiry / grid.dot();
    if end_dot <= start_dot {
        return 0;
    }
    if !grid.is_pal() || !timer_stop {
        return end_dot - start_dot;
    }
    active_dots_before(grid, end_dot) - active_dots_before(grid, start_dot)
}

fn active_dots_before(grid: BoardGrid, dot: u64) -> u64 {
    let pause_start = grid.timer_stop_start_dot();
    let pause_end = grid.timer_stop_end_dot();
    let pause_len = pause_end - pause_start;
    let fields = dot / PAL_FIELD_DOTS;
    let rem = dot % PAL_FIELD_DOTS;
    let in_field = if rem <= pause_start {
        rem
    } else if rem < pause_end {
        pause_start
    } else {
        rem - pause_len
    };
    fields * PAL_ACTIVE_DOTS_PER_FIELD + in_field
}

fn field_slot(grid: BoardGrid, from: u64, offset: u64) -> u64 {
    let phase = from % grid.field();
    from.saturating_add(if phase <= offset {
        offset - phase
    } else {
        grid.field() - phase + offset
    })
}

pub(crate) fn line(grid: BoardGrid, at: u64) -> usize {
    usize::try_from((at / grid.line() + grid.field_cut_line() as u64) % grid.lines() as u64)
        .expect("physical line")
}

fn readable_v(grid: BoardGrid, at: u64) -> u16 {
    let next = line(grid, at) + usize::from(at % grid.line() >= grid.v_advance());
    grid.v_start() + u16::try_from(next % grid.lines()).expect("physical line")
}

/// Geometric raster signals at a timestamp, independent of the display gates.
/// In NTSC, vertical DAC blank transitions follow the nominal lines by 14 dots.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Beam {
    pub h: usize,
    pub line: usize,
    pub hsync: bool,
    pub vsync: bool,
    pub vblank: bool,
}

impl Beam {
    /// The beam on the Neo Geo CD grid.
    #[must_use]
    pub fn at(at: u64) -> Self {
        Self::on(BoardGrid::NGCD, at)
    }

    /// The beam at `at` on a board's grid.
    #[must_use]
    pub fn on(grid: BoardGrid, at: u64) -> Self {
        // A dot position within a line is below 384.
        #[allow(clippy::cast_possible_truncation)]
        let h = ((at % grid.line()) / grid.dot()) as usize;
        let line = line(grid, at);
        let (vsync, vblank) = if grid.is_pal() {
            (
                (PAL_VSYNC_START_LINE..PAL_VSYNC_END_LINE).contains(&line),
                line < PAL_FIRST_VISIBLE_LINE,
            )
        } else {
            let dac_line = (line + LINES - usize::from(h < 14)) % LINES;
            (line < 8, !(24..248).contains(&dac_line))
        };
        Self {
            h,
            line,
            hsync: h >= 356,
            vsync,
            vblank,
        }
    }
}
