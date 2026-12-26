// SPDX-License-Identifier: MPL-2.0
//! A seat that lives on its own thread (ADR-0040 §2.12.1, R1 and R2).
//!
//! The machine is built on a worker thread and never leaves it. The bench
//! thread holds a [`Resident`], which is a [`Seat`]: every call is a message
//! that the worker answers in the order it was sent. [`Seat::begin`] sends the
//! turn and returns, so the worker runs while the bench thread goes on with
//! the seats ahead. [`Seat::turn`] is the join point: it waits for the answer
//! and only then plays what the turn emitted into the host's sink.
//!
//! The worker decides nothing. It reads no clock, and which request comes
//! next is the bench's choice, made by the law. A slow or a fast worker
//! changes when an answer is there, never what it is.
use std::{cell::Cell, io, mem, sync::mpsc, thread};

use top_host_api::{EventError, HostEvent, Ratio, StateError, StopReason, Time};
use top_workbench::{
    Seat, SeatFault, SeatIdentity, SeatImage, SeatManifest, SeatSink, TurnBound, TurnOutcome,
};

use crate::thread_priority;

/// What a turn emits on the worker, until the bench thread takes it.
pub(super) trait Tape: SeatSink + Default + Send + 'static {
    /// Hand everything recorded to `out`, in the order it was emitted, and
    /// leave the tape empty.
    fn play(&mut self, out: &mut dyn SeatSink);
}

type Job<S> = Box<dyn FnOnce(&mut S) + Send>;

enum Request<S, T> {
    /// Run one field and record what it emits.
    Turn(T),
    Call(Job<S>),
}

/// What the bench thread knows of the machine without asking.
struct Facts {
    rate: Ratio,
    identity: SeatIdentity,
    manifest: Option<SeatManifest>,
    cut: Time,
}

fn gone() -> io::Error {
    io::Error::new(io::ErrorKind::BrokenPipe, "the seat's thread is gone")
}

fn lost() -> TurnOutcome {
    TurnOutcome::Failed(SeatFault::Reported("the seat's thread is gone".to_owned()))
}

/// The worker's loop. It ends when the handle is dropped.
fn serve<S: Seat, T: Tape>(
    seat: &mut S,
    inbox: &mpsc::Receiver<Request<S, T>>,
    answers: &mpsc::Sender<(TurnOutcome, T)>,
) {
    while let Ok(request) = inbox.recv() {
        match request {
            Request::Turn(mut tape) => {
                let outcome = seat.turn(TurnBound::Field, &mut tape);
                if answers.send((outcome, tape)).is_err() {
                    return;
                }
            }
            Request::Call(job) => job(seat),
        }
    }
}

/// The bench thread's handle of a machine on a worker thread.
pub(super) struct Resident<S, T> {
    requests: mpsc::Sender<Request<S, T>>,
    turns: mpsc::Receiver<(TurnOutcome, T)>,
    thread: Option<thread::JoinHandle<()>>,
    rate: Ratio,
    identity: SeatIdentity,
    manifest: Option<SeatManifest>,
    /// The last cut the worker reported, for a worker that is gone.
    cut: Cell<Time>,
    /// A turn was sent and its answer has not been taken.
    begun: bool,
    /// An empty tape, kept from the last turn.
    tape: Option<T>,
}

