// SPDX-License-Identifier: MPL-2.0
//! The handshake, the FIFO, the frames and the voice, without any ROM.

use std::format;
use std::vec::Vec;

use crate::tables::{ENERGY, PITCH, PULSE, REFLECTION, REFLECTION_BITS};
use crate::{Tms5220, voice};

/// Samples in a frame at the normal rate.
const FRAME: u32 = 200;

/// Writes one byte as a patient processor does.
fn write(chip: &mut Tms5220, data: u8) {
    chip.set_data(data);
    chip.set_write_strobe(true);
    assert!(!chip.is_ready());
    chip.advance(16);
    assert!(chip.is_ready());
    chip.set_write_strobe(false);
    chip.advance(4);
}

/// Packs fields of (value, width), the top bit of each first, from bit 0 of
/// the first byte up.
fn pack(fields: &[(u8, u32)]) -> Vec<u8> {
    let mut bytes = Vec::new();
    let mut count = 0;
    for &(value, width) in fields {
        for bit in (0..width).rev() {
            if count % 8 == 0 {
                bytes.push(0);
            }
            *bytes.last_mut().unwrap() |= (value >> bit & 1) << (count % 8);
            count += 1;
        }
    }
    bytes
}

/// A frame with its own coefficients.
fn frame(energy: u8, pitch: u8, k: &[u8]) -> Vec<(u8, u32)> {
    let mut fields = Vec::from([(energy, 4), (0, 1), (pitch, 6)]);
    fields.extend(k.iter().copied().zip(REFLECTION_BITS));
    fields
}

const fn repeat(energy: u8, pitch: u8) -> [(u8, u32); 3] {
    [(energy, 4), (1, 1), (pitch, 6)]
}

const STOP: (u8, u32) = (15, 4);

/// Voiced, repeated, unvoiced, silent, voiced again: every kind of
/// transition.
fn phrase() -> Vec<u8> {
    let mut fields = frame(12, 20, &[9, 20, 7, 10, 6, 9, 5, 3, 4, 2]);
    fields.extend(repeat(14, 35));
    fields.extend(frame(10, 0, &[18, 12, 6, 9]));
    fields.push((0, 4));
    fields.extend(repeat(11, 8));
    fields.push(STOP);
    pack(&fields)
}

/// Starts Speak External and stops right before the first frame.
fn speaking(rate: u8, bytes: &[u8]) -> Tms5220 {
    let mut chip = Tms5220::new();
    write(&mut chip, rate);
    write(&mut chip, 0x60);
    for &byte in bytes {
        write(&mut chip, byte);
    }
    let gone = 20 * (u32::try_from(bytes.len()).unwrap() + 2);
    chip.advance(80 * FRAME - gone);
    assert_eq!((chip.clock, chip.slot, chip.period), (0, 0, 0));
    chip
}

fn samples(chip: &mut Tms5220, count: usize) -> Vec<i16> {
    (0..count)
        .map(|_| {
            chip.advance(80);
            chip.output()
        })
        .collect()
}

/// FNV-1a over the samples, low byte first.
fn hash(samples: &[i16]) -> u64 {
    samples
        .iter()
        .flat_map(|sample| sample.to_le_bytes())
        .fold(0xcbf2_9ce4_8422_2325, |hash, byte| {
            (hash ^ u64::from(byte)).wrapping_mul(0x100_0000_01b3)
        })
}

#[test]
fn tables_have_the_documented_shape() {
    for (table, bits) in REFLECTION.iter().zip(REFLECTION_BITS) {
        assert_eq!(table.len(), 1 << bits);
        assert!(table.is_sorted());
    }
    assert!(PITCH.is_sorted());
    assert!(ENERGY[..15].is_sorted());
    // The checksum of the pulse table given with the die photographs.
    assert_eq!(PULSE.iter().sum::<i16>(), 0x3da);
}

#[test]
fn a_write_takes_sixteen_clocks() {
    let mut chip = Tms5220::new();
    assert!(chip.is_ready());
    assert_eq!(chip.status(), 0x60);
    chip.set_data(0x05);
    chip.set_write_strobe(true);
    chip.advance(15);
    assert!(!chip.is_ready());
    assert_eq!(chip.rate, 0);
    chip.advance(1);
    assert!(chip.is_ready());
    assert_eq!(chip.rate, 5);
    // The level alone does not write again.
    chip.set_data(0x02);
    chip.set_write_strobe(true);
    chip.advance(100);
    assert_eq!(chip.rate, 5);
}

