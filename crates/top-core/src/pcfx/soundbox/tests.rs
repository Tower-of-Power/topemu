// SPDX-License-Identifier: MPL-2.0
//! Hand-derived vectors for the `HuC6230` ADPCM side and the mixer.

use super::mixer::{Mixer, PAIR_TICKS};
use super::*;
use alloc::vec::Vec;
use top_state::{Pod, Put, StateError};

/// The one-word KING stream of spec section 3, per channel.
#[derive(Clone, Copy)]
struct Stream {
    word: u16,
    enabled: [bool; 2],
    looped: bool,
}

impl Stream {
    fn new(word: u16) -> Self {
        Self {
            word,
            enabled: [true, false],
            looped: false,
        }
    }

    fn fetch(&mut self, channel: usize) -> Option<AdpcmGrant> {
        if !self.enabled[channel] {
            return None;
        }
        self.enabled[channel] = self.looped;
        Some(AdpcmGrant {
            word: self.word,
            end: true,
            intermediate: false,
        })
    }

    fn tick(&mut self, chip: &mut SoundBox, r50: u8) -> BaseTick {
        chip.tick(r50, |n| self.fetch(n))
    }
}

fn predictors(chip: &mut SoundBox, stream: &mut Stream, r50: u8, ticks: usize) -> Vec<i16> {
    (0..ticks)
        .map(|_| {
            stream.tick(chip, r50);
            chip.view().channels[0].predictor
        })
        .collect()
}

#[test]
fn ports_decode_mirrors_masks_and_the_psg_window() {
    let mut chip = SoundBox::new();
    for base in [0x100, 0x140, 0x180, 0x1C0] {
        assert_eq!(chip.write(base + 0x22, 0xFFFF), Write::SoundBox);
        assert_eq!(chip.peek(base + 0x22), Some(0x3F));
    }
    for (port, register) in [(0x100, 0), (0x101, 0), (0x10C, 6), (0x113, 9)] {
        assert_eq!(
            chip.write(port, 0x12AB),
            Write::Psg {
                register,
                value: 0xAB
            }
        );
    }
    for port in [0x114, 0x11F, 0x121, 0x12E, 0x13F] {
        assert_eq!(chip.write(port, 0xFF), Write::Ignored);
        assert_eq!(chip.peek(port), None);
    }
    for (port, value) in [(0x120, 1), (0x124, 2), (0x126, 3), (0x128, 4), (0x12A, 5)] {
        chip.write(port, value);
    }
    chip.write(0x12C, 0x46);
    assert_eq!(chip.view().channels[0].volume, [0x3F, 2]);
    assert_eq!(chip.view().channels[1].volume, [3, 4]);
    assert_eq!(chip.view().line_volume, [5, 6]);
    assert_eq!(chip.peek(0x100), None);
}

#[test]
fn base_ticks_keep_the_half_clock_phase() {
    let mut chip = SoundBox::new();
    for (half, clock) in [(2, 1), (1367, 684), (2732, 1366)] {
        assert_eq!(chip.next_due_half(), half);
        assert_eq!(chip.next_due_clock(), clock);
        chip.tick(0, |_| None);
    }
    chip.reset(10);
    assert_eq!(chip.next_due_half(), 22);
}

#[test]
fn one_word_stream_decodes_low_nibble_first_then_holds() {
    let mut chip = SoundBox::new();
    let mut stream = Stream::new(0x3210);
    let report = stream.tick(&mut chip, 0);
    assert!(report.fetched[0].is_some_and(|g| g.end));
    assert_eq!(report.fetched[1], None);
    assert_eq!(chip.view().channels[0].predictor, 16);
    assert_eq!(predictors(&mut chip, &mut stream, 0, 4), [48, 96, 160, 160]);
    assert_eq!(chip.view().channels[0].step_index, 0);
    assert_eq!(chip.view().channels[0].word, None);
}

#[test]
fn looped_word_restarts_on_the_fifth_tick() {
    let mut chip = SoundBox::new();
    let mut stream = Stream::new(0x3210);
    stream.looped = true;
    assert_eq!(
        predictors(&mut chip, &mut stream, 0, 5),
        [16, 48, 96, 160, 176]
    );
}

