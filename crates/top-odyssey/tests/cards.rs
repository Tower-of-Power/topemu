// SPDX-License-Identifier: MPL-2.0
//! Card acceptance: one test per group of facts in
//! `docs/research/odyssey/cards.md`. The numbers in the test comments are
//! the line numbers of that sheet.
//!
//! What is lit, and where, is read from the video edges, as a camera on the
//! screen would read it. No test looks at a flip-flop or at the crowbar.

use top_odyssey::{
    board::{Board, PowerOn},
    card::Card,
    logic::coincidence,
    profile::BoardRun,
    rifle::Rifle,
    spot::SpotId,
    timing::{LOCKED_LINES, VerticalLock},
    video::Level,
};

const P1: usize = SpotId::Player1.index();
const P2: usize = SpotId::Player2.index();
const BALL: usize = SpotId::Ball.index();
const WALL: usize = SpotId::Wall.index();

/// Cards whose ball the English flip-flop drives.
const ENGLISH_CARDS: [Card; 5] = [
    Card::Card1,
    Card::Card3,
    Card::Card5,
    Card::Card7,
    Card::Card10,
];
const WALL_CARDS: [Card; 2] = [Card::Card8, Card::Card11];

/// Column between the right edge and the wall of card 1, in ticks.
const MIDDLE: u64 = 7_500;

/// ENGLISH setting that puts the ball at half height on BLAK, and one that
/// puts it well above.
const HALF_HEIGHT: u16 = 25_180;
const HIGH: u16 = 41_400;

/// Fields after which a glide has settled.
const LONG: u64 = 420;

/// Where a spot is in the picture: ticks from the start of the line, and
/// the first and last line.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
struct Seen {
    x: u64,
    top: u64,
    bottom: u64,
}

struct Scene {
    board: Board,
}

impl Scene {
    /// Player 1 in the left half, player 2 in the right half, both at half
    /// height; the ball sent to the right, where it waits off the picture.
    fn new(card: Card) -> Self {
        Self::on(BoardRun::BlakRun2, HALF_HEIGHT, card)
    }

    /// The same on another board run. `english` is the setting that puts
    /// the ball at half height there.
    fn on(run: BoardRun, english: u16, card: Card) -> Self {
        let mut board = Board::new(run, VerticalLock::Locked).unwrap();
        board.insert(card.links(), PowerOn::default());
        board.panel.speed = 0;
        for (unit, horizontal) in board.players.iter_mut().zip([14_564, 50_972]) {
            unit.horizontal = horizontal;
            unit.vertical = u16::MAX / 2;
            unit.english = english;
        }
        let mut scene = Self { board };
        let sends_right = usize::from(WALL_CARDS.contains(&card));
        scene.board.players[sends_right].reset = true;
        scene.run(120);
        scene.board.players[sends_right].reset = false;
        scene.run(LONG);
        scene
    }

    /// Run whole fields and collect every contact between lit spots.
    fn run(&mut self, fields: u64) -> u8 {
        (0..fields * LOCKED_LINES).fold(0, |all, _| all | self.board.step_line().touching)
    }

    /// Press and release RESET of one player.
    fn reset(&mut self, player: usize) {
        self.board.players[player].reset = true;
        self.board.step_line();
        self.board.players[player].reset = false;
    }

    /// Put both players at the top, out of the ball's way.
    fn clear_the_way(&mut self) {
        for unit in &mut self.board.players {
            unit.vertical = 0;
        }
        self.run(60);
    }

    /// Read one field of video. A bright stretch belongs to the spot whose
    /// column it starts in, so the spots must stand apart. The first line of
    /// a spot may start late: its vertical pulse opens inside the line.
    fn look(&mut self) -> [Option<Seen>; 4] {
        while !self.board.step_line().new_field {}
        let curves = self.board.run.params().unwrap().curves;
        let mut seen = [None; 4];
        for row in 0..LOCKED_LINES {
            let line = self.board.step_line();
            for edge in line.video.edges() {
                if edge.level != Level::Spot {
                    continue;
                }
                // An exact start wins: a dark spot may stand in the way.
                let column = |spot: &SpotId| {
                    self.board.spots[spot.index()].h_window(0, &self.board.timing, &curves)
                };
                let spot = SpotId::ALL
                    .into_iter()
                    .find(|spot| column(spot).start == edge.offset)
                    .or_else(|| {
                        SpotId::ALL
                            .into_iter()
                            .find(|spot| column(spot).contains(edge.offset))
                    });
                let place: &mut Option<Seen> = &mut seen[spot.expect("a known spot").index()];
                let top = place.map_or(row, |s| s.top);
                *place = Some(Seen {
                    x: place.map_or(edge.offset, |s| s.x.min(edge.offset)),
                    top,
                    bottom: row,
                });
            }
        }
        seen
    }

