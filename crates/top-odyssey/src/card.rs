// SPDX-License-Identifier: MPL-2.0
//! Game cards: link sets over the 44-contact connector J2.
//!
//! A game card is a printed board with no components. It links connector
//! pins, and those links are the whole "program". The twelve link sets are
//! printed on the service manual schematics as "game card
//! interconnections" (6500-8 for cards 1 to 10, 6500-11 for cards 1 to 12)
//! and were checked against real cards by the maintained FAQ (§9.2).
//!
//! 1. Every card links 2 and 4, battery to regulator: the card is the
//!    power switch (6500-2).
//! 2. The BLAK sheet omits 21-23 on card 4; the BK12 sheet and the FAQ have
//!    it. This table has it.
//! 3. Card 11 was never sold. It is card 8 with one more link (38-40).
//! 4. What a card does is derived here from the links and from what each
//!    pin carries (plan decision D7). Only some pins carry a printed label;
//!    the rest were followed line by line across the BLAK sheets (6500-8 to
//!    6500-10) and wait for a continuity test on a real board (U-4240).
//!    Pins 1, 7 and 43 are printed as not connected on BLAK.
//! 5. A gate matrix input and the crowbar node are the free ends of diode
//!    AND gates: joining two of them ANDs their conditions. That is how
//!    cards 4 and 12 detect the two players touching (33-37-39), and how
//!    card 5 fires the crowbar on ball with player 2 (31-33-39).
//! 6. RESET has contacts that are open at rest and ground a line while the
//!    button is held. Two of them set the English flip-flop on the board.
//!    The others end at pins 9 (player 1), 15 (player 2) and 38 (both), and
//!    do what the card links them to.
//! 7. A custom link set is allowed: [`LinkSet::from_nets`]. What it asks
//!    for and [`Wiring`] cannot say is reported in [`flag`], not guessed. A
//!    powered matrix input left open is one such case: with no diode to
//!    pull it down it would read as always lit. No printed card has one.

use crate::{logic::coincidence, spot::SpotId};

/// Contacts of connector J2, numbered 1 to 44. Odd numbers are on the face
/// of the card that shows its number (FAQ §9.2).
pub const PIN_COUNT: u8 = 44;

/// Most separate nets a link set can hold. The largest card has eight.
pub const MAX_NETS: usize = 8;

