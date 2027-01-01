// SPDX-License-Identifier: MPL-2.0
//! The bench thread: commands, pacing, sound and publication around the turns.
use std::{
    borrow::Cow,
    collections::VecDeque,
    io,
    num::NonZeroU64,
    sync::{Arc, Mutex, PoisonError, mpsc},
    thread,
    time::Duration,
};

use top_host_api::{
    DebugError, DevicePath, EventError, HostEvent, HostEventKind, Probe, Ratio, RuleId, StateError,
    StepUnit, StopReason,
    clock::{CivilTime, ClockAct, ClockReading, ClockValue},
};
use top_session::GuardError;
use top_workbench::{
    Bench, BenchError, BenchEvent, BenchFile, BenchHost, BenchStatus, HostSample, InputRouter,
    Instant, LoadError, Refusal, RefusalReason, Seat, SeatImage, SeatIndex, SeatSink, StepError,
    TurnEnd,
};

use super::{
    BenchCommand, BenchCommandError, BenchMessage, BenchNotice, BenchOptions, BenchReply,
    BenchState, Closed, NewSeat, Rejoin, SeatState, Starter,
    history::History,
    input::Controls,
    mame,
    port::SeatPort,
    seat::{FieldSeat, Session},
};
use crate::{
    AudioFamily, AudioMonitor, Balance, Clock, Command, CommandError, ConsoleOff, Discontinuity,
    Event, FastForwardSpeed, Message, PacingMode, Reply, RewindState,
    audio::{Audio, Mixer},
    events::EventCloser,
    pacing::{Pacer, SpeedMeter},
};

/// The bench timeline as the pacer counts it.
const NANOSECONDS: Ratio = Ratio {
    numerator: 1_000_000_000,
    denominator: NonZeroU64::MIN,
};

/// How far one tick of a held rewind goes, and how long it lasts.
const REWIND_TICK: u64 = 1_000_000_000 / 60;

fn nanoseconds(at: Instant) -> u64 {
    let (seconds, den) = at.seconds();
    let den = u128::from(den);
    let whole = (seconds / den).saturating_mul(1_000_000_000);
    let rest = seconds % den * 1_000_000_000 / den;
    u64::try_from(whole.saturating_add(rest)).unwrap_or(u64::MAX)
}

/// The bench, including its early starts, assigns each admitted sample to
/// the turn on which its machine actually takes the field.
fn input_field(
    log: &top_workbench::BenchLog,
    controls: &Controls,
    seat: SeatIndex,
    field: u64,
    turn: u64,
) -> super::InputField {
    let mut pads = Vec::new();
    let mut others = 0;
    for record in log.records().iter().rev().take_while(|r| r.turn() == turn) {
        match record {
            top_workbench::Record::Input { seat: owner, .. } if *owner != seat => {}
            top_workbench::Record::Input {
                event:
                    HostEvent {
                        kind: HostEventKind::Pad { port, buttons },
                        ..
                    },
                ..
            } => {
                if !pads.iter().any(|&(p, _, _)| p == *port) {
                    pads.push((
                        *port,
                        *buttons,
                        controls.profile(usize::from(seat.0), *port),
                    ));
                }
            }
            _ => others += 1,
        }
    }
    pads.sort_by_key(|&(port, _, _)| port);
    super::InputField {
        seat,
        field,
        turn,
        pads,
        others,
    }
}

/// The machines, before and after they share a timeline.
struct Machines {
    /// In the order of their places. `None` for one that was closed.
    waiting: Vec<Option<FieldSeat>>,
    bench: Option<Bench<FieldSeat>>,
}

impl Machines {
    fn get(&mut self, seat: SeatIndex) -> Option<&mut FieldSeat> {
        match &mut self.bench {
            Some(bench) => bench.seat_mut(seat),
            None => self.waiting.get_mut(usize::from(seat.0))?.as_mut(),
        }
    }

    fn held(&self, seat: SeatIndex) -> bool {
        self.bench.as_ref().is_some_and(|bench| bench.is_held(seat))
    }

    fn instant(&self, seat: SeatIndex) -> Option<Duration> {
        let bench = self.bench.as_ref()?;
        let cut = bench.seat(seat)?.session.cut();
        let at = bench.clock(seat)?.instant(cut).ok()?;
        Some(Duration::from_nanos(nanoseconds(at)))
    }
}

/// What the bench keeps for the handle of one seat.
struct Station {
    /// `None` once the handle is gone.
    inbox: Option<mpsc::Receiver<Message>>,
    port: SeatPort,
    closed: mpsc::Sender<io::Result<()>>,
    /// The save workers died of this.
    broken: Option<io::Error>,
}

struct Host<'a> {
    controls: &'a mut Controls,
    stations: &'a mut [Station],
    mame: Option<&'a mame::Diagnostics>,
}

impl Host<'_> {
    fn prepare(&mut self, bench: &mut Bench<FieldSeat>) {
        if self.controls.router != *bench.router() {
            self.controls.router = bench.router().clone();
        }
        for (index, station) in self.stations.iter_mut().enumerate() {
            // An early seat has its controls and is inside its turn.
            let Some(seat) = u8::try_from(index)
                .ok()
                .map(SeatIndex)
                .filter(|&seat| !bench.is_early(seat))
                .and_then(|seat| bench.seat_mut(seat))
            else {
                continue;
            };
            self.controls.observe(index, seat.view());
            if seat.codes.is_none() {
                seat.codes = station.port.video.spare_codes();
            }
        }
    }
}

impl BenchHost for Host<'_> {
    fn sample(&mut self, _: Instant, due: &[SeatIndex]) -> HostSample {
        let mut direct = self.controls.sample(due);
        if let Some(reference) = self.mame {
            direct.retain_mut(|(seat, event)| reference.route(*seat, event));
        }
        HostSample {
            pads: Vec::new(),
            direct,
        }
    }

    fn sink(&mut self, seat: SeatIndex) -> &mut dyn SeatSink {
        &mut self.stations[usize::from(seat.0)].port
    }
}

/// A change that arrived inside a turn and waits for its end.
#[derive(Clone)]
enum Change {
    Hold(SeatIndex),
    Release(SeatIndex),
    Event(BenchEvent),
}

#[allow(clippy::struct_excessive_bools)] // Independent parts of the thread's state.
pub(super) struct Stage<'a> {
    clock: &'a dyn Clock,
    inbox: mpsc::Receiver<BenchMessage>,
    notices: mpsc::Sender<BenchNotice>,
    shared: Arc<Mutex<BenchState>>,
    closers: Arc<Mutex<Vec<EventCloser>>>,
    machines: Machines,
    /// A power-on failed, and the machines are gone.
    refused: bool,
    stations: Vec<Station>,
    controls: Controls,
    audio: Audio,
    /// Built at power-on.
    mixer: Option<Mixer>,
    balance: Balance,
    /// See [`BenchCommand::SetSameClock`].
    same_clock: bool,
    record: bool,
    observe_fields: bool,
    /// See [`BenchOptions::early_starts`].
    early_starts: bool,
    paused: bool,
    /// The seats whose first load is not answered, and what follows the last
    /// answer. The bench is paused while any is left.
    rejoin: Rejoin,
    fast_forward: Option<FastForwardSpeed>,
    /// A debugger step under way. Nothing sounds until it ends.
    stepping: Option<(SeatIndex, RuleId, StepUnit)>,
    changes: VecDeque<Change>,
    pacer: Pacer,
    meter: SpeedMeter,
    speed: f64,
    /// Bench nanoseconds at the start of the next turn. Never decreases
    /// between two anchors.
    edge: u64,
    deadline: Option<Duration>,
    slips: u64,
    history: History,
    rewinding: bool,
    identity: Option<u64>,
    mame: Option<Arc<mame::Diagnostics>>,
}

