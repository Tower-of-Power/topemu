// SPDX-License-Identifier: MPL-2.0
//! What the driver of a single game knows about its movie (ADR-0042 §2.10),
//! and which commands may reach the machine while one is active (L7).
//!
//! Every way in which the driver changes a machine, and where it stands while
//! a movie is active. The session methods are those of `RuntimeSession`.
//!
//! | Session method | Driver | Recording | Playing |
//! |---|---|---|---|
//! | `run_field` | the turn | counted | after the records of the turn |
//! | `core().push_event` | input latch, `Input` | recorded | the log only |
//! | `core().probe()` | `Workspace` edits, GDB | taint | refused |
//! | `core().probe()` | `with_probe` | a write is a taint | reads; a write ends the comparison |
//! | `load_user` | `Load` | goes back to the anchor of that state file | seeks to it |
//! | `RuntimeRewind::rewind` | `Rewind`, `RewindHold` | goes back | seeks |
//! | `undo_user_load` | `UndoLoad` | refused | refused |
//! | `set_port_device` | `SetPortDevice` | recorded | the log only |
//! | `set_cheats` | `SetCheats` | recorded | the log only |
//! | `set_gba_cheats` | `SetGbaCheats` | recorded | the log only |
//! | `core().push_event` with `GbaCardSwipe` | `SwipeGbaCards` | recorded, a record for each strip | the log only |
//! | `core().push_event` with `Insert` | `InsertUnit` | refused until step 13 of ADR-0070 | refused |
//! | `edit_palette` | `Palette` | refused | refused |
//! | `neogeo_cabinet` | `NeoGeoCabinet` that copies the card or lets go of the saves | reads | reads |
//! | `core().push_event` with `NeoGeoCabinet` or a DIP switch | any other `NeoGeoCabinet` | recorded | the log only |
//! | `import_cd_bram`, `pce_session().replace_save` | `ImportCdBram`, `ImportPceSave` | refused | refused |
//! | `set_integrity_mode` | `SetIntegrityMode` | refused | refused |
//! | `mld` | `with_mld` | gives no session | gives no session |
//! | `presenter_session().meganet_exchange` | the modem | no movie starts | no movie starts |
//!
//! `MovieCommand::Verify` plays under `IntegrityClaim::Verify`. The records then
//! go in by `verify_gate().feed_verified` with the hold of the claim, every
//! other way in is refused by the gate of the session too, and what goes back
//! or takes over is refused with [`MovieRefusal::Claim`].
//!
//! `with_probe` gives the whole probe, so the driver cannot refuse a write
//! through it. Its caller does (§2.12), and the driver sees to it that a
//! playback that was written to claims nothing.
//!
//! The rest reads, presents, captures or acknowledges a write of a save file.
//!
//! The rewind history of a movie starts with it, and the deck keeps the
//! position of every cut that the history can hold. A cut it does not know is
//! off the timeline: that taints a recording and ends the comparison of a
//! playback.
use std::{collections::VecDeque, fmt};

use top_host_api::{
    EventError, FamilyCommand, HostEventKind, StateError, Time, WorkspaceCommand, Ym2610Command,
};
use top_session::VerifyHold;
use top_workbench::{
    Anchor, BenchMovie, Divergence, MovieDefect, Outcome, Player, Position, Record, Recorder,
    SeatIndex, TaintReason,
};

use super::{
    BadManifest, Cheats, Claim, Editor, Mismatch, RollCommand, RollError, Verification,
    VerifyRefusal,
};
use crate::{Command, NeoGeoCabinetAction};

/// The only seat of a single game.
pub(crate) const SEAT: SeatIndex = SeatIndex(0);