#[test]
fn a_strobe_that_ends_early_writes_nothing() {
    let mut chip = Tms5220::new();
    chip.set_data(0x05);
    chip.set_write_strobe(true);
    chip.advance(10);
    chip.set_write_strobe(false);
    chip.advance(5);
    assert!(!chip.is_ready());
    chip.advance(1);
    assert!(chip.is_ready());
    assert_eq!(chip.rate, 0);
}

#[test]
fn speech_starts_with_the_ninth_byte() {
    let mut chip = Tms5220::new();
    write(&mut chip, 0x60);
    assert_eq!(chip.status(), 0x60);
    for count in 1..=8 {
        write(&mut chip, 0);
        assert_eq!(chip.status(), 0x40, "{count}");
    }
    write(&mut chip, 0);
    assert_eq!(chip.status(), 0x80);
}

#[test]
fn a_full_fifo_holds_the_bus() {
    // Silent frames use four bits each.
    let mut chip = speaking(0, &[0; 16]);
    assert_eq!(chip.fifo_count, 16);
    chip.set_data(0xa5);
    chip.set_write_strobe(true);
    // Two frames are read 25 samples into each of the next two frames.
    chip.advance(80 * (FRAME + 24));
    assert_eq!(chip.fifo_count, 16);
    assert!(!chip.is_ready());
    chip.advance(80 + 16);
    assert!(chip.is_ready());
    assert_eq!(chip.fifo_count, 16);
    let last = usize::from((chip.fifo_head + 15) % 16);
    assert_eq!(chip.fifo[last], 0xa5);
}

#[test]
fn a_stop_frame_ends_speak_external() {
    // Two silent frames, then the stop.
    let mut chip = speaking(0, &[0x00, 0x0f, 0, 0, 0, 0, 0, 0, 0]);
    chip.advance(80 * (2 * FRAME + 24));
    assert!(chip.speak);
    chip.advance(80);
    assert!(!chip.speak);
    assert_eq!(chip.status(), 0xc0, "the frame goes on");
    chip.advance(80 * 174);
    assert!(chip.external);
    chip.advance(80);
    assert_eq!(chip.status(), 0x40);
    chip.advance(80);
    assert_eq!(chip.output(), -1);
    // Bytes are commands again.
    write(&mut chip, 0x01);
    assert_eq!(chip.rate, 1);
}

#[test]
fn an_empty_fifo_ends_the_speech() {
    // 18 silent frames.
    let mut chip = speaking(0, &[0; 9]);
    chip.advance(80 * (17 * FRAME + 24));
    assert!(chip.speak);
    assert_eq!(chip.fifo_count, 1);
    chip.advance(80);
    assert!(!chip.speak);
    assert_eq!(chip.status(), 0xe0);
    chip.advance(80 * 175);
    assert_eq!(chip.status(), 0x60);
    assert!(!chip.external);
}

#[test]
fn speak_without_a_speech_rom_stops_by_itself() {
    let mut chip = Tms5220::new();
    write(&mut chip, 0x50);
    assert_eq!(chip.status(), 0xe0);
    chip.advance(80 * 2 * FRAME);
    assert_eq!(chip.status(), 0x60);
}

#[test]
fn a_rom_command_waits_for_the_end_of_speech() {
    let mut chip = Tms5220::new();
    write(&mut chip, 0x50);
    write(&mut chip, 0x10);
    assert!(chip.command_waits);
    // The next byte finds the command register full.
    chip.set_data(0x03);
    chip.set_write_strobe(true);
    chip.advance(80 * 2 * FRAME - 41);
    assert!(!chip.is_ready());
    chip.advance(1);
    assert!(!chip.command_waits);
    assert!(!chip.is_ready());
    chip.advance(16);
    assert!(chip.is_ready());
    assert_eq!(chip.rate, 3);
}

#[test]
fn reset_command_silences_the_chip() {
    let mut chip = Tms5220::new();
    write(&mut chip, 0x06);
    write(&mut chip, 0x50);
    write(&mut chip, 0x7f);
    assert_eq!(chip.status(), 0x60);
    assert_eq!(chip.rate, 0);
    assert_eq!(chip.clock, 60, "the clock divider runs on");
}

