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
//!    voltage on VERT IN (2.7 V printed on BLAK) puts it, in the lower half of the picture.
//! 7. **Player controls.** Each position voltage sits on a capacitor. A
//!    glide link adds a large one to player 2's, and a RESET contact on the
//!    same net empties it at once: the spot jumps to the bottom right, or
//!    to the right, and glides back when the button is let go.
//! 8. **Power-on.** The flip-flops come up in a state the caller supplies
//!    in [`PowerOn`]; on the console it may be either (U-4246).

use crate::{
    ball::{BallDrive, Lag},
    card::{BallSource, LinkSet, Wiring, flag},
    controls::{ConsolePanel, ControlCircuit, PlayerUnit},
    logic::{Crowbar, FlipFlop, Inputs, coincidence, coincidences, last_contact},
    profile::{BoardParams, BoardRun},
    rifle::Rifle,
    spot::{SpotGenerator, SpotId},
    timing::{Beam, SyncTiming, VerticalLock, Window, rc_ticks},
    video::LineVideo,
};

/// Capacitors on the player controls, in tenths of a microfarad: C7 and C9,
/// C8 and C10, and the two a card can add to player 2 (C12, C2).
const HORIZONTAL_CAP: u64 = 100;
const VERTICAL_CAP: u64 = 47;
const GLIDE_HORIZONTAL_CAP: u64 = 1_000;
const GLIDE_VERTICAL_CAP: u64 = 470;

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

/// The capacitors on one player's position controls.
#[derive(Clone, Copy, Debug, Eq, PartialEq, top_state::Pod)]
pub struct Position {
    #[id(1)]
    pub horizontal: Lag,
    #[id(2)]
    pub vertical: Lag,
}

impl Position {
    pub const DISCHARGED: Self = Self {
        horizontal: Lag::DISCHARGED,
        vertical: Lag::DISCHARGED,
    };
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
    /// Voltages of the two players' position capacitors.
    #[id(13)]
    pub positions: [Position; 2],
}

