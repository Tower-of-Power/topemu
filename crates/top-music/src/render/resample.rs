// SPDX-License-Identifier: MPL-2.0
//! Fixed-point 48,000 Hz to 44,100 Hz conversion.

use super::Frame;

// Center coefficient followed by offsets 1 through 29. The 20 kHz sinc
// uses a Blackman window with a 31-sample half-width. The render spec gives
// the formula. The center corrects the retained taps to unity DC gain.
const FIR: [i64; 30] = [
    54614, 10387, -8882, 6694, -4221, 1876, 0, -1209, 1717, -1636, 1173, -561, 0, 381, -541, 509,
    -356, 164, 0, -102, 136, -119, 77, -32, 0, 16, -17, 12, -6, 1,
];
const INPUT_STEP: usize = 160;
const PHASES: usize = 147;
const DIVISOR: i64 = 65_536 * 147;

pub(super) fn output_count(count: u64) -> u64 {
    count / 160 * 147 + (count % 160 * 147).div_ceil(160)
}

fn filter(input: &[Frame], index: usize) -> [i64; 2] {
    let mut frame = input[index].map(|sample| i64::from(sample) * FIR[0]);
    for (offset, gain) in FIR.iter().enumerate().skip(1) {
        let left = input[index.saturating_sub(offset)];
        let right = input[(index + offset).min(input.len() - 1)];
        for ch in 0..2 {
            frame[ch] += (i64::from(left[ch]) + i64::from(right[ch])) * gain;
        }
    }
    frame
}

/// Low-pass filter and interpolate on the 44.1 kHz grid. Extend endpoints
/// by repeating the first and last frames. See the music render spec.
///
/// # Panics
/// Panics if the output buffer cannot be allocated.
#[must_use]
pub fn resample_44100(input: &[Frame]) -> Vec<Frame> {
    let count = usize::try_from(output_count(input.len() as u64)).expect("downsampled length");
    let mut output = Vec::with_capacity(count);
    let mut index = 0;
    let mut phase = 0;
    for _ in 0..count {
        let left = filter(input, index);
        let right = filter(input, (index + 1).min(input.len() - 1));
        let fraction = i64::try_from(phase).expect("phase < 147");
        output.push(std::array::from_fn(|ch| {
            let weighted = left[ch] * (147 - fraction) + right[ch] * fraction;
            let sample = weighted / DIVISOR;
            i16::try_from(sample.clamp(i64::from(i16::MIN), i64::from(i16::MAX)))
                .expect("clamped PCM")
        }));
        phase += INPUT_STEP;
        index += phase / PHASES;
        phase %= PHASES;
    }
    output
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn length_and_dc_gain_are_exact() {
        for (len, expected) in [(0, 0), (1, 1), (2, 2), (159, 147), (160, 147), (161, 148)] {
            let input = vec![[i16::MIN, i16::MAX]; len];
            assert_eq!(resample_44100(&input), vec![[i16::MIN, i16::MAX]; expected]);
        }
    }

    #[test]
    fn impulse_uses_the_fractional_phase_and_keeps_stereo_independent() {
        let mut input = [[0, 0]; 180];
        input[80][0] = 16384;
        let output = resample_44100(&input);
        assert!(output.iter().all(|frame| frame[1] == 0));
        assert_eq!(output[0], [0, 0]);
        assert_eq!(output[73..76], [[7636, 0], [7636, 0], [-450, 0]]);
    }

    #[test]
    fn rejects_nyquist_inside_a_long_alternating_signal() {
        let input: Vec<_> = (0..640)
            .map(|index| {
                if index % 2 == 0 {
                    [30_000; 2]
                } else {
                    [-30_000; 2]
                }
            })
            .collect();
        let output = resample_44100(&input);
        assert!(
            output[40..output.len() - 40]
                .iter()
                .all(|frame| frame[0].abs() < 15)
        );
    }
}
