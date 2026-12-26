// SPDX-License-Identifier: MPL-2.0
//! Present a single field with its parity. Crop to the union of the active
//! spans, keeping gaps and missing lines black. Before the CRTC has timing,
//! present a blank 640 by 240 field.

use alloc::{vec, vec::Vec};

use top_core::{
    av::{Field, FieldWriter, PixelCode, SourceId, SourceLine, SourceSpan},
    marty::{FIELD_CODES, FIELD_ROWS},
};
use top_host_api::{FieldInfo, FrameRef, PixelFormat, Time};

use super::ratio;

/// HST is a 16-bit last-dot register. Allow both fields for weaving.
pub(super) const MAX_WIDTH: u32 = 1 << 16;
#[allow(
    clippy::cast_possible_truncation,
    reason = "the raster number is 16 bits"
)]
pub(super) const MAX_HEIGHT: u32 = 2 * FIELD_ROWS as u32;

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

fn left(span: &SourceSpan) -> u32 {
    u32::try_from(span.start / span.period).unwrap_or(MAX_WIDTH)
}

impl Picture {
    pub(super) fn new() -> Self {
        Self {
            arenas: Arenas {
                lines: vec![SourceLine::default(); FIELD_ROWS],
                spans: vec![SourceSpan::default(); 4 * FIELD_ROWS],
                codes: vec![PixelCode(0); FIELD_CODES],
            },
            painter: Painter {
                pixels: Vec::new(),
                width: 640,
                height: 240,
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

    pub(super) fn frame(&self) -> Option<FrameRef<'_>> {
        let painter = &self.painter;
        painter.shown.as_ref().map(|field| FrameRef {
            pixels: &painter.pixels,
            width: painter.width,
            height: painter.height,
            pitch: painter.width * 4,
            format: PixelFormat::Xrgb8888,
            aspect: ratio(4, 3),
            field: Some(field),
        })
    }
}

impl Painter {
    pub(super) fn show(&mut self, field: &Field<'_>) {
        let x = field.spans.iter().map(left).min().unwrap_or(0);
        let right = field
            .spans
            .iter()
            .map(|span| left(span) + u32::from(span.count))
            .max()
            .unwrap_or(640);
        let rasters = field.lines.iter().map(|line| line.raster);
        let y = rasters.clone().min().unwrap_or(0);
        self.width = (right - x).clamp(1, MAX_WIDTH);
        self.height = rasters.max().map_or(240, |last| u32::from(last - y) + 1);
        let row = self.width as usize * 4;
        self.pixels.clear();
        self.pixels.resize(row * self.height as usize, 0);
        for line in field.lines {
            let first = line.first_span as usize;
            let offset = usize::from(line.raster - y) * row;
            let pixels = &mut self.pixels[offset..offset + row];
            for span in &field.spans[first..first + line.span_count as usize] {
                let first = span.first as usize;
                let codes = &field.codes[first..first + usize::from(span.count)];
                let to = pixels.chunks_exact_mut(4).skip((left(span) - x) as usize);
                for (to, code) in to.zip(codes) {
                    let [red, green, blue] = code
                        .rgb_components(SourceId::MartyVideo)
                        .unwrap_or_default();
                    to.copy_from_slice(&u32::from_be_bytes([0, red, green, blue]).to_ne_bytes());
                }
            }
        }
        let info = field.info;
        self.shown = Some(FieldInfo {
            index: info.index,
            start: Time::marty(info.start),
            end: Time::marty(info.end),
            parity: info.parity,
            aligned: info.aligned,
            start_cut: info.start_cut,
            complete: info.complete,
            standard: info.standard,
            aperture: info.aperture,
        });
    }
}
