// SPDX-License-Identifier: MPL-2.0
//! The processors' time, and the adapter between an SH7604 and the board.
//!
//! # Two kinds of time
//!
//! A processor counts its own clocks, and the board says what a clock is worth.
//! `top-sh7604` keeps time in units of a seventh of a clock, from power on.
//! Here such an instant is a [`LocalTime`], a number of whole system clocks.
//! The time of the board is a tick of [`SaturnTimebase`]. A [`ClockOrigin`]
//! relates them:
//!
//! ```text
//! domain tick = origin tick + (clocks - origin clocks) x ticks per clock
//! ```
//!
//! Before the origin the same line holds with the ticks per clock that were in
//! force until then.
//!
//! **Invariant.** Every instant that crosses the adapter is a whole number of
//! system clocks, so its count of units is divisible by seven and the
//! conversion to ticks has no remainder.
//!
//! # Rules
//!
//! 1. **Clock change.** Both processors share one origin, so a comparison of
//!    the two needs no conversion. A change moves the origin to the clock that
//!    the processor ahead has reached. Every request so far lies before that
//!    edge and keeps its tick, and every later one follows it, so the time of
//!    the board never goes back. The processor behind finishes the clocks up to
//!    the edge at their old length. No clock is lost or added, so the on-chip
//!    timers and the open occupancy of the bus, which are counts of clocks, go
//!    on unchanged. The next change waits until both have passed the edge.
//! 2. **Instants of other clocks.** The sound chip, the SMPC and the CD block
//!    keep their own exact time. Only the instant at which a processor's pin
//!    sees them is rounded, up to the next edge of the system clock. The delay
//!    is less than one clock: at most 20,190 ticks (352 dots) or 21,514 (320
//!    dots) on NTSC, and 45,078 or 48,034 on PAL. That is under 38 ns.
//!    [`ClockOrigin::clock_at`] does it once, at delivery, and the pin keeps
//!    the result.
//! 3. **The wrong label.** The processor marks its requests as Mega Drive
//!    time, which on this machine they are not. This module reads the bare
//!    count and drops the mark. `docs/process/HACKS.md` has the debt, and the
//!    test `time_labels` keeps the mark out of every other Saturn module.
//! 4. **Overflow.** Conversions saturate at `u64::MAX`, the sentinel of
//!    ADR-0056 §2. This module does not check the horizon: the step loop, which
//!    is not written yet, must refuse a deadline beyond it.
//! 5. **DMA.** The controller inside a processor has its own time, which lags
//!    while it is idle. The caller of `Sh7604::run_dma_at` passes the clock
//!    that the processor has reached as the lower bound of a new transfer.

use top_bus::{
    Access, AsyncIn, Bus, Cycle, CycleKind, CycleReq, CycleStatus, Finish, Limit, Master, Received,
    SampleAt, Size, Stop,
};
use top_sh7604::{Inputs, Sh7604};
use top_state::Pod;
use top_time::{SaturnClock, SaturnTimebase, Time};

/// Units of the processor crate in one clock.
const UNITS: u64 = top_time::SH2_TICKS as u64;

/// An instant on the system clock: whole clocks since power on.
#[derive(Clone, Copy, Debug, Default, Eq, Ord, PartialEq, PartialOrd, Pod)]
pub struct LocalTime {
    #[id(1)]
    clocks: u64,
}

impl LocalTime {
    #[must_use]
    pub const fn from_clocks(clocks: u64) -> Self {
        Self { clocks }
    }

    #[must_use]
    pub const fn clocks(self) -> u64 {
        self.clocks
    }

    /// The instant `clocks` later.
    #[must_use]
    pub const fn after(self, clocks: u64) -> Self {
        Self::from_clocks(self.clocks.saturating_add(clocks))
    }

    /// The first clock edge at or after an instant of the processor crate. By
    /// the invariant that is the instant itself.
    pub(crate) const fn from_units(units: u64) -> Self {
        Self::from_clocks(units.div_ceil(UNITS))
    }

    const fn units(self) -> u64 {
        self.clocks.saturating_mul(UNITS)
    }
}

