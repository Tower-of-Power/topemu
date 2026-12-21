// SPDX-License-Identifier: MPL-2.0
//! Board-facing GTIA handoff for #491. The fixed NTSC identification, live
//! triggers and CONSOL pins let firmware see the board wiring while the
//! GTIA crate is still a specification. Collision and graphics registers
//! use the shared bus until the chip is connected.

use top_antic::{Beam, PmDelivery};

use super::Machine;

impl Machine {
    pub(super) fn gtia_read(&self, register: u8) -> Option<u8> {
        match register {
            0x10..=0x13 => {
                let port = usize::from(register & 3);
                Some(u8::from(
                    port >= self.params.config.model.ports() || !self.board.pads[port].lower_fire,
                ))
            }
            0x14 => Some(0x0f),
            0x1f => Some(!self.board.consol.unwrap_or(15) & 15),
            _ => None,
        }
    }

    pub(super) fn gtia_write(&mut self, register: u8, value: u8) {
        let latch = value & 15;
        if register == 0x1f && self.board.consol.unwrap_or(15) != latch {
            self.board.consol = Some(latch);
            self.update_pots();
        }
    }

    // Called at the physical colour clock, with P/M delivered only on the
    // even edge. A collision CPU read calls the odd edge before sampling.
    pub(super) fn gtia_clock(&mut self, _beam: Beam, _odd: bool, _an: u8, _pm: Option<PmDelivery>) {
    }
}