impl<'a> Stage<'a> {
    pub(super) fn new(
        clock: &'a dyn Clock,
        options: BenchOptions,
        inbox: mpsc::Receiver<BenchMessage>,
        notices: mpsc::Sender<BenchNotice>,
        shared: Arc<Mutex<BenchState>>,
        closers: Arc<Mutex<Vec<EventCloser>>>,
    ) -> Self {
        // The mixer brings every machine to this family's level, which plays
        // without make-up gain.
        let mut audio = Audio::new(options.audio_device, options.audio, AudioFamily::MegaDrive);
        audio.discontinuity(true);
        let mut stage = Self {
            clock,
            inbox,
            notices,
            shared,
            closers,
            machines: Machines {
                waiting: Vec::new(),
                bench: None,
            },
            refused: false,
            stations: Vec::new(),
            controls: Controls::new(options.input),
            audio,
            mixer: None,
            balance: options.balance,
            same_clock: false,
            record: options.record,
            observe_fields: false,
            early_starts: options.early_starts,
            paused: true,
            rejoin: Rejoin::default(),
            fast_forward: None,
            stepping: None,
            changes: VecDeque::new(),
            pacer: Pacer::new(clock.now(), 0, NANOSECONDS),
            meter: SpeedMeter::default(),
            speed: 0.0,
            edge: 0,
            deadline: None,
            slips: 0,
            history: History::new(options.rewind_seconds, options.rewind_bytes),
            rewinding: false,
            identity: None,
            mame: None,
        };
        stage.publish();
        stage
    }

    pub(super) fn audio_monitor(&self) -> AudioMonitor {
        self.audio.monitor()
    }

    pub(super) fn drive(&mut self) {
        #[cfg(target_os = "macos")]
        let mut activity = None;
        while !self.admit() {
            let now = self.clock.now();
            self.audio.poll(now);
            let retry = self.poll_saves(now);
            #[cfg(target_os = "macos")]
            if self.paused && !self.rewinding {
                activity = None;
            } else {
                activity.get_or_insert_with(crate::macos_activity::GameActivity::begin);
            }
            let idle = if self.rewinding {
                self.history.cuts().unwrap_or(0) == 0
            } else {
                self.paused
            };
            if idle {
                match retry {
                    Some(retry) => self.clock.wait_until(retry),
                    None => thread::park(),
                }
            } else if let Some(due) = self.deadline.filter(|due| *due > now) {
                self.clock
                    .wait_until(retry.map_or(due, |retry| due.min(retry)));
            } else if self.rewinding {
                self.rewind_tick(now);
                self.publish();
            } else {
                self.turn(self.stepping.is_some());
                self.publish();
            }
        }
        self.audio.discontinuity(true);
        for seat in self.seats() {
            self.close(seat);
        }
    }

    /// Every place, also those of closed seats.
    fn seats(&self) -> impl Iterator<Item = SeatIndex> + use<> {
        (0..=u8::MAX).map(SeatIndex).take(self.stations.len())
    }

    fn station(&mut self, seat: SeatIndex) -> &mut Station {
        &mut self.stations[usize::from(seat.0)]
    }

    fn emit(&self, seat: SeatIndex, event: Event) {
        self.stations[usize::from(seat.0)].port.events.send(event);
    }

    fn notify(&self, notice: BenchNotice) {
        // A host that dropped the receiver does not want to know.
        let _ = self.notices.send(notice);
    }

    fn status(&self) -> BenchStatus {
        self.machines
            .bench
            .as_ref()
            .map_or(BenchStatus::Ready, Bench::status)
    }

    /// Offer dirty save memory to the workers. A seat whose worker is gone
    /// can write nothing more, so the bench pauses.
    fn poll_saves(&mut self, now: Duration) -> Option<Duration> {
        if self.rewinding {
            // The writes wait until the timeline is chosen.
            return None;
        }
        let mut retry: Option<Duration> = None;
        for seat in self.seats() {
            let station = &mut self.stations[usize::from(seat.0)];
            let Some(machine) = self.machines.get(seat) else {
                continue;
            };
            match machine.poll_saves(now, &station.port.events) {
                Ok(due) => retry = retry.into_iter().chain(due).min(),
                Err(error) => {
                    let copy = io::Error::new(error.kind(), error.to_string());
                    station.port.events.send(Event::SaveFailed(copy));
                    station.broken = Some(error);
                    self.pause(false);
                    self.publish();
                }
            }
        }
        retry
    }

    /// Take everything that waits. True when the bench is to end.
    fn admit(&mut self) -> bool {
        let mut busy = true;
        let mut any = false;
        while std::mem::take(&mut busy) {
            loop {
                match self.inbox.try_recv() {
                    Ok(BenchMessage::Seat(starter, reply)) => {
                        let _ = reply.send(self.place(starter, false));
                    }
                    Ok(BenchMessage::Mame(starter, reply)) => {
                        let _ = reply.send(self.place(starter, true));
                    }
                    Ok(BenchMessage::PowerOn {
                        phases,
                        router,
                        rejoin,
                        reply,
                    }) => {
                        let result = self.power_on(&phases, router, rejoin);
                        self.publish();
                        let _ = reply.send(result);
                    }
                    Ok(BenchMessage::Command(tag, command)) => {
                        let result = self.command(command);
                        self.publish();
                        self.notify(BenchNotice::Command { tag, result });
                    }
                    Err(mpsc::TryRecvError::Empty) => break,
                    Ok(BenchMessage::Shutdown(taken)) => {
                        drop(taken);
                        return true;
                    }
                    Err(mpsc::TryRecvError::Disconnected) => return true,
                }
                busy = true;
            }
            for seat in self.seats() {
                while let Some(inbox) = &self.stations[usize::from(seat.0)].inbox {
                    match inbox.try_recv() {
                        Ok(Message::Shutdown(taken)) => {
                            // Taken now. Closing writes the seat's saves.
                            drop(taken);
                            self.close(seat);
                            self.publish();
                        }
                        Err(mpsc::TryRecvError::Disconnected) => {
                            self.close(seat);
                            self.publish();
                        }
                        Ok(message) => self.message(seat, message),
                        Err(mpsc::TryRecvError::Empty) => break,
                    }
                    busy = true;
                }
            }
            any |= busy;
        }
        if any {
            self.publish();
        }
        false
    }

    fn place(&mut self, starter: Starter, reference: bool) -> io::Result<Closed> {
        if self.machines.bench.is_some() {
            return Err(io::Error::other("the bench is powered on: no seat is free"));
        }
        self.usable()?;
        if self.mame.is_some() {
            return Err(io::Error::other(
                "the MAME reference occupies the last place",
            ));
        }
        if reference {
            self.admit_reference()?;
        }
        let NewSeat {
            mut seat,
            refused,
            endpoints,
        } = starter()?;
        if let Session::Mame(reference) = &seat.session {
            let native = self
                .machines
                .waiting
                .iter()
                .flatten()
                .map(|s| mame::Origin {
                    identity: s.identity(),
                    cut: s.cut(),
                    rate: s.rate(),
                })
                .collect();
            self.mame = Some(reference.diagnostics(native)?);
            self.history.configure(0, 0);
        }
        let (sender, closed) = mpsc::channel();
        for error in refused {
            endpoints.outbox.send(Event::SaveFailed(error));
        }
        self.closers
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .push(endpoints.outbox.closer());
        self.controls.add(endpoints.input);
        self.stations.push(Station {
            inbox: Some(endpoints.inbox),
            port: SeatPort::new(
                endpoints.video,
                endpoints.outbox,
                endpoints.status,
                &mut seat,
            ),
            closed: sender,
            broken: None,
        });
        self.machines.waiting.push(Some(seat));
        self.publish();
        Ok(closed)
    }

    fn admit_reference(&mut self) -> io::Result<()> {
        if self.record || self.early_starts || self.machines.waiting.is_empty() {
            return Err(io::Error::other(
                "MAME needs a native bench without recording or early starts",
            ));
        }
        for seat in &mut self.machines.waiting {
            let seat = seat
                .as_mut()
                .ok_or_else(|| io::Error::other("closed native seat"))?;
            if seat.session.hosted_snapshot().is_some() || seat.session.debugger_status().0 {
                return Err(io::Error::other("MAME needs unclaimed native peers"));
            }
        }
        Ok(())
    }

    fn usable(&self) -> io::Result<()> {
        if self.refused {
            return Err(io::Error::other("the power-on of this bench was refused"));
        }
        Ok(())
    }

