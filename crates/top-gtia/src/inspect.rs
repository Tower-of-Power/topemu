// SPDX-License-Identifier: MPL-2.0
//! Read-only inspection and the debug render's layer resolution.
//!
//! The debug render is an observation layer. [`Signals`] records what reached
//! the priority logic on one colour clock, and [`Signals::winner`] reruns that
//! logic (note 9) with hidden layers removed. The chip and its picture are
//! never changed.

use crate::priority::{self, Palette};

/// Registers, collision latches and input lines at the current cut.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct Inspection {
    /// `COLPM0..3`.
    pub player_colours: [u8; 4],
    /// `COLPF0..3`.
    pub playfield_colours: [u8; 4],
    /// `COLBK`.
    pub background: u8,
    pub player_x: [u8; 4],
    pub missile_x: [u8; 4],
    /// `SIZEPn` bits 1-0.
    pub player_size: [u8; 4],
    /// `SIZEM`.
    pub missile_sizes: u8,
    pub player_graphics: [u8; 4],
    pub missile_graphics: u8,
    pub prior: u8,
    pub vdelay: u8,
    pub gractl: u8,
    /// `M0PF..M3PF`.
    pub missile_playfield: [u8; 4],
    /// `P0PF..P3PF`.
    pub player_playfield: [u8; 4],
    /// `M0PL..M3PL`.
    pub missile_player: [u8; 4],
    /// `P0PL..P3PL`.
    pub player_player: [u8; 4],
    /// `TRIG0..3` as read, 1 = released.
    pub triggers: u8,
    pub console_latch: u8,
    pub console_lines: u8,
}

/// The width in colour clocks of a player or missile size field.
#[must_use]
pub const fn size_factor(size: u8) -> u8 {
    match size & 3 {
        1 => 2,
        3 => 4,
        _ => 1,
    }
}

/// One layer of the debug render.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Layer {
    Background,
    Playfield0,
    Playfield1,
    Playfield2,
    Playfield3,
    Player0,
    Player1,
    Player2,
    Player3,
    Missile0,
    Missile1,
    Missile2,
    Missile3,
    /// Data of GTIA modes 9 and 11, which carries no playfield signal.
    ModeData,
}

impl Layer {
    pub const COUNT: usize = 14;
    pub const ALL: [Self; Self::COUNT] = [
        Self::Background,
        Self::Playfield0,
        Self::Playfield1,
        Self::Playfield2,
        Self::Playfield3,
        Self::Player0,
        Self::Player1,
        Self::Player2,
        Self::Player3,
        Self::Missile0,
        Self::Missile1,
        Self::Missile2,
        Self::Missile3,
        Self::ModeData,
    ];
}

/// What reached the priority logic on one colour clock.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct Signals {
    /// Player pixel mask.
    pub players: u8,
    /// Missile pixel mask.
    pub missiles: u8,
    /// Playfield signal mask `PF0..PF3`.
    pub playfields: u8,
    pub prior: u8,
    /// Nonzero data in GTIA mode 9 or 11.
    pub mode_data: bool,
    pub blank: bool,
}

impl Signals {
    #[must_use]
    pub const fn pack(self) -> u32 {
        (self.players & 15) as u32
            | ((self.missiles & 15) as u32) << 4
            | ((self.playfields & 15) as u32) << 8
            | (self.prior as u32) << 12
            | (self.mode_data as u32) << 20
            | (self.blank as u32) << 21
    }

    #[must_use]
    pub const fn unpack(word: u32) -> Self {
        let [low, ..] = word.to_le_bytes();
        let [_, high, ..] = word.to_le_bytes();
        let [prior, ..] = (word >> 12).to_le_bytes();
        Self {
            players: low & 15,
            missiles: low >> 4,
            playfields: high & 15,
            prior,
            mode_data: word & (1 << 20) != 0,
            blank: word & (1 << 21) != 0,
        }
    }

    /// The topmost visible layer. A hidden layer gives its colour clocks to the
    /// next one in priority order. `None` is a priority conflict, which the
    /// chip draws black.
    #[must_use]
    pub fn winner(self, visible: [bool; Layer::COUNT]) -> Option<Layer> {
        let shown = |first: usize, mask: u8| {
            (0..4).fold(0, |out, n| {
                out | (u8::from(visible[first + n]) << n) & mask
            })
        };
        let players = shown(Layer::Player0 as usize, self.players);
        let missiles = shown(Layer::Missile0 as usize, self.missiles);
        let playfields = shown(Layer::Playfield0 as usize, self.playfields);
        let fifth = self.prior & 0x10 != 0;
        let objects = players | if fifth { 0 } else { missiles };
        let inputs = playfields | if fifth && missiles != 0 { 0x08 } else { 0 };
        let missile = |mask: u8| {
            let n = mask.trailing_zeros() as usize;
            Layer::ALL[Layer::Missile0 as usize + (n & 3)]
        };
        // Isolate one output of the priority equations at a time.
        let on = |output: usize| {
            let mut colours = [0_u8; 9];
            colours[output] = 0xFF;
            let palette = Palette {
                players: [colours[0], colours[1], colours[2], colours[3]],
                playfields: [colours[4], colours[5], colours[6], colours[7]],
                background: colours[8],
            };
            priority::mix(objects, inputs, self.prior, palette) != 0
        };
        let winner = (0..9).find(|&output| on(output))?;
        Some(match winner {
            0..4 if players & (1 << winner) != 0 => Layer::ALL[Layer::Player0 as usize + winner],
            0..4 => Layer::ALL[Layer::Missile0 as usize + winner],
            7 if playfields & 0x08 == 0 => missile(missiles),
            4..8 => Layer::ALL[Layer::Playfield0 as usize + winner - 4],
            _ if self.mode_data && visible[Layer::ModeData as usize] => Layer::ModeData,
            _ => Layer::Background,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const ALL: [bool; Layer::COUNT] = [true; Layer::COUNT];

    #[test]
    fn packing_keeps_every_signal() {
        let signals = Signals {
            players: 5,
            missiles: 10,
            playfields: 4,
            prior: 0xF1,
            mode_data: true,
            blank: true,
        };
        assert_eq!(Signals::unpack(signals.pack()), signals);
    }

    #[test]
    fn a_hidden_layer_uncovers_the_next_one() {
        let signals = Signals {
            players: 1,
            playfields: 1,
            prior: 1,
            ..Signals::default()
        };
        assert_eq!(signals.winner(ALL), Some(Layer::Player0));
        let mut hidden = ALL;
        hidden[Layer::Player0 as usize] = false;
        assert_eq!(signals.winner(hidden), Some(Layer::Playfield0));
        hidden[Layer::Playfield0 as usize] = false;
        assert_eq!(signals.winner(hidden), Some(Layer::Background));
    }

    #[test]
    fn missiles_keep_their_own_layer() {
        let normal = Signals {
            missiles: 2,
            prior: 1,
            ..Signals::default()
        };
        assert_eq!(normal.winner(ALL), Some(Layer::Missile1));
        let fifth = Signals {
            prior: 0x11,
            ..normal
        };
        assert_eq!(fifth.winner(ALL), Some(Layer::Missile1));
    }
}
