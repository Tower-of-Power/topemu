// SPDX-License-Identifier: MPL-2.0
//! Synthetic ROM and Dialogic arithmetic vectors. Decoder saturation follows
//! the single-source MSM6295 identification in reference 4.

extern crate std;

use super::*;
use top_state::{Pod, Put, file};

// Two 16-byte phrases with opposite slopes.
fn rom(address: u32) -> u8 {
    match address {
        9 | 12 => 4,
        17 | 20 => 5,
        13 | 21 => 15,
        0x400..=0x40f => 0x77,
        0x500..=0x50f => 0xff,
        8 | 10 | 11 | 16 | 18 | 19 => 0,
        _ => panic!("unexpected fetch at {address:#x}"),
    }
}

fn start(chip: &mut Msm6295, phrase: u8, selection: u8) {
    chip.write(0x80 | phrase, &mut rom);
    chip.write(selection, &mut rom);
}

#[test]
fn last_phrase_masks_both_addresses_and_plays_through_last_low_nibble() {
    let mut chip = Msm6295::new(false);
    let mut read = |address| match address {
        0x3f8 => 0x83,
        0x3f9 | 0x3fb..=0x3fd => 0xff,
        0x3fa => 0xfe,
        0x3_fffe => 0x12,
        0x3_ffff => 0xb8,
        _ => panic!("unexpected fetch at {address:#x}"),
    };
    chip.write(0xff, &mut read);
    assert_eq!(chip.status(), 0xf0);
    chip.write(0x80, &mut read);
    for expected in [6, 16, 2, 0] {
        assert_eq!(chip.status(), 0xf8);
        assert_eq!(chip.next_sample(&mut read), expected);
    }
    assert_eq!(chip.status(), 0xf0);
    assert_eq!(chip.next_sample(&mut read), 0);
}

#[test]
fn invalid_starts_consume_the_pair_without_reading_rom() {
    let mut chip = Msm6295::new(false);
    let mut unused = |_: u32| -> u8 { panic!("unexpected ROM access") };
    for (first, second) in [(0x80, 0x80), (0x81, 0x50), (0x81, 0x0f)] {
        chip.write(first, &mut unused);
        chip.write(second, &mut unused);
        assert_eq!(chip.status(), 0xf0);
    }
    start(&mut chip, 1, 0x10);
    assert_eq!(chip.status(), 0xf1);
}

#[test]
fn reversed_address_pair_is_ignored() {
    let mut chip = Msm6295::new(false);
    chip.write(0x81, &mut rom);
    chip.write(0x20, &mut |address| u8::from(address == 10));
    assert_eq!(chip.status(), 0xf0);
}

#[test]
fn all_codes_use_the_old_step_and_truncate_each_term() {
    // At index 7, step 31 gives a bias of 3 and weights of 7, 15, 31.
    let deltas = [3, 10, 18, 25, 34, 41, 49, 56];
    let indices = [6, 6, 6, 6, 9, 11, 13, 15];
    for code in 0..16 {
        let mut voice = Voice {
            index: 7,
            ..Voice::IDLE
        };
        voice.decode(code);
        let magnitude = usize::from(code & 7);
        let delta = deltas[magnitude];
        assert_eq!(voice.predictor, if code < 8 { delta } else { -delta });
        assert_eq!(voice.index, indices[magnitude]);
    }
}

#[test]
fn predictor_and_index_saturate_and_recover() {
    let mut voice = Voice::IDLE;
    for expected in [30, 93, 229, 522, 1153, 2047, 2047] {
        voice.decode(7);
        assert_eq!(voice.predictor, expected);
    }
    assert_eq!(voice.index, 48);
    voice.decode(15);
    assert_eq!(voice.predictor, 2047 - 2910);
    voice.decode(15);
    assert_eq!(voice.predictor, -2048);
    voice.decode(0);
    assert_eq!((voice.predictor, voice.index), (-1854, 47));
    for _ in 0..50 {
        voice.decode(8);
    }
    assert_eq!(voice.index, 0);
}

#[test]
fn attenuation_scales_both_signs_and_reserved_levels_run_silently() {
    let levels = [
        2048, 1408, 1024, 704, 512, 384, 256, 192, 128, 0, 0, 0, 0, 0, 0, 0,
    ];
    for level in 0..16 {
        let mut chip = Msm6295::new(false);
        start(&mut chip, 2, 0x10 | level);
        let expected = levels[usize::from(level)];
        for _ in 0..5 {
            chip.next_sample(&mut rom);
        }
        assert_eq!(chip.next_sample(&mut rom), -expected);
        assert_eq!(chip.status(), 0xf1);
        for _ in 6..32 {
            chip.next_sample(&mut rom);
        }
        assert_eq!(chip.status(), 0xf0);
        start(&mut chip, 1, 0x10 | level);
        for _ in 0..5 {
            chip.next_sample(&mut rom);
        }
        assert_eq!(chip.next_sample(&mut rom), (expected - 1).max(0));
    }
}

#[test]
fn four_voices_sum_before_saturation() {
    for (phrases, expected) in [
        ([1, 1, 1, 1], 2047),
        ([2, 2, 2, 2], -2048),
        ([1, 1, 2, 2], 0),
    ] {
        let mut chip = Msm6295::new(true);
        for (i, phrase) in phrases.into_iter().enumerate() {
            start(&mut chip, phrase, 0x10 << i);
        }
        assert_eq!(chip.status(), 0xff);
        for _ in 0..4 {
            chip.next_sample(&mut rom);
        }
        assert_eq!(chip.next_sample(&mut rom), expected);
    }
}

