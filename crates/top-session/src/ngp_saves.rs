// SPDX-License-Identifier: MPL-2.0
//! Confirmed persistence of a Neo Geo Pocket session (ADR-0019 "Power and
//! confirmed persistence", NGCD shared-card precedent in ADR-0016).
//!
//! The session turns a store load into the boot inputs of the machine (the
//! RTC inputs, the retained console profile and the durable flash save), and
//! then feeds [`persist::Writer`] with the images of confirmed cuts only. The
//! host owns the files and the clock: the [`ClockChoice`] of [`open`] and the
//! `utc` of [`NgpSaves::confirm`] are the only times that enter, and the machine
//! never sees them. Running the writer's jobs through the store is the host's job
//! (`top-runtime`).
//!
//! # Behaviour
//!
//! 1. **Confirmed only.** [`NgpSaves::confirm`] is called at a confirmed cut
//!    of the machine, never from a live cursor, run-ahead or a speculative
//!    frame. A discarded prediction is never offered.
//! 2. **Power.** A confirmed BIOS shutdown is the terminal cut. A frontend
//!    close fences publication at its accepted cut and presses Power, with the
//!    release [`persist::CLOSE_HOLD_TICKS`] later.
//! 3. **Restore.** A restore from this session's retained timeline keeps
//!    ordinary confirmation. Any other restore detaches both images for the
//!    rest of the session and notifies once ([`NgpSaves::take_notice`]).
//! 4. **Clock** (ADR-0069). The anchor in the profile is the stamp of K2: a
//!    paused session is made up for at the next start, and a guest that sets
//!    its date begins a new count. A session with a fixed date leaves the clock
//!    and the anchor of the profile as they were. If there was no profile, or it
//!    restores the factory profile, it writes the anchor 0, which says that no
//!    clock was saved.
use alloc::vec::Vec;
use top_core::{
    SubmitError, System, Time,
    cartridge::ngp::{FlashSave, FlashSaveError, Profile, SaveIdentity},
    ngp::{
        Backup, BootError, Cartridge, ConsoleProfile, Input, Inputs, Model, Ngp, NgpExt,
        NgpViewExt, Rtc, Start, calendar, flash_key,
        persist::{
            self, Capture, CartBody, Expected, FormatError, Loaded, Outcome, ProfileBody, Terminal,
            VERSION, Warning, Writer, unseal,
        },
    },
};
use top_host_api::clock::{
    CivilTime, ClockBase, ClockChoice, ClockOrigin, ClockSource, ClockStart, resolve,
};

use crate::NgpSession;

/// The role of the console's clock in the start record (ADR-0070 M1).
pub(crate) const CLOCK_ROLE: &str = "console";

/// What the console takes from the start record of its clock. The record of a
/// movie holds both, and they must agree.
#[must_use]
pub fn clock_inputs(start: &ClockStart) -> Inputs {
    let now = calendar(start.now);
    if start.source == ClockSource::Host {
        Inputs::host(now, start.away(CLOCK_ROLE).unwrap_or(0))
    } else {
        Inputs::fixed(now)
    }
}

/// The clock inputs of a boot, and the start record they come from. `retained`
/// is the profile it starts from, with the anchor of that profile.
pub(crate) fn boot_clock(
    choice: ClockChoice,
    retained: Option<(u64, &mut ConsoleProfile)>,
) -> (Inputs, ClockStart, ClockOrigin) {
    // The anchor 0 says that no clock was saved (behaviour 4).
    let kept = retained
        .as_ref()
        .filter(|(anchor, _)| *anchor != 0)
        .map(|(anchor, _)| (CLOCK_ROLE, Some(*anchor)));
    let Ok((start, notices)) = resolve(choice, kept.as_slice()) else {
        unreachable!("there is one role")
    };
    let origin = ClockOrigin::of(&start, &notices, CLOCK_ROLE);
    let inputs = clock_inputs(&start);
    if let (ClockSource::Host, None, Some((_, profile))) = (start.source, origin.away, retained) {
        profile.rtc = Backup {
            fields: inputs.seed,
            phase: 0,
            ..profile.rtc
        };
    }
    (inputs, start, origin)
}

