// SPDX-License-Identifier: MPL-2.0
//! The Neo Geo Pocket as the desktop runs it (ADR-0019 "Power and confirmed
//! persistence", "One host writer").
//!
//! [`NgpSession`] decides what is durable; this module owns the files. The
//! host opens the save store on the core thread, boots the session from it and
//! runs the session's writer jobs on a worker thread, so the core thread never
//! waits on a disk. The host also owns the two things the machine never sees:
//! the clock that stamps a confirmed image and the end of the game when the
//! guest powers the console off.
//!
//! # Behaviour
//!
//! 1. **Open.** One store directory serves every model and cartridge. A
//!    cartridge that fits no flash profile, a refused store and a machine that
//!    refuses its inputs each end the start with a message; nothing is written.
//! 2. **Pump.** Every pass of the core loop takes the worker's answers and
//!    offers the next job. A transient failure is offered again after a
//!    delay, with the same bytes; a conflict or a refused store detaches the
//!    session's images, and the session tells the player once.
//! 3. **Power.** A confirmed BIOS shutdown ends the game once its terminal
//!    images are durable ([`ConsoleOff::PoweredOff`]). A frontend close that
//!    outlasts the close budget ends it with the fallback images
//!    ([`ConsoleOff::Abrupt`]).
//! 4. **Close.** Quitting presses Power for the guest, runs fields (without
//!    pictures or sound) until the console is off or the budget is spent, and
//!    waits for the worker. It never discards confirmed images.
//! 5. **Movie.** A console of a movie has no store. The driver does not ask for
//!    [`ConsoleOff`] during a playback, so the movie goes on to its last field.
//!    A console that is off ends the game when the player goes on from there.
//!
//! # Known unknowns
//!
//! None of its own. U-1332 (shutdown) and U-1352 (flash geometry) bound what
//! the guest and the store can do.
use crate::launch::ngp as replay;
use crate::ngp_store::{NgpLoadError, NgpStore, NgpWorker};
use crate::session::{RuntimeRewind, RuntimeSession};
use std::{
    io,
    num::NonZeroU64,
    path::Path,
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};
pub use top_core::cartridge::ngp::{GeometryError, HeaderError};
use top_core::{
    cartridge::ngp::{self as flash, Diagnostic, Evidence, Timing},
    ngp::{
        Cartridge, Model,
        persist::{self, Outcome},
    },
};
use top_host_api::{
    AudioSink, CoreSession, Effect, EffectKind, EffectSink, ExecutionPhase, FrameOutputs, Message,
    MessageLevel, MessageTarget, MessageType, PcmBatch, RunControl, SourceId, StateError, Time,
    VideoOut,
    clock::{CivilTime, ClockChoice, ClockReading},
};
use top_session::{
    GuardError, IntegrityClaim, NgpBoot, NgpBootError, NgpEnd, NgpOpenError, NgpSession, VerifyGate,
};
use top_workbench::{Console, ReplayLaw};

/// How a Pocket game ended on its own.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ConsoleOff {
    /// The BIOS shut the console down and its final images are durable.
    PoweredOff,
    /// A close ran out of time before the BIOS shut down. The newest confirmed
    /// images before the deadline stand.
    Abrupt,
}

/// What a Pocket start needs besides the store.
pub struct NgpLaunch {
    pub model: Model,
    /// The validated 64 KiB firmware image, or `None` to boot with the
    /// optional HLE BIOS enhancement.
    pub bios: Option<Box<[u8]>>,
    pub cartridge: Option<Cartridge>,
    pub clock: ClockChoice,
    /// Boot a virgin console profile and keep the cartridge's save.
    pub factory: bool,
}

/// The start of a fixed clock, which is where the BIOS starts a virgin console:
/// Saturday, 2000-01-01.
pub const FIXED_CLOCK: ClockChoice = ClockChoice::Fixed(CivilTime::Y2000);

/// A cartridge image as the Pocket starts it: geometry from the catalogue or
/// the retail defaults, and the hardware-measured flash timing (U-1354).
#[must_use]
pub fn cartridge(image: Vec<u8>) -> Cartridge {
    Cartridge {
        image: image.into(),
        evidence: Evidence::Auto,
        timing: Timing::MEASURED_16M,
    }
}

