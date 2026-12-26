// SPDX-License-Identifier: MPL-2.0
//! The turn rule and the bench timeline (ADR-0040 §2.5, §2.9).
//!
//! ## Early starts (§2.12, amendment of 2026-12-23)
//!
//! Seats that are due at one instant take the next turns in index order, and
//! all of them take their controls from the one sample of that instant. With
//! [`Bench::set_early_starts`] the bench hands those controls to every such
//! seat when the first of them is due and tells it to [`Seat::begin`]. A seat
//! that runs on its own thread then works while the seats ahead of it take
//! their turns. Its turn is still counted, logged and reported at its place in
//! the order, where [`Seat::turn`] returns what it did.
//!
//! Until then the bench refuses whatever could reach such a seat or change
//! what its turn was given: see [`Bench::is_early`]. No thread, clock or
//! arrival order appears here. The order of every call the bench makes is a
//! function of the cuts alone.

use alloc::{vec, vec::Vec};
use core::mem;

use top_host_api::{EventError, HostEvent, HostEventKind, StateError, StopReason};
use top_time::Time;

mod cut;
mod linked;

pub use self::cut::BenchCut;
use self::linked::{Fitted, Link};
use crate::{
    BenchEvent, BenchFile, BenchIdentity, BenchLog, CableError, ClockError, Fitting,
    IdentityMismatch, InputRouter, Instant, LAW_REVISION, PlacedSeat, PlayError, Record, Route,
    RouteError, Schedule, Seat, SeatClock, SeatFault, SeatImage, SeatIndex, SeatSink, SeatState,
    TurnBound, TurnOutcome,
};

/// The controls of every host player at one bench instant.
#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct HostSample {
    /// Held buttons per player, routed by the [`InputRouter`]. For a host whose
    /// pads mean the same on every seat; others route by
    /// [`InputRouter::sources`] and fill `direct`. A player who is not in the
    /// list sends nothing.
    pub pads: Vec<u16>,
    /// Events the host has already translated for one seat, such as relative
    /// motion, a key or a disc change. The bench does not route them.
    pub direct: Vec<(SeatIndex, HostEvent)>,
}

