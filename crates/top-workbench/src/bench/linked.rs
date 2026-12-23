// SPDX-License-Identifier: MPL-2.0
//! Turns of a component with cables (ADR-0040 §2.5 S5, §2.7).

use alloc::{boxed::Box, vec, vec::Vec};
use core::{mem, num::NonZeroU64, ops::Range};

use top_time::Time;

use super::{Bench, BenchError, BenchHost, BenchStatus, LoadError, PowerOnError, TurnEnd};
use crate::{
    Arrival, BenchFile, Cable, CableEnd, CableError, CableIdentity, CableState, Fitting, Schedule,
    Seat, SeatFault, SeatImage, SeatIndex, SeatState, TurnBound, TurnOutcome,
};

/// Why a component's turn cannot go on, and the seat that caused it.
type Halt = (SeatIndex, TurnEnd);

/// A cable on the bench.
pub(super) struct Fitted {
    cable: Box<dyn Cable>,
    latency: NonZeroU64,
    ends: Vec<CableEnd>,
    /// Values given to outside ends since the last turn, by end.
    outside: Vec<(u8, u64)>,
    /// Values on their way, in order.
    arrivals: Vec<Arrival>,
}

impl Fitted {
    fn reaches(&self, index: SeatIndex) -> bool {
        self.ends
            .iter()
            .any(|end| matches!(end, CableEnd::Seat { seat, .. } if *seat == index))
    }
}

/// Seats joined by cables.
#[derive(Default)]
pub(super) struct Link {
    /// In order.
    pub(super) seats: Vec<SeatIndex>,
    /// Indexes into the bench's cables, in order.
    cables: Vec<usize>,
    /// The cables' clock at the last bench cut.
    run: u64,
    /// The turn that has begun and has not reached its bound.
    progress: Option<Progress>,
}

struct Progress {
    target: u64,
    /// One per seat of the link.
    places: Vec<Place>,
    /// What seats drove and the cables have not settled.
    drives: Vec<Drive>,
}

#[derive(Clone, Copy)]
struct Place {
    /// The seat has run every tick before this one.
    done: u64,
    /// It has been handed every arrival before this one.
    given: u64,
    /// The tick that the slot's instant stands for.
    placed: u64,
}

#[derive(Clone, Copy)]
struct Drive {
    at: u64,
    cable: usize,
    end: u8,
    value: u64,
    /// Position in the link, `None` for an end outside the bench.
    seat: Option<usize>,
}

impl Progress {
    /// The least advanced seat's tick.
    fn front(&self) -> u64 {
        self.places
            .iter()
            .map(|place| place.done)
            .min()
            .unwrap_or(self.target)
    }
}

/// Hand a seat its arrivals of these ticks, in order of time over all of its
/// connectors. `false` if it has lost a connector.
fn hand_over<S: Seat>(
    seat: &mut S,
    cables: &[Fitted],
    link: &Link,
    index: SeatIndex,
    ticks: &Range<u64>,
    edge: impl Fn(u64) -> Time,
) -> bool {
    let mut due = Vec::new();
    for &cable in &link.cables {
        let Fitted { ends, arrivals, .. } = &cables[cable];
        for arrival in arrivals.iter().filter(|other| ticks.contains(&other.at)) {
            match ends[usize::from(arrival.end)] {
                CableEnd::Seat { seat, connector } if seat == index => {
                    due.push((arrival.at, cable, arrival.end, connector, arrival.value));
                }
                _ => {}
            }
        }
    }
    due.sort_unstable_by_key(|&(at, cable, end, ..)| (at, cable, end));
    for (at, _, _, connector, value) in due {
        let Some(end) = seat.link_end(connector) else {
            return false;
        };
        end.deliver(edge(at), value);
    }
    true
}