/// `system` is the name of the machine's system in the manifest.
#[derive(Debug)]
pub enum MovieCommand {
    /// Record a machine that has not run, been fed or been loaded. A session
    /// has no power-on reset, so the host starts it again first.
    RecordFromPowerOn { system: String },
    /// Record from the present field boundary. The movie holds the state.
    RecordFromHere { system: String },
    /// Pause a movie for editing. Stop returns the whole edited movie.
    Roll(RollCommand),
    /// End a recording and get [`crate::Reply::Movie`], or end a playback and
    /// go on live.
    Stop,
    /// Play a movie on a machine that was built from its manifest, without a
    /// save path. `unchecked` also accepts a machine that follows another law
    /// than the movie's. Such a playback claims nothing.
    Play {
        movie: Box<BenchMovie>,
        unchecked: bool,
    },
    /// Play a movie from power-on under `IntegrityClaim::Verify` (ADR-0042
    /// §2.11 V6). It is refused before its first field, with a reason, if the
    /// movie or the machine cannot be held to the claim. It never plays
    /// without the claim instead. [`MovieStatus::verification`] has the result.
    Verify { movie: Box<BenchMovie> },
    /// Cut the movie that is playing here and go on recording it.
    TakeOver,
    /// Give a movie without a manifest that of this machine, which has not run
    /// yet, and get [`crate::Reply::Movie`]. It does not play.
    Bind {
        movie: Box<BenchMovie>,
        system: String,
    },
}

/// A playback paused the machine.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum MovieEvent {
    /// The movie is over. Resuming goes on live.
    Ended(Outcome),
    /// The machine is not where the movie was. Resuming plays on unchecked.
    Diverged(Box<Divergence>),
    /// The machine refused a record of this turn. The playback is over.
    Refused { turn: u64, error: EventError },
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum MovieMode {
    Editing,
    Recording,
    Playing,
    /// Played to its end, and paused there until the game is resumed.
    Ended,
}

/// The active movie, in [`crate::Status`].
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct MovieStatus {
    pub mode: MovieMode,
    /// Complete turns, counted as the movie counts them. A turn that stopped
    /// inside its field is not one yet.
    pub turn: u64,
    /// The turn where the movie ends. While recording this is `turn`.
    pub end: u64,
    pub rerecords: u64,
    /// The debugger changed the machine during the recording.
    pub tainted: bool,
    /// The playback does not compare the machine with the movie.
    pub unchecked: bool,
    /// Known at the end, or from the first difference on.
    pub outcome: Option<Outcome>,
    /// The turn of the last anchor that a playback matched.
    pub last_match: Option<u64>,
    /// How the claim of [`MovieCommand::Verify`] stands. `None` for any other
    /// movie.
    pub verification: Option<Verification>,
}

/// Whether a recording can start now, in [`crate::Status`]. A host asks this
/// instead of keeping its own list of systems.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum RecordOffer {
    /// This machine cannot record.
    #[default]
    Unsupported,
    /// See [`MovieRefusal::Part`].
    Part(&'static str),
    /// See [`MovieRefusal::OutsideLine`].
    OutsideLine,
    /// See [`MovieRefusal::Cheats`]. A recording from power-on takes the
    /// cheats that come after it.
    Cheats,
    /// See [`MovieRefusal::Modified`].
    Modified,
    /// A movie that is active now does not change this.
    Ready,
}

