// SPDX-License-Identifier: MPL-2.0
//! Stock raster and optional revision controls. For the register map,
//! clocks, uncertainties and evidence see the crate specification §§1–9, 12.
//!
//! # Catch-up fast paths
//!
//! [`Tia::start_clock`] is the one-colour-clock reference. [`Tia::run`]
//! must give the same pixels, collisions and chip state for any cut, so its
//! shortcuts only skip work that cannot change anything:
//!
//! - While every object is idle (no draw live, nothing moving) a clock
//!   changes only the playfield, the collision latches and the beam. The
//!   object counters owe their ticks and are advanced when next read.
//! - In blank only a motion clock ticks an object, so the other clocks
//!   reuse the object pixels from the last one.
//! - With nothing queued, moving or locked, the objects are independent
//!   of each other. A stretch of picture clocks runs object by object and
//!   the pixels combine as bit masks. An idle object skips to its next
//!   decode count.
//!
//! The tests compare `run` with the one-clock loop under random cuts, writes
//! and revisions, and pin its output to a hash recorded before the shortcuts.

use super::{
    FieldBoundary, HBLANK_CLOCKS, LINE_CLOCKS, PERIOD, QueuedWrite, TiaView, TimingShell,
    objects::{Object, Player, Pulse},
};
use top_bus::av::{FrameSink, PixelCode, SourceId, Span};
use top_state::Pod;

pub const HBLANK: u32 = 1 << 16;
pub const VBLANK: u32 = 1 << 17;

/// Debug tags. A sink that answers `wants_palette` receives, before each colour
/// span, a parallel span with one tag per colour clock: the six object sources
/// that were lit (bit 0 P0, 1 P1, 2 M0, 3 M1, 4 BL, 5 PF) in the low bits, and
/// [`TAG_PRIORITY`] or [`TAG_SCORE`] when CTRLPF reorders the playfield. The
/// colour spans themselves are identical with or without tags.
pub const TAG_SOURCES: u32 = 0x3f;
/// CTRLPF bit 2 at the clock: playfield and ball above the players and missiles.
pub const TAG_PRIORITY: u32 = 1 << 8;
/// Score mode (CTRLPF bit 1 with bit 2 clear): the playfield takes a player's
/// colour and beats player 1 and missile 1.
pub const TAG_SCORE: u32 = 1 << 9;

