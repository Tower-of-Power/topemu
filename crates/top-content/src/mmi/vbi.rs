// SPDX-License-Identifier: MPL-2.0
//! Admission-time VBI extraction per crates/top-content/src/mmi/mod.rs note 12.

use std::ops::Range;

use super::{
    DiscFormat, ErrorKind, MmiError, PictureVbi, VbiEntry, VbiField, VbiTable, VideoSource,
};

const WIDTH: u32 = 910;
const ROW_PIXELS: usize = WIDTH as usize;
const HEIGHT: u32 = 525;
const ROWS: [usize; 4] = [15, 16, 278, 279];
const CAV_STOP: u32 = 0x82_cfff;
// Exact rational samples per 2 µs cell at 30,000/1,001 pictures/s.
const CELL_NUM: usize = ROW_PIXELS * HEIGHT as usize * 3;
const CELL_DEN: usize = 1_001 * 50;

pub(super) fn index(video: &VideoSource, format: DiscFormat) -> Result<VbiTable, MmiError> {
    let mut pictures = Vec::new();
    pictures
        .try_reserve_exact(video.picture_count())
        .map_err(|error| {
            MmiError::new(
                ErrorKind::VideoIndex,
                format!("allocate VBI table: {error}"),
            )
            .context(video.source().name())
        })?;
    let full_raster = video.dimensions() == (WIDTH, HEIGHT);
    let mut payload = Vec::new();
    for picture in 0..video.picture_count() {
        let (a, b) = if full_raster {
            let mut rows = Scanlines::new();
            video.decode_ranges(picture, &mut payload, |range, colour| {
                rows.fill(range, colour);
            })?;
            let [primary_a, secondary_a, primary_b, secondary_b] = &rows.pixels;
            (
                field_code(primary_a, secondary_a),
                field_code(primary_b, secondary_b),
            )
        } else {
            // Compact rasters still pay complete payload validation. They have
            // explicit absence for each field irrespective of marker pixels.
            video.decode_ranges(picture, &mut payload, |_, _| {})?;
            (0, 0)
        };
        let entry = |field, code| VbiEntry {
            field,
            code,
            valid: code != 0,
            stop: format == DiscFormat::Cav && code == CAV_STOP,
        };
        pictures.push(PictureVbi {
            field_a: entry(VbiField::A, a),
            field_b: entry(VbiField::B, b),
        });
    }
    Ok(VbiTable::new(pictures.into_boxed_slice()))
}

fn field_code(primary: &[[u8; 3]; ROW_PIXELS], secondary: &[[u8; 3]; ROW_PIXELS]) -> u32 {
    let code = row_code(primary);
    if code == 0 { row_code(secondary) } else { code }
}

fn row_code(row: &[[u8; 3]; ROW_PIXELS]) -> u32 {
    let high = |pixel: &[u8; 3], threshold| pixel.iter().all(|channel| *channel >= threshold);
    let trigger = CELL_NUM / (CELL_DEN * 4);
    let candidate = (ROW_PIXELS * 15 / 100..ROW_PIXELS * 25 / 100)
        .find(|&x| row[x..x + trigger].iter().all(|pixel| high(pixel, 128)));
    let Some(x) = candidate else { return 0 };
    let origin = x - CELL_NUM / (CELL_DEN * 2);
    let mut code = 0;
    for bit in 0..24usize {
        let sample = |quarter| origin + (4 * bit + quarter) * CELL_NUM / (4 * CELL_DEN);
        let (Some(first), Some(second)) = (row.get(sample(1)), row.get(sample(3))) else {
            return 0;
        };
        let (first, second) = (high(first, 192), high(second, 192));
        if first == second {
            return 0;
        }
        code = (code << 1) | u32::from(second);
    }
    code
}

struct Scanlines {
    pixels: [[[u8; 3]; ROW_PIXELS]; 4],
    next: usize,
}

impl Scanlines {
    fn new() -> Self {
        Self {
            pixels: [[[0; 3]; ROW_PIXELS]; 4],
            next: 0,
        }
    }

    fn fill(&mut self, range: Range<usize>, colour: [u8; 3]) {
        while let Some(&row) = ROWS.get(self.next) {
            let start = row * ROW_PIXELS;
            if range.end <= start {
                return;
            }
            let left = range.start.saturating_sub(start).min(ROW_PIXELS);
            let right = (range.end - start).min(ROW_PIXELS);
            self.pixels[self.next][left..right].fill(colour);
            if range.end < start + ROW_PIXELS {
                return;
            }
            self.next += 1;
        }
    }
}
