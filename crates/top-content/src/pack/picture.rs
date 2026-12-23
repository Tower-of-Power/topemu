// SPDX-License-Identifier: MPL-2.0
//! PNG decoding to plain arrays, with the static checks of a rule.

use std::io::Cursor;

use png::{BitDepth, ColorType, Decoder, Transformations};

use super::{Colours, Grid, PictureForm, Problem};

/// Width and height of a cell of the Mega Drive, in pixels.
const CELL: u32 = 8;
/// Four palette lines of sixteen colours.
const MAX_PALETTE: usize = 64;

/// A decoded picture, rows from top to bottom and pixels from left to right.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Picture {
    pub width: u32,
    pub height: u32,
    pub pixels: Pixels,
}

/// The two forms a picture may have.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum Pixels {
    /// One palette index per pixel, each below `palette.len()`, which is at
    /// most 64. The palette is the file's own, for the editor: a player is
    /// shown the game's colours.
    Indexed {
        indices: Vec<u8>,
        palette: Vec<[u8; 3]>,
    },
    /// Red, green, blue and alpha.
    Rgba(Vec<[u8; 4]>),
}

/// The picture a rule needs.
pub(super) struct Wanted<'a> {
    pub path: &'a str,
    pub grid: &'a Grid,
    pub scale: u32,
    pub colours: Colours,
}

/// Decode `bytes` after checking its header against the rule, so that a
/// refused picture costs no pixel memory.
pub(super) fn decode(bytes: &[u8], wanted: &Wanted<'_>) -> Result<Picture, Vec<Problem>> {
    let broken = |error: png::DecodingError| {
        vec![Problem::PictureBroken {
            path: wanted.path.into(),
            reason: error.to_string(),
        }]
    };
    let form = |found| Problem::PictureForm {
        path: wanted.path.into(),
        colours: wanted.colours,
        found,
    };
    let mut decoder = Decoder::new(Cursor::new(bytes));
    let header = decoder.read_header_info().map_err(broken)?;
    let (width, height) = header.size();
    let (kind, depth) = (header.color_type, header.bit_depth);

    let mut problems = Vec::new();
    let expected = (
        wanted.grid.columns * CELL * wanted.scale,
        wanted.grid.rows * CELL * wanted.scale,
    );
    if (width, height) != expected {
        problems.push(Problem::PictureSize {
            path: wanted.path.into(),
            cells: (wanted.grid.columns, wanted.grid.rows),
            scale: wanted.scale,
            found: (width, height),
            expected,
        });
    }
    if let Some(found) = refused_form(wanted.colours, kind, depth) {
        problems.push(form(found));
    }
    if !problems.is_empty() {
        return Err(problems);
    }

    if kind == ColorType::Rgb {
        // Turns the one transparent colour an RGB file may name into alpha.
        decoder.set_transformations(Transformations::EXPAND);
    }
    let mut reader = decoder.read_info().map_err(broken)?;
    let palette: Vec<[u8; 3]> = if kind == ColorType::Indexed {
        let stored = reader.info().palette.as_deref().unwrap_or_default();
        stored.as_chunks::<3>().0.to_vec()
    } else {
        Vec::new()
    };
    if palette.len() > MAX_PALETTE {
        return Err(vec![form(PictureForm::Indexed {
            colours: palette.len(),
        })]);
    }
    let size = reader
        .output_buffer_size()
        .ok_or_else(|| broken(png::DecodingError::LimitsExceeded))?;
    let mut data = vec![0; size];
    let output = reader.next_frame(&mut data).map_err(broken)?;

    let pixels = match output.color_type {
        ColorType::Indexed => {
            let indices = unpack(&data, output.line_size, width as usize, depth);
            if indices.iter().any(|&i| usize::from(i) >= palette.len()) {
                return Err(vec![Problem::PictureBroken {
                    path: wanted.path.into(),
                    reason: "a pixel uses a colour its palette does not have".into(),
                }]);
            }
            Pixels::Indexed { indices, palette }
        }
        ColorType::Rgba => Pixels::Rgba(data.as_chunks::<4>().0.to_vec()),
        ColorType::Rgb => Pixels::Rgba(
            data.as_chunks::<3>()
                .0
                .iter()
                .map(|&[red, green, blue]| [red, green, blue, u8::MAX])
                .collect(),
        ),
        ColorType::GrayscaleAlpha => Pixels::Rgba(
            data.as_chunks::<2>()
                .0
                .iter()
                .map(|&[grey, alpha]| [grey, grey, grey, alpha])
                .collect(),
        ),
        ColorType::Grayscale => return Err(vec![form(PictureForm::Grey)]),
    };
    Ok(Picture {
        width,
        height,
        pixels,
    })
}

fn refused_form(colours: Colours, kind: ColorType, depth: BitDepth) -> Option<PictureForm> {
    match (colours, kind) {
        (Colours::Game, ColorType::Indexed) => None,
        (Colours::Own, ColorType::Indexed) => Some(PictureForm::Indexed { colours: 0 }),
        (_, ColorType::Grayscale) => Some(PictureForm::Grey),
        (_, _) if depth == BitDepth::Sixteen => Some(PictureForm::SixteenBit),
        (Colours::Game, _) => Some(PictureForm::TrueColour),
        (Colours::Own, _) => None,
    }
}

/// One byte per pixel from rows of 1, 2, 4 or 8 bits, high bits first.
fn unpack(data: &[u8], line: usize, width: usize, depth: BitDepth) -> Vec<u8> {
    let bits = match depth {
        BitDepth::One => 1,
        BitDepth::Two => 2,
        BitDepth::Four => 4,
        BitDepth::Eight | BitDepth::Sixteen => 8,
    };
    let mask = u8::MAX >> (8 - bits);
    data.chunks_exact(line)
        .flat_map(|row| {
            (0..width).map(move |x| {
                let at = x * bits;
                (row[at / 8] >> (8 - bits - at % 8)) & mask
            })
        })
        .collect()
}