impl Board {
    /// A board of the given run with no card in the slot. Returns `None`
    /// for a run whose parameters do not exist yet.
    #[must_use]
    pub fn new(run: BoardRun, lock: VerticalLock) -> Option<Self> {
        let params = run.params()?;
        let trimmers = params.trimmers;
        let sized = |width_ticks, height_ticks| SpotGenerator {
            h_control_mv: 0,
            v_control_mv: 0,
            width_ticks,
            height_ticks,
        };
        let player = |index: usize| sized(trimmers.player_width[index], trimmers.player_height);
        Some(Self {
            run,
            timing: run.timing(lock)?,
            beam: Beam::COLD,
            spots: [
                player(0),
                player(1),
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
            positions: [Position::DISCHARGED; 2],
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

    /// Move the rifle's trigger and pump to where the player holds them, with
    /// `light` in front of the barrel. Returns true when a shot fired the
    /// crowbar. A pump stroke in the same sample comes first.
    pub fn set_rifle(&mut self, trigger: bool, pump: bool, light: u16) -> bool {
        let before = self.rifle;
        if !before.connected {
            return false;
        }
        self.rifle = Rifle {
            trigger,
            pump,
            light,
            ..before
        };
        if pump && !before.pump {
            self.rifle_pump();
        }
        trigger && !before.trigger && self.rifle_trigger(light)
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
                        &params.curves,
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

        let resetting = self.resetting();
        self.drive_players(wiring, resetting, &params.controls);

        self.spots[SpotId::Wall.index()].h_control_mv =
            if wiring.flags & flag::WALL_POSITION_BIAS != 0 {
                self.panel
                    .shifted_wall_mv(params.supply_mv, &params.controls)
            } else {
                self.panel.wall_mv(&params.controls)
            };
        self.spots[SpotId::Wall.index()].v_control_mv = params.controls.wall_vertical_mv;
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

        let live = self.players[self.english_owner()];
        let (target, tau) = network.vertical(
            live.english_mv(&params.controls),
            live.english_ohms(&params.controls),
            wiring.flags & flag::ENGLISH_SECOND != 0,
            resetting & wiring.ball_pull != 0,
        );
        self.ball.vertical.step(target, dt, tau);

        self.size_spots();
        let ball = &mut self.spots[SpotId::Ball.index()];
        ball.h_control_mv = self.ball.horizontal.millivolts();
        ball.v_control_mv = self.ball.vertical.millivolts();
    }

    /// Set the lengths of the size one-shots that the card can change. They
    /// follow from the board run and the links alone.
    pub fn size_spots(&mut self) {
        let wiring = self.wiring();
        let Some(params) = self.run.params() else {
            return;
        };
        if !wiring.powered {
            return;
        }
        let linked = |mask| wiring.flags & mask != 0;
        let trimmers = &params.trimmers;
        let wall = &mut self.spots[SpotId::Wall.index()];
        wall.height_ticks = if linked(flag::WALL_HEIGHT_BIAS) {
            trimmers.wall_short_height
        } else {
            trimmers.wall_height
        };
        wall.width_ticks = if linked(flag::WALL_WIDTH_BIAS) {
            trimmers.wall_thin_width
        } else {
            trimmers.wall_width
        };
        let ball = &mut self.spots[SpotId::Ball.index()];
        (ball.width_ticks, ball.height_ticks) = if linked(flag::RIFLE_POWERED) {
            (trimmers.target_width, trimmers.target_height)
        } else {
            (trimmers.ball_width, trimmers.ball_height)
        };
    }

    /// Spot mask of the players holding RESET.
    fn resetting(&self) -> u8 {
        [SpotId::Player1, SpotId::Player2]
            .into_iter()
            .zip(self.players)
            .filter(|(_, unit)| unit.reset)
            .fold(0, |mask, (spot, _)| mask | spot.mask())
    }

    /// Move the two players' position voltages by one line.
    fn drive_players(&mut self, wiring: &Wiring, resetting: u8, circuit: &ControlCircuit) {
        let dt = self.timing.line_ticks;
        let extra = |mask, cap| if wiring.flags & mask != 0 { cap } else { 0 };
        let added = [
            (0, 0),
            (
                extra(flag::GLIDE_HORIZONTAL, GLIDE_HORIZONTAL_CAP),
                extra(flag::GLIDE_VERTICAL, GLIDE_VERTICAL_CAP),
            ),
        ];
        for (index, (across, down)) in added.into_iter().enumerate() {
            let unit = self.players[index];
            let position = &mut self.positions[index];
            let tau = |ohms, tenths| rc_ticks(ohms, tenths) / 10;
            position.horizontal.step(
                unit.horizontal_mv(circuit),
                dt,
                tau(
                    circuit.horizontal.wiper_ohms(unit.horizontal),
                    HORIZONTAL_CAP + across,
                ),
            );
            position.vertical.step(
                unit.vertical_mv(circuit),
                dt,
                tau(
                    circuit.vertical.wiper_ohms(unit.vertical),
                    VERTICAL_CAP + down,
                ),
            );
        }

        let glider = &mut self.positions[1];
        if resetting & wiring.ground_horizontal != 0 {
            glider.horizontal = Lag::DISCHARGED;
        }
        if resetting & wiring.ground_vertical != 0 {
            glider.vertical = Lag::DISCHARGED;
        }

        for (spot, position) in [SpotId::Player1, SpotId::Player2]
            .into_iter()
            .zip(self.positions)
        {
            let generator = &mut self.spots[spot.index()];
            generator.h_control_mv = position.horizontal.millivolts();
            generator.v_control_mv = position.vertical.millivolts();
        }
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
        let resetting = self.resetting();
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
        ball::Lag,
        card::Card,
        controls::ControlCircuit,
        logic::coincidence,
        profile::BoardRun,
        spot::SpotId,
        timing::{LOCKED_LINES, VerticalLock},
        video::{Level, LineVideo},
    };

    fn board(card: Card) -> Board {
        board_of(BoardRun::BlakRun2, card)
    }

    fn board_of(run: BoardRun, card: Card) -> Board {
        let mut board = Board::new(run, VerticalLock::Locked).unwrap();
        board.insert(card.links(), PowerOn::default());
        board
    }

    #[test]
    fn runs_without_parameters_refuse_to_start() {
        assert!(Board::new(BoardRun::Export50Hz, VerticalLock::Locked).is_none());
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
        // They come in from the corner while their capacitors charge.
        let mut touched = false;
        for _ in 0..60 * LOCKED_LINES {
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
        for _ in 0..60 {
            assert_eq!(bright(&mut board), 0);
        }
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
            unit.english = 25_180;
        }
        assert_eq!(board.players[0].vertical_mv(&ControlCircuit::BLAK), 3_000);
        // The ball waits at its height, so that nothing has to settle.
        board.ball.vertical = Lag::at(3_000);
        // Every capacitor starts empty, so all spots start in one corner and
        // touch. The button that sends the ball right is held meanwhile.
        let sends_right = usize::from(matches!(card, Card::Card8 | Card::Card11));
        board.players[sends_right].reset = true;
        run(&mut board, 120);
        board.players[sends_right].reset = false;
        run(&mut board, 60);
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
    fn a_ball_is_returned_on_bk12_too() {
        let mut board = board_of(BoardRun::Bk12, Card::Card1);
        for (unit, horizontal) in board.players.iter_mut().zip([14_564, 50_972]) {
            unit.horizontal = horizontal;
            unit.english = 45_900;
        }
        board.players[0].reset = true;
        run(&mut board, 120);
        board.players[0].reset = false;
        run(&mut board, 120);
        board.players[1].reset = true;
        board.step_line();
        board.players[1].reset = false;
        assert!(turns(&mut board, 300, |b| b.english.high) >= 4);
    }

    #[test]
    fn the_wall_returns_a_ball_served_at_it() {
        let mut board = ready(Card::Card8);
        // Both players stand at the right of the wall.
        board.players[0].horizontal = 50_972;
        assert!(!board.ball_flip_flop.high);
        board.players[0].reset = true;
        board.step_line();
        assert!(board.ball_flip_flop.high);
        board.players[0].reset = false;
        assert!(turns(&mut board, 300, |b| b.ball_flip_flop.high) >= 4);
    }

    fn run(board: &mut Board, fields: u64) {
        run_lines(board, fields * LOCKED_LINES);
    }

    #[test]
    fn a_spot_follows_its_knob_at_once_and_a_glider_slowly() {
        for (card, glides) in [
            (Card::Card2, false),
            (Card::Card6, true),
            (Card::Card12, true),
        ] {
            let mut board = board(card);
            run(&mut board, 900);
            let start = board.positions[1];
            assert!(start.horizontal.millivolts().abs_diff(2_700) <= 2);
            assert!(start.vertical.millivolts().abs_diff(3_000) <= 2);
            board.players[1].horizontal = 0;
            board.players[1].vertical = 0;
            run(&mut board, 30);
            let half_second = board.positions[1];
            let across = half_second.horizontal.millivolts() - 2_700;
            let down = half_second.vertical.millivolts() - 3_000;
            if glides {
                assert!((250..450).contains(&across), "{across}");
                assert!((400..700).contains(&down), "{down}");
            } else {
                assert!(across > 880 && down > 980);
            }
        }
    }

    #[test]
    fn reset_empties_the_glide_capacitors_the_card_links() {
        for (card, player, across, down) in [
            (Card::Card6, 0, true, true),
            (Card::Card6, 1, true, false),
            (Card::Card12, 0, false, false),
            (Card::Card12, 1, false, false),
        ] {
            let mut board = board(card);
            run(&mut board, 900);
            board.players[player].reset = true;
            board.step_line();
            let position = board.positions[1];
            assert_eq!(position.horizontal.millivolts() == 0, across);
            assert_eq!(position.vertical.millivolts() == 0, down);
            // It comes back after the button is let go.
            board.players[player].reset = false;
            run(&mut board, 900);
            assert!(board.positions[1].horizontal.millivolts() > 2_690);
        }
    }

    #[test]
    fn the_unsold_card_pulls_the_ball_down_while_reset_is_held() {
        for (card, falls) in [(Card::Card8, false), (Card::Card11, true)] {
            let mut board = ready(card);
            let before = board.ball.vertical.millivolts();
            board.players[1].reset = true;
            run(&mut board, 60);
            let after = board.ball.vertical.millivolts();
            assert_eq!(after < before / 2, falls);
        }
    }

    #[test]
    fn the_wall_card_puts_the_wall_on_the_left() {
        let wall = |card| {
            let mut board = board(card);
            board.step_line();
            board.spots[SpotId::Wall.index()].h_control_mv
        };
        assert!(wall(Card::Card8) > wall(Card::Card1) + 800);
    }

    #[test]
    fn each_run_sends_its_own_sync_and_sizes() {
        let mut widths = [0; 3];
        for (run, width) in [BoardRun::Blak1972Run1, BoardRun::BlakRun2, BoardRun::Bk12]
            .into_iter()
            .zip(&mut widths)
        {
            let mut board = board_of(run, Card::Card2);
            run_lines(&mut board, 100);
            let video = board.step_line().video;
            assert_eq!(video.edges()[0].level, Level::Sync);
            *width = video.edges()[1].offset;
        }
        assert!(widths[0] < widths[1] && widths[1] == widths[2]);

        for (card, larger) in [(Card::Card1, false), (Card::Card10, true)] {
            let mut board = board_of(BoardRun::Bk12, card);
            board.step_line();
            let [_, player, ball, _] = board.spots;
            assert_eq!(ball.height_ticks > player.height_ticks, larger);
            assert_eq!(ball.width_ticks > player.width_ticks, larger);
        }
    }

    fn run_lines(board: &mut Board, lines: u64) {
        for _ in 0..lines {
            board.step_line();
        }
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
            let window = wall.v_window(0, &board.timing, &board.run.params().unwrap().curves);
            assert_eq!(window.start == 0, whole);
            assert_eq!(window.end, board.timing.field_ticks);
            assert!(whole || window.start > board.timing.field_ticks / 2);
        }
    }
}