/// Connector pins with an established function.
///
/// "Labelled" pins carry a printed label on the schematic. The others were
/// followed on the BLAK sheets.
pub mod pin {
    /// Battery positive (labelled).
    pub const BATTERY: u8 = 2;
    /// Regulator input (labelled).
    pub const REGULATOR_IN: u8 = 4;
    /// Regulated supply (labelled).
    pub const SUPPLY: u8 = 6;
    /// Supply of the player 1 generator (read from the scan).
    pub const PLAYER1_SUPPLY: u8 = 8;
    /// 47 µF to ground (labelled).
    pub const GLIDE_VERTICAL: u8 = 3;
    /// Vertical control of player 2 (read from the scan).
    pub const PLAYER2_VERTICAL: u8 = 5;
    /// RESET contact of player 1, to ground while held (read from the scan).
    pub const RESET_PLAYER1: u8 = 9;
    /// Wall height resistor, 120 kΩ: supply here makes the wall short
    /// (read from the scan).
    pub const WALL_HEIGHT_BIAS: u8 = 10;
    /// Wall horizontal position bias (read from the scan).
    pub const WALL_POSITION_BIAS: u8 = 12;
    /// Supply of the wall generator (read from the scan).
    pub const WALL_SUPPLY: u8 = 14;
    /// Second wall width resistor, 820 kΩ, beside the factory trimmer
    /// (read from the scan).
    pub const WALL_WIDTH_BIAS: u8 = 16;
    /// Pull-up into the crowbar coincidence node (read from the scan).
    pub const CROWBAR_PULL_UP: u8 = 18;
    /// Supply of the ball generator (read from the scan).
    pub const BALL_SUPPLY: u8 = 20;
    /// Supply of the gate matrix (read from the scan).
    pub const MATRIX_SUPPLY: u8 = 22;
    /// Supply of the rifle at the accessory socket (read from the scan).
    pub const RIFLE_SUPPLY: u8 = 24;
    /// Ball flip-flop module pin 5: a pulse drives the output low and the
    /// ball to the right (read from the scan).
    pub const BALL_FLIP_FLOP_LOW: u8 = 11;
    /// Ball-and-wall coincidence output of the gate matrix (read from the
    /// scan).
    pub const BALL_WALL_OUT: u8 = 13;
    /// Ball-and-either-player coincidence output of the gate matrix, and
    /// the RESET contact of player 2 to ground (read from the scan).
    pub const BALL_PLAYER_OUT: u8 = 15;
    /// Ball flip-flop module pin 3: a pulse drives the output high and the
    /// ball to the left (read from the scan).
    pub const BALL_FLIP_FLOP_HIGH: u8 = 17;
    /// Disable input of the player 1 generator (read from the scan).
    pub const PLAYER1_DISABLE: u8 = 19;
    /// Disable input of the player 2 generator (labelled).
    pub const PLAYER2_DISABLE: u8 = 21;
    /// 100 µF to ground (labelled).
    pub const GLIDE_HORIZONTAL: u8 = 26;
    /// Horizontal control of player 2 (read from the scan).
    pub const PLAYER2_HORIZONTAL: u8 = 28;
    /// Crowbar thyristor anode, the "extinguish" line (read from the scan).
    pub const CROWBAR_ANODE: u8 = 23;
    /// Disable input of the ball generator (labelled).
    pub const BALL_DISABLE: u8 = 25;
    /// Second crowbar gate input (read from the scan).
    pub const CROWBAR_GATE: u8 = 27;
    /// English flip-flop output (labelled).
    pub const ENGLISH_OUT: u8 = 30;
    /// Gate matrix input for player 2 (labelled).
    pub const MATRIX_PLAYER2_IN: u8 = 31;
    /// Crowbar coincidence node (read from the scan).
    pub const CROWBAR_NODE: u8 = 33;
    /// Ball horizontal drive input, through the SPEED network (labelled).
    pub const BALL_DRIVE_IN: u8 = 34;
    /// Gate matrix input for player 1 (labelled).
    pub const MATRIX_PLAYER1_IN: u8 = 35;
    /// Ball flip-flop output (labelled).
    pub const BALL_FLIP_FLOP_OUT: u8 = 36;
    /// RESET contact of both players, to ground while held (read from the
    /// scan).
    pub const RESET_EITHER: u8 = 38;
    /// Player 1 video at the summer (read from the scan).
    pub const PLAYER1_VIDEO: u8 = 37;
    /// Player 2 video at the summer (read from the scan).
    pub const PLAYER2_VIDEO: u8 = 39;
    /// Foot of the 4.7 kΩ on the ball's vertical node (read from the scan).
    pub const BALL_PULL: u8 = 40;
    /// Wiper line of both ENGLISH controls (read from the scan).
    pub const ENGLISH_WIPER: u8 = 42;
    /// Second resistor from the wiper line to the ball (read from the
    /// scan).
    pub const ENGLISH_SECOND: u8 = 44;
}

const fn bit(pin: u8) -> u64 {
    assert!(pin != 0 && pin <= PIN_COUNT);
    1 << pin
}

const fn net(pins: &[u8]) -> u64 {
    let mut mask = 0;
    let mut i = 0;
    while i < pins.len() {
        mask |= bit(pins[i]);
        i += 1;
    }
    mask
}

const fn link_set<const N: usize>(nets: [&[u8]; N]) -> LinkSet {
    assert!(N <= MAX_NETS);
    let mut out = [0; MAX_NETS];
    let mut i = 0;
    while i < N {
        out[i] = net(nets[i]);
        i += 1;
    }
    LinkSet { nets: out }
}

/// The links of one card: up to [`MAX_NETS`] groups of joined pins. Bit `n`
/// of a net is pin `n`; unused entries are zero.
#[derive(Clone, Copy, Debug, Eq, PartialEq, top_state::Pod)]
pub struct LinkSet {
    #[id(1)]
    nets: [u64; MAX_NETS],
}

impl LinkSet {
    /// No card in the slot: nothing is linked and the console has no power.
    pub const EMPTY: Self = Self {
        nets: [0; MAX_NETS],
    };

    /// A custom card. Returns `None` when a pin number is outside 1 to 44,
    /// when a pin appears in two nets, or when a net has fewer than two
    /// pins.
    #[must_use]
    pub fn from_nets(nets: [u64; MAX_NETS]) -> Option<Self> {
        let valid: u64 = ((1 << PIN_COUNT) - 1) << 1;
        let mut seen = 0;
        for mask in nets {
            if mask == 0 {
                continue;
            }
            if mask & !valid != 0 || mask & seen != 0 || mask.count_ones() < 2 {
                return None;
            }
            seen |= mask;
        }
        Some(Self { nets })
    }

