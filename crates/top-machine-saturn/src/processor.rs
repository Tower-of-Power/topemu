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
//!    on unchanged.
//!
//!    A change that comes before both have passed the last edge is kept in
//!    [`SystemClock`] and made at the first step at which they have. The program
//!    sees none of this, because the SMPC command ends with its own timing and
//!    status. A program cannot get there either. The SMPC takes 100 ms or more
//!    for the command (\[1] p. 18), at least 2.6 million clocks, and the
//!    processors are never further apart than one instruction with its waits.
//!    The hardware also switches the slave off and puts the SCU, VDP1, VDP2 and
//!    SCSP in their power-on state (\[1] pp. 30-31). The rule keeps the general
//!    case right, whether or not software can reach it.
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
//! 6. **NMI.** The processor finds the edge by comparing levels, so a pulse
//!    between two observations would be lost. The board therefore keeps the line
//!    ([`NmiLine`], saved) and moves it only through [`drive_nmi`], which shows
//!    the processor each edge at its clock before the processor runs on. The
//!    same level shown twice is no edge, so a cut cannot take one twice. The
//!    line stays low for [`NMI_LOW_CLOCKS`]. A second edge before the first is
//!    taken adds nothing: \[2] figure 5.10 shows one request, cleared after the
//!    decoding stage of the instruction that the exception replaces.
//!
//! # References
//!
//! 1. Sega, *SMPC User's Manual*, document ST-169-R1-072694.
//! 2. Hitachi, *SH7604 Hardware Manual*, ADE-602-085C Rev. 4.0: sections 5.2.1
//!    and 5.7 (NMI, printed pp. 82 and 103) and table 15.5 (p. 402).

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
    pub(crate) fn change(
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
                excess % (long - short) == 0 && excess / (long - short) <= clocks
            })
    }
}

/// The clock of both processors: its origin, and a change that has to wait
/// (rule 1). Saved. A loaded value must pass [`Self::is_valid`].
#[derive(Clone, Copy, Debug, Eq, PartialEq, Pod)]
pub struct SystemClock {
    #[id(1)]
    origin: ClockOrigin,
    /// 0 none, 1 to 352 dots, 2 to 320 dots.
    #[id(2)]
    waiting: u8,
}

impl SystemClock {
    #[must_use]
    pub const fn power_on(time: SaturnTimebase, setting: SaturnClock) -> Self {
        Self {
            origin: ClockOrigin::power_on(time, setting),
            waiting: 0,
        }
    }

    #[must_use]
    pub const fn origin(&self) -> &ClockOrigin {
        &self.origin
    }

    /// The SMPC has ended a clock change command. [`Self::settle`] makes the
    /// change.
    pub const fn request(&mut self, setting: SaturnClock) {
        self.waiting = match setting {
            SaturnClock::Dots352 => 1,
            SaturnClock::Dots320 => 2,
        };
    }

    /// Whether [`Self::settle`] has something to do.
    #[must_use]
    pub const fn is_waiting(&self) -> bool {
        self.waiting != 0
    }

    /// Between two steps: make the change that waits, if both processors have
    /// passed the edge of the one before. Returns the edge of a change made. A
    /// slave that is off does not run and holds nothing up.
    pub fn settle(
        &mut self,
        time: SaturnTimebase,
        [master, slave]: [LocalTime; 2],
        slave_on: bool,
    ) -> Option<LocalTime> {
        let setting = match self.waiting {
            0 => return None,
            1 => SaturnClock::Dots352,
            _ => SaturnClock::Dots320,
        };
        let slave = if slave_on {
            slave
        } else {
            slave.max(self.origin.clock)
        };
        let edge = self.origin.change(time, setting, [master, slave])?;
        self.waiting = 0;
        Some(edge)
    }

    #[must_use]
    pub fn is_valid(&self, time: SaturnTimebase) -> bool {
        self.origin.is_valid(time) && self.waiting <= 2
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

/// How long the SMPC holds NMI low, in system clocks: the shortest pulse that
/// the processor takes (\[2] table 15.5). The real length is U-4852.
pub const NMI_LOW_CLOCKS: u64 = 3;

/// The NMI line of a processor (rule 6). Saved for the master; that of the
/// slave stays high.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Pod)]
pub struct NmiLine {
    #[id(1)]
    high: bool,
    /// The tick of the last change, which is a clock edge.
    #[id(2)]
    changed: u64,
}

impl NmiLine {
    /// High since power on.
    pub const IDLE: Self = Self {
        high: true,
        changed: 0,
    };

    #[must_use]
    pub const fn is_high(&self) -> bool {
        self.high
    }

    /// The clock at which a low line goes high again.
    #[must_use]
    pub const fn release_at(&self, origin: &ClockOrigin) -> Option<LocalTime> {
        if self.high {
            None
        } else {
            let fall = origin.clock_at(Time::saturn(self.changed));
            Some(fall.after(NMI_LOW_CLOCKS))
        }
    }

    /// Whether a loaded line fits the clock it was saved with.
    #[must_use]
    pub fn is_valid(&self, time: SaturnTimebase, origin: &ClockOrigin) -> bool {
        let at = Time::saturn(self.changed);
        self.changed < time.horizon()
            && (self.high || origin.time_of(origin.clock_at(at)).edge == self.changed)
    }
}

/// The input pins of one processor.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Pins {
    pub reset: ResetLine,
    pub nmi: NmiLine,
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
        nmi: NmiLine::IDLE,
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
            nmi: self.nmi.high,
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

/// Move the NMI line of a processor and show it the edge (rule 6). The caller
/// does this for the fall and for the rise, before the processor runs on.
pub fn drive_nmi(
    cpu: &mut Sh7604,
    pins: &mut Pins,
    origin: &ClockOrigin,
    high: bool,
    at: LocalTime,
) {
    // The level so far, in case the processor has not run since power on.
    cpu.observe_pins_at(&pins.inputs(), at.units());
    if pins.nmi.high != high {
        pins.nmi = NmiLine {
            high,
            changed: origin.time_of(at).edge,
        };
        cpu.observe_pins_at(&pins.inputs(), at.units());
    }
}

struct ProcessorBus<'a, B> {
    board: &'a mut B,
    origin: &'a ClockOrigin,
    until: LocalTime,
}

impl<B: Board> ProcessorBus<'_, B> {
    fn access(&mut self, request: &CycleReq, line_beat: Option<u8>) -> Access {
        debug_assert!(request.request.edge % UNITS == 0, "a request off a clock");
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
