// SPDX-License-Identifier: MPL-2.0
//! DL-2929 JAMMA and CN1 cabinet interface.
//!
//! # Register / port map
//! 05000000 and 04 read active-low contacts. 08 writes lockouts and meters.
//!
//! # Behaviour and quirks
//! 1. Player two action six shares the coin longword. Unassigned inputs
//!    stay released. The counters advance only on a rising edge.
//! 2. A low lockout output inhibits the corresponding coin contact here.
//!    Actual chute and second counter wiring remain U-5710.
//!
//! # References
//! - Single-source, `docs/research/cps3/README.md:294–311`, MAME
//!   ec9abd86c6c9029f67e9cf4908ef5426b78d3eab,
//!   src/mame/capcom/cps3.cpp:306–312,354–385,2179–2246.
//! - Logical contacts, `crates/top-arcade/src/cabinet.rs:4–50`.
use crate::Board;
use top_state::Pod;

/// Active-high `PlayerInput.bits` and `CabinetSwitches.bits` from the machine.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Pod)]
pub struct Inputs {
    #[id(1)]
    pub players: [u16; 2],
    #[id(2)]
    pub switches: u8,
}

impl Inputs {
    pub const IDLE: Self = Self {
        players: [0; 2],
        switches: 0,
    };

    pub(super) fn ports(self, outputs: u8) -> [u32; 2] {
        let [a, b] = self.players.map(u32::from);
        let switches = u32::from(self.switches);
        let system = ((switches & u32::from(outputs) & 3) << 24)
            | ((switches & 16) << 12)
            | ((switches & 64) << 11);
        let first = (a & 127)
            | ((b & 127) << 8)
            | system
            | ((b & 512) << 17)
            | ((a & 1024) << 18)
            | ((b & 1024) << 19);
        let second =
            ((a & 0x200) << 8) | ((a & 0x100) << 10) | ((a & 0x080) << 12) | ((b & 0x180) << 13);
        [!first, !second]
    }
}

impl Board {
    pub fn set_inputs(&mut self, inputs: Inputs) {
        self.regs.inputs = Inputs {
            players: inputs.players.map(|p| p & 0x7ff),
            switches: inputs.switches & 0x53,
        };
    }

    pub(super) fn coin_outputs(&mut self, value: u8) {
        let rising = value & !self.regs.outputs;
        for (i, counter) in self.regs.meters.iter_mut().enumerate() {
            if rising & (16 << i) != 0 {
                *counter = counter.wrapping_add(1);
            }
        }
        self.regs.outputs = value & 0x33;
    }

    #[must_use]
    pub const fn meters(&self) -> [u64; 2] {
        self.regs.meters
    }

    #[must_use]
    pub fn locked(&self) -> [bool; 2] {
        [1, 2].map(|mask| self.regs.outputs & mask == 0)
    }
}