/// Why a movie command, or another command during a movie, was refused.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum MovieRefusal {
    /// A movie is active, and cannot hold this command or is not to be
    /// replaced by another one.
    Active,
    /// No movie is in the state that the command needs.
    Idle,
    /// The machine stands inside a field.
    InsideField,
    /// The machine has already run or was changed.
    NotAtPowerOn,
    /// The session gives no manifest.
    CannotRecord,
    /// A card is in the e-Reader or waits for it. The start state would need
    /// its data, and a movie holds none.
    CardInReader,
    /// The machine has this part, which no movie can hold yet.
    Part(&'static str),
    /// A state of the machine would put data of the game into the movie, for
    /// this reason.
    GameData(&'static str),
    /// The command turns the console off and on again.
    Restart,
    /// A modem line reaches the machine and nothing records it.
    OutsideLine,
    /// Cheats are active.
    Cheats,
    /// The debugger has changed the machine.
    Modified,
    /// GDB is attached.
    Debugger,
    /// The session is under an integrity claim.
    Claim,
    /// The machine would write to the user's save files.
    Saves,
    /// The movie is of a bench of several machines.
    Bench,
    /// The movie is not bound to a machine, or for `Bind` it already is.
    Binding,
    /// The start state is kept outside the movie.
    StartElsewhere,
    /// The machine counts time differently.
    Clock,
    /// The state file was not saved on the movie's timeline.
    OffTimeline,
    /// A playback on another law cannot be taken over.
    Unchecked,
    /// The machine cannot be hashed here.
    Hash(StateError),
    Manifest(BadManifest),
    Mismatch(Mismatch),
    Defect(MovieDefect),
    Roll(RollError),
    /// The movie cannot be played under the claim.
    Verify(VerifyRefusal),
}

impl fmt::Display for MovieRefusal {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::Active => "not possible while a movie is active",
            Self::Idle => "no such movie is active",
            Self::InsideField => "the machine stands inside a field",
            Self::NotAtPowerOn => "the machine has already run",
            Self::CannotRecord => "this system cannot record movies yet",
            Self::CardInReader => {
                "a card is still in the e-Reader: record after it was read, or from power-on"
            }
            Self::Part(part) => return write!(f, "movies cannot hold {part} yet"),
            Self::GameData(reason) => {
                return write!(
                    f,
                    "{reason}, and a movie carries no game data: record from power-on"
                );
            }
            Self::Restart => "this starts the console again, which no movie can hold yet",
            Self::OutsideLine => "a modem is attached",
            Self::Cheats => "cheats are active",
            Self::Modified => "the debugger has changed the machine",
            Self::Debugger => "GDB is attached",
            Self::Claim => "the session is under an integrity claim",
            Self::Saves => "the machine would write to the save files",
            Self::Bench => "the movie is of several machines",
            Self::Binding => "the movie is not in the state for this binding",
            Self::StartElsewhere => "the start state is kept outside the movie",
            Self::Clock => "the movie runs on another clock",
            Self::OffTimeline => "the state was not saved during this movie",
            Self::Unchecked => "unchecked playback cannot load a checkpoint or be taken over",
            Self::Hash(error) => return write!(f, "the machine cannot be hashed: {error:?}"),
            Self::Manifest(error) => return error.fmt(f),
            Self::Mismatch(mismatch) => return mismatch.fmt(f),
            Self::Roll(error) => return write!(f, "input roll: {error:?}"),
            Self::Defect(defect) => return write!(f, "the movie is damaged: {defect:?}"),
            Self::Verify(refusal) => return refusal.fmt(f),
        })
    }
}

impl std::error::Error for MovieRefusal {}

/// How a command reaches the machine.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum Door {
    /// Not at all, or only through the input latch.
    Open,
    /// As a host event.
    Event,
    /// As a write of the debugger.
    Write,
    /// To a cut that the movie has.
    Back,
    /// By a route that no movie holds.
    Closed,
}

/// A new command does not compile until it is placed here.
pub(crate) const fn door(command: &Command) -> Door {
    match command {
        Command::NeoGeoCabinet(
            NeoGeoCabinetAction::ExportCard | NeoGeoCabinetAction::DetachSaves,
        ) => Door::Open,
        Command::Input(_)
        | Command::SetPortDevice { .. }
        | Command::SetCheats(_)
        | Command::SetGbaCheats(_)
        | Command::SwipeGbaCards(_)
        | Command::NeoGeoCabinet(_) => Door::Event,
        Command::StartGdb { .. } => Door::Write,
        Command::Workspace(action) if writes(action) => Door::Write,
        Command::InsertUnit(_)
        | Command::Palette(_)
        | Command::ImportCdBram(_)
        | Command::ImportPceSave(..)
        | Command::SetIntegrityMode(_)
        | Command::UndoLoad => Door::Closed,
        Command::Load(_) | Command::Rewind { .. } | Command::RewindHold(true) => Door::Back,
        Command::Movie(_)
        | Command::NativeCapture
        | Command::CapturePalettePixels(_)
        | Command::CapturePcfxAudioCd(_)
        | Command::CaptureEvents(_)
        | Command::Performance(_)
        | Command::RecordPerformance(_)
        | Command::Pause
        | Command::UserPause
        | Command::NoticePause
        | Command::Resume
        | Command::RunField
        | Command::FastForward(_)
        | Command::SetPlayback(_)
        | Command::SetMasterVolume(_)
        | Command::SetAudioBufferTarget(_)
        | Command::RewindHold(false)
        | Command::Console(_)
        | Command::PanelKeys { .. }
        | Command::SetControl { .. }
        | Command::SetBindings(_)
        | Command::SetSeatBindings { .. }
        | Command::ConfigureInput(..)
        | Command::Save { .. }
        | Command::ExportCdBram
        | Command::ExportPceSave(_)
        | Command::ExportPcfxCard
        | Command::ExportSave(_)
        | Command::ReadClocks
        | Command::KeepSave(_)
        | Command::SetRule(_)
        | Command::ReplaceRule(..)
        | Command::ClearRule(_)
        | Command::Step(_)
        | Command::BreakAtLabel(_)
        | Command::Workspace(_)
        | Command::TrackLastWriter(_)
        | Command::SetKDebugConsole(_)
        | Command::ClearKDebugConsole
        | Command::StopGdb => Door::Open,
    }
}

