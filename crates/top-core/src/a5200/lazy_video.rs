// SPDX-License-Identifier: MPL-2.0
//! Consecutive ANTIC codes staged only for the lifetime of an execution pass.

use top_antic::Beam;
use top_bus::av::PixelCode;

use super::{
    COLOUR_TICKS, Machine,
    output::Output,
    video::{LINE_CLOCKS, pack},
};

pub(super) struct LazyVideo {
    codes: [u8; LINE_CLOCKS],
    words: [PixelCode; LINE_CLOCKS],
    len: usize,
    origin: u64,
    raster: u16,
    x: u8,
}

impl LazyVideo {
    pub(super) const EMPTY: Self = Self {
        codes: [0; LINE_CLOCKS],
        words: [PixelCode(0); LINE_CLOCKS],
        len: 0,
        origin: 0,
        raster: 0,
        x: 0,
    };

    #[inline]
    pub(super) fn clock(
        &mut self,
        machine: &mut Machine,
        output: &mut Output<'_>,
        beam: Beam,
        odd: bool,
        an: u8,
    ) {
        let x = 2 * beam.cycle + u8::from(odd);
        if self.len == 0 {
            self.origin = machine.board.next_half - u64::from(x) * COLOUR_TICKS;
            self.raster = beam.line;
            self.x = x;
        }
        self.codes[self.len] = an;
        self.len += 1;
        #[cfg(test)]
        {
            machine.probe.an = an;
        }
        // End at the line boundary. Clock 1 can publish the preceding raster,
        // so settle it before the audio edge to retain sink callback order.
        if usize::from(x) == LINE_CLOCKS - 1 || x == 1 {
            self.settle(machine, output);
        }
    }

    pub(super) fn settle(&mut self, machine: &mut Machine, output: &mut Output<'_>) {
        if self.len == 0 {
            return;
        }
        // Only a held tail can leave an output word untouched.
        self.words[self.len - 1] = PixelCode(0);
        let words = &mut self.words[..self.len];
        let held = machine
            .gtia
            .clock_bulk(self.x, &self.codes[..self.len], words, |colour| {
                PixelCode(pack(colour))
            });
        machine.video.clocks(
            self.origin,
            self.raster,
            self.origin + u64::from(self.x) * COLOUR_TICKS,
            words,
            held,
            output,
        );
        self.len = 0;
    }
}