    fn power_on(&mut self, phases: &[u64], router: InputRouter, rejoin: Rejoin) -> io::Result<()> {
        if self.machines.bench.is_some() {
            return Err(io::Error::other("the bench is already powered on"));
        }
        self.usable()?;
        if self.machines.waiting.iter().any(Option::is_none) {
            return Err(io::Error::other("a seat was closed before power-on"));
        }
        if self.mame.is_some() && rejoin != Rejoin::default() {
            return Err(io::Error::other(
                "a MAME bench requires a paused cold start",
            ));
        }
        let places = self.machines.waiting.len();
        if rejoin.seats.iter().any(|s| usize::from(s.0) >= places) {
            return Err(io::Error::other("no such seat is to take up a state"));
        }
        let seats: Vec<_> = std::mem::take(&mut self.machines.waiting)
            .into_iter()
            .flatten()
            .collect();
        let families: Vec<_> = seats.iter().map(|s| s.session.audio_family()).collect();
        let phases = phases.iter().copied().chain(std::iter::repeat(0));
        let bench =
            Bench::power_on(seats.into_iter().zip(phases).collect(), router).map_err(|error| {
                self.refused = true;
                io::Error::other(format!("bench power-on: {error:?}"))
            })?;
        self.identity = self.mame.is_none().then(|| bench.identity().digest());
        self.machines.bench = Some(bench);
        self.mixer = Some(Mixer::new(self.audio.rate(), &families, self.balance));
        self.anchor(None);
        self.rejoin = rejoin;
        if !self.rejoining() {
            self.end_rejoin();
        }
        Ok(())
    }

    // --- Taking up states after power-on ---

    /// Whether a machine still stands at its power-on although it is to go on
    /// from somewhere else.
    fn rejoining(&self) -> bool {
        !self.rejoin.seats.is_empty()
    }

    /// The first load of this seat was answered, or it has left. The caller
    /// publishes.
    fn rejoined(&mut self, seat: SeatIndex) {
        if !self.rejoining() {
            return;
        }
        self.rejoin.seats.retain(|&waiting| waiting != seat);
        if !self.rejoining() {
            self.end_rejoin();
        }
    }

    fn end_rejoin(&mut self) {
        let resume = std::mem::take(&mut self.rejoin).resume;
        self.restart_history();
        if resume && let Err(BenchCommandError::Bench(error)) = self.resume() {
            self.notify(BenchNotice::Refused(error));
        }
    }

    /// Whether the bench runs, or will once the states are taken up.
    fn runs(&self) -> bool {
        !self.paused || self.rejoin.resume
    }

    /// End a seat and tell its handle how its saves went.
    fn close(&mut self, seat: SeatIndex) {
        if self.station(seat).inbox.take().is_none() {
            return;
        }
        let mut result = match self.machines.get(seat) {
            Some(machine) => machine.close(true),
            None => Ok(()),
        };
        let station = self.station(seat);
        if let Some(error) = station.broken.take() {
            result = Err(error);
        }
        let _ = station.closed.send(result);
        if self.stepping.is_some_and(|(stepping, ..)| stepping == seat) {
            self.stepping = None;
        }
        if self.machines.bench.is_some() {
            self.request(Change::Event(BenchEvent::Remove { seat }));
        } else if let Some(waiting) = self.machines.waiting.get_mut(usize::from(seat.0)) {
            *waiting = None;
        }
        self.rejoined(seat);
    }

    // --- The timeline ---

    /// Take one turn. A quiet one is neither heard nor paced.
    ///
    /// Turns that began early beside it (ADR-0040 §2.12.1) are taken with
    /// it. They started at the same instant, so no pacing, pause or command
    /// comes between them, and the bench rests with a seat early only behind
    /// a stop or a fault.
    fn turn(&mut self, quiet: bool) {
        loop {
            if !self.take_turn(quiet) {
                return;
            }
            let bench = self.machines.bench.as_ref();
            if !bench.is_some_and(|bench| bench.any_early() && bench.status() == BenchStatus::Ready)
            {
                break;
            }
        }
        self.apply_changes();
        if !self.paused {
            self.pace(quiet);
        }
    }

    /// Whether a seat has begun a turn that the order has not reached.
    fn early(&self) -> bool {
        self.machines.bench.as_ref().is_some_and(Bench::any_early)
    }

    /// One turn of the law. False if there was none to take.
    fn take_turn(&mut self, quiet: bool) -> bool {
        // A paused bench and a debugger step take exactly one turn.
        let early = self.early_starts && !self.paused && self.stepping.is_none();
        let Self {
            machines: Machines {
                bench: Some(bench), ..
            },
            controls,
            stations,
            mame,
            mixer,
            history,
            clock,
            ..
        } = self
        else {
            self.pause(false);
            return false;
        };
        bench.set_early_starts(early);
        let mut host = Host {
            controls,
            stations,
            mame: mame.as_deref(),
        };
        host.prepare(bench);
        let report = match bench.step(&mut host) {
            Ok(report) => report,
            Err(StepError::Empty | StepError::Faulted(_) | StepError::Broken) => {
                self.pause(false);
                return false;
            }
        };
        let members = bench.component(report.seat);
        let mut stops = Vec::new();
        let mut off = Vec::new();
        for &member in &members {
            let index = usize::from(member.0);
            let (Some(seat), Some(station)) = (bench.seat_mut(member), stations.get_mut(index))
            else {
                continue;
            };
            station.port.flush(seat);
            if let Some(mixer) = mixer.as_mut().filter(|_| !quiet) {
                mixer.push(index, &station.port.pcm);
            }
            station.port.pcm.clear();
            stops.extend(seat.stop.take().map(|reason| (member, reason)));
            if seat.switched_off() {
                off.push(member);
            }
        }
        if self.observe_fields && report.end == TurnEnd::Complete {
            for &member in &members {
                if let Some(machine) = bench.seat(member) {
                    let field = machine.field.saturating_sub(1);
                    let notice = input_field(bench.log(), controls, member, field, report.turn);
                    let _ = self.notices.send(BenchNotice::Field(notice));
                }
            }
        }
        if !self.record {
            drop(bench.take_log());
        }
        let at = bench.next_turn().map_or(0, |(_, at)| nanoseconds(at));
        let failures = history.record(bench, &members, at, *clock);
        self.report_captures(failures);
        self.report_refused(report.refused);
        match report.end {
            TurnEnd::Complete => {}
            TurnEnd::Stopped(reason) => stops.push((report.seat, reason)),
            TurnEnd::Failed(fault) => {
                self.pause(false);
                self.notify(BenchNotice::Fault {
                    seat: report.seat,
                    fault,
                });
            }
        }
        for (seat, reason) in stops {
            self.stopped(seat, reason);
        }
        for seat in off {
            self.power_off(seat);
        }
        true
    }

    fn report_refused(&self, refused: Vec<Refusal>) {
        for Refusal { seat, reason } in refused {
            if let RefusalReason::Event(error) = reason {
                self.emit(seat, Event::InputFailed(error));
            }
        }
    }

    fn report_captures(&self, failures: Vec<(SeatIndex, StateError)>) {
        for (seat, error) in failures {
            self.emit(seat, Event::RewindCaptureFailed(error));
        }
    }

    fn stopped(&mut self, seat: SeatIndex, reason: StopReason) {
        if !reason.step_pending && self.stepping.is_some_and(|(stepping, ..)| stepping == seat) {
            self.stepping = None;
        }
        self.pause(false);
        self.publish();
        self.emit(seat, Event::Stopped(reason));
        self.notify(BenchNotice::Stopped(seat));
    }

    fn power_off(&mut self, seat: SeatIndex) {
        self.pause(false);
        let station = &self.stations[usize::from(seat.0)];
        if let Some(machine) = self.machines.get(seat)
            && let Err(error) = machine.commit(self.clock.now(), &station.port.events)
        {
            station.port.events.send(Event::SaveFailed(error));
        }
        self.publish();
        self.emit(seat, Event::ConsoleOff(ConsoleOff::PoweredOff));
    }