impl<S: Seat + 'static, T: Tape> Resident<S, T> {
    /// Build the machine on a new thread and wait until it stands. The seat
    /// need not be `Send`: only `build` crosses over.
    ///
    /// # Errors
    /// Returns the refusal of `build` and a thread that does not start.
    pub(super) fn spawn(
        name: String,
        build: impl FnOnce() -> io::Result<S> + Send + 'static,
    ) -> io::Result<Self> {
        let (requests, inbox) = mpsc::channel::<Request<S, T>>();
        let (answers, turns) = mpsc::channel::<(TurnOutcome, T)>();
        let (standing, ready) = mpsc::channel::<io::Result<Facts>>();
        let thread = thread::Builder::new()
            .name(name)
            // Sessions are built by value here, as on the core thread.
            .stack_size(8 * 1024 * 1024)
            .spawn(move || {
                thread_priority::interactive();
                let mut seat = match build() {
                    Ok(seat) => seat,
                    Err(error) => {
                        let _ = standing.send(Err(error));
                        return;
                    }
                };
                let facts = Facts {
                    rate: seat.rate(),
                    identity: seat.identity(),
                    manifest: seat.manifest().cloned(),
                    cut: seat.cut(),
                };
                if standing.send(Ok(facts)).is_ok() {
                    serve(&mut seat, &inbox, &answers);
                }
            })?;
        let facts = ready.recv().map_err(|_| gone())??;
        Ok(Self {
            requests,
            turns,
            thread: Some(thread),
            rate: facts.rate,
            identity: facts.identity,
            manifest: facts.manifest,
            cut: Cell::new(facts.cut),
            begun: false,
            tape: None,
        })
    }

    /// Run `job` on the seat's thread and wait for its answer: `None` if the
    /// thread is gone. Requests are answered in order, so a begun turn ends
    /// first and `job` sees the machine after it. Whoever asks about a seat
    /// that is early (`Bench::is_early`) gets the answer of a cut that the
    /// bench has not published.
    pub(super) fn call<R: Send + 'static>(
        &self,
        job: impl FnOnce(&mut S) -> R + Send + 'static,
    ) -> Option<R> {
        let (answer, ready) = mpsc::channel();
        let request: Job<S> = Box::new(move |seat: &mut S| {
            let _ = answer.send(job(seat));
        });
        self.requests.send(Request::Call(request)).ok()?;
        ready.recv().ok()
    }
}

impl<S, T> Drop for Resident<S, T> {
    fn drop(&mut self) {
        // The worker ends when its inbox closes and drops the machine there.
        let (closed, _) = mpsc::channel();
        drop(mem::replace(&mut self.requests, closed));
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

impl<S: Seat + 'static, T: Tape> Seat for Resident<S, T> {
    fn rate(&self) -> Ratio {
        self.rate
    }

    fn cut(&self) -> Time {
        if let Some(cut) = self.call(|seat: &mut S| seat.cut()) {
            self.cut.set(cut);
        }
        self.cut.get()
    }

    fn identity(&self) -> SeatIdentity {
        self.identity.clone()
    }

    fn manifest(&self) -> Option<&SeatManifest> {
        self.manifest.as_ref()
    }

    fn digest(&mut self) -> Result<u64, StateError> {
        self.call(|seat: &mut S| seat.digest())
            .unwrap_or(Err(StateError::Unsupported))
    }

    fn admit(&mut self, events: &[HostEvent]) -> Result<(), EventError> {
        let events = events.to_vec();
        self.call(move |seat: &mut S| seat.admit(&events))
            .unwrap_or(Err(EventError::Unsupported))
    }

    fn release_port(&mut self, port: u8) -> Result<(), EventError> {
        self.call(move |seat: &mut S| seat.release_port(port))
            .unwrap_or(Err(EventError::Unsupported))
    }

    fn release_console(&mut self) -> Result<(), EventError> {
        self.call(Seat::release_console)
            .unwrap_or(Err(EventError::Unsupported))
    }

    /// The join point. A turn that has not begun is sent first, so with early
    /// starts off this is one turn at a time on another thread.
    fn turn(&mut self, bound: TurnBound, out: &mut dyn SeatSink) -> TurnOutcome {
        if bound != TurnBound::Field {
            // A resident seat takes no cable.
            return TurnOutcome::Failed(SeatFault::Contract);
        }
        self.begin();
        if !mem::take(&mut self.begun) {
            return lost();
        }
        match self.turns.recv() {
            Ok((outcome, mut tape)) => {
                tape.play(out);
                self.tape = Some(tape);
                outcome
            }
            Err(_) => lost(),
        }
    }

    fn begin(&mut self) {
        if !self.begun {
            let tape = self.tape.take().unwrap_or_default();
            self.begun = self.requests.send(Request::Turn(tape)).is_ok();
        }
    }

    fn checkpoint(&mut self) -> Result<SeatImage, StateError> {
        self.call(|seat: &mut S| seat.checkpoint())
            .unwrap_or(Err(StateError::Unsupported))
    }

    fn restore(&mut self, image: &SeatImage) -> Result<(), StateError> {
        let image = image.clone();
        self.call(move |seat: &mut S| seat.restore(&image))
            .unwrap_or(Err(StateError::Invalid))
    }

    fn rearm(&mut self, stop: &StopReason) {
        let stop = stop.clone();
        let _ = self.call(move |seat: &mut S| seat.rearm(&stop));
    }
}

#[cfg(test)]
mod tests {
    use std::{num::NonZeroU64, time::Duration};

