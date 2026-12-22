// SPDX-License-Identifier: MPL-2.0
//! ANTIC's output and the controller pins at the GTIA boundary.

use top_antic::{Beam, PmDelivery, PmTarget};
use top_gtia::{Config, DmaSlot, Standard, Variant};

use super::Machine;

pub(super) const NTSC_GTIA: Config = Config {
    variant: Variant::Gtia,
    standard: Standard::Ntsc,
};

impl Machine {
    pub(super) fn gtia_write(&mut self, address: u16, value: u8) {
        if let Some(latch) = self.gtia.write(self.antic.beam().cycle, address, value) {
            self.board.consol = Some(latch);
            self.update_pots();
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

    pub(super) fn gtia_clock(&mut self, beam: Beam, odd: bool, an: u8, pm: Option<PmDelivery>) {
        if let Some(pm) = pm {
            let target = match pm.target {
                PmTarget::Missiles => DmaSlot::Missiles,
                PmTarget::Player(player) => DmaSlot::Player(player),
            };
            self.gtia.dma(beam.cycle, target, pm.byte, pm.odd_line);
        }
        // Both the current result and a resolved earlier clock feed the
        // retained raster capture in #491. GTIA commits collisions now.
        let _resolved = self.gtia.clock(2 * beam.cycle + u8::from(odd), an);
        #[cfg(test)]
        {
            self.probe.an = an;
        }
    }
}