/// What a cartridge image tells the player before it starts.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct CartridgeFacts {
    /// The header title, trimmed, or empty when it holds no text.
    pub title: String,
    /// The mode byte names a colour game.
    pub color: bool,
    /// The header carries a licensed recognition code.
    pub licensed: bool,
    /// Why saving is off: flash the geometry cannot place is mapped read-only.
    pub read_only: Option<&'static str>,
}

/// Why an image cannot start.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum CartridgeProblem {
    Header(HeaderError),
    Geometry(GeometryError),
}

/// Check a whole image the way the library scan and the launch do (ADR-0019
/// "Content, model and firmware resolution"): the header, then the geometry.
/// `explicit` admits an unlicensed header, for a system the player chose.
///
/// # Errors
/// The first structural defect of the header or the geometry.
pub fn inspect_cartridge(image: &[u8], explicit: bool) -> Result<CartridgeFacts, CartridgeProblem> {
    let resolved = flash::resolve(image, Evidence::Auto, Timing::MEASURED_16M)
        .map_err(CartridgeProblem::Geometry)?;
    let second_chip = resolved.profile.chip(1).is_some();
    let header = flash::classify(image, explicit, second_chip).map_err(CartridgeProblem::Header)?;
    let title = String::from_utf8_lossy(&header.title)
        .trim_matches(|c: char| c == '\0' || c.is_whitespace() || c.is_control())
        .to_owned();
    Ok(CartridgeFacts {
        title,
        color: header.color,
        licensed: header.licensed,
        read_only: resolved.diagnostic.map(|diagnostic| match diagnostic {
            Diagnostic::AmbiguousSecondChip => {
                "The image is larger than one flash chip and TopEmu cannot tell whether a second chip is fitted."
            }
            Diagnostic::UnmappedBytes => "The image has bytes beyond the flash chips it maps.",
        }),
    })
}

/// Seconds a failed write waits before it is offered again.
const RETRY: Duration = Duration::from_secs(2);
/// Writes of one close that may fail before it gives up.
const CLOSE_FAILURES: u32 = 3;
/// How long a close waits for one answer from the worker.
const CLOSE_WAIT: Duration = Duration::from_secs(20);
/// One field of the default raster, in scheduler ticks.
const FIELD: u64 = 204_970;
/// Fields a close may run: the close budget, the Power release and a margin.
const CLOSE_FIELDS: u64 = (persist::FENCE_TICKS + persist::CLOSE_HOLD_TICKS) / FIELD + 8;

/// A Pocket session with its store.
pub struct NgpDesktop {
    session: NgpSession,
    worker: Option<NgpWorker>,
    in_flight: Option<u64>,
    retry_at: Option<Instant>,
    failures: u32,
    notice: Option<Effect>,
    reported: bool,
}

impl NgpDesktop {
    /// Open the store under `dir` and boot the console from it. Run on the
    /// core thread: the worker wakes it.
    ///
    /// # Errors
    /// The store, the cartridge or the machine refused the start.
    pub fn open(dir: &Path, launch: NgpLaunch) -> io::Result<Self> {
        let NgpLaunch {
            model,
            bios,
            cartridge,
            clock,
            factory,
        } = launch;
        let mut store = NgpStore::open(dir).map_err(|error| {
            io::Error::new(
                error.kind(),
                format!(
                    "The Neo Geo Pocket save folder {} could not be opened. {error}",
                    dir.display()
                ),
            )
        })?;
        let loaded = store.load(model, cartridge.as_ref()).map_err(load_error)?;
        let session = NgpSession::boot(NgpBoot {
            model,
            bios,
            cartridge,
            clock,
            loaded: Some(&loaded),
            factory,
            instance: NonZeroU64::MIN,
        })
        .map_err(boot_error)?;
        let worker = NgpWorker::start(store)?;
        Ok(Self::new(session, Some(worker)))
    }