    use top_host_api::{AudioSink, Effect, EffectSink, HostEventKind, PcmBatch, VideoOut};
    use top_workbench::{
        Bench, BenchHost, BenchStatus, HostSample, InputRouter, Instant, Route, SeatIndex,
        SeatOutputs,
    };

    use super::*;

    const A: SeatIndex = SeatIndex(0);
    const B: SeatIndex = SeatIndex(1);
    const SEATS: u8 = 3;

    /// `SplitMix64`'s last step: a fixed value per input.
    const fn mix(mut value: u64) -> u64 {
        value = (value ^ value >> 30).wrapping_mul(0xbf58_476d_1ce4_e5b9);
        value = (value ^ value >> 27).wrapping_mul(0x94d0_49bb_1331_11eb);
        value ^ value >> 31
    }

    /// A machine whose state is a digest of its fields and controls. Each
    /// field takes a different time on the host.
    struct Ticker {
        rate: Ratio,
        cut: Time,
        field: u64,
        field_end: u64,
        state: u64,
        pad: u16,
        /// Seeds how long each field takes on the host. `None`: no time.
        cost: Option<u64>,
        /// Stop once, inside the next field.
        pause: bool,
    }

    impl Ticker {
        fn new(rate: u64) -> Self {
            Self {
                rate: Ratio {
                    numerator: rate,
                    denominator: NonZeroU64::MIN,
                },
                cut: Time::md(1_000),
                field: 10,
                field_end: 1_010,
                state: rate,
                pad: 0,
                cost: None,
                pause: false,
            }
        }
    }

    impl Seat for Ticker {
        fn rate(&self) -> Ratio {
            self.rate
        }

        fn cut(&self) -> Time {
            self.cut
        }

        fn identity(&self) -> SeatIdentity {
            SeatIdentity {
                system: "ticker".to_owned(),
                media: [0; 32],
                options: [0; 32],
                law: [0; 16],
            }
        }

        fn digest(&mut self) -> Result<u64, StateError> {
            Ok(mix(self.state ^ self.cut.edge))
        }

        fn admit(&mut self, events: &[HostEvent]) -> Result<(), EventError> {
            for event in events {
                match &event.kind {
                    HostEventKind::Pad { buttons, .. } => self.pad = *buttons,
                    _ => return Err(EventError::Unsupported),
                }
            }
            Ok(())
        }

        fn turn(&mut self, bound: TurnBound, out: &mut dyn SeatSink) -> TurnOutcome {
            assert_eq!(bound, TurnBound::Field);
            if let Some(seed) = self.cost {
                // Host time only: up to two milliseconds, another for each field.
                let micros = mix(seed ^ self.cut.edge) % 2_000;
                thread::sleep(Duration::from_micros(micros));
            }
            if mem::take(&mut self.pause) {
                self.cut.edge += self.field / 2;
                return TurnOutcome::Stopped(StopReason {
                    cut: self.cut,
                    stops: Vec::new(),
                    device_errors: Vec::new(),
                    step_pending: false,
                    field_target: Time::md(self.field_end),
                    field_finalized: false,
                });
            }
            self.cut.edge = self.field_end;
            self.field_end += self.field;
            self.state = mix(self.state ^ self.cut.edge ^ (u64::from(self.pad) << 32));
            out.video(VideoOut::Duplicate);
            TurnOutcome::Reached
        }

        fn checkpoint(&mut self) -> Result<SeatImage, StateError> {
            let mut bytes = self.cut.edge.to_be_bytes().to_vec();
            bytes.extend(self.state.to_be_bytes());
            bytes.extend(self.pad.to_be_bytes());
            Ok(SeatImage(bytes))
        }

