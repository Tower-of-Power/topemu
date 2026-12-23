// SPDX-License-Identifier: MPL-2.0
//! A session as a seat that runs one field per turn.
use std::{io, path::PathBuf, sync::Arc, time::Duration};

use sha2::{Digest, Sha256};
use top_host_api::{
    EventError, FrameOutputs, HostEvent, Ratio, RunOutcome, StateContext, StateError, StateSource,
    StopReason, Time, VideoOut,
};
use top_session::{Directory, EffectJournal, GuardError, SealedField, guarded_load, inspect_slot};
use top_workbench::{
    Seat, SeatFault, SeatIdentity, SeatImage, SeatManifest, SeatSink, TurnBound, TurnOutcome,
};

use super::input::View;
use crate::{
    CommandError, Event, RuntimeSession,
    driver::{self, Opened, RETAIN, SaveRam},
    events::EventSender,
    session::{Inspected, save_file},
    video::Picture,
};

pub(super) struct FieldSeat {
    pub(super) session: Box<dyn RuntimeSession>,
    identity: SeatIdentity,
    manifest: Option<SeatManifest>,
    journal: EffectJournal,
    /// Fields run here, for the journal and the controls. Not machine state.
    field: u64,
    saves: Vec<SaveRam>,
    pce_dir: Option<PathBuf>,
    /// A buffer for the picture of the next field.
    pub(super) codes: Option<Arc<SealedField>>,
    /// A picture that the session keeps to itself, from the last turn.
    pub(super) native: Option<Picture>,
    /// A stop that ended the last turn at a complete field.
    pub(super) stop: Option<StopReason>,
    /// The session can no longer be trusted, or has switched itself off.
    retired: bool,
    closed: bool,
}

fn manifest(session: &mut dyn RuntimeSession, system: &str) -> Option<SeatManifest> {
    let law = session.replay_law()?;
    let consoles = session.manifest_consoles()?;
    Some(SeatManifest {
        system: system.to_owned(),
        law,
        entries: Inspected::of(session).entries,
        consoles,
    })
}

/// The digests of ADR-0042 §2.4.
fn row_identity(row: &SeatManifest) -> SeatIdentity {
    SeatIdentity {
        system: row.system.clone(),
        media: Sha256::digest(row.media_bytes()).into(),
        options: Sha256::digest(row.options_bytes()).into(),
        law: short(&Sha256::digest(row.law_bytes()).into()),
    }
}

/// The law digest of a session that gives no manifest.
fn unrecorded_law(session: &mut dyn RuntimeSession) -> [u8; 16] {
    let epoch = session.diagnostic_epoch();
    let info = session.core().info();
    let mut law = Sha256::new();
    law.update(&info.name);
    law.update([0]);
    match epoch {
        Some(epoch) => law.update(epoch.to_be_bytes()),
        None => law.update(&info.version),
    }
    short(&law.finalize().into())
}

fn short(digest: &[u8; 32]) -> [u8; 16] {
    let mut short = [0; 16];
    short.copy_from_slice(&digest[..16]);
    short
}

impl FieldSeat {
    /// `media` and `options` name the machine only if its session gives no
    /// manifest. The second value holds backup files the game runs without.
    pub(super) fn open(
        opened: Opened,
        system: String,
        media: [u8; 32],
        options: [u8; 32],
    ) -> io::Result<(Self, Vec<io::Error>)> {
        let Opened {
            mut session,
            saves,
            pce_save_dir,
            refused,
        } = opened;
        let manifest = manifest(&mut *session, &system);
        let identity = match &manifest {
            Some(row) => row_identity(row),
            None => SeatIdentity {
                system,
                media,
                options,
                law: unrecorded_law(&mut *session),
            },
        };
        let mut seat = Self {
            session,
            identity,
            manifest,
            journal: EffectJournal::default(),
            field: 0,
            saves,
            pce_dir: pce_save_dir,
            codes: None,
            native: None,
            stop: None,
            retired: false,
            closed: false,
        };
        if seat.session.debugger_status().0 {
            let _ = seat.close(false);
            return Err(io::Error::new(
                io::ErrorKind::Unsupported,
                "integrity mode is not available on a bench",
            ));
        }
        Ok((seat, refused))
    }

    /// What the controls need to know about the machine at its present cut.
    pub(super) fn view(&mut self) -> View {
        let session = &mut *self.session;
        let devices = [session.port_one_device(), session.port_two_device()];
        View {
            field: self.field,
            cut: session.cut(),
            devices,
            keys: driver::keyboard_capacity(session, devices),
            console: session.console_switches(),
            a7800: session.a7800_observed(),
        }
    }

    /// Whether the machine has switched itself off. True once.
    pub(super) fn switched_off(&mut self) -> bool {
        let off = !self.retired && self.session.core_shutdown_requested();
        self.retired |= off;
        off
    }