    /// Wrap a booted session. A session with no worker keeps its images in
    /// memory only.
    #[must_use]
    pub fn new(mut session: NgpSession, worker: Option<NgpWorker>) -> Self {
        // The first field is confirmed before the first poll.
        session.set_anchor(Self::now_seconds());
        Self {
            session,
            worker,
            in_flight: None,
            retry_at: None,
            failures: 0,
            notice: None,
            reported: false,
        }
    }

    #[must_use]
    pub const fn session(&self) -> &NgpSession {
        &self.session
    }

    /// Labels from a sidecar. They change what the debugger shows, not the machine.
    pub fn set_symbols(&mut self, symbols: top_session::ngp_symbols::NgpSymbols) {
        self.session.set_symbols(symbols);
    }

    /// Select a run-ahead depth, or `None` for none. A claim admits none.
    pub fn set_run_ahead(&mut self, depth: Option<std::num::NonZeroU8>) {
        self.session.set_run_ahead(depth);
    }

    /// The LCD grid and ghosting stored for this launch. A claim still shows
    /// the raw picture until it ends.
    pub fn set_lcd(&mut self, grid: bool, ghosting: bool) {
        self.session.set_lcd(grid, ghosting);
    }

    /// Wrap the console of a movie (behaviour 5).
    pub(crate) fn of_movie(session: NgpSession) -> Self {
        Self::new(session, None)
    }

    fn now_seconds() -> u64 {
        SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_or(0, |elapsed| elapsed.as_secs())
    }

    /// Apply one answer of the worker.
    fn answer(&mut self, id: u64, outcome: Outcome) {
        if self.in_flight == Some(id) {
            self.in_flight = None;
        }
        if matches!(outcome, Outcome::Failed { .. }) {
            self.failures = self.failures.saturating_add(1);
            self.retry_at = Some(Instant::now() + RETRY);
            if self.failures == 1 {
                self.notice = Some(self.message(
                    "The Neo Geo Pocket save could not be written. TopEmu will keep trying while the game runs.",
                    MessageLevel::Warn,
                ));
            }
        } else {
            self.failures = 0;
            self.retry_at = None;
        }
        if let Some(saves) = self.session.saves_mut() {
            saves.complete(id, outcome);
        }
    }

    /// Offer the writer's next job unless one is out or a retry is waiting.
    fn offer(&mut self, retry_now: bool) {
        if self.in_flight.is_some() {
            return;
        }
        if !retry_now && self.retry_at.is_some_and(|due| Instant::now() < due) {
            return;
        }
        let Some(worker) = &self.worker else { return };
        let Some(saves) = self.session.saves_mut() else {
            return;
        };
        let Some(job) = saves.writer().next_job().cloned() else {
            return;
        };
        let submitted = worker.submit(job.clone()).is_ok();
        if submitted {
            self.in_flight = Some(job.id);
            self.retry_at = None;
        } else if self.notice.is_none() {
            self.notice = Some(self.message(
                "The Neo Geo Pocket save writer stopped. Progress is not being saved.",
                MessageLevel::Warn,
            ));
        }
    }

    fn message(&self, text: &str, level: MessageLevel) -> Effect {
        Effect {
            time: self.session.cut(),
            source: SourceId(0),
            ordinal: 0,
            kind: EffectKind::Message(Message {
                text: text.into(),
                duration_ms: 6_000,
                priority: 1,
                level,
                target: MessageTarget::All,
                kind: MessageType::Notification,
                progress: -1,
            }),
        }
    }

    /// Whether every image the writer accepted is durable or private.
    fn settled(&mut self) -> bool {
        self.session.saves_mut().is_none_or(|saves| {
            let writer = saves.writer();
            writer.detached() || writer.idle()
        })
    }