        fn restore(&mut self, image: &SeatImage) -> Result<(), StateError> {
            if image.0.len() != 18 {
                return Err(StateError::Invalid);
            }
            let word = |at: usize| u64::from_be_bytes(image.0[at..at + 8].try_into().unwrap());
            self.cut.edge = word(0);
            self.field_end = self.cut.edge + self.field;
            self.state = word(8);
            self.pad = u16::from_be_bytes([image.0[16], image.0[17]]);
            Ok(())
        }
    }

    #[derive(Default)]
    struct Quiet;

    impl AudioSink for Quiet {
        fn push(&mut self, _: PcmBatch<'_>) {}
    }

    impl EffectSink for Quiet {
        fn stage(&mut self, _: Effect) {}
    }

    /// Counts pictures: on a worker as the tape of one turn, on the bench
    /// thread as everything a seat has shown.
    #[derive(Default)]
    struct Reel {
        pictures: u32,
        sound: Quiet,
        effects: Quiet,
    }

    impl SeatSink for Reel {
        fn outputs(&mut self) -> SeatOutputs<'_> {
            SeatOutputs {
                audio: &mut self.sound,
                effects: &mut self.effects,
            }
        }

        fn video(&mut self, _: VideoOut<'_>) {
            self.pictures += 1;
        }

        fn mark(&mut self) {}

        fn take_back(&mut self) {}
    }

    impl Tape for Reel {
        fn play(&mut self, out: &mut dyn SeatSink) {
            for _ in 0..mem::take(&mut self.pictures) {
                out.video(VideoOut::Duplicate);
            }
        }
    }

    /// Controls from a fixed script, and what each seat has shown.
    struct Desk {
        samples: u64,
        shown: Vec<Reel>,
    }

    impl Desk {
        fn new() -> Self {
            Self {
                samples: 0,
                shown: (0..SEATS).map(|_| Reel::default()).collect(),
            }
        }

        fn pictures(&self) -> Vec<u32> {
            self.shown.iter().map(|reel| reel.pictures).collect()
        }
    }

    impl BenchHost for Desk {
        fn sample(&mut self, _: Instant, _: &[SeatIndex]) -> HostSample {
            self.samples += 1;
            let word = mix(self.samples).to_be_bytes();
            HostSample {
                pads: vec![
                    u16::from_be_bytes([word[0], word[1]]),
                    u16::from_be_bytes([word[2], word[3]]),
                ],
                direct: Vec::new(),
            }
        }

        fn sink(&mut self, seat: SeatIndex) -> &mut dyn SeatSink {
            &mut self.shown[usize::from(seat.0)]
        }
    }

    fn router() -> InputRouter {
        InputRouter::new(vec![
            Route::Seat { seat: A, port: 0 },
            Route::Seat { seat: B, port: 0 },
        ])
    }

    /// Two machines that always stand together and one that meets them once
    /// in six of their fields.
    fn machines(seed: Option<u64>, change: impl Fn(&mut [Ticker])) -> Vec<Ticker> {
        let mut seats = vec![Ticker::new(60), Ticker::new(60), Ticker::new(50)];
        if let Some(seed) = seed {
            for (seat, salt) in seats.iter_mut().zip(1_u64..) {
                seat.cost = Some(mix(seed ^ salt));
            }
        }
        change(seats.as_mut_slice());
        seats
    }

    fn on_one_thread(change: impl Fn(&mut [Ticker])) -> Bench<Ticker> {
        let seats = machines(None, change);
        Bench::power_on(seats.into_iter().map(|seat| (seat, 0)).collect(), router()).unwrap()
    }

    /// The same machines, each on its own thread and slow in its own way.
    fn on_workers(seed: u64, change: impl Fn(&mut [Ticker])) -> Bench<Resident<Ticker, Reel>> {
        let seats = machines(Some(seed), change)
            .into_iter()
            .enumerate()
            .map(|(index, seat)| {
                let name = format!("seat-{index}");
                let seat = Resident::<Ticker, Reel>::spawn(name, move || Ok(seat)).unwrap();
                (seat, 0)
            })
            .collect();
        let mut bench = Bench::power_on(seats, router()).unwrap();
        bench.set_early_starts(true);
        bench
    }

