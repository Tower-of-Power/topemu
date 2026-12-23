// SPDX-License-Identifier: MPL-2.0
//! The board side of the pot lines: when the drive of
//! `top_a5200::controller` changes and how it reaches POKEY.

pub use top_a5200::controller::Device;
use top_a5200::controller::pot_rates;
pub(super) use top_a5200::controller::{PotDrive, since_input_clock};
use top_pokey::PotInput;

use super::{Machine, SLOT_TICKS};

impl Machine {
    /// Take the pins as they are now, `elapsed` ticks after the latest
    /// input clock. A register write passes zero because it follows the
    /// clock of its own slot.
    pub(super) fn drive_pots(&mut self, elapsed: u8) {
        let rates = pot_rates(self.params.config, &self.board.pads, self.board.consol);
        let drive = &mut self.board.drive;
        if rates == drive.rate {
            return;
        }
        let elapsed = elapsed.max(drive.done);
        let held = u64::from(elapsed - drive.done);
        for (sum, rate) in drive.partial.iter_mut().zip(drive.rate) {
            *sum += u64::from(rate) * held;
        }
        drive.done = elapsed;
        drive.rate = rates;
        self.apply_pot_drive();
    }

    /// Close a split step, right after the input clock that integrated it.
    pub(super) fn settle_pots(&mut self) {
        if self.board.drive.done != 0 {
            self.board.drive.done = 0;
            self.board.drive.partial = [0; 8];
            self.apply_pot_drive();
        }
    }

    fn apply_pot_drive(&mut self) {
        let drive = &self.board.drive;
        let rest = SLOT_TICKS - u64::from(drive.done);
        let inputs = core::array::from_fn(|line| {
            let mean = (drive.partial[line] + u64::from(drive.rate[line]) * rest) / SLOT_TICKS;
            PotInput::Charge(u32::try_from(mean).unwrap_or(u32::MAX))
        });
        self.pokey.set_pot_inputs(inputs);
    }
}
