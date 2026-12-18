// SPDX-License-Identifier: MPL-2.0
use crate::grid::BoardGrid;
use top_state::pod_struct;

pub const DOTS: usize = 384;
pub const LINES: usize = 264;
pub const FIRST_VISIBLE_LINE: usize = 24;
pub const FIRST_VISIBLE_DOT: usize = 28;
pub const FIELD_CUT_LINE: usize = 248;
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
        let dots = if self.reload == 0 {
            WRAP_DOTS
        } else {
            u64::from(self.reload)
        };
        self.expiry = deadline(grid, at, dots);
    }

    pub(crate) fn mode_write(&mut self, grid: BoardGrid, at: u64, mode: u16) {
        if self.mode & 0x40 == 0 && mode & 0x40 != 0 && readable_v(grid, at) >= 0x1f0 {
            self.load(grid, at);
        }
        self.mode = mode;
    }

    pub(crate) fn mode_read(self, grid: BoardGrid, at: u64) -> u16 {
        (readable_v(grid, at) << 7) | u16::from(self.animation)
    }

    /// The field divider countdown. A debugger peek: the counter itself is not a port.
    pub(crate) const fn animation_divider(self) -> u8 {
        self.divider
    }

    pub(crate) fn timer_high(&mut self, value: u16) {
        self.reload = (self.reload & 0xffff) | (u32::from(value) << 16);
    }

    pub(crate) fn timer_low(&mut self, grid: BoardGrid, at: u64, value: u16) {
        self.reload = (self.reload & 0xffff_0000) | u32::from(value);
        if self.mode & 0x20 != 0 {
            self.load(grid, at);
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
        let phase = at % grid.field();
        let expired = at == self.expiry;
        let reload = phase == grid.line_sample() && self.mode & 0x40 != 0;
        let animation = phase == grid.animation_slot();
        let vblank = phase == grid.vblank_slot();
        let _scope = (expired || reload || animation || vblank).then(timing_scope);
        let timer = expired && self.mode & 0x10 != 0;
        if expired {
            if self.mode & 0x80 != 0 {
                self.load(grid, at);
            } else {
                self.expiry = at.saturating_add(WRAP_DOTS * grid.dot());
            }
        }
        if reload {
            self.load(grid, at);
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

fn field_slot(grid: BoardGrid, from: u64, offset: u64) -> u64 {
    let phase = from % grid.field();
    from.saturating_add(if phase <= offset {
        offset - phase
    } else {
        grid.field() - phase + offset
    })
}

pub(crate) fn line(grid: BoardGrid, at: u64) -> usize {
    usize::try_from((at / grid.line() + FIELD_CUT_LINE as u64) % LINES as u64)
        .expect("physical line")
}

fn readable_v(grid: BoardGrid, at: u64) -> u16 {
    let next = line(grid, at) + usize::from(at % grid.line() >= grid.v_advance());
    0xf8 + u16::try_from(next % LINES).expect("physical line")
}

/// Geometric raster signals at a timestamp, independent of the display gates.
/// Vertical DAC blank transitions follow the nominal lines by 14 dots.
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
        let dac_line = (line + LINES - usize::from(h < 14)) % LINES;
        Self {
            h,
            line,
            hsync: h >= 356,
            vsync: line < 8,
            vblank: !(24..248).contains(&dac_line),
        }
    }
}
