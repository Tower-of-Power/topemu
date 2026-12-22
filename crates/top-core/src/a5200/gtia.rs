// SPDX-License-Identifier: MPL-2.0
//! ANTIC's output and the controller pins at the GTIA boundary.

use top_antic::{Beam, PmDelivery, PmTarget};
use top_gtia::{Config, DmaSlot, Signals, Standard, Variant};

use super::{Machine, output::Output};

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

    pub(super) fn gtia_dma(&mut self, beam: Beam, pm: PmDelivery) {
        let target = match pm.target {
            PmTarget::Missiles => DmaSlot::Missiles,
            PmTarget::Player(player) => DmaSlot::Player(player),
        };
        self.gtia.dma(beam.cycle, target, pm.byte, pm.odd_line);
    }

    pub(super) fn gtia_clock(
        &mut self,
        beam: Beam,
        odd: bool,
        an: u8,
        pm: Option<PmDelivery>,
        output: &mut Output<'_>,
        tap: Option<impl FnOnce(Signals)>,
    ) {
        if let Some(pm) = pm {
            self.gtia_dma(beam, pm);
        }
        let x = 2 * beam.cycle + u8::from(odd);
        let resolved = self.gtia.clock_tap(x, an, tap);
        self.video.clock(
            self.board.next_half,
            beam,
            x,
            resolved,
            |raster, origin, at, code| {
                output.pixel(raster, origin, at, code);
            },
        );
        #[cfg(test)]
        {
            self.probe.an = an;
        }
    }
}
