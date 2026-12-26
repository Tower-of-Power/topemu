// SPDX-License-Identifier: MPL-2.0
//! Preview the input roll at a field boundary. Seeking uses the same admission
//! door and retained field as playback, without pacing, live input, effects,
//! achievements or intermediate pictures. The game stays paused throughout.

use std::collections::VecDeque;

use top_host_api::{AudioSink, Effect, EffectSink, FrameOutputs, PcmBatch, RunOutcome, VideoOut};
use top_session::GuardError;
use top_workbench::{
    ANCHOR_INTERVAL, BenchFile, BenchMovie, InputRoll, Mark, MovieStart, PadColumn, Position,
    Record, RollError, SeekFrom, SeekPlan,
};

use super::{Driver, Source};
use crate::{
    CommandError, Discontinuity, Reply,
    driver::{RETAIN, restored_picture},
    input::HOST_BUTTONS,
    movie::{Deck, Editor, MovieRefusal, RollCommand, RollPad, SEAT, cheats_at},
    session::{checkpoint, restore},
};

/// Share the periodic hash with the recorder. Eviction never removes the start.
const BUDGET: usize = 32 * 1024 * 1024;

fn due(movie: &BenchMovie, turn: u64) -> bool {
    let elapsed = turn - movie.start.turns();
    elapsed != 0 && elapsed % ANCHOR_INTERVAL == 0
}

/// A later anchor can still reject the preview. Keep its images separate
/// until the target is verified, without copying the existing greenzone.
struct Capture {
    at: Position,
    file: BenchFile,
    marks: Vec<Option<Mark>>,
}

impl Capture {
    fn bytes(&self) -> usize {
        self.file
            .seats
            .iter()
            .flatten()
            .map(|s| s.image.0.len())
            .sum()
    }
}

#[derive(Default)]
struct PreviewCache {
    frames: VecDeque<Capture>,
    bytes: usize,
}

impl PreviewCache {
    fn push(&mut self, frame: Capture) {
        self.bytes += frame.bytes();
        self.frames.push_back(frame);
        while self.bytes > BUDGET {
            let Some(old) = self.frames.pop_front() else {
                break;
            };
            self.bytes -= old.bytes();
        }
    }

    fn commit(self, roll: &mut InputRoll) {
        for frame in self.frames {
            if let Err(error) = roll.capture(frame.at, &frame.file, frame.marks) {
                crate::diagnostic_log(&format!("movie keyframe: {error:?}"));
            }
        }
        roll.thin(BUDGET);
    }
}

struct Quiet;

impl AudioSink for Quiet {
    fn push(&mut self, _: PcmBatch<'_>) {}
}

impl EffectSink for Quiet {
    fn stage(&mut self, _: Effect) {}
}

impl Driver<'_> {
    /// Only confirmed cuts. No checkpoint is ever made under a verify claim.
    pub(in crate::driver) fn capture_greenzone(&mut self) {
        let (movie, at) = match &self.movie.deck {
            Deck::Recording(recorder) => (recorder.movie(), recorder.position()),
            Deck::Playing(play)
                if !play.unchecked && play.diverged.is_none() && play.claim.status().is_none() =>
            {
                (play.player.movie(), play.player.position())
            }
            _ => return,
        };
        if !due(movie, at.turns) || self.movie.status().is_some_and(|s| s.tainted) {
            return;
        }
        let Some(identity) = movie.manifest.identity().cloned() else {
            return;
        };
        let Ok(file) = self.movie_file(identity, at.turns) else {
            return;
        };
        let Ok(marks) = self.marks() else { return };
        let result = match &mut self.movie.deck {
            Deck::Recording(recorder) => recorder.capture(&file, marks, BUDGET),
            Deck::Playing(play) => play.player.capture(&file, marks, BUDGET),
            _ => return,
        };
        if let Err(error) = result {
            crate::diagnostic_log(&format!("movie keyframe: {error:?}"));
        }
    }