/// Take what a seat drove while it ran from the cut `start` to the edge
/// `reached`. `false` if a value lies elsewhere or out of order.
fn collect<S: Seat>(
    seat: &mut S,
    cables: &[Fitted],
    link: &Link,
    which: usize,
    (start, reached): (Time, u64),
    from: u64,
    drives: &mut Vec<Drive>,
) -> bool {
    let mut taken = Vec::new();
    for &cable in &link.cables {
        for (number, end) in (0..=u8::MAX).zip(&cables[cable].ends) {
            let connector = match *end {
                CableEnd::Seat { seat, connector } if seat == link.seats[which] => connector,
                _ => continue,
            };
            let Some(end) = seat.link_end(connector) else {
                return false;
            };
            end.take_drives(&mut taken);
            let mut next = start.edge;
            for (time, value) in taken.drain(..) {
                if time.domain != start.domain || !(next..reached).contains(&time.edge) {
                    return false;
                }
                next = time.edge + 1;
                drives.push(Drive {
                    at: from + (time.edge - start.edge),
                    cable,
                    end: number,
                    value,
                    seat: Some(which),
                });
            }
        }
    }
    true
}

impl<S: Seat> Bench<S> {
    pub(super) fn fit(&mut self, fittings: Vec<Fitting>) -> Result<(), PowerOnError> {
        let mut taken = Vec::new();
        for (index, Fitting { cable, ends }) in fittings.into_iter().enumerate() {
            let number = u8::try_from(index).unwrap_or(u8::MAX);
            let refuse = |error| Err(PowerOnError::Cable(number, error));
            if index > usize::from(u8::MAX) || ends.len() > 256 {
                return refuse(CableError::TooMany);
            }
            let mut seats = Vec::new();
            let mut clocks = Vec::new();
            for end in &ends {
                let CableEnd::Seat { seat, connector } = *end else {
                    continue;
                };
                let present = self
                    .seat_mut(seat)
                    .is_some_and(|machine| machine.link_end(connector).is_some());
                if !present {
                    return refuse(CableError::NoSuchConnector);
                }
                if taken.contains(&(seat, connector)) {
                    return refuse(CableError::Taken);
                }
                taken.push((seat, connector));
                seats.push(seat);
                clocks.extend(self.clock(seat).copied());
            }
            let Some(first) = clocks.first() else {
                return refuse(CableError::Loose);
            };
            let aligned = clocks
                .iter()
                .all(|clock| (clock.rate(), clock.phase()) == (first.rate(), first.phase()));
            if !aligned {
                return refuse(CableError::UnequalClocks);
            }
            if !cable.accepts(&clocks) {
                return refuse(CableError::Refused);
            }

            let latency = cable.latency();
            self.identity.cables.push(CableIdentity {
                kind: cable.kind(),
                revision: cable.revision(),
                latency: latency.get(),
                ends: ends.clone(),
            });
            self.cables.push(Fitted {
                cable,
                latency,
                ends,
                outside: Vec::new(),
                arrivals: Vec::new(),
            });
            // The new cable joins every link it touches into one.
            let mut link = Link {
                seats,
                cables: vec![index],
                ..Link::default()
            };
            let (joined, apart) = mem::take(&mut self.links)
                .into_iter()
                .partition::<Vec<_>, _>(|other| {
                    other.seats.iter().any(|seat| link.seats.contains(seat))
                });
            self.links = apart;
            for other in joined {
                link.seats.extend(other.seats);
                link.cables.extend(other.cables);
            }
            link.seats.sort_unstable();
            link.seats.dedup();
            link.cables.sort_unstable();
            self.links.push(link);
        }
        Ok(())
    }

    /// The position of the link that `seat` belongs to.
    pub(super) fn link_of(&self, seat: SeatIndex) -> Option<usize> {
        self.links
            .iter()
            .position(|link| link.seats.contains(&seat))
    }

    /// Whether a fault has left a component inside its turn.
    pub(super) fn is_ragged(&self) -> bool {
        self.links.iter().any(|link| link.progress.is_some())
    }

    /// The seat was reset or put back, so it has lost what it was handed and has not used.
    pub(super) fn hand_over_again(&mut self, seat: SeatIndex) {
        for link in &mut self.links {
            if let Some(progress) = &mut link.progress {
                for (index, place) in link.seats.iter().zip(&mut progress.places) {
                    if *index == seat {
                        place.given = place.done;
                    }
                }
            }
        }
    }