#[test]
fn busy_voice_ignores_start_and_stop_mask_is_independent() {
    let mut chip = Msm6295::new(true);
    start(&mut chip, 1, 0x10);
    assert_eq!(chip.next_sample(&mut rom), 30);
    start(&mut chip, 2, 0x10);
    start(&mut chip, 2, 0x20);
    start(&mut chip, 1, 0x40);
    start(&mut chip, 2, 0x80);
    chip.write(0x57, &mut rom); // Stop channels 1 and 3, ignore low bits.
    assert_eq!(chip.status(), 0xf5);
    assert_eq!(chip.next_sample(&mut rom), 93 + 30);
    chip.write(0x78, &mut rom);
    assert_eq!(chip.status(), 0xf0);
    start(&mut chip, 2, 0x10);
    assert_eq!(chip.next_sample(&mut rom), -30);
}

#[test]
fn pin_seven_selects_the_documented_rates_and_preserves_playback() {
    let mut chip = Msm6295::new(false);
    start(&mut chip, 1, 0x10);
    for (high, clocks, hz, sample) in [(false, 165, 6400, 30), (true, 132, 8000, 93)] {
        chip.set_ss(high);
        assert_eq!(chip.clocks_until_sample(), clocks);
        assert_eq!(1_056_000 / i32::from(divider(high)), hz);
        for _ in 1..clocks {
            assert_eq!(chip.clock(&mut rom), None);
        }
        chip.set_ss(high);
        assert_eq!(chip.clocks_until_sample(), 1);
        assert_eq!(chip.clock(&mut rom), Some(sample));
        assert_eq!(chip.clock(&mut rom), None);
    }
    chip.write(0x82, &mut rom);
    chip.reset();
    chip.write(0x10, &mut rom);
    assert_eq!(chip.status(), 0xf0);
    assert_eq!(chip.clocks_until_sample(), 132);
}

#[test]
fn board_can_switch_banks_between_directory_and_nibble_reads() {
    let mut chip = Msm6295::new(true);
    chip.write(0x81, &mut rom);
    // This bank maps phrase 1 to just one byte at 0x1_0000.
    chip.write(0x10, &mut |address| u8::from(matches!(address, 8 | 11)));
    for (byte, expected) in [(0x70, 30), (0x0f, -33)] {
        let sample = chip.next_sample(&mut |address| {
            assert_eq!(address, 0x1_0000);
            byte
        });
        assert_eq!(sample, expected);
    }
    assert_eq!(chip.status(), 0xf0);
}

struct Bytes(std::vec::Vec<u8>);

impl Put for Bytes {
    fn put(&mut self, data: &[u8]) {
        self.0.extend_from_slice(data);
    }
}

#[test]
fn restore_mid_byte_with_pending_command_and_partial_clock() {
    let mut chip = Msm6295::new(true);
    start(&mut chip, 1, 0x13);
    chip.next_sample(&mut rom);
    chip.write(0x82, &mut rom);
    for _ in 0..71 {
        assert_eq!(chip.clock(&mut rom), None);
    }
    let mut saved = State::reset(false);
    chip.save_scalars(&mut saved);
    for file_format in [false, true] {
        let mut bytes = Bytes(std::vec::Vec::new());
        let mut loaded = State::reset(false);
        if file_format {
            saved.put_file(&mut bytes);
            loaded.get_file(&mut bytes.0.as_slice()).unwrap();
        } else {
            saved.put(&mut bytes);
            loaded.get(&mut bytes.0.as_slice()).unwrap();
        }
        Msm6295::validate(&loaded, chip.config()).unwrap();
        let mut resumed = Msm6295::new(false);
        resumed.load_scalars(&loaded);
        assert_eq!(resumed.state, chip.state);
        let mut direct = Msm6295 { state: chip.state };
        for part in [&mut direct, &mut resumed] {
            part.write(0x80, &mut rom);
            assert_eq!(part.status(), 0xf9);
        }
        for _ in 0..(33 * 132) {
            assert_eq!(direct.clock(&mut rom), resumed.clock(&mut rom));
            assert_eq!(direct.status(), resumed.status());
        }
        assert_eq!(resumed.status(), 0xf0);
        assert_eq!(direct.state, resumed.state);
    }
}

#[test]
fn inconsistent_states_are_rejected() {
    let reset = State::reset(true);
    let mut bad = reset;
    bad.phase = 132;
    assert_eq!(Msm6295::validate(&bad, &()), Err(StateError::InvalidScalar));
    bad = reset;
    bad.pending = Some(128);
    assert!(!bad.valid());
    for (cursor, limit) in [(1, 0), (0, 3), (4, 4), (0, 0x8_0002)] {
        bad = reset;
        bad.voices[0].cursor = cursor;
        bad.voices[0].limit = limit;
        assert!(!bad.valid());
    }
}

#[test]
fn standalone_layout_matches_shared_lock() {
    file::assert_locked_layout(Msm6295::CHUNK, Msm6295::VERSION, file::layout::<State>());
}
