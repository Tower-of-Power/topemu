// SPDX-License-Identifier: MPL-2.0
//! Stock raster and optional revision controls. For the register map,
//! clocks, uncertainties and evidence see the crate specification §§1–9, 12.

use super::{
    FieldBoundary, HBLANK_CLOCKS, LINE_CLOCKS, PERIOD, TimingShell,
    objects::{Object, Player, Pulse},
};
use top_bus::av::{FrameSink, PixelCode, SourceId, Span};
use top_state::Pod;

pub const HBLANK: u32 = 1 << 16;
pub const VBLANK: u32 = 1 << 17;

// Write decodes and endpoints of contiguous register groups (§2).
const NUSIZ0: u8 = 0x04;
const NUSIZ1: u8 = 0x05;
const COLUP0: u8 = 0x06;
const COLUPF: u8 = 0x08;
const COLUBK: u8 = 0x09;
const CTRLPF: u8 = 0x0a;
const REFP0: u8 = 0x0b;
const REFP1: u8 = 0x0c;
const PF0: u8 = 0x0d;
const PF2: u8 = 0x0f;
const RESP0: u8 = 0x10;
const RESBL: u8 = 0x14;
const GRP0: u8 = 0x1b;
const GRP1: u8 = 0x1c;
const ENAM0: u8 = 0x1d;
const ENAM1: u8 = 0x1e;
const ENABL: u8 = 0x1f;
const HMP0: u8 = 0x20;
const HMBL: u8 = 0x24;
const VDELP0: u8 = 0x25;
const VDELP1: u8 = 0x26;
const VDELBL: u8 = 0x27;
const RESMP0: u8 = 0x28;
const RESMP1: u8 = 0x29;
const HMOVE: u8 = 0x2a;
const HMCLR: u8 = 0x2b;
const CXCLR: u8 = 0x2c;

/// §12. Class indices are player, missile, ball. All variations default off.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
#[allow(
    clippy::struct_excessive_bools,
    reason = "independent chip variations per §12"
)]
pub struct Revision {
    pub inverted: [bool; 3],
    pub late_reset: [bool; 3],
    pub short_late_motion: bool,
    pub slow_pf: bool,
    pub slow_colupf: bool,
    pub slow_colubk: bool,
    pub early_score: bool,
    pub slow_capture: bool,
}

#[must_use]
pub const fn function_mask(addr: u16) -> u8 {
    match addr & 15 {
        0..=5 | 7 => 0xc0,
        6 | 8..=13 => 0x80,
        _ => 0,
    }
}

// Source bits in register order. Precompute the sticky read-register
// contributions of each six-way overlap, independently of priority.
const PAIRS: [(u8, u8); 16] = [
    (2, 1),
    (2, 0),
    (3, 0),
    (3, 1),
    (0, 5),
    (0, 4),
    (1, 5),
    (1, 4),
    (2, 5),
    (2, 4),
    (3, 5),
    (3, 4),
    (4, 5),
    (6, 6),
    (0, 1),
    (2, 3),
];
const HITS: [u64; 64] = {
    let mut table = [0; 64];
    let mut sources = 0;
    while sources < 64 {
        let mut i = 0;
        while i < 16 {
            let (a, b) = PAIRS[i];
            if sources & (1 << a) != 0 && sources & (1 << b) != 0 {
                table[sources] |= (0x80 >> (i % 2)) << (8 * (i / 2));
            }
            i += 1;
        }
        sources += 1;
    }
    table
};

#[derive(Clone, Copy, Debug, Eq, PartialEq, Pod)]
pub struct Tia {
    #[id(1)]
    pub timing: TimingShell,
    #[id(2)]
    players: [Player; 2],
    #[id(3)]
    missiles: [Pulse; 2],
    #[id(4)]
    ball: Pulse,
    #[id(5)]
    colours: [u8; 4],
    #[id(6)]
    control: u8,
    #[id(7)]
    pf: [u8; 3],
    #[id(8)]
    reflect: bool,
    #[id(9)]
    cell: bool,
    #[id(10)]
    collisions: u64,
    #[id(11)]
    ordinal: u8,
    #[id(12)]
    extend: bool,
    // At most two earlier writes can still be in flight (one strobe
    // per three clocks, maximum latency six). Oldest first.
    #[id(14)]
    queue: [Option<[u8; 3]>; 2],
}