/// What a session writes of the clock.
#[derive(Clone, Copy, Debug)]
enum SavedClock {
    /// The date is fixed: what the profile had.
    Kept { anchor: u64, rtc: Backup },
    /// The running clock. The base of an entered date is set at the first cut
    /// that is confirmed or restored with the host's time.
    Runs(Option<ClockBase>),
}

impl SavedClock {
    fn new(choice: ClockChoice, stored: Option<&ProfileBody>) -> Self {
        match choice {
            ClockChoice::Fixed(_) => {
                let (anchor, rtc) = stored.map_or_else(
                    || (0, Rtc::new(calendar(CivilTime::Y2000)).backup(0)),
                    |body| (body.anchor, body.rtc),
                );
                Self::Kept { anchor, rtc }
            }
            ClockChoice::Host(host) => Self::Runs(Some(ClockBase::new(host.utc, Time::ngp(0), 0))),
            ClockChoice::Entered(_) => Self::Runs(None),
        }
    }
}

/// Why a loaded store could not become a boot.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum OpenError {
    /// The profile member is damaged.
    Profile(FormatError),
    /// The profile belongs to the other model.
    Model,
    /// The flash member is damaged.
    FlashFormat(FormatError),
    /// The flash member does not belong to this cartridge.
    Flash(FlashSaveError),
    /// A flash member for a session with no cartridge.
    NoCartridge,
    /// The cartridge fits no flash profile.
    Cartridge(BootError),
    /// A member claims a generation newer than the head the manifest named:
    /// the store and its members disagree.
    Generation,
}

/// Everything a boot needs, and the writer that keeps the result durable.
pub struct NgpStart {
    pub start: Start,
    /// `None` starts the cartridge from its pristine base.
    pub flash: Option<FlashSave>,
    pub saves: NgpSaves,
    /// The start record of the clock, for a movie.
    pub clock_start: ClockStart,
    /// How the clock starts, for the player.
    pub clock: ClockOrigin,
    pub warnings: Vec<Warning>,
}

/// The cartridge key of a session, if it has a cartridge. Load the store with
/// it before [`open`].
///
/// # Errors
/// The cartridge fits no flash profile.
pub fn cartridge_key(cartridge: Option<&Cartridge>) -> Result<Option<[u8; 32]>, OpenError> {
    cartridge
        .map(|c| {
            c.save_identity()
                .map(|(_, identity)| flash_key(&identity))
                .map_err(OpenError::Cartridge)
        })
        .transpose()
}

/// Turn a load into the boot inputs and the writer.
///
/// A member whose generation is newer than the head the manifest named is
/// refused: recovery only ever loads older members (ADR-0019 "One host writer").
///
/// # Errors
/// A member that does not decode or does not belong to this model or
/// cartridge. Nothing in the store is touched.
pub fn open(
    model: Model,
    cartridge: Option<&Cartridge>,
    loaded: &Loaded,
    clock: ClockChoice,
) -> Result<NgpStart, OpenError> {
    open_with(model, cartridge, loaded, clock, false)
}

/// As [`open`], but boot a virgin console profile and keep the cartridge's
/// durable save: "Restore factory profile" (ADR-0019 "RTC lifecycle"). The
/// writer still knows what the store holds, so the first confirmed cut
/// publishes a new generation of the virgin profile and leaves the cartridge
/// head, and every other cartridge's save, alone.
///
/// # Errors
/// As [`open`].
pub fn open_factory(
    model: Model,
    cartridge: Option<&Cartridge>,
    loaded: &Loaded,
    clock: ClockChoice,
) -> Result<NgpStart, OpenError> {
    open_with(model, cartridge, loaded, clock, true)
}

