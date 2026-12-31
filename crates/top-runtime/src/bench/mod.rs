// SPDX-License-Identifier: MPL-2.0
//! Several running machines on one thread and one timeline (ADR-0040 §2.11).
//!
//! [`top_workbench`] holds the law: whose turn it is, what is logged and what
//! a file contains. This module gives it real sessions, a clock, a sound
//! device and the host's controls. Neither the clock nor the device can change
//! a result. They decide when a turn runs, never which one.
//!
//! ## Use
//!
//! 1. [`BenchRuntime::start`] opens the thread.
//! 2. Start native machines by the usual `Runtime::spawn…` call with
//!    [`BenchRuntime::place`] in [`RuntimeOptions::bench`](crate::RuntimeOptions).
//!    For an observation-only bench, add one verified reference last with
//!    [`BenchRuntime::place_mame`] (ADR-0079). Seats are numbered in that order.
//! 3. [`BenchRuntime::power_on`] puts them on one timeline, paused. Machines
//!    that go on from states they had elsewhere take
//!    [`BenchRuntime::power_on_rejoining`] instead.
//!
//! The [`Runtime`](crate::Runtime) of a seat stays the handle of that machine:
//! its pictures, events, status, saves and debugger. Drain the events of every
//! seat, or a full queue stops the whole bench.
//!
//! For a headless field-by-field comparison against a trusted libretro core,
//! see `bench::compare::LibretroBench`.
//!
//! ## What a seat leaves to the bench
//!
//! - Pausing or resuming one machine, a breakpoint and a fault act on the whole
//!   bench (§2.9).
//! - A seat's own sound device, clock, playback settings, modem and achievement
//!   hook are not used.
//! - Rewind and fast-forward are the bench's. On a seat they answer
//!   `Unsupported`, and so do cheats, the command that changes the devices in
//!   the ports and the GDB server. A host event may still change an option. A
//!   session in integrity mode is refused.
//! - Pacing uses the timer and the newest picture wins.
use std::{
    io,
    sync::{Arc, Mutex, PoisonError, mpsc},
    thread,
    time::Duration,
};

use top_host_api::{EventError, ResetKind, clock::CivilTime};
pub use top_workbench::{
    BenchError, BenchFile, BenchLog, BenchMovie, BenchStatus, InputRouter, LoadError, PadMap,
    Route, RouteError, SaveError, SeatFault, SeatIndex,
};

use crate::{
    AudioBufferTarget, AudioConfig, AudioDevice, AudioMonitor, AudioStatus, Balance, Clock,
    FastForwardSpeed, MasterVolume, NullAudioDevice, PlaybackConfig, RuntimeSession,
    driver::{self, AuxiliaryPaths, Endpoints, SavePath},
    events::EventCloser,
    input::InputProvider,
    thread_priority,
};

#[cfg(any(unix, windows))]
pub mod compare;
mod gamecom;
mod gb_phone;
mod history;
mod input;
pub mod mame;
mod neogeo;
mod port;
mod psx;
// The stage moves its seats onto workers in the next cut of #2078.
#[cfg_attr(not(test), allow(dead_code))]
mod resident;
mod seat;
mod slots;
mod stage;
mod wswan;

pub use gamecom::{GAMECOM_UART, GamecomLinkSeat, gamecom_link_cable};
pub use gb_phone::{GbPhoneSeat, PHONE_JACK, gb_phone_line};
pub use neogeo::{NEOGEO_LINK, NeoGeoLinkSeat, neogeo_link_cable};
pub use psx::{PSX_SIO1, PsxLinkSeat, psx_link_cable};
pub use slots::BenchSlots;
pub use wswan::{WSWAN_UART, WswanLinkSeat, wswan_link_cable};

use seat::FieldSeat;

/// What the bench itself attaches to.
pub struct BenchOptions {
    /// The controls of every host player. See [`InputRouter`].
    pub input: Option<Box<dyn InputProvider>>,
    pub audio_device: Box<dyn AudioDevice + Send>,
    pub audio: AudioConfig,
    pub balance: Balance,
    /// Keep the log of everything that reaches a machine, for
    /// [`BenchCommand::TakeLog`]. It grows until it is taken.
    pub record: bool,
    /// How far back the whole bench can be rewound. Zero turns it off.
    pub rewind_seconds: u32,
    /// The most memory of the history, shared equally by the seats.
    pub rewind_bytes: usize,
    /// Let machines that stand at the same instant begin their turns together
    /// (ADR-0040 §2.12.1). Off takes one turn at a time. No state, log or
    /// picture depends on it. It is not used while the bench is paused or a
    /// debugger step is under way, so those take exactly one turn.
    pub early_starts: bool,
}