    /// Offer dirty save memory to the workers. Returns when to try again.
    pub(super) fn poll_saves(
        &mut self,
        now: Duration,
        events: &EventSender,
    ) -> io::Result<Option<Duration>> {
        self.session.poll_durable();
        if let Some(off) = self.session.console_off() {
            events.send(Event::ConsoleOff(off));
        }
        for save in &mut self.saves {
            if let Err(error) = save.poll(now, &mut *self.session, events) {
                // The worker is gone. Nothing more can be written.
                self.saves.clear();
                return Err(error);
            }
        }
        self.publish_notices(events);
        Ok(self.saves.iter().filter_map(SaveRam::deadline).min())
    }

    pub(super) fn save_failures(&self) -> u64 {
        let failures = self.saves.iter().map(|save| save.failures);
        failures.max().unwrap_or_default()
    }

    /// Wait for the writes under way, before or after a jump of the machine.
    pub(super) fn settle(&mut self, now: Duration, events: &EventSender) {
        for save in self.saves.iter_mut().filter(|save| save.pending) {
            let result = save.wait_pending(&mut *self.session);
            save.report(result, now, events);
        }
        self.publish_notices(events);
    }

    pub(super) fn commit(&mut self, events: &EventSender) -> io::Result<()> {
        let result = driver::commit_saves(&mut *self.session, &mut self.saves);
        self.publish_notices(events);
        result
    }

    fn publish_notices(&mut self, events: &EventSender) {
        while let Some(effect) = self.session.take_save_notice() {
            events.send(Event::Effect(effect));
        }
    }

    /// Stop the save workers, once. With `commit`, write what is dirty first.
    pub(super) fn close(&mut self, commit: bool) -> io::Result<()> {
        if std::mem::replace(&mut self.closed, true) {
            return Ok(());
        }
        driver::close_saves(&mut *self.session, &mut self.saves, commit)
    }

    /// Go back by this many captures of the session's own ring.
    pub(super) fn rewind(&mut self, fields: usize) -> Result<(), StateError> {
        let ring = self.session.rewind_session();
        ring.ok_or(StateError::Unsupported)?.rewind(fields)?;
        self.journal.discard();
        self.native = None;
        self.stop = None;
        Ok(())
    }

    fn load(&mut self, image: &[u8]) -> Result<(), CommandError> {
        if let Some(dir) = &self.pce_dir {
            return driver::load_pce_file(&mut *self.session, dir, image);
        }
        let mut result = self.session.load_user(image);
        // Some sessions want the label and picture that `checkpoint` had to
        // leave out. A refused load has changed nothing.
        if matches!(result, Err(GuardError::Load(StateError::Invalid)))
            && inspect_slot(image, &mut Directory::new(128)).is_err()
        {
            let source = StateSource::Bytes(image);
            result = guarded_load(self.session.core(), StateContext::File, source);
        }
        result.map_err(CommandError::Load)
    }
}

impl Drop for FieldSeat {
    fn drop(&mut self) {
        let _ = self.close(false);
    }
}

impl Seat for FieldSeat {
    fn rate(&self) -> Ratio {
        self.session.ticks_per_second_ratio()
    }

    fn cut(&self) -> Time {
        self.session.cut()
    }

    fn identity(&self) -> SeatIdentity {
        self.identity.clone()
    }

    fn manifest(&self) -> Option<&SeatManifest> {
        self.manifest.as_ref()
    }

    fn digest(&mut self) -> Result<u64, StateError> {
        self.session.state_hash()
    }

    /// The bench hands over one event at a time, so a refusal leaves none.
    fn admit(&mut self, events: &[HostEvent]) -> Result<(), EventError> {
        for event in events {
            self.session.core().push_event(event.clone())?;
        }
        Ok(())
    }

    fn turn(&mut self, bound: TurnBound, out: &mut dyn SeatSink) -> TurnOutcome {
        let fail = |why: &str| TurnOutcome::Failed(SeatFault::Reported(why.to_owned()));
        if bound != TurnBound::Field {
            return TurnOutcome::Failed(SeatFault::Contract);
        }
        if self.retired {
            return fail("the machine is switched off");
        }
        if let Some(native) = self.session.presenter_session() {
            native.defer_video(self.codes.take());
        }
        let sinks = out.outputs();
        let mut output = FrameOutputs {
            video: VideoOut::None,
            audio: sinks.audio,
            effects: sinks.effects,
        };
        let outcome = self
            .session
            .run_field(&mut self.journal, self.field, RETAIN, &mut output);
        match output.video {
            VideoOut::None => self.native = driver::own_picture(&mut *self.session),
            VideoOut::Hardware(_) => return fail("the core draws with the GPU"),
            picture => out.video(picture),
        }
        let finished = match &outcome {
            RunOutcome::FrameDone => true,
            RunOutcome::Stopped(reason) => reason.field_finalized,
        };
        if finished {
            self.field = self.field.wrapping_add(1);
            self.session.finish_field();
        }
        match outcome {
            RunOutcome::Stopped(reason) if !finished => TurnOutcome::Stopped(reason),
            RunOutcome::Stopped(reason) => {
                self.stop = Some(reason);
                TurnOutcome::Reached
            }
            RunOutcome::FrameDone => TurnOutcome::Reached,
        }
    }