    fn pace(&mut self, quiet: bool) {
        let now = self.clock.now();
        self.advance_edge();
        self.speed = self.meter.sample(now, self.edge, NANOSECONDS);
        self.deadline = None;
        let limit = self.fast_forward.map(FastForwardSpeed::multiplier);
        if limit != Some(None) {
            let (due, slip) = self.pacer.after_run(now, self.edge);
            self.deadline = Some(due);
            self.slips += u64::from(slip.is_some());
        }
        if quiet {
            return;
        }
        let limit = limit.flatten().map_or(f64::INFINITY, f64::from);
        let speed = (self.speed > 0.0).then_some(self.speed.min(limit));
        let silent = crate::audio::PcmQueue::default();
        let pcm = self.mixer.as_mut().map_or(&silent, |mixer| mixer.mix());
        self.audio
            .observe_speed(now, speed, self.fast_forward.is_some(), pcm);
        if !pcm.is_empty() {
            self.audio.submit(speed, pcm);
        }
    }

    fn advance_edge(&mut self) {
        let next = self.machines.bench.as_ref().and_then(Bench::next_turn);
        if let Some((_, at)) = next {
            self.edge = self.edge.max(nanoseconds(at));
        }
    }

    /// Start the pacing afresh from the present instant.
    fn anchor(&mut self, reason: Option<Discontinuity>) {
        let now = self.clock.now();
        self.edge = 0;
        self.advance_edge();
        let limit = self.fast_forward.and_then(FastForwardSpeed::multiplier);
        self.pacer = Pacer::new(now, self.edge, NANOSECONDS).with_multiplier(limit.unwrap_or(1));
        self.meter.reset(now, self.edge);
        self.speed = 0.0;
        self.deadline = None;
        let suspended = self.paused || self.rewinding || self.stepping.is_some();
        let continues = matches!(
            reason,
            Some(Discontinuity::Resume | Discontinuity::PacingChanged)
        );
        if !continues || !self.audio.resume_after_user_pause(suspended) {
            self.silence(suspended);
        }
        if let Some(reason) = reason {
            for seat in self.seats() {
                self.emit(seat, Event::Discontinuity(reason));
            }
        }
    }

    /// Drop all sound that waits.
    fn silence(&mut self, suspended: bool) {
        self.audio.discontinuity(suspended);
        if let Some(mixer) = &mut self.mixer {
            mixer.flush();
        }
    }

    /// With `drain`, play out what was produced and go on from there later.
    fn pause(&mut self, drain: bool) {
        self.paused = true;
        self.rejoin.resume = false;
        self.rewinding = false;
        self.controls.set_suspended(true);
        if drain {
            self.audio.pause_after_pending();
        } else {
            self.silence(true);
        }
        self.deadline = None;
        self.speed = 0.0;
    }

    fn resume(&mut self) -> Result<(), BenchCommandError> {
        self.runnable()?;
        self.paused = false;
        self.rewinding = false;
        self.controls.set_suspended(false);
        self.anchor(Some(Discontinuity::Resume));
        Ok(())
    }

    fn runnable(&self) -> Result<(), BenchCommandError> {
        if self.rejoining() {
            return Err(BenchCommandError::Rejoining);
        }
        let bench = self
            .machines
            .bench
            .as_ref()
            .ok_or(BenchCommandError::PoweredOff)?;
        match bench.status() {
            BenchStatus::Ready | BenchStatus::Interrupted(_) => Ok(()),
            BenchStatus::Faulted(seat) => Err(BenchCommandError::Faulted(seat)),
            BenchStatus::Broken => Err(BenchCommandError::Bench(BenchError::Broken)),
        }
    }

    /// Report a failed reference turn to a synchronous caller as well as
    /// the bench notice stream. Keep native command replies unchanged.
    fn reference_result(&self) -> Result<(), BenchCommandError> {
        if self.mame.is_some() {
            self.runnable()?;
        }
        Ok(())
    }

    // --- Rewind ---

    /// Forget the history and begin at the present cut. There is none before
    /// the machines are where they were: it would lead back to the power-on.
    fn restart_history(&mut self) {
        if self.rejoining() {
            return;
        }
        if std::mem::take(&mut self.rewinding) {
            self.controls.set_suspended(self.paused);
            self.deadline = None;
        }
        if let Some(bench) = &mut self.machines.bench {
            let at = bench.next_turn().map_or(0, |(_, at)| nanoseconds(at));
            let failures = self.history.restart(bench, at, self.clock);
            self.report_captures(failures);
        }
    }

    fn rewind_hold(&mut self, enabled: bool) -> Result<(), BenchCommandError> {
        if self.rewinding == enabled {
            return Ok(());
        }
        if enabled {
            self.finish_field()?;
            if self.history.cuts().is_none() {
                return Err(BenchCommandError::NoHistory);
            }
            // The workers stay idle while the machines go back.
            self.settle(None);
        }
        self.rewinding = enabled;
        self.controls.set_suspended(enabled || self.paused);
        self.anchor(Some(Discontinuity::Rewind));
        Ok(())
    }

    fn step_back(&mut self) -> Result<(), BenchCommandError> {
        if !self.paused {
            return Err(BenchCommandError::MustBePaused);
        }
        self.rewinding = false;
        self.finish_field()?;
        self.settle(None);
        self.go_back(u64::MAX)?;
        self.anchor(Some(Discontinuity::Rewind));
        Ok(())
    }

    /// Complete a field that a breakpoint has interrupted: history begins and
    /// ends at bench cuts.
    fn finish_field(&mut self) -> Result<(), BenchCommandError> {
        self.bench()?;
        if matches!(self.status(), BenchStatus::Interrupted(_)) {
            self.turn(true);
        }
        match self.status() {
            BenchStatus::Interrupted(_) => Err(BenchCommandError::Bench(BenchError::MidTurn)),
            BenchStatus::Broken => Err(BenchCommandError::Bench(BenchError::Broken)),
            BenchStatus::Ready | BenchStatus::Faulted(_) => Ok(()),
        }
    }

    fn rewind_tick(&mut self, now: Duration) {
        let from = self.edge;
        if self.go_back(from.saturating_sub(REWIND_TICK)).is_err() {
            self.rewinding = false;
            self.pause(false);
            return;
        }
        // Spaced cuts are further apart than a tick. The speed stays the same.
        let tick = Duration::from_nanos(from.saturating_sub(self.edge).max(REWIND_TICK));
        let due = self.deadline.unwrap_or(now).saturating_add(tick);
        self.deadline = Some(if due > now { due } else { now + tick });
    }

    /// Go back to the newest cut at or before `at`, by one cut at least.
    fn go_back(&mut self, at: u64) -> Result<(), BenchCommandError> {
        let bench = self
            .machines
            .bench
            .as_mut()
            .ok_or(BenchCommandError::PoweredOff)?;
        let back = self
            .history
            .back(bench, at)
            .ok_or(BenchCommandError::NoHistory)?
            .map_err(BenchCommandError::Load)?;
        if self.observe_fields {
            self.notify(BenchNotice::FieldsReset);
        }
        for seat in back.moved {
            let index = usize::from(seat.0);
            if let Some(machine) = self.machines.get(seat) {
                self.controls.loaded(index);
                self.stations[index].port.rewound(machine);
            }
        }
        if self.record && back.surplus != 0 {
            self.notify(BenchNotice::LogShortened(back.surplus));
        }
        self.stepping = None;
        self.sync_holds();
        self.edge = 0;
        self.advance_edge();
        Ok(())
    }

    // --- Changes of the bench ---

    /// Make a change, or keep it for the end of the turn that a breakpoint
    /// has interrupted. A refusal then arrives as [`BenchNotice::Refused`].
    fn request(&mut self, change: Change) {
        self.changes.push_back(change);
        self.apply_changes();
    }

    fn apply_changes(&mut self) {
        if matches!(self.status(), BenchStatus::Interrupted(_)) {
            return;
        }
        // Behind a fault an early seat holds every change up but the one
        // that clears the fault. The others wait for that seat's turn.
        let mut waiting = VecDeque::new();
        while let Some(change) = self.changes.pop_front() {
            match self.apply(change.clone()) {
                Ok(()) => {}
                Err(BenchError::MidTurn) if self.early() => waiting.push_back(change),
                Err(error) => self.notify(BenchNotice::Refused(error)),
            }
        }
        waiting.append(&mut self.changes);
        self.changes = waiting;
    }

