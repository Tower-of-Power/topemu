// SPDX-License-Identifier: MPL-2.0
//! Master board 703490: the modules, wired by the card in the slot.
//!
//! [`Board::step_line`] evaluates one scan line of the closed-form model
//! (plan decision D2) and moves the scan to the next line. Within a line
//! the order is fixed: control voltages, lit segments, coincidences,
//! flip-flops, crowbar, RESET, video. A latch that changes on a line takes
//! effect on the following line.
//!
//! 1. **No card, no power.** The board sends no signal. Knob positions and
//!    capacitor voltages stay as they were; the slow discharge of the two
//!    ball capacitors without power is not modelled.
//! 2. **English flip-flop.** The gate matrix drives it on the board: ball
//!    with player 1 on one input, ball with player 2 on the other. Which
//!    way each one sends the ball is U-4246. [`PLAYER1_HIT_DRIVES_HIGH`]
//!    holds the provisional answer.
//! 3. **English ownership.** The player who hit the ball last steers it
//!    (service manual 6500-7: the flip-flop changes "direction and control"
//!    together). The diode polarity that would confirm it is U-4245.
//! 4. **Ball flip-flop.** The card links coincidence outputs to its two
//!    inputs. Input A is taken to send the ball right, away from a wall at
//!    the left ([`BALL_INPUT_A_DRIVES_HIGH`]); provisional, U-4246.
//! 5. **RESET.** It releases the crowbar on every line it is held. Its
//!    path to the ball flip-flop, which is how a point is served, is not
//!    traced and is not modelled yet (U-4246).
//! 6. **Power-on.** The flip-flops come up in a state the caller supplies
//!    in [`PowerOn`]; on the console it may be either (U-4246).

use crate::{
    ball::BallDrive,
    card::{BallSource, LinkSet, Wiring, flag},
    controls::{ConsolePanel, PlayerUnit},
    logic::{Crowbar, FlipFlop, coincidence, coincidences},
    profile::{BoardParams, BoardRun},
    rifle::Rifle,
    spot::{SpotGenerator, SpotId},
    timing::{Beam, SyncTiming, VerticalLock, Window, rc_ticks},
    video::LineVideo,
};

/// Provisional polarity of the English flip-flop: a hit by player 1 drives
/// its output low, which lowers the ball's control voltage and sends the
/// ball to the right (U-4246).
pub const PLAYER1_HIT_DRIVES_HIGH: bool = false;

/// Provisional polarity of ball flip-flop input A (U-4246).
pub const BALL_INPUT_A_DRIVES_HIGH: bool = false;

/// Control voltage on VERT IN of the wall generator: the top of the
/// picture. The card can bias it (pins 10 and 16); that is U-4240.
const WALL_VERTICAL_MV: u16 = 4_000;

/// State the flip-flops take when a card switches the console on.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct PowerOn {
    pub english_high: bool,
    pub ball_high: bool,
}

/// What one scan line produced.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Line {
    /// Composite video of the line.
    pub video: LineVideo,
    /// Every coincidence among the lit segments, as a
    /// [`coincidence`] mask, whether or not the card routes it anywhere.
    pub touching: u8,
    /// The next line opens a new field.
    pub new_field: bool,
}

/// The master board with everything plugged into it.
#[derive(Clone, Copy, Debug, Eq, PartialEq, top_state::Pod)]
pub struct Board {
    #[id(1)]
    pub run: BoardRun,
    #[id(2)]
    pub timing: SyncTiming,
    #[id(3)]
    pub beam: Beam,
    /// Indexed by [`SpotId`].
    #[id(4)]
    pub spots: [SpotGenerator; 4],
    #[id(5)]
    pub ball: BallDrive,
    #[id(6)]
    pub english: FlipFlop,
    #[id(7)]
    pub ball_flip_flop: FlipFlop,
    #[id(8)]
    pub crowbar: Crowbar,
    #[id(9)]
    pub players: [PlayerUnit; 2],
    #[id(10)]
    pub panel: ConsolePanel,
    /// The card in the slot, or [`LinkSet::EMPTY`].
    #[id(11)]
    pub links: LinkSet,
    #[id(12)]
    pub rifle: Rifle,
}

impl Board {
    /// A board of the given run with no card in the slot. Returns `None`
    /// for a run whose parameters do not exist yet.
    #[must_use]
    pub fn new(run: BoardRun, lock: VerticalLock) -> Option<Self> {
        let trimmers = run.params()?.trimmers;
        let sized = |width_ticks, height_ticks| SpotGenerator {
            h_control_mv: 0,
            v_control_mv: 0,
            width_ticks,
            height_ticks,
        };
        let player = sized(trimmers.player_width, trimmers.player_height);
        Some(Self {
            run,
            timing: SyncTiming::nominal(lock),
            beam: Beam::COLD,
            spots: [
                player,
                player,
                sized(trimmers.ball_width, trimmers.ball_height),
                sized(trimmers.wall_width, trimmers.wall_height),
            ],
            ball: BallDrive::COLD,
            english: FlipFlop { high: false },
            ball_flip_flop: FlipFlop { high: false },
            crowbar: Crowbar { latched: false },
            players: [PlayerUnit::CENTRED; 2],
            panel: ConsolePanel::CENTRED,
            links: LinkSet::EMPTY,
            rifle: Rifle::DETACHED,
        })
    }