    /// What stands still in the picture: everything but the ball.
    fn still(&mut self) -> [bool; 4] {
        let mut lit = self.look().map(|spot| spot.is_some());
        lit[BALL] = false;
        lit
    }

    /// Every place where the ball shows during `fields` looks.
    fn flight(&mut self, fields: u64) -> Vec<Seen> {
        (0..fields).filter_map(|_| self.look()[BALL]).collect()
    }

    /// The player whose RESET sends the ball to the left.
    fn server(&self) -> usize {
        let wall = WALL_CARDS.iter().any(|c| c.links() == self.board.links);
        if wall { P1 } else { P2 }
    }

    /// Serve to the left and wait until the ball is in the middle.
    fn serve_to_the_middle(&mut self) -> Seen {
        self.reset(self.server());
        for _ in 0..LONG {
            if let Some(ball) = self.look()[BALL]
                && ball.x < MIDDLE
            {
                return ball;
            }
        }
        panic!("the ball never reached the middle");
    }

    fn see(&mut self, spot: usize) -> Seen {
        self.look()[spot].expect("the spot is lit")
    }
}

/// What stands still on each card.
fn sheet_still(card: Card) -> [bool; 4] {
    let mut lit = sheet_lit(card);
    lit[BALL] = false;
    lit
}

/// Which spots the sheet says each card lights: 1.1 to 12.1.
fn sheet_lit(card: Card) -> [bool; 4] {
    match card {
        Card::Card1 | Card::Card7 | Card::Card8 | Card::Card11 => [true; 4],
        Card::Card3 | Card::Card5 | Card::Card10 => [true, true, true, false],
        Card::Card2 | Card::Card4 | Card::Card12 => [true, true, false, false],
        Card::Card6 | Card::Card9 => [false, true, false, false],
    }
}

#[test]
fn no_card_gives_no_signal() {
    // A.1
    let mut board = Board::new(BoardRun::BlakRun2, VerticalLock::Locked).unwrap();
    for _ in 0..LOCKED_LINES {
        assert!(board.step_line().video.edges().is_empty());
    }
}

#[test]
fn every_card_lights_the_spots_on_the_sheet() {
    // A.2 and the first line of each card
    for (run, english, card) in [(BoardRun::BlakRun2, HALF_HEIGHT), (BoardRun::Bk12, 45_900)]
        .into_iter()
        .flat_map(|(run, english)| Card::ALL.map(|card| (run, english, card)))
    {
        let mut scene = Scene::on(run, english, card);
        scene.clear_the_way();
        let mut lit = scene.still();
        let server = scene.server();
        scene.reset(server);
        lit[BALL] = !scene.flight(60).is_empty();
        assert_eq!(lit, sheet_lit(card), "{run:?} {card:?}");
    }
}

#[test]
fn players_that_meet_and_part() {
    // 1.3, 2.2, 4.2, 12.3 and A.4
    for card in Card::ALL {
        let mut scene = Scene::new(card);
        let home = scene.board.players[P2].horizontal;
        scene.board.players[P2].horizontal = scene.board.players[P1].horizontal;
        scene.run(LONG);
        scene.board.players[P2].horizontal = home;
        scene.run(LONG);

        let mut expected = sheet_still(card);
        let goes_dark = matches!(card, Card::Card4 | Card::Card12);
        expected[P2] = !goes_dark;
        assert_eq!(scene.still(), expected, "{card:?}");

        if goes_dark {
            scene.board.players[P1].reset = true;
            scene.run(2);
            assert!(
                !scene.still()[P2],
                "{card:?}: dark while the button is held"
            );
            scene.board.players[P1].reset = false;
            assert!(scene.still()[P2], "{card:?}: back when it is let go");
        }
    }
}

#[test]
fn a_player_turns_the_ball_and_the_wall_does_not() {
    // E.1 to E.5
    for card in ENGLISH_CARDS {
        // Nobody in the way: the ball crosses to the left, also past the
        // wall of card 1, and leaves. On card 7 it flies above the wall.
        let mut scene = Scene::new(card);
        scene.clear_the_way();
        scene.reset(P2);
        let path = scene.flight(LONG);
        assert!(path.is_sorted_by_key(|ball| u64::MAX - ball.x), "{card:?}");
        assert!(path.last().unwrap().x < 2_500, "{card:?}");
        assert!(scene.flight(LONG).is_empty(), "{card:?}: it stays away");
        // Player 1's button brings it back to the right.
        scene.reset(P1);
        let path = scene.flight(LONG);
        assert!(path.is_sorted_by_key(|ball| ball.x), "{card:?}");
        assert!(path.last().unwrap().x > 8_000, "{card:?}");

        // Player 1 in the way sends it back.
        scene.board.players[P1].vertical = u16::MAX / 2;
        scene.run(60);
        scene.reset(P2);
        let path = scene.flight(LONG);
        let nearest = path.iter().map(|ball| ball.x).min().unwrap();
        assert!(nearest > 2_500, "{card:?}: {nearest}");
        assert!(path.last().unwrap().x > 8_000, "{card:?}");
    }
}

