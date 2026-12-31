// SPDX-License-Identifier: MPL-2.0
//! Recording and playing a movie in the driver of a single game (ADR-0042
//! §2.10). A turn is a complete field.
mod roll;

use top_session::{GuardError, slot_file, xxh64};
use top_workbench::{
    ANCHOR_INTERVAL, Anchor, BenchFile, BenchIdentity, BenchMovie, Cue, InputRouter, LAW_REVISION,
    Manifest, Mark, MovieStart, Outcome, PlacedSeat, Player, Position, Record, Recorder, Route,
    SeatClock, SeatImage, SeatManifest, SeatState,
};

use super::{Command, CommandError, Driver, Event, HostEvent, Reply, StateError};
use crate::movie::{
    self, Cheats, Claim, Deck, Door, MovieCommand, MovieEvent, MovieRefusal, Playback, RecordOffer,
    SEAT, Turn, VerifyRefusal, check_digests,
};

/// A cue of the player that the driver carries out before the turn.
enum Step {
    Check,
    Admit(HostEvent),
    End,
}

/// Who hands an event to the machine.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) enum Source {
    Live,
    /// The movie that is playing. Under the claim this is the only one that
    /// the session takes.
    Log,
}

/// Player `n` drives port `n`, as in a game without a bench.
fn routes() -> InputRouter {
    let route = |port| Route::Seat { seat: SEAT, port };
    InputRouter::new(vec![route(0), route(1)])
}