impl Tia {
    pub const COLD: Self = Self {
        timing: TimingShell::COLD,
        players: [Player::COLD; 2],
        missiles: [Pulse::COLD; 2],
        ball: Pulse::COLD,
        colours: [0; 4],
        control: 0,
        pf: [0; 3],
        reflect: false,
        cell: false,
        collisions: 0,
        ordinal: 0,
        extend: false,
        queue: [None; 2],
    };

    #[must_use]
    pub fn valid(&self) -> bool {
        self.timing.valid()
            && self.players.iter().all(|p| p.valid())
            && self.missiles.iter().all(|m| m.valid())
            && self.ball.valid()
            && self.ordinal <= 16
            && self.colours.iter().all(|c| *c < 128)
            && self.collisions & !HITS[63] == 0
            // Only a six-clock HMOVE can outlive a second CPU strobe.
            && (self.queue[1].is_none() || matches!(self.queue[0], Some([HMOVE, _, 1..=3])))
            && self.queue.iter().flatten().all(|&[r, _, n]| {
                let max = match r {
                    COLUPF | COLUBK | REFP0 | REFP1 | ENAM0..=ENABL => 1,
                    GRP0 | GRP1 | HMP0..=HMBL | HMCLR => 2,
                    PF0..=PF2 => 3,
                    HMOVE => 6,
                    _ => 0,
                };
                n > 0 && n <= max
            })
    }

    /// §9. Unused upper pins resolve to zero even on an offset with no
    /// function. Disconnected trigger inputs read high until TIA2.
    #[must_use]
    pub fn read(&self, address: u16, residue: u8) -> u8 {
        let data = match address & 15 {
            i @ 0..=7 => self.collisions.to_le_bytes()[usize::from(i)],
            12 | 13 => 0x80,
            _ => 0,
        };
        (data & function_mask(address)) | (residue & 0x3f)
    }

    fn object(&mut self, i: usize) -> &mut Object {
        match i {
            0 | 1 => &mut self.players[i].obj,
            2 | 3 => &mut self.missiles[i - 2].obj,
            _ => &mut self.ball.obj,
        }
    }

    fn blank(&self) -> bool {
        self.timing.hblank()
    }

    fn write(&mut self, r: u8, data: u8, rev: Revision) -> u8 {
        // The scale-transition b flag and narrow missile cancellation both include extended blank.
        let blank = self.blank();
        match r {
            NUSIZ0 | NUSIZ1 => {
                self.players[usize::from(r - NUSIZ0)].resize(data & 7, blank);
                self.missiles[usize::from(r - NUSIZ0)].resize(1 << ((data >> 4) & 3));
            }
            COLUPF if rev.slow_colupf => return 1,
            COLUBK if rev.slow_colubk => return 1,
            COLUP0..=COLUBK => self.colours[usize::from(r - COLUP0)] = data >> 1,
            CTRLPF => {
                self.control = data;
                self.ball.width = 1 << ((data >> 4) & 3);
            }
            REFP0 | REFP1 | GRP0..=ENABL => return 1,
            PF0..=PF2 => return 2 + u8::from(rev.slow_pf),
            RESP0..=RESBL => {
                let index = usize::from(r - RESP0);
                let late =
                    rev.late_reset[index / 2] && self.ordinal == 0 && self.object(index).moving;
                let c = if blank {
                    159 - u8::from(self.timing.position() >= 73) - u8::from(late)
                } else {
                    157
                };
                match index {
                    0 | 1 => self.players[index].reset(c),
                    2 | 3 => self.missiles[index - 2].reset(c, blank, false),
                    _ => self.ball.reset(c, blank, true),
                }
            }
            HMP0..=HMBL | HMCLR => return 2,
            VDELP0 | VDELP1 => self.players[usize::from(r - VDELP0)].delayed = data & 1 != 0,
            VDELBL => self.ball.delayed = data & 1 != 0,
            RESMP0 | RESMP1 => self.missiles[usize::from(r - RESMP0)].lock = data & 2 != 0,
            HMOVE => return 6,
            CXCLR => self.collisions = 0,
            _ => {}
        }
        0
    }