    /// The same links with the nets in one fixed order. Two cards that join
    /// the same pins have equal canonical forms.
    #[must_use]
    pub fn canonical(mut self) -> Self {
        self.nets.sort_unstable_by(|a, b| b.cmp(a));
        self
    }

    /// The nets as pin masks.
    #[must_use]
    pub const fn nets(&self) -> &[u64; MAX_NETS] {
        &self.nets
    }

    /// Every pin joined to `pin`, itself included.
    #[must_use]
    pub fn net_of(&self, pin: u8) -> u64 {
        let own = if (1..=PIN_COUNT).contains(&pin) {
            1 << pin
        } else {
            0
        };
        self.nets
            .iter()
            .copied()
            .find(|mask| mask & own != 0)
            .unwrap_or(own)
    }

    /// Whether the card joins the two pins.
    #[must_use]
    pub fn linked(&self, a: u8, b: u8) -> bool {
        a != b && (1..=PIN_COUNT).contains(&b) && self.net_of(a) & (1 << b) != 0
    }

    /// Whether a console with these links gives the rifle its supply. Without
    /// it a shot does nothing.
    #[must_use]
    pub fn powers_rifle(&self) -> bool {
        self.wiring().flags & flag::RIFLE_POWERED != 0
    }

    /// What the links do, as far as the pin functions are established.
    #[must_use]
    pub fn wiring(&self) -> Wiring {
        let powered = self.linked(pin::BATTERY, pin::REGULATOR_IN);
        let mut wiring = Wiring {
            powered,
            ..Wiring::OFF
        };
        if !powered {
            return wiring;
        }

        // Player 2's generator is wired to the supply on the board.
        wiring.spots_powered = SpotId::Player2.mask();
        for (supply, spot) in [
            (pin::PLAYER1_SUPPLY, SpotId::Player1.mask()),
            (pin::WALL_SUPPLY, SpotId::Wall.mask()),
            (pin::BALL_SUPPLY, SpotId::Ball.mask()),
        ] {
            if self.linked(pin::SUPPLY, supply) {
                wiring.spots_powered |= spot;
            }
        }
        for (supply, mask) in [
            (pin::MATRIX_SUPPLY, flag::MATRIX_POWERED),
            (pin::RIFLE_SUPPLY, flag::RIFLE_POWERED),
            (pin::WALL_HEIGHT_BIAS, flag::WALL_HEIGHT_BIAS),
            (pin::WALL_POSITION_BIAS, flag::WALL_POSITION_BIAS),
            (pin::WALL_WIDTH_BIAS, flag::WALL_WIDTH_BIAS),
        ] {
            if self.linked(pin::SUPPLY, supply) {
                wiring.flags |= mask;
            }
        }

        if self.linked(pin::ENGLISH_OUT, pin::BALL_DRIVE_IN) {
            wiring.ball_source = BallSource::EnglishFlipFlop;
        } else if self.linked(pin::BALL_FLIP_FLOP_OUT, pin::BALL_DRIVE_IN) {
            wiring.ball_source = BallSource::BallFlipFlop;
        }

        // The gate matrix sees a player only when the card links that
        // player's video to its input. The wall input is wired on the board.
        if wiring.flags & flag::MATRIX_POWERED != 0 {
            wiring.matrix_inputs = coincidence::BALL_WALL;
            if self.linked(pin::PLAYER1_VIDEO, pin::MATRIX_PLAYER1_IN) {
                wiring.matrix_inputs |= coincidence::BALL_PLAYER1;
            }
            if self.linked(pin::PLAYER2_VIDEO, pin::MATRIX_PLAYER2_IN) {
                wiring.matrix_inputs |= coincidence::BALL_PLAYER2;
            }
        }

        for (disable, victim) in [
            (pin::PLAYER1_DISABLE, SpotId::Player1.mask()),
            (pin::PLAYER2_DISABLE, SpotId::Player2.mask()),
            (pin::BALL_DISABLE, SpotId::Ball.mask()),
        ] {
            if self.linked(pin::CROWBAR_ANODE, disable) {
                wiring.crowbar_victims |= victim;
            }
        }

        wiring.crowbar_triggers = self.pulses_on(pin::CROWBAR_GATE, wiring.matrix_inputs)
            | self.crowbar_node(&mut wiring);

        wiring.ball_pulse_low = self.pulses_on(pin::BALL_FLIP_FLOP_LOW, wiring.matrix_inputs);
        wiring.ball_pulse_high = self.pulses_on(pin::BALL_FLIP_FLOP_HIGH, wiring.matrix_inputs);
        // Grounding one input lets the other side of the module take over.
        wiring.ball_reset_high = self.resets_on(pin::BALL_FLIP_FLOP_LOW);
        wiring.ball_reset_low = self.resets_on(pin::BALL_FLIP_FLOP_HIGH);

        for (a, b, mask) in [
            (
                pin::ENGLISH_WIPER,
                pin::ENGLISH_SECOND,
                flag::ENGLISH_SECOND,
            ),
            (
                pin::PLAYER2_HORIZONTAL,
                pin::GLIDE_HORIZONTAL,
                flag::GLIDE_HORIZONTAL,
            ),
            (
                pin::PLAYER2_VERTICAL,
                pin::GLIDE_VERTICAL,
                flag::GLIDE_VERTICAL,
            ),
        ] {
            if self.linked(a, b) {
                wiring.flags |= mask;
            }
        }
        wiring.ball_pull = self.resets_on(pin::BALL_PULL);
        wiring.ground_horizontal = self.resets_on(pin::PLAYER2_HORIZONTAL);
        wiring.ground_vertical = self.resets_on(pin::PLAYER2_VERTICAL);
        wiring
    }

