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
//! | `core().probe()` | `Workspace` edits, `with_probe`, GDB | taint | refused |
//! | `load_user`, `undo_user_load`, `RuntimeRewind::rewind` | `Load`, `UndoLoad`, `Rewind`, `RewindHold` | refused | refused |
//! | `set_port_device` | `SetPortDevice` | refused | refused |
//! | `set_cheats`, `set_gba_cheats` | `SetCheats`, `SetGbaCheats` | refused | refused |
//! | `swipe_gba_cards` | `SwipeGbaCards` | refused | refused |
//! | `edit_palette` | `Palette` | refused | refused |
//! | `neogeo_cabinet` | `NeoGeoCabinet` | refused | refused |
//! | `import_cd_bram`, `pce_session().replace_save` | `ImportCdBram`, `ImportPceSave` | refused | refused |
//! | `set_integrity_mode` | `SetIntegrityMode` | refused | refused |
//! | `mld` | `with_mld` | gives no session | gives no session |
//! | `presenter_session().meganet_exchange` | the modem | no movie starts | no movie starts |
//!
//! The rest reads, presents, captures or acknowledges a write of a save file.
//! Loads and rewinds open with ADR-0042 §4, step 8, port devices with step 10
//! and cheats with step 11.
use std::fmt;

use top_host_api::{EventError, StateError, Time, WorkspaceCommand};
use top_workbench::{
    BenchMovie, Divergence, MovieDefect, Outcome, Player, Position, Record, Recorder, SeatIndex,
    TaintReason,
};

use super::{BadManifest, Mismatch};
use crate::Command;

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
    Recording,
    Playing,
    /// Played to its end, and paused there until the game is resumed.
    Ended,
}

/// The active movie, in [`crate::Status`].
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct MovieStatus {
    pub mode: MovieMode,
    /// Complete turns, counted as the movie counts them.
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
    /// A playback on another law cannot be taken over.
    Unchecked,
    /// The machine cannot be hashed here.
    Hash(StateError),
    Manifest(BadManifest),
    Mismatch(Mismatch),
    Defect(MovieDefect),
}

impl fmt::Display for MovieRefusal {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::Active => "not possible while a movie is active",
            Self::Idle => "no such movie is active",
            Self::InsideField => "the machine stands inside a field",
            Self::NotAtPowerOn => "the machine has already run",
            Self::CannotRecord => "this system cannot record movies yet",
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
            Self::Unchecked => "an unchecked playback cannot be taken over",
            Self::Hash(error) => return write!(f, "the machine cannot be hashed: {error:?}"),
            Self::Manifest(error) => return error.fmt(f),
            Self::Mismatch(mismatch) => return mismatch.fmt(f),
            Self::Defect(defect) => return write!(f, "the movie is damaged: {defect:?}"),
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
    /// By a route that no movie holds.
    Closed,
}

/// A new command does not compile until it is placed here.
pub(crate) const fn door(command: &Command) -> Door {
    match command {
        Command::Input(_) => Door::Event,
        Command::StartGdb { .. } => Door::Write,
        Command::Workspace(action) if writes(action) => Door::Write,
        Command::SetPortDevice { .. }
        | Command::SetCheats(_)
        | Command::SetGbaCheats(_)
        | Command::SwipeGbaCards(_)
        | Command::Palette(_)
        | Command::NeoGeoCabinet(_)
        | Command::ImportCdBram(_)
        | Command::ImportPceSave(..)
        | Command::SetIntegrityMode(_)
        | Command::Load(_)
        | Command::UndoLoad
        | Command::Rewind { .. }
        | Command::RewindHold(true) => Door::Closed,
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
        | Command::A5200Keypad { .. }
        | Command::JagKeypad { .. }
        | Command::A5200Sticks(_)
        | Command::SetBindings(_)
        | Command::SetSeatBindings { .. }
        | Command::ConfigureInput(..)
        | Command::Save { .. }
        | Command::ExportCdBram
        | Command::ExportPceSave(_)
        | Command::ExportPcfxCard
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
        | WorkspaceCommand::Ym2610SendCommand(_)
        | WorkspaceCommand::Ym2610Hold68000(_)
        | WorkspaceCommand::Ym2610ResetSound
        | WorkspaceCommand::NeoSystemLiveDips(_) => true,
        action => action.requires_pause(),
    }
}

pub(crate) struct Playback {
    pub(crate) player: Player,
    /// Another law, or a machine that could not be hashed on the way.
    pub(crate) unchecked: bool,
    pub(crate) ended: bool,
    /// After a difference, the last anchor that matched.
    pub(crate) diverged: Option<Option<Position>>,
}

#[derive(Default)]
pub(crate) enum Deck {
    #[default]
    Idle,
    Recording(Box<Recorder>),
    Playing(Box<Playback>),
}

/// The movie of a driver, and where its machine stands for one.
pub(crate) struct MovieState {
    pub(crate) deck: Deck,
    /// The machine is as it was built.
    pub(crate) fresh: bool,
    /// The machine stopped inside the field that it was running.
    pub(crate) turn_open: bool,
    tainted: bool,
    /// The cut at power-on.
    pub(crate) origin: Time,
}

impl MovieState {
    pub(crate) const fn new(origin: Time) -> Self {
        Self {
            deck: Deck::Idle,
            fresh: true,
            turn_open: false,
            tainted: false,
            origin,
        }
    }

    pub(crate) const fn idle(&self) -> bool {
        matches!(self.deck, Deck::Idle)
    }

    pub(crate) const fn playing(&self) -> bool {
        matches!(self.deck, Deck::Playing(_))
    }

    pub(crate) fn ended(&self) -> bool {
        matches!(&self.deck, Deck::Playing(playback) if playback.ended)
    }

    pub(crate) fn recorder(&mut self) -> Option<&mut Recorder> {
        match &mut self.deck {
            Deck::Recording(recorder) => Some(recorder),
            Deck::Idle | Deck::Playing(_) => None,
        }
    }

    pub(crate) fn begin(&mut self, deck: Deck) {
        let movie = match &deck {
            Deck::Idle => None,
            Deck::Recording(recorder) => Some(recorder.movie()),
            Deck::Playing(playback) => Some(playback.player.movie()),
        };
        self.tainted = movie.is_some_and(|movie| {
            let mut records = movie.log.records().iter();
            records.any(|record| matches!(record, Record::Taint { .. }))
        });
        self.deck = deck;
    }

    /// The debugger changed the machine.
    pub(crate) fn taint(&mut self) {
        if let Some(recorder) = self.recorder() {
            recorder.taint(SEAT, TaintReason::DEBUGGER);
            self.tainted = true;
        }
    }

    pub(crate) fn status(&self) -> Option<MovieStatus> {
        let rerecords = |movie: &BenchMovie| {
            let counters = movie.counters.as_ref();
            counters.map_or(0, |counters| counters.rerecords)
        };
        match &self.deck {
            Deck::Idle => None,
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
                    turn: player.position().turns,
                    end: player.movie().end,
                    rerecords: rerecords(player.movie()),
                    tainted: self.tainted,
                    unchecked: playback.unchecked || playback.diverged.is_some(),
                    outcome: player.outcome(),
                })
            }
        }
    }
}
