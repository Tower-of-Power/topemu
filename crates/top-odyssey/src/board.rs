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
//! 2. **English flip-flop.** The board wires it to the gate matrix: ball
//!    with player 1 pulses matrix pin 9 and drives it low, which sends the
//!    ball right; ball with player 2 pulses matrix pin 1 and drives it
//!    high, which sends the ball left (6500-9, 6500-10).
//! 3. **English ownership.** Four germanium diodes put one ENGLISH control
//!    across the flip-flop's supply: player 2's while the output is high,
//!    player 1's while it is low. The player who hit the ball last steers
//!    it.
//! 4. **RESET serves.** The button grounds a flip-flop input. Player 1's
//!    holds the English flip-flop low, player 2's holds it high, so the
//!    ball leaves from the side of the player who pressed. On the cards
//!    with the ball flip-flop, player 1's RESET sends the ball to the wall
//!    and player 2's sends it to the right ([`crate::card`]).
//! 5. **RESET and the crowbar.** A transistor shorts the thyristor while
//!    the button is held. It pulls down the same line, so the extinguished
//!    spots stay dark until the button is let go.
//! 6. **Wall.** It is lit from top to bottom unless the card puts the
//!    120 kΩ of pin 10 in its height network. Then it starts where the
//!    printed 2.7 V on VERT IN puts it, in the lower half of the picture.
//! 7. **Power-on.** The flip-flops come up in a state the caller supplies
//!    in [`PowerOn`]; on the console it may be either (U-4246).

use crate::{
    ball::BallDrive,
    card::{BallSource, LinkSet, Wiring, flag},
    controls::{ConsolePanel, PlayerUnit},
    logic::{Crowbar, FlipFlop, Inputs, coincidence, coincidences, last_contact},
    profile::{BoardParams, BoardRun},
    rifle::Rifle,
    spot::{SpotGenerator, SpotId},
    timing::{Beam, SyncTiming, VerticalLock, Window, rc_ticks},
    video::LineVideo,
};

