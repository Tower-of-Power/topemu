// SPDX-License-Identifier: MPL-2.0
//! A field as the host's picture. Nothing here is machine state.
//!
//! 1. **Levels.** The mixer of the MCD212 has black at level 16
//!    (`top-mcd212`, `coding`), and the picture coding has white at 235, as in
//!    ITU-R BT.601. The host has them at 0 and 255; levels outside are cut.
//! 2. **Shape.** It comes from the rates at which pixels of a frame of 575 or
//!    483 lines are square, 14.75 MHz and 12 3/11 MHz, and the 15 MHz and
//!    15.1049 MHz of a line of 768 pixels. A line of 720 pixels at 14 MHz is
//!    0.4 % longer, and gets the same shape.

use alloc::{vec, vec::Vec};

use top_core::{
    av::{Field, FieldWriter, PixelCode, SourceId, SourceLine, SourceSpan},
    cdi::{FIELD_CODES, FIELD_ROWS},
};
use top_host_api::{FieldInfo, FrameRef, PixelFormat, Ratio, Time};

use super::ratio;

/// Pixels of the longest line.
pub(super) const MAX_WIDTH: u32 = 768;
/// Room for both fields of an interlaced picture.
pub(super) const MAX_HEIGHT: u32 = 560;
const _: () = {
    assert!(MAX_WIDTH as usize * FIELD_ROWS == FIELD_CODES);
    assert!(MAX_HEIGHT as usize == 2 * FIELD_ROWS);
};

const BLACK: u32 = 16;
const WHITE: u32 = 235;

/// Room for what the board writes of one field.
struct Arenas {
    lines: Vec<SourceLine>,
    spans: Vec<SourceSpan>,
    codes: Vec<PixelCode>,
}

/// The pixels for the host.
pub(super) struct Painter {
    /// Bytes of the rows of the picture, without a gap between them.
    pixels: Vec<u8>,
    width: u32,
    height: u32,
    /// The field that `pixels` shows.
    shown: Option<FieldInfo>,
}

pub(super) struct Picture {
    arenas: Arenas,
    painter: Painter,
}

fn expand(level: u8) -> u8 {
    let above = u32::from(level).saturating_sub(BLACK) * 255;
    let level = (above + (WHITE - BLACK) / 2) / (WHITE - BLACK);
    u8::try_from(level).unwrap_or(u8::MAX)
}

/// A pixel of the host. A code of another chip is black.
fn colour(code: PixelCode) -> [u8; 4] {
    let levels = code.rgb_components(SourceId::CdiMcd212);
    let [red, green, blue] = levels.unwrap_or([0; 3]).map(expand);
    u32::from_be_bytes([0, red, green, blue]).to_ne_bytes()
}

impl Picture {
    pub(super) fn new(height: u32) -> Self {
        Self {
            arenas: Arenas {
                lines: vec![SourceLine::default(); FIELD_ROWS],
                spans: vec![SourceSpan::default(); FIELD_ROWS],
                codes: vec![PixelCode(0); FIELD_CODES],
            },
            painter: Painter {
                pixels: Vec::new(),
                width: MAX_WIDTH,
                height,
                shown: None,
            },
        }
    }

    /// A writer for the next field, and what makes a picture of it.
    pub(super) fn begin(&mut self) -> (FieldWriter<'_>, &mut Painter) {
        let Arenas {
            lines,
            spans,
            codes,
        } = &mut self.arenas;
        (FieldWriter::new(lines, spans, codes), &mut self.painter)
    }

    /// Forget the picture.
    pub(super) const fn clear(&mut self) {
        self.painter.shown = None;
    }

    pub(super) const fn width(&self) -> u32 {
        self.painter.width
    }

    pub(super) const fn height(&self) -> u32 {
        self.painter.height
    }

    /// Shape of the picture (note 2 of the module header).
    pub(super) const fn aspect(&self) -> Ratio {
        if self.height() > 240 {
            ratio(236, 175)
        } else {
            ratio(13, 10)
        }
    }

    pub(super) fn frame(&self) -> Option<FrameRef<'_>> {
        let painter = &self.painter;
        painter.shown.as_ref().map(|field| FrameRef {
            pixels: &painter.pixels,
            width: painter.width,
            height: painter.height,
            pitch: painter.width * 4,
            format: PixelFormat::Xrgb8888,
            aspect: self.aspect(),
            field: Some(field),
        })
    }
}

impl Painter {
    /// Draw a field of `height` rows. A row that the field lacks is black.
    pub(super) fn show(&mut self, field: &Field<'_>, height: u32) {
        self.width = field
            .spans
            .iter()
            .map(|span| u32::from(span.count))
            .max()
            .unwrap_or(self.width);
        self.height = height;
        self.pixels.clear();
        let row = self.width as usize * 4;
        self.pixels.resize(row * height as usize, 0);
        for line in field.lines {
            // The board writes one span for a row.
            let first = line.first_span as usize;
            let (Some(span), Some(to)) = (
                field.spans.get(first),
                self.pixels.chunks_exact_mut(row).nth(line.raster.into()),
            ) else {
                continue;
            };
            let first = span.first as usize;
            let codes = &field.codes[first..first + usize::from(span.count)];
            for (to, code) in to.chunks_exact_mut(4).zip(codes) {
                to.copy_from_slice(&colour(*code));
            }
        }
        let info = field.info;
        self.shown = Some(FieldInfo {
            index: info.index,
            start: Time::cdi(info.start),
            end: Time::cdi(info.end),
            parity: info.parity,
            aligned: info.aligned,
            start_cut: info.start_cut,
            complete: info.complete,
            standard: info.standard,
            aperture: info.aperture,
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_levels_of_the_mixer_fill_the_range_of_the_host() {
        assert_eq!(
            [0, 16, 17, 122, 230, 235, 255].map(expand),
            [0, 0, 1, 123, 249, 255, 255]
        );
        // Another chip's code.
        assert_eq!(colour(PixelCode(0)), [0; 4]);
    }
}
