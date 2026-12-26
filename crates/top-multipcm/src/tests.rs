// SPDX-License-Identifier: MPL-2.0
//! Synthetic vectors for the single-source model in the module header.
//! The tests pin provisional choices, including U-5792 and U-5741.

extern crate std;
use super::*;
use top_state::{Pod, Put, file};

#[test]
fn standalone_layout_matches_shared_lock() {
    file::assert_locked_layout(MultiPcm::CHUNK, MultiPcm::VERSION, file::layout::<State>());
}

const HZ: u32 = 10_000_000;
// Four samples at 0x2000, loop from sample 1. Instant attack, key scaling off.
const HEADER: [u8; 12] = [0, 0x20, 0, 0, 1, 0xff, 0xfc, 0, 0xf0, 0, 0xff, 0];

fn bytes(addr: u32) -> u8 {
    match addr {
        0..=11 => HEADER[addr as usize],
        0x2000..=0x2003 => [0x40, 0x80, 0x10, 0x20][addr as usize - 0x2000],
        _ => panic!("unexpected fetch {addr:x}"),
    }
}

fn write(chip: &mut MultiPcm, reg: u8, value: u8) {
    chip.write(2, reg, &mut bytes);
    chip.write(0, value, &mut bytes);
}

fn start(chip: &mut MultiPcm) {
    write(chip, 1, 0);
    write(chip, 3, 0x10);
    write(chip, 4, 0x80);
}

#[test]
fn every_selector_and_hole_with_upper_bits_set() {
    let mut chip = MultiPcm::new(HZ);
    let mut count = 0;
    for slot in 0..32 {
        chip.write(1, 0xe0 | slot, &mut bytes);
        if matches!(slot, 7 | 15 | 23 | 31) {
            let before = chip.state.voices;
            for reg in 0..=10 {
                chip.write(2, reg, &mut bytes);
                chip.write(0, 0xff, &mut |_| panic!("hole read the directory"));
            }
            assert_eq!(chip.state.voices, before);
        } else {
            write(&mut chip, 0, slot + 1);
            assert_eq!(chip.voice(count).unwrap().registers[0], slot + 1);
            count += 1;
        }
    }
    assert_eq!(count, 28);
    assert!(chip.voice(count).is_none());
    assert_eq!(chip.read(), 0);
}

#[test]
fn register_07_sets_attack_and_0a_alone_sets_tremolo() {
    let mut chip = MultiPcm::new(HZ);
    start(&mut chip);
    write(&mut chip, 7, 0x07);
    write(&mut chip, 4, 0x80);
    for _ in 0..8 {
        chip.next_frame(&mut bytes);
    }
    let voice = chip.voice(0).unwrap();
    assert_eq!(voice.stage, Stage::Attack);
    assert_eq!(voice.phases, [0, 0]);
    write(&mut chip, 7, 0xf0);
    write(&mut chip, 10, 7);
    write(&mut chip, 11, 0xff);
    write(&mut chip, 255, 0xff);
    let sample = chip.next_frame(&mut bytes);
    let voice = chip.voice(0).unwrap();
    assert_eq!(voice.registers[7..], [0xf0, 0, 0xff, 7]);
    assert_eq!(voice.stage, Stage::Decay);
    assert!(voice.phases[1] > 0);
    assert!(sample[0] < 0 && sample[0] > -8192);
}

#[test]
fn ninth_index_bit_latches_only_on_instrument_write() {
    let mut chip = MultiPcm::new(HZ);
    write(&mut chip, 2, 1);
    chip.write(2, 1, &mut bytes);
    let mut addresses = std::vec::Vec::new();
    chip.write(0, 255, &mut |addr| {
        addresses.push(addr);
        HEADER[(addr - 511 * 12) as usize]
    });
    write(&mut chip, 2, 0);
    assert!(addresses.into_iter().eq(511 * 12..512 * 12));
    let voice = chip.voice(0).unwrap();
    assert_eq!(voice.descriptor, HEADER);
    assert_eq!(voice.registers[6..], HEADER[7..]);
    assert_eq!(voice.start_address(), 0x2000);
    assert_eq!((voice.loop_start(), voice.length()), (1, 4));
}