    /// Make a change now if the bench is at a cut, and report how it went.
    fn change(&mut self, change: Change) -> Result<(), BenchError> {
        if matches!(self.status(), BenchStatus::Interrupted(_)) {
            self.changes.push_back(change);
            return Ok(());
        }
        self.apply(change)
    }

    fn apply(&mut self, change: Change) -> Result<(), BenchError> {
        let result = match change {
            Change::Hold(seat) => self.hold(seat),
            Change::Release(seat) => self.release(seat),
            Change::Event(event) => self.event(event),
        };
        self.sync_holds();
        result
    }

    /// Tell the controls and the mixer who waits.
    fn sync_holds(&mut self) {
        for seat in self.seats() {
            let index = usize::from(seat.0);
            let waits = self.machines.held(seat) || self.machines.get(seat).is_none();
            self.controls.set_held(index, waits);
            if let Some(mixer) = &mut self.mixer {
                mixer.set_held(index, waits);
            }
        }
        if !self.paused {
            // Someone else may be next, later than the one who was.
            self.advance_edge();
            if self.deadline.is_some() {
                self.deadline = Some(self.pacer.due(self.edge));
            }
        }
    }

    fn event(&mut self, event: BenchEvent) -> Result<(), BenchError> {
        let bench = self.machines.bench.as_mut().ok_or(BenchError::MidTurn)?;
        let reset = matches!(event, BenchEvent::Reset { .. });
        let before_router =
            matches!(event, BenchEvent::Route { .. }).then(|| bench.router().clone());
        // These replace a machine's own ring or take the machine away.
        let restart =
            reset || matches!(event, BenchEvent::Import { .. } | BenchEvent::Remove { .. });
        let refused = bench.apply(event)?;
        if let Some(before) = before_router {
            let after = bench.router().clone();
            self.controls.route_changed(&before, &after);
        }
        if restart {
            self.restart_history();
        }
        if reset {
            self.controls.clear_gun_pulses();
        }
        self.report_refused(refused);
        Ok(())
    }

    fn component(&self, seat: SeatIndex) -> Result<Vec<SeatIndex>, BenchError> {
        let bench = self.machines.bench.as_ref();
        bench
            .filter(|bench| bench.seat(seat).is_some())
            .map(|bench| bench.component(seat))
            .ok_or(BenchError::NoSuchSeat(seat))
    }

    /// Hold a seat with its component. The last one that runs changes places
    /// with those that wait.
    fn hold(&mut self, seat: SeatIndex) -> Result<(), BenchError> {
        let seats = self.component(seat)?;
        if self.machines.held(seat) {
            return Ok(());
        }
        let first = self.event(BenchEvent::Hold {
            seats: seats.clone(),
        });
        if first != Err(BenchError::LastRunning) {
            return first;
        }
        let waiting = self.components(true);
        if waiting.is_empty() {
            return first;
        }
        for seats in waiting {
            self.event(BenchEvent::Release { seats })?;
        }
        self.event(BenchEvent::Hold { seats })
    }

    fn release(&mut self, seat: SeatIndex) -> Result<(), BenchError> {
        let seats = self.component(seat)?;
        if self.machines.held(seat) {
            self.event(BenchEvent::Release { seats })?;
        }
        Ok(())
    }

    /// The components that wait, or those that run.
    fn components(&self, held: bool) -> Vec<Vec<SeatIndex>> {
        let Some(bench) = &self.machines.bench else {
            return Vec::new();
        };
        bench
            .seats()
            .map(|(seat, _)| seat)
            .filter(|&seat| bench.is_held(seat) == held)
            .map(|seat| bench.component(seat))
            .filter({
                let mut seen = Vec::new();
                move |seats| {
                    let new = !seen.contains(seats);
                    if new {
                        seen.push(seats.clone());
                    }
                    new
                }
            })
            .collect()
    }

    /// One field of one component while the others wait (H6).
    fn advance(&mut self, seat: SeatIndex) -> Result<(), BenchCommandError> {
        if !self.paused {
            return Err(BenchCommandError::MustBePaused);
        }
        self.rewinding = false;
        self.runnable()?;
        if matches!(self.status(), BenchStatus::Interrupted(_)) {
            return Err(BenchCommandError::Bench(BenchError::MidTurn));
        }
        let own = self.component(seat).map_err(BenchCommandError::Bench)?;
        let waited = self.machines.held(seat);
        let others: Vec<_> = self
            .components(false)
            .into_iter()
            .filter(|seats| *seats != own)
            .collect();
        let mut result = Ok(());
        if waited {
            result = self.change(Change::Release(seat));
        }
        let mut held = Vec::new();
        for other in others {
            if result.is_ok() {
                result = self.change(Change::Hold(other[0]));
                held.push(other[0]);
            }
        }
        if result.is_ok() {
            self.turn(true);
            self.silence(true);
        }
        // Behind a breakpoint inside the field these wait for its end.
        for other in held {
            self.request(Change::Release(other));
        }
        if waited {
            self.request(Change::Hold(seat));
        }
        result.map_err(BenchCommandError::Bench)
    }

    /// Whether a command moves, reads or replaces the state of a machine.
    const fn acts_on_machines(command: &BenchCommand) -> bool {
        match command {
            BenchCommand::Resume
            | BenchCommand::Step
            | BenchCommand::Advance(_)
            | BenchCommand::Hold(_)
            | BenchCommand::Release(_)
            | BenchCommand::Reset { .. }
            // The ports that lose their player are let go of.
            | BenchCommand::Route { .. }
            | BenchCommand::RewindHold(true)
            | BenchCommand::StepBack
            | BenchCommand::SetSameClock(Some(_))
            | BenchCommand::Save
            | BenchCommand::Load(_) => true,
            BenchCommand::Pause
            | BenchCommand::FastForward(_)
            | BenchCommand::RewindHold(false)
            | BenchCommand::SetRewind { .. }
            | BenchCommand::SetBalance(_)
            | BenchCommand::SetSameClock(None)
            | BenchCommand::SetEarlyStarts(_)
            | BenchCommand::SetTypingSeat(_)
            | BenchCommand::SetAudioBufferTarget(_)
            | BenchCommand::ObserveFields(_)
            | BenchCommand::TakeLog => false,
        }
    }

    fn step_once(&mut self) -> Result<BenchReply, BenchCommandError> {
        if !self.paused {
            return Err(BenchCommandError::MustBePaused);
        }
        self.rewinding = false;
        self.runnable()?;
        self.turn(true);
        self.silence(true);
        self.reference_result()?;
        Ok(BenchReply::Done)
    }

