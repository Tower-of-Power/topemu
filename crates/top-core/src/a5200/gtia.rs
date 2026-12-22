// SPDX-License-Identifier: MPL-2.0
//! ANTIC's output and the controller pins at the GTIA boundary.

use top_gtia::{Config, Standard, Variant};

use super::Machine;

pub(super) const NTSC_GTIA: Config = Config {
    variant: Variant::Gtia,
    standard: Standard::Ntsc,
};

impl Machine {
    pub(super) fn gtia_write(&mut self, address: u16, value: u8) {
        let change = self.gtia.write(self.antic.beam().cycle, address, value);
        // A write of the cold latch value also drives the separate audio
        // source, which powers on low.
        if address & 0x1f == 0x1f {
            let latch = change.unwrap_or(self.gtia.console_output());
            self.audio.set_speaker(latch & 8 != 0);
        }
        if let Some(latch) = change {
            self.board.consol = Some(latch);
            self.drive_pots(0);
        }
    }

    pub(super) fn update_triggers(&mut self) {
        let mut levels = 0x0f;
        for (port, pad) in self.board.pads[..self.params.config.model.ports()]
            .iter()
            .enumerate()
        {
            levels &= !(u8::from(pad.lower_fire) << port);
        }
        self.gtia.set_triggers(levels);
    }
}