    /// Give a value to an end outside the bench. Returns whether to log it.
    pub(super) fn outside(&mut self, cable: u8, end: u8, value: u64) -> Result<bool, BenchError> {
        let none = BenchError::NoOutsideEnd { cable, end };
        let index = usize::from(cable);
        let place = self
            .cables
            .get(index)
            .and_then(|fitted| fitted.ends.get(usize::from(end)));
        let Some(&CableEnd::Outside { recorded, .. }) = place else {
            return Err(none);
        };
        if let Some(link) = self.links.iter().find(|link| link.cables.contains(&index)) {
            if link.progress.is_some() {
                return Err(BenchError::MidTurn);
            }
            if let Some(&held) = link.seats.iter().find(|&&seat| self.is_held(seat)) {
                return Err(BenchError::Held(held));
            }
        }
        let outside = &mut self.cables[index].outside;
        outside.retain(|&(other, _)| other != end);
        outside.push((end, value));
        outside.sort_unstable();
        Ok(recorded)
    }

    /// Take or go on with a turn of a whole component. Returns the seat that
    /// ended it early, or the first one.
    pub(super) fn linked_turn(
        &mut self,
        which: usize,
        host: &mut dyn BenchHost,
    ) -> (SeatIndex, TurnEnd) {
        let mut link = mem::take(&mut self.links[which]);
        let fresh = link.progress.is_none();
        let result = match link.progress.take().map_or_else(|| self.begin(&link), Ok) {
            Ok(mut progress) => {
                let result = self.advance(&link, &mut progress, fresh, host);
                if !matches!(result, Err((_, TurnEnd::Stopped(_)))) {
                    self.place(&link, &mut progress);
                }
                if result.is_ok() {
                    link.run = progress.target;
                } else {
                    link.progress = Some(progress);
                }
                result
            }
            Err(halt) => Err(halt),
        };
        let end = result.map_or_else(|halt| halt, |()| (link.seats[0], TurnEnd::Complete));
        self.links[which] = link;
        end
    }

    fn begin(&mut self, link: &Link) -> Result<Progress, Halt> {
        let run = link.run;
        let bound = |slice: NonZeroU64| (run / slice).checked_add(1)?.checked_mul(slice.get());
        let target = link
            .cables
            .iter()
            .filter_map(|&cable| bound(self.cables[cable].cable.slice()))
            .min()
            .filter(|target| {
                link.seats.iter().all(|&seat| {
                    let ticks = self.slots[usize::from(seat.0)].at.ticks();
                    ticks.checked_add(target - run).is_some()
                })
            })
            .ok_or((link.seats[0], TurnEnd::Failed(SeatFault::BadCut)))?;
        let mut drives = Vec::new();
        for &cable in &link.cables {
            let outside = mem::take(&mut self.cables[cable].outside);
            drives.extend(outside.into_iter().map(|(end, value)| Drive {
                at: run,
                cable,
                end,
                value,
                seat: None,
            }));
        }
        let place = Place {
            done: run,
            given: run,
            placed: run,
        };
        Ok(Progress {
            target,
            places: vec![place; link.seats.len()],
            drives,
        })
    }

    /// Move the seats' instants to where the seats now stand.
    fn place(&mut self, link: &Link, progress: &mut Progress) {
        for (seat, place) in link.seats.iter().zip(&mut progress.places) {
            let slot = &mut self.slots[usize::from(seat.0)];
            // `begin` has checked the sum.
            let ticks = slot.at.ticks() + (place.done - place.placed);
            slot.at = slot.clock.at_ticks(ticks);
            place.placed = place.done;
        }
    }

    fn advance(
        &mut self,
        link: &Link,
        progress: &mut Progress,
        fresh: bool,
        host: &mut dyn BenchHost,
    ) -> Result<(), Halt> {
        if fresh && self.schedule == Schedule::Speculative {
            while progress.front() < progress.target {
                if !self.speculate(link, progress, host)? {
                    break;
                }
            }
        }
        // After a fault the others still go as far as the failed seat's cut
        // allows. Where they stand then does not depend on the schedule.
        let mut failed = Vec::new();
        let mut fault = None;
        loop {
            let front = progress.front();
            self.settle(link, progress, front)?;
            if front == progress.target {
                return Ok(());
            }
            let next = progress
                .places
                .iter()
                .enumerate()
                .filter(|(which, _)| !failed.contains(which))
                .map(|(which, place)| (place.done, which, self.goal(link, progress, which, front)))
                .filter(|&(done, _, goal)| done < goal)
                .min();
            let Some((_, which, goal)) = next else {
                return Err(fault.unwrap_or((link.seats[0], TurnEnd::Failed(SeatFault::Contract))));
            };
            match self.run_seat(link, progress, which, goal, host) {
                Ok(()) => {}
                Err(halt @ (_, TurnEnd::Failed(_))) => {
                    failed.push(which);
                    fault.get_or_insert(halt);
                }
                Err(halt) => return Err(halt),
            }
        }
    }