    fn command(&mut self, command: BenchCommand) -> Result<BenchReply, BenchCommandError> {
        if self.mame.is_some() && !mame::permits(&command) {
            return Err(BenchCommandError::ObservationOnly);
        }
        if self.rejoining() && Self::acts_on_machines(&command) {
            return Err(BenchCommandError::Rejoining);
        }
        let change = match command {
            BenchCommand::Pause => {
                self.user_pause();
                return Ok(BenchReply::Done);
            }
            BenchCommand::Resume => {
                self.resume()?;
                return Ok(BenchReply::Done);
            }
            BenchCommand::Step => return self.step_once(),
            BenchCommand::Advance(seat) => {
                self.advance(seat)?;
                self.reference_result()?;
                return Ok(BenchReply::Done);
            }
            BenchCommand::FastForward(speed) => {
                if self.fast_forward != speed {
                    self.fast_forward = speed;
                    self.anchor(Some(Discontinuity::PacingChanged));
                }
                return Ok(BenchReply::Done);
            }
            BenchCommand::RewindHold(enabled) => {
                self.rewind_hold(enabled)?;
                return Ok(BenchReply::Done);
            }
            BenchCommand::StepBack => {
                self.step_back()?;
                return Ok(BenchReply::Done);
            }
            BenchCommand::SetRewind { seconds, bytes } => {
                self.history.configure(seconds, bytes);
                self.restart_history();
                return Ok(BenchReply::Done);
            }
            BenchCommand::SetBalance(balance) => {
                self.balance = balance;
                if let Some(mixer) = &mut self.mixer {
                    mixer.set_balance(balance);
                }
                return Ok(BenchReply::Done);
            }
            BenchCommand::SetSameClock(date) => {
                if let Some(date) = date {
                    self.set_clocks(date)?;
                }
                self.same_clock = date.is_some();
                return Ok(BenchReply::Done);
            }
            BenchCommand::SetEarlyStarts(on) => {
                self.early_starts = on;
                return Ok(BenchReply::Done);
            }
            BenchCommand::SetTypingSeat(seat) => {
                self.controls.set_typing_seat(seat);
                return Ok(BenchReply::Done);
            }
            BenchCommand::SetAudioBufferTarget(target) => {
                self.audio.set_buffer_target(target);
                return Ok(BenchReply::Done);
            }
            BenchCommand::Save => {
                let file = self.bench()?.save().map_err(BenchCommandError::Save)?;
                return Ok(BenchReply::State(file.encode()));
            }
            BenchCommand::Load(bytes) => {
                self.load(&bytes)?;
                return Ok(BenchReply::Done);
            }
            BenchCommand::ObserveFields(on) => {
                self.observe_fields = on;
                return Ok(BenchReply::Done);
            }
            BenchCommand::TakeLog => return Ok(BenchReply::Log(self.bench()?.take_log())),
            BenchCommand::Hold(seat) => Change::Hold(seat),
            BenchCommand::Release(seat) => Change::Release(seat),
            BenchCommand::Route { player, route } => {
                Change::Event(BenchEvent::Route { player, route })
            }
            BenchCommand::Reset { seat, kind } => Change::Event(BenchEvent::Reset { seat, kind }),
        };
        self.bench()?;
        self.change(change).map_err(BenchCommandError::Bench)?;
        Ok(BenchReply::Done)
    }

    /// How many machines have a clock that shows a date.
    fn dated(&mut self) -> usize {
        let dated = |clock: &ClockReading| matches!(clock.value, ClockValue::Date(_));
        self.seats()
            .filter(|&seat| {
                let machine = self.machines.get(seat);
                machine.is_some_and(|machine| machine.session.clock_readings().iter().any(dated))
            })
            .count()
    }

    fn set_clocks(&mut self, date: CivilTime) -> Result<(), BenchCommandError> {
        self.bench()?;
        self.clocks_free()?;
        if self.dated() < 2 {
            return Err(BenchCommandError::NoClocks);
        }
        self.change_clocks(ClockAct::Set(date), None)
    }

    /// Refuse a change that is for every clock while it could not reach one.
    fn clocks_free(&mut self) -> Result<(), BenchCommandError> {
        let held = self
            .seats()
            .find(|&seat| self.machines.held(seat) && self.machines.get(seat).is_some());
        let refusal = match self.status() {
            BenchStatus::Interrupted(_) => Some(BenchError::MidTurn),
            _ if self.early() => Some(BenchError::MidTurn),
            _ => held.map(BenchError::Held),
        };
        refusal.map_or(Ok(()), |error| Err(BenchCommandError::Bench(error)))
    }

    /// Hand a change to the clocks of all machines but one, each at the paths of
    /// its own machine. A clock that only counts is not set to a date. After a
    /// refusal the clocks differ, so they stop sharing their changes. The
    /// machines behind the one that refused still get this one.
    fn change_clocks(
        &mut self,
        act: ClockAct,
        but: Option<SeatIndex>,
    ) -> Result<(), BenchCommandError> {
        let mut result = Ok(());
        for seat in self.seats().filter(|&seat| Some(seat) != but) {
            let Some(machine) = self.machines.get(seat) else {
                continue;
            };
            // One event reaches every clock at a path.
            let mut paths = Vec::new();
            for clock in machine.session.clock_readings() {
                let takes = !matches!(
                    (act, clock.value),
                    (ClockAct::Set(_), ClockValue::Counter(_))
                );
                if takes && !paths.contains(&clock.path) {
                    paths.push(clock.path);
                }
            }
            for path in paths {
                let kind = HostEventKind::Clock { path, act };
                let refusal = match self.bench()?.admit(seat, HostEvent { at: None, kind }) {
                    Ok(Ok(())) => continue,
                    Ok(Err(refusal)) => match refusal.reason {
                        RefusalReason::Event(error) => BenchCommandError::Clock(seat, error),
                        RefusalReason::NotDue => {
                            BenchCommandError::Clock(seat, EventError::Refused)
                        }
                    },
                    Err(error) => BenchCommandError::Bench(error),
                };
                self.same_clock = false;
                result = result.and(Err(refusal));
            }
        }
        result
    }

    fn bench(&mut self) -> Result<&mut Bench<FieldSeat>, BenchCommandError> {
        self.machines
            .bench
            .as_mut()
            .ok_or(BenchCommandError::PoweredOff)
    }

    /// A field that a breakpoint interrupted and that runs again is finished
    /// first, as on a machine of its own.
    fn user_pause(&mut self) {
        self.rejoin.resume = false;
        if self.rewinding {
            self.pause(false);
        }
        if !self.paused && matches!(self.status(), BenchStatus::Interrupted(_)) {
            self.turn(true);
        }
        if !self.paused {
            self.pause(true);
        }
    }

    fn load(&mut self, bytes: &[u8]) -> Result<(), BenchCommandError> {
        self.bench()?;
        let file = BenchFile::decode(bytes).map_err(BenchCommandError::File)?;
        self.settle(None);
        let result = self.bench()?.load(&file);
        // A machine that was put back has moved as well.
        if !matches!(
            result,
            Ok(_) | Err(LoadError::Restore { .. } | LoadError::Cable { .. })
        ) {
            return result.map(drop).map_err(BenchCommandError::Load);
        }
        for seat in self.seats() {
            self.moved(seat);
        }
        self.settle(None);
        if result.is_ok() {
            if self.observe_fields {
                self.notify(BenchNotice::FieldsReset);
            }
            self.changes.clear();
        }
        if self.status() == BenchStatus::Broken {
            self.pause(false);
        }
        self.stepping = None;
        // The holds are those of the file.
        self.sync_holds();
        self.restart_history();
        self.anchor(Some(Discontinuity::Load));
        result.map(drop).map_err(BenchCommandError::Load)
    }

    /// The machine of this seat may stand anywhere now.
    fn moved(&mut self, seat: SeatIndex) {
        let index = usize::from(seat.0);
        if let Some(machine) = self.machines.get(seat) {
            self.controls.loaded(index);
            self.stations[index].port.loaded(machine);
        }
    }

    /// Wait for the save writes of one seat or of all.
    fn settle(&mut self, only: Option<SeatIndex>) {
        let now = self.clock.now();
        for seat in self.seats() {
            if only.is_none_or(|only| only == seat)
                && let Some(machine) = self.machines.get(seat)
            {
                machine.settle(now, &self.stations[usize::from(seat.0)].port.events);
            }
        }
    }

    // --- The handle of one seat ---

