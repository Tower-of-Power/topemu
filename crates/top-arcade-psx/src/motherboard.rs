// SPDX-License-Identifier: MPL-2.0
//! Cabinet ports and serial wiring of the Sony ZN motherboards.
//!
//! # Used in
//! - Sony ZN-1 and ZN-2, with every game board.
//!
//! # Overview
//! The board puts the cabinet connectors on the expansion bus and replaces
//! the pads on serial interface 0 with three devices: the input controller
//! and two security chips. All three share the clock and the data input of
//! the processor. A routing register on the bus selects them, in place of the
//! select lines of the interface.
//!
//! # Register / port map
//! Physical addresses, all on the lowest byte lane. Single-source \[1].
//!
//! ```text
//! 1FA00000 R8   player 1, D3..0 right left down up, D7..4 buttons 4..1
//! 1FA00100 R8   player 2
//! 1FA00200 R8   D0 test, D1 service, D2 tilt, D7..4 button 5 of players 4..1
//! 1FA00300 R8   D3..0 start of players 4..1, D7..4 coins 4..1
//! 1FA10000 R8   player 3
//! 1FA10100 R8   player 4
//! 1FA10200 R8   memories on the board, see Memories
//! 1FA10300 RW8  routing: D2 low selects the security chip of the
//!               motherboard, D3 low the one of the game board, D4 requests
//!               analog inputs, D5 trackballs, D7 with D3 and D2 selects the
//!               input controller
//! 1FA20000 RW8  coins: D0 and D4 meters, D1 and D5 low lock the chutes
//! 1FA30000..3   nothing known, accesses do nothing
//! 1FA40000..3   nothing known, reads do nothing
//! 1FB20000..7 R ones
//! ```
//!
//! # Behaviour and quirks
//! 1. Every cabinet input is active low. [`Cabinet`] holds closed contacts as
//!    ones and the port turns them over. Single-source \[1].
//! 2. The input controller is selected when D7, D3 and D2 of the routing
//!    register are all set, so never together with a security chip. The
//!    source marks this as uncertain (U-6000).
//! 3. The three outputs share one line. A device that is not selected leaves
//!    it high, and a low level wins (model).
//! 4. Before the first write, the routing register selects nothing and reads
//!    `0C` (`choice`, U-6000).
//! 5. The other three byte lanes and the addresses with no known use read
//!    ones (`choice`, U-6006).
//!
//! The EEPROM at `1FAF0000` is not in this module.
//!
//! # Known unknowns
//! U-6000 covers the routing. U-6006 covers what the ports leave open.
//!
//! # References
//! - \[1] `docs/research/psx-arcade/README.md` §5, "Motherboard": MAME
//!   7713cf7196a5f412c206117ce2c0d01320e5379f, `src/mame/sony/zn.cpp:129–178`,
//!   `:189–289` and `:2933–2990`.

use top_state::pod_struct;

use crate::controller::{Delays, InputController, Panel, Requests};
use crate::security::{Cipher, SecurityChip};

const MEMORIES: u32 = 0x1fa1_0200;
const ROUTING: u32 = 0x1fa1_0300;
const COINS: u32 = 0x1fa2_0000;

const SELECT_MOTHERBOARD: u8 = 0x04;
const SELECT_GAME: u8 = 0x08;
const REQUEST_ANALOG: u8 = 0x10;
const REQUEST_TRACKBALL: u8 = 0x20;
/// All of these select the input controller (quirk 2).
const SELECT_CONTROLLER: u8 = 0x8c;

/// Main memory on the motherboard.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum MainMemory {
    Mebibytes4,
    Mebibytes8,
    Mebibytes16,
}

/// What the board tells the boot ROM about its memories.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Memories {
    pub main: MainMemory,
    /// Sound memory above 512 KiB.
    pub large_sound: bool,
    /// The second pair of video memory chips, for 2 MiB.
    pub second_video: bool,
}

impl Memories {
    /// The byte at `1FA10200`. D7..5 hold 3, the revision that the
    /// comparison gives to all boards.
    #[must_use]
    pub const fn code(self) -> u8 {
        let main = match self.main {
            MainMemory::Mebibytes4 => 1,
            MainMemory::Mebibytes8 => 2,
            MainMemory::Mebibytes16 => 3,
        };
        0x60 | main | ((self.large_sound as u8) << 2) | ((self.second_video as u8) << 3)
    }
}

/// The contacts of the cabinet. A set bit is a closed contact, at the place
/// that its port has in the map.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct Cabinet {
    pub players: [u8; 4],
    pub service: u8,
    pub system: u8,
    /// What the input controller sees.
    pub panel: Panel,
}