    /// Whether the state can be stepped: a run with parameters and sync
    /// periods the model accepts. A loaded state must pass this.
    #[must_use]
    pub fn is_valid(&self) -> bool {
        self.run.params().is_some() && self.timing.is_valid()
    }

    /// What the card in the slot does.
    #[must_use]
    pub fn wiring(&self) -> Wiring {
        self.links.wiring()
    }

    /// Put a card in the slot. This is the power switch: the latches take
    /// the supplied power-on state and the crowbar comes up released.
    pub fn insert(&mut self, links: LinkSet, power: PowerOn) {
        self.links = links;
        self.english.drive(power.english_high);
        self.ball_flip_flop.drive(power.ball_high);
        self.crowbar.release();
    }

    /// Take the card out. The console loses power.
    pub fn remove(&mut self) {
        self.links = LinkSet::EMPTY;
        self.crowbar.release();
    }

    /// Pull the rifle's trigger in front of `light`. Returns true when the
    /// shot fired the crowbar.
    pub fn rifle_trigger(&mut self, light: u16) -> bool {
        let wiring = self.wiring();
        let powered = wiring.powered && wiring.flags & flag::RIFLE_POWERED != 0;
        let hit = self.rifle.fires(powered, light);
        if hit {
            self.crowbar.fire();
        }
        hit
    }

    /// Slide the rifle's pump: its reset switch releases the crowbar.
    pub fn rifle_pump(&mut self) {
        if self.rifle.connected {
            self.crowbar.release();
        }
    }

    /// Evaluate the current scan line and move to the next one.
    pub fn step_line(&mut self) -> Line {
        let wiring = self.wiring();
        let line = self.beam.line(&self.timing);
        let mut segments = [Window::EMPTY; 4];
        let mut touching = 0;
        let mut video = LineVideo::NO_SIGNAL;

        if let (true, Some(params)) = (wiring.powered, self.run.params()) {
            self.drive_controls(&wiring, &params);

            let hidden = if self.crowbar.latched {
                wiring.crowbar_victims
            } else {
                0
            };
            for spot in SpotId::ALL {
                if wiring.spots_powered & spot.mask() != 0 && hidden & spot.mask() == 0 {
                    segments[spot.index()] = self.spots[spot.index()].segment(
                        self.beam.line_start,
                        self.beam.field_start,
                        &self.timing,
                    );
                }
            }

            touching = coincidences(&segments);
            self.latch(&wiring, touching);

            let [this_field, next_field] = self.beam.vertical_sync(&self.timing);
            let sync = [
                Window::new(line.start, line.start + self.timing.h_sync_width),
                this_field,
                next_field,
            ];
            video = LineVideo::compose(line, &sync, &segments);
        }

        let new_field = self.beam.advance(&self.timing);
        Line {
            video,
            touching,
            new_field,
        }
    }

    /// Set the control voltage of every spot generator for this line.
    fn drive_controls(&mut self, wiring: &Wiring, params: &BoardParams) {
        let dt = self.timing.line_ticks;
        let network = &params.network;
        let speed = self.panel.speed;

        for (spot, unit) in [SpotId::Player1, SpotId::Player2]
            .into_iter()
            .zip(self.players)
        {
            let generator = &mut self.spots[spot.index()];
            generator.h_control_mv = unit.horizontal_mv();
            generator.v_control_mv = unit.vertical_mv();
        }

        self.spots[SpotId::Wall.index()].h_control_mv = self.panel.wall_mv();
        self.spots[SpotId::Wall.index()].v_control_mv = WALL_VERTICAL_MV;

        let (target, tau) = match wiring.ball_source {
            BallSource::Open => (
                0,
                rc_ticks(
                    u64::from(network.shunt_ohms),
                    u64::from(network.horizontal_uf),
                ),
            ),
            BallSource::EnglishFlipFlop => (
                network.horizontal_target(self.english.high, speed),
                network.horizontal_tau(speed),
            ),
            BallSource::BallFlipFlop => (
                network.horizontal_target(self.ball_flip_flop.high, speed),
                network.horizontal_tau(speed),
            ),
        };
        self.ball.horizontal.step(target, dt, tau);

        let owner = self.english_owner();
        self.ball
            .vertical
            .step(self.players[owner].english_mv(), dt, network.vertical_tau());

        let ball = &mut self.spots[SpotId::Ball.index()];
        ball.h_control_mv = self.ball.horizontal.millivolts();
        ball.v_control_mv = self.ball.vertical.millivolts();
    }

