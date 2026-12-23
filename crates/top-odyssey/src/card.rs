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
//!    the rest were read from the schematic scan and are marked below. A
//!    pin with no established function contributes nothing to [`Wiring`]
//!    (U-4240).
//! 5. A custom link set is allowed: [`LinkSet::from_nets`].

use crate::{logic::coincidence, spot::SpotId};

/// Contacts of connector J2, numbered 1 to 44. Odd numbers are on the face
/// of the card that shows its number (FAQ §9.2).
pub const PIN_COUNT: u8 = 44;

/// Most separate nets a link set can hold. The largest card has eight.
pub const MAX_NETS: usize = 8;

/// Connector pins with an established function.
///
/// "Labelled" pins carry a printed label on the schematic. The others were
/// read from the scan and wait for the net list of plan ticket R1.
pub mod pin {
    /// Battery positive (labelled).
    pub const BATTERY: u8 = 2;
    /// Regulator input (labelled).
    pub const REGULATOR_IN: u8 = 4;
    /// Regulated supply (labelled).
    pub const SUPPLY: u8 = 6;
    /// Supply of the player 1 generator (read from the scan).
    pub const PLAYER1_SUPPLY: u8 = 8;
    /// Wall height bias (read from the scan).
    pub const WALL_HEIGHT_BIAS: u8 = 10;
    /// Wall horizontal position bias (read from the scan).
    pub const WALL_POSITION_BIAS: u8 = 12;
    /// Supply of the wall generator (read from the scan).
    pub const WALL_SUPPLY: u8 = 14;
    /// Wall vertical bias (read from the scan).
    pub const WALL_VERTICAL_BIAS: u8 = 16;
    /// Pull-up into the crowbar coincidence node (read from the scan).
    pub const CROWBAR_PULL_UP: u8 = 18;
    /// Supply of the ball generator (read from the scan).
    pub const BALL_SUPPLY: u8 = 20;
    /// Supply of the gate matrix (read from the scan).
    pub const MATRIX_SUPPLY: u8 = 22;
    /// Supply of the rifle at the accessory socket (read from the scan).
    pub const RIFLE_SUPPLY: u8 = 24;
    /// Ball flip-flop input reached by the wall coincidence on the cards
    /// that bounce the ball (read from the scan, low confidence; U-4246).
    pub const BALL_FLIP_FLOP_IN_A: u8 = 11;
    /// Ball-and-wall coincidence output of the gate matrix (read from the
    /// scan).
    pub const BALL_WALL_OUT: u8 = 13;
    /// Ball-and-player coincidence output of the gate matrix (read from
    /// the scan, low confidence).
    pub const BALL_PLAYER_OUT: u8 = 15;
    /// The other ball flip-flop input (read from the scan, low confidence;
    /// U-4246).
    pub const BALL_FLIP_FLOP_IN_B: u8 = 17;
    /// Disable input of the player 1 generator (read from the scan).
    pub const PLAYER1_DISABLE: u8 = 19;
    /// Disable input of the player 2 generator (labelled).
    pub const PLAYER2_DISABLE: u8 = 21;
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
    /// Player 1 video at the summer (read from the scan).
    pub const PLAYER1_VIDEO: u8 = 37;
    /// Player 2 video at the summer (read from the scan).
    pub const PLAYER2_VIDEO: u8 = 39;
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
            (pin::WALL_VERTICAL_BIAS, flag::WALL_VERTICAL_BIAS),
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

        if self.linked(pin::CROWBAR_GATE, pin::BALL_WALL_OUT) {
            wiring.crowbar_triggers |= coincidence::BALL_WALL;
        }
        let node = self.net_of(pin::CROWBAR_NODE);
        let players = bit(pin::PLAYER1_VIDEO) | bit(pin::PLAYER2_VIDEO);
        if node & players == players {
            // Both player video signals on the pulled-up node: a diode AND.
            wiring.crowbar_triggers |= coincidence::PLAYERS;
        } else if node != bit(pin::CROWBAR_NODE) {
            // Card 5 joins the node to player 2's video and to the gate
            // matrix input. What fires the crowbar there is not settled.
            wiring.flags |= flag::CROWBAR_NODE_UNRESOLVED;
        }

        if self.linked(pin::BALL_FLIP_FLOP_IN_A, pin::BALL_WALL_OUT) {
            wiring.ball_flip_flop_a = coincidence::BALL_WALL;
        }
        if self.linked(pin::BALL_FLIP_FLOP_IN_B, pin::BALL_PLAYER_OUT) {
            wiring.ball_flip_flop_b = coincidence::BALL_PLAYER;
        }
        wiring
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
    pub const MATRIX_POWERED: u8 = 1 << 0;
    /// The rifle has supply.
    pub const RIFLE_POWERED: u8 = 1 << 1;
    /// Pin 10 is on the supply net (wall height; meaning U-4240).
    pub const WALL_HEIGHT_BIAS: u8 = 1 << 2;
    /// Pin 12 is on the supply net (wall position; meaning U-4240).
    pub const WALL_POSITION_BIAS: u8 = 1 << 3;
    /// Pin 16 is on the supply net (wall vertical bias; meaning U-4240).
    pub const WALL_VERTICAL_BIAS: u8 = 1 << 4;
    /// The crowbar node is linked in a way whose effect is not established
    /// (U-4247). No trigger is derived from it.
    pub const CROWBAR_NODE_UNRESOLVED: u8 = 1 << 5;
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
    /// Coincidence mask on ball flip-flop input A.
    pub ball_flip_flop_a: u8,
    /// Coincidence mask on ball flip-flop input B.
    pub ball_flip_flop_b: u8,
    /// Bits of [`flag`].
    pub flags: u8,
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
        ball_flip_flop_a: 0,
        ball_flip_flop_b: 0,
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
        let unresolved = Card::Card5.links().wiring();
        assert_ne!(unresolved.flags & flag::CROWBAR_NODE_UNRESOLVED, 0);
        assert_ne!(Card::Card9.links().wiring().flags & flag::RIFLE_POWERED, 0);
    }
}