impl Default for BenchOptions {
    fn default() -> Self {
        Self {
            input: None,
            audio_device: Box::new(NullAudioDevice::default()),
            audio: AudioConfig::default(),
            balance: Balance::default(),
            record: false,
            rewind_seconds: PlaybackConfig::default().rewind_seconds,
            rewind_bytes: PlaybackConfig::REWIND_BYTES,
            early_starts: false,
        }
    }
}

/// Seats that take up a state right after power-on. See
/// [`BenchRuntime::power_on_rejoining`].
#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct Rejoin {
    /// Each of them is sent one [`Command::Load`](crate::Command::Load).
    pub seats: Vec<SeatIndex>,
    /// Run once every load has succeeded.
    pub resume: bool,
}

#[derive(Debug)]
pub enum BenchCommand {
    Pause,
    /// Refused after a fault until the seat is reset, loaded or removed.
    Resume,
    /// Take one turn while paused: the next machine in line runs a field.
    Step,
    /// Run one field of this machine while paused. The others wait and then
    /// stand beside it (§2.9.1, H6).
    Advance(SeatIndex),
    /// Let this machine wait. If it is the only one that runs, the others go on
    /// in its place.
    Hold(SeatIndex),
    Release(SeatIndex),
    Route {
        player: u8,
        route: Route,
    },
    Reset {
        seat: SeatIndex,
        kind: ResetKind,
    },
    FastForward(Option<FastForwardSpeed>),
    /// Go back while held, about as fast as the bench ran. See
    /// [`BenchState::rewind`].
    RewindHold(bool),
    /// Undo one turn while paused.
    StepBack,
    /// Start the history over with this length, zero turns it off, and with
    /// this much memory.
    SetRewind {
        seconds: u32,
        bytes: usize,
    },
    SetBalance(Balance),
    /// "Same clock" (ADR-0069 B2). With a date, set every clock on the bench
    /// that can show one to it, and from then on hand each change of a clock to
    /// the clocks of all machines. `None` ends that and changes no clock.
    ///
    /// Refused while a machine is held. A clock that only counts takes no date,
    /// but the later changes. If one machine refuses a change that another has
    /// made, the clocks are no longer the same, so this ends.
    ///
    /// Loading and rewinding bring back what the clocks showed, whatever this
    /// says.
    SetSameClock(Option<CivilTime>),
    /// See [`BenchOptions::early_starts`]. It counts from the next turn on.
    SetEarlyStarts(bool),
    /// Choose which running seat driven by host player 1 receives typing mode,
    /// or `None` for all of them (ADR-0067 §8 B2). Host setting of the session,
    /// never a bench event, and not stored in bench files or logs.
    SetTypingSeat(Option<SeatIndex>),
    SetAudioBufferTarget(AudioBufferTarget),
    /// Encode the whole bench. The reply is [`BenchReply::State`].
    Save,
    /// Load what [`Self::Save`] encoded, all machines or none.
    Load(Vec<u8>),
    /// Subscribe to completed fields in the desktop input roll. This
    /// neither starts a recording nor consumes a log a caller is keeping.
    ObserveFields(bool),
    /// Hand over the log since the last call, load or power-on.
    TakeLog,
}

#[derive(Debug)]
pub enum BenchReply {
    Done,
    State(Vec<u8>),
    Log(BenchLog),
}

#[derive(Debug)]
pub enum BenchCommandError {
    /// This run has included a non-canonical MAME reference (ADR-0079).
    ObservationOnly,
    /// The bench has not been powered on.
    PoweredOff,
    MustBePaused,
    /// The machines still wait for the states they are to take up. Nothing was
    /// done. See [`BenchRuntime::power_on_rejoining`].
    Rejoining,
    /// There is no earlier cut, or a machine on the bench cannot rewind.
    NoHistory,
    /// The last turn of this seat failed.
    Faulted(SeatIndex),
    /// Fewer than two machines have a clock that keeps a date.
    NoClocks,
    /// The clock of this seat refused the date, and the machines do not share
    /// their changes. Those before it have the date.
    Clock(SeatIndex, EventError),
    Bench(BenchError),
    Save(SaveError),
    /// The bytes are no bench file.
    File(top_workbench::FileError),
    Load(LoadError),
}

