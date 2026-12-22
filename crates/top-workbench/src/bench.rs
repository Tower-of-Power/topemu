// SPDX-License-Identifier: MPL-2.0
//! The turn rule and the bench timeline (ADR-0040 §2.5, §2.9).

use alloc::vec::Vec;
use core::mem;

use top_host_api::{EventError, HostEvent, HostEventKind, StopReason};

use crate::{
    BenchEvent, BenchLog, ClockError, InputRouter, Instant, Record, RouteError, Seat, SeatClock,
    SeatFault, SeatIdentity, SeatIndex, SeatSink, TurnBound, TurnOutcome, router::pad,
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
}

/// Why the bench refused a change. Nothing was changed.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum BenchError {
    /// The bench is inside a turn. Finish it first.
    MidTurn,
    NoSuchSeat(SeatIndex),
    Route(RouteError),
    /// The seat refused its reset.
    Reset(EventError),
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum StepError {
    /// Every seat has been removed.
    Empty,
    Faulted(SeatIndex),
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
    pub refused: Vec<Refusal>,
}

struct Slot<S> {
    /// `None` once the seat was removed.
    seat: Option<S>,
    identity: SeatIdentity,
    clock: SeatClock,
    /// Instant of the seat's cut when its last turn ended.
    at: Instant,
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
    /// cut becomes its origin.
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
            let clock = SeatClock::new(seat.rate(), seat.cut(), phase).map_err(place)?;
            slots.push(Slot {
                identity: seat.identity(),
                at: clock.instant(seat.cut()).map_err(place)?,
                clock,
                seat: Some(seat),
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

    /// The seat that takes the next turn and the instant where it starts. A
    /// pacer may delay that turn. It cannot choose another one.
    #[must_use]
    pub fn next_turn(&self) -> Option<(SeatIndex, Instant)> {
        if let BenchStatus::Interrupted(seat) = self.status {
            return self.slot(seat).map(|slot| (seat, slot.at));
        }
        // `min_by_key` keeps the first of equal keys: the lowest index.
        self.indexed()
            .filter(|(_, slot)| slot.seat.is_some())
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
    /// Refuses an event inside a turn and one for an absent seat.
    pub fn admit(
        &mut self,
        seat: SeatIndex,
        event: HostEvent,
    ) -> Result<Result<(), Refusal>, BenchError> {
        self.at_cut()?;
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
    /// A refused change leaves the bench and its log as they were.
    pub fn apply(&mut self, event: BenchEvent) -> Result<Vec<Refusal>, BenchError> {
        self.at_cut()?;
        let mut refused = Vec::new();
        match &event {
            BenchEvent::Route { player, route } => {
                let mut router = self.router.clone();
                router.set(*player, route.clone());
                // A route left over from a removed seat harms nobody. The new
                // one must name seats that are here.
                for (seat, _) in route.targets() {
                    if self.seat(seat).is_none() {
                        return Err(BenchError::Route(RouteError::NoSuchSeat(seat)));
                    }
                }
                router.check(|_| true).map_err(BenchError::Route)?;
                let before = mem::replace(&mut self.router, router).targets();
                let after = self.router.targets();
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
            }
            BenchEvent::Reset { seat, kind } => {
                self.seat_mut(*seat)
                    .ok_or(BenchError::NoSuchSeat(*seat))?
                    .admit(&[HostEvent {
                        at: None,
                        kind: HostEventKind::Reset(*kind),
                    }])
                    .map_err(BenchError::Reset)?;
                self.clear_fault(*seat);
            }
            BenchEvent::Remove { seat } => {
                self.slots
                    .get_mut(usize::from(seat.0))
                    .and_then(|slot| slot.seat.take())
                    .ok_or(BenchError::NoSuchSeat(*seat))?;
                self.clear_fault(*seat);
            }
        }
        self.log.push(Record::Bench {
            turn: self.turns,
            event,
        });
        Ok(refused)
    }

    /// Run the seat whose turn it is, with the events already admitted.
    pub(crate) fn take_turn(&mut self, host: &mut dyn BenchHost) -> Result<TurnReport, StepError> {
        if let BenchStatus::Faulted(seat) = self.status {
            return Err(StepError::Faulted(seat));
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
                    .filter(|(_, slot)| slot.seat.is_some() && slot.at == start)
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