    /// Coincidences whose gate matrix output the card joins to `input`.
    fn pulses_on(&self, input: u8, available: u8) -> u8 {
        let mut mask = 0;
        if self.linked(input, pin::BALL_WALL_OUT) {
            mask |= coincidence::BALL_WALL;
        }
        if self.linked(input, pin::BALL_PLAYER_OUT) {
            mask |= coincidence::BALL_PLAYER;
        }
        mask & available
    }

    /// Spot mask of the players whose RESET grounds `input`.
    fn resets_on(&self, input: u8) -> u8 {
        let player1 = SpotId::Player1.mask();
        let player2 = SpotId::Player2.mask();
        [
            (pin::RESET_PLAYER1, player1),
            (pin::BALL_PLAYER_OUT, player2),
            (pin::RESET_EITHER, player1 | player2),
        ]
        .into_iter()
        .filter(|&(contact, _)| self.linked(input, contact))
        .fold(0, |players, (_, mask)| players | mask)
    }

    /// The coincidence that raises the crowbar node. The node is high while
    /// every signal joined to it is high.
    fn crowbar_node(&self, wiring: &mut Wiring) -> u8 {
        let node = self.net_of(pin::CROWBAR_NODE);
        let joins = |pins: &[u8]| pins.iter().all(|&pin| node & bit(pin) != 0);
        // Pull-ups: the card can bring the supply through pin 18, and a
        // gate matrix input brings the one of its own gate, with the ball.
        let pulled_up = self.linked(pin::SUPPLY, pin::CROWBAR_PULL_UP);
        let matrix = wiring.flags & flag::MATRIX_POWERED != 0;
        let gate1 = matrix && joins(&[pin::MATRIX_PLAYER1_IN]);
        let gate2 = matrix && joins(&[pin::MATRIX_PLAYER2_IN]);
        let players = [pin::PLAYER1_VIDEO, pin::PLAYER2_VIDEO].map(|video| joins(&[video]));

        match (gate1, gate2, players) {
            (false, false, [true, true]) if pulled_up => coincidence::PLAYERS,
            (true, false, [true, false]) => coincidence::BALL_PLAYER1,
            (false, true, [false, true]) => coincidence::BALL_PLAYER2,
            // Nothing can raise the node.
            (false, false, _) if !pulled_up => 0,
            _ => {
                wiring.flags |= flag::CROWBAR_NODE_UNRESOLVED;
                0
            }
        }
    }
}

impl Default for LinkSet {
    fn default() -> Self {
        Self::EMPTY
    }
}

/// What drives the ball's horizontal capacitor.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum BallSource {
    /// Pin 34 is open: the capacitor discharges through 33 kΩ.
    #[default]
    Open,
    /// Link 30-34: the English flip-flop (player hits).
    EnglishFlipFlop,
    /// Link 34-36: the ball flip-flop (wall bounce).
    BallFlipFlop,
}