/// Whether a workspace command changes the machine. The ones that a stable
/// pause is needed for do, except the two that only take a sample.
const fn writes(action: &WorkspaceCommand) -> bool {
    match action {
        WorkspaceCommand::Search(_) | WorkspaceCommand::Refine(_) => false,
        WorkspaceCommand::RemoveFreeze(_)
        | WorkspaceCommand::Family(FamilyCommand::Ym2610(
            Ym2610Command::SendCommand(_) | Ym2610Command::Hold68000(_) | Ym2610Command::ResetSound,
        ))
        | WorkspaceCommand::NeoSystemLiveDips(_) => true,
        action => action.requires_pause(),
    }
}

fn tainted(movie: &BenchMovie) -> bool {
    let mut records = movie.log.records().iter();
    records.any(|record| matches!(record, Record::Taint { .. }))
}

pub(crate) struct Playback {
    pub(crate) player: Player,
    /// Another law, or a machine that could not be hashed on the way.
    pub(crate) unchecked: bool,
    pub(crate) ended: bool,
    /// After a difference, the last anchor that matched.
    #[allow(clippy::option_option)] // The outer one says whether it differed.
    pub(crate) diverged: Option<Option<Position>>,
    pub(crate) claim: Claim,
    /// Where the states saved during this playback were taken. The movie has no
    /// anchor for them.
    pub(crate) saved: Vec<Anchor>,
}

#[derive(Default)]
pub(crate) enum Deck {
    #[default]
    Idle,
    Recording(Box<Recorder>),
    Playing(Box<Playback>),
    Editing(Box<Editor>),
}

/// The turn that ran last.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum Turn {
    /// The machine stands at a cut.
    Complete,
    /// The machine stopped inside the field that it was running.
    Open,
    /// Its results are not to be used (ADR-0068 section 2.3). The movie stands
    /// at the cut before it, and the machine does not: it has at least the
    /// input of that turn.
    Dropped,
}

/// The movie of a driver, and where its machine stands for one.
pub(crate) struct MovieState {
    pub(crate) deck: Deck,
    /// The driver cannot power-cycle its session. Keep its actual boot cut
    /// apart from the evictable cache, never from a file being verified.
    pub(crate) power_on: Option<Vec<u8>>,
    /// The session gives a manifest. This does not change while it lives.
    pub(crate) recordable: bool,
    /// The machine is as it was built.
    pub(crate) fresh: bool,
    pub(crate) turn: Turn,
    tainted: bool,
    /// Where the movie stood at the last cut, before any input for the next
    /// turn.
    last_cut: Option<Position>,
    /// The cut at power-on.
    pub(crate) origin: Time,
    /// The edges of the cuts that the rewind history can hold, and where the
    /// movie stood there. Oldest first.
    track: VecDeque<(u64, Position)>,
}

/// More cuts than the longest rewind history holds at any field rate.
const TRACK: usize = crate::PlaybackConfig::MAX_REWIND_SECONDS as usize * 240;

impl MovieState {
    pub(crate) const fn new(origin: Time) -> Self {
        Self {
            deck: Deck::Idle,
            power_on: None,
            recordable: false,
            fresh: true,
            turn: Turn::Complete,
            tainted: false,
            last_cut: None,
            origin,
            track: VecDeque::new(),
        }
    }

    pub(crate) const fn idle(&self) -> bool {
        matches!(self.deck, Deck::Idle)
    }

    pub(crate) const fn playing(&self) -> bool {
        matches!(self.deck, Deck::Playing(_) | Deck::Editing(_))
    }

    pub(crate) const fn editing(&self) -> bool {
        matches!(self.deck, Deck::Editing(_))
    }