    fn state<S: Seat>(bench: &mut Bench<S>, index: SeatIndex) -> (Time, Result<u64, StateError>) {
        let seat = bench.seat_mut(index).unwrap();
        (seat.cut(), seat.digest())
    }

    /// Step both benches together. Every step must give the same report, log,
    /// status, samples and shown pictures, and the same cut and state hash of
    /// every machine that is not early.
    fn in_step(
        serial: &mut Bench<Ticker>,
        workers: &mut Bench<Resident<Ticker, Reel>>,
        desks: &mut (Desk, Desk),
        steps: usize,
    ) {
        for _ in 0..steps {
            let expected = serial.step(&mut desks.0);
            assert_eq!(workers.step(&mut desks.1), expected);
            assert_eq!(workers.log(), serial.log());
            assert_eq!(
                (workers.turns(), workers.status()),
                (serial.turns(), serial.status())
            );
            assert_eq!(desks.1.samples, desks.0.samples);
            // A picture is shown at its seat's place in the order, not when
            // its worker was done.
            assert_eq!(desks.1.pictures(), desks.0.pictures());
            for index in (0..SEATS).map(SeatIndex) {
                if !workers.is_early(index) {
                    assert_eq!(
                        state(workers, index),
                        state(serial, index),
                        "seat {}",
                        index.0
                    );
                }
            }
        }
    }

    #[test]
    fn resident_seats_with_delays_give_the_one_thread_run() {
        for seed in 1..=3 {
            let mut serial = on_one_thread(|_| {});
            let mut workers = on_workers(seed, |_| {});
            let mut desks = (Desk::new(), Desk::new());

            in_step(&mut serial, &mut workers, &mut desks, 240);
            while workers.any_early() {
                in_step(&mut serial, &mut workers, &mut desks, 1);
            }
            // The whole bench, machine images included.
            assert_eq!(workers.save().unwrap(), serial.save().unwrap());
        }
    }

    #[test]
    fn a_resident_turn_waits_for_its_place_behind_a_stop() {
        let mut serial = on_one_thread(|seats| seats[0].pause = true);
        let mut workers = on_workers(7, |seats| seats[0].pause = true);
        let mut desks = (Desk::new(), Desk::new());

        in_step(&mut serial, &mut workers, &mut desks, 1);
        assert_eq!(workers.status(), BenchStatus::Interrupted(A));
        assert!(workers.is_early(B));
        // Its worker runs the field to the end on its own: asking waits for
        // that. Nothing of it has been shown.
        assert_eq!(workers.seat(B).unwrap().cut(), Time::md(1_010));
        assert_eq!(serial.seat(B).unwrap().cut(), Time::md(1_000));
        assert_eq!(desks.1.pictures()[1], 0);

        // The stopped turn finishes, then the early one takes its place.
        in_step(&mut serial, &mut workers, &mut desks, 1);
        assert!(workers.is_early(B));
        assert_eq!(desks.1.pictures(), [1, 0, 0]);
        in_step(&mut serial, &mut workers, &mut desks, 1);
        assert!(!workers.is_early(B));
        assert_eq!(desks.1.pictures()[1], 1);
        in_step(&mut serial, &mut workers, &mut desks, 60);
    }

    #[test]
    fn resident_seats_run_one_at_a_time_without_early_starts() {
        let mut serial = on_one_thread(|_| {});
        let mut workers = on_workers(11, |_| {});
        workers.set_early_starts(false);
        let mut desks = (Desk::new(), Desk::new());
        for _ in 0..60 {
            in_step(&mut serial, &mut workers, &mut desks, 1);
            assert!(!workers.any_early());
        }
    }

    #[test]
    fn a_machine_that_cannot_be_built_is_reported() {
        let refused = Resident::<Ticker, Reel>::spawn("seat".to_owned(), || {
            Err(io::Error::other("no medium"))
        });
        assert!(refused.is_err());
    }
}