/// One completed field of one machine, with the input admitted on its turn.
#[derive(Debug)]
pub struct InputField {
    pub seat: SeatIndex,
    pub field: u64,
    pub turn: u64,
    /// Port, buttons, and the active device's mapping.
    pub pads: Vec<(u32, u16, Option<crate::input::Profile>)>,
    pub others: usize,
}

/// Read with [`BenchRuntime::notices`].
#[derive(Debug)]
pub enum BenchNotice {
    Field(InputField),
    /// A load or rewind began another stretch of the timeline.
    FieldsReset,
    Command {
        tag: u64,
        result: Result<BenchReply, BenchCommandError>,
    },
    /// The turn of this seat failed and the bench paused.
    Fault {
        seat: SeatIndex,
        fault: SeatFault,
    },
    /// This machine reached a breakpoint or finished a step, and the bench
    /// paused. The seat's own events say which.
    Stopped(SeatIndex),
    /// Something that had to wait for the end of a turn was refused then.
    Refused(BenchError),
    /// The clock of this seat refused a change that another one has made, so
    /// [`BenchCommand::SetSameClock`] has ended.
    ClocksApart(SeatIndex),
    /// The bench was rewound behind this many records of the log that
    /// [`BenchCommand::TakeLog`] had already handed over. Drop them from the
    /// end of the recording.
    LogShortened(u64),
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SeatState {
    /// The machine is on the bench. A closed one keeps its number.
    pub present: bool,
    pub held: bool,
    /// Where the machine stands on the bench timeline. The seats of a paused
    /// bench are up to a field apart (§2.9).
    pub at: Duration,
}

#[allow(clippy::struct_excessive_bools)] // Independent flags of the published state.
#[derive(Clone, Debug, PartialEq)]
pub struct BenchState {
    pub powered: bool,
    pub paused: bool,
    /// Some seat still waits for its state ([`Rejoin`]). The bench is paused
    /// and refuses what would act on its machines.
    pub rejoining: bool,
    pub status: BenchStatus,
    /// Turns completed since power-on: the coordinate of the timeline.
    pub turns: u64,
    pub seats: Vec<SeatState>,
    pub fast_forward: Option<FastForwardSpeed>,
    /// Names the machines, games and places, for [`BenchSlots`]. `None` before
    /// power-on and throughout an observation-only run.
    pub identity: Option<u64>,
    /// Separate diagnostic evidence. Remains present after detaching the
    /// reference. Such a run never publishes a bench file identity.
    pub mame: Option<Arc<mame::Diagnostics>>,
    /// How many turns can be undone. `None` if rewind is off or a machine on
    /// the bench has none.
    pub rewind: Option<usize>,
    /// The bench time those turns cover. Only published: it is in no bench
    /// file, state or movie.
    pub rewind_span: Option<Duration>,
    pub rewinding: bool,
    /// Bench seconds per host second, over the trailing host second.
    pub speed: f64,
    /// Host time of the next turn, while the timer paces.
    pub deadline: Option<Duration>,
    /// Times the bench fell so far behind that the timer started over.
    pub slips: u64,
    pub balance: Balance,
    /// Whether the machines share changes of their clocks
    /// ([`BenchCommand::SetSameClock`]). `None` if fewer than two of them have
    /// a clock that keeps a date.
    pub same_clock: Option<bool>,
    /// Seat chosen for typing mode, or `None` for every running seat driven by
    /// host player 1 ([`BenchCommand::SetTypingSeat`], ADR-0067 §8 B2).
    pub typing_seat: Option<SeatIndex>,
    pub audio: AudioStatus,
}

impl Default for BenchState {
    fn default() -> Self {
        Self {
            powered: false,
            paused: true,
            rejoining: false,
            status: BenchStatus::Ready,
            turns: 0,
            seats: Vec::new(),
            fast_forward: None,
            identity: None,
            mame: None,
            rewind: None,
            rewind_span: None,
            rewinding: false,
            speed: 0.0,
            deadline: None,
            slips: 0,
            balance: Balance::default(),
            same_clock: None,
            typing_seat: None,
            audio: AudioStatus::default(),
        }
    }
}

/// A machine that was built on the bench thread.
struct NewSeat {
    seat: FieldSeat,
    refused: Vec<io::Error>,
    endpoints: Endpoints,
}

type Starter = Box<dyn FnOnce() -> io::Result<NewSeat> + Send>;
/// How closing the seat went.
type Closed = mpsc::Receiver<io::Result<()>>;

enum BenchMessage {
    Seat(Starter, mpsc::Sender<io::Result<Closed>>),
    Mame(Starter, mpsc::Sender<io::Result<Closed>>),
    PowerOn {
        phases: Vec<u64>,
        router: InputRouter,
        rejoin: Rejoin,
        reply: mpsc::Sender<io::Result<()>>,
    },
    Command(u64, BenchCommand),
    /// The sender is dropped as the bench takes the message.
    Shutdown(mpsc::Sender<()>),
}

/// A free place on a bench, for one session. See the module text.
pub struct Place {
    bench: mpsc::Sender<BenchMessage>,
    thread: thread::Thread,
    system: String,
    media: [u8; 32],
    options: [u8; 32],
}

impl Place {
    /// Build the session on the bench thread and wait until it stands.
    pub(crate) fn install<S: RuntimeSession + 'static>(
        self,
        paths: (Option<SavePath>, AuxiliaryPaths),
        create: impl FnOnce(Option<&[u8]>, [Option<&[u8]>; 2]) -> io::Result<S> + Send + 'static,
        mut endpoints: Endpoints,
    ) -> io::Result<(thread::Thread, Closed)> {
        let Self {
            bench,
            thread,
            system,
            media,
            options,
        } = self;
        let starter: Starter = Box::new(move || {
            let mut opened = driver::open_session(paths, create)?;
            opened.content = std::mem::take(&mut endpoints.content);
            let (seat, refused) = FieldSeat::open(opened, system, media, options)?;
            Ok(NewSeat {
                seat,
                refused,
                endpoints,
            })
        });
        let (reply, ready) = mpsc::channel();
        bench
            .send(BenchMessage::Seat(starter, reply))
            .map_err(|_| gone())?;
        thread.unpark();
        let closed = ready.recv().map_err(|_| gone())??;
        Ok((thread, closed))
    }
}