#[test]
fn english_belongs_to_the_last_player_on_the_ball() {
    // E.1 to E.3, 8.6
    for card in ENGLISH_CARDS.into_iter().chain(WALL_CARDS) {
        let mut scene = Scene::new(card);
        scene.board.panel.speed = u16::MAX;
        scene.clear_the_way();
        // Player 1 steers higher than player 2, both above the short wall.
        scene.board.players[P1].english = HIGH;
        scene.board.players[P2].english = HALF_HEIGHT;
        let server = scene.server();
        let outbound = scene.serve_to_the_middle();
        scene.reset(1 - server);
        let sent_back = *scene.flight(LONG).last().unwrap();
        let [first, second] = if server == P1 {
            [outbound, sent_back]
        } else {
            [sent_back, outbound]
        };
        assert!(
            first.top + 20 < second.top,
            "{card:?}: {first:?} {second:?}"
        );
    }
}

#[test]
fn card_1_wall_is_full_and_follows_center() {
    // 1.2
    let mut scene = Scene::new(Card::Card1);
    let wall = scene.see(WALL);
    // The picture starts after the vertical sync, about 16 lines.
    assert!(
        wall.top <= 17 && wall.bottom == LOCKED_LINES - 1,
        "{wall:?}"
    );
    scene.board.panel.center = 25_000;
    assert!(scene.see(WALL).x < wall.x);
    scene.board.panel.center = 40_000;
    assert!(scene.see(WALL).x > wall.x);
}

#[test]
fn cards_3_and_7_follow_english_a_little_faster() {
    // 3.2, 7.4
    let climbed = |card| {
        let mut scene = Scene::new(card);
        // The wall at the far left, so that the ball does not hide behind it.
        scene.board.panel.center = 0;
        scene.board.panel.speed = u16::MAX;
        scene.clear_the_way();
        let before = scene.serve_to_the_middle().top;
        for unit in &mut scene.board.players {
            unit.english = HIGH;
        }
        scene.run(20);
        before - scene.see(BALL).top
    };
    let slow = climbed(Card::Card1);
    assert!(slow > 0);
    for card in [Card::Card3, Card::Card7] {
        let fast = climbed(card);
        assert!(fast >= slow && fast * 2 < slow * 3, "{fast} {slow}");
    }
}

#[test]
fn card_5_ball_and_player_2_go_dark_together() {
    // 5.2, 5.3
    let mut scene = Scene::new(Card::Card5);
    scene.reset(P2);
    assert!(scene.run(60) & coincidence::BALL_PLAYER2 != 0);
    assert_eq!(scene.still(), [true, false, false, false]);
    assert!(scene.flight(60).is_empty());

    let mut scene = Scene::new(Card::Card5);
    scene.board.players[P2].vertical = 0;
    scene.run(60);
    scene.reset(P2);
    let path = scene.flight(LONG);
    let nearest = path.iter().map(|ball| ball.x).min().unwrap();
    assert!(nearest > 2_500 && path.last().unwrap().x > 8_000);
    assert_eq!(scene.still(), sheet_still(Card::Card5));
}

#[test]
fn cards_6_and_12_make_player_2_glide() {
    // 6.2, 12.2, against A.3
    for card in Card::ALL {
        let mut scene = Scene::new(card);
        let before = scene.see(P2);
        // Short of the column where the ball waits.
        scene.board.players[P2].horizontal = 56_000;
        scene.board.players[P2].vertical = u16::MAX;
        scene.run(36);
        let soon = scene.see(P2);
        scene.run(LONG);
        let end = scene.see(P2);
        let share = |now: u64, from: u64, to: u64| (now - from) * 100 / (to - from);
        let across = share(soon.x, before.x, end.x);
        let down = share(soon.top, before.top, end.top);
        if matches!(card, Card::Card6 | Card::Card12) {
            assert!((25..85).contains(&across), "{card:?}: {across}");
            assert!((25..90).contains(&down), "{card:?}: {down}");
        } else {
            assert!(across >= 97 && down >= 97, "{card:?}: {across} {down}");
        }
    }
}