    /// Index of the player whose ENGLISH control is live: the one who hit
    /// the ball last (U-4245).
    #[must_use]
    pub fn english_owner(&self) -> usize {
        usize::from(self.english.high != PLAYER1_HIT_DRIVES_HIGH)
    }

    /// Apply the coincidences of a line to the flip-flops and the crowbar.
    fn latch(&mut self, wiring: &Wiring, touching: u8) {
        let matrix = touching & wiring.matrix_inputs;

        if matrix & coincidence::BALL_PLAYER1 != 0 {
            self.english.drive(PLAYER1_HIT_DRIVES_HIGH);
        }
        if matrix & coincidence::BALL_PLAYER2 != 0 {
            self.english.drive(!PLAYER1_HIT_DRIVES_HIGH);
        }

        if matrix & wiring.ball_flip_flop_a != 0 {
            self.ball_flip_flop.drive(BALL_INPUT_A_DRIVES_HIGH);
        }
        if matrix & wiring.ball_flip_flop_b != 0 {
            self.ball_flip_flop.drive(!BALL_INPUT_A_DRIVES_HIGH);
        }

        // The two players touching reaches the crowbar without the matrix.
        let sources = matrix | (touching & coincidence::PLAYERS);
        if sources & wiring.crowbar_triggers != 0 {
            self.crowbar.fire();
        }
        if self.players.iter().any(|unit| unit.reset) {
            self.crowbar.release();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{Board, PowerOn};
    use crate::{
        card::Card,
        logic::coincidence,
        profile::BoardRun,
        spot::SpotId,
        timing::{LOCKED_LINES, VerticalLock},
        video::{Level, LineVideo},
    };

    fn board(card: Card) -> Board {
        let mut board = Board::new(BoardRun::BlakRun2, VerticalLock::Locked).unwrap();
        board.insert(card.links(), PowerOn::default());
        board
    }

    #[test]
    fn runs_without_parameters_refuse_to_start() {
        assert!(Board::new(BoardRun::Bk12, VerticalLock::Locked).is_none());
        assert!(board(Card::Card1).is_valid());
    }

    #[test]
    fn no_card_sends_no_signal_and_a_card_sends_sync() {
        let mut off = Board::new(BoardRun::BlakRun2, VerticalLock::Locked).unwrap();
        assert!(off.step_line().video.edges().is_empty());

        let mut on = board(Card::Card2);
        let first = on.step_line();
        assert_eq!(first.video.edges()[0].level, Level::Sync);
        let mut fields = 0;
        for _ in 0..LOCKED_LINES {
            fields += u32::from(on.step_line().new_field);
        }
        assert_eq!(fields, 1);
    }

    #[test]
    fn vertical_sync_starts_on_its_tick_in_both_profiles() {
        for lock in [VerticalLock::Locked, VerticalLock::Free] {
            let mut board = Board::new(BoardRun::BlakRun2, lock).unwrap();
            board.insert(Card::Card2.links(), PowerOn::default());
            let timing = board.timing;
            let level_at = |video: &LineVideo, offset: u64| {
                let edges = video.edges();
                edges.iter().rfind(|e| e.offset <= offset).unwrap().level
            };
            let mut checked = 0;
            for _ in 0..12 * LOCKED_LINES {
                let start = board.beam.line_start;
                let video = board.step_line().video;
                let end = start + timing.line_ticks;
                let field = start / timing.field_ticks * timing.field_ticks;
                // The ticks around every vertical edge near this line, and
                // a sample of the rest.
                let edges = [
                    field,
                    field + timing.v_sync_width,
                    field + timing.field_ticks,
                ];
                let around = edges
                    .into_iter()
                    .flat_map(|edge| edge.saturating_sub(1)..=edge + 1)
                    .filter(|at| (start..end).contains(at));
                checked += around.clone().count();
                for at in around.chain((start..end).step_by(97)) {
                    let vertical = at % timing.field_ticks < timing.v_sync_width;
                    let horizontal = at - start < timing.h_sync_width;
                    assert_eq!(
                        level_at(&video, at - start) == Level::Sync,
                        vertical || horizontal,
                        "{lock:?} tick {at}"
                    );
                }
            }
            assert!(checked >= 11 * 6);
        }
    }

    #[test]
    fn touching_players_extinguish_player_two_until_reset() {
        // Both units centred: the two player spots coincide on the chase
        // card, whose links fire the crowbar and name player 2 its victim.
        let mut board = board(Card::Card4);
        let mut touched = false;
        for _ in 0..LOCKED_LINES {
            touched |= board.step_line().touching & coincidence::PLAYERS != 0;
        }
        assert!(touched);
        assert!(board.crowbar.latched);
        assert_eq!(board.wiring().crowbar_victims, SpotId::Player2.mask());

        board.players[1].reset = true;
        board.step_line();
        assert!(!board.crowbar.latched);
    }
}