fn open_with(
    model: Model,
    cartridge: Option<&Cartridge>,
    loaded: &Loaded,
    clock: ClockChoice,
    factory: bool,
) -> Result<NgpStart, OpenError> {
    let stored = loaded
        .profile
        .as_deref()
        .map(|bytes| {
            let (body, generation) = ProfileBody::open(bytes).map_err(OpenError::Profile)?;
            // A recovered member is older than the head, never newer.
            if generation > loaded.expected.profile {
                return Err(OpenError::Generation);
            }
            let profile = ConsoleProfile::from_body(&body, model).ok_or(OpenError::Model)?;
            Ok::<_, OpenError>((body, profile))
        })
        .transpose()?;
    let mut retained = if factory { None } else { stored.clone() };
    let identity = cartridge
        .map(|c| c.save_identity().map_err(OpenError::Cartridge))
        .transpose()?;
    let flash = match (loaded.cart.as_deref(), &identity) {
        (None, _) => None,
        (Some(_), None) => return Err(OpenError::NoCartridge),
        (Some(bytes), Some((profile, identity))) => Some(decode_flash(
            bytes,
            identity,
            profile,
            loaded.expected.cart,
        )?),
    };
    let (inputs, clock_start, origin) = boot_clock(
        clock,
        retained
            .as_mut()
            .map(|(body, profile)| (body.anchor, profile)),
    );
    // Not `stored`: a factory restore drops the clock with the rest of the profile.
    let saved_clock = SavedClock::new(clock, retained.as_ref().map(|(body, _)| body));
    // What the store holds, as a capture, so identical images are clean. A
    // cartridge with no member yet is durably pristine.
    let durable = stored.as_ref().map(|(body, _)| Capture {
        profile: body.clone(),
        cart: identity.as_ref().map(|(profile, id)| {
            let save = flash
                .clone()
                .unwrap_or_else(|| FlashSave::capture(*id, profile, [None, None], [None, None]));
            CartBody {
                key: flash_key(id),
                body: save.to_body(),
            }
        }),
    });
    Ok(NgpStart {
        start: Start {
            rtc: inputs,
            profile: retained.map(|(_, profile)| profile),
        },
        flash,
        saves: NgpSaves {
            writer: Writer::new(loaded.expected, durable),
            model,
            clock: saved_clock,
        },
        clock_start,
        clock: origin,
        warnings: loaded.warnings.clone(),
    })
}

/// A press of Power at tick `at` that lasts `hold` ticks.
pub(crate) const fn power_press(at: u64, hold: u64) -> [(Time, Input); 2] {
    [
        (Time::ngp(at), Input::Power(true)),
        (Time::ngp(at.saturating_add(hold)), Input::Power(false)),
    ]
}

fn decode_flash(
    bytes: &[u8],
    identity: &SaveIdentity,
    profile: &Profile,
    head: u64,
) -> Result<FlashSave, OpenError> {
    let sealed = unseal(persist::FLASH_MAGIC, bytes).map_err(OpenError::FlashFormat)?;
    if sealed.version != VERSION {
        return Err(OpenError::FlashFormat(FormatError::Version));
    }
    if sealed.generation > head {
        return Err(OpenError::Generation);
    }
    FlashSave::from_body(sealed.body, identity, profile).map_err(OpenError::Flash)
}

/// The durable-image writer of one session.
pub struct NgpSaves {
    writer: Writer,
    model: Model,
    clock: SavedClock,
}

impl NgpSaves {
    /// The writer, to run its jobs through the store.
    pub fn writer(&mut self) -> &mut Writer {
        &mut self.writer
    }

    #[must_use]
    pub const fn expected(&self) -> Expected {
        self.writer.expected()
    }

    #[must_use]
    pub const fn detached(&self) -> bool {
        self.writer.detached()
    }

    /// The newest image the writer holds: queued, in flight or durable.
    #[must_use]
    pub fn newest(&self) -> Option<&Capture> {
        self.writer.newest()
    }

    pub fn take_notice(&mut self) -> Option<persist::Notice> {
        self.writer.take_notice()
    }