/// Control voltage on VERT IN of the wall generator, as printed (6500-9).
/// It places the short wall; the full one does not depend on it.
const WALL_VERTICAL_MV: u16 = 2_700;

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

            let held = self.players.iter().any(|unit| unit.reset);
            let hidden = if self.crowbar.latched || held {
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
            self.latch(&wiring, &segments);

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
        self.spots[SpotId::Wall.index()].height_ticks =
            if wiring.flags & flag::WALL_HEIGHT_BIAS != 0 {
                params.trimmers.wall_short_height
            } else {
                params.trimmers.wall_height
            };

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
    /// the ball last, or served it.
    #[must_use]
    pub fn english_owner(&self) -> usize {
        usize::from(self.english.high)
    }

    /// Apply one line of coincidences and RESET contacts to the flip-flops
    /// and the crowbar.
    fn latch(&mut self, wiring: &Wiring, segments: &[Window; 4]) {
        let [reset1, reset2] = self.players.map(|unit| unit.reset);
        let mut resetting = 0;
        for (held, spot) in [(reset1, SpotId::Player1), (reset2, SpotId::Player2)] {
            if held {
                resetting |= spot.mask();
            }
        }
        let pulse = |mask| last_contact(segments, mask & wiring.matrix_inputs);

        self.english.settle(Inputs {
            pulse_high: pulse(coincidence::BALL_PLAYER2),
            pulse_low: pulse(coincidence::BALL_PLAYER1),
            hold_high: reset2,
            hold_low: reset1,
        });
        self.ball_flip_flop.settle(Inputs {
            pulse_high: pulse(wiring.ball_pulse_high),
            pulse_low: pulse(wiring.ball_pulse_low),
            hold_high: resetting & wiring.ball_reset_high != 0,
            hold_low: resetting & wiring.ball_reset_low != 0,
        });

        if last_contact(segments, wiring.crowbar_triggers).is_some() {
            self.crowbar.fire();
        }
        if reset1 || reset2 {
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

        // While the button is down the crowbar is released but the spot
        // stays dark; it returns when the button is let go. The players are
        // moved apart first, so that nothing fires it again.
        board.players[0].horizontal = 0;
        board.players[1].reset = true;
        let bright = |board: &mut Board| {
            (0..LOCKED_LINES)
                .map(|_| board.step_line().video)
                .filter(|video| {
                    video
                        .edges()
                        .iter()
                        .filter(|e| e.level == Level::Spot)
                        .count()
                        == 2
                })
                .count()
        };
        assert_eq!(bright(&mut board), 0);
        assert!(!board.crowbar.latched);
        board.players[1].reset = false;
        assert!(bright(&mut board) > 0);
        assert!(!board.crowbar.latched);
    }

    /// Run fields and count how often `direction` changes.
    fn turns(board: &mut Board, fields: u64, direction: fn(&Board) -> bool) -> u32 {
        let mut turns = 0;
        let mut before = direction(board);
        for _ in 0..fields * LOCKED_LINES {
            board.step_line();
            let now = direction(board);
            turns += u32::from(now != before);
            before = now;
        }
        turns
    }

    /// Two players facing each other with everything at one height, the
    /// ball settled at the end of its travel.
    fn ready(card: Card) -> Board {
        let mut board = board(card);
        board.panel.speed = 0;
        for (unit, horizontal) in board.players.iter_mut().zip([14_564, 50_972]) {
            unit.horizontal = horizontal;
            unit.vertical = u16::MAX / 2;
            unit.english = 34_492;
        }
        assert_eq!(board.players[0].vertical_mv().abs_diff(3_000), 0);
        assert!(board.players[0].english_mv().abs_diff(3_000) < 3);
        for _ in 0..180 * LOCKED_LINES {
            board.step_line();
        }
        board
    }

    #[test]
    fn a_served_ball_is_returned_from_side_to_side() {
        let mut board = ready(Card::Card1);
        // The ball waits at the right. Player 2 serves to the left.
        assert!(!board.english.high);
        board.players[1].reset = true;
        board.step_line();
        assert!(board.english.high);
        assert_eq!(board.english_owner(), 1);
        board.players[1].reset = false;
        assert!(turns(&mut board, 300, |b| b.english.high) >= 4);
        // Nobody returns it: one more turn at most, then it stays away.
        board.players[0].vertical = 0;
        board.players[1].vertical = 0;
        turns(&mut board, 60, |b| b.english.high);
        assert_eq!(turns(&mut board, 120, |b| b.english.high), 0);
        // Player 1's button sends it right.
        board.players[0].reset = true;
        board.step_line();
        assert!(!board.english.high);
        assert_eq!(board.english_owner(), 0);
    }

    #[test]
    fn the_wall_returns_a_ball_served_at_it() {
        let mut board = ready(Card::Card8);
        // Both players stand at the right of the wall.
        board.panel.center = 20_000;
        board.players[0].horizontal = 50_972;
        assert!(!board.ball_flip_flop.high);
        board.players[0].reset = true;
        board.step_line();
        assert!(board.ball_flip_flop.high);
        board.players[0].reset = false;
        assert!(turns(&mut board, 300, |b| b.ball_flip_flop.high) >= 4);
    }

    #[test]
    fn the_wall_is_whole_or_in_the_lower_half() {
        for (card, whole) in [
            (Card::Card1, true),
            (Card::Card8, true),
            (Card::Card7, false),
        ] {
            let mut board = board(card);
            board.step_line();
            let wall = board.spots[SpotId::Wall.index()];
            let window = wall.v_window(0, &board.timing);
            assert_eq!(window.start == 0, whole);
            assert_eq!(window.end, board.timing.field_ticks);
            assert!(whole || window.start > board.timing.field_ticks / 2);
        }
    }
}
