// SPDX-License-Identifier: MPL-2.0
//! A session as a seat that runs one field per turn.
use std::{io, path::PathBuf, sync::Arc, time::Duration};

use sha2::{Digest, Sha256};
use top_host_api::{
    EventError, FrameOutputs, HostEvent, Ratio, RunOutcome, StateContext, StateError, StateSource,
    StopReason, Time, VideoOut,
};
use top_session::{Directory, EffectJournal, GuardError, SealedField, guarded_load, inspect_slot};
use top_workbench::{Seat, SeatFault, SeatIdentity, SeatImage, SeatSink, TurnBound, TurnOutcome};

use super::input::View;
use crate::{
    CommandError, Event, RuntimeSession,
    driver::{self, Opened, RETAIN, SaveRam},
    events::EventSender,
    session::save_file,
    video::Picture,
};

pub(super) struct FieldSeat {
    pub(super) session: Box<dyn RuntimeSession>,
    identity: SeatIdentity,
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

impl FieldSeat {
    /// The second value holds backup files the game runs without.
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
        let mut law = Sha256::new();
        let epoch = session.diagnostic_epoch();
        let info = session.core().info();
        law.update(&info.name);
        law.update([0]);
        match epoch {
            Some(epoch) => law.update(epoch.to_be_bytes()),
            None => law.update(&info.version),
        }
        let mut digest = [0; 16];
        digest.copy_from_slice(&law.finalize()[..16]);
        let mut seat = Self {
            session,
            identity: SeatIdentity {
                system,
                media,
                options,
                law: digest,
            },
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
