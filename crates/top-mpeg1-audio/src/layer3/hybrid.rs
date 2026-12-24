// SPDX-License-Identifier: MPL-2.0
//! From the lines of one channel to samples of the 32 sub-bands.

use super::side::{Block, Shape};
use super::tables::{ALIAS, COS};
use super::{Lines, Rows, limited, scaled};

const ONE: i32 = 1 << 30;

/// `cos(m * pi / 72)` with 30 fraction bits.
fn cos(m: usize) -> i64 {
    COS[m % 144].into()
}

/// The sine windows, `sin((2i + 1) * pi / 72)` for 36 values and three times the angle for 12.
fn sine(i: usize, angle: usize) -> i32 {
    COS[(144 + 36 - angle * (2 * i + 1)) % 144]
}

fn window(shape: Shape, i: usize) -> i32 {
    match (shape, i) {
        (Shape::Start, 18..24) | (Shape::Stop, 12..18) => ONE,
        (Shape::Start, 24..30) => sine(i - 18, 3),
        (Shape::Stop, 6..12) => sine(i - 6, 3),
        (Shape::Start, 30..) | (Shape::Stop, ..6) => 0,
        _ => sine(i, 1),
    }
}

/// Puts the lines of short blocks, which are coded window by window, in the order of their
/// frequency.
fn reorder(lines: &mut Lines, block: Block, rate: usize) {
    let mut start = 0;
    let mut bands = block.bands(rate);
    while let Some(band) = bands.next() {
        if band.window.is_none() {
            start += band.width;
            continue;
        }
        // The other two windows of this band.
        bands.next();
        bands.next();
        let end = start + 3 * band.width;
        let mut coded = [0; 576];
        coded[start..end].copy_from_slice(&lines[start..end]);
        for (i, line) in lines[start..end].iter_mut().enumerate() {
            *line = coded[start + i % 3 * band.width + i / 3];
        }
        start = end;
    }
}

/// The butterflies between neighbouring sub-bands.
fn reduce_alias(lines: &mut Lines, bands: usize) {
    for middle in (1..bands).map(|band| 18 * band) {
        for (i, [own, other]) in ALIAS.into_iter().enumerate() {
            let [below, above] = [middle - 1 - i, middle + i];
            let [low, high] = [lines[below], lines[above]].map(i64::from);
            lines[below] = scaled(low * own - high * other);
            lines[above] = scaled(high * own + low * other);
        }
    }
}

/// The inverse transform of one sub-band, with its window.
fn transform(lines: &[i32], shape: Shape) -> [i32; 36] {
    if shape != Shape::Short {
        return core::array::from_fn(|i| {
            let terms = lines.iter().enumerate();
            let sum = terms.map(|(k, &line)| i64::from(line) * cos((2 * i + 19) * (2 * k + 1)));
            let value = scaled(sum.sum());
            scaled(i64::from(value) * i64::from(window(shape, i)))
        });
    }
    let mut sums = [0_i64; 36];
    for part in 0..3 {
        for i in 0..12 {
            let terms = lines.iter().skip(part).step_by(3).enumerate();
            let sum = terms.map(|(k, &line)| i64::from(line) * cos(3 * (2 * i + 7) * (2 * k + 1)));
            let value = scaled(sum.sum());
            sums[6 + 6 * part + i] += i64::from(scaled(i64::from(value) * i64::from(sine(i, 3))));
        }
    }
    sums.map(limited)
}

/// Turns the lines of a block into 18 samples for each sub-band. `overlap` holds the second
/// half of the block before, and then of this one.
pub(super) fn run(
    lines: &mut Lines,
    block: Block,
    rate: usize,
    overlap: &mut Lines,
    rows: &mut Rows,
) {
    let long = match (block.shape, block.mixed) {
        (Shape::Short, false) => 0,
        (Shape::Short, true) => 2,
        _ => 32,
    };
    if block.shape == Shape::Short {
        reorder(lines, block, rate);
    }
    reduce_alias(lines, long);
    let saved = overlap.chunks_exact_mut(18);
    for (band, (lines, saved)) in lines.chunks_exact(18).zip(saved).enumerate() {
        let shape = if block.mixed && band < 2 {
            Shape::Normal
        } else {
            block.shape
        };
        let values = transform(lines, shape);
        let (now, later) = values.split_at(18);
        for (i, row) in rows.iter_mut().enumerate() {
            let sum = limited(i64::from(now[i]) + i64::from(saved[i]));
            row[band] = if band % 2 == 1 && i % 2 == 1 {
                -sum
            } else {
                sum
            };
        }
        saved.copy_from_slice(later);
    }
}
