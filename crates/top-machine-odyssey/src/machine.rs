// SPDX-License-Identifier: MPL-2.0
//! The console as a person sets it up, and host access at a cut.

use top_bus::{
    Observer,
    av::{Field, FieldWriter, FrameSink},
};
use top_core::{Exec, Rewind, RunOutcome, System};
use top_odyssey::{
    board::{Board, PowerOn as Latches},
    card::LinkSet,
    profile::BoardRun,
    rifle::Rifle,
    timing::VerticalLock,
    video::LineVideo,
};
use top_state::{
    Form, Scratch, Slot, StateError,
    file::{self, Directory, LoadReport, MediaPolicy, PowerOn, SessionChunk},
};
use top_time::Time;

use crate::{
    Odyssey,
    input::{Control, Player},
    output::{self, FieldTarget},
    run::{self, owner::KEY},
    state::{BOARD_PATH, Parameters},
};

/// Everything that is fixed for one power cycle.
#[derive(Clone, Copy, Debug)]
pub struct Config {
    /// Which production run of the master board.
    pub run: BoardRun,
    /// Whether the vertical oscillator is taken as locked to the line
    /// count or as free-running (plan decision D5).
    pub lock: VerticalLock,
    /// The card in the slot, or [`LinkSet::EMPTY`]. A console without a card
    /// has no power.
    pub links: LinkSet,
    /// Whether the rifle is plugged into the accessory jack.
    pub rifle: bool,
    /// Decides the state the two flip-flops come up in (U-4246).
    pub power: PowerOn,
}

impl Default for Config {
    /// The console as sold, with nothing in the slot or the accessory jack.
    fn default() -> Self {
        Self {
            run: BoardRun::BlakRun2,
            lock: VerticalLock::Locked,
            links: LinkSet::EMPTY,
            rifle: false,
            power: PowerOn::default(),
        }
    }
}

/// Why a console could not be assembled.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum LaunchError {
    /// The board run has no parameters (U-4249).
    RunNotCharacterised(BoardRun),
}

/// The Odyssey with its card, player units, console panel and accessory
/// jack.
pub struct Machine {
    pub(crate) params: Parameters,
    pub(crate) board: Board,
    /// The last line evaluated. A cut can fall inside it, so it stays until
    /// the next line replaces it (ADR-0047 §5).
    pub(crate) video: LineVideo,
    pub(crate) touching: u8,
}

impl Machine {
    /// Assemble the console at tick zero.
    ///
    /// # Errors
    ///
    /// Refuses a board run without parameters.
    pub fn new(config: Config) -> Result<Self, LaunchError> {
        let config = Config {
            links: config.links.canonical(),
            ..config
        };
        let mut board = Board::new(config.run, config.lock)
            .ok_or(LaunchError::RunNotCharacterised(config.run))?;
        if config.rifle {
            board.rifle = Rifle::CONNECTED;
        }
        let bits = config.power.byte(BOARD_PATH, 0, 0, 0);
        board.insert(
            config.links,
            Latches {
                english_high: bits & 1 != 0,
                ball_high: bits & 2 != 0,
            },
        );
        Ok(Self {
            params: Parameters::new(config),
            board,
            video: LineVideo::NO_SIGNAL,
            touching: 0,
        })
    }

    /// The master board and everything on it.
    #[must_use]
    pub const fn board(&self) -> &Board {
        &self.board
    }

    /// What the console was launched with.
    #[must_use]
    pub const fn launch(&self) -> &Config {
        self.params.launch()
    }

    /// Composite video of the last line evaluated. It started one line
    /// before `board().beam.line_start`.
    #[must_use]
    pub const fn line(&self) -> &LineVideo {
        &self.video
    }

    /// Coincidences on that line, as a mask of `top_odyssey::logic`.
    #[must_use]
    pub const fn touching(&self) -> u8 {
        self.touching
    }

    /// Evaluate the line that starts at `board().beam.line_start`.
    pub(crate) fn step_line(&mut self) {
        let line = self.board.step_line();
        self.video = line.video;
        self.touching = line.touching;
    }
}

/// Host access to an Odyssey at its published cut. A change acts on the
/// first line that starts at or after the cut.
pub trait OdysseyExt {
    /// Turn one knob of a player unit to an absolute position.
    ///
    /// # Errors
    ///
    /// Refuses a provisional machine, like every method of this trait.
    fn odyssey_set_knob(
        &mut self,
        player: Player,
        control: Control,
        position: u16,
    ) -> Result<(), StateError>;

    /// Press or release the RESET button of a player unit.
    ///
    /// # Errors
    ///
    /// Refuses a provisional machine.
    fn odyssey_set_reset(&mut self, player: Player, held: bool) -> Result<(), StateError>;

    /// Turn the SPEED knob of the console panel.
    ///
    /// # Errors
    ///
    /// Refuses a provisional machine.
    fn odyssey_set_speed(&mut self, position: u16) -> Result<(), StateError>;

    /// Turn the CENTER knob of the console panel.
    ///
    /// # Errors
    ///
    /// Refuses a provisional machine.
    fn odyssey_set_center(&mut self, position: u16) -> Result<(), StateError>;

    /// Pull the rifle's trigger with `light` in front of the barrel.
    /// Returns true when the shot counted.
    ///
    /// # Errors
    ///
    /// Refuses a provisional machine.
    fn odyssey_rifle_trigger(&mut self, light: u16) -> Result<bool, StateError>;

    /// Slide the rifle's pump, which readies the next shot.
    ///
    /// # Errors
    ///
    /// Refuses a provisional machine.
    fn odyssey_rifle_pump(&mut self) -> Result<(), StateError>;