    pub(crate) fn ended(&self) -> bool {
        matches!(&self.deck, Deck::Playing(playback) if playback.ended)
    }

    /// A playback that still has anchors to compare.
    pub(crate) fn compares(&self) -> bool {
        matches!(&self.deck, Deck::Playing(playback) if !playback.ended && !playback.unchecked)
    }

    /// The playback is under the claim.
    pub(crate) fn hold(&self) -> Option<&VerifyHold> {
        match &self.deck {
            Deck::Playing(playback) => playback.claim.hold(),
            Deck::Idle | Deck::Recording(_) | Deck::Editing(_) => None,
        }
    }

    pub(crate) fn recorder(&mut self) -> Option<&mut Recorder> {
        match &mut self.deck {
            Deck::Recording(recorder) => Some(recorder),
            Deck::Idle | Deck::Playing(_) | Deck::Editing(_) => None,
        }
    }

    pub(crate) fn begin(&mut self, deck: Deck) {
        let movie = match &deck {
            Deck::Idle => None,
            Deck::Recording(recorder) => Some(recorder.movie()),
            Deck::Playing(playback) => Some(playback.player.movie()),
            Deck::Editing(editor) => Some(editor.roll.movie()),
        };
        self.tainted = movie.is_some_and(tainted);
        self.deck = deck;
        self.last_cut = self.position();
        self.forget();
    }

    /// The rewind history starts again.
    pub(crate) fn forget(&mut self) {
        self.track.clear();
    }

    /// The active movie as far as it goes.
    pub(crate) fn movie(&self) -> Option<&BenchMovie> {
        match &self.deck {
            Deck::Idle => None,
            Deck::Recording(recorder) => Some(recorder.movie()),
            Deck::Playing(playback) => Some(playback.player.movie()),
            Deck::Editing(editor) => Some(editor.roll.movie()),
        }
    }

    pub(crate) fn position(&self) -> Option<Position> {
        match &self.deck {
            Deck::Idle => None,
            Deck::Recording(recorder) => Some(recorder.position()),
            Deck::Playing(playback) => Some(playback.player.position()),
            Deck::Editing(editor) => editor.live,
        }
    }

    /// The cheats that the log has switched on where the movie stands. The
    /// host has none on when a movie starts, but the start state of a Game Boy
    /// Advance can hold a list, which stays in the machine. `None` without a
    /// movie.
    pub(crate) fn cheats(&self) -> Option<Cheats> {
        Some(cheats_at(self.movie()?, self.position()?))
    }
}

pub(crate) fn cheats_at(movie: &BenchMovie, at: Position) -> Cheats {
    let fed = usize::try_from(at.records).unwrap_or(usize::MAX);
    let mut records = movie.log.records().iter().take(fed).rev();
    let codes = records.find_map(|record| match record {
        Record::Input { event, .. } => match &event.kind {
            HostEventKind::Cheats { codes } => Some(codes),
            _ => None,
        },
        _ => None,
    });
    codes
        .and_then(|codes| Cheats::parse(codes))
        .unwrap_or_default()
}

impl MovieState {
    /// The machine stands at the cut `edge`, which the rewind history may now
    /// hold.
    pub(crate) fn note_cut(&mut self, edge: u64) {
        let Some(at) = self.position().filter(|_| !self.turn_open()) else {
            return;
        };
        if self.track.back().is_none_or(|&(last, _)| last < edge) {
            if self.track.len() == TRACK {
                self.track.pop_front();
            }
            self.track.push_back((edge, at));
        }
    }

    /// Whether the movie has `fields` cuts before `edge`.
    pub(crate) fn reaches(&self, edge: u64, fields: usize) -> bool {
        self.idle() || self.track.partition_point(|&(cut, _)| cut < edge) >= fields
    }

    /// The machine went back to the cut `edge`.
    pub(crate) fn rewound(&mut self, edge: u64) {
        if self.idle() {
            return;
        }
        let known = self.track.iter().rposition(|&(cut, _)| cut == edge);
        let at = known.map(|index| {
            self.track.truncate(index + 1);
            self.track[index].1
        });
        if !at.is_some_and(|at| self.move_to(at)) {
            self.lost();
        }
    }

