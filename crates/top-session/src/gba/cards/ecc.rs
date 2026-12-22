// SPDX-License-Identifier: MPL-2.0
//! Shortened dotcode Reed–Solomon code over GF(256).

const N: usize = 16;

const fn times_alpha(value: u8) -> u8 {
    (value << 1) ^ if value & 128 == 0 { 0 } else { 0x87 }
}

fn mul(mut x: u8, mut y: u8) -> u8 {
    let mut result = 0;
    while y != 0 {
        if y & 1 != 0 {
            result ^= x;
        }
        x = times_alpha(x);
        y >>= 1;
    }
    result
}

fn power(mut x: u8, mut exponent: usize) -> u8 {
    let mut result = 1;
    while exponent != 0 {
        if exponent & 1 != 0 {
            result = mul(result, x);
        }
        x = mul(x, x);
        exponent >>= 1;
    }
    result
}

fn eval(coefficients: &[u8], x: u8) -> u8 {
    coefficients.iter().fold(0, |sum, &c| mul(sum, x) ^ c)
}

pub(super) fn encode(word: &mut [u8]) {
    let mut generator = [0; N + 1];
    generator[0] = 1;
    let mut root = power(2, 0x78);
    for degree in 1..=N {
        for j in (1..=degree).rev() {
            generator[j] ^= mul(generator[j - 1], root);
        }
        root = times_alpha(root);
    }

    let data = word.len() - N;
    let mut remainder = [0; N];
    for &byte in &word[..data] {
        let factor = byte ^ remainder[0];
        remainder.rotate_left(1);
        remainder[N - 1] = 0;
        for (r, &g) in remainder.iter_mut().zip(&generator[1..]) {
            *r ^= mul(g, factor);
        }
    }
    for (out, check) in word[data..].iter_mut().zip(remainder) {
        *out = !check;
    }
}

fn syndromes(word: &[u8]) -> [u8; N] {
    core::array::from_fn(|i| eval(word, power(2, 0x78 + i)))
}

// Berlekamp–Massey returns the minimal locator, in ascending powers.
fn locator(syndromes: &[u8]) -> ([u8; N + 1], usize) {
    let mut current = [0; N + 1];
    current[0] = 1;
    let mut previous = current;
    let mut degree = 0;
    let mut distance = 1;
    let mut last = 1;
    for (i, &syndrome) in syndromes.iter().enumerate() {
        let mut discrepancy = syndrome;
        for (j, &coefficient) in current[..=degree].iter().enumerate().skip(1) {
            discrepancy ^= mul(coefficient, syndromes[i - j]);
        }
        if discrepancy == 0 {
            distance += 1;
            continue;
        }
        let old = current;
        let scale = mul(discrepancy, power(last, 254));
        for (coefficient, &earlier) in current.iter_mut().skip(distance).zip(&previous) {
            *coefficient ^= mul(scale, earlier);
        }
        if 2 * degree <= i {
            degree = i + 1 - degree;
            previous = old;
            distance = 1;
            last = discrepancy;
        } else {
            distance += 1;
        }
    }
    (current, degree)
}

fn repair(word: &mut [u8], erased: &[bool]) -> Option<()> {
    let original = syndromes(word);
    let mut reduced = original;
    let mut remaining = N;
    let mut errors = [0; N];
    let mut count = 0;
    for (pos, _) in erased.iter().enumerate().filter(|(_, missing)| **missing) {
        *errors.get_mut(count)? = pos;
        count += 1;
        let x = power(2, word.len() - 1 - pos);
        for i in 0..remaining - 1 {
            reduced[i] = reduced[i + 1] ^ mul(x, reduced[i]);
        }
        remaining -= 1;
    }
    if count == 0 && original == [0; N] {
        return Some(());
    }
    let (mut coefficients, degree) = locator(&reduced[..remaining]);
    if 2 * degree + count > N {
        return None;
    }
    coefficients[..=degree].reverse();
    let expected = degree + count;
    if degree != 0 {
        for (pos, _) in erased.iter().enumerate().filter(|(_, missing)| !**missing) {
            let inverse = power(2, 255 - (word.len() - 1 - pos));
            if eval(&coefficients[..=degree], inverse) == 0 {
                *errors.get_mut(count)? = pos;
                count += 1;
            }
        }
    }
    if count != expected {
        return None;
    }

    // Solve the first count syndrome equations for error magnitudes.
    let mut matrix = [[0; N + 1]; N];
    for (row, cells) in matrix[..count].iter_mut().enumerate() {
        for (cell, &pos) in cells[..count].iter_mut().zip(&errors[..count]) {
            *cell = power(2, ((word.len() - 1 - pos) * (0x78 + row)) % 255);
        }
        cells[count] = original[row];
    }
    for column in 0..count {
        let pivot = (column..count).find(|&row| matrix[row][column] != 0)?;
        matrix.swap(column, pivot);
        let inverse = power(matrix[column][column], 254);
        for cell in &mut matrix[column][column..=count] {
            *cell = mul(*cell, inverse);
        }
        let pivot = matrix[column];
        for (row, cells) in matrix[..count].iter_mut().enumerate() {
            if row != column {
                let scale = cells[column];
                for j in column..=count {
                    cells[j] ^= mul(scale, pivot[j]);
                }
            }
        }
    }
    for (row, &pos) in errors[..count].iter().enumerate() {
        word[pos] ^= matrix[row][count];
    }
    (syndromes(word) == [0; N]).then_some(())
}

pub(super) fn decode(word: &mut [u8], erased: &[bool]) -> Option<()> {
    let data = word.len() - N;
    for byte in &mut word[data..] {
        *byte = !*byte;
    }
    let result = repair(word, erased);
    for byte in &mut word[data..] {
        *byte = !*byte;
    }
    result
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn published_parity_and_mixed_correction_bound() {
        let mut word = core::array::from_fn::<_, 64, _>(|i| {
            if i < 48 {
                u8::try_from(i).unwrap_or_default()
            } else {
                0
            }
        });
        encode(&mut word);
        assert_eq!(
            &word[48..],
            &[
                0x68, 0xb9, 0x51, 0x63, 0xe4, 0xdf, 0x20, 0xe0, 0x06, 0x08, 0x25, 0xae, 0x46, 0xb5,
                0x04, 0xd8
            ]
        );
        let original = word;
        word[0] ^= 1;
        word[48..62].fill(0);
        let erased = core::array::from_fn::<_, 64, _>(|i| (48..62).contains(&i));
        assert_eq!(decode(&mut word, &erased), Some(()));
        assert_eq!(word, original);
        let erased = core::array::from_fn::<_, 64, _>(|i| i < 17);
        assert_eq!(decode(&mut word, &erased), None);
    }
}