impl Driver<'_> {
    /// Whether a command may reach the machine now. The anchor of this
    /// boundary is written before the command can add a record.
    pub(super) fn enter(&mut self, command: &Command) -> Result<(), MovieRefusal> {
        let door = movie::door(command);
        if matches!(self.movie.deck, Deck::Editing(_))
            && (door != Door::Open
                || matches!(
                    command,
                    Command::Resume
                        | Command::RunField
                        | Command::Step(_)
                        | Command::BreakAtLabel(_)
                        | Command::Save { .. }
                ))
        {
            return Err(MovieRefusal::Active);
        }
        if door == Door::Open {
            return Ok(());
        }
        // The set of cheats is looked at when a movie starts, and the claim
        // of a session is no change of its machine. A Game Boy Advance keeps
        // its list in the machine, and an empty one leaves a new machine as
        // it was.
        let untouched = match command {
            Command::SetCheats(_) | Command::SetIntegrityMode(_) => true,
            Command::SetGbaCheats(program) => program.operations().len() == 0,
            _ => door == Door::Write,
        };
        if !untouched {
            self.movie.fresh = false;
        }
        if self.movie.ended() {
            self.go_live();
        }
        if door == Door::Back && self.movie.hold().is_some() {
            return Err(MovieRefusal::Claim);
        }
        match (&self.movie.deck, door) {
            (Deck::Idle, _) | (_, Door::Back) => Ok(()),
            (Deck::Recording(_), Door::Event) if self.movie.turn_open() => {
                Err(MovieRefusal::InsideField)
            }
            (Deck::Recording(_), Door::Event | Door::Write) => {
                if !self.movie.turn_open() {
                    self.anchor_if_due();
                }
                Ok(())
            }
            (Deck::Recording(_) | Deck::Playing(_) | Deck::Editing(_), _) => {
                Err(MovieRefusal::Active)
            }
        }
    }

    pub(super) fn movie_command(&mut self, command: MovieCommand) -> Result<Reply, CommandError> {
        // Includes Bind, input roll and unchecked playback. Matching media
        // and schedule evidence cannot override a board's live restrictions.
        if self.session.core().local_play_only() {
            return Err(MovieRefusal::CannotRecord.into());
        }
        match command {
            MovieCommand::RecordFromPowerOn { system } => self.record(&system, false)?,
            MovieCommand::RecordFromHere { system } => self.record(&system, true)?,
            MovieCommand::Roll(command) => return self.roll_command(command),
            MovieCommand::Stop if matches!(self.movie.deck, Deck::Editing(_)) => {
                return self.close_roll();
            }
            MovieCommand::Stop => return Ok(self.stop_movie()?),
            MovieCommand::Play { movie, unchecked } => self.play(*movie, unchecked)?,
            MovieCommand::Verify { movie } => self.verify(*movie)?,
            MovieCommand::TakeOver => self.take_over()?,
            MovieCommand::Bind { movie, system } => {
                return Ok(Reply::Movie(Box::new(self.bind(*movie, &system)?)));
            }
        }
        Ok(Reply::Done)
    }

    /// What recording, playing and binding all need of the machine.
    fn movie_ready(&mut self) -> Result<(), MovieRefusal> {
        if self.movie.ended() {
            self.go_live();
        }
        if !self.movie.idle() {
            return Err(MovieRefusal::Active);
        }
        if self.movie.turn_open() {
            return Err(MovieRefusal::InsideField);
        }
        self.movie_obstacle()
            .map_or(Ok(()), |(refusal, _)| Err(refusal))
    }

    /// What keeps this machine from any movie until the user changes it.
    fn movie_obstacle(&self) -> Option<(MovieRefusal, RecordOffer)> {
        let cheats = self.cheats.as_ref().is_some_and(|list| !list.is_empty());
        if self.session.linked_consoles() {
            Some((MovieRefusal::Linked, RecordOffer::Linked))
        } else if self.meganet.is_some() {
            Some((MovieRefusal::OutsideLine, RecordOffer::OutsideLine))
        } else if cheats {
            Some((MovieRefusal::Cheats, RecordOffer::Cheats))
        } else if self.status.debug_modified {
            // The flag stays, so a later write could not be seen.
            Some((MovieRefusal::Modified, RecordOffer::Modified))
        } else {
            None
        }
    }

    pub(super) fn record_offer(&self) -> RecordOffer {
        match self.movie_obstacle() {
            Some((_, RecordOffer::Linked)) => RecordOffer::Linked,
            _ if !self.movie.recordable => {
                let part = self.session.unrecordable_part();
                part.map_or(RecordOffer::Unsupported, RecordOffer::Part)
            }
            obstacle => obstacle.map_or(RecordOffer::Ready, |(_, offer)| offer),
        }
    }

    fn live_row(&mut self, system: &str) -> Result<SeatManifest, MovieRefusal> {
        movie::seat_manifest(&mut *self.session, system, &self.io.content).ok_or_else(|| {
            let part = self.session.unrecordable_part();
            part.map_or(MovieRefusal::CannotRecord, MovieRefusal::Part)
        })
    }

    /// The machine as a bench of one seat.
    fn placed(&self, row: &SeatManifest) -> Result<PlacedSeat, MovieRefusal> {
        let rate = self.session.ticks_per_second_ratio();
        let clock =
            SeatClock::new(rate, self.movie.origin, 0).map_err(|_| MovieRefusal::CannotRecord)?;
        Ok(PlacedSeat {
            seat: movie::seat_identity(row),
            rate: clock.rate(),
            domain: clock.domain() as u8,
            phase: clock.phase(),
        })
    }

    fn live_manifest(&mut self, system: &str) -> Result<Manifest, MovieRefusal> {
        let row = self.live_row(system)?;
        let identity = BenchIdentity {
            law: LAW_REVISION,
            seats: vec![self.placed(&row)?],
            cables: Vec::new(),
        };
        Ok(Manifest::Bound {
            identity,
            seats: vec![row],
        })
    }

    /// The outputs are left out: a presentation option does not bind a replay
    /// and may change the picture.
    fn marks(&mut self) -> Result<Vec<Option<Mark>>, StateError> {
        Ok(vec![Some(Mark {
            edge: self.session.cut().edge,
            state: self.session.state_hash()?,
            output: None,
        })])
    }

    fn record(&mut self, system: &str, here: bool) -> Result<(), MovieRefusal> {
        self.movie_ready()?;
        if !here && !self.movie.fresh {
            return Err(MovieRefusal::NotAtPowerOn);
        }
        if here && self.session.gba_card_waiting() {
            // The state names the card, and only a swipe event tells a player
            // of the movie to bring it.
            return Err(MovieRefusal::CardInReader);
        }
        let manifest = self.live_manifest(system)?;
        let marks = self.marks().map_err(MovieRefusal::Hash)?;
        let start = if here {
            MovieStart::Cut(self.cut_file(&manifest)?)
        } else {
            MovieStart::PowerOn { router: routes() }
        };
        let mut recorder =
            Recorder::new(manifest, start, ANCHOR_INTERVAL).map_err(MovieRefusal::Defect)?;
        recorder.anchor(marks, None).map_err(MovieRefusal::Defect)?;
        self.set_rewinding(false);
        self.movie.power_on = if here {
            None
        } else {
            crate::session::checkpoint(&mut *self.session).ok()
        };
        self.movie.begin(Deck::Recording(Box::new(recorder)));
        // What ran before the movie is out of its reach.
        self.configure_rewind();
        Ok(())
    }

    fn cut_file(&mut self, manifest: &Manifest) -> Result<BenchFile, MovieRefusal> {
        let identity = manifest.identity().ok_or(MovieRefusal::CannotRecord)?;
        self.movie_file(identity.clone(), self.field)
    }

    fn movie_file(
        &mut self,
        identity: BenchIdentity,
        turns: u64,
    ) -> Result<BenchFile, MovieRefusal> {
        let image = crate::session::checkpoint(&mut *self.session).map_err(MovieRefusal::Hash)?;
        let edge = self.session.cut().edge;
        Ok(BenchFile {
            identity,
            turns,
            router: routes(),
            seats: vec![Some(SeatState {
                edge,
                ticks: edge.saturating_sub(self.movie.origin.edge),
                held: None,
                image: SeatImage(image),
            })],
            cables: Vec::new(),
        })
    }

    fn stop_movie(&mut self) -> Result<Reply, MovieRefusal> {
        self.movie.power_on = None;
        if self.movie.playing() {
            self.go_live();
            return Ok(Reply::Done);
        }
        match std::mem::take(&mut self.movie.deck) {
            Deck::Idle | Deck::Playing(_) | Deck::Editing(_) => Err(MovieRefusal::Idle),
            Deck::Recording(recorder) => {
                // Inside a field there is no state of a position to hash.
                let marks = if self.movie.turn_open() {
                    None
                } else {
                    self.marks().ok()
                };
                let movie = recorder.finish(marks).map_err(MovieRefusal::Defect)?;
                Ok(Reply::Movie(Box::new(movie)))
            }
        }
    }

    /// What a playback needs of the machine besides.
    fn play_ready(&mut self) -> Result<(), MovieRefusal> {
        self.movie_ready()?;
        if self.integrity_active() {
            return Err(MovieRefusal::Claim);
        }
        if !self.saves.is_empty()
            || self.media.is_some()
            || self.pce_save_dir.is_some()
            || self.session.holds_store()
        {
            return Err(MovieRefusal::Saves);
        }
        if self.live_gdb.is_some() {
            return Err(MovieRefusal::Debugger);
        }
        Ok(())
    }

    /// Play from power-on under `IntegrityClaim::Verify` (V6). The claim is
    /// entered last, so a refusal leaves the session as it was.
    fn verify(&mut self, movie: BenchMovie) -> Result<(), MovieRefusal> {
        self.play_ready()?;
        movie::preconditions(&movie).map_err(MovieRefusal::Verify)?;
        self.compare_movie(&movie, false)?;
        if let Manifest::Bound { seats, .. } = &movie.manifest {
            // A content patch does not bind, so the movie may not name it.
            for row in seats {
                let live = self.live_row(&row.system)?;
                let execution = self.session.core().execution();
                movie::live_seat(execution.as_ref(), &live.entries)
                    .map_err(MovieRefusal::Verify)?;
            }
        }
        if !self.movie.fresh {
            return Err(MovieRefusal::NotAtPowerOn);
        }
        let player = Player::new(movie).map_err(MovieRefusal::Defect)?;
        let gate = self.session.verify_gate();
        let gate = gate.ok_or(MovieRefusal::Verify(VerifyRefusal::NoGate))?;
        let hold = gate
            .enter_verify()
            .map_err(|error| MovieRefusal::Verify(VerifyRefusal::Session(error)))?;
        self.set_rewinding(false);
        self.movie.begin(Deck::Playing(Box::new(Playback {
            player,
            unchecked: false,
            ended: false,
            diverged: None,
            claim: Claim::Held(hold),
            saved: Vec::new(),
        })));
        self.debug_status();
        self.configure_rewind();
        Ok(())
    }

    /// End the claim of the playback, if it is under one.
    fn leave_claim(&mut self) {
        let Deck::Playing(playback) = &mut self.movie.deck else {
            return;
        };
        let Some(hold) = playback.claim.release() else {
            return;
        };
        if let Some(gate) = self.session.verify_gate() {
            gate.leave_verify(hold);
        }
        self.debug_status();
        self.configure_rewind();
    }

    fn play(&mut self, movie: BenchMovie, unchecked: bool) -> Result<(), CommandError> {
        self.play_ready()?;
        let unchecked = self.compare_movie(&movie, unchecked)?;
        let start = match &movie.start {
            MovieStart::PowerOn { .. } if self.movie.fresh => None,
            MovieStart::PowerOn { .. } => return Err(MovieRefusal::NotAtPowerOn.into()),
            // Viewing a different law never authorises loading its checkpoint.
            MovieStart::Cut(_) if unchecked => return Err(MovieRefusal::Unchecked.into()),
            MovieStart::Cut(file) => match &file.seats[..] {
                [Some(seat)] => Some(seat.image.0.clone()),
                _ => return Err(MovieRefusal::Bench.into()),
            },
            MovieStart::Reference { .. } => return Err(MovieRefusal::StartElsewhere.into()),
        };
        let mut player = Player::new(movie).map_err(MovieRefusal::Defect)?;
        if unchecked {
            player.stop_comparing();
        }
        self.set_rewinding(false);
        self.movie.power_on = if start.is_none() && !unchecked {
            crate::session::checkpoint(&mut *self.session).ok()
        } else {
            None
        };
        if let Some(image) = start {
            self.movie.fresh = false;
            self.settle_save();
            crate::session::restore(&mut *self.session, &image).map_err(CommandError::Load)?;
            // A Game Boy Advance holds its list of cheats in the state, and the
            // one in the start is the movie's. The host's own is empty here,
            // and sending it again would remove the other.
            let own = self.cheats.take_if(|list| matches!(list, Cheats::Gba(_)));
            self.after_load();
            if own.is_some() {
                self.cheats = own;
            }
        }
        self.movie.begin(Deck::Playing(Box::new(Playback {
            player,
            unchecked,
            ended: false,
            diverged: None,
            claim: Claim::None,
            saved: Vec::new(),
        })));
        self.configure_rewind();
        Ok(())
    }

    /// Load a state file. During a movie it must be one that was saved on its
    /// timeline, while it was recorded or during this playback, and the movie
    /// goes on from there.
    pub(super) fn load_state(&mut self, bytes: &[u8]) -> Result<(), CommandError> {
        let refused = |error| CommandError::Load(GuardError::Load(error));
        let slot = crate::slot::open(bytes).map_err(refused)?;
        let bytes = slot_file(&slot).map_err(refused)?;
        let thumb = top_session::inspect_slot(&slot, &mut top_session::Directory::new(128))
            .ok()
            .map(|info| info.thumbnail_rgb.to_vec());
        let Some(movie) = self.movie.movie() else {
            self.load_file(bytes)?;
            self.loaded_thumb = thumb;
            self.after_load();
            return Ok(());
        };
        if matches!(&self.movie.deck, Deck::Playing(playback) if playback.unchecked) {
            return Err(MovieRefusal::Unchecked.into());
        }
        // Known before the machine is touched.
        let file = Some(xxh64(0, bytes));
        let saved = match &self.movie.deck {
            Deck::Playing(playback) => &playback.saved[..],
            _ => &[],
        };
        let anchors = movie.anchors.iter().chain(saved);
        let anchor = anchors.rev().find(|anchor| anchor.saved == file);
        let Some(anchor) = anchor.cloned() else {
            return Err(MovieRefusal::OffTimeline.into());
        };
        if self.movie.turn_open() {
            return Err(MovieRefusal::InsideField.into());
        }
        let before = crate::session::checkpoint(&mut *self.session).map_err(MovieRefusal::Hash)?;
        self.load_file(bytes)?;
        self.after_load();
        let same = self.marks().is_ok_and(|live| {
            let place = |mark: &Mark| (mark.edge, mark.state);
            let expected = anchor.seats.iter().map(|mark| mark.as_ref().map(place));
            expected.eq(live.iter().map(|mark| mark.as_ref().map(place)))
        });
        if !same || !self.movie.move_to(anchor.at) {
            crate::session::restore(&mut *self.session, &before).map_err(CommandError::Load)?;
            self.loaded_thumb = None;
            self.after_load();
            self.configure_rewind();
            return Err(MovieRefusal::OffTimeline.into());
        }
        self.follow_movie_cheats();
        // The history before the load is of another stretch of the timeline.
        self.configure_rewind();
        self.loaded_thumb = thumb;
        Ok(())
    }

    /// After going back: the cheats are those of the place in the log. Except
    /// on the Game Boy Advance, the state does not hold them. An equal set is
    /// not sent again, because that clears the rewind history of some sessions.
    pub(super) fn follow_movie_cheats(&mut self) {
        let Some(cheats) = self.movie.cheats() else {
            return;
        };
        self.apply_movie_cheats(cheats);
    }

    fn apply_movie_cheats(&mut self, cheats: Cheats) {
        if self.cheats.is_none() && cheats.is_empty() {
            return;
        }
        let live = self.cheats.take().unwrap_or_default();
        self.cheats = Some(match (live, cheats) {
            (live, cheats) if live == cheats => live,
            // The restored state has the list already.
            (Cheats::Gba(_), Cheats::Patches(_)) => self.follow_gba_cheats(Box::default()),
            (_, Cheats::Gba(program)) => self.follow_gba_cheats(program),
            (Cheats::Patches(_), Cheats::Patches(patches)) => {
                self.session.set_cheats(patches.clone());
                Cheats::Patches(patches)
            }
        });
    }

    fn follow_gba_cheats(&mut self, program: Box<top_cheats::gba::Program>) -> Cheats {
        self.session.follow_gba_cheats(&program);
        Cheats::Gba(program)
    }

    fn load_file(&mut self, bytes: &[u8]) -> Result<(), CommandError> {
        if self.pce_save_dir.is_some() {
            self.load_pce_file(bytes)
        } else {
            self.session.load_user(bytes).map_err(CommandError::Load)
        }
    }

    /// Save a state. A movie remembers the session's file, so that it can go
    /// back to it. A recording keeps that place, a playback forgets it at its
    /// end. The label and picture around the file are not part of that.
    pub(super) fn save_state(&mut self, label: &str) -> Result<Reply, CommandError> {
        let marks = if !self.movie.idle() && !self.movie.turn_open() {
            self.marks().ok()
        } else {
            None
        };
        let bytes = self.session.save_user(label).map_err(CommandError::State)?;
        if let Some(seats) = marks {
            let saved = Some(xxh64(0, &bytes));
            match &mut self.movie.deck {
                Deck::Recording(recorder) => {
                    if let Err(error) = recorder.anchor(seats, saved) {
                        crate::diagnostic_log(&format!("movie anchor: {error:?}"));
                    }
                }
                Deck::Playing(playback) => {
                    let at = playback.player.position();
                    playback.saved.push(Anchor { at, saved, seats });
                }
                Deck::Idle | Deck::Editing(_) => {}
            }
        }
        crate::session::listable_with_thumb(
            &mut *self.session,
            label,
            bytes,
            self.loaded_thumb.as_deref(),
        )
        .map(Reply::State)
        .map_err(CommandError::State)
    }

    /// Whether the machine is the movie's (V1). True if it is, but for the law,
    /// and the user accepts that.
    fn compare_movie(&mut self, movie: &BenchMovie, unchecked: bool) -> Result<bool, MovieRefusal> {
        let (identity, row) = match &movie.manifest {
            Manifest::Unbound => return Err(MovieRefusal::Binding),
            Manifest::Bound { identity, seats } if seats.len() == 1 => (identity, &seats[0]),
            Manifest::Bound { .. } | Manifest::Unknown(_) => return Err(MovieRefusal::Bench),
        };
        let single = |record: &Record| match record {
            Record::Input { seat, .. } | Record::Taint { seat, .. } => *seat == SEAT,
            Record::Bench { .. } => false,
        };
        let [placed] = &identity.seats[..] else {
            return Err(MovieRefusal::Bench);
        };
        if !identity.cables.is_empty() || !movie.log.records().iter().all(single) {
            return Err(MovieRefusal::Bench);
        }
        check_digests(&movie.manifest).map_err(MovieRefusal::Manifest)?;
        let mut live = self.live_row(&row.system)?;
        let own = self.placed(&live)?;
        let clock = |seat: &PlacedSeat| (seat.rate, seat.domain, seat.phase);
        if identity.law != LAW_REVISION || clock(placed) != clock(&own) {
            return Err(MovieRefusal::Clock);
        }
        let other_law = match movie::compare(row, &live) {
            Ok(()) => return Ok(false),
            Err(mismatch) => mismatch,
        };
        if !unchecked || !other_law.is_law() {
            return Err(MovieRefusal::Mismatch(other_law));
        }
        // Nothing but the law may differ.
        live.law = row.law.clone();
        movie::compare(row, &live).map_err(MovieRefusal::Mismatch)?;
        Ok(true)
    }

    fn take_over(&mut self) -> Result<(), MovieRefusal> {
        let Deck::Playing(playback) = &self.movie.deck else {
            return Err(MovieRefusal::Idle);
        };
        if self.movie.turn_open() {
            return Err(MovieRefusal::InsideField);
        }
        if playback.claim.hold().is_some() {
            return Err(MovieRefusal::Claim);
        }
        if playback.unchecked {
            return Err(MovieRefusal::Unchecked);
        }
        let Deck::Playing(playback) = std::mem::take(&mut self.movie.deck) else {
            return Err(MovieRefusal::Idle);
        };
        let power_on = self.movie.power_on.take();
        self.go_live();
        self.movie.power_on = power_on;
        let Playback {
            player, diverged, ..
        } = *playback;
        let at = player.position();
        let mut movie = player.into_movie();
        if let Some(last) = diverged {
            // The machine did not confirm what the movie says after this.
            let confirmed = |at: Position| Some(at) <= last;
            movie.anchors.retain(|anchor| confirmed(anchor.at));
            movie.keyframes.retain(|keyframe| confirmed(keyframe.at));
        }
        let recorder =
            Recorder::resume(movie, at, ANCHOR_INTERVAL).map_err(MovieRefusal::Defect)?;
        self.movie.begin(Deck::Recording(Box::new(recorder)));
        self.configure_rewind();
        Ok(())
    }

    fn bind(&mut self, mut movie: BenchMovie, system: &str) -> Result<BenchMovie, MovieRefusal> {
        self.movie_ready()?;
        if !matches!(movie.manifest, Manifest::Unbound) {
            return Err(MovieRefusal::Binding);
        }
        if !self.movie.fresh {
            return Err(MovieRefusal::NotAtPowerOn);
        }
        movie.manifest = self.live_manifest(system)?;
        if let Some(counters) = &mut movie.counters {
            counters.lag = vec![None];
        }
        movie.check().map_err(MovieRefusal::Defect)?;
        Ok(movie)
    }

    /// Leave the playback. The controls of the player send their state again.
    fn go_live(&mut self) {
        self.leave_claim();
        self.movie.power_on = None;
        self.movie.begin(Deck::Idle);
        if let Some(input) = &mut self.io.input {
            input.loaded();
        }
    }

    fn anchor_if_due(&mut self) {
        let Deck::Recording(recorder) = &self.movie.deck else {
            return;
        };
        if !recorder.anchor_due() {
            return;
        }
        let marks = self.marks();
        if let (Ok(marks), Some(recorder)) = (marks, self.movie.recorder())
            && let Err(error) = recorder.anchor(marks, None)
        {
            crate::diagnostic_log(&format!("movie anchor: {error:?}"));
        }
    }

    /// Before a field runs: write the anchor that is due, or feed the machine
    /// the records of this turn. False if the playback paused here instead.
    pub(super) fn begin_turn(&mut self) -> bool {
        if (!self.movie.idle() && self.session.core().local_play_only())
            || (self.movie.hold().is_some()
                && self.session.core().execution() != Some(top_host_api::ExecutionReport::EXACT))
        {
            self.go_live();
            self.pause_playback(true);
            self.emit(Event::Movie(MovieEvent::Refused {
                turn: self.field,
                error: top_host_api::EventError::Refused,
            }));
            return false;
        }
        self.movie.resume();
        // After a turn without results nothing confirms the machine.
        if matches!(&self.movie.deck, Deck::Playing(playback) if playback.unchecked) {
            self.leave_claim();
        }
        if self.movie.idle() || self.movie.turn_open() {
            return true;
        }
        if self.movie.ended() {
            self.go_live();
            return true;
        }
        self.anchor_if_due();
        while let Deck::Playing(playback) = &mut self.movie.deck {
            let turn = playback.player.position().turns;
            let step = match playback.player.next_cue() {
                Cue::Check => Step::Check,
                Cue::Feed(Record::Input { event, .. }) => Step::Admit(event.clone()),
                // Refused before the start, or nothing to admit.
                Cue::Feed(Record::Bench { .. } | Record::Taint { .. }) => continue,
                Cue::Turn => return true,
                Cue::End => Step::End,
            };
            let event = match step {
                Step::Check => self.check_movie(),
                Step::Admit(event) => self.admit(event, Source::Log).err().map(|error| {
                    self.go_live();
                    MovieEvent::Refused { turn, error }
                }),
                Step::End => self.end_movie(),
            };
            if let Some(event) = event {
                self.pause_playback(true);
                self.publish_status();
                self.emit(Event::Movie(event));
                return false;
            }
        }
        true
    }

    fn check_movie(&mut self) -> Option<MovieEvent> {
        let live = self.marks();
        let Deck::Playing(playback) = &mut self.movie.deck else {
            return None;
        };
        let Ok(live) = live else {
            playback.player.stop_comparing();
            playback.unchecked = true;
            self.leave_claim();
            return None;
        };
        let divergence = playback.player.check(&live).err()?;
        playback.diverged = Some(divergence.last_match);
        self.leave_claim();
        Some(MovieEvent::Diverged(divergence))
    }

    fn end_movie(&mut self) -> Option<MovieEvent> {
        let Deck::Playing(playback) = &mut self.movie.deck else {
            return None;
        };
        playback.ended = true;
        let outcome = playback.player.outcome();
        let gate = self.session.verify_gate();
        if outcome == Some(Outcome::Reproduced) && gate.is_some_and(|gate| gate.holds_verify()) {
            playback.claim.confirm();
        } else {
            self.leave_claim();
        }
        outcome.map(MovieEvent::Ended)
    }

    /// After a run: whether the field is complete, which ends the turn.
    pub(super) fn end_turn(&mut self, complete: bool) {
        self.movie.fresh = false;
        self.movie.turn = if complete { Turn::Complete } else { Turn::Open };
        if complete {
            self.movie.end_turn();
        }
    }
}