    /// Run one field with no picture and no sound, as a close does.
    fn run_silent_field(&mut self) -> bool {
        struct Mute;
        impl AudioSink for Mute {
            fn push(&mut self, _: PcmBatch<'_>) {}
        }
        struct Discard;
        impl EffectSink for Discard {
            fn stage(&mut self, _: Effect) {}
        }
        let mut audio = Mute;
        let mut effects = Discard;
        let mut out = FrameOutputs {
            video: VideoOut::None,
            audio: &mut audio,
            effects: &mut effects,
        };
        self.session.run_frame(
            RunControl {
                video: false,
                audio: false,
                audio_never_needed: true,
                phase: ExecutionPhase::Retained,
            },
            &mut out,
        ) == top_host_api::RunOutcome::FrameDone
    }

    /// Wait until the worker holds nothing, or give up.
    fn flush(&mut self) -> io::Result<()> {
        let mut failures = 0;
        loop {
            self.session.set_anchor(Self::now_seconds());
            self.offer(true);
            if self.in_flight.is_none() && self.settled() {
                return Ok(());
            }
            let Some(worker) = &self.worker else {
                return Ok(());
            };
            let (id, outcome) = worker
                .replies
                .recv_timeout(CLOSE_WAIT)
                .map_err(|_| io::Error::other("The Neo Geo Pocket save did not finish."))?;
            if matches!(outcome, Outcome::Failed { .. }) {
                failures += 1;
                if failures >= CLOSE_FAILURES {
                    self.answer(id, outcome);
                    return Err(io::Error::other(
                        "The Neo Geo Pocket save could not be written.",
                    ));
                }
            }
            self.answer(id, outcome);
        }
    }
}

fn load_error(error: NgpLoadError) -> io::Error {
    match error {
        NgpLoadError::Cartridge(_) => io::Error::new(
            io::ErrorKind::InvalidData,
            "This cartridge image does not fit any flash chip TopEmu knows, so it cannot be started with a save.",
        ),
        NgpLoadError::Store(error) => io::Error::other(format!(
            "The Neo Geo Pocket save folder could not be read ({error:?}). It was left untouched."
        )),
    }
}

pub(crate) fn boot_error(error: NgpBootError) -> io::Error {
    let text = match error {
        NgpBootError::Open(NgpOpenError::Model) => {
            "The saved console profile belongs to the other model. Restore the factory profile in the game's settings."
        }
        NgpBootError::Open(NgpOpenError::Flash(_) | NgpOpenError::FlashFormat(_)) => {
            "The saved cartridge data does not belong to this cartridge, so the save was left untouched."
        }
        NgpBootError::Open(_) => {
            "The Neo Geo Pocket save store does not match this start, so it was left untouched."
        }
        NgpBootError::Boot(_) => "The Neo Geo Pocket refused this firmware or cartridge.",
    };
    io::Error::new(io::ErrorKind::InvalidData, text)
}

impl RuntimeSession for NgpDesktop {
    fn clock_readings(&self) -> Vec<ClockReading> {
        vec![self.session.clock_reading()]
    }

    fn diagnostic_epoch(&self) -> Option<u32> {
        Some(self.session.replay_identity().behaviour_epoch)
    }

    fn core(&mut self) -> &mut dyn CoreSession {
        &mut self.session
    }

    fn state_hash(&mut self) -> Result<u64, StateError> {
        self.session.state_hash()
    }

    fn replay_law(&mut self) -> Option<ReplayLaw> {
        Some(replay::replay_law(&self.session))
    }

    fn manifest_consoles(&mut self) -> Option<Vec<Console>> {
        replay::console(&self.session).map(|console| vec![console])
    }

    fn verify_gate(&mut self) -> Option<&mut dyn VerifyGate> {
        Some(&mut self.session)
    }

    fn holds_store(&self) -> bool {
        self.worker.is_some()
    }

    fn achievement_memory(&self) -> Option<&dyn top_host_api::AchievementMemory> {
        Some(&self.session)
    }

    fn cut(&self) -> Time {
        self.session.cut()
    }

    fn ticks_per_second(&self) -> NonZeroU64 {
        NgpSession::ticks_per_second()
    }

    fn slot_ready(&self) -> bool {
        self.session.slot_ready()
    }

    fn rewind_session(&mut self) -> Option<&mut dyn RuntimeRewind> {
        Some(&mut self.session)
    }

    fn restored_picture(&self) -> Option<top_host_api::FrameRef<'_>> {
        self.session.retained_picture()
    }