/// Reads frames until the stop and lists the samples between them.
fn frame_lengths(rate: u8, bytes: &[u8]) -> Vec<u32> {
    let mut chip = speaking(rate, bytes);
    let mut lengths = Vec::new();
    let mut length = 0;
    while chip.speak {
        let before = (chip.fifo_head, chip.fifo_bit);
        chip.advance(80);
        length += 1;
        if (chip.fifo_head, chip.fifo_bit) != before {
            lengths.push(length);
            length = 0;
        }
    }
    lengths
}

#[test]
fn the_rate_sets_the_length_of_a_frame() {
    let mut fields = Vec::from([(0, 4); 3]);
    fields.push(STOP);
    fields.extend([(0, 8); 7]);
    let bytes = pack(&fields);
    for (rate, length) in [(0, 200), (1, 150), (2, 100), (3, 50)] {
        let lengths = frame_lengths(rate, &bytes);
        assert_eq!(lengths[1..], [length; 3], "{rate}");
    }
    // One rate in front of each frame.
    let mut fields = Vec::new();
    for rate in [3, 1, 2, 0] {
        fields.extend([(rate, 2), (0, 4)]);
    }
    fields.extend([(0, 2), STOP]);
    fields.extend([(0, 8); 8]);
    let lengths = frame_lengths(4, &pack(&fields));
    assert_eq!(lengths[1..], [50, 150, 100, 200]);
}

#[test]
fn parameters_glide_between_frames_of_one_kind() {
    let k = [0; 10];
    let mut fields = frame(8, 1, &k);
    fields.extend(repeat(14, 1));
    fields.extend([STOP, (0, 8)]);
    let mut chip = speaking(0, &pack(&fields));
    // From silence the first frame jumps in its last period.
    chip.advance(80 * (FRAME - 1));
    assert_eq!(chip.energy, 0);
    chip.advance(80 * 3);
    assert_eq!((chip.energy, chip.pitch), (16, 0));
    chip.advance(80 * 22);
    assert_eq!(chip.pitch, 15);
    assert_eq!(chip.k[0], -501);
    assert_eq!(chip.k[9], -205);
    // The second one moves by 1/8 three times, 1/4 twice, 1/2 twice, then
    // all the way, always rounding down.
    let mut energies = Vec::new();
    for _ in 0..8 {
        chip.advance(80 * 25);
        energies.push(chip.energy);
    }
    assert_eq!(energies, [28, 38, 47, 63, 75, 94, 104, 114]);
}

#[test]
fn an_unvoiced_frame_drops_the_upper_stages() {
    let mut fields = frame(8, 30, &[31, 31, 15, 15, 15, 15, 15, 7, 7, 7]);
    fields.extend(frame(8, 0, &[0, 0, 0, 0]));
    fields.extend([STOP, (0, 8)]);
    let mut chip = speaking(0, &pack(&fields));
    chip.advance(80 * (FRAME + 24));
    assert_eq!(chip.k, [436, 506, 368, 506, 368, 409, 409, 409, 307, 307]);
    // K1 to K4 wait for the last period, and K5 to K10 go at once.
    chip.advance(80 * 25);
    assert_eq!(chip.k, [436, 506, 368, 506, 0, 0, 0, 0, 0, 0]);
    chip.advance(80 * 175);
    assert_eq!(chip.k, [-501, -328, -441, -328, 0, 0, 0, 0, 0, 0]);
}

#[test]
fn one_sample_through_the_filter() {
    let mut chip = Tms5220::new();
    chip.talking = true;
    chip.was_unvoiced = false;
    chip.pulse = 4;
    chip.pitch = 100;
    chip.filter_energy = 114;
    chip.energy = 7;
    // 114 * (0x4c << 6) / 512 = 1083, or 0x430 without the low bits.
    let mut flat = chip;
    flat.sample();
    assert_eq!(flat.delay[0], 1083);
    assert_eq!(flat.output(), 0x4387);
    assert_eq!(flat.filter_energy, 7);
    assert_eq!(flat.pulse, 5);
    // K1 = 1/2 takes half of the delayed sample, and gives half of the new
    // one to the next delay.
    chip.k[0] = 256;
    chip.delay[0] = 1000;
    chip.sample();
    assert_eq!(chip.delay[..3], [583, 1000 + 291, 0]);
}

