// SPDX-License-Identifier: MPL-2.0
//! A session as a seat that runs one field per turn.
use std::{io, path::PathBuf, sync::Arc, time::Duration};

use sha2::{Digest, Sha256};
use top_host_api::{
    DevicePath, EventError, FrameOutputs, HostEvent, HostEventKind, KeySet, Ratio, RunOutcome,
    StateError, StopReason, Time, VideoOut, controls::ControlKind, wire::Entry,
};
use top_session::{EffectJournal, GuardError, SealedField};
use top_workbench::{
    Seat, SeatFault, SeatIdentity, SeatImage, SeatManifest, SeatSink, TurnBound, TurnOutcome,
};

use super::{input::View, mame::Reference};
use crate::{
    CommandError, Event, RuntimeSession,
    driver::{self, Opened, RETAIN, SaveRam},
    events::EventSender,
    input::{declared_devices, neutral_device_input, sees_picture},
    movie,
    save_media::{self, SaveMedia},
    session,
    video::Picture,
};

/// Shared host observations go through `RuntimeSession`. Reference turns and
/// event batches go straight to the MS01 Seat, including terminal faults.
pub(super) enum Session {
    Native(Box<dyn RuntimeSession>),
    Mame(Box<Reference>),
}

impl std::ops::Deref for Session {
    type Target = dyn RuntimeSession;

    fn deref(&self) -> &Self::Target {
        match self {
            Self::Native(session) => session.as_ref(),
            Self::Mame(reference) => reference.as_ref(),
        }
    }
}

impl std::ops::DerefMut for Session {
    fn deref_mut(&mut self) -> &mut Self::Target {
        match self {
            Self::Native(session) => session.as_mut(),
            Self::Mame(reference) => reference.as_mut(),
        }
    }
}

