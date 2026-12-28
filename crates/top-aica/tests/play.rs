// SPDX-License-Identifier: MPL-2.0
//! Sample playback and timers. The expected values are worked out by hand
//! from the playback rules and the system architecture document.
use top_aica::common::{ARM_PENDING, ARM_RESET_PENDING, CommonRegs, Interrupt, TIMER_A, TIMER_B};
use top_aica::play::{Adpcm, Playback};
use top_aica::slot::SlotRegs;
use top_aica::{SOUND_RAM_LEN, Side};

const LOOP: u16 = 1 << 9;
const PCM8: u16 = 1 << 7;
const ADPCM: u16 = 2 << 7;
const STREAM: u16 = 3 << 7;

/// A slot at sample address 0x100.
fn slot(mode: u16, loop_start: u16, loop_end: u16, pitch: u16) -> SlotRegs {
    let mut slot = SlotRegs::cleared();
    slot.raw[0] = mode;
    slot.raw[1] = 0x100;
    slot.raw[2] = loop_start;
    slot.raw[3] = loop_end;
    slot.raw[6] = pitch;
    slot
}

fn memory(data: &[u8]) -> Vec<u8> {
    let mut memory = vec![0; SOUND_RAM_LEN as usize];
    memory[0x100..][..data.len()].copy_from_slice(data);
    memory
}

fn play(slot: &SlotRegs, memory: &[u8], count: usize) -> Vec<i16> {
    let mut play = Playback::start(slot, memory);
    (0..count).map(|_| play.step(slot, memory)).collect()
}

/// Numbers of the samples a PCM 8 slot reads, from data that counts up.
fn order(slot: &SlotRegs, count: usize) -> Vec<i16> {
    let data: Vec<u8> = (0..32).collect();
    let samples = play(slot, &memory(&data), count);
    samples.into_iter().map(|sample| sample / 256).collect()
}

#[test]
fn a_pcm_loop_restarts_at_the_start_in_place_of_the_end() {
    let looped = order(&slot(PCM8 | LOOP, 4, 0xA, 0), 14);
    assert_eq!(looped, [0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 4, 5, 6, 7]);
}

#[test]
fn pcm16_wraps_without_playing_the_word_past_the_buffer() {
    let slot = slot(LOOP, 0, 3, 0);
    let memory = memory(&[1, 0, 2, 0, 3, 0, 0xFF, 0x7F]);
    let mut voice = Playback::start(&slot, &memory);
    for _ in 0..3 {
        assert_eq!(voice.step(&slot, &memory), 1);
        assert_eq!(voice.step(&slot, &memory), 2);
        assert!(!voice.take_looped(), "lookahead cannot raise the flag");
        assert_eq!(voice.step(&slot, &memory), 3);
        assert_eq!(voice.position(), 0);
        assert!(voice.take_looped());
    }
}

#[test]
fn interpolation_crosses_the_pcm_seam_and_keeps_fractional_phase() {
    // At 1.5 samples per tick, positions are 0, 1.5, 3, 1.5, 3.
    let samples = play(&slot(PCM8 | LOOP, 1, 4, 512), &memory(&[0, 2, 4, 8, 99]), 5);
    assert_eq!(samples, [0, 768, 2048, 768, 2048]);
    // Half speed mixes the final sample with the first loop sample.
    let slow = slot(PCM8 | LOOP, 1, 3, 15 << 11);
    assert_eq!(
        play(&slow, &memory(&[0, 2, 8, 99]), 7),
        [0, 256, 512, 1280, 2048, 1280, 512]
    );
    assert_eq!(order(&slot(PCM8 | LOOP, 1, 2, 1 << 11), 4), [0, 1, 1, 1]);
}

#[test]
fn without_a_loop_the_slot_ends_after_the_loop_end() {
    let slot = slot(PCM8, 1, 3, 0);
    let memory = memory(&[1, 2, 3, 4, 5]);
    let mut play = Playback::start(&slot, &memory);
    let heard = [(); 6].map(|()| play.step(&slot, &memory) / 256);
    assert_eq!(heard, [1, 2, 3, 4, 0, 0]);
    assert!(!play.active());
    assert!(play.take_looped());
    assert!(!play.take_looped());
}