    fn open_roll(&mut self) -> Result<(), MovieRefusal> {
        let status = self.movie.status().ok_or(MovieRefusal::Idle)?;
        if status.verification.is_some() || self.integrity_active() {
            return Err(MovieRefusal::Claim);
        }
        if status.unchecked {
            return Err(MovieRefusal::Unchecked);
        }
        if status.tainted {
            return Err(MovieRefusal::Modified);
        }
        if self.live_gdb.is_some() {
            return Err(MovieRefusal::Debugger);
        }
        if self.movie.turn_open() {
            return Err(MovieRefusal::InsideField);
        }
        let movie = self.movie.movie().ok_or(MovieRefusal::Idle)?;
        if matches!(movie.start, MovieStart::PowerOn { .. }) && self.movie.power_on.is_none() {
            return Err(MovieRefusal::StartElsewhere);
        }
        movie.check().map_err(MovieRefusal::Defect)?;
        let live = self.movie.position();
        let cheats = self.movie.cheats().unwrap_or_default();
        self.settle_save();
        let entry = checkpoint(&mut *self.session).map_err(MovieRefusal::Hash)?;
        let marks = self.marks().map_err(MovieRefusal::Hash)?;
        let movie = match std::mem::take(&mut self.movie.deck) {
            Deck::Recording(recorder) => {
                recorder.finish(Some(marks)).map_err(MovieRefusal::Defect)?
            }
            Deck::Playing(play) => play.player.into_movie(),
            deck => {
                self.movie.deck = deck;
                return Err(MovieRefusal::Active);
            }
        };
        let mut roll = InputRoll::new(movie).map_err(MovieRefusal::Defect)?;
        roll.thin(BUDGET);
        for port in 0..2 {
            let device = self.session.core().ports().device(port);
            if self
                .io
                .input
                .as_ref()
                .and_then(|input| input.attached_profile(device))
                .is_some_and(|profile| {
                    matches!(
                        profile,
                        crate::input::Profile::Md3 | crate::input::Profile::Md6
                    )
                })
            {
                roll.add_column(PadColumn { seat: SEAT, port });
            }
        }
        self.pause();
        self.movie.begin(Deck::Editing(Box::new(Editor {
            roll,
            live,
            focus: status.turn,
            entry,
            cheats,
        })));
        self.configure_rewind();
        Ok(())
    }

    pub(super) fn close_roll(&mut self) -> Result<Reply, CommandError> {
        let Deck::Editing(editor) = &self.movie.deck else {
            return Err(MovieRefusal::Idle.into());
        };
        restore(&mut *self.session, &editor.entry).map_err(CommandError::Load)?;
        let Deck::Editing(editor) = std::mem::take(&mut self.movie.deck) else {
            return Err(MovieRefusal::Idle.into());
        };
        self.apply_movie_cheats(editor.cheats);
        self.go_live();
        self.refresh_preview();
        Ok(Reply::Movie(Box::new(editor.roll.into_movie())))
    }

    pub(super) fn roll_command(&mut self, command: RollCommand) -> Result<Reply, CommandError> {
        if matches!(command, RollCommand::Open) && !matches!(self.movie.deck, Deck::Editing(_)) {
            self.open_roll()?;
        }
        if !matches!(self.movie.deck, Deck::Editing(_)) {
            return Err(MovieRefusal::Idle.into());
        }
        // Take the editor out only for the synchronous command. A refused
        // edit or failed seek leaves it available for correction or saving.
        let Deck::Editing(mut editor) = std::mem::take(&mut self.movie.deck) else {
            return Err(MovieRefusal::Idle.into());
        };
        let result = match command {
            RollCommand::Open => Ok(()),
            RollCommand::Page(turn) => {
                editor.focus = turn.clamp(editor.roll.rows().start, editor.roll.rows().end);
                Ok(())
            }
            RollCommand::Edit(edit) => editor.edit(edit).map_err(|e| MovieRefusal::Roll(e).into()),
            RollCommand::Seek(turn) => self.seek_roll(&mut editor, turn),
        };
        let reply = result.map(|()| {
            let pads = editor
                .roll
                .columns()
                .iter()
                .map(|&column| self.roll_pad(column))
                .collect();
            Reply::Roll(Box::new(editor.page(pads)))
        });
        self.movie.deck = Deck::Editing(editor);
        reply
    }

    fn roll_pad(&mut self, column: PadColumn) -> RollPad {
        let device = self.session.core().ports().device(column.port);
        let profile = self
            .io
            .input
            .as_ref()
            .and_then(|input| input.attached_profile(device));
        let buttons = profile.map_or_else(
            || {
                HOST_BUTTONS
                    .iter()
                    .map(|&button| (1 << (button as u8), format!("{button:?}")))
                    .collect()
            },
            |profile| {
                profile
                    .actions()
                    .into_iter()
                    .filter(|&(bit, name, _)| bit < 16 && !name.is_empty())
                    .map(|(bit, name, _)| (1 << bit, name.to_owned()))
                    .collect()
            },
        );
        RollPad { column, buttons }
    }

    fn refresh_preview(&mut self) {
        self.loaded_thumb = None;
        self.loaded(Discontinuity::Load);
        self.configure_rewind();
        self.status.cut = self.session.cut();
        self.refresh_av();
        self.observe_devices();
        self.io.video.discard_pending();
        if let Some(packet) = restored_picture(&mut *self.session, &mut self.io.video) {
            self.io.video.timing = None;
            self.io
                .video
                .post(packet, self.session.active_lines(), None);
        }
    }

    fn seek_roll(&mut self, editor: &mut Editor, turn: u64) -> Result<(), CommandError> {
        let mut plan = editor
            .roll
            .seek_plan(turn, editor.live)
            .ok_or(MovieRefusal::Roll(RollError::Turn))?;
        let before = checkpoint(&mut *self.session).map_err(MovieRefusal::Hash)?;
        let cheats = match &self.cheats {
            Some(super::Cheats::Patches(patches)) => patches.clone(),
            _ => top_cheats::Patches::default(),
        };
        let result = self.replay_roll(&mut editor.roll, &mut plan);
        if matches!(result, Err(CommandError::Load(GuardError::Restore { .. }))) {
            return result;
        }
        if result.is_ok() {
            editor.focus = turn;
            editor.live = Some(plan.to);
        } else {
            let previous = editor.live.take();
            restore(&mut *self.session, &before).map_err(CommandError::Load)?;
            editor.live = previous;
            self.apply_movie_cheats(cheats);
        }
        self.refresh_preview();
        result
    }