    fn checkpoint(&mut self) -> Result<SeatImage, StateError> {
        // A user save holds a picture. A machine that has run no field since
        // power-on or since a load has none.
        if self.session.slot_ready() {
            self.session.save_user("")
        } else {
            save_file(self.session.core())
        }
        .map(SeatImage)
    }

    fn restore(&mut self, image: &SeatImage) -> Result<(), StateError> {
        let result = self.load(&image.0).map_err(|error| match error {
            CommandError::State(error)
            | CommandError::Load(GuardError::Load(error) | GuardError::Backup(error)) => error,
            CommandError::Load(GuardError::Restore { load, .. }) => {
                self.retired = true;
                load
            }
            _ => StateError::Invalid,
        });
        self.journal.discard();
        self.native = None;
        self.stop = None;
        result
    }
}

#[cfg(test)]
mod tests {
    use std::num::NonZeroU64;

    use top_host_api::CoreSession;
    use top_test_pattern::{EPOCH, SCHEMA, TestPatternSession};
    use top_workbench::{Console, DigestScheme, Medium, ReplayLaw};

    use super::*;

    struct Pattern {
        core: TestPatternSession,
        /// The digest of its medium, for a session that can record.
        medium: Option<u8>,
    }

    impl RuntimeSession for Pattern {
        fn core(&mut self) -> &mut dyn CoreSession {
            &mut self.core
        }
        fn cut(&self) -> Time {
            Time::md(0)
        }
        fn ticks_per_second(&self) -> NonZeroU64 {
            NonZeroU64::new(48_000).unwrap()
        }
        fn state_hash(&mut self) -> Result<u64, StateError> {
            Ok(self.core.state_hash())
        }
        fn replay_law(&mut self) -> Option<ReplayLaw> {
            Some(ReplayLaw {
                core: "pattern".into(),
                profile: "exact".into(),
                epoch: EPOCH,
                schema: SCHEMA,
                field_cut: 0,
            })
        }
        fn manifest_consoles(&mut self) -> Option<Vec<Console>> {
            let medium = Medium {
                role: "cartridge".into(),
                scheme: DigestScheme::Sha256,
                digest: [self.medium?; 32],
                size: 8,
            };
            let console = Console {
                media: vec![medium],
                ..Console::default()
            };
            Some(vec![console])
        }
    }

    fn seat(medium: Option<u8>) -> FieldSeat {
        let opened = Opened {
            session: Box::new(Pattern {
                core: TestPatternSession::new(),
                medium,
            }),
            saves: Vec::new(),
            pce_save_dir: None,
            refused: Vec::new(),
        };
        FieldSeat::open(opened, "pattern".into(), [1; 32], [2; 32])
            .unwrap()
            .0
    }

    #[test]
    fn the_identity_of_a_seat_with_a_manifest_is_that_of_its_row() {
        let first = seat(Some(7));
        let row = first.manifest().unwrap();
        let identity = first.identity();
        let media: [u8; 32] = Sha256::digest(row.media_bytes()).into();
        let options: [u8; 32] = Sha256::digest(row.options_bytes()).into();
        assert_eq!(identity.system, "pattern");
        assert_eq!(identity.media, media);
        assert_eq!(identity.options, options);
        assert_eq!(identity.law, Sha256::digest(row.law_bytes())[..16]);

        let other = seat(Some(8)).identity();
        assert_ne!(other.media, identity.media);
        assert_eq!(other.options, identity.options);
        assert_eq!(other.law, identity.law);
    }

    #[test]
    fn a_seat_without_a_manifest_keeps_the_digests_of_its_place() {
        let seat = seat(None);
        assert!(seat.manifest().is_none());
        let identity = seat.identity();
        assert_eq!((identity.media, identity.options), ([1; 32], [2; 32]));
        let law = [
            b"Test pattern\0".as_slice(),
            TestPatternSession::new().info().version.as_bytes(),
        ]
        .concat();
        assert_eq!(identity.law, Sha256::digest(law)[..16]);
    }

    #[test]
    fn the_digest_is_the_state_hash_of_the_session() {
        let mut seat = seat(Some(7));
        let start = seat.digest().unwrap();
        assert_eq!(seat.digest(), Ok(start));
        let image = SeatImage(5_u64.to_be_bytes().to_vec());
        seat.restore(&image).unwrap();
        assert_ne!(seat.digest(), Ok(start));
    }
}