/// How the clocks of the processors lie on the ticks of the board. Saved. A
/// loaded value must pass [`Self::is_valid`] before it is used.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Pod)]
pub struct ClockOrigin {
    #[id(1)]
    tick: u64,
    #[id(2)]
    clock: LocalTime,
    /// The length of a clock from the origin on.
    #[id(3)]
    ticks_per_clock: u64,
    /// The length of a clock before the origin.
    #[id(4)]
    ticks_before: u64,
}

impl ClockOrigin {
    /// Clock 0 is tick 0.
    #[must_use]
    pub const fn power_on(time: SaturnTimebase, setting: SaturnClock) -> Self {
        let ticks_per_clock = time.system_clock(setting);
        Self {
            tick: 0,
            clock: LocalTime::from_clocks(0),
            ticks_per_clock,
            ticks_before: ticks_per_clock,
        }
    }

    #[must_use]
    pub const fn ticks_per_clock(&self) -> u64 {
        self.ticks_per_clock
    }

    /// The tick of a clock edge, exact.
    #[must_use]
    pub const fn time_of(&self, at: LocalTime) -> Time {
        let tick = match at.clocks.checked_sub(self.clock.clocks) {
            Some(after) => self
                .tick
                .saturating_add(after.saturating_mul(self.ticks_per_clock)),
            None => self
                .tick
                .saturating_sub((self.clock.clocks - at.clocks).saturating_mul(self.ticks_before)),
        };
        Time::saturn(tick)
    }

    /// The first clock edge at or after an instant of the board (rule 2).
    #[must_use]
    pub const fn clock_at(&self, at: Time) -> LocalTime {
        match at.edge.checked_sub(self.tick) {
            Some(after) => self.clock.after(after.div_ceil(self.ticks_per_clock)),
            None => LocalTime::from_clocks(
                self.clock
                    .clocks
                    .saturating_sub((self.tick - at.edge) / self.ticks_before),
            ),
        }
    }

    /// Change the length of a clock from the edge that the processor ahead has
    /// reached, and return that edge. `None`: a processor has yet to pass the
    /// edge of the change before, and nothing is changed.
    #[must_use = "a refused change has to be made later"]
    pub fn change(
        &mut self,
        time: SaturnTimebase,
        setting: SaturnClock,
        reached: [LocalTime; 2],
    ) -> Option<LocalTime> {
        if reached.iter().any(|&at| at < self.clock) {
            return None;
        }
        let edge = reached[0].max(reached[1]);
        *self = Self {
            tick: self.time_of(edge).edge,
            clock: edge,
            ticks_per_clock: time.system_clock(setting),
            ticks_before: self.ticks_per_clock,
        };
        Some(edge)
    }

    /// Whether a machine of this standard can have reached this origin: its
    /// tick is a sum of as many clock lengths as it counts clocks.
    #[must_use]
    pub fn is_valid(&self, time: SaturnTimebase) -> bool {
        let short = time.system_clock(SaturnClock::Dots352);
        let long = time.system_clock(SaturnClock::Dots320);
        let clocks = self.clock.clocks;
        let longer = clocks
            .checked_mul(short)
            .and_then(|least| self.tick.checked_sub(least));
        [self.ticks_per_clock, self.ticks_before]
            .iter()
            .all(|&ticks| ticks == short || ticks == long)
            && self.tick < time.horizon()
            && longer.is_some_and(|excess| {
                excess.is_multiple_of(long - short) && excess / (long - short) <= clocks
            })
    }
}

/// One access of a processor to the bus outside its package.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Request {
    pub master: u8,
    pub kind: CycleKind,
    pub address: u32,
    pub size: Size,
    /// The value written, in the low bytes.
    pub data: u32,
    /// Which long of a cache line this is, 0 to 3.
    pub line_beat: Option<u8>,
    /// The instant of the request, on the system clock and on the board.
    pub clock: LocalTime,
    pub at: Time,
}

/// What the board makes of a [`Request`]. The bus runs on the system clock, so
/// its occupancy is counted in clocks.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Answer {
    /// The processor owns the bus from here.
    pub grant: LocalTime,
    /// The access is over and the data is taken.
    pub end: LocalTime,
    pub data: u32,
}

/// The board as a processor sees it.
pub trait Board {
    /// Bring the devices to the position of the access and carry it out.
    fn access(&mut self, request: &Request) -> Answer;

