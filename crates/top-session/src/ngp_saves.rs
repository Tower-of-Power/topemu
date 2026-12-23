// SPDX-License-Identifier: MPL-2.0
//! Confirmed persistence of a Neo Geo Pocket session (ADR-0019 "Power and
//! confirmed persistence", NGCD shared-card precedent in ADR-0016).
//!
//! The session turns a store load into the boot inputs of the machine (the
//! RTC inputs, the retained console profile and the durable flash save), and
//! then feeds [`persist::Writer`] with the images of confirmed cuts only. The
//! host owns the files and the clock: [`RtcChoice`] and the `anchor` of
//! [`NgpSaves::confirm`] are the only times that enter, and the machine never
//! sees them. Running the writer's jobs through the store is the host's job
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
use alloc::vec::Vec;
use top_core::{
    SubmitError, System, Time,
    cartridge::ngp::{FlashSave, FlashSaveError, Profile, SaveIdentity},
    ngp::{
        BootError, Cartridge, ConsoleProfile, Input, Inputs, Model, Ngp, NgpExt, Start, flash_key,
        persist::{
            self, Capture, CartBody, Expected, FormatError, Loaded, Outcome, ProfileBody, Terminal,
            VERSION, Warning, Writer, unseal,
        },
    },
};

/// How the RTC starts at a cold open (ADR-0019 "RTC lifecycle").
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum RtcChoice {
    /// Sample the host once. `now` is the host time in seconds since the Unix
    /// epoch and `calendar` its local calendar in `$91–97` layout.
    Host { now: u64, calendar: [u8; 7] },
    /// Apply this calendar at every cold boot.
    Fixed([u8; 7]),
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
    rtc: RtcChoice,
) -> Result<NgpStart, OpenError> {
    open_with(model, cartridge, loaded, rtc, false)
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
    rtc: RtcChoice,
) -> Result<NgpStart, OpenError> {
    open_with(model, cartridge, loaded, rtc, true)
}

fn open_with(
    model: Model,
    cartridge: Option<&Cartridge>,
    loaded: &Loaded,
    rtc: RtcChoice,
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
    let retained = if factory { None } else { stored.clone() };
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
    let inputs = match rtc {
        RtcChoice::Fixed(seed) => Inputs::fixed(seed),
        RtcChoice::Host { now, calendar } => Inputs::host(
            calendar,
            retained
                .as_ref()
                .map_or(0, |(body, _)| now.saturating_sub(body.anchor)),
        ),
    };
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
        },
        warnings: loaded.warnings.clone(),
    })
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

    /// The machine reached a confirmed cut. `anchor` is the host time of the
    /// confirmed image, in seconds. A confirmed BIOS shutdown makes this the
    /// terminal cut.
    pub fn confirm(&mut self, system: &System<Ngp>, anchor: u64) -> Confirmed {
        let cut = system.cut().edge;
        self.writer.observe(cut, system.ngp_shutdown_marker());
        if let Some(shutdown) = system.ngp_shutdown() {
            return Confirmed::Terminal(self.writer.terminal(
                shutdown.halted,
                cut,
                system.ngp_capture(anchor),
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
        Confirmed::Cut(self.writer.confirm(cut, system.ngp_capture(anchor)))
    }

    /// Close the console from the frontend at the next accepted cut: fence
    /// publication and press Power, with the release a fixed span later. The
    /// guest decides whether to shut down; the close budget bounds the wait.
    ///
    /// # Errors
    /// The Power events could not be queued.
    pub fn request_close(&mut self, system: &mut System<Ngp>) -> Result<(), SubmitError> {
        let at = system.cut().edge;
        system.submit_ngp(Time::ngp(at), Input::Power(true))?;
        system.submit_ngp(
            Time::ngp(at + persist::CLOSE_HOLD_TICKS),
            Input::Power(false),
        )?;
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