#[test]
fn card_6_resets_throw_player_2_to_the_corner_or_the_side() {
    // 6.3, 6.4
    for (player, falls) in [(P1, true), (P2, false)] {
        let mut scene = Scene::new(Card::Card6);
        let before = scene.see(P2);
        scene.reset(player);
        // It leaves the picture and comes back from the right.
        assert_eq!(scene.look()[P2], None);
        let back = (0..LONG).find_map(|_| scene.look()[P2]).unwrap();
        assert!(back.x > before.x);
        assert_eq!(back.top > before.top + 20, falls, "{back:?} {before:?}");
        scene.run(LONG);
        let after = scene.see(P2);
        assert!(after.x.abs_diff(before.x) < 100, "{after:?} {before:?}");
        assert!(after.top.abs_diff(before.top) <= 2, "{after:?} {before:?}");
    }
}

#[test]
fn card_7_short_wall_swallows_a_low_ball() {
    // 7.2, 7.3
    let mut scene = Scene::new(Card::Card7);
    let wall = scene.see(WALL);
    assert!(wall.top > LOCKED_LINES / 2, "{wall:?}");

    for (english, dark) in [(HALF_HEIGHT, false), (12_500, true)] {
        let mut scene = Scene::new(Card::Card7);
        scene.clear_the_way();
        for unit in &mut scene.board.players {
            unit.english = english;
        }
        scene.run(LONG);
        scene.reset(P2);
        let last = *scene.flight(LONG).last().unwrap();
        assert_eq!(last.x > wall.x, dark, "{english}: {last:?} {wall:?}");
        assert_eq!(scene.still(), sheet_still(Card::Card7));
        // RESET lights it again.
        scene.reset(P1);
        assert!(!scene.flight(60).is_empty());
    }
}

#[test]
fn cards_8_and_11_play_the_ball_against_the_wall() {
    // 8.2 to 8.5, 11.1
    let plain = Scene::new(Card::Card1).see(WALL).x;
    for card in WALL_CARDS {
        let mut scene = Scene::new(card);
        assert!(scene.see(WALL).x < plain, "{card:?}");

        // Served to the wall, it comes back and nobody meets it.
        scene.clear_the_way();
        scene.reset(P1);
        let path = scene.flight(LONG);
        let nearest = path.iter().map(|ball| ball.x).min().unwrap();
        assert!(nearest < 3_000, "{card:?}: {nearest}");
        assert!(path.last().unwrap().x > 8_000, "{card:?}");
        assert!(scene.flight(60).is_empty(), "{card:?}: it stays away");

        // Either player returns it: it never settles at the right.
        for player in [P1, P2] {
            let mut scene = Scene::new(card);
            scene.clear_the_way();
            scene.board.players[player].vertical = u16::MAX / 2;
            scene.run(60);
            scene.reset(P1);
            scene.run(LONG);
            let later = scene.run(LONG);
            let contact = [coincidence::BALL_PLAYER1, coincidence::BALL_PLAYER2][player];
            assert!(later & contact != 0, "{card:?} {player}");
            assert!(later & coincidence::BALL_WALL != 0, "{card:?} {player}");
        }
    }
}

#[test]
fn card_11_pulls_the_ball_down_while_reset_is_held() {
    // 11.2
    for (card, falls) in [(Card::Card8, false), (Card::Card11, true)] {
        let mut scene = Scene::new(card);
        scene.board.panel.speed = u16::MAX;
        scene.clear_the_way();
        let before = scene.serve_to_the_middle().top;
        scene.board.players[P2].reset = true;
        scene.run(5);
        assert_eq!(scene.see(BALL).top > before + 40, falls, "{card:?}");
    }
}

#[test]
fn cards_9_and_10_give_the_rifle_a_target() {
    // 9.2, 10.2
    for card in Card::ALL {
        let mut scene = Scene::new(card);
        scene.board.rifle = Rifle::CONNECTED;
        scene.board.panel.speed = u16::MAX;
        scene.clear_the_way();
        let has_ball = sheet_lit(card)[BALL];
        if has_ball {
            scene.serve_to_the_middle();
        }
        assert!(!scene.board.rifle_trigger(0), "{card:?}: no light");
        let hit = scene.board.rifle_trigger(u16::MAX);
        let mut expected = sheet_lit(card);
        match card {
            Card::Card9 => expected[P2] = false,
            Card::Card10 => expected[BALL] = false,
            _ => {}
        }
        let lit = scene.look().map(|spot| spot.is_some());
        assert_eq!(lit, expected, "{card:?}");
        if expected != sheet_lit(card) {
            assert!(hit, "{card:?}");
            scene.board.rifle_pump();
        }
        let lit = scene.look().map(|spot| spot.is_some());
        assert_eq!(lit, sheet_lit(card), "{card:?}");
    }
}
