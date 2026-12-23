// SPDX-License-Identifier: MPL-2.0
//! Inverse discrete cosine transform. The arithmetic is specified in the crate
//! header, quirk 6, and every host must reproduce it bit for bit.

/// `BASIS[u][x]` for `x` in `0..4`. The other half follows by symmetry:
/// `BASIS[u][7 - x]` is `BASIS[u][x]` for even `u` and its negative for odd `u`.
pub(crate) const BASIS: [[i32; 4]; 8] = [
    [2896, 2896, 2896, 2896],
    [4017, 3406, 2276, 799],
    [3784, 1567, -1567, -3784],
    [3406, -799, -4017, -2276],
    [2896, -2896, -2896, 2896],
    [2276, -4017, 799, 3406],
    [1567, -3784, 3784, -1567],
    [799, -2276, 3406, -4017],
];

const ROW_SHIFT: u32 = 9;
const COLUMN_SHIFT: u32 = 17;

fn line(input: [i32; 8], shift: u32) -> [i32; 8] {
    let round = 1 << (shift - 1);
    let mut out = [0; 8];
    for x in 0..4 {
        let part =
            |first: usize| -> i32 { (first..8).step_by(2).map(|u| input[u] * BASIS[u][x]).sum() };
        let (even, odd) = (part(0), part(1));
        out[x] = (even + odd + round) >> shift;
        out[7 - x] = (even - odd + round) >> shift;
    }
    out
}

/// Transforms coefficients in raster order, each in `-2048..=2047`, to samples
/// in raster order. The result is not clipped.
pub(crate) fn inverse(block: &[i32; 64]) -> [i32; 64] {
    let mut rows = [[0; 8]; 8];
    for (v, row) in rows.iter_mut().enumerate() {
        let input = core::array::from_fn(|u| block[v * 8 + u]);
        if input != [0; 8] {
            *row = line(input, ROW_SHIFT);
        }
    }
    let mut out = [0; 64];
    for x in 0..8 {
        let column = line(rows.map(|row| row[x]), COLUMN_SHIFT);
        for (y, sample) in column.into_iter().enumerate() {
            out[y * 8 + x] = sample;
        }
    }
    out
}