    /// How far a seat may run while the least advanced one is at `front`.
    fn goal(&self, link: &Link, progress: &Progress, which: usize, front: u64) -> u64 {
        link.cables
            .iter()
            .map(|&cable| &self.cables[cable])
            .filter(|fitted| fitted.reaches(link.seats[which]))
            .map(|fitted| front.saturating_add(fitted.latency.get()))
            .fold(progress.target, u64::min)
    }

    /// One round: all seats go from the same tick to a later one that no
    /// unknown arrival precedes. `false` if that did not work out and the
    /// seats are back where the round began.
    fn speculate(
        &mut self,
        link: &Link,
        progress: &mut Progress,
        host: &mut dyn BenchHost,
    ) -> Result<bool, Halt> {
        let from = progress.front();
        self.settle(link, progress, from)?;
        let mut end = progress.target;
        for &cable in &link.cables {
            let fitted = &self.cables[cable];
            if let Some(at) = fitted.cable.deadline() {
                end = end.min(at.saturating_add(fitted.latency.get()));
            }
        }
        end = self.first_effect(progress, end);

        let mut kept = Vec::with_capacity(link.seats.len());
        for &index in &link.seats {
            let Some(seat) = self.seat_mut(index) else {
                return Ok(false);
            };
            let cut = seat.cut();
            let Ok(image) = seat.checkpoint() else {
                return Ok(false);
            };
            kept.push((image, cut));
        }
        for &index in &link.seats {
            host.sink(index).mark();
        }
        // `end` only moves back, and never to `from`: a drive is at `from` or
        // later and the latency is at least one tick.
        let open = |place: &Place, end| place.done != end || place.given > end;
        while progress.places.iter().any(|place| open(place, end)) {
            for (which, start) in kept.iter().enumerate() {
                let Place { done, given, .. } = progress.places[which];
                if given > end {
                    if done <= end && !self.is_awaited(link, which, &(end..given)) {
                        // It yielded in time and holds nothing for later.
                        progress.places[which].given = end;
                    } else {
                        self.take_back(link, progress, which, from, start, host)?;
                    }
                }
                while progress.places[which].done < end && progress.places[which].given <= end {
                    if let Err((halted, cause)) = self.run_seat(link, progress, which, end, host) {
                        // Another seat might have changed what led here, so
                        // only lockstep may report it.
                        for (which, start) in kept.iter().enumerate() {
                            self.take_back(link, progress, which, from, start, host)?;
                        }
                        if let (TurnEnd::Stopped(stop), Some(seat)) = (cause, self.seat_mut(halted))
                        {
                            seat.rearm(&stop);
                        }
                        return Ok(false);
                    }
                    end = self.first_effect(progress, end);
                }
            }
        }
        self.settle(link, progress, end)?;
        Ok(true)
    }

    /// Whether an arrival for this seat lies within these ticks.
    fn is_awaited(&self, link: &Link, which: usize, ticks: &Range<u64>) -> bool {
        let index = link.seats[which];
        link.cables.iter().any(|&cable| {
            let Fitted { ends, arrivals, .. } = &self.cables[cable];
            arrivals.iter().any(|arrival| {
                ticks.contains(&arrival.at)
                    && matches!(
                        ends[usize::from(arrival.end)],
                        CableEnd::Seat { seat, .. } if seat == index
                    )
            })
        })
    }

    /// The first tick, up to `end`, that an unsettled drive can influence.
    fn first_effect(&self, progress: &Progress, end: u64) -> u64 {
        progress
            .drives
            .iter()
            .map(|drive| {
                let latency = self.cables[drive.cable].latency.get();
                drive.at.saturating_add(latency)
            })
            .fold(end, u64::min)
    }