    fn replay_roll(
        &mut self,
        roll: &mut InputRoll,
        plan: &mut SeekPlan,
    ) -> Result<(), CommandError> {
        while let SeekFrom::Keyframe(index) = plan.load {
            if self.load_keyframe(roll.movie(), index)? {
                break;
            }
            roll.discard_keyframe(index);
            // The bad load may have moved the machine. Never reuse Here.
            *plan = roll
                .seek_plan(plan.to.turns, None)
                .ok_or(MovieRefusal::OffTimeline)?;
        }
        if plan.load == SeekFrom::Start {
            let image = match &roll.movie().start {
                MovieStart::PowerOn { .. } => self.movie.power_on.as_deref(),
                MovieStart::Cut(file) => match &file.seats[..] {
                    [Some(seat)] => Some(seat.image.0.as_slice()),
                    _ => None,
                },
                MovieStart::Reference { .. } => None,
            }
            .ok_or(MovieRefusal::StartElsewhere)?;
            restore(&mut *self.session, image).map_err(CommandError::Load)?;
        }
        let mut at = plan.from;
        self.apply_movie_cheats(cheats_at(roll.movie(), at));
        let mut pending = PreviewCache::default();
        loop {
            self.compare_cut(roll.movie(), at, false)?;
            if at == plan.to {
                pending.commit(roll);
                return Ok(());
            }
            let index = usize::try_from(at.records).map_err(|_| MovieRefusal::OffTimeline)?;
            if let Some(record) = roll
                .movie()
                .log
                .records()
                .get(index)
                .filter(|r| r.turn() == at.turns)
            {
                if let Record::Input { event, .. } = record {
                    self.admit(event.clone(), Source::Log)
                        .map_err(CommandError::Input)?;
                }
                at.records += 1;
                continue;
            }
            self.preview_field(at.turns)?;
            at.turns += 1;
            if due(roll.movie(), at.turns) {
                let identity = roll
                    .movie()
                    .manifest
                    .identity()
                    .ok_or(MovieRefusal::Binding)?;
                if let Ok(file) = self.movie_file(identity.clone(), at.turns)
                    && let Ok(marks) = self.marks()
                {
                    pending.push(Capture { at, file, marks });
                }
            }
        }
    }

    fn preview_field(&mut self, turn: u64) -> Result<(), MovieRefusal> {
        let mut out = FrameOutputs {
            video: VideoOut::None,
            audio: &mut Quiet,
            effects: &mut Quiet,
        };
        let outcome = self
            .session
            .run_field(&mut self.effects, turn, RETAIN, &mut out);
        if !matches!(outcome, RunOutcome::FrameDone) {
            return Err(MovieRefusal::InsideField);
        }
        self.session.finish_field();
        Ok(())
    }

    /// Check every anchor at the position, including those between records.
    fn compare_cut(
        &mut self,
        movie: &BenchMovie,
        at: Position,
        required: bool,
    ) -> Result<(), MovieRefusal> {
        let first = movie.anchors.partition_point(|a| a.at < at);
        let mut anchors = movie.anchors[first..]
            .iter()
            .take_while(|a| a.at == at)
            .peekable();
        if anchors.peek().is_none() {
            return if required {
                Err(MovieRefusal::OffTimeline)
            } else {
                Ok(())
            };
        }
        let live = self.marks().map_err(MovieRefusal::Hash)?;
        let place = |m: &top_workbench::Mark| (m.edge, m.state);
        if anchors.all(|a| {
            a.seats
                .iter()
                .map(|m| m.as_ref().map(place))
                .eq(live.iter().map(|m| m.as_ref().map(place)))
        }) {
            Ok(())
        } else {
            Err(MovieRefusal::OffTimeline)
        }
    }

    fn load_keyframe(&mut self, movie: &BenchMovie, index: usize) -> Result<bool, CommandError> {
        let frame = &movie.keyframes[index];
        let Ok(file) = BenchFile::decode(&frame.file) else {
            return Ok(false);
        };
        let [Some(seat)] = &file.seats[..] else {
            return Ok(false);
        };
        if Some(&file.identity) != movie.manifest.identity()
            || file.turns != frame.at.turns
            || seat.held.is_some()
            || !file.cables.is_empty()
        {
            return Ok(false);
        }
        match restore(&mut *self.session, &seat.image.0) {
            Ok(()) => {
                self.apply_movie_cheats(cheats_at(movie, frame.at));
                Ok(self.compare_cut(movie, frame.at, true).is_ok())
            }
            Err(GuardError::Load(_)) => Ok(false),
            Err(error) => Err(CommandError::Load(error)),
        }
    }
}