#[test]
fn the_converter_clips() {
    for (sample, level) in [
        (0, 0),
        (15, 0),
        (16, 0x0102),
        (-1, -1),
        (2047, 0x7fff),
        (16383, 0x7fff),
        (-2048, -0x8000),
        (-16384, -0x8000),
    ] {
        assert_eq!(voice::convert(sample), level, "{sample}");
    }
}

#[test]
fn noise_has_the_longest_period() {
    let mut chip = Tms5220::new();
    chip.talking = true;
    chip.sample();
    assert_eq!(chip.noise, 0x0f25);
    chip.sample();
    assert_eq!(chip.noise, 0x1c97);
    // 20 and 8191 have no common factor, so the samples go through every
    // value too.
    let mut count = 2;
    while chip.noise != voice::NOISE_SEED {
        chip.slot = 0;
        chip.sample();
        count += 1;
    }
    assert_eq!(count, 8191);
}

/// The expected sound comes from a separate model in Python, written from
/// the same description before this one ran.
#[test]
fn a_phrase_sounds_like_the_reference_model() {
    for (rate, expected, marks) in [
        (
            0,
            0x8a4f_597a_4525_2f8b,
            [
                (210, 32767),
                (300, -19094),
                (420, -259),
                (640, -1033),
                (800, 8772),
                (1150, 1806),
            ],
        ),
        (
            2,
            0xdb4b_caad_150b_2796,
            [
                (199, 32767),
                (210, 19609),
                (300, 15996),
                (420, 0),
                (640, -1),
                (1150, -1),
            ],
        ),
    ] {
        let sound = samples(&mut speaking(rate, &phrase()), 1800);
        for (index, sample) in marks {
            assert_eq!(sound[index], sample, "{rate} {index}");
        }
        assert_eq!(hash(&sound), expected, "{rate}");
    }
}

#[test]
fn time_can_pass_in_steps_of_any_size() {
    let start = speaking(0, &phrase());
    let mut whole = start;
    whole.advance(80 * 1000 + 33);
    let mut parts = start;
    let mut left = 80 * 1000 + 33;
    for step in (1..).step_by(7) {
        let step = left.min(step);
        parts.advance(step);
        left -= step;
        if left == 0 {
            break;
        }
    }
    assert_eq!(whole, parts);
}

#[test]
fn state_layout_is_registered() {
    let lock = include_str!("../../../schemas/top-tms5220.lock");
    let digest = top_state::file::layout::<Tms5220>();
    let row = format!("54353232 {} {digest:016x}", Tms5220::VERSION);
    assert!(lock.lines().any(|entry| entry == row), "{row}");
}

struct Wire(Vec<u8>);

impl top_state::Put for Wire {
    fn put(&mut self, bytes: &[u8]) {
        self.0.extend_from_slice(bytes);
    }
}

#[test]
fn state_round_trip() {
    use top_state::Pod;

    let mut chip = speaking(0, &phrase());
    chip.advance(80 * 530 + 7);
    chip.set_data(0x42);
    chip.set_write_strobe(true);
    chip.advance(5);
    let mut wire = Wire(Vec::new());
    chip.put(&mut wire);
    let mut restored = Tms5220::new();
    restored.get(&mut wire.0.as_slice()).unwrap();
    assert_eq!(restored, chip);
    assert!(restored.validate().is_ok());
    assert_eq!(samples(&mut restored, 500), samples(&mut chip, 500));
}

#[test]
fn restored_state_is_checked() {
    let good = Tms5220::new();
    assert!(good.validate().is_ok());
    let damage: [fn(&mut Tms5220); 8] = [
        |chip| chip.fifo_count = 17,
        |chip| chip.slot = 25,
        |chip| chip.period = 8,
        |chip| chip.pitch_index = 64,
        |chip| chip.k_index[9] = 8,
        |chip| chip.energy = 115,
        |chip| chip.k[3] = 512,
        |chip| chip.noise = 0,
    ];
    for change in damage {
        let mut chip = good;
        change(&mut chip);
        assert!(chip.validate().is_err());
    }
}