/// Bits of [`Wiring::flags`].
pub mod flag {
    /// The gate matrix has supply.
    pub const MATRIX_POWERED: u16 = 1 << 0;
    /// The rifle has supply.
    pub const RIFLE_POWERED: u16 = 1 << 1;
    /// Pin 10 is on the supply net: the wall is short.
    pub const WALL_HEIGHT_BIAS: u16 = 1 << 2;
    /// Pin 12 is on the supply net: 39 kΩ more into the wall's position
    /// divider, which moves it to the left.
    pub const WALL_POSITION_BIAS: u16 = 1 << 3;
    /// Pin 16 is on the supply net: 820 kΩ (BK12: 270 kΩ) beside the wall's
    /// width network, a slightly thinner wall.
    pub const WALL_WIDTH_BIAS: u16 = 1 << 4;
    /// A custom card joins the crowbar node to something that is not one
    /// coincidence. No trigger is derived from it.
    pub const CROWBAR_NODE_UNRESOLVED: u16 = 1 << 5;
    /// Link 42-44: a second resistor beside R9, and the ball's height follows
    /// ENGLISH a little faster.
    pub const ENGLISH_SECOND: u16 = 1 << 6;
    /// Link 26-28: player 2 glides along the line.
    pub const GLIDE_HORIZONTAL: u16 = 1 << 7;
    /// Link 3-5: player 2 glides up and down.
    pub const GLIDE_VERTICAL: u16 = 1 << 8;
}

/// The effect of a link set, derived by [`LinkSet::wiring`].
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Wiring {
    /// Battery reaches the regulator.
    pub powered: bool,
    /// Spot mask of the generators with supply.
    pub spots_powered: u8,
    /// Source of the ball's horizontal drive.
    pub ball_source: BallSource,
    /// Coincidence mask the gate matrix can detect.
    pub matrix_inputs: u8,
    /// Coincidence mask that fires the crowbar.
    pub crowbar_triggers: u8,
    /// Spot mask the latched crowbar extinguishes.
    pub crowbar_victims: u8,
    /// Coincidence mask that drives the ball flip-flop high (ball left).
    pub ball_pulse_high: u8,
    /// Coincidence mask that drives the ball flip-flop low (ball right).
    pub ball_pulse_low: u8,
    /// Spot mask of the players whose RESET holds the ball flip-flop high.
    pub ball_reset_high: u8,
    /// Spot mask of the players whose RESET holds the ball flip-flop low.
    pub ball_reset_low: u8,
    /// Spot mask of the players whose RESET pulls the ball down.
    pub ball_pull: u8,
    /// Spot mask of the players whose RESET grounds player 2's horizontal
    /// control.
    pub ground_horizontal: u8,
    /// The same for the vertical control.
    pub ground_vertical: u8,
    /// Bits of [`flag`].
    pub flags: u16,
}

impl Wiring {
    /// No card: nothing has power.
    pub const OFF: Self = Self {
        powered: false,
        spots_powered: 0,
        ball_source: BallSource::Open,
        matrix_inputs: 0,
        crowbar_triggers: 0,
        crowbar_victims: 0,
        ball_pulse_high: 0,
        ball_pulse_low: 0,
        ball_reset_high: 0,
        ball_reset_low: 0,
        ball_pull: 0,
        ground_horizontal: 0,
        ground_vertical: 0,
        flags: 0,
    };
}

/// The twelve numbered cards.
#[derive(Clone, Copy, Debug, Eq, PartialEq, top_state::Pod)]
#[repr(u8)]
pub enum Card {
    Card1 = 1,
    Card2 = 2,
    Card3 = 3,
    Card4 = 4,
    Card5 = 5,
    Card6 = 6,
    Card7 = 7,
    Card8 = 8,
    Card9 = 9,
    Card10 = 10,
    Card11 = 11,
    Card12 = 12,
}

impl Card {
    pub const ALL: [Self; 12] = [
        Self::Card1,
        Self::Card2,
        Self::Card3,
        Self::Card4,
        Self::Card5,
        Self::Card6,
        Self::Card7,
        Self::Card8,
        Self::Card9,
        Self::Card10,
        Self::Card11,
        Self::Card12,
    ];

    /// The card with the printed number, 1 to 12.
    #[must_use]
    pub fn from_number(number: u8) -> Option<Self> {
        Self::ALL.into_iter().find(|card| card.number() == number)
    }