    fn message(&mut self, seat: SeatIndex, message: Message) {
        match message {
            Message::Command(tag, command) => {
                let awaited =
                    matches!(command, Command::Load(_)) && self.rejoin.seats.contains(&seat);
                let result = self.seat_command(seat, command);
                if awaited && result.is_err() {
                    // This machine is not where it was. The player decides.
                    self.rejoin.resume = false;
                }
                self.publish();
                self.emit(seat, Event::Command { tag, result });
                if awaited {
                    // The answer comes before what follows from it.
                    self.rejoined(seat);
                    self.publish();
                }
            }
            Message::Inspect(read) => {
                if let Some(machine) = self.machines.get(seat) {
                    let mut inspected =
                        crate::Inspected::of(&mut *machine.session, &machine.content);
                    if self.mame.is_some() {
                        mame::mark_observation(&mut inspected);
                    }
                    let probe = crate::session::debug_probe(machine.session.core()).ok();
                    read(probe.map(|probe| &*probe), inspected);
                }
            }
            Message::Mld(operation) => operation(None),
            Message::Debug(operation) => {
                if self.paused && !self.rewinding && !self.rejoining() {
                    operation(self.probe(seat));
                    self.publish();
                } else {
                    operation(Err(CommandError::MustBePaused));
                }
            }
            Message::ReadEvents(reply) => {
                let packet = self.machines.get(seat).and_then(|machine| {
                    machine
                        .session
                        .presenter_session()
                        .and_then(top_session::DebugSession::read_observation)
                });
                let _ = reply.send(packet);
            }
            Message::HostedMemory(read) => {
                let machine = self.machines.get(seat);
                read(machine.and_then(|m| m.session.hosted_achievement_memory()));
            }
            Message::Device(path, reply) => {
                let _ = reply.send(self.device(seat, path));
            }
            Message::HostedSnapshot(reply) => {
                let machine = self.machines.get(seat);
                let _ = reply.send(machine.and_then(|m| m.session.hosted_snapshot()));
            }
            Message::CommitSave(reply) => {
                let result = if self.rewinding {
                    Err(io::Error::new(
                        io::ErrorKind::WouldBlock,
                        "rewind is active",
                    ))
                } else {
                    self.commit(seat)
                };
                let _ = reply.send(result);
            }
            Message::Hold(reply) => {
                let running = self.runs();
                self.pause(false);
                let result = self.commit(seat);
                if result.is_err() && running {
                    if self.rejoining() {
                        self.rejoin.resume = true;
                    } else {
                        let _ = self.resume();
                    }
                }
                self.publish();
                let _ = reply.send(result.map(|()| running));
            }
            Message::StartGdb { reply, .. } => {
                let _ = reply.send(Err(unsupported()));
            }
            Message::StopGdb(reply) => {
                let _ = reply.send(Ok(()));
            }
            Message::SerializeAchievementProgress(reply) => {
                let _ = reply.send(None);
            }
            // The bench has its own pacing and no achievements. `Shutdown` was
            // taken before.
            Message::Diagnostics(_)
            | Message::WatchProfile(_)
            | Message::AnswerProfile(..)
            | Message::SetVsync(_)
            | Message::Presented(..)
            | Message::DeserializeAchievementProgress(_)
            | Message::Shutdown(_) => {}
        }
    }

    fn commit(&mut self, seat: SeatIndex) -> io::Result<()> {
        let now = self.clock.now();
        let events = &self.stations[usize::from(seat.0)].port.events;
        self.machines
            .get(seat)
            .map_or(Ok(()), |machine| machine.commit(now, events))
    }

    fn device(&mut self, seat: SeatIndex, path: DevicePath) -> Option<crate::DeviceReading> {
        let machine = self.machines.get(seat)?;
        crate::read_device(machine.session.core().ports(), path)
    }

    fn probe(&mut self, seat: SeatIndex) -> Result<&mut dyn Probe, CommandError> {
        let machine = self.machines.get(seat).ok_or_else(unsupported)?;
        crate::session::debug_probe(machine.session.core()).map_err(CommandError::Debug)
    }

    /// Refuse what would change a machine, or run the bench, while some seat
    /// still waits for its state. The load that is waited for is let through,
    /// and so is what only concerns the host. A machine that has its state may
    /// be saved.
    fn check_rejoin(&self, seat: SeatIndex, command: &Command) -> Result<(), CommandError> {
        if !self.rejoining() {
            return Ok(());
        }
        let waits = self.rejoin.seats.contains(&seat);
        match command {
            Command::Load(_) if !waits => {
                Err(CommandError::Load(GuardError::Load(StateError::Refused)))
            }
            Command::Save { .. } if waits => Err(CommandError::State(StateError::Refused)),
            Command::RunField => Err(CommandError::State(StateError::Refused)),
            Command::Resume | Command::Input(_) => Err(CommandError::Input(EventError::Refused)),
            Command::Step(_) | Command::Workspace(_) => {
                Err(CommandError::Debug(DebugError::Refused))
            }
            _ => Ok(()),
        }
    }

    #[expect(clippy::too_many_lines, reason = "one arm per command")]
    fn seat_command(&mut self, seat: SeatIndex, command: Command) -> Result<Reply, CommandError> {
        let index = usize::from(seat.0);
        let debug = CommandError::Debug;
        let rule = |result: Result<RuleId, _>| result.map(Reply::Rule).map_err(debug);
        self.check_rejoin(seat, &command)?;
        if self.mame.is_some()
            && matches!(
                command,
                Command::Save { .. }
                    | Command::Load(_)
                    | Command::SetIntegrityMode(_)
                    | Command::Movie(_)
            )
        {
            return Err(unsupported());
        }
        match command {
            Command::Pause => return self.seat_pause(seat, false),
            Command::UserPause => return self.seat_pause(seat, true),
            Command::NoticePause => {
                let running = self.runs();
                self.seat_pause(seat, true)?;
                return Ok(Reply::NoticePaused(running));
            }
            Command::Resume => self
                .resume()
                .map_err(|_| CommandError::Input(EventError::Refused))?,
            Command::RunField => {
                self.run_field(seat)?;
                self.reference_result()
                    .map_err(|_| CommandError::State(StateError::Refused))?;
            }
            Command::Input(event) => self.seat_input(seat, event)?,
            Command::ReadClocks => {
                let machine = self.machines.get(seat).ok_or_else(unsupported)?;
                return Ok(Reply::Clocks(machine.session.clock_readings()));
            }
            Command::Save { label } => {
                let machine = self.machines.get(seat).ok_or_else(unsupported)?;
                let session = &mut *machine.session;
                let saved = session
                    .save_user(&label)
                    .and_then(|file| crate::session::listable(session, &label, file));
                return saved.map(Reply::State).map_err(CommandError::State);
            }
            Command::Load(bytes) => self.seat_load(seat, bytes)?,
            Command::SetBindings(bindings) => {
                self.controls
                    .update(index, |input| input.set_bindings(bindings));
            }
            Command::SetSeatBindings { seats, bindings } => {
                // This layout timestamps every pad level. MS01 accepts only
                // untimed levels from the ordinary two-pad layout.
                if self.mame.as_ref().is_some_and(|m| m.seat == seat) {
                    return Err(CommandError::Input(EventError::Unsupported));
                }
                self.controls
                    .update(index, |input| input.set_seat_bindings(seats, bindings));
            }
            Command::ConfigureInput(bindings, profiles) => {
                self.controls
                    .update(index, |input| input.configure(bindings, profiles));
            }
            Command::Console(action) => {
                self.controls
                    .update(index, |input| input.console_action(action));
            }
            Command::PanelKeys { path, down } => {
                self.controls
                    .update(index, |input| input.set_panel_keys(path, down));
            }
            Command::SetControl {
                path,
                control,
                value,
            } => {
                self.controls
                    .update(index, |input| input.set_control(path, control, value));
            }
            Command::SetMasterVolume(volume) => self.audio.set_volume(volume),
            Command::SetAudioBufferTarget(target) => self.audio.set_buffer_target(target),
            // The bench has its own fast-forward and rewind.
            Command::SetPlayback(_) => {}
            Command::NativeCapture => {
                let machine = self.machines.get(seat).ok_or_else(unsupported)?;
                let frame = machine.session.native_capture();
                return Ok(Reply::NativeCapture(frame.map(|f| Box::new(f.into()))));
            }
            Command::Workspace(action) => {
                if action.requires_pause() && !self.paused {
                    return Err(CommandError::MustBePaused);
                }
                action.apply(self.probe(seat)?).map_err(debug)?;
            }
            Command::TrackLastWriter(enabled) => self
                .probe(seat)?
                .set_last_writer_tracking(enabled)
                .map_err(debug)?,
            Command::SetKDebugConsole(enabled) => self
                .probe(seat)?
                .set_kdebug_console(enabled)
                .map_err(debug)?,
            Command::ClearKDebugConsole => {
                self.probe(seat)?.clear_kdebug_console().map_err(debug)?;
            }
            Command::BreakAtLabel(label) => {
                return rule(self.probe(seat)?.break_at_label(&label));
            }
            Command::SetRule(new) => return rule(self.probe(seat)?.set_rule(new)),
            Command::ReplaceRule(id, new) => {
                return rule(self.probe(seat)?.replace_rule(id, new));
            }
            Command::ClearRule(id) => {
                self.probe(seat)?.clear_rule(id).map_err(debug)?;
                if self
                    .stepping
                    .is_some_and(|(stepping, step, _)| (stepping, step) == (seat, id))
                {
                    self.stepping = None;
                }
            }
            Command::Step(unit) => {
                if self.machines.held(seat) || self.runnable().is_err() {
                    return Err(debug(DebugError::Refused));
                }
                let id = self.probe(seat)?.step(unit).map_err(debug)?;
                self.stepping = Some((seat, id, unit));
                let _ = self.resume();
                return Ok(Reply::Rule(id));
            }
            _ => return Err(unsupported()),
        }
        Ok(Reply::Done)
    }