#[test]
fn disabling_drains_the_buffered_word() {
    let mut chip = SoundBox::new();
    let mut stream = Stream::new(0x3210);
    stream.looped = true;
    stream.tick(&mut chip, 0);
    stream.enabled[0] = false;
    assert_eq!(predictors(&mut chip, &mut stream, 0, 4), [48, 96, 160, 160]);
}

#[test]
fn channel_zero_is_served_first() {
    let mut chip = SoundBox::new();
    let mut order = Vec::new();
    chip.tick(0, |n| {
        order.push(n);
        Some(AdpcmGrant {
            word: [0x0001, 0x0009][n],
            ..AdpcmGrant::default()
        })
    });
    assert_eq!(order, [0, 1]);
    let view = chip.view();
    assert_eq!(view.channels[0].predictor, 32);
    assert_eq!(view.channels[1].predictor, -32);
    assert_eq!(view.channels[0].dac_code, 2052);
}

#[test]
fn interpolation_splits_the_increment() {
    let mut chip = SoundBox::new();
    chip.channels[0].index = 1;
    chip.write(0x120, 0x04);
    let mut stream = Stream::new(0x0009);
    // Divider 4: -(17 * 2 / 4) = -8, four times.
    assert_eq!(
        predictors(&mut chip, &mut stream, 0x08, 4),
        [-8, -16, -24, -32]
    );
    assert_eq!(chip.view().channels[0].step_index, 0);
}

#[test]
fn predictor_and_index_saturate() {
    let mut chip = SoundBox::new();
    chip.channels[0].predictor = 16000;
    chip.channels[0].index = 48;
    let mut stream = Stream::new(0x0007);
    assert_eq!(predictors(&mut chip, &mut stream, 0, 1), [16383]);
    assert_eq!(chip.view().channels[0].step_index, 48);
    let mut chip = SoundBox::new();
    chip.channels[0].predictor = -16000;
    chip.channels[0].index = 48;
    let mut stream = Stream::new(0x000F);
    assert_eq!(predictors(&mut chip, &mut stream, 0, 1), [-16384]);
}

#[test]
fn rate_changes_apply_at_the_next_reload() {
    let mut chip = SoundBox::new();
    let mut stream = Stream::new(0x1111);
    stream.looped = true;
    // Divider 8 for the first reload, then 2 written during the countdown.
    stream.tick(&mut chip, 0x0C);
    let changes: Vec<usize> = (1..13)
        .filter(|_| {
            let before = chip.view().channels[0].predictor;
            stream.tick(&mut chip, 0x04);
            chip.view().channels[0].predictor != before
        })
        .collect();
    assert_eq!(changes, [8, 10, 12]);
}

#[test]
fn every_divider_paces_nibbles() {
    for (r50, period) in [(0x00, 1), (0x04, 2), (0x08, 4), (0x0C, 8)] {
        let mut chip = SoundBox::new();
        let mut stream = Stream::new(0x1111);
        for tick in 0..=3 * period {
            stream.tick(&mut chip, r50);
            assert_eq!(
                usize::from(chip.view().channels[0].nibble),
                (tick / period + 1) % 4
            );
        }
    }
}

#[test]
fn reset_bit_keeps_the_queued_increment_and_consumes_data() {
    let mut chip = SoundBox::new();
    chip.write(0x120, 0x04);
    let mut stream = Stream::new(0x3217);
    // Divider 2: 16 * 8 / 2 = 64 per tick.
    stream.tick(&mut chip, 0x04);
    assert_eq!(chip.view().channels[0].pending, (64, 1));
    chip.write(0x120, 0x14);
    assert_eq!(chip.view().channels[0].predictor, 0);
    assert_eq!(chip.view().channels[0].step_index, 0);
    assert_eq!(chip.view().channels[0].nibble, 1);
    stream.tick(&mut chip, 0x04);
    assert_eq!(chip.view().channels[0].predictor, 64);
    // The next nibble is consumed with a zero increment.
    stream.tick(&mut chip, 0x04);
    let view = chip.view().channels[0];
    assert_eq!((view.predictor, view.step_index, view.nibble), (64, 0, 2));
    // A level that stays high does not clear the predictor again.
    chip.write(0x120, 0x14);
    assert_eq!(chip.view().channels[0].predictor, 64);
    chip.write(0x120, 0x04);
    assert_eq!(chip.view().channels[0].word, Some(0x3217));
}