/// The host as the bench sees it.
pub trait BenchHost {
    /// Sample the controls. The bench asks at most once per distinct instant
    /// of one run. After [`Bench::load`] it asks afresh, also for an instant
    /// that an earlier sample had covered: what a seat has not taken yet is
    /// input to come, not state, and what it took is in the log.
    /// `due` lists the seats that begin a turn at `at`. A direct event for
    /// any other seat is refused, so the host keeps accumulating relative
    /// motion for a seat until that seat is due.
    fn sample(&mut self, at: Instant, due: &[SeatIndex]) -> HostSample;
    fn sink(&mut self, seat: SeatIndex) -> &mut dyn SeatSink;
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum PowerOnError {
    NoSeats,
    /// More seats than an index can name.
    TooManySeats,
    Clock(SeatIndex, ClockError),
    Route(RouteError),
    Cable(u8, CableError),
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum BenchStatus {
    /// At a bench cut.
    Ready,
    /// Inside this seat's turn. The next step finishes it.
    Interrupted(SeatIndex),
    /// At a bench cut, after this seat's turn failed. Resetting or removing
    /// the seat lets the bench continue.
    Faulted(SeatIndex),
    /// A seat refused a state and could not be put back, so its machine is
    /// in no known state. The bench never runs again.
    Broken,
}

/// Why the bench refused a change. Nothing was changed, except as
/// [`BenchError::Import`] says.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum BenchError {
    /// The bench is inside a turn, or a seat has begun a turn that the order
    /// has not reached ([`Bench::is_early`]). Finish it first.
    MidTurn,
    NoSuchSeat(SeatIndex),
    Route(RouteError),
    /// The seat refused its reset.
    Reset(EventError),
    /// The seat is held and accepts no host event.
    Held(SeatIndex),
    /// The seat is not held.
    NotHeld(SeatIndex),
    /// The list is not the seats of one component, in order.
    NotAComponent,
    /// Holding it would leave nobody running, so there would be no present
    /// instant. Pausing the host does the same.
    LastRunning,
    /// The released seat's next edge does not fit in 64 bits.
    Horizon,
    /// The seat refused the state. It was put back, or, if `undone` is false,
    /// could not be and the bench is [`BenchStatus::Broken`]. The log then ends
    /// before the import: a broken bench has no state that a replay could reach.
    Import {
        error: StateError,
        undone: bool,
    },
    /// The seat has a cable plugged in. It cannot leave the bench or take an
    /// ordinary single-machine state.
    Cabled(SeatIndex),
    /// The cable has no such end, or the end is plugged into a seat.
    NoOutsideEnd {
        cable: u8,
        end: u8,
    },
    /// See [`BenchStatus::Broken`].
    Broken,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum SaveError {
    /// The bench is inside a turn, a fault has left a cabled component
    /// inside its turn, or a seat is early ([`Bench::is_early`]). Finish it
    /// first.
    MidTurn,
    /// The last turn failed, so the seat has no cut to continue from.
    Faulted(SeatIndex),
    /// See [`BenchStatus::Broken`].
    Broken,
    Seat(SeatIndex, StateError),
}

/// Why a bench refused a file. Unless `undone` is false, the bench is as it
/// was.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum LoadError {
    /// The bench is inside a turn. Finish it first.
    MidTurn,
    /// See [`BenchStatus::Broken`].
    Broken,
    Identity(IdentityMismatch),
    /// The seat is present on one side only.
    Presence(SeatIndex),
    /// The file's own parts do not fit together.
    Inconsistent,
    /// The seat's present state could not be kept, so nothing was tried.
    Checkpoint(SeatIndex, StateError),
    /// The seat refused its image, or did not arrive at the file's cut.
    /// Every seat was then put back, or, if `undone` is false, could not be
    /// and the bench is [`BenchStatus::Broken`].
    Restore {
        seat: SeatIndex,
        error: StateError,
        undone: bool,
    },
    /// The cable refused its record. What follows is the same.
    Cable {
        cable: u8,
        error: StateError,
        undone: bool,
    },
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum StepError {
    /// Every seat has been removed.
    Empty,
    Faulted(SeatIndex),
    /// See [`BenchStatus::Broken`].
    Broken,
}

/// An input that did not reach its seat. It is not in the log.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Refusal {
    pub seat: SeatIndex,
    pub reason: RefusalReason,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum RefusalReason {
    /// The seat does not begin a turn at the instant of the sample.
    NotDue,
    Event(EventError),
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum TurnEnd {
    Complete,
    Stopped(StopReason),
    Failed(SeatFault),
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct TurnReport {
    /// Turns completed before this one.
    pub turn: u64,
    /// Whose turn it was. For a cabled component this is one of its seats:
    /// the one that stopped or failed, if one did.
    pub seat: SeatIndex,
    /// The seat's bench instant when the turn began.
    pub start: Instant,
    pub end: TurnEnd,
    /// Sampled inputs that a seat refused. Always empty in a replay, which
    /// samples nothing.
    pub refused: Vec<Refusal>,
}

struct Slot<S> {
    /// `None` once the seat was removed.
    seat: Option<S>,
    clock: SeatClock,
    /// Where the seat stands, on its own clock.
    at: Instant,
    /// The turn counter when the seat was held, `None` while it runs.
    held: Option<u64>,
}

impl<S> Slot<S> {
    /// Takes turns: on the bench and not held.
    const fn runs(&self) -> bool {
        self.seat.is_some() && self.held.is_none()
    }
}

/// A turn that began before the order reached it (§2.12).
struct Early {
    seat: SeatIndex,
    /// What the seat accepted. It is logged when the turn takes its place.
    accepted: Vec<HostEvent>,
    /// What the seat refused, for the report of its turn.
    refused: Vec<Refusal>,
}

/// Several machines on one deterministic timeline.
pub struct Bench<S> {
    slots: Vec<Slot<S>>,
    cables: Vec<Fitted>,
    /// The components that have cables.
    links: Vec<Link>,
    schedule: Schedule,
    identity: BenchIdentity,
    router: InputRouter,
    turns: u64,
    status: BenchStatus,
    /// The last sample, held while seats that share its instant are due.
    sample: Option<(Instant, HostSample)>,
    log: BenchLog,
    /// Records handed over since power-on.
    taken: u64,
    /// Whether seats that are due at one instant begin their turns together.
    early_starts: bool,
    /// The seats that have begun a turn the order has not reached, in order.
    early: Vec<Early>,
}

impl<S: Seat> Bench<S> {
    /// Place the seats, each with its phase in own ticks. Every seat's current
    /// cut becomes its first anchor.
    ///
    /// # Errors
    /// Refuses an empty bench, more than 256 seats, a seat whose clock cannot
    /// be placed and a router that does not fit the seats.
    pub fn power_on(seats: Vec<(S, u64)>, router: InputRouter) -> Result<Self, PowerOnError> {
        Self::power_on_with(seats, Vec::new(), router)
    }

    /// The same with cables between the seats. They stay plugged in.
    ///
    /// # Errors
    /// Also refuses a cable that does not fit, with its position in the list.
    pub fn power_on_with(
        seats: Vec<(S, u64)>,
        cables: Vec<Fitting>,
        router: InputRouter,
    ) -> Result<Self, PowerOnError> {
        if seats.is_empty() {
            return Err(PowerOnError::NoSeats);
        }
        let mut slots = Vec::with_capacity(seats.len());
        let mut places = Vec::with_capacity(seats.len());
        for (index, (seat, phase)) in seats.into_iter().enumerate() {
            let index = u8::try_from(index)
                .map(SeatIndex)
                .map_err(|_| PowerOnError::TooManySeats)?;
            let place = |error| PowerOnError::Clock(index, error);
            let cut = seat.cut();
            let clock = SeatClock::new(seat.rate(), cut, phase).map_err(place)?;
            places.push(PlacedSeat::new(seat.identity(), &clock));
            slots.push(Slot {
                at: clock.instant(cut).map_err(place)?,
                clock,
                seat: Some(seat),
                held: None,
            });
        }
        let mut bench = Self {
            slots,
            cables: Vec::new(),
            links: Vec::new(),
            schedule: Schedule::default(),
            identity: BenchIdentity {
                law: LAW_REVISION,
                seats: places,
                cables: Vec::new(),
            },
            router,
            turns: 0,
            status: BenchStatus::Ready,
            sample: None,
            log: BenchLog::default(),
            taken: 0,
            early_starts: false,
            early: Vec::new(),
        };
        bench
            .router
            .check(|seat| bench.seat(seat).is_some())
            .map_err(PowerOnError::Route)?;
        bench.fit(cables)?;
        Ok(bench)
    }

    /// Completed turns since power-on: the coordinate of the timeline.
    #[must_use]
    pub const fn turns(&self) -> u64 {
        self.turns
    }

    #[must_use]
    pub const fn status(&self) -> BenchStatus {
        self.status
    }

    #[must_use]
    pub const fn router(&self) -> &InputRouter {
        &self.router
    }

    /// Choose how cabled components run. No result depends on it.
    pub const fn set_schedule(&mut self, schedule: Schedule) {
        self.schedule = schedule;
    }

    /// Let every unlinked seat that is due at the instant of a turn begin its
    /// own turn at once (§2.12). Off at power-on. No state, log or report
    /// depends on it. Turning it off leaves the turns that have begun to be
    /// taken at their places.
    pub const fn set_early_starts(&mut self, on: bool) {
        self.early_starts = on;
    }

    /// Whether the seat has begun a turn that the order has not reached. Its
    /// machine may stand anywhere inside that turn, so it must not be read,
    /// saved or debugged through [`Self::seat`] or [`Self::seat_mut`] until
    /// its turn was taken. While any seat is early the bench refuses
    /// [`Self::admit`], [`Self::save`], [`Self::cut`], [`Self::load`] and
    /// [`Self::rewind`] as inside a turn, and every [`Self::apply`] except the
    /// reset, removal or import that clears a fault.
    #[must_use]
    pub fn is_early(&self, seat: SeatIndex) -> bool {
        self.early.iter().any(|early| early.seat == seat)
    }

    /// Whether any seat is early. See [`Self::is_early`].
    #[must_use]
    pub fn any_early(&self) -> bool {
        !self.early.is_empty()
    }

    /// Seats that are still on the bench, in order.
    pub fn seats(&self) -> impl Iterator<Item = (SeatIndex, &S)> {
        self.indexed()
            .filter_map(|(index, slot)| Some((index, slot.seat.as_ref()?)))
    }

    #[must_use]
    pub fn seat(&self, index: SeatIndex) -> Option<&S> {
        self.slot(index)?.seat.as_ref()
    }

    /// Direct access for observers: a debugger, a save, a picture setting.
    /// Advancing the seat or admitting an event through this reference is
    /// outside the law and breaks replay.
    pub fn seat_mut(&mut self, index: SeatIndex) -> Option<&mut S> {
        self.slots.get_mut(usize::from(index.0))?.seat.as_mut()
    }

    /// The seat's clock. It outlives the seat's removal.
    #[must_use]
    pub fn clock(&self, index: SeatIndex) -> Option<&SeatClock> {
        self.slot(index).map(|slot| &slot.clock)
    }

    /// The identity at power-on. It keeps the place of a removed seat.
    #[must_use]
    pub const fn identity(&self) -> &BenchIdentity {
        &self.identity
    }

    /// Whether the seat waits. A held seat takes no turns and accepts no
    /// host events. A reset, an import and the release of controls it lost to a
    /// change of route still reach it.
    #[must_use]
    pub fn is_held(&self, index: SeatIndex) -> bool {
        self.slot(index).is_some_and(|slot| slot.held.is_some())
    }

    /// The seats that move together with `seat`, in order: itself and every
    /// seat that cables join to it, directly or through others.
    #[must_use]
    pub fn component(&self, seat: SeatIndex) -> Vec<SeatIndex> {
        self.link_of(seat)
            .map_or_else(|| vec![seat], |link| self.links[link].seats.clone())
    }

    /// The seat that takes the next turn, with its whole component, and the
    /// instant where that turn starts. A
    /// pacer may delay that turn. It cannot choose another one. The answer
    /// stands while the bench is faulted, although [`Self::step`] refuses.
    #[must_use]
    pub fn next_turn(&self) -> Option<(SeatIndex, Instant)> {
        if let BenchStatus::Interrupted(seat) = self.status {
            return self.slot(seat).map(|slot| (seat, slot.at));
        }
        // `min_by_key` keeps the first of equal keys: the lowest index.
        self.indexed()
            .filter(|(_, slot)| slot.runs())
            .map(|(index, slot)| (index, slot.at))
            .min_by_key(|&(_, at)| at)
    }

    #[must_use]
    pub const fn log(&self) -> &BenchLog {
        &self.log
    }

    /// Hand over the log and start an empty one. The host calls this to keep
    /// memory bounded, or at the cut where a recording begins.
    pub fn take_log(&mut self) -> BenchLog {
        self.taken += self.log.records().len() as u64;
        mem::take(&mut self.log)
    }

    /// Take the next turn, or finish the interrupted one.
    ///
    /// # Errors
    /// Refuses to run a bench without seats or with a faulted seat.
    pub fn step(&mut self, host: &mut dyn BenchHost) -> Result<TurnReport, StepError> {
        let mut refused = Vec::new();
        if self.status == BenchStatus::Ready {
            let (seat, start) = self.next_turn().ok_or(StepError::Empty)?;
            let place = self.early.iter().position(|early| early.seat == seat);
            if let Some(place) = place {
                // The turn began at an earlier step with these controls.
                let early = self.early.remove(place);
                refused = early.refused;
                for event in early.accepted {
                    self.log.push(Record::Input {
                        turn: self.turns,
                        seat,
                        event,
                    });
                }
            } else {
                for seat in self.component(seat) {
                    self.sample_for(seat, start, host, &mut refused);
                }
            }
            if self.early_starts {
                self.begin_early(seat, start, host);
            }
        }
        let mut report = self.take_turn(host)?;
        report.refused = refused;
        Ok(report)
    }

    /// Admit one host event at a bench cut, outside the sampled controls. The
    /// inner result is the seat's answer. Only an accepted event is logged.
    ///
    /// # Errors
    /// Refuses an event inside a turn, one while a seat is early and one for
    /// an absent or held seat.
    pub fn admit(
        &mut self,
        seat: SeatIndex,
        event: HostEvent,
    ) -> Result<Result<(), Refusal>, BenchError> {
        self.at_cut()?;
        self.none_early()?;
        self.admit_at_cut(seat, event)
    }

    /// [`Self::admit`] for the bench's own turns, which may hand a seat its
    /// controls while another one is early.
    fn admit_at_cut(
        &mut self,
        seat: SeatIndex,
        event: HostEvent,
    ) -> Result<Result<(), Refusal>, BenchError> {
        if self.is_held(seat) {
            return Err(BenchError::Held(seat));
        }
        let machine = self.seat_mut(seat).ok_or(BenchError::NoSuchSeat(seat))?;
        Ok(match machine.admit(core::slice::from_ref(&event)) {
            Ok(()) => {
                self.log.push(Record::Input {
                    turn: self.turns,
                    seat,
                    event,
                });
                Ok(())
            }
            Err(error) => Err(Refusal {
                seat,
                reason: RefusalReason::Event(error),
            }),
        })
    }

    /// Change the bench at a bench cut and log the change. Returns the ports
    /// whose seat refused to release them after a change of route.
    ///
    /// # Errors
    /// A refused change is not logged and leaves the bench as it was, except
    /// as [`BenchError::Import`] says.
    pub fn apply(&mut self, event: BenchEvent) -> Result<Vec<Refusal>, BenchError> {
        self.at_cut()?;
        // The way out of a fault stays open while a peer is early: it reaches
        // the faulted seat alone, which has just taken its turn.
        let clears_fault = match &event {
            BenchEvent::Reset { seat, .. }
            | BenchEvent::Remove { seat }
            | BenchEvent::Import { seat, .. } => self.status == BenchStatus::Faulted(*seat),
            _ => false,
        };
        if !clears_fault {
            self.none_early()?;
        }
        let mut refused = Vec::new();
        match &event {
            BenchEvent::Route { player, route } => refused = self.route(*player, route)?,
            BenchEvent::Reset { seat, kind } => {
                self.seat_mut(*seat)
                    .ok_or(BenchError::NoSuchSeat(*seat))?
                    .admit(&[HostEvent {
                        at: None,
                        kind: HostEventKind::Reset(*kind),
                    }])
                    .map_err(BenchError::Reset)?;
                self.keep_place(*seat);
                self.hand_over_again(*seat);
                self.clear_fault(*seat);
            }
            BenchEvent::Remove { seat } => self.remove(*seat)?,
            BenchEvent::Hold { seats } => self.hold(seats)?,
            BenchEvent::Release { seats } => {
                self.check_component(seats, true)?;
                // Someone runs whenever a seat is held.
                let (_, now) = self.next_turn().ok_or(BenchError::NotAComponent)?;
                let moves = self.release_at(seats, now)?;
                self.release(moves);
            }
            BenchEvent::Import { seat, image } => self.import(*seat, image)?,
            BenchEvent::Outside { cable, end, value } => {
                if !self.outside(*cable, *end, *value)? {
                    return Ok(refused);
                }
            }
        }
        self.log.push(Record::Bench {
            turn: self.turns,
            event,
        });
        Ok(refused)
    }

    fn route(&mut self, player: u8, route: &Route) -> Result<Vec<Refusal>, BenchError> {
        // A route left over from a removed seat harms nobody. The new one
        // must name seats that are here.
        for (seat, _) in route.targets() {
            if self.seat(seat).is_none() {
                return Err(BenchError::Route(RouteError::NoSuchSeat(seat)));
            }
        }
        let mut router = self.router.clone();
        router.set(player, route.clone());
        router.check(|_| true).map_err(BenchError::Route)?;
        let before_router = mem::replace(&mut self.router, router);
        let before = before_router.targets();
        let after = self.router.targets();
        let mut refused = Vec::new();
        for &(seat, port) in &before {
            if after.contains(&(seat, port)) {
                continue;
            }
            let released = self
                .seat_mut(seat)
                .map_or(Ok(()), |machine| machine.release_port(port));
            if let Err(error) = released {
                refused.push(Refusal {
                    seat,
                    reason: RefusalReason::Event(error),
                });
            }
        }
        // Console keys belong to host player 1 (ADR-0067 B1/B5), or to the
        // seat's last remaining player. Release them even on a held seat.
        let mut released_console = Vec::new();
        for &(seat, _) in &before {
            if released_console.contains(&seat) {
                continue;
            }
            let had_first = before_router.sources(seat).any(|(p, ..)| p == 0);
            let has_first = self.router.sources(seat).any(|(p, ..)| p == 0);
            let has_any = self.router.sources(seat).next().is_some();
            if (had_first && !has_first) || !has_any {
                released_console.push(seat);
                let released = self.seat_mut(seat).map_or(Ok(()), Seat::release_console);
                if let Err(error) = released {
                    refused.push(Refusal {
                        seat,
                        reason: RefusalReason::Event(error),
                    });
                }
            }
        }
        Ok(refused)
    }

    /// Seats left waiting when the last running one goes are released at the
    /// instant it had reached. A bench with seats always has one that runs.
    fn remove(&mut self, seat: SeatIndex) -> Result<(), BenchError> {
        let slot = self
            .slot(seat)
            .filter(|slot| slot.seat.is_some())
            .ok_or(BenchError::NoSuchSeat(seat))?;
        if self.link_of(seat).is_some() {
            return Err(BenchError::Cabled(seat));
        }
        let mut moves = Vec::new();
        if !self
            .indexed()
            .any(|(index, slot)| index != seat && slot.runs())
        {
            for (index, waiting) in self.indexed() {
                let component = self.component(index);
                if waiting.held.is_some() && component.first() == Some(&index) {
                    moves.extend(self.release_at(&component, slot.at)?);
                }
            }
        }
        self.release(moves);
        let slot = &mut self.slots[usize::from(seat.0)];
        slot.seat = None;
        slot.held = None;
        self.clear_fault(seat);
        Ok(())
    }

    /// Check that `seats` is one component on the bench whose seats are all
    /// held, or all running.
    fn check_component(&self, seats: &[SeatIndex], held: bool) -> Result<(), BenchError> {
        let first = *seats.first().ok_or(BenchError::NotAComponent)?;
        if self.component(first) != seats {
            return Err(BenchError::NotAComponent);
        }
        for &index in seats {
            if self.seat(index).is_none() {
                return Err(BenchError::NoSuchSeat(index));
            }
            if self.is_held(index) != held {
                return Err(if held {
                    BenchError::NotHeld(index)
                } else {
                    BenchError::Held(index)
                });
            }
        }
        Ok(())
    }

    fn hold(&mut self, seats: &[SeatIndex]) -> Result<(), BenchError> {
        self.check_component(seats, false)?;
        if !self
            .indexed()
            .any(|(index, slot)| slot.runs() && !seats.contains(&index))
        {
            return Err(BenchError::LastRunning);
        }
        for seat in seats {
            self.slots[usize::from(seat.0)].held = Some(self.turns);
        }
        Ok(())
    }

    /// Where the seats of a held component go on: moved forward, all by the
    /// same count, so that the least advanced one stands at the first edge of
    /// its grid at or after `now`. A component that is already there stays, and
    /// so does one that was held at this same cut: it may have been the one
    /// that was due, behind everyone who runs.
    fn release_at(
        &self,
        seats: &[SeatIndex],
        now: Instant,
    ) -> Result<Vec<(SeatIndex, SeatClock, Instant)>, BenchError> {
        let slots: Vec<_> = seats.iter().filter_map(|&seat| self.slot(seat)).collect();
        let mut waited = 0;
        let least = slots.iter().min_by_key(|slot| slot.at);
        if let Some(least) = least.filter(|slot| slot.held != Some(self.turns)) {
            waited = least
                .clock
                .first_tick(now)
                .ok_or(BenchError::Horizon)?
                .saturating_sub(least.at.ticks());
        }
        let later = |ticks: u64| ticks.checked_add(waited).ok_or(BenchError::Horizon);
        seats
            .iter()
            .zip(slots)
            .map(|(&seat, slot)| {
                let mut clock = slot.clock;
                let (anchor, ticks) = clock.anchor();
                clock.set_anchor(anchor.edge, later(ticks)?);
                Ok((seat, clock, clock.at_ticks(later(slot.at.ticks())?)))
            })
            .collect()
    }

    fn release(&mut self, moves: Vec<(SeatIndex, SeatClock, Instant)>) {
        for (seat, clock, at) in moves {
            let slot = &mut self.slots[usize::from(seat.0)];
            slot.clock = clock;
            slot.at = at;
            slot.held = None;
        }
    }

    fn import(&mut self, index: SeatIndex, image: &SeatImage) -> Result<(), BenchError> {
        if self.link_of(index).is_some() {
            return Err(BenchError::Cabled(index));
        }
        let faulted = self.status == BenchStatus::Faulted(index);
        let domain = self
            .clock(index)
            .ok_or(BenchError::NoSuchSeat(index))?
            .domain();
        let seat = self.seat_mut(index).ok_or(BenchError::NoSuchSeat(index))?;
        let kept = match seat.checkpoint() {
            Ok(kept) => Some(kept),
            // Loading is a way out of a fault, even without a way back.
            Err(_) if faulted => None,
            Err(error) => {
                return Err(BenchError::Import {
                    error,
                    undone: true,
                });
            }
        };
        let loaded = seat.restore(image).and_then(|()| {
            if seat.cut().domain == domain {
                Ok(())
            } else {
                Err(StateError::Incompatible)
            }
        });
        if let Err(error) = loaded {
            let undone = kept.is_some_and(|kept| seat.restore(&kept).is_ok());
            if !undone {
                self.status = BenchStatus::Broken;
            }
            return Err(BenchError::Import { error, undone });
        }
        self.keep_place(index);
        self.clear_fault(index);
        Ok(())
    }

    /// The machine's cut may have jumped. Anchor the new cut where the seat
    /// already stands on the bench.
    fn keep_place(&mut self, index: SeatIndex) {
        let Some(slot) = self.slots.get_mut(usize::from(index.0)) else {
            return;
        };
        if let Some(seat) = &slot.seat {
            slot.clock.set_anchor(seat.cut().edge, slot.at.ticks());
        }
    }

    /// Whether the bench stands at a cut it can continue from.
    fn saveable(&self) -> Result<(), SaveError> {
        match self.status {
            BenchStatus::Ready if self.is_ragged() || self.any_early() => Err(SaveError::MidTurn),
            BenchStatus::Ready => Ok(()),
            BenchStatus::Interrupted(_) => Err(SaveError::MidTurn),
            BenchStatus::Faulted(seat) => Err(SaveError::Faulted(seat)),
            BenchStatus::Broken => Err(SaveError::Broken),
        }
    }

    /// Encode the bench at this cut.
    ///
    /// # Errors
    /// Refuses a bench that is not at a bench cut it can continue from, and
    /// reports the first seat that cannot encode.
    pub fn save(&mut self) -> Result<BenchFile, SaveError> {
        self.saveable()?;
        let mut seats = Vec::with_capacity(self.slots.len());
        for (index, slot) in (0..=u8::MAX).map(SeatIndex).zip(&mut self.slots) {
            seats.push(match &mut slot.seat {
                None => None,
                Some(seat) => Some(SeatState {
                    edge: seat.cut().edge,
                    ticks: slot.at.ticks(),
                    held: slot.held,
                    image: seat
                        .checkpoint()
                        .map_err(|error| SaveError::Seat(index, error))?,
                }),
            });
        }
        Ok(BenchFile {
            identity: self.identity.clone(),
            turns: self.turns,
            router: self.router.clone(),
            seats,
            cables: self.save_cables(),
        })
    }

    /// Move the bench to the file's cut, all seats or none. Returns the log
    /// of the timeline that was left. The new log starts at the file's cut
    /// and the host is asked for new controls.
    ///
    /// # Errors
    /// Refuses a bench inside a turn and a file from another bench. If a seat
    /// refuses its image, every seat goes back to where it was.
    pub fn load(&mut self, file: &BenchFile) -> Result<BenchLog, LoadError> {
        if self.any_early() {
            return Err(LoadError::MidTurn);
        }
        let faulted = match self.status {
            BenchStatus::Interrupted(_) => return Err(LoadError::MidTurn),
            BenchStatus::Broken => return Err(LoadError::Broken),
            BenchStatus::Faulted(seat) => Some(seat),
            BenchStatus::Ready => None,
        };
        let targets = self.targets(file)?;

        let mut kept = Vec::with_capacity(targets.len());
        for &(index, ..) in &targets {
            let seat = self.seat_mut(index).ok_or(LoadError::Presence(index))?;
            let image = match seat.checkpoint() {
                Ok(image) => Some(image),
                // Loading is a way out of a fault, even without a way back.
                Err(_) if faulted == Some(index) => None,
                Err(error) => return Err(LoadError::Checkpoint(index, error)),
            };
            kept.push((index, image, seat.cut()));
        }
        let cables = self.keep_cables();
        if let Err(mut refusal) = self.try_load(&targets, file) {
            // Everything, tried or not: the way back is the same.
            let mut all = self
                .restore_cables(cables.iter().map(Vec::as_slice))
                .is_ok();
            for (index, image, cut) in &kept {
                all &= image
                    .as_ref()
                    .is_some_and(|image| self.restore(*index, image, *cut).is_ok());
                self.hand_over_again(*index);
            }
            if let LoadError::Restore { undone, .. } | LoadError::Cable { undone, .. } =
                &mut refusal
            {
                *undone = all;
            }
            if !all {
                self.status = BenchStatus::Broken;
            }
            return Err(refusal);
        }

        for (index, state, clock) in targets {
            let slot = &mut self.slots[usize::from(index.0)];
            slot.clock = clock;
            slot.at = clock.at_ticks(state.ticks);
            slot.held = state.held;
        }
        self.adopt_cables(&file.cables);
        self.turns = file.turns;
        self.router = file.router.clone();
        self.status = BenchStatus::Ready;
        self.sample = None;
        Ok(self.take_log())
    }

    /// Load every seat and cable of a checked file, up to the first refusal.
    fn try_load(
        &mut self,
        targets: &[(SeatIndex, &SeatState, SeatClock)],
        file: &BenchFile,
    ) -> Result<(), LoadError> {
        for (index, state, clock) in targets {
            let (cut, _) = clock.anchor();
            self.restore(*index, &state.image, cut)
                .map_err(|error| LoadError::Restore {
                    seat: *index,
                    error,
                    undone: true,
                })?;
        }
        self.restore_cables(file.cables.iter().map(|cable| &cable.state[..]))
    }

    /// Take a movie's routes before the first turn.
    pub(crate) fn power_on_as(
        &mut self,
        identity: &BenchIdentity,
        router: &InputRouter,
    ) -> Result<(), PlayError> {
        let refuse = |error| Err(PlayError::Load(error));
        if let Err(mismatch) = self.identity.check(identity) {
            return refuse(LoadError::Identity(mismatch));
        }
        if self.turns != 0 || self.status != BenchStatus::Ready || !self.log.records().is_empty() {
            return Err(PlayError::NotAtPowerOn);
        }
        if router.check(|seat| self.seat(seat).is_some()).is_err() {
            return refuse(LoadError::Inconsistent);
        }
        self.router = router.clone();
        Ok(())
    }

    /// Check a file against this bench and place each present seat's clock.
    /// Nothing changes.
    fn targets<'a>(
        &self,
        file: &'a BenchFile,
    ) -> Result<Vec<(SeatIndex, &'a SeatState, SeatClock)>, LoadError> {
        self.identity
            .check(&file.identity)
            .map_err(LoadError::Identity)?;
        let known = |seat: SeatIndex| usize::from(seat.0) < self.slots.len();
        if file.seats.len() != self.slots.len()
            || file.cables.len() != self.identity.cables.len()
            || file.router.check(known).is_err()
        {
            return Err(LoadError::Inconsistent);
        }
        let mut targets = Vec::with_capacity(self.slots.len());
        for ((index, slot), state) in self.indexed().zip(&file.seats) {
            match (slot.seat.is_some(), state) {
                (false, None) => {}
                (true, Some(state)) => {
                    let mut clock = slot.clock;
                    clock.set_anchor(state.edge, state.ticks);
                    targets.push((index, state, clock));
                }
                _ => return Err(LoadError::Presence(index)),
            }
        }
        // A bench with seats always has one that runs, and no hold is later
        // than its cut.
        let mut holds = targets.iter().map(|(_, state, _)| state.held);
        if holds.clone().flatten().any(|turn| turn > file.turns)
            || (!targets.is_empty() && holds.all(|held| held.is_some()))
            || !self.check_cables(file)
        {
            return Err(LoadError::Inconsistent);
        }
        Ok(targets)
    }

    fn restore(
        &mut self,
        index: SeatIndex,
        image: &SeatImage,
        cut: Time,
    ) -> Result<(), StateError> {
        let seat = self.seat_mut(index).ok_or(StateError::Invalid)?;
        seat.restore(image)?;
        if seat.cut() == cut {
            Ok(())
        } else {
            Err(StateError::Incompatible)
        }
    }

    /// Run the seat whose turn it is, with the events already admitted.
    pub(crate) fn take_turn(&mut self, host: &mut dyn BenchHost) -> Result<TurnReport, StepError> {
        match self.status {
            BenchStatus::Faulted(seat) => return Err(StepError::Faulted(seat)),
            BenchStatus::Broken => return Err(StepError::Broken),
            BenchStatus::Ready | BenchStatus::Interrupted(_) => {}
        }
        let (index, start) = self.next_turn().ok_or(StepError::Empty)?;
        let (seat, end) = match self.link_of(index) {
            Some(link) => self.linked_turn(link, host),
            None => (index, self.single_turn(index, start, host)),
        };
        let turn = self.turns;
        if let TurnEnd::Stopped(_) = end {
            self.status = BenchStatus::Interrupted(seat);
        } else {
            self.turns += 1;
            if self.status != BenchStatus::Broken {
                self.status = if end == TurnEnd::Complete {
                    BenchStatus::Ready
                } else {
                    BenchStatus::Faulted(seat)
                };
            }
        }
        Ok(TurnReport {
            turn,
            seat,
            start,
            end,
            refused: Vec::new(),
        })
    }

    /// One field of an unlinked seat.
    fn single_turn(
        &mut self,
        index: SeatIndex,
        start: Instant,
        host: &mut dyn BenchHost,
    ) -> TurnEnd {
        let slot = &mut self.slots[usize::from(index.0)];
        let Some(seat) = slot.seat.as_mut() else {
            return TurnEnd::Failed(SeatFault::Contract);
        };
        let outcome = seat.turn(TurnBound::Field, host.sink(index));
        let cut = slot.clock.instant(seat.cut());
        let end = match outcome {
            TurnOutcome::Stopped(reason) => TurnEnd::Stopped(reason),
            TurnOutcome::Failed(fault) => TurnEnd::Failed(fault),
            TurnOutcome::Yielded(_) => TurnEnd::Failed(SeatFault::Contract),
            TurnOutcome::Reached => match cut {
                Err(_) => TurnEnd::Failed(SeatFault::BadCut),
                Ok(at) if at <= start => TurnEnd::Failed(SeatFault::NoProgress),
                Ok(_) => TurnEnd::Complete,
            },
        };
        if !matches!(end, TurnEnd::Stopped(_)) {
            slot.at = cut.map_or(start, |at| at.max(start));
        }
        end
    }

    /// Hand `seat` the controls of `start` and log what it accepts.
    fn sample_for(
        &mut self,
        seat: SeatIndex,
        start: Instant,
        host: &mut dyn BenchHost,
        refused: &mut Vec<Refusal>,
    ) {
        for event in self.controls_for(seat, start, host, refused) {
            // The bench is at a cut and the turn rule chose a present seat.
            if let Ok(Err(refusal)) = self.admit_at_cut(seat, event) {
                refused.push(refusal);
            }
        }
    }

    /// Let every unlinked seat that is due at `start`, other than the one
    /// whose turn it is, take its controls and begin its turn. The order
    /// reaches them next: only seats that stand at `start` can take a turn
    /// before any of them, and those use the same sample.
    fn begin_early(&mut self, turn: SeatIndex, start: Instant, host: &mut dyn BenchHost) {
        let due: Vec<_> = self
            .indexed()
            .filter(|&(index, slot)| {
                index != turn
                    && slot.runs()
                    && slot.at == start
                    && self.link_of(index).is_none()
                    && !self.is_early(index)
            })
            .map(|(index, _)| index)
            .collect();
        for seat in due {
            let mut early = Early {
                seat,
                accepted: Vec::new(),
                refused: Vec::new(),
            };
            for event in self.controls_for(seat, start, host, &mut early.refused) {
                let Some(machine) = self.seat_mut(seat) else {
                    break;
                };
                match machine.admit(core::slice::from_ref(&event)) {
                    Ok(()) => early.accepted.push(event),
                    Err(error) => early.refused.push(Refusal {
                        seat,
                        reason: RefusalReason::Event(error),
                    }),
                }
            }
            if let Some(machine) = self.seat_mut(seat) {
                machine.begin();
            }
            self.early.push(early);
        }
    }

    /// The controls of `start` for `seat`, sampling the host if no seat has
    /// begun a turn at that instant yet.
    fn controls_for(
        &mut self,
        seat: SeatIndex,
        start: Instant,
        host: &mut dyn BenchHost,
        refused: &mut Vec<Refusal>,
    ) -> Vec<HostEvent> {
        let mut sample = match self.sample.take() {
            Some((at, sample)) if at == start => sample,
            _ => {
                let due: Vec<_> = self
                    .indexed()
                    .filter(|&(index, slot)| slot.runs() && self.place_of(index) == Some(start))
                    .map(|(index, _)| index)
                    .collect();
                let mut sample = host.sample(start, &due);
                sample.direct.retain(|&(seat, _)| {
                    let keep = due.contains(&seat);
                    if !keep {
                        refused.push(Refusal {
                            seat,
                            reason: RefusalReason::NotDue,
                        });
                    }
                    keep
                });
                sample
            }
        };
        let (direct, rest) = mem::take(&mut sample.direct)
            .into_iter()
            .partition::<Vec<_>, _>(|&(target, _)| target == seat);
        sample.direct = rest;
        let mut events = self.router.events_for(seat, &sample.pads);
        events.extend(direct.into_iter().map(|(_, event)| event));
        self.sample = Some((start, sample));
        events
    }

    /// Where a seat's component begins its next turn: its least advanced seat.
    fn place_of(&self, seat: SeatIndex) -> Option<Instant> {
        self.component(seat)
            .into_iter()
            .filter_map(|seat| self.slot(seat).map(|slot| slot.at))
            .min()
    }

    fn at_cut(&self) -> Result<(), BenchError> {
        match self.status {
            BenchStatus::Interrupted(_) => Err(BenchError::MidTurn),
            BenchStatus::Broken => Err(BenchError::Broken),
            BenchStatus::Ready | BenchStatus::Faulted(_) => Ok(()),
        }
    }

    /// A seat that is early has taken controls that the log does not show yet
    /// and may be running. Nothing may change under it.
    fn none_early(&self) -> Result<(), BenchError> {
        if self.any_early() {
            Err(BenchError::MidTurn)
        } else {
            Ok(())
        }
    }

    fn clear_fault(&mut self, seat: SeatIndex) {
        if self.status == BenchStatus::Faulted(seat) {
            self.status = BenchStatus::Ready;
        }
    }

    fn slot(&self, index: SeatIndex) -> Option<&Slot<S>> {
        self.slots.get(usize::from(index.0))
    }

    fn indexed(&self) -> impl Iterator<Item = (SeatIndex, &Slot<S>)> {
        (0..=u8::MAX).map(SeatIndex).zip(&self.slots)
    }
}