    /// Run to an exclusive target, delivering the picture of the interval.
    fn run_odyssey_with_output<X: Exec>(
        &mut self,
        exec: &mut X,
        target: Time,
        recovery: &mut Slot<Machine>,
        output: &mut impl FrameSink,
    ) -> RunOutcome<<X::Obs as Observer>::Reason>
    where
        X::Obs: Rewind;

    /// The next vertical edge after the published cut, unless it lies beyond
    /// the last tick this board can represent.
    fn odyssey_field_target(&self) -> Option<FieldTarget>;

    /// Close the raster of a field that has been run to its target. A field
    /// entered part way, a gap or a short arena marks it incomplete.
    fn odyssey_finish_field<'a>(
        &self,
        field: FieldTarget,
        writer: FieldWriter<'a>,
    ) -> Option<Field<'a>>;

    /// Length of the state image of [`Self::odyssey_decode`], which is a
    /// positional checkpoint of the kernel.
    fn odyssey_positional_len(&self) -> usize;

    /// Replace the machine's state with an image of this build and launch.
    ///
    /// # Errors
    ///
    /// Refuses an image of another machine or an invalid one and leaves the
    /// machine alone.
    fn odyssey_decode(
        &mut self,
        input: &[u8],
        scratch: &mut Scratch<Machine>,
    ) -> Result<(), StateError>;

    /// Buffer length and directory entries of a state file.
    ///
    /// # Errors
    ///
    /// Returns the file codec's capacity or layout error.
    fn odyssey_file_requirements(
        &self,
        scratch: &mut Scratch<Machine>,
    ) -> Result<(usize, usize), file::Error>;

    /// Write a state file, with the session's own chunks, and return its length.
    ///
    /// # Errors
    ///
    /// Refuses a short buffer or a provisional machine.
    fn odyssey_save_file(
        &self,
        output: &mut [u8],
        scratch: &mut Scratch<Machine>,
        chunks: &[SessionChunk<'_>],
    ) -> Result<usize, file::Error>;

    /// Replace the machine's state with a state file.
    ///
    /// # Errors
    ///
    /// Refuses an incompatible or invalid state and leaves the machine alone.
    fn odyssey_load_file(
        &mut self,
        input: &[u8],
        scratch: &mut Scratch<Machine>,
        directory: &mut Directory,
    ) -> Result<LoadReport, file::Error>;
}

/// Change the board at the published cut.
fn change(system: &mut System<Odyssey>, act: impl FnOnce(&mut Board)) -> Result<(), StateError> {
    system.access(&KEY).admit(|machine| {
        act(&mut machine.board);
        Ok(())
    })
}

impl OdysseyExt for System<Odyssey> {
    fn odyssey_set_knob(
        &mut self,
        player: Player,
        control: Control,
        position: u16,
    ) -> Result<(), StateError> {
        change(self, |board| {
            control.turn(&mut board.players[player.index()], position);
        })
    }

    fn odyssey_set_reset(&mut self, player: Player, held: bool) -> Result<(), StateError> {
        change(self, |board| board.players[player.index()].reset = held)
    }

    fn odyssey_set_speed(&mut self, position: u16) -> Result<(), StateError> {
        change(self, |board| board.panel.speed = position)
    }

    fn odyssey_set_center(&mut self, position: u16) -> Result<(), StateError> {
        change(self, |board| board.panel.center = position)
    }

    fn odyssey_rifle_trigger(&mut self, light: u16) -> Result<bool, StateError> {
        let mut hit = false;
        change(self, |board| hit = board.rifle_trigger(light))?;
        Ok(hit)
    }

    fn odyssey_rifle_pump(&mut self) -> Result<(), StateError> {
        change(self, Board::rifle_pump)
    }

    fn run_odyssey_with_output<X: Exec>(
        &mut self,
        exec: &mut X,
        target: Time,
        recovery: &mut Slot<Machine>,
        output: &mut impl FrameSink,
    ) -> RunOutcome<<X::Obs as Observer>::Reason>
    where
        X::Obs: Rewind,
    {
        run::run_with_output(self, exec, target, recovery, output)
    }

    fn odyssey_field_target(&self) -> Option<FieldTarget> {
        output::field_target(self)
    }

    fn odyssey_finish_field<'a>(
        &self,
        field: FieldTarget,
        writer: FieldWriter<'a>,
    ) -> Option<Field<'a>> {
        output::finish_field(self, field, writer)
    }

    fn odyssey_positional_len(&self) -> usize {
        top_state::size_bound(self.state())
    }

    fn odyssey_decode(
        &mut self,
        input: &[u8],
        scratch: &mut Scratch<Machine>,
    ) -> Result<(), StateError> {
        self.access(&KEY)
            .replace_state(|state| top_state::decode(state, Form::Positional, input, scratch))
    }

    fn odyssey_file_requirements(
        &self,
        scratch: &mut Scratch<Machine>,
    ) -> Result<(usize, usize), file::Error> {
        self.machine()
            .params
            .with_file_identity(|id| file::buffer_requirements(self.state(), id, scratch))
    }

    fn odyssey_save_file(
        &self,
        output: &mut [u8],
        scratch: &mut Scratch<Machine>,
        chunks: &[SessionChunk<'_>],
    ) -> Result<usize, file::Error> {
        self.machine().params.with_file_identity(|id| {
            file::encode_with_session(self.state(), id, output, scratch, chunks)
        })
    }

    fn odyssey_load_file(
        &mut self,
        input: &[u8],
        scratch: &mut Scratch<Machine>,
        directory: &mut Directory,
    ) -> Result<LoadReport, file::Error> {
        let params = self.machine().params;
        params.with_file_identity(|id| {
            self.access(&KEY).replace_state(|state| {
                file::decode(state, id, input, scratch, directory, MediaPolicy::Require)
            })
        })
    }
}