#[test]
fn system_reset_keeps_only_the_queued_increment() {
    let mut chip = SoundBox::new();
    chip.write(0x120, 0x04);
    chip.write(0x122, 0x3F);
    let mut stream = Stream::new(0x0007);
    stream.tick(&mut chip, 0x04);
    chip.reset(0);
    let mut expected = SoundBox::new();
    expected.channels[0].increment = 64;
    expected.channels[0].count = 1;
    assert_eq!(chip, expected);
}

#[test]
fn gain_tables() {
    assert_eq!(adpcm_gain(0x00), 0);
    assert_eq!(adpcm_gain(0x1B), 0);
    assert_eq!(adpcm_gain(0x1C), 152);
    assert_eq!(adpcm_gain(0x2F), 4096);
    assert_eq!(adpcm_gain(0x3F), 65536);
    assert_eq!(line_gain(0), 0);
    assert_eq!(line_gain(1), 520);
    assert_eq!(line_gain(0x3F), 32768);
}

#[test]
fn gain_smoothing_emits_before_it_updates() {
    let mut chip = SoundBox::new();
    chip.write(0x122, 0x3F);
    chip.channels[0].predictor = -16000;
    let levels: Vec<i16> = (0..4)
        .map(|_| {
            chip.tick(0, |_| None);
            chip.view().channels[0].level[0]
        })
        .collect();
    // Y = 0, 2142824, 6426333, 10705568; products truncate toward zero.
    assert_eq!(levels, [0, -7, -23, -39]);
    assert_eq!(chip.view().channels[0].level[1], 0);
}

#[test]
fn mix_sums_each_side_in_q8_without_clipping() {
    let mut chip = SoundBox::new();
    chip.write(0x12A, 0x3F);
    chip.write(0x12C, 0x01);
    chip.set_line([1000, -1000]);
    chip.adpcm_level = [[100, -100], [20, -20]];
    // Left 1000 * 32768 / 256; right -1000 * 520 / 256 = -2031.25.
    assert_eq!(
        chip.levels([5, -5]),
        [125 * 256 + 128_000, -125 * 256 - 2031]
    );
    chip.set_line([i16::MAX, 0]);
    chip.adpcm_level = [[16383; 2]; 2];
    assert_eq!(
        chip.levels([i16::MAX, 0])[0],
        (32767 + 32766) * 256 + 4_194_176
    );
}

fn pairs(mixer: &mut Mixer, to: u64) -> Vec<[i16; 2]> {
    let mut out = Vec::new();
    mixer.advance(to, |_, pair| out.push(pair));
    out
}

#[test]
fn integrator_applies_the_dc_block_and_truncates_toward_zero() {
    let mut mixer = Mixer::default();
    mixer.set_level([1000 * 256, -1000 * 256]);
    assert!(pairs(&mut mixer, PAIR_TICKS - 1).is_empty());
    assert_eq!(
        pairs(&mut mixer, 3 * PAIR_TICKS),
        [[1000, -1000], [988, -988], [976, -976]]
    );
}

#[test]
fn integrator_weights_levels_by_time() {
    let mut mixer = Mixer::default();
    mixer.set_level([1000 * 256, 0]);
    assert!(pairs(&mut mixer, PAIR_TICKS / 2).is_empty());
    mixer.set_level([0, 0]);
    assert_eq!(pairs(&mut mixer, PAIR_TICKS), [[500, 0]]);
    assert_eq!(mixer.index(), 1);
}

#[test]
fn only_the_output_saturates() {
    let mut mixer = Mixer::default();
    mixer.set_level([81919 * 256, -81919 * 256]);
    let out = pairs(&mut mixer, 2 * PAIR_TICKS);
    assert_eq!(out, [[i16::MAX, i16::MIN]; 2]);
    assert_eq!(mixer.previous_out, [80_959, -80_959]);
}

struct Bytes(Vec<u8>);

impl Put for Bytes {
    fn put(&mut self, bytes: &[u8]) {
        self.0.extend_from_slice(bytes);
    }
}

