// SPDX-License-Identifier: MPL-2.0
//! The turn rule and the bench timeline (ADR-0040 §2.5, §2.9).

use alloc::{vec, vec::Vec};
use core::mem;

use top_host_api::{EventError, HostEvent, HostEventKind, StateError, StopReason};

use crate::{
    BenchEvent, BenchLog, ClockError, InputRouter, Instant, Record, Route, RouteError, Seat,
    SeatClock, SeatFault, SeatIdentity, SeatImage, SeatIndex, SeatSink, TurnBound, TurnOutcome,
    router::pad,
};

/// The controls of every host player at one bench instant.
#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct HostSample {
    /// Held buttons per player, routed by the [`InputRouter`].
    pub pads: Vec<u16>,
    /// Events the host has already translated for one seat, such as relative
    /// motion, a key or a disc change. They bypass the router.
    pub direct: Vec<(SeatIndex, HostEvent)>,
}

/// The host as the bench sees it.
pub trait BenchHost {
    /// Sample the controls. The bench asks at most once per distinct instant.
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
    /// The bench is inside a turn. Finish it first.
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
    /// See [`BenchStatus::Broken`].
    Broken,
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
    identity: SeatIdentity,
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

/// Several machines on one deterministic timeline.
pub struct Bench<S> {
    slots: Vec<Slot<S>>,
    router: InputRouter,
    turns: u64,
    status: BenchStatus,
    /// The last sample, held while seats that share its instant are due.
    sample: Option<(Instant, HostSample)>,
    log: BenchLog,
}

impl<S: Seat> Bench<S> {
    /// Place the seats, each with its phase in own ticks. Every seat's current
    /// cut becomes its first anchor.
    ///
    /// # Errors
    /// Refuses an empty bench, more than 256 seats, a seat whose clock cannot
    /// be placed and a router that does not fit the seats.
    pub fn power_on(seats: Vec<(S, u64)>, router: InputRouter) -> Result<Self, PowerOnError> {
        if seats.is_empty() {
            return Err(PowerOnError::NoSeats);
        }
        let mut slots = Vec::with_capacity(seats.len());
        for (index, (seat, phase)) in seats.into_iter().enumerate() {
            let index = u8::try_from(index)
                .map(SeatIndex)
                .map_err(|_| PowerOnError::TooManySeats)?;
            let place = |error| PowerOnError::Clock(index, error);
            let cut = seat.cut();
            let clock = SeatClock::new(seat.rate(), cut, phase).map_err(place)?;
            slots.push(Slot {
                identity: seat.identity(),
                at: clock.instant(cut).map_err(place)?,
                clock,
                seat: Some(seat),
                held: None,
            });
        }
        let bench = Self {
            slots,
            router,
            turns: 0,
            status: BenchStatus::Ready,
            sample: None,
            log: BenchLog::default(),
        };
        bench
            .router
            .check(|seat| bench.seat(seat).is_some())
            .map_err(PowerOnError::Route)?;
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

    /// The seat's identity at power-on. It outlives the seat's removal.
    #[must_use]
    pub fn identity(&self, index: SeatIndex) -> Option<&SeatIdentity> {
        self.slot(index).map(|slot| &slot.identity)
    }

    /// Whether the seat waits. A held seat takes no turns and accepts no
    /// host events. A reset, an import and the release of controls it lost to a
    /// change of route still reach it.
    #[must_use]
    pub fn is_held(&self, index: SeatIndex) -> bool {
        self.slot(index).is_some_and(|slot| slot.held.is_some())
    }

    /// The seats that move together with `seat`, in order: itself and every
    /// seat it is cabled to. No cable can be fitted yet.
    #[must_use]
    pub fn component(&self, seat: SeatIndex) -> Vec<SeatIndex> {
        vec![seat]
    }

    /// The seat that takes the next turn and the instant where it starts. A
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
            self.sample_for(seat, start, host, &mut refused);
        }
        let mut report = self.take_turn(host)?;
        report.refused = refused;
        Ok(report)
    }

    /// Admit one host event at a bench cut, outside the sampled controls. The
    /// inner result is the seat's answer. Only an accepted event is logged.
    ///
    /// # Errors
    /// Refuses an event inside a turn and one for an absent or held seat.
    pub fn admit(
        &mut self,
        seat: SeatIndex,
        event: HostEvent,
    ) -> Result<Result<(), Refusal>, BenchError> {
        self.at_cut()?;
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
        let before = mem::replace(&mut self.router, router).targets();
        let after = self.router.targets();
        let mut refused = Vec::new();
        for (seat, port) in before {
            if after.contains(&(seat, port)) {
                continue;
            }
            let released = self
                .seat_mut(seat)
                .map_or(Ok(()), |machine| machine.admit(&[pad(port, 0)]));
            if let Err(error) = released {
                refused.push(Refusal {
                    seat,
                    reason: RefusalReason::Event(error),
                });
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
        if self.component(index).len() > 1 {
            return Err(BenchError::NotAComponent);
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

    /// Run the seat whose turn it is, with the events already admitted.
    pub(crate) fn take_turn(&mut self, host: &mut dyn BenchHost) -> Result<TurnReport, StepError> {
        match self.status {
            BenchStatus::Faulted(seat) => return Err(StepError::Faulted(seat)),
            BenchStatus::Broken => return Err(StepError::Broken),
            BenchStatus::Ready | BenchStatus::Interrupted(_) => {}
        }
        let (index, start) = self.next_turn().ok_or(StepError::Empty)?;
        let slot = &mut self.slots[usize::from(index.0)];
        let seat = slot.seat.as_mut().ok_or(StepError::Empty)?;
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
        let turn = self.turns;
        if let TurnEnd::Stopped(_) = end {
            self.status = BenchStatus::Interrupted(index);
        } else {
            slot.at = cut.map_or(start, |at| at.max(start));
            self.turns += 1;
            self.status = if end == TurnEnd::Complete {
                BenchStatus::Ready
            } else {
                BenchStatus::Faulted(index)
            };
        }
        Ok(TurnReport {
            turn,
            seat: index,
            start,
            end,
            refused: Vec::new(),
        })
    }

    /// Route the controls of `start` to `seat`, sampling the host if no seat
    /// has begun a turn at that instant yet.
    fn sample_for(
        &mut self,
        seat: SeatIndex,
        start: Instant,
        host: &mut dyn BenchHost,
        refused: &mut Vec<Refusal>,
    ) {
        let mut sample = match self.sample.take() {
            Some((at, sample)) if at == start => sample,
            _ => {
                let due: Vec<_> = self
                    .indexed()
                    .filter(|(_, slot)| slot.runs() && slot.at == start)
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
        for event in events {
            // The bench is at a cut and the turn rule chose a present seat.
            if let Ok(Err(refusal)) = self.admit(seat, event) {
                refused.push(refusal);
            }
        }
    }

    fn at_cut(&self) -> Result<(), BenchError> {
        match self.status {
            BenchStatus::Interrupted(_) => Err(BenchError::MidTurn),
            BenchStatus::Broken => Err(BenchError::Broken),
            BenchStatus::Ready | BenchStatus::Faulted(_) => Ok(()),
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