fn gone() -> io::Error {
    io::Error::new(io::ErrorKind::BrokenPipe, "the bench thread is gone")
}

pub struct BenchRuntime {
    thread: Option<thread::JoinHandle<()>>,
    messages: mpsc::Sender<BenchMessage>,
    notices: mpsc::Receiver<BenchNotice>,
    state: Arc<Mutex<BenchState>>,
    audio: AudioMonitor,
    /// The event queues of the seats.
    closers: Arc<Mutex<Vec<EventCloser>>>,
}

impl BenchRuntime {
    /// Start an empty bench.
    ///
    /// # Errors
    /// Reports invalid audio settings and a thread that does not start.
    pub fn start(clock: impl Clock + Send + 'static, options: BenchOptions) -> io::Result<Self> {
        options.audio.validate()?;
        let (messages, inbox) = mpsc::channel();
        let (outbox, notices) = mpsc::channel();
        let state = Arc::new(Mutex::new(BenchState::default()));
        let shared = Arc::clone(&state);
        let closers = Arc::new(Mutex::new(Vec::new()));
        let queues = Arc::clone(&closers);
        let (starting, ready) = mpsc::channel();
        let thread = thread::Builder::new()
            .name("top-bench".into())
            // Sessions are built by value here, as on the core thread.
            .stack_size(8 * 1024 * 1024)
            .spawn(move || {
                thread_priority::interactive();
                let mut driver = stage::Stage::new(&clock, options, inbox, outbox, shared, queues);
                if starting.send(driver.audio_monitor()).is_ok() {
                    driver.drive();
                }
            })?;
        let audio = ready.recv().map_err(|_| gone())?;
        Ok(Self {
            thread: Some(thread),
            messages,
            notices,
            state,
            audio,
            closers,
        })
    }

    /// The place of the next seat. `system` names the machine, and the digests
    /// name its media and firmware and the options that change its state: they
    /// are the identity that a bench file is checked against. A session that
    /// gives a manifest names itself, and its digests replace these two.
    #[must_use]
    pub fn place(&self, system: String, media: [u8; 32], options: [u8; 32]) -> Option<Place> {
        Some(Place {
            bench: self.messages.clone(),
            thread: self.thread.as_ref()?.thread().clone(),
            system,
            media,
            options,
        })
    }