fn restore<T: Pod>(value: &T, mut into: T) -> T {
    let mut bytes = Bytes(Vec::new());
    value.put(&mut bytes);
    assert_eq!(bytes.0.len(), T::WIRE_LEN);
    let mut source = bytes.0.as_slice();
    into.get(&mut source).unwrap();
    assert!(source.is_empty());
    into
}

/// Run base ticks and mixer pairs to grid tick `to`; a half clock is 616.
fn run(chip: &mut SoundBox, mixer: &mut Mixer, stream: &mut Stream, to: u64) -> Vec<[i16; 2]> {
    let mut out = Vec::new();
    while chip.next_due_half() * 616 <= to {
        mixer.advance(chip.next_due_half() * 616, |_, p| out.push(p));
        stream.tick(chip, 0x08);
        mixer.set_level(chip.levels([0, 0]));
    }
    mixer.advance(to, |_, p| out.push(p));
    out
}

#[test]
fn restore_during_a_partial_batch_continues_the_same_stream() {
    let mut chip = SoundBox::new();
    for (port, value) in [(0x120, 0x0C), (0x122, 0x3F), (0x128, 0x30)] {
        chip.write(port, value);
    }
    let mut mixer = Mixer::default();
    let mut stream = Stream::new(0x7F31);
    stream.enabled = [true, true];
    stream.looped = true;
    // Inside an output interval, a nibble countdown and a buffered word.
    let cut = 40 * 840_840 + 1234;
    run(&mut chip, &mut mixer, &mut stream, cut);
    assert_ne!(mixer.area, [0, 0]);
    assert!(chip.view().channels[0].word.is_some());
    let mut chip2 = restore(&chip, SoundBox::new());
    let mut mixer2 = restore(&mixer, Mixer::default());
    assert_eq!(chip2.validate(), Ok(()));
    assert_eq!(mixer2.validate(), Ok(()));
    let mut stream2 = stream;
    let end = cut + 60 * 840_840;
    let straight = run(&mut chip, &mut mixer, &mut stream, end);
    assert_eq!(run(&mut chip2, &mut mixer2, &mut stream2, end), straight);
    assert!(straight.iter().any(|p| *p != [0, 0]));
    assert_eq!((chip2, mixer2), (chip, mixer));
}

#[test]
fn invalid_states_are_rejected() {
    let mut chip = SoundBox::new();
    chip.channels[1].nibble = 2;
    assert_eq!(chip.validate(), Err(StateError::InvalidScalar));
    let mut chip = SoundBox::new();
    chip.filters[0][0].output = (1 << 32) + 1;
    assert_eq!(chip.validate(), Err(StateError::InvalidScalar));
    let mixer = Mixer {
        at: PAIR_TICKS,
        ..Mixer::default()
    };
    assert_eq!(mixer.validate(), Err(StateError::InvalidScalar));
}

/// Behaviour 5: one unity DDA voice, one ADPCM channel and the CD-DA line.
#[test]
fn psg_adpcm_and_line_add_without_clipping_and_mute_apart() {
    let mut voice = super::psg();
    for (register, data) in [(0, 0), (1, 0xFF), (5, 0xFF), (4, 0xDF), (6, 0x1F)] {
        voice.write(register, data);
    }
    // trunc(31 * 255 * 128 * 8 * 681 / (6 * 1000 * 255))
    let level = psg_level(&voice, AudioMix::ALL.psg);
    assert_eq!(level, [3602; 2]);
    assert_eq!(psg_level(&voice, 0), [0; 2]);

    let mut chip = SoundBox::new();
    for port in [0x122, 0x124, 0x12A, 0x12C] {
        chip.write(port, 0x3F);
    }
    let mut stream = Stream::new(0x7777);
    stream.looped = true;
    for _ in 0..64 {
        stream.tick(&mut chip, 0);
    }
    chip.set_line([12_000, -4_616]);
    let adpcm = chip.view().channels[0].level.map(i32::from);
    assert!(adpcm[0] > 0);
    let line = [1_536_000, -590_848];
    assert_eq!(
        chip.levels(level),
        core::array::from_fn(|side| (3602 + adpcm[side]) * 256 + line[side])
    );
    let mix = AudioMix {
        adpcm: 0,
        ..AudioMix::ALL
    };
    assert_eq!(
        chip.levels_masked(level, mix),
        core::array::from_fn(|side| 3602 * 256 + line[side])
    );
}