#[test]
fn packed_signed_pairs_and_address_wrap() {
    let mut chip = MultiPcm::new(HZ);
    let mut header = HEADER;
    header[..3].fill(0xff);
    chip.write(2, 1, &mut bytes);
    chip.write(0, 0, &mut |a| header[a as usize]);
    write(&mut chip, 3, 0x10);
    write(&mut chip, 4, 128);
    let mut bus = |a| match a {
        0x3f_ffff => 0x7f,
        0 => 0x3a,
        1 => 0x80,
        2 | 3 => 0,
        _ => panic!("invalid address"),
    };
    assert_eq!(chip.next_frame(&mut bus), [0; 2]);
    assert_eq!(chip.next_frame(&mut bus), [0x7fa0 / 4; 2]);
    assert_eq!(chip.next_frame(&mut bus), [(-32768 + 0x30) / 4; 2]);
}

#[test]
fn fractional_interpolation_across_loop_and_multiple_wraps() {
    let mut chip = MultiPcm::new(HZ);
    start(&mut chip);
    write(&mut chip, 3, 0x18); // 1.5 samples/frame
    for value in [0, -2048, -8192, -3072, -8192] {
        assert_eq!(chip.next_frame(&mut bytes), [value; 2]);
    }
    assert_eq!(chip.voice(0).unwrap().position, 3 * UNIT / 2);
    write(&mut chip, 3, 0x80); // 128 samples/frame
    chip.next_frame(&mut bytes);
    assert_eq!(chip.voice(0).unwrap().position, 7 * UNIT / 2);
    write(&mut chip, 3, 0x90); // minimum octave, FNS = 1
    write(&mut chip, 2, 4);
    chip.next_frame(&mut bytes);
    assert_eq!(chip.voice(0).unwrap().position, 7 * UNIT / 2 + 1025);
}

#[test]
fn stereo_pan_mute_and_sum_saturate_only_at_output() {
    let mut chip = MultiPcm::new(HZ);
    start(&mut chip);
    chip.next_frame(&mut bytes);
    for (pan, expected) in [(7, [0, 4096]), (9, [-8192, 0]), (8, [0, 0]), (0, [2048; 2])] {
        write(&mut chip, 0, pan << 4);
        assert_eq!(chip.next_frame(&mut bytes), expected);
    }
    for i in 0..28 {
        chip.write(1, i + i / 7, &mut bytes);
        start(&mut chip);
    }
    assert_eq!(chip.next_frame(&mut bytes), [0; 2]);
    assert_eq!(chip.next_frame(&mut bytes), [i16::MAX; 2]);
    assert_eq!(chip.next_frame(&mut bytes), [i16::MIN; 2]);
}

#[test]
fn two_instances_keep_independent_buses_and_live_bank_changes() {
    let mut a = MultiPcm::new(HZ);
    let mut b = MultiPcm::new(HZ);
    for (chip, base) in [(&mut a, 0x40), (&mut b, 0x50)] {
        chip.write(2, 1, &mut bytes);
        chip.write(0, 0, &mut |addr| if addr == 1 { base } else { bytes(addr) });
        write(chip, 3, 0x10);
        write(chip, 4, 128);
    }
    let mut bus_a = |addr| {
        assert!((0x4000..0x4004).contains(&addr));
        0x20
    };
    let mut bus_b = |addr| {
        assert!((0x5000..0x5004).contains(&addr));
        0xf0
    };
    a.next_frame(&mut bus_a);
    b.next_frame(&mut bus_b);
    assert_eq!(a.next_frame(&mut bus_a), [2048; 2]);
    assert_eq!(b.next_frame(&mut bus_b), [-1024; 2]);
    a.next_frame(&mut |_| 0x60);
    assert_eq!(a.next_frame(&mut bus_a), [6144; 2]);
    a.reset();
    assert_eq!(b.next_frame(&mut bus_b), [-1024; 2]);
}

