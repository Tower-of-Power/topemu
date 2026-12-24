// SPDX-License-Identifier: MPL-2.0
//! The synthesis filter bank (crate header, quirks 4 and 5).

use crate::frame::BANDS;
use crate::tables::{COS, WINDOW};
use top_state::pod_struct;

const LINE: usize = 1024;

/// The filter memory of both channels.
#[derive(Clone, Copy)]
pub(crate) struct Synthesis {
    /// Matrix outputs in Q24, a ring that grows towards lower indices.
    line: [[i32; LINE]; 2],
    /// Index of the newest value, a multiple of 64.
    pub(crate) newest: u32,
}

pod_struct!(Synthesis {
    1 => line: [[i32; LINE]; 2],
    2 => newest: u32,
});

/// Entry `i` of the window in Q16. The second half mirrors the first, with
/// the sign turned except at multiples of 64.
fn window(i: usize) -> i64 {
    if i <= 256 {
        i64::from(WINDOW[i])
    } else if i % 64 == 0 {
        i64::from(WINDOW[512 - i])
    } else {
        -i64::from(WINDOW[512 - i])
    }
}

impl Synthesis {
    pub(crate) const SILENT: Self = Self {
        line: [[0; LINE]; 2],
        newest: 0,
    };

    pub(crate) fn is_valid(&self) -> bool {
        self.newest % 64 == 0 && (self.newest as usize) < LINE
    }

    /// Turns 32 sub-band samples per channel into 32 pairs.
    pub(crate) fn run(&mut self, bands: [&[i32; BANDS]; 2], out: &mut [[i16; 2]]) {
        let newest = (self.newest as usize + LINE - 64) % LINE;
        self.newest = u32::try_from(newest).unwrap_or(0);
        for (channel, bands) in bands.into_iter().enumerate() {
            let line = &mut self.line[channel];
            for (i, value) in line[newest..newest + 64].iter_mut().enumerate() {
                let sum: i64 = bands
                    .iter()
                    .enumerate()
                    .map(|(k, &band)| {
                        i64::from(COS[(16 + i) * (2 * k + 1) % 128]) * i64::from(band)
                    })
                    .sum();
                *value = i32::try_from((sum + (1 << 31)) >> 32).unwrap_or(0);
            }
            for (j, pair) in out.iter_mut().enumerate().take(BANDS) {
                let sum: i64 = (0..8)
                    .map(|i| {
                        let first = i64::from(line[(newest + 128 * i + j) % LINE]);
                        let second = i64::from(line[(newest + 128 * i + 96 + j) % LINE]);
                        first * window(64 * i + j) + second * window(64 * i + 32 + j)
                    })
                    .sum();
                let rounded = (sum + (1 << 24)) >> 25;
                let limited = rounded.clamp(i64::from(i16::MIN), i64::from(i16::MAX));
                pair[channel] = i16::try_from(limited).unwrap_or(0);
            }
        }
    }
}
