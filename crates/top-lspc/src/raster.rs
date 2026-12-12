// SPDX-License-Identifier: MPL-2.0
use top_state::pod_struct;
use top_time::NgcdTimebase as Grid;

pub const DOTS: usize = 384;
pub const LINES: usize = 264;
pub const FIRST_VISIBLE_LINE: usize = 24;
pub const FIRST_VISIBLE_DOT: usize = 28;
pub const FIELD_CUT_LINE: usize = 248;
pub const LINE_SAMPLE: u64 = 1_146 * Grid::MASTER;
pub const V_ADVANCE: u64 = 1_424 * Grid::MASTER;
const LATCH: u64 = 58 * Grid::MASTER;
const VBLANK: u64 = Grid::LINE + LATCH;
const ANIMATION: u64 = 24 * Grid::LINE + LATCH;
const FIRST_RENDER: u64 = 22 * Grid::LINE + LINE_SAMPLE;
const LAST_RENDER: u64 = 263 * Grid::LINE + LINE_SAMPLE;
const WRAP_DOTS: u64 = 1 << 32;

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
    pub(crate) fn new(at: u64) -> Self {
        Self {
            mode: 0,
            reload: 0,
            expiry: deadline(at, WRAP_DOTS),
            animation: 0,
            divider: 0,
        }
    }

    fn load(&mut self, at: u64) {
        let dots = if self.reload == 0 {
            WRAP_DOTS
        } else {
            u64::from(self.reload)
        };
        self.expiry = deadline(at, dots);
    }

    pub(crate) fn mode_write(&mut self, at: u64, mode: u16) {
        if self.mode & 0x40 == 0 && mode & 0x40 != 0 && readable_v(at) >= 0x1f0 {
            self.load(at);
        }
        self.mode = mode;
    }

    pub(crate) fn mode_read(self, at: u64) -> u16 {
        (readable_v(at) << 7) | u16::from(self.animation)
    }

    pub(crate) fn timer_high(&mut self, value: u16) {
        self.reload = (self.reload & 0xffff) | (u32::from(value) << 16);
    }

    pub(crate) fn timer_low(&mut self, at: u64, value: u16) {
        self.reload = (self.reload & 0xffff_0000) | u32::from(value);
        if self.mode & 0x20 != 0 {
            self.load(at);
        }
    }

    pub(crate) fn next(self, from: u64, video_enabled: bool) -> u64 {
        let mut next = field_slot(from, VBLANK)
            .min(field_slot(from, ANIMATION))
            .min(self.expiry);
        if self.mode & 0x40 != 0 {
            next = next.min(field_slot(from, LINE_SAMPLE));
        }
        if video_enabled {
            let phase = from % Grid::FIELD;
            let candidate = phase.div_euclid(Grid::LINE) * Grid::LINE + LINE_SAMPLE;
            let candidate = candidate + u64::from(candidate < phase) * Grid::LINE;
            let render = if candidate <= LAST_RENDER {
                from.saturating_add(candidate.max(FIRST_RENDER) - phase)
            } else {
                field_slot(from, FIRST_RENDER)
            };
            next = next.min(render);
        }
        next
    }

    pub(crate) fn service<T>(&mut self, at: u64, timing_scope: impl FnOnce() -> T) -> Events {
        let phase = at % Grid::FIELD;
        let expired = at == self.expiry;
        let reload = phase == LINE_SAMPLE && self.mode & 0x40 != 0;
        let _scope = (expired || reload || matches!(phase, ANIMATION | VBLANK)).then(timing_scope);
        let timer = expired && self.mode & 0x10 != 0;
        if expired {
            if self.mode & 0x80 != 0 {
                self.load(at);
            } else {
                self.expiry = at.saturating_add(WRAP_DOTS * Grid::DOT);
            }
        }
        match phase {
            LINE_SAMPLE if reload => self.load(at),
            ANIMATION if self.divider == 0 => {
                self.animation = (self.animation + 1) & 7;
                self.divider = self.mode.to_be_bytes()[0];
            }
            ANIMATION => self.divider -= 1,
            _ => {}
        }
        Events {
            timer,
            vblank: phase == VBLANK,
        }
    }
}

fn deadline(at: u64, dots: u64) -> u64 {
    (at - at % Grid::DOT).saturating_add(dots * Grid::DOT)
}

fn field_slot(from: u64, offset: u64) -> u64 {
    let phase = from % Grid::FIELD;
    from.saturating_add(if phase <= offset {
        offset - phase
    } else {
        Grid::FIELD - phase + offset
    })
}

pub(crate) fn line(at: u64) -> usize {
    usize::try_from((at / Grid::LINE + FIELD_CUT_LINE as u64) % LINES as u64)
        .expect("physical line")
}

fn readable_v(at: u64) -> u16 {
    let next = line(at) + usize::from(at % Grid::LINE >= V_ADVANCE);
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
    #[must_use]
    pub fn at(at: u64) -> Self {
        let h = ((at % Grid::LINE) / Grid::DOT) as usize;
        let line = line(at);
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
