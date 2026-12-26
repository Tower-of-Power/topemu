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
//! 3. **Bus stamps.** CPU and DMA requests carry a [`ProcessorTime`].
//!    At the bus boundary turn its count into whole local clocks and
//!    apply the board origin once. A pending retry keeps its local time.
//! 4. **Overflow.** Conversions saturate at `u64::MAX`, the sentinel of
//!    ADR-0056 §2. This module does not check the horizon:
//!    [`crate::machine::Machine::step`] refuses a step that could cross it.
//! 5. **DMA.** The controller inside a processor has its own time, which lags
//!    while it is idle. The caller of `Sh7604::run_dma_at` passes the clock
//!    that the processor has reached as the lower bound of a new transfer.
//! 6. **NMI.** The receiver counts each transition selected by ICR.NMIE
//!    at the clock of the transition. [`NmiLine`] saves the received count
//!    and the chip saves the count it accepted. Delivery at the edge also
//!    stops DMA at that clock. The line stays low for [`NMI_LOW_CLOCKS`].
//!    A second edge before acceptance adds no further request. Figure 5.10
//!    in \[2] shows one request, cleared after the decoding stage of the
//!    instruction that the exception replaces.
//!
//! # References
//!
//! 1. Sega, *SMPC User's Manual*, document ST-169-R1-072694.
//! 2. Hitachi, *SH7604 Hardware Manual*, ADE-602-085C Rev. 4.0: sections 5.2.1
//!    and 5.7 (NMI, printed pp. 82 and 103) and table 15.5 (p. 402).

use top_bus::{
    Access, AsyncIn, Bus, Cycle, CycleKind, CycleStatus, Finish, Limit, Master, Received, SampleAt,
    Size, Stop,
};
use top_sh7604::{Inputs, ProcessorRequest, ProcessorTime, Sh7604};
use top_state::Pod;
use top_time::{SaturnClock, SaturnTimebase, Time};

/// Units of the processor crate in one clock.
const UNITS: u64 = top_time::SH2_TICKS as u64;

/// An instant on the system clock: whole clocks since power on.
#[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd, Pod)]
pub struct LocalTime {
    #[id(1)]
    clocks: u64,
}

/// The value a saved `Option` is read into. Power on names its instants.
impl Default for LocalTime {
    fn default() -> Self {
        Self::from_clocks(0)
    }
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