/// Parts that stay the same while the board runs.
#[derive(Clone, Copy, Debug)]
pub struct Fittings {
    pub memories: Memories,
    /// Security chip of the motherboard, then the one of the game board.
    pub ciphers: [Cipher; 2],
    pub delays: Delays,
}

/// Registers and serial devices of the board.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Motherboard {
    routing: u8,
    coins: u8,
    chips: [SecurityChip; 2],
    controller: InputController,
}

pod_struct!(Motherboard {
    1 => routing: u8,
    2 => coins: u8,
    3 => chips: [SecurityChip; 2],
    4 => controller: InputController,
});

impl Default for Motherboard {
    fn default() -> Self {
        Self::new()
    }
}

impl Motherboard {
    /// The board after power-on.
    #[must_use]
    pub const fn new() -> Self {
        Self {
            routing: SELECT_MOTHERBOARD | SELECT_GAME,
            coins: 0,
            chips: [SecurityChip::new(); 2],
            controller: InputController::new(),
        }
    }

    /// Reads one byte lane. `None` is an address that this module does not
    /// have. Reads change nothing.
    #[must_use]
    pub const fn read(&self, fittings: &Fittings, cabinet: &Cabinet, physical: u32) -> Option<u8> {
        Some(match physical {
            0x1fa0_0000 => !cabinet.players[0],
            0x1fa0_0100 => !cabinet.players[1],
            0x1fa0_0200 => !cabinet.service,
            0x1fa0_0300 => !cabinet.system,
            0x1fa1_0000 => !cabinet.players[2],
            0x1fa1_0100 => !cabinet.players[3],
            MEMORIES => fittings.memories.code(),
            ROUTING => self.routing,
            COINS => self.coins,
            0x1fa0_0001..=0x1fa0_0003
            | 0x1fa0_0101..=0x1fa0_0103
            | 0x1fa0_0201..=0x1fa0_0203
            | 0x1fa0_0301..=0x1fa0_0303
            | 0x1fa1_0001..=0x1fa1_0003
            | 0x1fa1_0101..=0x1fa1_0103
            | 0x1fa1_0201..=0x1fa1_0203
            | 0x1fa1_0301..=0x1fa1_0303
            | 0x1fa2_0001..=0x1fa2_0003
            | 0x1fa3_0000..=0x1fa3_0003
            | 0x1fa4_0000..=0x1fa4_0003
            | 0x1fb2_0000..=0x1fb2_0007 => 0xff,
            _ => return None,
        })
    }

    /// Writes one byte lane. Other addresses keep their value.
    pub const fn write(&mut self, fittings: &Fittings, physical: u32, value: u8) {
        match physical {
            ROUTING => {
                self.routing = value;
                self.chips[0].select(value & SELECT_MOTHERBOARD == 0);
                self.chips[1].select(value & SELECT_GAME == 0);
                let controller = value & SELECT_CONTROLLER == SELECT_CONTROLLER;
                self.controller.select(controller, fittings.delays);
            }
            COINS => self.coins = value,
            _ => {}
        }
    }

    /// Coin register: meters in D0 and D4, locks open with D1 and D5 set.
    #[must_use]
    pub const fn coins(&self) -> u8 {
        self.coins
    }

    /// The serial clock falls.
    pub fn fall(&mut self, fittings: &Fittings) {
        for chip in &mut self.chips {
            chip.fall();
        }
        self.controller.fall(fittings.delays);
    }

    /// The serial clock rises with this level on the data output of the
    /// processor. [`Motherboard::data`] is read at the same edge.
    pub fn rise(&mut self, fittings: &Fittings, data: bool) {
        for (chip, cipher) in self.chips.iter_mut().zip(&fittings.ciphers) {
            chip.rise(cipher, data);
        }
    }

    /// Level of the data input of the processor (quirk 3).
    #[must_use]
    pub fn data(&self) -> bool {
        self.controller.output() && self.chips.iter().all(SecurityChip::output)
    }

    /// Whether the acknowledge input of the processor is pulled down.
    #[must_use]
    pub const fn acknowledge(&self) -> bool {
        self.controller.acknowledge()
    }

    /// Clocks until the acknowledge line changes on its own.
    #[must_use]
    pub const fn wait(&self) -> Option<u32> {
        self.controller.wait()
    }

    /// Lets time pass. A step must not be longer than [`Motherboard::wait`].
    pub fn step(&mut self, clocks: u32, fittings: &Fittings, cabinet: &Cabinet) {
        let requests = Requests {
            analog: self.routing & REQUEST_ANALOG != 0,
            trackball: self.routing & REQUEST_TRACKBALL != 0,
        };
        self.controller
            .step(clocks, fittings.delays, requests, &cabinet.panel);
    }
}