    /// The number printed on the card.
    #[must_use]
    pub const fn number(self) -> u8 {
        self as u8
    }

    /// The links of the card, as printed in the service manual.
    #[must_use]
    pub const fn links(self) -> LinkSet {
        match self {
            Self::Card1 => CARD_1,
            Self::Card2 => CARD_2,
            Self::Card3 => CARD_3,
            Self::Card4 => CARD_4,
            Self::Card5 => CARD_5,
            Self::Card6 => CARD_6,
            Self::Card7 => CARD_7,
            Self::Card8 => CARD_8,
            Self::Card9 => CARD_9,
            Self::Card10 => CARD_10,
            Self::Card11 => CARD_11,
            Self::Card12 => CARD_12,
        }
    }
}

const CARD_1: LinkSet = link_set([
    &[2, 4],
    &[6, 8, 14, 16, 20, 22],
    &[30, 34],
    &[31, 39],
    &[35, 37],
]);
const CARD_2: LinkSet = link_set([&[2, 4], &[6, 8]]);
const CARD_3: LinkSet = link_set([
    &[2, 4],
    &[6, 8, 10, 20, 22],
    &[30, 34],
    &[31, 39],
    &[35, 37],
    &[42, 44],
]);
const CARD_4: LinkSet = link_set([&[2, 4], &[6, 8, 18], &[21, 23], &[33, 37, 39]]);
const CARD_5: LinkSet = link_set([
    &[2, 4],
    &[6, 8, 10, 20, 22],
    &[21, 23, 25],
    &[30, 34],
    &[31, 33, 39],
    &[35, 37],
]);
const CARD_6: LinkSet = link_set([&[2, 4], &[3, 5, 9], &[26, 28, 38]]);
const CARD_7: LinkSet = link_set([
    &[2, 4],
    &[6, 8, 10, 14, 16, 20, 22],
    &[13, 27],
    &[23, 25],
    &[30, 34],
    &[31, 39],
    &[35, 37],
    &[42, 44],
]);
const CARD_8: LinkSet = link_set([
    &[2, 4],
    &[6, 8, 12, 14, 20, 22],
    &[9, 11, 13],
    &[15, 17],
    &[31, 39],
    &[34, 36],
    &[35, 37],
]);
const CARD_9: LinkSet = link_set([&[2, 4], &[6, 24], &[21, 23]]);
const CARD_10: LinkSet = link_set([
    &[2, 4],
    &[6, 8, 10, 20, 22, 24],
    &[23, 25],
    &[30, 34],
    &[31, 39],
    &[35, 37],
]);
const CARD_11: LinkSet = link_set([
    &[2, 4],
    &[6, 8, 12, 14, 20, 22],
    &[9, 11, 13],
    &[15, 17],
    &[31, 39],
    &[34, 36],
    &[35, 37],
    &[38, 40],
]);
const CARD_12: LinkSet = link_set([
    &[2, 4],
    &[3, 5, 7],
    &[6, 8, 18],
    &[21, 23],
    &[26, 28],
    &[33, 37, 39],
]);

#[cfg(test)]
mod tests {
    use super::{BallSource, Card, LinkSet, flag, pin};
    use crate::{logic::coincidence, spot::SpotId};

    #[test]
    fn every_card_is_the_power_switch_and_a_valid_link_set() {
        for card in Card::ALL {
            let links = card.links();
            assert!(links.linked(pin::BATTERY, pin::REGULATOR_IN));
            assert_eq!(LinkSet::from_nets(*links.nets()), Some(links));
            assert_eq!(Card::from_number(card.number()), Some(card));
            assert!(links.wiring().powered);
        }
        assert!(!LinkSet::EMPTY.wiring().powered);
        assert_eq!(Card::from_number(0), None);
        assert_eq!(Card::from_number(13), None);
    }

    #[test]
    fn the_wall_card_bounces_the_ball_and_reset_serves_it() {
        let player1 = SpotId::Player1.mask();
        let player2 = SpotId::Player2.mask();
        for card in Card::ALL {
            let wiring = card.links().wiring();
            let ball = [
                wiring.ball_pulse_high,
                wiring.ball_pulse_low,
                wiring.ball_reset_high,
                wiring.ball_reset_low,
            ];
            let expected = if matches!(card, Card::Card8 | Card::Card11) {
                [
                    coincidence::BALL_PLAYER,
                    coincidence::BALL_WALL,
                    player1,
                    player2,
                ]
            } else {
                [0; 4]
            };
            assert_eq!(ball, expected);
        }
    }

