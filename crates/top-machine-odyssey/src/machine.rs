// SPDX-License-Identifier: MPL-2.0
//! The console as a person sets it up, and its run through time.

use top_odyssey::{
    board::{Board, PowerOn},
    card::LinkSet,
    profile::BoardRun,
    rifle::Rifle,
    timing::VerticalLock,
    video::LineVideo,
};

use crate::input::{Control, Player};

/// How the console is set up before a card goes in.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Config {
    /// Which production run of the master board.
    pub run: BoardRun,
    /// Whether the vertical oscillator is taken as locked to the line
    /// count or as free-running (plan decision D5).
    pub lock: VerticalLock,
    /// Whether the rifle is plugged into the accessory jack.
    pub rifle: bool,
    /// State the two flip-flops take each time a card switches the
    /// console on.
    pub power: PowerOn,
}

impl Config {
    /// The console as sold, with nothing in the accessory jack.
    pub const STOCK: Self = Self {
        run: BoardRun::BlakRun2,
        lock: VerticalLock::Locked,
        rifle: false,
        power: PowerOn {
            english_high: false,
            ball_high: false,
        },
    };
}

/// Why a console could not be assembled.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum LaunchError {
    /// The board run has no parameters yet (U-4249).
    RunNotCharacterised(BoardRun),
}

/// Receiver of the composite video, one scan line at a time.
pub trait LineSink {
    /// One scan line. `raster` counts lines from the start of the field,
    /// `origin` is the tick at which the line began, and `video` holds the
    /// level changes as offsets from `origin`. A line with no edges means
    /// the console sent no signal.
    fn line(&mut self, raster: u32, origin: u64, video: &LineVideo);

    /// A field ended; the next line, starting at tick `at`, opens a new
    /// one.
    fn field(&mut self, at: u64) {
        let _ = at;
    }
}

/// The Odyssey with its player units, console panel and accessory jack.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Machine {
    board: Board,
    power: PowerOn,
}

impl Machine {
    /// Assemble a console with no card in the slot.
    ///
    /// # Errors
    ///
    /// Refuses a board run whose parameters do not exist yet.
    pub fn new(config: Config) -> Result<Self, LaunchError> {
        let mut board = Board::new(config.run, config.lock)
            .ok_or(LaunchError::RunNotCharacterised(config.run))?;
        if config.rifle {
            board.rifle = Rifle::CONNECTED;
        }
        Ok(Self {
            board,
            power: config.power,
        })
    }

    /// The board and everything on it. This is the whole machine state.
    #[must_use]
    pub const fn board(&self) -> &Board {
        &self.board
    }

    /// Tick at which the next scan line begins.
    #[must_use]
    pub const fn now(&self) -> u64 {
        self.board.beam.line_start
    }

    /// Put a card in the slot, which switches the console on.
    pub fn insert(&mut self, links: LinkSet) {
        self.board.insert(links, self.power);
    }

    /// Take the card out, which switches the console off.
    pub fn remove(&mut self) {
        self.board.remove();
    }

    /// Turn one knob of a player unit to an absolute position.
    pub fn set_knob(&mut self, player: Player, control: Control, position: u16) {
        control.turn(&mut self.board.players[player.index()], position);
    }

    /// Press or release the RESET button of a player unit.
    pub fn set_reset(&mut self, player: Player, held: bool) {
        self.board.players[player.index()].reset = held;
    }

    /// Turn the SPEED knob of the console panel.
    pub fn set_speed(&mut self, position: u16) {
        self.board.panel.speed = position;
    }

    /// Turn the CENTER knob of the console panel.
    pub fn set_center(&mut self, position: u16) {
        self.board.panel.center = position;
    }

    /// Pull the rifle's trigger with `light` in front of the barrel.
    /// Returns true when the shot counted.
    pub fn rifle_trigger(&mut self, light: u16) -> bool {
        self.board.rifle_trigger(light)
    }

    /// Slide the rifle's pump, which readies the next shot.
    pub fn rifle_pump(&mut self) {
        self.board.rifle_pump();
    }

    /// Run whole scan lines until the next line would begin at or after
    /// `target`, sending each to `sink`. Returns the number of fields that
    /// ended.
    pub fn run_until(&mut self, target: u64, sink: &mut (impl LineSink + ?Sized)) -> u32 {
        let mut fields = 0;
        while self.now() < target {
            let origin = self.now();
            let raster = self.board.beam.line_in_field;
            let line = self.board.step_line();
            sink.line(raster, origin, &line.video);
            if line.new_field {
                fields += 1;
                sink.field(self.now());
            }
        }
        fields
    }
}

#[cfg(test)]
mod tests {
    use top_odyssey::{
        card::Card,
        profile::BoardRun,
        timing::{LINE_TICKS, LOCKED_FIELD_TICKS, LOCKED_LINES},
        video::LineVideo,
    };

    use super::{Config, LaunchError, LineSink, Machine};
    use crate::input::{Control, Player};

    #[derive(Default)]
    struct Count {
        lines: u64,
        with_signal: u64,
        fields: u64,
    }

    impl LineSink for Count {
        fn line(&mut self, _: u32, origin: u64, video: &LineVideo) {
            assert_eq!(origin, self.lines * LINE_TICKS);
            self.lines += 1;
            self.with_signal += u64::from(!video.edges().is_empty());
        }

        fn field(&mut self, _: u64) {
            self.fields += 1;
        }
    }

    #[test]
    fn a_run_without_parameters_is_refused() {
        let config = Config {
            run: BoardRun::Export50Hz,
            ..Config::STOCK
        };
        assert_eq!(
            Machine::new(config),
            Err(LaunchError::RunNotCharacterised(BoardRun::Export50Hz))
        );
    }

    #[test]
    fn the_card_switches_the_signal_on() {
        let mut machine = Machine::new(Config::STOCK).unwrap();
        let mut off = Count::default();
        assert_eq!(machine.run_until(LOCKED_FIELD_TICKS, &mut off), 1);
        assert_eq!(
            (off.lines, off.with_signal, off.fields),
            (LOCKED_LINES, 0, 1)
        );

        let mut machine = Machine::new(Config::STOCK).unwrap();
        machine.insert(Card::Card1.links());
        let mut on = Count::default();
        assert_eq!(machine.run_until(LOCKED_FIELD_TICKS, &mut on), 1);
        assert_eq!(on.with_signal, LOCKED_LINES);
        assert_eq!(machine.now(), LOCKED_FIELD_TICKS);
    }

    #[test]
    fn a_target_inside_a_line_runs_the_whole_line() {
        let mut machine = Machine::new(Config::STOCK).unwrap();
        machine.run_until(1, &mut Count::default());
        assert_eq!(machine.now(), LINE_TICKS);
    }

    #[test]
    fn knobs_and_reset_reach_the_board() {
        let mut machine = Machine::new(Config::STOCK).unwrap();
        machine.set_knob(Player::Two, Control::English, 7);
        machine.set_reset(Player::One, true);
        machine.set_speed(9);
        assert_eq!(machine.board().players[1].english, 7);
        assert!(machine.board().players[0].reset);
        assert_eq!(machine.board().panel.speed, 9);
    }
}
