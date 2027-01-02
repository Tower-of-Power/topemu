// SPDX-License-Identifier: MPL-2.0
//! The last complete field of the graphics chip as a surface of one size
//! (note 8 of the [driver](super)).

use alloc::{boxed::Box, vec, vec::Vec};
use top_bus::av::{FrameSink, PixelCode, SourceId, Span};
use top_psx::{CommonBoard, Endpoint, beam::FieldFacts};

pub(super) const WIDTH: u16 = 640;
pub(super) const HEIGHT: u16 = 480;
const STRIDE: usize = WIDTH as usize;
/// Lines of one field on the surface, which has two rows for each.
const LINES: usize = HEIGHT as usize / 2;
/// Line of an NTSC field that is the first one on the surface. The BIOS and
/// the games show 240 lines from there.
const FIRST_LINE: u16 = 16;
const BLACK: u32 = 0xff00_0000;

const fn opaque([red, green, blue]: [u8; 3]) -> u32 {
    u32::from_be_bytes([0xff, red, green, blue])
}

/// The lines of the field that the beam is in.
#[derive(Default)]
struct Lines {
    /// Number in the field, and the end of its colours in `colours`.
    ends: Vec<(u16, usize)>,
    colours: Vec<u32>,
}

impl Lines {
    fn push(&mut self, raster: u16, colours: impl Iterator<Item = u32>) {
        self.colours.extend(colours);
        self.ends.push((raster, self.colours.len()));
    }

    fn clear(&mut self) {
        self.ends.clear();
        self.colours.clear();
    }
}

impl FrameSink for Lines {
    fn span(&mut self, span: Span, codes: &[PixelCode]) {
        // The borders and a line without a picture come as blank codes.
        if !codes[0].is_blank(SourceId::PsxGpu) {
            let colours = codes
                .iter()
                .map(|code| opaque(code.rgb_components(SourceId::PsxGpu).unwrap_or_default()));
            self.push(span.raster, colours);
        }
    }
}

/// What the host sees. Not part of the saved state: [`Screen::redraw`] makes
/// it again.
pub(super) struct Screen {
    field: Lines,
    /// Fields that had ended at the last look.
    fields: u64,
    /// Lines of the present field are missing, because a state was loaded in
    /// the middle of it.
    partial: bool,
    pixels: Box<[u32]>,
    width: u16,
}

impl Screen {
    pub(super) fn new() -> Self {
        Self {
            field: Lines::default(),
            fields: 0,
            partial: false,
            pixels: vec![BLACK; STRIDE * usize::from(HEIGHT)].into(),
            width: WIDTH,
        }
    }

    /// The surface, 640 by 480, and the columns in use from its left edge.
    pub(super) fn pixels(&self) -> (&[u32], u16) {
        (&self.pixels, self.width)
    }

    pub(super) const fn width(&self) -> u16 {
        self.width
    }

    /// The surface as bytes, red first.
    pub(super) fn rgb(&self) -> Vec<u8> {
        self.pixels
            .iter()
            .flat_map(|pixel| {
                let [_, red, green, blue] = pixel.to_be_bytes();
                [red, green, blue]
            })
            .collect()
    }

    /// Takes the lines that the beam has finished. A field that is over
    /// replaces the picture.
    pub(super) fn follow<E: Endpoint>(&mut self, board: &mut CommonBoard<E>) {
        // A part of a step ends at most one field. The lines around that end
        // are in the vertical blank.
        board.picture.deliver(&mut self.field);
        let fields = board.beam().fields();
        if fields != self.fields {
            self.fields = fields;
            if !core::mem::take(&mut self.partial) {
                self.finish(Some(board.beam().last_field()));
            }
            self.field.clear();
        }
    }

    /// Makes the picture from the video memory, after a load or a reset.
    pub(super) fn redraw<E: Endpoint>(&mut self, board: &mut CommonBoard<E>) {
        // Lines of the time before the load belong to another picture.
        board.picture.deliver(&mut self.field);
        self.field.clear();
        let halves = board.gpu().display().shows_half_the_lines();
        for odd in [false, true] {
            board.still(odd, |raster, colours| {
                self.field
                    .push(raster, colours.iter().map(|&colour| opaque(colour)));
            });
            self.finish(halves.then_some(FieldFacts {
                odd,
                interlaced: true,
                ..board.beam().last_field()
            }));
            self.field.clear();
        }
        self.fields = board.beam().fields();
        self.partial = board.beam().line() >= FIRST_LINE;
    }

    /// Puts the collected lines on the surface. A field of an interlaced
    /// picture fills every second row, and another one fills both.
    fn finish(&mut self, facts: Option<FieldFacts>) {
        let rows = match facts {
            Some(facts) if facts.interlaced => usize::from(facts.odd)..usize::from(facts.odd) + 1,
            _ => 0..2,
        };
        for row in rows.clone() {
            for line in self.pixels.chunks_exact_mut(STRIDE).skip(row).step_by(2) {
                line.fill(BLACK);
            }
        }
        let (mut start, mut widest) = (0, 0);
        for &(raster, end) in &self.field.ends {
            let colours = &self.field.colours[start..end];
            let colours = &colours[..colours.len().min(STRIDE)];
            start = end;
            let Some(line) = raster.checked_sub(FIRST_LINE).map(usize::from) else {
                continue;
            };
            if line >= LINES {
                continue;
            }
            widest = widest.max(colours.len());
            for row in rows.clone() {
                let at = (line * 2 + row) * STRIDE;
                self.pixels[at..at + colours.len()].copy_from_slice(colours);
            }
        }
        // A field without a picture keeps the width, so that a black screen
        // does not change the shape of the window.
        if widest > 0 {
            self.width = u16::try_from(widest).unwrap_or(WIDTH);
        }
    }
}