#[test]
fn strobe_before_divider_edge_and_reset() {
    let mut chip = MultiPcm::new(8_000_000);
    for _ in 0..223 {
        assert_eq!(chip.clock(&mut bytes), None);
    }
    assert_eq!(chip.clocks_until_frame(), 1);
    start(&mut chip);
    assert_eq!(chip.clock(&mut bytes), Some([0; 2]));
    assert_eq!(chip.next_frame(&mut bytes), [4096; 2]);
    chip.clock(&mut bytes);
    chip.reset();
    assert_eq!(chip.clock_hz(), 8_000_000);
    assert_eq!(chip.state, State::reset(8_000_000));
    assert_eq!(chip.next_frame(&mut |_| panic!("idle")), [0; 2]);
}

#[test]
fn attack_decay_sustain_release_and_retrigger() {
    let mut chip = MultiPcm::new(HZ);
    start(&mut chip);
    write(&mut chip, 7, 0xef);
    write(&mut chip, 8, 0x10);
    write(&mut chip, 9, 0xfe);
    for _ in 0..100 {
        chip.next_frame(&mut bytes);
    }
    let voice = *chip.voice(0).unwrap();
    assert_eq!(voice.stage, Stage::Sustain);
    assert!((64 << 16..68 << 16).contains(&voice.envelope));
    chip.next_frame(&mut bytes);
    assert_eq!(chip.voice(0).unwrap().envelope, voice.envelope);
    write(&mut chip, 4, 0);
    assert_eq!(chip.voice(0).unwrap().stage, Stage::Release);
    for _ in 0..700 {
        chip.next_frame(&mut bytes);
    }
    assert_eq!(chip.voice(0).unwrap().stage, Stage::Off);
    write(&mut chip, 4, 128);
    chip.next_frame(&mut bytes);
    write(&mut chip, 1, 0);
    let voice = chip.voice(0).unwrap();
    assert_eq!(
        (voice.position, voice.previous, voice.stage),
        (0, 0, Stage::Attack)
    );
    assert_eq!(voice.registers[9], 0xff);
    write(&mut chip, 4, 0);
    assert_eq!(chip.voice(0).unwrap().stage, Stage::Off);
}

#[test]
fn scaling_and_both_level_ramp_directions() {
    let mut chip = MultiPcm::new(HZ);
    start(&mut chip);
    write(&mut chip, 7, 0x40);
    write(&mut chip, 5, 2);
    chip.next_frame(&mut bytes);
    let slow = *chip.voice(0).unwrap();
    assert_eq!(slow.level, 128);
    write(&mut chip, 9, 0xe0);
    chip.next_frame(&mut bytes);
    assert!(slow.envelope - chip.voice(0).unwrap().envelope > (672 << 16) - slow.envelope);
    for _ in 0..52 {
        chip.next_frame(&mut bytes);
    }
    assert_eq!(chip.voice(0).unwrap().level, dynamics::LEVEL_UNIT);
    write(&mut chip, 5, 0);
    for _ in 0..27 {
        chip.next_frame(&mut bytes);
    }
    assert_eq!(chip.voice(0).unwrap().level, 0);
    write(&mut chip, 5, 255);
    assert_eq!(chip.voice(0).unwrap().level, 127 * dynamics::LEVEL_UNIT);
}