#[allow(clippy::cast_possible_truncation, reason = "six source bits")]
fn tag(sources: usize, control: u8) -> u32 {
    (sources as u32 & TAG_SOURCES)
        | (u32::from(control & 4 != 0) * TAG_PRIORITY)
        | (u32::from(control & 6 == 2) * TAG_SCORE)
}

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
static HITS: [u64; 64] = {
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
        self.valid_with_sync_origin(false)
    }

    /// Validate a board that can begin field detection while VSYNC is high.
    #[must_use]
    pub fn valid_with_sync_origin(&self, reanchored: bool) -> bool {
        self.timing.valid_with_sync_origin(reanchored)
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

    /// The registers, counters and latches the debugger shows, copied without
    /// any effect on the chip.
    #[must_use]
    pub fn view(&self) -> TiaView {
        let [p0, p1] = self.players;
        let [m0, m1] = self.missiles;
        // The missile width is stored as 1 << NUSIZ bits 5:4.
        let nusiz = |p: Player, m: Pulse| {
            let size = match m.width {
                2 => 1,
                4 => 2,
                8 => 3,
                _ => 0,
            };
            (p.pattern & 7) | size << 4
        };
        TiaView {
            players: [p0.view(), p1.view()],
            missiles: [m0.view_missile(p0.pattern), m1.view_missile(p1.pattern)],
            ball: self.ball.view_ball(),
            nusiz: [nusiz(p0, m0), nusiz(p1, m1)],
            colours: self.colours.map(|c| c << 1),
            control: self.control,
            playfield: self.pf,
            collisions: core::array::from_fn(|i| self.collisions.to_le_bytes()[i] & 0xc0),
            hmove_step: self.ordinal,
            hmove_on_line: self.extend,
            queued: self.queue.map(|write| {
                write.map(|[register, data, clocks]| QueuedWrite {
                    register,
                    data,
                    clocks,
                })
            }),
        }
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

    /// Write zero to every register from `$2C` down to `$04`, once each in
    /// descending address order, and let each write take effect at once. A
    /// board uses it to stand in for a loader that clears the chip before it
    /// hands over: the picture registers, strobes and collision latches end as
    /// that sequence leaves them, with the position resets taken at the clock
    /// now pending. Writes still in flight are superseded. `VSYNC`, `VBLANK`,
    /// `WSYNC` and `RSYNC` are not written.
    pub fn zero_registers(&mut self, rev: Revision) {
        for r in (NUSIZ0..=CXCLR).rev() {
            let n = self.write(r, 0, rev);
            if n != 0 && self.retire(r, 0, n, rev) {
                // A slow capture retires the second half of a graphics write.
                self.retire(r, 0, 2, rev);
            }
        }
        self.queue = [None, None];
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

    /// `n` calls of [`Self::playfield`] from `h0` (picture clocks only),
    /// as a bit mask. The cell latches once per four clocks, so a run of
    /// clocks sharing a cell is filled at once.
    fn playfield_run(&mut self, h0: u16, n: u16) -> u64 {
        if self.pf == [0; 3] && !self.cell {
            if h0 == HBLANK_CLOCKS || (h0..h0 + n).contains(&(HBLANK_CLOCKS + 79)) {
                self.reflect = self.control & 1 != 0;
            }
            return 0;
        }
        let mut mask = 0;
        let mut k = 0;
        while k < n {
            let x = h0 + k - HBLANK_CLOCKS;
            if x % 4 == 0 {
                self.playfield(h0 + k);
            }
            let run = (4 - x % 4).min(n - k);
            if (x..x + run).contains(&79) {
                self.reflect = self.control & 1 != 0;
            }
            mask |= (u64::from(self.cell) * (u64::MAX >> (64 - run))) << k;
            k += run;
        }
        mask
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
        self.video(rev)
    }

    /// The picture half of a colour clock, after writes have taken effect.
    #[inline]
    fn video(&mut self, rev: Revision) -> PixelCode {
        self.video_with(rev).0
    }

    /// [`Self::video`] and the object sources of the clock (bit order of
    /// [`TAG_SOURCES`]). The tagged run reads the sources; every other caller
    /// drops them, and the inlined body is the one it had before.
    #[allow(
        clippy::inline_always,
        reason = "the plain clock must compile to the body it had before the tags"
    )]
    #[inline(always)]
    fn video_with(&mut self, rev: Revision) -> (PixelCode, usize) {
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
        let blank = pos < if self.timing.bar { 76 } else { HBLANK_CLOCKS };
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
        (PixelCode(SourceId::Tia.pixel_tag() | code), sources)
    }

    /// Ticks before an object decode, when no draw is live or moving.
    fn idle_budget(&self) -> Option<u8> {
        let [p0, p1] = &self.players;
        let [m0, m1] = &self.missiles;
        if !(p0.idle() && p1.idle() && m0.idle() && m1.idle() && self.ball.idle()) {
            return None;
        }
        Some(
            p0.distance()
                .min(p1.distance())
                .min(m0.distance(p0.pattern))
                .min(m1.distance(p1.pattern))
                .min(self.ball.distance(0)),
        )
    }

    /// Apply the object ticks that a lean run still owes.
    fn settle(&mut self, lean: &mut Lean) {
        if lean.owed != 0 {
            let n = u16::from(lean.owed);
            for player in &mut self.players {
                player.skip(n);
            }
            for missile in &mut self.missiles {
                missile.skip(n);
            }
            self.ball.skip(n);
            lean.owed = 0;
        }
    }

    /// Pixel bits of the five objects in source order.
    fn object_sources(&self) -> u8 {
        let [p0, p1] = &self.players;
        let [m0, m1] = &self.missiles;
        u8::from(p0.pixel())
            | u8::from(p1.pixel()) << 1
            | u8::from(m0.pixel()) << 2
            | u8::from(m1.pixel()) << 3
            | u8::from(self.ball.pixel()) << 4
    }

    /// Classify the sequencers for the lean path.
    fn assess(&self, blank: bool) -> Lean {
        if let Some(budget) = self.idle_budget() {
            return Lean {
                idle: Some(budget),
                ..Lean::OFF
            };
        }
        if blank {
            let moving = self.players.iter().any(|p| p.obj.moving)
                || self.missiles.iter().any(|m| m.obj.moving)
                || self.ball.obj.moving;
            return Lean {
                held: Some((self.object_sources(), moving)),
                ..Lean::OFF
            };
        }
        Lean::OFF
    }

    /// One colour clock of a catch-up. While no object ticks, a clock
    /// changes only the playfield, the collision latches and the beam, so
    /// it skips the object sequencers. Idle objects count their ticks in
    /// `lean.owed`. In blank only a motion clock ticks anything, so the
    /// other clocks reuse the object pixels held in `lean.held`.
    fn clock(&mut self, write: Option<(u8, u8)>, rev: Revision, lean: &mut Lean) -> PixelCode {
        if write.is_some() || self.queue[0].is_some() {
            // Sequencer counters must be current before a write reads them.
            self.settle(lean);
            self.timing.start_clock(write);
            self.effects(write, rev);
            lean.known = false;
        } else {
            self.timing.start_clock(None);
        }
        let h = self.timing.h;
        // RSYNC moves the beam off h, and a short late motion clock at h=0
        // advances the ordinal: both stay on the general path.
        if self.timing.rsync_origin.is_none() && !(h == 0 && rev.short_late_motion) {
            if h == 0 {
                self.extend = false;
                self.timing.bar = false;
            }
            if h == 67 {
                self.timing.bar = self.extend;
            }
            let blank = h < if self.timing.bar { 76 } else { HBLANK_CLOCKS };
            if !lean.known {
                let owed = lean.owed;
                *lean = self.assess(blank);
                lean.owed = owed;
                lean.known = true;
            }
            let objects = match (lean.idle, lean.held) {
                (Some(_), _) if blank => Some(0),
                (Some(budget), _) if budget != 0 => {
                    lean.idle = Some(budget - 1);
                    lean.owed += 1;
                    Some(0)
                }
                (None, Some((sources, moving))) if blank && !(moving && h % 4 == 0) => {
                    Some(sources)
                }
                _ => None,
            };
            if let Some(objects) = objects {
                let sources = usize::from(objects) | usize::from(self.playfield(h)) << 5;
                let video_blank = self.timing.video_blank;
                if !video_blank {
                    self.collisions |= HITS[sources];
                }
                let code = if blank || video_blank {
                    PixelCode::SOURCE_BLANK
                        | (u32::from(blank) * HBLANK)
                        | (u32::from(video_blank) * VBLANK)
                } else {
                    u32::from(self.colour(sources, h, rev))
                };
                return PixelCode(SourceId::Tia.pixel_tag() | code);
            }
        }
        self.settle(lean);
        lean.known = false;
        self.video(rev)
    }

    /// No object moves or locks, so the objects are independent of one
    /// another and of the beam position.
    fn still(&self) -> bool {
        !(self.missiles.iter().any(|m| m.lock || m.obj.moving)
            || self.players.iter().any(|p| p.obj.moving)
            || self.ball.obj.moving)
    }

    /// Render `n` picture clocks from `h0`, none of them in blank, while
    /// the chip is `still`. Each object runs the whole stretch on its own
    /// and the pixels combine as bit masks (bit k is clock k), so an idle
    /// object or a plain background costs almost nothing. The caller owns
    /// the beam and the queue.
    fn render(&mut self, h0: u16, n: u16, rev: Revision, out: &mut [PixelCode]) {
        let [p0, p1] = &mut self.players;
        let [m0, m1] = &mut self.missiles;
        let mut masks = [
            p0.run(n),
            p1.run(n),
            m0.run(p0.pattern, false, n, h0),
            m1.run(p1.pattern, false, n, h0),
            self.ball.run(0, true, n, h0),
            0,
        ];
        masks[5] = self.playfield_run(h0, n);
        let video_blank = self.timing.video_blank;
        let any = masks.iter().fold(0, |all, mask| all | mask);
        // Sources with any lit clock. A pair can collide only when both
        // of its sources are lit, and the table knows which pairs those are.
        let lit = masks
            .iter()
            .enumerate()
            .fold(0, |bits, (i, &mask)| bits | usize::from(mask != 0) << i);
        if !video_blank && HITS[lit] != 0 {
            for (i, &(first, second)) in PAIRS.iter().enumerate() {
                // Pair (6, 6) is an inert sentinel with no mask; `&&` keeps it unindexed.
                if first != 6 && masks[usize::from(first)] & masks[usize::from(second)] != 0 {
                    self.collisions |= (0x80 >> (i % 2)) << (8 * (i / 2));
                }
            }
        }
        let tia = SourceId::Tia.pixel_tag();
        let background = u32::from(self.colours[3]);
        let out = &mut out[..usize::from(n)];
        if video_blank {
            out.fill(PixelCode(tia | PixelCode::SOURCE_BLANK | VBLANK));
        } else if any == 0 {
            out.fill(PixelCode(tia | background));
        } else {
            for (k, slot) in (0..n).zip(out.iter_mut()) {
                let code = if (any >> k) & 1 == 0 {
                    background
                } else {
                    let bit = |i: usize| ((masks[i] >> k) & 1) as usize;
                    let sources = bit(0)
                        | bit(1) << 1
                        | bit(2) << 2
                        | bit(3) << 3
                        | bit(4) << 4
                        | bit(5) << 5;
                    u32::from(self.colour(sources, h0 + k, rev))
                };
                *slot = PixelCode(tia | code);
            }
        }
    }

    /// Whether the next picture clock can join a segment (see
    /// [`Self::segments`]) with `pending` as its write. Timing writes
    /// (VSYNC to RSYNC), HMOVE and the missile locks go through the general
    /// path: they move the beam, start motion or bind objects together.
    /// Objects that already move or lock make [`Self::still`] false, which
    /// refuses the segment as well.
    fn segment_ready(&self, pending: Option<(u8, u8)>) -> bool {
        let t = &self.timing;
        t.h >= if t.bar { 76 } else { HBLANK_CLOCKS }
            && t.rsync_origin.is_none()
            && t.blank_next_clock.is_none()
            && pending.is_none_or(|(r, _)| r >= NUSIZ0 && !matches!(r, RESMP0 | RESMP1 | HMOVE))
            && !self.queue.iter().flatten().any(|&[r, ..]| r == HMOVE)
            && self.still()
    }

    /// Clocks, counting the next one, whose register state is the same: no
    /// queued write retires before the clock after them. A graphics write
    /// retires at the first call that follows it, so it counts as one; a
    /// `slow_capture` graphics write retires in two steps (live, then the
    /// other player's old copy) and is split at both.
    fn quiet_clocks(&self) -> u16 {
        self.queue
            .iter()
            .flatten()
            .map(|&[r, _, n]| {
                if matches!(r, GRP0 | GRP1) {
                    1
                } else {
                    u16::from(n)
                }
            })
            .fold(u16::MAX, u16::min)
    }

    /// Render up to `starts` picture clocks from the beam, the last of
    /// them cut short when `partial`. The write in `pending` lands on the
    /// first clock. The clocks split only where a queued write retires, so
    /// a write costs one segment instead of a run of general clocks. Each
    /// segment runs [`Self::render`] over registers that do not change.
    /// Returns the clocks written to `out`; the beam ends after them, or
    /// at the cut clock.
    fn segments(
        &mut self,
        starts: u16,
        partial: bool,
        pending: &mut Option<(u8, u8)>,
        rev: Revision,
        out: &mut [PixelCode],
    ) -> u16 {
        // The last clock of a line wraps the beam, so it stays general.
        let room = u16::try_from(out.len()).unwrap_or(u16::MAX);
        let limit = starts
            .min(LINE_CLOCKS.saturating_sub(1 + self.timing.h))
            .min(room);
        let mut done = 0;
        while done < limit && self.segment_ready(*pending) {
            // The write is not a timing write, so only the queue sees it.
            self.effects(pending.take(), rev);
            let n = (limit - done).min(self.quiet_clocks()).min(64);
            self.render(self.timing.h, n, rev, &mut out[usize::from(done)..]);
            // The registers hold, so the queue only counts down.
            if self.queue[0].is_some() {
                for _ in 1..n {
                    self.effects(None, rev);
                }
            }
            done += n;
            self.timing
                .skip_clocks(n - u16::from(partial && done == starts));
        }
        done
    }

    /// Run colour-clock starts without a new bus write. The state initially
    /// holds the preceding start (except at power-on tick zero), and ends
    /// at the last start, before its trailing edge. The callback receives
    /// each part of a scanline with its physical horizontal position.
    pub fn run_clock_starts(
        &mut self,
        mut at: u64,
        period: u64,
        mut clocks: u64,
        rev: Revision,
        mut emit: impl FnMut(u64, u16, u16, &[PixelCode]),
    ) {
        let mut pixels = [PixelCode(0); LINE_CLOCKS as usize];
        let mut lean = Lean::OFF;
        while clocks != 0 {
            if at != 0 {
                self.timing.end_clock(at, None);
            }
            let h = self.timing.h;
            let x = self.timing.position();
            let raster = self.timing.raster();
            let n = u16::try_from(clocks.min(u64::from(LINE_CLOCKS - h))).unwrap_or_default();
            let out = &mut pixels[..usize::from(n)];
            let mut done = 0;
            while done < n {
                let h = self.timing.h;
                let rest = &mut out[usize::from(done)..];
                let mut count = 0;
                if self.queue[0].is_none() && self.timing.blank_next_clock.is_none() {
                    if h < 67 && !rev.short_late_motion && self.still() {
                        if h == 0 {
                            self.extend = false;
                            self.timing.bar = false;
                        }
                        count = (n - done).min(67 - h);
                        let blank = self.timing.video_blank;
                        if !blank {
                            self.collisions |= HITS[usize::from(self.object_sources())];
                        }
                        rest[..usize::from(count)].fill(PixelCode(
                            SourceId::Tia.pixel_tag()
                                | PixelCode::SOURCE_BLANK
                                | HBLANK
                                | (u32::from(blank) * VBLANK),
                        ));
                        self.timing.skip_clocks(count - 1);
                    } else if self.segment_ready(None) {
                        self.settle(&mut lean);
                        // Keep the final clock held at its start. The next
                        // iteration supplies its trailing edge.
                        let starts = (n - done).min(LINE_CLOCKS - 1 - h);
                        count = self.segments(starts, true, &mut None, rev, rest);
                        lean.known = false;
                    }
                }
                if count == 0 {
                    rest[0] = self.clock(None, rev, &mut lean);
                    count = 1;
                }
                done += count;
                if done != n {
                    self.timing.end_clock(at + u64::from(done) * period, None);
                }
            }
            emit(at, raster, x, out);
            clocks -= u64::from(n);
            at += u64::from(n) * period;
        }
        self.settle(&mut lean);
    }

    /// Catch up a half-open interval of Md ticks through at most one line.
    /// The caller splits at a TIA access. It handles the final tick
    /// separately for a bus strobe that can qualify a field. A sink that asks for
    /// palette attribution gets the debug tags too (see [`TAG_SOURCES`]). That test
    /// is the one cost the tags put on unarmed Play: a load and a branch per call.
    ///
    /// # Panics
    /// Panics if the interval crosses a line wrap.
    pub fn run(
        &mut self,
        from: u64,
        to: u64,
        pending: Option<(u8, u8)>,
        rev: Revision,
        output: &mut impl FrameSink,
    ) -> Option<FieldBoundary> {
        if output.wants_palette() {
            return self.run_tagged(from, to, pending, rev, output);
        }
        let period = u64::from(PERIOD);
        let clocks = to.div_ceil(period) - from.div_ceil(period);
        if clocks <= 16 {
            self.run_in::<16>(from, to, pending, rev, output)
        } else {
            self.run_in::<64>(from, to, pending, rev, output)
        }
    }

    /// [`Self::run`] for a sink that wants the debug tags: one general clock at a
    /// time, the one-clock reference of this module, so the pixels are the ones
    /// `run` gives for the same cut. Each colour span is preceded by a parallel
    /// span of tags (see [`TAG_SOURCES`]). Only a sink that asks for palette
    /// attribution reaches it, so the normal path pays one test per call.
    #[cold]
    fn run_tagged(
        &mut self,
        from: u64,
        to: u64,
        mut pending: Option<(u8, u8)>,
        rev: Revision,
        output: &mut impl FrameSink,
    ) -> Option<FieldBoundary> {
        const N: usize = 16;
        let mut codes = [PixelCode(0); N];
        let mut tags = [PixelCode(0); N];
        let mut count = 0;
        let raster = self.timing.field_wraps;
        let period = u64::from(PERIOD);
        let mut at = from - from % period;
        let mut start = from.div_ceil(period) * period;
        let mut boundary = None;
        while at < to {
            if at >= from {
                if count == N {
                    emit(output, raster, start, &codes[..count], &tags[..count]);
                    start = at;
                    count = 0;
                }
                self.timing.start_clock(pending);
                self.effects(pending.take(), rev);
                let (code, sources) = self.video_with(rev);
                codes[count] = code;
                tags[count] = PixelCode(tag(sources, self.control));
                count += 1;
            }
            at += period;
            if at <= to {
                boundary = self.timing.end_clock(at, None);
                assert!(self.timing.h != 0 || at == to, "TIA run crossed line wrap");
            }
        }
        if count != 0 {
            emit(output, raster, start, &codes[..count], &tags[..count]);
        }
        boundary
    }

    fn run_in<const N: usize>(
        &mut self,
        from: u64,
        to: u64,
        mut pending: Option<(u8, u8)>,
        rev: Revision,
        output: &mut impl FrameSink,
    ) -> Option<FieldBoundary> {
        let mut codes = [PixelCode(0); N];
        let mut count = 0;
        let raster = self.timing.field_wraps;
        let period = u64::from(PERIOD);
        let mut at = from - from % period;
        let mut start = from.div_ceil(period) * period;
        let mut boundary = None;
        let mut lean = Lean::OFF;
        while at < to {
            if at >= from {
                if count == N {
                    output.span(
                        Span {
                            raster,
                            start,
                            period: u64::from(PERIOD),
                        },
                        &codes,
                    );
                    start = at;
                    count = 0;
                }
                if self.segment_ready(pending) {
                    self.settle(&mut lean);
                    let starts = u16::try_from((to - at).div_ceil(period)).unwrap_or(u16::MAX);
                    let partial = (to - at) % period != 0;
                    let done =
                        self.segments(starts, partial, &mut pending, rev, &mut codes[count..]);
                    if done != 0 {
                        lean.known = false;
                        count += usize::from(done);
                        at += u64::from(done) * period;
                        boundary = None;
                        continue;
                    }
                }
                codes[count] = self.clock(pending.take(), rev, &mut lean);
                count += 1;
            }
            at += period;
            if at <= to {
                boundary = self.timing.end_clock(at, None);
                assert!(self.timing.h != 0 || at == to, "TIA run crossed line wrap");
            }
        }
        self.settle(&mut lean);
        if count != 0 {
            output.span(
                Span {
                    raster,
                    start,
                    period: u64::from(PERIOD),
                },
                &codes[..count],
            );
        }
        boundary
    }
}

/// One colour span and its parallel tags, in the order a tagging sink expects.
fn emit(
    output: &mut impl FrameSink,
    raster: u16,
    start: u64,
    codes: &[PixelCode],
    tags: &[PixelCode],
) {
    output.palette_span(tags);
    output.span(
        Span {
            raster,
            start,
            period: u64::from(PERIOD),
        },
        codes,
    );
}

/// Catch-up bookkeeping for the lean path of `clock`.
struct Lean {
    /// The classification below holds until the next write or general clock.
    known: bool,
    /// Every object is idle: ticks left before one reaches a decode count.
    idle: Option<u8>,
    /// Object pixel bits and whether any object is moving, in blank.
    held: Option<(u8, bool)>,
    /// Ticks the idle counters have not yet been advanced by.
    owed: u8,
}

impl Lean {
    const OFF: Self = Self {
        known: false,
        idle: None,
        held: None,
        owed: 0,
    };
}

#[cfg(test)]
mod tests;
