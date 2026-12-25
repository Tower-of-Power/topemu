// SPDX-License-Identifier: MPL-2.0
//! The picture for the host. Nothing here is machine state.
//!
//! The console sends level changes, not pixels, so the size of the picture is
//! a choice. A dot is 13 ticks wide and takes the level at its centre. The
//! window holds the whole travel of the position knobs: the left edge of a
//! shape goes from 8.6 to 54.6 µs after the start of the line and its top from
//! line 14 to line 230 (`top_odyssey::spot` note 2). A set of the time hid a
//! part of that behind its frame.

use alloc::{sync::Arc, vec};
use core::num::NonZeroU64;

use top_core::av::{Field, PixelCode};
use top_host_api::{FieldInfo, FrameRef, PixelFormat, Ratio};

use crate::HostedRewindPicture;

pub(super) const WIDTH: u32 = 640;
pub(super) const HEIGHT: u32 = 240;
/// A television picture.
pub(super) const ASPECT: Ratio = Ratio {
    numerator: 4,
    denominator: NonZeroU64::new(3).unwrap(),
};
const PIXEL: usize = 4;
const PITCH: usize = PITCH_BYTES as usize;
const PITCH_BYTES: u32 = WIDTH * 4;

const DOT_TICKS: u64 = 13;
/// Ticks from the start of the line to the first dot, 8.4 µs.
const FIRST_TICK: u64 = 1_360;
/// Lines from the vertical edge to the first row.
const FIRST_LINE: usize = 14;

/// `0RGB` of the levels of `top_odyssey::video`: sync, background and spot.
/// The manual says white shapes on dark grey. How dark is a choice (U-4250).
const LEVELS_V1: [u32; 3] = [0x00_0000, 0x40_4040, 0xff_ffff];

/// The last picture drawn. The rewind history shares its pixels.
pub(super) struct Picture(Arc<HostedRewindPicture>);

impl Picture {
    pub(super) fn new() -> Self {
        Self(Arc::new(HostedRewindPicture {
            width: WIDTH,
            height: HEIGHT,
            pitch: PITCH_BYTES,
            format: PixelFormat::Xrgb8888,
            aspect: ASPECT,
            pixels: vec![0; PITCH * HEIGHT as usize].into(),
        }))
    }

    pub(super) fn share(&self) -> Arc<HostedRewindPicture> {
        Arc::clone(&self.0)
    }

    pub(super) fn show(&mut self, pixels: Arc<HostedRewindPicture>) {
        self.0 = pixels;
    }

    /// Draw a whole field. What it does not cover is dark.
    pub(super) fn draw(&mut self, field: &Field<'_>) {
        if Arc::get_mut(&mut self.0).is_none() {
            *self = Self::new();
        }
        let Some(picture) = Arc::get_mut(&mut self.0) else {
            return;
        };
        let pixels = &mut picture.pixels;
        pixels.fill(0);
        let colour = |code: &PixelCode| {
            let level = code.light_amount(field.source).unwrap_or(0) as usize;
            LEVELS_V1.get(level).copied().unwrap_or(0).to_ne_bytes()
        };
        for line in field.lines {
            let row = usize::from(line.raster)
                .checked_sub(FIRST_LINE)
                .and_then(|row| pixels.chunks_exact_mut(PITCH).nth(row));
            let Some(row) = row else { continue };
            let first = line.first_span as usize;
            for span in &field.spans[first..first + line.span_count as usize] {
                let codes = &field.codes[span.first as usize..][..usize::from(span.count)];
                let mut start = span.start;
                for code in codes {
                    let end = start + span.period;
                    let colour = colour(code);
                    for pixel in row[dot(start) * PIXEL..dot(end) * PIXEL].chunks_exact_mut(PIXEL) {
                        pixel.copy_from_slice(&colour);
                    }
                    start = end;
                }
            }
        }
    }

    pub(super) fn frame<'a>(&'a self, info: &'a FieldInfo) -> FrameRef<'a> {
        FrameRef {
            field: Some(info),
            ..self.0.as_frame()
        }
    }
}

/// The first dot whose centre is at or after `tick` of the line.
fn dot(tick: u64) -> usize {
    let dot = tick
        .saturating_sub(FIRST_TICK + DOT_TICKS / 2)
        .div_ceil(DOT_TICKS);
    usize::try_from(dot).map_or(WIDTH as usize, |dot| dot.min(WIDTH as usize))
}
