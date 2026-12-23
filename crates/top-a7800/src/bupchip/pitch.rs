// SPDX-License-Identifier: MPL-2.0
//! Integer pitch arithmetic (§10 of the parent module).

/// Output frames per second.
const RATE: u128 = 48_000;

/// Equal temperament with A4 (note 69) at 440 Hz, 16.16 Hz, rounded down.
/// Computed offline with exact integer twelfth roots.
#[rustfmt::skip]
const NOTES: [u32; 128] = [
    535_809, 567_670, 601_425, 637_188, 675_077, 715_219, 757_748, 802_806,
    850_544, 901_120, 954_703, 1_011_473, 1_071_618, 1_135_340, 1_202_850, 1_274_376,
    1_350_154, 1_430_438, 1_515_497, 1_605_613, 1_701_088, 1_802_240, 1_909_406, 2_022_946,
    2_143_236, 2_270_680, 2_405_701, 2_548_752, 2_700_308, 2_860_877, 3_030_994, 3_211_226,
    3_402_176, 3_604_480, 3_818_813, 4_045_892, 4_286_473, 4_541_360, 4_811_403, 5_097_504,
    5_400_617, 5_721_755, 6_061_988, 6_422_453, 6_804_352, 7_208_960, 7_637_627, 8_091_784,
    8_572_946, 9_082_720, 9_622_807, 10_195_009, 10_801_235, 11_443_510, 12_123_977, 12_844_906,
    13_608_704, 14_417_920, 15_275_254, 16_183_568, 17_145_893, 18_165_440, 19_245_614, 20_390_018,
    21_602_471, 22_887_021, 24_247_954, 25_689_812, 27_217_408, 28_835_840, 30_550_508, 32_367_136,
    34_291_786, 36_330_881, 38_491_228, 40_780_036, 43_204_943, 45_774_042, 48_495_908, 51_379_625,
    54_434_817, 57_671_680, 61_101_016, 64_734_272, 68_583_572, 72_661_763, 76_982_456, 81_560_072,
    86_409_886, 91_548_085, 96_991_817, 102_759_251, 108_869_634, 115_343_360, 122_202_033, 129_468_544,
    137_167_144, 145_323_527, 153_964_913, 163_120_144, 172_819_772, 183_096_171, 193_983_635, 205_518_503,
    217_739_269, 230_686_720, 244_404_066, 258_937_088, 274_334_288, 290_647_054, 307_929_827, 326_240_288,
    345_639_545, 366_192_342, 387_967_271, 411_037_006, 435_478_538, 461_373_440, 488_808_132, 517_874_176,
    548_668_577, 581_294_108, 615_859_655, 652_480_576, 691_279_090, 732_384_684, 775_934_543, 822_074_012,
];

/// Phase step of a sample per 1/65536 Hz of note frequency, with 32 more
/// fraction bits. It contains the factor of 2 of §10 item 1. A recorded
/// frequency of 0 gives 0.
pub(super) fn ratio(sampling_rate: u32, recorded: u32) -> u64 {
    if recorded == 0 {
        return 0;
    }
    let quotient = (u128::from(sampling_rate) << 33) / (RATE * u128::from(recorded));
    u64::try_from(quotient).expect("a 65-bit dividend over at least 48,000")
}

/// Unmodified phase step of a MIDI note, 16.16 samples per output frame.
pub(super) fn step(note: u8, ratio: u64) -> u32 {
    let note = NOTES[usize::from(note & 127)];
    let [_, _, _, _, a, b, c, d, ..] = (u128::from(note) * u128::from(ratio)).to_le_bytes();
    u32::from_le_bytes([a, b, c, d])
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn notes_are_twelve_to_the_octave_around_440_hz() {
        assert_eq!(NOTES[69], 440 << 16);
        for (low, high) in NOTES.iter().zip(&NOTES[12..]) {
            assert!((low * 2..=low * 2 + 1).contains(high));
        }
        assert!(NOTES.is_sorted_by(|a, b| a < b));
    }

    #[test]
    fn a_note_plays_one_octave_above_its_plain_ratio() {
        // 48 kHz material recorded at 256 Hz: 440 / 256 * 2.
        let ratio = ratio(48_000 << 16, 256 << 16);
        assert_eq!(ratio, 1 << 25);
        assert_eq!(step(69, ratio), 0x0003_7000);
        assert_eq!(super::ratio(1, 0), 0);
        // The extreme inputs stay inside 64 bits.
        assert!(super::ratio(u32::MAX, 1) > u64::from(u32::MAX));
    }
}
