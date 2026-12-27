// SPDX-License-Identifier: MPL-2.0
//! The link cable: data-pin routing and the Multiplayer round that its parent
//! end clocks. Serial timing and electrical behavior are specified in
//! [`crate::sio`].

use top_state::Pod;

/// Physical attachment at the ordered consoles' serial ports.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
#[repr(u8)]
pub enum GbaLinkTopology {
    /// Each end receives the other end's SO. Requires two seats.
    #[default]
    Crossed,
    /// Seat zero's SI is grounded in Normal mode. Each following seat
    /// receives its predecessor's SO.
    Chain,
    /// Two independent Normal32 links to a local pair of AGB-015 adapters.
    Wireless,
}

impl GbaLinkTopology {
    pub fn accepts(self, seats: usize) -> bool {
        match self {
            Self::Chain => (2..=4).contains(&seats),
            Self::Crossed | Self::Wireless => seats == 2,
        }
    }
}

pub const BAUD: [u64; 4] = [9_600, 38_400, 57_600, 115_200];
const BUDGET: [[u64; 4]; 4] = [
    [31_976, 63_427, 94_884, 125_829],
    [8_378, 16_241, 24_104, 31_457],
    [5_750, 10_998, 16_241, 20_972],
    [3_140, 5_755, 8_376, 10_486],
];
pub const FRAME_BITS: u8 = 18;

/// Parent oscillator continuation. The next edge is derived from the exact
/// bit index and baud, so fractional phase survives cuts and STOP.
#[derive(Clone, Copy, Default, Pod)]
pub struct Round {
    #[id(1)]
    pub start: u64,
    #[id(2)]
    pub baud: u8,
    #[id(3)]
    pub bit: u8,
    #[id(4)]
    pub children_busy: bool,
    #[id(5)]
    pub send: u16,
    #[id(6)]
    pub recv: u16,
    #[id(7)]
    pub error: bool,
}

impl Round {
    pub fn bit_edge(self, bit: u8, seats: u8) -> u64 {
        let total = seats * FRAME_BITS;
        let budget = BUDGET[usize::from(self.baud)][usize::from(seats - 1)];
        if bit == total {
            return self.start.saturating_add(budget);
        }
        let cycles = |n| u64::from(n) * 16_777_216 / BAUD[usize::from(self.baud)];
        let slack = budget.saturating_sub(cycles(total));
        let gaps = u64::from(bit / FRAME_BITS);
        self.start
            .saturating_add(cycles(bit) + slack * gaps / u64::from(seats))
    }

    pub fn next(self, seats: u8) -> u64 {
        if self.children_busy {
            self.bit_edge(self.bit + 1, seats)
        } else {
            self.start.saturating_add(3)
        }
    }

    pub const fn slot(self) -> usize {
        (self.bit / FRAME_BITS) as usize
    }

    pub fn sd(self) -> bool {
        match self.bit % FRAME_BITS {
            0 => false,
            17 => true,
            bit => self.send & (1 << (bit - 1)) != 0,
        }
    }

    pub fn sample(&mut self, sd: bool) {
        match self.bit % FRAME_BITS {
            0 => self.error |= sd,
            17 => self.error |= !sd,
            bit => self.recv |= u16::from(sd) << (bit - 1),
        }
    }
}

#[derive(Clone, Copy, Pod)]
pub struct Cable {
    #[id(1)]
    pub count: u8,
    #[id(2)]
    pub topology: u8,
    #[id(3)]
    pub round: Option<Round>,
}