    #[test]
    fn links_to_capacitors_and_reset_contacts() {
        let player1 = SpotId::Player1.mask();
        let both = player1 | SpotId::Player2.mask();
        for card in Card::ALL {
            let wiring = card.links().wiring();
            let glide = flag::GLIDE_HORIZONTAL | flag::GLIDE_VERTICAL;
            let glides = matches!(card, Card::Card6 | Card::Card12);
            assert_eq!(wiring.flags & glide, if glides { glide } else { 0 });
            assert_eq!(
                wiring.flags & flag::ENGLISH_SECOND != 0,
                matches!(card, Card::Card3 | Card::Card7)
            );
            let grounds = (wiring.ground_horizontal, wiring.ground_vertical);
            let expected = if card == Card::Card6 {
                (both, player1)
            } else {
                (0, 0)
            };
            assert_eq!(grounds, expected);
            assert_eq!(
                wiring.ball_pull,
                if card == Card::Card11 { both } else { 0 }
            );
        }
    }

    #[test]
    fn a_custom_card_says_what_it_cannot_express() {
        let nets = |sets: &[&[u8]]| {
            let mut nets = [0; super::MAX_NETS];
            for (net, pins) in nets.iter_mut().zip(sets) {
                *net = super::net(pins);
            }
            LinkSet::from_nets(nets).unwrap().wiring()
        };
        // One player alone on the pulled-up node: high whenever it is lit.
        let lone = nets(&[&[2, 4], &[6, 18], &[33, 37]]);
        assert_ne!(lone.flags & flag::CROWBAR_NODE_UNRESOLVED, 0);
        assert_eq!(lone.crowbar_triggers, 0);
        // Without the pull-up the node never rises.
        let dead = nets(&[&[2, 4], &[33, 37, 39]]);
        assert_eq!(dead.flags & flag::CROWBAR_NODE_UNRESOLVED, 0);
        assert_eq!(dead.crowbar_triggers, 0);
        // The mirror image of card 5.
        let mirror = nets(&[&[2, 4], &[6, 8, 20, 22], &[33, 35, 37]]);
        assert_eq!(mirror.crowbar_triggers, coincidence::BALL_PLAYER1);
        // RESET of either player on the high input holds the ball low.
        let serve = nets(&[&[2, 4], &[17, 38]]);
        assert_eq!(
            serve.ball_reset_low,
            SpotId::Player1.mask() | SpotId::Player2.mask()
        );
    }

    #[test]
    fn labelled_pins_give_the_ball_source_of_each_card() {
        for card in Card::ALL {
            let expected = match card.number() {
                1 | 3 | 5 | 7 | 10 => BallSource::EnglishFlipFlop,
                8 | 11 => BallSource::BallFlipFlop,
                _ => BallSource::Open,
            };
            assert_eq!(card.links().wiring().ball_source, expected);
        }
    }

    #[test]
    fn crowbar_victims_follow_the_links_to_the_anode() {
        let player2 = SpotId::Player2.mask();
        let ball = SpotId::Ball.mask();
        for (number, victims) in [(4, player2), (5, player2 | ball), (7, ball), (9, player2)] {
            let card = Card::from_number(number).unwrap();
            assert_eq!(card.links().wiring().crowbar_victims, victims);
        }
        let net_card = Card::Card7.links().wiring();
        assert_eq!(net_card.crowbar_triggers, coincidence::BALL_WALL);
        let chase = Card::Card4.links().wiring();
        assert_eq!(chase.crowbar_triggers, coincidence::PLAYERS);
        let hunted = Card::Card5.links().wiring();
        assert_eq!(hunted.crowbar_triggers, coincidence::BALL_PLAYER2);
        for card in Card::ALL {
            let wiring = card.links().wiring();
            assert_eq!(wiring.flags & flag::CROWBAR_NODE_UNRESOLVED, 0);
            let short_wall = wiring.spots_powered & SpotId::Wall.mask() != 0
                && wiring.flags & flag::WALL_HEIGHT_BIAS != 0;
            assert_eq!(short_wall, card == Card::Card7);
            let rifle = matches!(card, Card::Card9 | Card::Card10);
            assert_eq!(card.links().powers_rifle(), rifle);
        }
    }
}