    /// A reset of a processor at `at`. Returns when its last access is over.
    fn reset(&mut self, master: u8, at: LocalTime) -> LocalTime;
}

/// An input pin group with the instant of its last change.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Line {
    pub level: u8,
    pub since: LocalTime,
    /// Counts the changes.
    pub edge_id: u64,
}

/// The reset input: [`Line`] and the instant of its release.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct ResetLine {
    pub line: Line,
    pub released: Option<LocalTime>,
}

/// The input pins of one processor.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Pins {
    pub reset: ResetLine,
    /// High when idle.
    pub nmi: bool,
    /// The four IRL pins, active low: 15 when idle.
    pub irl: Line,
}

impl Pins {
    /// Every pin at rest since power on.
    pub const IDLE: Self = Self {
        reset: ResetLine {
            line: Line {
                level: 0,
                since: LocalTime::from_clocks(0),
                edge_id: 0,
            },
            released: None,
        },
        nmi: true,
        irl: Line {
            level: 15,
            since: LocalTime::from_clocks(0),
            edge_id: 0,
        },
    };

    const fn inputs(&self) -> Inputs {
        let reset = self.reset.line;
        Inputs {
            reset: AsyncIn {
                level: reset.level,
                edge_id: reset.edge_id,
                since: reset.since.units(),
                released: match self.reset.released {
                    Some(at) => Some(at.units()),
                    None => None,
                },
            },
            nmi: self.nmi,
            irl: Received {
                level: self.irl.level,
                since: self.irl.since.units(),
                edge_id: self.irl.edge_id,
            },
            external_break: false,
        }
    }
}

/// The clock that a processor has reached.
#[must_use]
pub fn reached(cpu: &Sh7604) -> LocalTime {
    LocalTime::from_units(cpu.now())
}

/// Run a processor until `until`, exclusive, or for `steps` stop points.
pub fn run<B: Board>(
    cpu: &mut Sh7604,
    board: &mut B,
    origin: &ClockOrigin,
    pins: &Pins,
    until: LocalTime,
    steps: u32,
) -> Stop {
    let limit = Limit {
        until: until.units(),
        steps,
    };
    let mut bus = ProcessorBus {
        board,
        origin,
        until,
    };
    cpu.run(&mut bus, &pins.inputs(), limit)
}

struct ProcessorBus<'a, B> {
    board: &'a mut B,
    origin: &'a ClockOrigin,
    until: LocalTime,
}

impl<B: Board> ProcessorBus<'_, B> {
    fn access(&mut self, request: &CycleReq, line_beat: Option<u8>) -> Access {
        debug_assert!(
            request.request.edge.is_multiple_of(UNITS),
            "a request off a clock"
        );
        let clock = LocalTime::from_units(request.request.edge);
        let answer = self.board.access(&Request {
            master: request.master,
            kind: request.kind,
            address: request.addr,
            size: request.size,
            data: request.data,
            line_beat,
            clock,
            at: self.origin.time_of(clock),
        });
        Access::Done(Cycle {
            grant: answer.grant.units(),
            sample: SampleAt::None,
            effect: answer.end.units(),
            end: answer.end.units(),
            data: answer.data,
            status: CycleStatus::Ok,
        })
    }
}

/// Every access is complete when it returns, so nothing is ever pending here.
impl<B: Board> Bus for ProcessorBus<'_, B> {
    fn cycle(&mut self, request: &CycleReq) -> Access {
        self.access(request, None)
    }

    fn fill_cycle(&mut self, request: &CycleReq, beat: Option<u8>) -> Access {
        self.access(request, beat)
    }

    fn finish(&mut self, _: u8, _: u32) -> Finish {
        Finish::Pending
    }

    fn abandon(&mut self, master: u8, at: u64) -> u64 {
        self.board.reset(master, LocalTime::from_units(at)).units()
    }

    fn dismiss(&mut self, _: u8, _: u64) {}

    fn granted(&self, _: u8, _: u32) -> bool {
        false
    }

    fn until(&self) -> u64 {
        self.until.units()
    }

    fn charge(&mut self, nominal: u16) -> u32 {
        u32::from(nominal)
    }
}