#[test]
fn the_octave_and_the_frequency_number_set_the_step() {
    let end = 0x1F;
    // Octave 1: every second sample.
    assert_eq!(order(&slot(PCM8, 0, end, 1 << 11), 4), [0, 2, 4, 6]);
    // Octave 0, one and a half samples: 0, 1.5, 3, 4.5.
    let samples = play(&slot(PCM8, 0, end, 512), &memory(&[0, 1, 2, 3, 4, 5, 6]), 4);
    assert_eq!(samples, [0, 384, 768, 1152]);
    // Octave -8: 256 output samples for one.
    let slow = play(&slot(PCM8, 0, end, 8 << 11), &memory(&[0, 1, 2]), 257);
    assert_eq!((slow[0], slow[1], slow[255], slow[256]), (0, 1, 255, 256));
}

#[test]
fn sixteen_bit_samples_are_little_endian() {
    let samples = play(&slot(0, 0, 9, 0), &memory(&[0x34, 0x12, 0x00, 0x80]), 2);
    assert_eq!(samples, [0x1234, i16::MIN]);
}

#[test]
fn adpcm_follows_the_formulas() {
    let mut decoder = Adpcm::START;
    // 127 × 15/8 = 238; the width grows to 127 × 614/256 = 304.
    assert_eq!(decoder.decode(0x7), 238);
    assert_eq!(decoder.width, 304);
    // 304 × 9/8 = 342 down; 304 × 307/256 = 364.
    assert_eq!(decoder.decode(0xC), 238 - 342);
    assert_eq!(decoder.width, 364);
    // 364 / 8 = 45 up; 364 × 230/256 = 327.
    assert_eq!(decoder.decode(0x0), -104 + 45);
    assert_eq!(decoder.width, 327);
}

#[test]
fn adpcm_stays_inside_its_limits() {
    let mut decoder = Adpcm::START;
    decoder.decode(0);
    assert_eq!(decoder.width, 127);
    for _ in 0..12 {
        decoder.decode(7);
    }
    assert_eq!((decoder.value, decoder.width), (32_767, 24_576));
    for _ in 0..3 {
        decoder.decode(15);
    }
    assert_eq!(decoder.value, -32_768);
}

#[test]
fn adpcm_reads_the_low_half_first() {
    let samples = play(&slot(ADPCM, 0, 9, 0), &memory(&[0xC7, 0x00]), 3);
    assert_eq!(samples, [238, -104, -59]);
}

#[test]
fn an_adpcm_loop_repeats_and_a_stream_goes_on() {
    // Codes 7, C, 0, 1, 2, 3 and a loop from 1 to 5.
    let memory = memory(&[0xC7, 0x10, 0x32]);
    let looped = play(&slot(ADPCM | LOOP, 1, 5, 0), &memory, 14);
    assert_eq!(looped[2..6], looped[6..10]);
    assert_eq!(looped[2..6], looped[10..14]);

    let stream = play(&slot(STREAM | LOOP, 1, 5, 0), &memory, 10);
    assert_eq!(stream[..6], looped[..6]);
    let mut decoder = Adpcm::START;
    let straight = [7, 0xC, 0, 1, 2, 3, 0, 1, 2, 3].map(|code| decoder.decode(code));
    assert_eq!(stream, straight);
}

#[test]
fn a_timer_interrupts_when_it_turns_over() {
    let mut regs = CommonRegs::power_on();
    // Timer A every sample, timer B every eighth.
    regs.write(Side::Main, TIMER_A, 0xFE);
    regs.write(Side::Main, TIMER_B, (3 << 8) | 0xFF);
    let pending = |regs: &CommonRegs| regs.read(Side::Arm, ARM_PENDING).unwrap();
    let mut seen = Vec::new();
    for sample in 1..=8 {
        regs.clock_sample();
        if pending(&regs) & Interrupt::TimerA.mask() != 0 {
            seen.push((sample, 'A'));
        }
        if pending(&regs) & Interrupt::TimerB.mask() != 0 {
            seen.push((sample, 'B'));
        }
        // Every sample asks for its own interrupt.
        assert_ne!(pending(&regs) & Interrupt::Sample.mask(), 0);
        regs.write(Side::Arm, ARM_RESET_PENDING, 0x7FF);
    }
    // A goes on from zero, 256 samples to the next one.
    assert_eq!(seen, [(2, 'A'), (8, 'B')]);
    for _ in 8..258 {
        regs.clock_sample();
    }
    assert_ne!(pending(&regs) & Interrupt::TimerA.mask(), 0);
}