    fn retire(&mut self, r: u8, data: u8, n: u8, rev: Revision) -> bool {
        match r {
            COLUPF | COLUBK => self.colours[usize::from(r - COLUP0)] = data >> 1,
            REFP0 | REFP1 => self.players[usize::from(r - REFP0)].reflect = data & 8 != 0,
            PF0..=PF2 => self.pf[usize::from(r - PF0)] = data,
            GRP0 | GRP1 => {
                let player = usize::from(r - GRP0);
                if n == 1 {
                    self.players[player].live = data;
                    if player == 1 {
                        self.ball.old = self.ball.live;
                    }
                    if rev.slow_capture {
                        return true;
                    }
                }
                let other = &mut self.players[1 - player];
                other.old = other.live;
            }
            ENAM0 | ENAM1 => self.missiles[usize::from(r - ENAM0)].live = data & 2 != 0,
            ENABL => self.ball.live = data & 2 != 0,
            HMP0..=HMBL => self.object(usize::from(r - HMP0)).stop = (data >> 4) ^ 8,
            HMOVE => {
                self.ordinal = 0;
                self.extend = true;
                for j in 0..5 {
                    self.object(j).moving = true;
                }
            }
            HMCLR => {
                for j in 0..5 {
                    self.object(j).stop = 8;
                }
            }
            _ => {}
        }
        false
    }

    fn effects(&mut self, write: Option<(u8, u8)>, rev: Revision) {
        let incoming = write.and_then(|(r, d)| {
            let n = self.write(r, d, rev);
            (n != 0).then_some([r, d, n])
        });
        if self.queue[0].is_none() {
            self.queue[0] = incoming;
            return;
        }
        let mut used = 0;
        for [r, d, n] in self.queue.into_iter().flatten() {
            let next = if matches!(r, GRP0 | GRP1) {
                if self.retire(r, d, n, rev) { 2 } else { 0 }
            } else if n == 1 {
                self.retire(r, d, n, rev);
                0
            } else {
                n - 1
            };
            if next != 0 {
                self.queue[used] = Some([r, d, next]);
                used += 1;
            }
        }
        if used < 2 {
            self.queue[used] = incoming;
        }
        if used == 0 {
            self.queue[1] = None;
        }
    }

    fn playfield(&mut self, h: u16) -> bool {
        if h < HBLANK_CLOCKS {
            return false;
        }
        let x = h - HBLANK_CLOCKS;
        if x == 0 || x == 79 {
            self.reflect = self.control & 1 != 0;
        }
        if x % 4 == 0 {
            let cell = if x >= 80 && self.reflect {
                39 - x / 4
            } else {
                (x / 4) % 20
            };
            self.cell = match cell {
                0..=3 => self.pf[0] & (16 << cell) != 0,
                4..=11 => self.pf[1] & (1 << (11 - cell)) != 0,
                _ => self.pf[2] & (1 << (cell - 12)) != 0,
            };
        }
        self.cell
    }

    fn colour(&self, sources: usize, h: u16, rev: Revision) -> u8 {
        let score = self.control & 6 == 2;
        let index = if self.control & 4 != 0 && sources & 0x30 != 0 {
            2
        } else if sources & 5 != 0 {
            0
        } else if score && sources & 32 != 0 {
            usize::from(h >= 148 - u16::from(rev.early_score))
        } else if sources & 0x0a != 0 {
            1
        } else if sources & 0x30 != 0 {
            2
        } else {
            3
        };
        self.colours[index]
    }