    fn from_request(at: ProcessorTime) -> Self {
        debug_assert!(at.edge % UNITS == 0, "a request off a clock");
        Self::from_units(at.edge)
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

    /// The clock at which the present length began.
    #[must_use]
    pub const fn clock(&self) -> LocalTime {
        self.clock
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

    /// Change the length of a clock from the edge that the processor ahead or
    /// the devices have reached, and return that edge. `None`: a processor has
    /// yet to pass the edge of the change before, and nothing is changed.
    #[must_use = "a refused change has to be made later"]
    pub(crate) fn change(
        &mut self,
        time: SaturnTimebase,
        setting: SaturnClock,
        reached: [LocalTime; 2],
        devices: LocalTime,
    ) -> Option<LocalTime> {
        if reached.iter().any(|&at| at < self.clock) {
            return None;
        }
        let edge = reached[0].max(reached[1]).max(devices);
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
    /// slave that is off does not run and holds nothing up. `devices` is the
    /// instant that the devices have reached: they keep the ticks of the past,
    /// so the change lies at or after it.
    pub fn settle(
        &mut self,
        time: SaturnTimebase,
        [master, slave]: [LocalTime; 2],
        slave_on: bool,
        devices: LocalTime,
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
        let edge = self
            .origin
            .change(time, setting, [master, slave], devices)?;
        self.waiting = 0;
        Some(edge)
    }

    #[must_use]
    pub fn is_valid(&self, time: SaturnTimebase) -> bool {
        self.origin.is_valid(time) && self.waiting <= 2
    }

    /// Move the origin to `at` and so late that `left` ticks remain from there
    /// to the horizon.
    #[cfg(test)]
    pub(crate) fn put_off(&mut self, at: LocalTime, left: u64, time: SaturnTimebase) {
        self.origin.clock = at;
        self.origin.tick = time.horizon() - left;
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
    /// `None`: another owner has the bus first, or something has to happen
    /// between two steps. Then nothing was accessed, and the processor asks
    /// again when it runs next.
    fn access(&mut self, request: &Request) -> Option<Answer>;

    /// A reset of a processor at `at`. Returns when its last access is over.
    fn reset(&mut self, master: u8, at: LocalTime) -> LocalTime;
}

/// An input pin group with the instant of its last change. Saved, so that a restored processor sees the same change.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Pod)]
pub struct Line {
    #[id(1)]
    pub level: u8,
    #[id(2)]
    pub since: LocalTime,
    /// Counts the changes.
    #[id(3)]
    pub edge_id: u64,
}

impl Line {
    /// Put a level on the pins. The same level is no change.
    pub fn set(&mut self, level: u8, at: LocalTime) {
        if self.level != level {
            *self = Self {
                level,
                since: at,
                edge_id: self.edge_id.wrapping_add(1),
            };
        }
    }
}

/// The reset input: [`Line`] and the instant of its release. Saved. The
/// processor takes a reset when `edge_id` is new, so the release is no edge.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Pod)]
pub struct ResetLine {
    #[id(1)]
    pub line: Line,
    #[id(2)]
    pub released: Option<LocalTime>,
}

impl ResetLine {
    /// Hold the processor in reset from `at` on.
    pub const fn hold(&mut self, at: LocalTime) {
        self.line.level = 1;
        self.line.since = at;
        self.line.edge_id = self.line.edge_id.wrapping_add(1);
        self.released = None;
    }

    /// Let the processor start at `at`.
    pub const fn release(&mut self, at: LocalTime) {
        self.line.level = 0;
        self.released = Some(at);
    }

    #[must_use]
    pub const fn is_held(&self) -> bool {
        self.line.level != 0
    }

    /// Whether a saved line is one that this type can hold.
    #[must_use]
    pub const fn is_valid(&self) -> bool {
        match self.line.level {
            0 => self.released.is_some() == (self.line.edge_id != 0),
            1 => self.released.is_none() && self.line.edge_id != 0,
            _ => false,
        }
    }
}

/// How long the SMPC holds NMI low, in system clocks: the shortest pulse that
/// the processor takes (\[2] table 15.5). The real length is U-4852.
pub const NMI_LOW_CLOCKS: u64 = 3;

/// The NMI line of a processor (rule 6). Saved for the master; that of the
/// slave stays high.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Pod)]
pub struct NmiLine {
    // IDs 1 and 2 were a level and a board tick through SABD v4.
    #[id(3)]
    pin: Received,
}

impl NmiLine {
    /// High since power on.
    pub const IDLE: Self = Self {
        pin: Inputs::NMI_HIGH,
    };

    #[must_use]
    pub const fn is_high(&self) -> bool {
        self.pin.level != 0
    }

    #[must_use]
    pub(crate) const fn edge_id(&self) -> u64 {
        self.pin.edge_id
    }

    /// The clock at which a low line goes high again.
    #[must_use]
    pub const fn release_at(&self) -> Option<LocalTime> {
        if self.is_high() {
            None
        } else {
            Some(LocalTime::from_units(self.pin.since).after(NMI_LOW_CLOCKS))
        }
    }

    /// The delivery clock remains local even when the board changes speed.
    #[must_use]
    pub fn is_valid(&self, time: SaturnTimebase, origin: &ClockOrigin) -> bool {
        let changed = LocalTime::from_units(self.pin.since);
        // Each completed low pulse takes at least NMI_LOW_CLOCKS and can
        // count both transitions if ICR changes during the pulse. A pulse
        // still low can add only its fall, even at clock zero. This bound
        // keeps the receiver far from exhaustion for the entire timeline.
        let pulses = changed.clocks() / NMI_LOW_CLOCKS;
        let transitions = 2 * pulses + u64::from(!self.is_high());
        self.pin.level <= 1
            && self.pin.since % UNITS == 0
            && self.pin.edge_id <= transitions
            && origin.time_of(changed).edge < time.horizon()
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
            nmi: self.nmi.pin,
            irl: Received {
                level: self.irl.level,
                since: self.irl.since.units(),
                edge_id: self.irl.edge_id,
            },
            external_break: Inputs::BREAK_LOW,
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

/// The DMA controller inside a processor does one bus access. A new transfer
/// starts at `not_before` or later (rule 5). `master` is its number on the bus.
pub fn run_transfer<B: Board>(
    cpu: &mut Sh7604,
    board: &mut B,
    origin: &ClockOrigin,
    master: u8,
    until: LocalTime,
    not_before: LocalTime,
) -> Stop {
    let limit = Limit {
        until: until.units(),
        steps: 1,
    };
    let mut bus = ProcessorBus {
        board,
        origin,
        until,
    };
    cpu.run_dma_at(&mut bus, master, limit, not_before.units())
}

/// When the DMA controller inside a processor can start its next transfer.
#[must_use]
pub fn next_transfer(cpu: &Sh7604, not_before: LocalTime) -> Option<LocalTime> {
    cpu.next_dma_start(not_before.units())
        .map(LocalTime::from_units)
}

/// An access that [`Board::access`] refused so far.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Waiting {
    pub address: u32,
    pub clock: LocalTime,
}

/// The waiting access of a processor and of its DMA controller.
#[must_use]
pub fn waiting(cpu: &top_sh7604::Scalars) -> [Option<Waiting>; 2] {
    cpu.pending_transfers().map(|pending| {
        pending.map(|pending| Waiting {
            address: pending.req.addr,
            clock: LocalTime::from_request(pending.req.request),
        })
    })
}

/// A pulse on the input capture pin: both edges at one instant, of which the
/// processor takes the one that it has selected.
pub fn pulse_capture(cpu: &mut Sh7604, at: LocalTime) {
    cpu.frt_capture(true, at.units());
    cpu.frt_capture(false, at.units());
}

/// The first instant at which a sleeping processor can wake by itself or by
/// an interrupt level that is on its pins already.
#[must_use]
pub fn wakes_at(cpu: &Sh7604, pins: &Pins) -> LocalTime {
    /// Clocks after which the comparator of the level pins has settled.
    const SETTLED: u64 = 5;
    let now = reached(cpu);
    let own = LocalTime::from_units(cpu.dormant_deadline());
    let since = pins.irl.since;
    if now < since {
        own.min(since)
    } else if now < since.after(SETTLED) {
        own.min(now.after(1))
    } else {
        own
    }
}

/// Let a sleeping processor pass the time until `at`, or until its own next
/// event if that is earlier.
pub fn sleep(cpu: &mut Sh7604, at: LocalTime) {
    cpu.skip_to(at.units());
}

/// Move the NMI line of a processor and show it the edge (rule 6). The caller
/// does this for the fall and for the rise, before the processor runs on.
pub fn drive_nmi(cpu: &mut Sh7604, pins: &mut Pins, high: bool, at: LocalTime) {
    if pins.nmi.is_high() != high {
        let pin = &mut pins.nmi.pin;
        pin.level = u8::from(high);
        pin.since = at.units();
        if high == cpu.nmi_rising() {
            pin.edge_id = pin.edge_id.saturating_add(1);
        }
        cpu.observe_pins_at(&pins.inputs(), at.units());
    }
}

struct ProcessorBus<'a, B> {
    board: &'a mut B,
    origin: &'a ClockOrigin,
    until: LocalTime,
}

impl<B: Board> ProcessorBus<'_, B> {
    fn access(&mut self, request: &ProcessorRequest, line_beat: Option<u8>) -> Access {
        let clock = LocalTime::from_request(request.request);
        let Some(answer) = self.board.access(&Request {
            master: request.master,
            kind: request.kind,
            address: request.addr,
            size: request.size,
            data: request.data,
            line_beat,
            clock,
            at: self.origin.time_of(clock),
        }) else {
            return Access::Posted;
        };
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

/// Every access is complete or refused when it returns, so nothing is ever
/// granted and open here.
impl<B: Board> Bus<ProcessorTime> for ProcessorBus<'_, B> {
    fn cycle(&mut self, request: &ProcessorRequest) -> Access {
        self.access(request, None)
    }

    fn fill_cycle(&mut self, request: &ProcessorRequest, beat: Option<u8>) -> Access {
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