    fn seat_pause(&mut self, seat: SeatIndex, user: bool) -> Result<Reply, CommandError> {
        self.rejoin.resume = false;
        if user {
            self.user_pause();
        }
        let machine = self.machines.get(seat).ok_or_else(unsupported)?;
        let cut = match machine.session.core().probe() {
            Some(probe) => probe.pause().map_err(CommandError::Debug)?,
            None => machine.session.cut(),
        };
        if self
            .stepping
            .is_some_and(|(_, _, unit)| unit.navigation_cpu().is_some())
        {
            self.stepping = None;
        }
        if !self.paused {
            self.pause(user);
        }
        Ok(Reply::Paused(cut))
    }

    /// Turns in their order until this machine has run a field or something
    /// stopped. The others keep their distance.
    fn run_field(&mut self, seat: SeatIndex) -> Result<(), CommandError> {
        if !self.paused {
            return Err(CommandError::MustBePaused);
        }
        self.rewinding = false;
        if self.runnable().is_err() || self.machines.held(seat) {
            return Err(CommandError::State(StateError::Refused));
        }
        while let Some(bench) = &self.machines.bench {
            let Some((next, _)) = bench.next_turn() else {
                break;
            };
            let last = bench.component(next).contains(&seat);
            let before = bench.turns();
            self.turn(true);
            // A stop or a fault completes no turn.
            let after = self.machines.bench.as_ref().map(Bench::turns);
            if last || after == Some(before) {
                break;
            }
        }
        self.silence(true);
        Ok(())
    }

    fn seat_input(&mut self, seat: SeatIndex, event: HostEvent) -> Result<(), CommandError> {
        let refused = || CommandError::Input(EventError::Refused);
        if event.at.is_some() && self.mame.as_ref().is_some_and(|m| m.seat == seat) {
            return Err(refused());
        }
        if let HostEventKind::Reset(kind) = event.kind {
            // At the present cut, whatever time the event names: a reset is a
            // change of the bench.
            return self
                .change(Change::Event(BenchEvent::Reset { seat, kind }))
                .map_err(|error| match error {
                    BenchError::Reset(error) => CommandError::Input(error),
                    _ => refused(),
                });
        }
        let shared = match event.kind {
            HostEventKind::Clock { act, .. } if self.same_clock => Some(act),
            _ => None,
        };
        if shared.is_some() {
            self.clocks_free().map_err(|_| refused())?;
        }
        let option = matches!(event.kind, HostEventKind::Option { .. });
        let bench = self.machines.bench.as_mut().ok_or_else(refused)?;
        match bench.admit(seat, event) {
            Ok(Ok(())) => {}
            Ok(Err(Refusal {
                reason: RefusalReason::Event(error),
                ..
            })) => return Err(CommandError::Input(error)),
            Ok(Err(_)) | Err(_) => return Err(refused()),
        }
        if let Some(act) = shared {
            // This machine has made the change, whatever another one says.
            match self.change_clocks(act, Some(seat)) {
                Err(BenchCommandError::Clock(other, _)) => {
                    self.notify(BenchNotice::ClocksApart(other));
                }
                result => result.map_err(|_| refused())?,
            }
        }
        if option && let Some(machine) = self.machines.get(seat) {
            // The option may have changed the view or a device in a port.
            self.stations[usize::from(seat.0)].port.redraw(machine);
            let ports = machine.session.core().ports();
            let devices = [ports.device(0), ports.device(1)];
            self.controls
                .update(usize::from(seat.0), |input| input.observe_devices(devices));
        }
        Ok(())
    }

    fn seat_load(&mut self, seat: SeatIndex, bytes: Vec<u8>) -> Result<(), CommandError> {
        let refused = |error| CommandError::Load(GuardError::Load(error));
        let unpacked = match crate::slot::open(&bytes).map_err(refused)? {
            Cow::Owned(slot) => Some(slot),
            Cow::Borrowed(_) => None,
        };
        let bytes = unpacked.unwrap_or(bytes);
        // The log of the bench owns the session's file, so it is copied out of
        // its envelope once per load. The driver has no such log and borrows it.
        let file = top_session::slot_file(&bytes).map_err(refused)?;
        let inner = (file.len() != bytes.len()).then(|| file.to_vec());
        let bytes = inner.unwrap_or(bytes);
        if self.machines.bench.is_none() || matches!(self.status(), BenchStatus::Interrupted(_)) {
            return Err(refused(StateError::Refused));
        }
        self.settle(Some(seat));
        let image = SeatImage(bytes);
        let result = self.apply(Change::Event(BenchEvent::Import { seat, image }));
        if !matches!(result, Ok(()) | Err(BenchError::Import { .. })) {
            return Err(refused(StateError::Refused));
        }
        self.moved(seat);
        self.settle(Some(seat));
        if self.stepping.is_some_and(|(stepping, ..)| stepping == seat) {
            self.stepping = None;
        }
        if self.status() == BenchStatus::Broken {
            self.pause(false);
        }
        self.anchor(Some(Discontinuity::Load));
        result.map_err(|error| match error {
            BenchError::Import { error, .. } => refused(error),
            _ => refused(StateError::Refused),
        })
    }

    // --- Publication ---

    fn publish(&mut self) {
        let audio = self.audio.status();
        let rewind = self.history.cuts();
        let mut seats = Vec::with_capacity(self.stations.len());
        for seat in self.seats() {
            let held = self.machines.held(seat);
            let at = self.machines.instant(seat).unwrap_or_default();
            let machine = self.machines.get(seat);
            let present = machine.is_some();
            seats.push(SeatState { present, held, at });
            let port = &mut self.stations[usize::from(seat.0)].port;
            port.shown.paused = self.paused;
            port.shown.speed = if held { 0.0 } else { self.speed };
            port.shown.deadline = self.deadline;
            port.shown.slips = self.slips;
            port.shown.fast_forward = self.fast_forward;
            port.shown.audio = audio;
            port.shown.rewinding = self.rewinding;
            port.shown.rewind_fields = rewind.unwrap_or(0);
            port.shown.rewind_spacing = self.history.spacing();
            port.shown.rewind_state = if self.history.stopped_for_time() {
                RewindState::StoppedForTime
            } else {
                RewindState::Off
            };
            port.shown.pacing = if self.fast_forward == Some(FastForwardSpeed::Unlimited) {
                PacingMode::Unpaced
            } else {
                PacingMode::Timer
            };
            if let Some(machine) = machine {
                let seat_index = usize::from(seat.0);
                let levels = machine.session.core().levels().unwrap_or_default();
                port.shown.rumble = self.controls.rumble(seat_index, levels);
                port.shown.key_pickers = self.controls.key_pickers(seat_index);
                port.shown.played_after_start_key =
                    self.controls.played_after_start_key(seat_index);
                port.publish(machine, self.mame.is_some());
            }
        }
        let state = BenchState {
            powered: self.machines.bench.is_some(),
            paused: self.paused,
            rejoining: self.rejoining(),
            status: self.status(),
            turns: self.machines.bench.as_ref().map_or(0, Bench::turns),
            seats,
            fast_forward: self.fast_forward,
            identity: self.identity,
            mame: self.mame.clone(),
            rewind,
            rewind_span: self.history.span(),
            rewinding: self.rewinding,
            speed: self.speed,
            deadline: self.deadline,
            slips: self.slips,
            balance: self.balance,
            same_clock: (self.dated() > 1).then_some(self.same_clock),
            typing_seat: self.controls.typing_seat(),
            audio,
        };
        *self.shared.lock().unwrap_or_else(PoisonError::into_inner) = state;
    }
}

const fn unsupported() -> CommandError {
    CommandError::Debug(DebugError::Unsupported)
}