    /// Put the seats on one timeline, paused. `phases` starts a seat later, in
    /// its own ticks; a missing one is zero.
    ///
    /// # Errors
    /// Refuses a bench without seats, one with a closed seat, a second power-on
    /// and a router that does not fit. A refused bench cannot be used again.
    pub fn power_on(&self, phases: Vec<u64>, router: InputRouter) -> io::Result<()> {
        self.power_on_rejoining(phases, router, Rejoin::default())
    }

    /// Like [`Self::power_on`], for machines that go on from states they had
    /// elsewhere. The caller then sends each seat of `rejoin` its
    /// [`Command::Load`](crate::Command::Load) as the first command of its
    /// handle.
    ///
    /// Until every one of these loads is answered, the bench is
    /// [`rejoining`](BenchState::rejoining). It answers
    /// [`BenchCommandError::Rejoining`] to every command that moves, saves,
    /// loads, resets, holds, releases or routes to a machine. The handles of
    /// the seats refuse to run, input events, debugger edits and any other
    /// load. There is no rewind history yet.
    ///
    /// A pause is taken and cancels [`Rejoin::resume`], and so does a load that
    /// fails. A seat that closes is no longer waited for. The answer to the
    /// last load comes before the bench goes on.
    ///
    /// # Errors
    /// Those of [`Self::power_on`], and a seat that is not on the bench.
    pub fn power_on_rejoining(
        &self,
        phases: Vec<u64>,
        router: InputRouter,
        rejoin: Rejoin,
    ) -> io::Result<()> {
        let (reply, ready) = mpsc::channel();
        self.message(BenchMessage::PowerOn {
            phases,
            router,
            rejoin,
            reply,
        })?;
        ready.recv().map_err(|_| gone())?
    }

    /// Enqueue a command. Its [`BenchNotice::Command`] echoes the tag.
    ///
    /// # Errors
    /// Returns an error if the bench thread has exited.
    pub fn send(&self, tag: u64, command: BenchCommand) -> io::Result<()> {
        self.message(BenchMessage::Command(tag, command))
    }

    fn message(&self, message: BenchMessage) -> io::Result<()> {
        self.messages.send(message).map_err(|_| gone())?;
        if let Some(thread) = &self.thread {
            thread.thread().unpark();
        }
        Ok(())
    }

    /// Drain on every shell pump.
    #[must_use]
    pub const fn notices(&self) -> &mpsc::Receiver<BenchNotice> {
        &self.notices
    }

    #[must_use]
    pub fn state(&self) -> BenchState {
        self.state
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone()
    }

    /// Set device output gain immediately, without waiting for a turn.
    pub fn set_master_volume(&self, volume: MasterVolume) {
        self.audio.set_volume(volume);
    }

    /// Close every seat, write its save memory and end the thread. No seat
    /// sends events after this call. Each seat's `Runtime::shutdown` reports
    /// how its saves went.
    ///
    /// # Errors
    /// Returns an error if the bench thread panicked.
    pub fn shutdown(mut self) -> io::Result<()> {
        self.join(None)
    }

    /// Close like [`Self::shutdown`], but leave a bench that does not take the
    /// request within `limit`.
    ///
    /// # Errors
    /// Returns an error if the bench thread panicked or did not respond.
    pub fn shutdown_within(mut self, limit: Duration) -> io::Result<()> {
        self.join(Some(limit))
    }

    fn join(&mut self, limit: Option<Duration>) -> io::Result<()> {
        let Some(thread) = self.thread.take() else {
            return Ok(());
        };
        let (sender, request) = mpsc::channel();
        let _ = self.messages.send(BenchMessage::Shutdown(sender));
        for queue in &*self.closers.lock().unwrap_or_else(PoisonError::into_inner) {
            queue.close();
        }
        thread.thread().unpark();
        if !crate::taken(&request, limit) {
            return Err(crate::unresponsive());
        }
        thread.join().map_err(|payload| crate::panicked(&*payload))
    }
}

impl Drop for BenchRuntime {
    fn drop(&mut self) {
        let _ = self.join(None);
    }
}

#[cfg(test)]
mod tests;