    fn frame_digests(&mut self) -> Option<top_session::FrameDigests> {
        self.session.digests()
    }

    fn enabled_cheats(&self) -> Option<&top_cheats::Patches> {
        Some(self.session.cheats())
    }

    fn set_cheats(&mut self, patches: top_cheats::Patches) -> top_cheats::Support {
        self.session.set_cheats(patches)
    }

    fn set_profiling(&mut self, hooks: Option<crate::performance::Callbacks>) {
        self.session.set_profiling(hooks);
    }

    fn set_integrity_mode(&mut self, enabled: bool) -> Result<(), top_host_api::DebugError> {
        if enabled {
            self.session.enter_integrity_claim(IntegrityClaim::Hardcore)
        } else {
            self.session.leave_integrity_claim();
            Ok(())
        }
    }

    fn debugger_status(&mut self) -> (bool, bool) {
        (self.session.integrity_mode(), false)
    }

    fn port_one_device(&self) -> Option<u32> {
        top_host_api::PortSet::device(&self.session, 0)
    }

    fn active_lines(&self) -> Option<u32> {
        Some(self.session.av_info().height)
    }

    fn save_user(&mut self, label: &str) -> Result<Vec<u8>, StateError> {
        self.session.save_named_slot(label)
    }

    fn load_user(&mut self, bytes: &[u8]) -> Result<(), GuardError> {
        self.session
            .load_named_slot(bytes)
            .map_err(GuardError::Load)
    }

    fn take_save_notice(&mut self) -> Option<Effect> {
        self.session
            .take_save_notice()
            .or_else(|| self.notice.take())
    }

    fn poll_durable(&mut self) {
        self.session.set_anchor(Self::now_seconds());
        while let Some((id, outcome)) = self
            .worker
            .as_ref()
            .and_then(|worker| worker.replies.try_recv().ok())
        {
            self.answer(id, outcome);
        }
        self.offer(false);
    }

    fn console_off(&mut self) -> Option<ConsoleOff> {
        if self.reported {
            return None;
        }
        let end = self.session.ended()?;
        let done = self.in_flight.is_none()
            && self.session.saves_mut().is_none_or(|saves| {
                let writer = saves.writer();
                writer.detached() || writer.finished()
            });
        if !done {
            return None;
        }
        self.reported = true;
        Some(match end {
            NgpEnd::Shutdown => ConsoleOff::PoweredOff,
            NgpEnd::Abrupt => ConsoleOff::Abrupt,
        })
    }

    fn commit_durable(&mut self) -> io::Result<()> {
        if self.worker.is_none() {
            return Ok(());
        }
        self.flush()
    }

    fn finish_console(&mut self) -> io::Result<()> {
        if self.worker.is_none() {
            return Ok(());
        }
        if self.session.ended().is_none() && self.session.request_close().is_ok() {
            for _ in 0..CLOSE_FIELDS {
                if self.session.ended().is_some() || !self.run_silent_field() {
                    break;
                }
            }
        }
        let flushed = self.flush();
        let closed = self.worker.take().map_or(Ok(()), NgpWorker::close);
        flushed.and(closed)
    }
}

impl RuntimeRewind for NgpSession {
    fn integrity_mode(&self) -> bool {
        self.active_integrity_claim().is_some()
    }
    fn configure_rewind(&mut self, bytes: usize, fields: usize) -> bool {
        NgpSession::configure_rewind(self, bytes, fields)
    }
    fn disable_rewind(&mut self) {
        NgpSession::disable_rewind(self);
    }
    fn rewind_available(&self) -> usize {
        NgpSession::rewind_available(self)
    }
    fn rewind_storage(&self) -> (usize, usize, bool) {
        NgpSession::rewind_storage(self)
    }
    fn capture_rewind(&mut self) -> Result<Option<top_session::RewindCapture>, StateError> {
        NgpSession::capture_rewind(self)
    }
    fn accept_rewind(&mut self, result: top_session::RewindResult) -> bool {
        NgpSession::accept_rewind(self, result)
    }
    fn rewind(&mut self, fields: usize) -> Result<(), StateError> {
        NgpSession::rewind(self, fields)
    }
}