#[test]
fn vibrato_and_tremolo_have_independent_clocked_phases() {
    let mut chip = MultiPcm::new(44100 * 224);
    start(&mut chip);
    write(&mut chip, 6, 0x3f);
    chip.next_frame(&mut bytes);
    let voice = chip.voice(0).unwrap();
    assert_eq!(voice.phases, [42 << 14, 0]);
    assert!(voice.position > UNIT);
    write(&mut chip, 6, 0x38);
    write(&mut chip, 10, 7);
    chip.next_frame(&mut bytes);
    assert_eq!(chip.voice(0).unwrap().phases, [42 << 14; 2]);
    let mut other = MultiPcm::new(44100 * 448);
    start(&mut other);
    write(&mut other, 6, 0x3f);
    other.next_frame(&mut bytes);
    assert_eq!(other.voice(0).unwrap().phases, [21 << 14, 0]);
}

#[test]
fn zero_length_word_means_65536_and_invalid_loops_are_silent() {
    let mut chip = MultiPcm::new(HZ);
    for word in [0_u16, 0xffff] {
        let mut header = HEADER;
        header[5..7].copy_from_slice(&word.to_be_bytes());
        chip.write(2, 1, &mut bytes);
        chip.write(0, 0, &mut |addr| header[addr as usize]);
        write(&mut chip, 4, 128);
        if word == 0 {
            assert_eq!(chip.voice(0).unwrap().length(), 65536);
            assert_eq!(chip.voice(0).unwrap().stage, Stage::Attack);
        } else {
            assert_eq!(chip.next_frame(&mut |_| panic!("bad loop")), [0; 2]);
        }
    }
}

struct Buffer(std::vec::Vec<u8>);
impl Put for Buffer {
    fn put(&mut self, data: &[u8]) {
        self.0.extend_from_slice(data);
    }
}

#[test]
fn both_codecs_resume_partial_frame_with_active_loop_ramp_and_lfos() {
    let mut chip = MultiPcm::new(HZ);
    chip.write(1, 30, &mut bytes);
    start(&mut chip);
    for (reg, value) in [(3, 0x18), (5, 0x60), (6, 0x3f), (10, 4)] {
        write(&mut chip, reg, value);
    }
    for _ in 0..13 {
        chip.next_frame(&mut bytes);
    }
    chip.write(2, 0, &mut bytes);
    for _ in 0..73 {
        assert_eq!(chip.clock(&mut bytes), None);
    }
    let mut saved = State::reset(HZ);
    chip.save_scalars(&mut saved);
    assert_ne!(saved.voices[27].position % UNIT, 0);
    for tagged in [true, false] {
        let mut buf = Buffer(std::vec::Vec::new());
        let mut decoded = State::reset(HZ);
        if tagged {
            saved.put_file(&mut buf);
            decoded.get_file(&mut buf.0.as_slice()).unwrap();
        } else {
            saved.put(&mut buf);
            decoded.get(&mut buf.0.as_slice()).unwrap();
        }
        let mut resumed = MultiPcm::new(HZ);
        MultiPcm::validate(&decoded, resumed.config()).unwrap();
        resumed.load_scalars(&decoded);
        assert_eq!(resumed.state, saved);
        let mut direct = MultiPcm { state: saved };
        for part in [&mut direct, &mut resumed] {
            part.write(0, 0x70, &mut bytes);
            assert_eq!(part.voice(27).unwrap().registers[0], 0x70);
        }
        for _ in 0..224 * 100 {
            assert_eq!(resumed.clock(&mut bytes), direct.clock(&mut bytes));
        }
        assert_eq!(resumed.state, direct.state);
    }
}

#[test]
fn rejects_invalid_divider_clock_and_voice_state() {
    let initial = State::reset(HZ);
    assert_eq!(
        MultiPcm::validate(&initial, &1),
        Err(StateError::InvalidScalar)
    );
    let mut invalid = initial;
    invalid.elapsed = DIVIDER;
    assert!(!invalid.valid());
    invalid = initial;
    invalid.voices[27].stage = Stage::Attack;
    assert!(!invalid.valid());
    invalid = initial;
    invalid.voices[0].position = 65536 * UNIT;
    assert!(!invalid.valid());
    invalid = initial;
    invalid.voices[0].level = 128 * dynamics::LEVEL_UNIT;
    assert!(!invalid.valid());
}
