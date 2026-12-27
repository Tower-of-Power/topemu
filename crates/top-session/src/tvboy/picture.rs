// SPDX-License-Identifier: MPL-2.0
//! Single-source aperture from crates/top-machine-tvboy/src/lib.rs:34–38.
//! Keep borders, omit the porches and vertical blank. The 4:3 aspect and
//! RGB swatches are presentation choices pending RF measurements (Q5).
//! Code order follows crates/top-mc6847/src/colour.rs:10–37.

use alloc::{sync::Arc, vec};
use core::num::NonZeroU64;

use top_core::{
    av::Field,
    tvboy::{DOT_TICKS, video},
};
use top_host_api::{PixelFormat, Ratio};

use crate::HostedRewindPicture;

const LEFT: usize = video::VISIBLE_START_DOT as usize;
const WIDTH: u32 = (video::VISIBLE_END_DOT - video::VISIBLE_START_DOT) as u32;
const HEIGHT: u32 = video::VBLANK_START_LINE as u32;
const PITCH: u32 = WIDTH * 4;
pub(super) const RGB: [u32; 12] = [
    0, 0, 0x20_ed46, 0xff_e642, 0x35_58f4, 0xee_3632, 0xff_f1d3, 0x28_dede, 0xe9_48d5, 0xff_9329,
    0x07_3514, 0x43_210b,
];

pub(super) fn blank() -> Arc<HostedRewindPicture> {
    Arc::new(HostedRewindPicture {
        width: WIDTH,
        height: HEIGHT,
        pitch: PITCH,
        format: PixelFormat::Xrgb8888,
        aspect: Ratio {
            numerator: 4,
            denominator: NonZeroU64::new(3).unwrap(),
        },
        pixels: vec![0; (PITCH * HEIGHT) as usize].into(),
    })
}

pub(super) fn draw(target: &mut Arc<HostedRewindPicture>, field: &Field<'_>) {
    if Arc::get_mut(target).is_none() {
        *target = blank();
    }
    let pixels = &mut Arc::make_mut(target).pixels;
    // A standalone file may resume partway through a line. Leave the
    // missing prefix dark, and keep the original raster and dot positions.
    if !field.info.complete {
        pixels.fill(0);
    }
    for line in field.lines {
        let mut rows = pixels.chunks_exact_mut(PITCH as usize);
        let Some(row) = rows.nth(usize::from(line.raster)) else {
            continue;
        };
        let first = line.first_span as usize;
        for span in &field.spans[first..first + line.span_count as usize] {
            let start = usize::try_from(span.start / DOT_TICKS).unwrap_or(usize::MAX);
            let codes = &field.codes[span.first as usize..][..usize::from(span.count)];
            let visible = codes.iter().skip(LEFT.saturating_sub(start));
            let output = row.chunks_exact_mut(4).skip(start.saturating_sub(LEFT));
            for (pixel, code) in output.zip(visible) {
                let colour = RGB.get((code.0 & 15) as usize).copied().unwrap_or(0);
                pixel.copy_from_slice(&colour.to_ne_bytes());
            }
        }
    }
}