    /// Put a seat back at the start of a round, with nothing driven, handed
    /// over or shown since.
    fn take_back(
        &mut self,
        link: &Link,
        progress: &mut Progress,
        which: usize,
        from: u64,
        (image, cut): &(SeatImage, Time),
        host: &mut dyn BenchHost,
    ) -> Result<(), Halt> {
        let index = link.seats[which];
        if let Err(error) = self.restore(index, image, *cut) {
            self.status = BenchStatus::Broken;
            return Err((index, TurnEnd::Failed(SeatFault::Lost(error))));
        }
        host.sink(index).take_back();
        progress.drives.retain(|drive| drive.seat != Some(which));
        let place = &mut progress.places[which];
        place.done = from;
        place.given = from;
        Ok(())
    }

    /// Let the cables act on everything before `limit`, which every seat has
    /// reached.
    fn settle(&mut self, link: &Link, progress: &mut Progress, limit: u64) -> Result<(), Halt> {
        let fault = Err((link.seats[0], TurnEnd::Failed(SeatFault::Cable)));
        for &index in &link.cables {
            let fitted = &mut self.cables[index];
            loop {
                let driven = progress
                    .drives
                    .iter()
                    .filter(|drive| drive.cable == index)
                    .map(|drive| drive.at);
                let next = driven.chain(fitted.cable.deadline()).min();
                let Some(at) = next.filter(|&at| at < limit) else {
                    break;
                };
                let mut driven = Vec::new();
                progress.drives.retain(|drive| {
                    let due = drive.cable == index && drive.at == at;
                    if due {
                        driven.push((drive.end, drive.value));
                    }
                    !due
                });
                // The order of the ends, not that of the schedule.
                driven.sort_unstable();
                let mut levels = Vec::new();
                fitted.cable.settle(at, &driven, &mut levels);
                if fitted.cable.deadline().is_some_and(|next| next <= at) {
                    return fault;
                }
                let at = at.saturating_add(fitted.latency.get());
                for (end, value) in levels {
                    match fitted.ends.get(usize::from(end)) {
                        // Nobody listens there yet (C9).
                        Some(CableEnd::Outside { .. }) => {}
                        Some(CableEnd::Seat { seat, .. }) => {
                            // `given` is never behind `done`: a seat would
                            // miss a value it has been handed past.
                            let late = link
                                .seats
                                .iter()
                                .zip(&progress.places)
                                .any(|(index, place)| index == seat && at < place.given);
                            let twice = fitted
                                .arrivals
                                .iter()
                                .any(|other| (other.at, other.end) == (at, end));
                            if late || twice {
                                return fault;
                            }
                            fitted.arrivals.push(Arrival { at, end, value });
                        }
                        None => return fault,
                    }
                }
            }
            fitted.arrivals.retain(|arrival| arrival.at >= limit);
            fitted.arrivals.sort_unstable();
        }
        Ok(())
    }

    /// Run one seat towards `goal` with every arrival before it, and collect
    /// what it drives. A seat may yield before the goal.
    fn run_seat(
        &mut self,
        link: &Link,
        progress: &mut Progress,
        which: usize,
        goal: u64,
        host: &mut dyn BenchHost,
    ) -> Result<(), Halt> {
        let index = link.seats[which];
        let fail = |fault| Err((index, TurnEnd::Failed(fault)));
        let place = &mut progress.places[which];
        let from = place.done;
        let Some(seat) = self.slots[usize::from(index.0)].seat.as_mut() else {
            return fail(SeatFault::Contract);
        };
        let start = seat.cut();
        let Some(last) = start.edge.checked_add(goal - from) else {
            return fail(SeatFault::BadCut);
        };
        let edge = |at: u64| Time {
            domain: start.domain,
            edge: start.edge + (at - from),
        };

        if !hand_over(seat, &self.cables, link, index, &(place.given..goal), edge) {
            return fail(SeatFault::Contract);
        }
        place.given = place.given.max(goal);

        let outcome = seat.turn(TurnBound::Until(edge(goal)), host.sink(index));
        let cut = seat.cut();
        let reached = cut
            .edge_on(start.domain)
            .ok()
            .filter(|edge| (start.edge..=last).contains(edge));
        let Some(reached) = reached else {
            return fail(match outcome {
                TurnOutcome::Failed(fault) => fault,
                _ => SeatFault::BadCut,
            });
        };
        place.done = from + (reached - start.edge);

        let ran = (start, reached);
        if !collect(
            seat,
            &self.cables,
            link,
            which,
            ran,
            from,
            &mut progress.drives,
        ) {
            return fail(SeatFault::Contract);
        }
        match outcome {
            TurnOutcome::Reached if reached == last => Ok(()),
            TurnOutcome::Yielded(at) if at == cut && reached > start.edge => Ok(()),
            TurnOutcome::Reached | TurnOutcome::Yielded(_) => fail(SeatFault::Contract),
            TurnOutcome::Stopped(reason) => Err((index, TurnEnd::Stopped(reason))),
            TurnOutcome::Failed(fault) => fail(fault),
        }
    }