    /// Compare the clock of `system` with the host at `utc`, in seconds since
    /// the Unix epoch, or 0 if it is not known yet. [`Self::confirm`] does this;
    /// call it after each restore.
    pub fn follow_clock(&mut self, system: &System<Ngp>, utc: u64) {
        let SavedClock::Runs(base) = &mut self.clock else {
            return;
        };
        if utc == 0 {
            return;
        }
        let (cut, date_writes) = (system.cut(), system.ngp_rtc_view().date_writes);
        if let Some(base) = base {
            base.follow(utc, cut, date_writes);
        } else {
            *base = Some(ClockBase::new(utc, cut, date_writes));
        }
    }

    /// The images of the cut `system` stands at, with the clock to save.
    fn capture(&self, system: &System<Ngp>, utc: u64) -> Capture {
        match self.clock {
            SavedClock::Kept { anchor, rtc } => {
                let mut capture = system.ngp_capture(anchor);
                capture.profile.rtc = rtc;
                capture
            }
            SavedClock::Runs(base) => system.ngp_capture(base.map_or(utc, |base| {
                base.stamp(utc, system.cut(), NgpSession::ticks_per_second())
            })),
        }
    }

    /// The machine reached a confirmed cut. `utc` is the host's time now, in
    /// seconds since the Unix epoch. A confirmed BIOS shutdown makes this the
    /// terminal cut.
    pub fn confirm(&mut self, system: &System<Ngp>, utc: u64) -> Confirmed {
        self.follow_clock(system, utc);
        let cut = system.cut().edge;
        self.writer.observe(cut, system.ngp_shutdown_marker());
        if let Some(shutdown) = system.ngp_shutdown() {
            return Confirmed::Terminal(self.writer.terminal(
                shutdown.halted,
                cut,
                self.capture(system, utc),
            ));
        }
        if self.writer.abrupt(cut) {
            // No confirmed shutdown by the deadline: the fallback stands.
            self.writer.abandon();
            return Confirmed::Abrupt;
        }
        if !self.writer.wants(cut) {
            return Confirmed::Skipped;
        }
        Confirmed::Cut(self.writer.confirm(cut, self.capture(system, utc)))
    }

    /// After a rewind inside one launch, stay attached, drop any stale queued
    /// future image, and queue the restored cut's images immediately if they
    /// differ from the latest in-flight or durable image.
    pub fn confirm_restored(&mut self, system: &System<Ngp>, utc: u64) -> Confirmed {
        self.follow_clock(system, utc);
        let cut = system.cut().edge;
        self.writer.observe(cut, system.ngp_shutdown_marker());
        let capture = self.capture(system, utc);
        Confirmed::Cut(self.writer.confirm_restored(cut, capture))
    }

    /// Close the console from the frontend at the next accepted cut: fence
    /// publication and press Power, with the release a fixed span later. The
    /// guest decides whether to shut down; the close budget bounds the wait.
    ///
    /// # Errors
    /// The Power events could not be queued.
    pub fn request_close(&mut self, system: &mut System<Ngp>) -> Result<(), SubmitError> {
        let at = system.cut().edge;
        system.submit_ngp_all(&power_press(at, persist::CLOSE_HOLD_TICKS))?;
        self.writer.close(at);
        Ok(())
    }

    /// A state was restored. See the module header, behaviour 3.
    pub fn restore(&mut self, lineage: persist::Lineage) {
        self.writer.restore(lineage);
    }

    /// The host's report on a job.
    pub fn complete(&mut self, id: u64, outcome: Outcome) -> bool {
        self.writer.complete(id, outcome)
    }

    #[must_use]
    pub const fn model(&self) -> Model {
        self.model
    }
}

/// What a confirmed cut did.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Confirmed {
    Cut(persist::Confirm),
    Terminal(Terminal),
    /// The close deadline passed without a confirmed shutdown.
    Abrupt,
    /// Nothing could be queued at this cut and no images were built.
    Skipped,
}