    fn motion(&mut self, h: u16, rev: Revision) -> u8 {
        if h % 4 != 0 {
            return 0;
        }
        let mut accepted = 0;
        let ordinal = self.ordinal & 15;
        if self.ball.obj.moving {
            self.ball.sampled = self.ball.obj.c;
        }
        for i in 0..5 {
            let obj = self.object(i);
            if obj.moving {
                obj.moving = ordinal != obj.stop;
                if obj.moving && !(h == 0 && rev.short_late_motion) {
                    accepted |= 1 << i;
                }
            }
        }
        if accepted != 0 || (h == 0 && rev.short_late_motion) {
            self.ordinal = (self.ordinal + 1).min(16);
        }
        accepted
    }

    /// All work that a read at e can observe happens at CC start.
    pub fn start_clock(&mut self, write: Option<(u8, u8)>, rev: Revision) -> PixelCode {
        self.timing.start_clock(write);
        self.effects(write, rev);
        let h = self.timing.h;
        let pos = self.timing.position();
        let accepted = self.motion(h, rev);
        if h == 0 {
            self.extend = false;
            self.timing.bar = false;
        }
        if h == 67 {
            self.timing.bar = self.extend;
        }
        let blank = self.blank();
        let step = if blank {
            accepted
        } else {
            let [p, m, b] = rev.inverted;
            !(accepted & ((3 * u8::from(p)) | (12 * u8::from(m)) | (16 * u8::from(b))))
        };
        // In HBLANK, sample collisions from object outputs after any extra motion clock.
        let mut sources = usize::from(self.playfield(pos)) << 5;
        for i in 0..2 {
            let p = &mut self.players[i];
            let m = &mut self.missiles[i];
            let pp = p.pixel();
            let mp = m.pixel();
            if step & (1 << i) != 0 {
                p.tick();
            }
            if step & (4 << i) != 0 {
                m.tick(p.pattern, false, !blank, h);
            }
            if !blank {
                p.track(m);
            }
            sources |= usize::from(if blank { p.pixel() } else { pp }) << i;
            sources |= usize::from(if blank { m.pixel() } else { mp }) << (2 + i);
        }
        let bp = self.ball.pixel();
        if step & 16 != 0 {
            self.ball.tick(0, true, !blank, h);
        }
        sources |= usize::from(if blank { self.ball.pixel() } else { bp }) << 4;
        if !self.timing.video_blank {
            self.collisions |= HITS[sources];
        }
        let code = if blank || self.timing.video_blank {
            PixelCode::SOURCE_BLANK
                | (u32::from(blank) * HBLANK)
                | (u32::from(self.timing.video_blank) * VBLANK)
        } else {
            u32::from(self.colour(sources, pos, rev))
        };
        PixelCode((SourceId::Tia as u32) << 24 | code)
    }

    /// Catch up a half-open interval of Md ticks through at most one line.
    /// The caller splits at a TIA access. It handles the final tick
    /// separately for a bus strobe that can qualify a field.
    ///
    /// # Panics
    /// Panics if the interval crosses a line wrap.
    pub fn run(
        &mut self,
        from: u64,
        to: u64,
        mut pending: Option<(u8, u8)>,
        rev: Revision,
        output: &mut impl FrameSink,
    ) -> Option<FieldBoundary> {
        let mut codes = [PixelCode(0); LINE_CLOCKS as usize];
        let mut count = 0;
        let raster = self.timing.field_wraps;
        let period = u64::from(PERIOD);
        let mut at = from - from % period;
        let first = from.div_ceil(period) * period;
        let mut boundary = None;
        while at < to {
            if at >= from {
                codes[count] = self.start_clock(pending.take(), rev);
                count += 1;
            }
            at += period;
            if at <= to {
                boundary = self.timing.end_clock(at, None);
                assert!(self.timing.h != 0 || at == to, "TIA run crossed line wrap");
            }
        }
        if count != 0 {
            output.span(
                Span {
                    raster,
                    start: first,
                    period: PERIOD,
                },
                &codes[..count],
            );
        }
        boundary
    }
}

#[cfg(test)]
mod tests;