pub(super) struct FieldSeat {
    pub(super) session: Session,
    identity: SeatIdentity,
    manifest: Option<SeatManifest>,
    /// The host's rows of the active-entry list.
    pub(super) content: Vec<Entry>,
    journal: EffectJournal,
    /// Fields run here, for the journal and the controls. Not machine state.
    pub(super) field: u64,
    saves: Vec<SaveRam>,
    media: Option<SaveMedia>,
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
    movie::short(&law.finalize().into())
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
            content,
        } = opened;
        let media_files = SaveMedia::take(&mut *session)?;
        let manifest = movie::seat_manifest(&mut *session, &system, &content);
        let identity = match &manifest {
            Some(row) => movie::seat_identity(row),
            None => SeatIdentity {
                system,
                media,
                options,
                law: unrecorded_law(&mut *session),
            },
        };
        let mut seat = Self::new(Session::Native(session), identity);
        seat.manifest = manifest;
        seat.content = content;
        seat.saves = saves;
        seat.media = media_files;
        seat.pce_dir = pce_save_dir;
        if seat.session.debugger_status().0 {
            let _ = seat.close(false);
            return Err(io::Error::new(
                io::ErrorKind::Unsupported,
                "integrity mode is not available on a bench",
            ));
        }
        Ok((seat, refused))
    }

    pub(super) fn reference(reference: Reference) -> Self {
        let identity = reference.session.identity();
        Self::new(Session::Mame(Box::new(reference)), identity)
    }

    fn new(session: Session, identity: SeatIdentity) -> Self {
        Self {
            session,
            identity,
            manifest: None,
            content: Vec::new(),
            journal: EffectJournal::default(),
            field: 0,
            saves: Vec::new(),
            media: None,
            pce_dir: None,
            codes: None,
            native: None,
            stop: None,
            retired: false,
            closed: false,
        }
    }

    /// What the controls need to know about the machine at its present cut.
    pub(super) fn view(&mut self) -> View {
        let session = &mut *self.session;
        let devices = [session.port_one_device(), session.port_two_device()];
        let declared = declared_devices(session.core().ports());
        // The turn that needs the light may run while the session is busy, so
        // the picture is copied. Few machines have a probe.
        let picture = sees_picture(&declared)
            .then(|| session.restored_picture().map(Into::into))
            .flatten();
        View {
            field: self.field,
            cut: session.cut(),
            devices,
            keys: driver::keyboard_capacity(session, devices),
            console: session.console_switches(),
            a2600_gun: session.a2600_gun_window(),
            a7800: session.a7800_observed(),
            a8: session.a8_observed(),
            declared,
            picture,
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
        if let Some(media) = &mut self.media
            && let Err(error) = media.poll(now, &mut *self.session, events)
        {
            self.media = None;
            return Err(error);
        }
        self.publish_notices(events);
        let media = self.media.as_ref().and_then(SaveMedia::deadline);
        let saves = self.saves.iter().filter_map(SaveRam::deadline);
        Ok(saves.chain(media).min())
    }

    pub(super) fn save_failures(&self) -> u64 {
        let failures = self.saves.iter().map(|save| save.failures);
        let media = self.media.as_ref().map(SaveMedia::failures);
        failures.chain(media).max().unwrap_or_default()
    }

    /// Wait for the writes under way, before or after a jump of the machine.
    pub(super) fn settle(&mut self, now: Duration, events: &EventSender) {
        for save in self.saves.iter_mut().filter(|save| save.pending) {
            let result = save.wait_pending(&mut *self.session);
            save.report(result, now, events);
        }
        if let Some(media) = &mut self.media {
            media.settle(now, &mut *self.session, events);
        }
        self.publish_notices(events);
    }

    pub(super) fn commit(&mut self, now: Duration, events: &EventSender) -> io::Result<()> {
        let result = driver::commit_saves(
            &mut *self.session,
            &mut self.saves,
            self.media.as_mut(),
            now,
        );
        self.publish_notices(events);
        result
    }

    fn publish_notices(&mut self, events: &EventSender) {
        while let Some(effect) = self.session.take_save_notice() {
            events.send(Event::Effect(effect));
        }
        save_media::publish_notices(&mut *self.session, events);
    }

    /// Stop the save workers, once. With `commit`, write what is dirty first.
    pub(super) fn close(&mut self, commit: bool) -> io::Result<()> {
        if std::mem::replace(&mut self.closed, true) {
            return Ok(());
        }
        let media = self.media.take();
        driver::close_saves(&mut *self.session, &mut self.saves, media, commit)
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
        session::restore(&mut *self.session, image).map_err(CommandError::Load)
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
        if let Session::Mame(reference) = &mut self.session {
            return reference.session.admit(events);
        }
        for event in events {
            self.session.core().push_event(event.clone())?;
        }
        Ok(())
    }

    fn release_port(&mut self, port: u8) -> Result<(), EventError> {
        let declared = declared_devices(self.session.core().ports());
        let target = u32::from(port);
        let mut control_releases = Vec::new();
        let mut key_paths = Vec::new();
        for device in &declared {
            if device.path.port == target && device.path.port != DevicePath::CONSOLE.port {
                if let Some(controls) = device.controls
                    && !controls
                        .controls
                        .iter()
                        .all(|control| matches!(control.kind, ControlKind::Pointer { .. }))
                {
                    control_releases
                        .push((device.path, neutral_device_input(controls, device.state)));
                }
                if device.keys.is_some() {
                    key_paths.push(device.path);
                }
            }
        }
        // Best-effort across every declared path on this port so a refusal on
        // one path does not leave sibling paths stuck held.
        let mut first_error = None;
        for (path, input) in &control_releases {
            if let Err(error) = self.session.core().push_event(HostEvent {
                at: None,
                kind: HostEventKind::Device {
                    path: *path,
                    input: *input,
                },
            }) && first_error.is_none()
            {
                first_error = Some(error);
            }
        }
        for path in &key_paths {
            if let Err(error) = self.session.core().push_event(HostEvent {
                at: None,
                kind: HostEventKind::Keys {
                    path: *path,
                    down: KeySet::EMPTY,
                },
            }) && first_error.is_none()
            {
                first_error = Some(error);
            }
        }
        if control_releases.is_empty() && key_paths.is_empty() {
            self.session.core().push_event(HostEvent {
                at: None,
                kind: HostEventKind::Pad {
                    port: target,
                    buttons: 0,
                },
            })?;
        } else if control_releases.is_empty() {
            // Mixed port: declared keys alongside a possible legacy pad.
            match self.session.core().push_event(HostEvent {
                at: None,
                kind: HostEventKind::Pad {
                    port: target,
                    buttons: 0,
                },
            }) {
                Ok(()) | Err(EventError::Unsupported) => {}
                Err(error) if first_error.is_none() => first_error = Some(error),
                Err(_) => {}
            }
        }
        first_error.map_or(Ok(()), Err)
    }

    fn release_console(&mut self) -> Result<(), EventError> {
        let declared = declared_devices(self.session.core().ports());
        let mut first_error = None;
        for device in declared {
            if device.path.port == DevicePath::CONSOLE.port
                && device.keys.is_some()
                && let Err(error) = self.session.core().push_event(HostEvent {
                    at: None,
                    kind: HostEventKind::Keys {
                        path: device.path,
                        down: KeySet::EMPTY,
                    },
                })
                && first_error.is_none()
            {
                first_error = Some(error);
            }
        }
        first_error.map_or(Ok(()), Err)
    }

    fn turn(&mut self, bound: TurnBound, out: &mut dyn SeatSink) -> TurnOutcome {
        let fail = |why: &str| TurnOutcome::Failed(SeatFault::Reported(why.to_owned()));
        if bound != TurnBound::Field {
            return TurnOutcome::Failed(SeatFault::Contract);
        }
        if self.retired {
            return fail("the machine is switched off");
        }
        if let Session::Mame(reference) = &mut self.session {
            let outcome = reference.session.turn(bound, out);
            if outcome == TurnOutcome::Reached {
                self.field = reference.session.cut().edge;
            }
            return outcome;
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
            _ if driver::wrong_float_mode(&outcome) => {}
            VideoOut::None => self.native = driver::own_picture(&mut *self.session),
            VideoOut::Hardware(_) => return fail("the core draws with the GPU"),
            picture => out.video(picture),
        }
        let finished = driver::field_finished(&outcome);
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
        if let Session::Mame(reference) = &mut self.session {
            return reference.session.checkpoint();
        }
        session::checkpoint(&mut *self.session).map(SeatImage)
    }

    fn restore(&mut self, image: &SeatImage) -> Result<(), StateError> {
        if let Session::Mame(reference) = &mut self.session {
            return reference.session.restore(image);
        }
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

    use top_host_api::{AudioSink, CoreSession, Effect, EffectSink, PcmBatch};
    use top_test_pattern::{EPOCH, SCHEMA, TestPatternSession};
    use top_workbench::{Console, DigestScheme, Medium, ReplayLaw, SeatOutputs};

    use super::*;

    struct Pattern {
        core: TestPatternSession,
        /// The digest of its medium, for a session that can record.
        medium: Option<u8>,
        /// What the next run reports in place of its own outcome.
        spoiled: Option<StopReason>,
    }

    impl RuntimeSession for Pattern {
        fn run_field<'frame>(
            &'frame mut self,
            journal: &mut EffectJournal,
            index: u64,
            control: top_host_api::RunControl,
            out: &mut FrameOutputs<'_, 'frame>,
        ) -> RunOutcome {
            let spoiled = self.spoiled.take();
            let outcome = journal.run_frame(index, &mut self.core, control, out);
            spoiled.map_or(outcome, RunOutcome::Stopped)
        }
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
        spoiled_seat(medium, None)
    }

    fn spoiled_seat(medium: Option<u8>, spoiled: Option<StopReason>) -> FieldSeat {
        let opened = Opened {
            session: Box::new(Pattern {
                core: TestPatternSession::new(),
                medium,
                spoiled,
            }),
            saves: Vec::new(),
            pce_save_dir: None,
            refused: Vec::new(),
            content: Vec::new(),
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

    /// Counts the pictures that a seat shows.
    #[derive(Default)]
    struct Screen {
        pictures: u32,
        sound: Discard,
        effects: Discard,
    }

    #[derive(Default)]
    struct Discard;

    impl AudioSink for Discard {
        fn push(&mut self, _: PcmBatch<'_>) {}
    }

    impl EffectSink for Discard {
        fn stage(&mut self, _: Effect) {}
    }

    impl SeatSink for Screen {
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

    /// ADR-0068 section 2.3, F3.
    #[test]
    fn a_turn_under_a_wrong_float_mode_shows_nothing_and_does_not_count() {
        for finalized in [false, true] {
            let stop = driver::wrong_float_mode_stop(finalized);
            let mut seat = spoiled_seat(None, Some(stop.clone()));
            let mut screen = Screen::default();
            let turn = seat.turn(TurnBound::Field, &mut screen);
            assert_eq!(turn, TurnOutcome::Stopped(stop));
            assert_eq!((screen.pictures, seat.field), (0, 0));
            assert!(seat.native.is_none());

            let turn = seat.turn(TurnBound::Field, &mut screen);
            assert_eq!(turn, TurnOutcome::Reached);
            assert_eq!((screen.pictures, seat.field), (1, 1));
        }
    }
}