    /// Continue from a position of the movie. False if it has no such one.
    pub(crate) fn move_to(&mut self, at: Position) -> bool {
        let moved = match &mut self.deck {
            Deck::Idle => return true,
            Deck::Editing(_) => return false,
            Deck::Recording(recorder) => recorder.go_back(at).is_ok(),
            Deck::Playing(playback) => playback.player.seek(at).is_ok(),
        };
        if moved {
            self.last_cut = Some(at);
        }
        if moved && self.tainted {
            // The record that tainted a recording may be gone.
            self.tainted = self.movie().is_some_and(tainted);
        }
        moved
    }

    /// The machine stands at no cut that the movie knows.
    pub(crate) fn turn_open(&self) -> bool {
        self.turn != Turn::Complete
    }

    /// The turn that ran is complete.
    pub(crate) fn end_turn(&mut self) {
        if let Some(recorder) = self.recorder() {
            recorder.end_turn();
        }
        self.last_cut = self.position();
    }

    /// The turn that ran has no results. The movie ends at the last cut.
    pub(crate) fn drop_turn(&mut self) {
        if let Some(at) = self.last_cut {
            self.move_to(at);
        }
        self.turn = Turn::Dropped;
    }

    /// The machine runs again. After a dropped turn without going back, it is
    /// off the timeline.
    pub(crate) fn resume(&mut self) {
        if self.turn == Turn::Dropped {
            self.turn = Turn::Complete;
            self.lost();
        }
    }

    /// The machine is somewhere that the movie does not have.
    fn lost(&mut self) {
        match &mut self.deck {
            Deck::Idle | Deck::Editing(_) => {}
            Deck::Recording(recorder) => {
                recorder.taint(SEAT, TaintReason::OTHER);
                self.tainted = true;
            }
            Deck::Playing(playback) => {
                playback.player.stop_comparing();
                playback.unchecked = true;
            }
        }
    }

    /// The debugger changed the machine.
    pub(crate) fn taint(&mut self) {
        if let Some(recorder) = self.recorder() {
            recorder.taint(SEAT, TaintReason::DEBUGGER);
            self.tainted = true;
        }
    }

    /// A probe wrote to the machine of a playback, which then compares nothing
    /// more. The cheats of the movie also count as a change of the machine and
    /// do not come here. What a playback has shown by its end stays shown.
    pub(crate) fn written(&mut self) {
        if matches!(self.deck, Deck::Playing(_)) && !self.ended() {
            self.lost();
        }
    }

    pub(crate) fn status(&self) -> Option<MovieStatus> {
        let rerecords = |movie: &BenchMovie| {
            let counters = movie.counters.as_ref();
            counters.map_or(0, |counters| counters.rerecords)
        };
        match &self.deck {
            Deck::Idle => None,
            Deck::Editing(editor) => Some(MovieStatus {
                mode: MovieMode::Editing,
                turn: editor.live.map_or(editor.focus, |at| at.turns),
                end: editor.roll.rows().end,
                rerecords: rerecords(editor.roll.movie()),
                tainted: self.tainted,
                unchecked: editor.live.is_none(),
                outcome: None,
                last_match: None,
                verification: None,
            }),
            Deck::Recording(recorder) => {
                let turn = recorder.position().turns;
                Some(MovieStatus {
                    mode: MovieMode::Recording,
                    turn,
                    end: turn,
                    rerecords: rerecords(recorder.movie()),
                    tainted: self.tainted,
                    unchecked: false,
                    outcome: None,
                    last_match: None,
                    verification: None,
                })
            }
            Deck::Playing(playback) => {
                let player = &playback.player;
                Some(MovieStatus {
                    mode: if playback.ended {
                        MovieMode::Ended
                    } else {
                        MovieMode::Playing
                    },
                    // The player counts a turn when it starts.
                    turn: (player.position().turns)
                        .saturating_sub(u64::from(self.turn == Turn::Open)),
                    end: player.movie().end,
                    rerecords: rerecords(player.movie()),
                    tainted: self.tainted,
                    unchecked: playback.unchecked || playback.diverged.is_some(),
                    outcome: player.outcome(),
                    last_match: player.last_match().map(|at| at.turns),
                    verification: playback.claim.status(),
                })
            }
        }
    }
}