    pub(super) fn save_cables(&self) -> Vec<CableState> {
        let run = |cable: usize| {
            self.links
                .iter()
                .find(|link| link.cables.contains(&cable))
                .map_or(0, |link| link.run)
        };
        self.cables
            .iter()
            .enumerate()
            .map(|(index, fitted)| CableState {
                run: run(index),
                outside: fitted.outside.clone(),
                arrivals: fitted.arrivals.clone(),
                state: fitted.cable.save(),
            })
            .collect()
    }

    /// Check the cable records of a file against each other and against the
    /// seats' places. The number of records is already checked.
    pub(super) fn check_cables(&self, file: &BenchFile) -> bool {
        self.links.iter().all(|link| {
            let place = |seat: &SeatIndex| {
                let state = file.seats.get(usize::from(seat.0))?.as_ref();
                state.map(|SeatState { ticks, held, .. }| (*ticks, *held))
            };
            let run = file.cables[link.cables[0]].run;
            let together = link
                .seats
                .iter()
                .all(|seat| place(seat).is_some() && place(seat) == place(&link.seats[0]));
            together
                && link.cables.iter().all(|&cable| {
                    let (state, ends) = (&file.cables[cable], &self.cables[cable].ends);
                    let outside = |end: u8| {
                        ends.get(usize::from(end))
                            .map(|end| matches!(end, CableEnd::Outside { .. }))
                    };
                    let key = |arrival: &Arrival| (arrival.at, arrival.end);
                    state.run == run
                        && state
                            .outside
                            .iter()
                            .all(|&(end, _)| outside(end) == Some(true))
                        && state.outside.windows(2).all(|pair| pair[0].0 < pair[1].0)
                        && state
                            .arrivals
                            .iter()
                            .all(|arrival| arrival.at >= run && outside(arrival.end) == Some(false))
                        && state
                            .arrivals
                            .windows(2)
                            .all(|pair| key(&pair[0]) < key(&pair[1]))
                })
        })
    }

    pub(super) fn keep_cables(&self) -> Vec<Vec<u8>> {
        self.cables
            .iter()
            .map(|fitted| fitted.cable.save())
            .collect()
    }

    /// Load the cables' own records, or say which one refused.
    pub(super) fn restore_cables<'a>(
        &mut self,
        states: impl Iterator<Item = &'a [u8]>,
    ) -> Result<(), LoadError> {
        for ((cable, fitted), state) in (0..=u8::MAX).zip(&mut self.cables).zip(states) {
            fitted
                .cable
                .restore(state)
                .map_err(|error| LoadError::Cable {
                    cable,
                    error,
                    undone: true,
                })?;
        }
        Ok(())
    }

    /// Take the rest of the checked cable records of a file.
    pub(super) fn adopt_cables(&mut self, file: &BenchFile) {
        for (fitted, state) in self.cables.iter_mut().zip(&file.cables) {
            fitted.outside.clone_from(&state.outside);
            fitted.arrivals.clone_from(&state.arrivals);
        }
        for link in &mut self.links {
            link.run = file.cables[link.cables[0]].run;
            link.progress = None;
        }
    }
}
