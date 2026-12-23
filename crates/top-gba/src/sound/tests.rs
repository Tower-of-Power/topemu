// SPDX-License-Identifier: MPL-2.0
//! The module header's test vectors (numbered as there) and the #495 gates.
//! Vector 5 is the DMA controller's; its sound side is the refill gate.

use alloc::{vec, vec::Vec};

use super::*;
use top_state::{Pod, Put};

const T0: TimerId = TimerId::Timer0;
const T1: TimerId = TimerId::Timer1;
const NOW: MasterCycle = MasterCycle(0);

fn write(sound: &mut Sound, offset: u16, size: Size, value: u32) {
    sound.mmio(
        NOW,
        Mmio::Write {
            offset,
            size,
            value,
        },
    );
}

fn read16(sound: &Sound, offset: u16) -> u32 {
    let reply = sound.peek(NOW, offset, Size::Word);
    assert_eq!(reply.decoded_lanes, 3);
    reply.value
}

fn control(sound: &mut Sound, value: u16) {
    write(sound, 0x82, Size::Word, value.into());
}

fn queue_a(sound: &mut Sound, word: u32) {
    write(sound, 0xa0, Size::Long, word);
}

fn queue_b(sound: &mut Sound, word: u32) {
    write(sound, 0xa4, Size::Long, word);
}

fn enabled() -> Sound {
    let mut sound = Sound::power_on();
    write(&mut sound, 0x84, Size::Byte, 0x80);
    sound
}

fn pop_a(sound: &mut Sound) -> i8 {
    sound.timer_overflow(NOW, T0);
    sound.fifo(0).sample()
}

fn requests(a: bool, b: bool) -> FifoRequests {
    FifoRequests { a, b }
}

struct Bytes<'a>(&'a mut [u8]);

impl Put for Bytes<'_> {
    fn put(&mut self, data: &[u8]) {
        let (head, tail) = core::mem::take(&mut self.0).split_at_mut(data.len());
        head.copy_from_slice(data);
        self.0 = tail;
    }
}

fn through_wire<T: Pod>(value: &T, mut out: T) -> T {
    let mut bytes = vec![0; T::WIRE_LEN];
    value.put(&mut Bytes(&mut bytes));
    out.get(&mut bytes.as_slice()).unwrap();
    out
}

/// Save both chunks and load them into a fresh device.
fn restore(sound: &Sound) -> Sound {
    let mut out = Sound::power_on();
    let psg = through_wire(sound.psg(), *out.psg());
    <AgbApu as Stateful>::validate(&psg, &()).unwrap();
    let mut saved = SoundState::COLD;
    sound.save_scalars(&mut saved);
    let saved = through_wire(&saved, SoundState::COLD);
    <Sound as Stateful>::validate(&saved, &()).unwrap();
    out.psg_mut().load_scalars(&psg);
    out.load_scalars(&saved);
    assert_eq!(&out, sound);
    out
}

/// Latches and samples before reference edge `cut`; a sample goes first on a
/// shared edge (ADR-0034 rows 1 and 3). No STOP, so cycle `c` is edge `375 c`.
fn run_to(sound: &mut Sound, cut: u64, out: &mut Vec<PcmSample>) {
    loop {
        let sample = sound.next_sample_edge().edge();
        let latch = sound.next_deadline().unwrap().0 * GbaTimebase::MASTER_CYCLE;
        if sample.min(latch) >= cut {
            break;
        }
        if sample <= latch {
            out.push(sound.publish_sample(GbaCut::new(sample)).unwrap());
        } else {
            sound.latch_pwm(MasterCycle(latch / GbaTimebase::MASTER_CYCLE));
        }
    }
}

fn frames(samples: &[PcmSample]) -> Vec<[i16; 2]> {
    samples.iter().map(|sample| sample.frame).collect()
}

/// Sample 64 on A, full gain, left only: mix 256, so a level of 16384.
fn left_tone() -> Sound {
    let mut sound = enabled();
    control(&mut sound, 0x0204);
    queue_a(&mut sound, 0x40);
    sound.timer_overflow(NOW, T0);
    sound
}

#[test]
fn vector_1_masks_reset_strobes_and_master_off() {
    let mut sound = enabled();
    queue_a(&mut sound, 1);
    queue_b(&mut sound, 1);
    control(&mut sound, 0xffff);
    assert_eq!(read16(&sound, 0x82), 0x770f);
    assert_eq!(sound.fifo(0).queued_words(), 0);
    assert_eq!(sound.fifo(1).queued_words(), 0);
    write(&mut sound, 0x80, Size::Word, 0xffff);
    write(&mut sound, 0x88, Size::Word, 0xffff);
    assert_eq!(read16(&sound, 0x80), 0xff77);
    assert_eq!(read16(&sound, 0x88), 0xc3fe);
    write(&mut sound, 0x84, Size::Byte, 0);
    assert_eq!(read16(&sound, 0x80), 0);
    assert_eq!(read16(&sound, 0x82), 0x7700);
    assert_eq!(read16(&sound, 0x84), 0);
    assert_eq!(read16(&sound, 0x88), 0xc3fe);
}

#[test]
fn vector_2_timer_selection_and_byte_order() {
    let mut sound = enabled();
    control(&mut sound, 0x4000);
    queue_a(&mut sound, 0x7fff_8001);
    queue_b(&mut sound, 0x0000_00fe);
    for timer in [TimerId::Timer2, TimerId::Timer3] {
        assert_eq!(sound.timer_overflow(NOW, timer), requests(false, false));
    }
    assert_eq!((sound.fifo(0).sample(), sound.fifo(1).sample()), (0, 0));
    let held: [i8; 5] = core::array::from_fn(|_| pop_a(&mut sound));
    assert_eq!(held, [1, -128, -1, 127, 0]);
    sound.timer_overflow(NOW, T1);
    assert_eq!(sound.fifo(1).sample(), -2);
}

#[test]
fn vector_3_refill_is_judged_before_the_pop() {
    let mut sound = enabled();
    control(&mut sound, 0x4000);
    for word in 0..4 {
        queue_a(&mut sound, word);
    }
    assert_eq!(sound.timer_overflow(NOW, T0), requests(false, false));
    assert_eq!(
        (sound.fifo(0).queued_words(), sound.fifo(0).pipe_bytes()),
        (3, 3)
    );
    assert_eq!(sound.timer_overflow(NOW, T0), requests(true, false));
    assert_eq!(
        (sound.fifo(0).queued_words(), sound.fifo(0).pipe_bytes()),
        (3, 2)
    );

    let mut sound = enabled();
    for word in 0..3 {
        queue_a(&mut sound, word);
        queue_b(&mut sound, word);
    }
    assert_eq!(sound.timer_overflow(NOW, T0), requests(true, true));
}

#[test]
fn vector_4_cascaded_timers_are_separate_events() {
    let mut sound = enabled();
    control(&mut sound, 0x0400);
    assert_eq!(sound.timer_overflow(NOW, T0), requests(false, true));
    assert_eq!(sound.timer_overflow(NOW, T1), requests(true, false));
}

#[test]
fn vector_6_reset_keeps_the_pipe_and_an_eighth_word_clears_the_queue() {
    let mut sound = enabled();
    queue_a(&mut sound, 0x0403_0201);
    assert_eq!(pop_a(&mut sound), 1);
    control(&mut sound, 0x0800);
    let held: [i8; 4] = core::array::from_fn(|_| pop_a(&mut sound));
    assert_eq!(held, [2, 3, 4, 0]);
    for word in 0..7 {
        queue_a(&mut sound, word);
    }
    assert_eq!(sound.fifo(0).queued_words(), 7);
    queue_a(&mut sound, 7);
    assert_eq!(sound.fifo(0).queued_words(), 0);
    assert_eq!(pop_a(&mut sound), 0);
}

fn stems(levels: [i16; 4], routing: u8, volumes: [u8; 2]) -> PsgStems {
    PsgStems {
        digital: [0; 4],
        dac_enabled: 0x0f,
        active: 0x0f,
        routing,
        volumes,
        channels: levels.map(|level| [level; 2]),
        vin: [0; 2],
    }
}

#[test]
fn vector_7_signed_mix_floors_once_and_clips() {
    // CH1 and CH2 left at code 2, CH3 right at code 7; A half left, B full right.
    let psg = stems([-8, -16, 120, 0], 0x34, [3, 8]);
    let mixed = mix(&psg, 0x1208, [-128, 127]);
    assert_eq!(mixed, [-259, 538]);
    assert_eq!(mixed.map(|level| pwm_level(level, 0x0200)), [-16640, 32640]);
    let psg = stems([-8, 0, 0, 0], 0x10, [1, 1]);
    assert_eq!(mix(&psg, 0, [0, 0]), [-1, 0]);
}

#[test]
fn vector_8_clamp_and_silent_bias_in_every_mode() {
    let silent = stems([0; 4], 0, [1, 1]);
    let mixed = mix(&silent, 0x220c, [-128, -128]);
    assert_eq!(mixed, [-1024, 0]);
    assert_eq!(pwm_level(mixed[0], 0xc000 | 0x01fe), -32768);
    for mode in 0..4u16 {
        assert_eq!(pwm_level(0, (mode << 14) | 0x0200), 0);
    }
}

#[test]
fn vector_9_pending_latch_takes_the_new_mode() {
    let mut sound = enabled();
    assert_eq!(sound.next_deadline(), Some(MasterCycle(512)));
    sound.mmio(
        MasterCycle(500),
        Mmio::Write {
            offset: 0x88,
            size: Size::Word,
            value: 0xc200,
        },
    );
    assert_eq!(sound.next_deadline(), Some(MasterCycle(512)));
    sound.latch_pwm(MasterCycle(512));
    assert_eq!(sound.next_deadline(), Some(MasterCycle(576)));
}

#[test]
fn vector_9_box_integration_survives_a_split_and_a_restore() {
    let boundaries: Vec<u64> = (0..5).map(boundary).collect();
    assert_eq!(boundaries, [0, 349, 699, 1048, 1398]);
    assert_eq!(boundary(375), 131_072);

    for split in [None, Some(600)] {
        let mut sound = enabled();
        // Window 1 closes at cycle 349 and leaves at edge 131,072.
        assert_eq!(sound.publish_sample(GbaCut::new(131_071)), None);
        let first = sound.publish_sample(GbaCut::new(131_072)).unwrap();
        assert_eq!((first.index, first.frame), (0, [0, 0]));
        sound.integrate(512);
        sound.state.hold = [192, -192];
        if let Some(cycle) = split {
            sound.integrate(cycle);
            sound = restore(&sound);
        }
        let second = sound.publish_sample(GbaCut::new(262_144)).unwrap();
        assert_eq!((second.index, second.frame), (1, [102, -102]));
        let third = sound.publish_sample(GbaCut::new(393_216)).unwrap();
        assert_eq!((third.index, third.frame), (2, [192, -192]));
    }

    let mut sound = enabled();
    sound.publish_sample(GbaCut::new(131_072)).unwrap();
    sound.integrate(699);
    sound.state.hold = [192, -192];
    assert_eq!(
        sound.publish_sample(GbaCut::new(262_144)).unwrap().frame,
        [0, 0]
    );
    let third = sound.publish_sample(GbaCut::new(393_216)).unwrap();
    assert_eq!(third.frame, [192, -192]);
}

#[test]
fn vector_10_narrow_writes_commit_one_word() {
    let mut sound = enabled();
    control(&mut sound, 0x0800);
    write(&mut sound, 0xa2, Size::Word, 0x8123);
    assert_eq!(sound.fifo(0).queued_words(), 1);
    let held: [i8; 4] = core::array::from_fn(|_| pop_a(&mut sound));
    assert_eq!(held, [0, 0, 35, 0]);

    control(&mut sound, 0x0800);
    write(&mut sound, 0xa1, Size::Byte, 0x80);
    assert_eq!(sound.fifo(0).queued_words(), 1);
    let held: [i8; 4] = core::array::from_fn(|_| pop_a(&mut sound));
    assert_eq!(held, [0, -128, 0, 0]);
}

#[test]
fn master_off_gates_fifo_pops_and_psg_but_not_the_board_controls() {
    let mut sound = enabled();
    queue_a(&mut sound, 0x0403_0201);
    assert_eq!(pop_a(&mut sound), 1);
    write(&mut sound, 0x84, Size::Byte, 0);
    queue_a(&mut sound, 0x0807_0605);
    assert_eq!(sound.timer_overflow(NOW, T0), requests(false, false));
    assert_eq!(
        (sound.fifo(0).queued_words(), sound.fifo(0).sample()),
        (0, 1)
    );
    write(&mut sound, 0x80, Size::Word, 0xff77);
    control(&mut sound, 0x0002);
    write(&mut sound, 0x88, Size::Word, 0x4100);
    write(&mut sound, 0x90, Size::Word, 0xbeef);
    assert_eq!(read16(&sound, 0x80), 0);
    assert_eq!(read16(&sound, 0x82), 2);
    assert_eq!(read16(&sound, 0x88), 0x4100);
    assert_eq!(read16(&sound, 0x90), 0xbeef);
    // The pipe froze with the circuit.
    write(&mut sound, 0x84, Size::Byte, 0x80);
    assert_eq!(pop_a(&mut sound), 2);
}

#[test]
fn register_lanes_decode_as_the_board_table_lists() {
    let mut sound = enabled();
    control(&mut sound, 0x0302);
    write(&mut sound, 0x80, Size::Word, 0x1177);
    let pair = sound.peek(NOW, 0x80, Size::Long);
    assert_eq!((pair.value, pair.decoded_lanes), (0x0302_1177, 0x0f));
    for offset in [0x66, 0x6a, 0x6e, 0x76, 0x7a, 0x7e, 0x86, 0x8a] {
        assert_eq!(read16(&sound, offset), 0, "offset {offset:#05x}");
    }
    for offset in [0x8c, 0x8e, 0xa0, 0xa4] {
        assert_eq!(sound.peek(NOW, offset, Size::Word).decoded_lanes, 0);
    }
}

#[test]
fn psg_catches_up_at_the_access_and_peeks_change_nothing() {
    let mut sound = enabled();
    // CH2 with one length step left.
    write(&mut sound, 0x68, Size::Word, 0xf03f);
    write(&mut sound, 0x6c, Size::Word, 0xc000);
    let before = sound;
    let flags = |sound: &Sound, at| sound.peek(MasterCycle(at), 0x84, Size::Byte).value;
    assert_eq!(flags(&sound, 32_767), 0x82);
    assert_eq!(flags(&sound, 32_768), 0x80);
    assert_eq!(sound, before);
    let read = sound.mmio(
        MasterCycle(32_768),
        Mmio::Read {
            offset: 0x84,
            size: Size::Byte,
        },
    );
    assert_eq!(read.value, 0x80);
}

#[test]
fn latch_mixes_psg_and_direct_sound() {
    let mut sound = enabled();
    // CH2 at volume 15, high at phase 0, right side only at code 7, ratio 100%.
    write(&mut sound, 0x68, Size::Word, 0xf000);
    write(&mut sound, 0x80, Size::Word, 0x0207);
    control(&mut sound, 0x0206);
    queue_a(&mut sound, 0x40);
    sound.timer_overflow(NOW, T0);
    write(&mut sound, 0x6c, Size::Word, 0x8000);
    // Left 4 * 64 = 256; right floor(120 * 8 * 4 / 32) = 120.
    assert_eq!(sound.latch_pwm(MasterCycle(512)), [16384, 7680]);
    let stems = sound.stems();
    assert_eq!(stems.psg, [0, 120, 0, 0]);
    assert_eq!(stems.direct, [64, 0]);
    assert_eq!(stems.routed[1], [0, 3840]);
    assert_eq!(stems.routed[4], [8192, 0]);
}

/// Publish what is due, then take the pending latch.
fn latch_next(sound: &mut Sound) -> [i16; 2] {
    let latch = sound.next_deadline().unwrap();
    while sound.next_sample_edge().edge() <= latch.0 * GbaTimebase::MASTER_CYCLE {
        sound.publish_sample(sound.next_sample_edge()).unwrap();
    }
    sound.latch_pwm(latch)
}

/// Gate: PCM fed by timer pops and the four forced words of a sound DMA, with
/// a restore between every write.
#[test]
fn timer_refill_takes_four_words_across_restores() {
    let mut sound = enabled();
    // A full gain both sides on Timer 0; B on Timer 1.
    control(&mut sound, 0x4304);
    assert_eq!(sound.timer_overflow(NOW, T0), requests(true, false));
    let source = [0x0302_0100, 0x0706_0504, 0x0b0a_0908, 0x0f0e_0d0c];
    for (queued, word) in (1..).zip(source) {
        queue_a(&mut sound, word);
        sound = restore(&sound);
        assert_eq!(sound.fifo(0).queued_words(), queued);
    }
    for n in 0..16i16 {
        let request = sound.timer_overflow(NOW, T0);
        assert_eq!(request, requests(n != 0, false), "pop {n}");
        assert_eq!(i16::from(sound.fifo(0).sample()), n);
        // Mix 4n on both sides holds 256n.
        assert_eq!(latch_next(&mut sound), [256 * n; 2]);
        sound = restore(&sound);
    }
}

/// Gate: a pop, a FIFO reset and two refill requests on one edge.
#[test]
fn pop_precedes_a_reset_written_on_the_same_edge() {
    let mut sound = enabled();
    for word in 0..3 {
        queue_a(&mut sound, 0x1413_1211 + word);
        queue_b(&mut sound, 0x2423_2221 + word);
    }
    assert_eq!(sound.timer_overflow(NOW, T0), requests(true, true));
    control(&mut sound, 0x0800);
    sound = restore(&sound);
    assert_eq!(
        (sound.fifo(0).queued_words(), sound.fifo(0).sample()),
        (0, 0x11)
    );
    assert_eq!(
        (sound.fifo(1).queued_words(), sound.fifo(1).sample()),
        (2, 0x21)
    );
    assert_eq!(sound.timer_overflow(NOW, T0), requests(true, true));
    assert_eq!(
        (sound.fifo(0).sample(), sound.fifo(1).sample()),
        (0x12, 0x22)
    );
}

/// Gate: cuts around a 48 kHz boundary neither move nor repeat a sample.
#[test]
fn cuts_at_a_sample_boundary_match_an_unbroken_run() {
    // Silent until the latch at 512: window 2 holds 187 of its 350 periods.
    let expected = [[0, 0], [8753, 0], [16384, 0], [16384, 0]];
    let end = 4 * GbaTimebase::AUDIO_SAMPLE + 1;
    let mut whole = Vec::new();
    run_to(&mut left_tone(), end, &mut whole);
    assert_eq!(frames(&whole), expected);

    let edge = 2 * GbaTimebase::AUDIO_SAMPLE;
    // The area closes on cycle 699, before the sample's edge.
    let closed = boundary(2) * GbaTimebase::MASTER_CYCLE;
    for cut in [closed - 1, closed, closed + 1, edge - 1, edge, edge + 1] {
        let mut sound = left_tone();
        let mut out = Vec::new();
        run_to(&mut sound, cut, &mut out);
        assert_eq!(out.len(), if cut > edge { 2 } else { 1 }, "cut {cut}");
        run_to(&mut restore(&sound), end, &mut out);
        assert_eq!(out, whole, "cut {cut}");
    }
}

#[test]
fn stop_carries_silence_and_keeps_the_grid() {
    let mut sound = left_tone();
    let mut out = Vec::new();
    run_to(&mut sound, 393_217, &mut out);
    assert_eq!(out.len(), 3);
    sound.enter_stop(MasterCycle(1100));
    // Publish through edge 1,835,008; the oscillator resumes at period 5000.
    while sound.next_sample_edge().edge() < 5000 * GbaTimebase::MASTER_CYCLE {
        let at = sound.next_sample_edge();
        out.push(sound.publish_sample(at).unwrap());
    }
    sound = restore(&sound);
    sound.leave_stop(
        MasterCycle(1101),
        GbaCut::new(5000 * GbaTimebase::MASTER_CYCLE),
    );
    assert_eq!(sound.next_deadline(), Some(MasterCycle(1536)));
    out.push(sound.publish_sample(sound.next_sample_edge()).unwrap());
    // 52 of 350 periods ran in window 4, 242 of 349 in window 15.
    assert_eq!(out[3].frame, [2434, 0]);
    assert!(out[4..14].iter().all(|sample| sample.frame == [0, 0]));
    assert_eq!(out[14].frame, [11360, 0]);
    assert_eq!(out[14].index, 14);
}

#[test]
fn reset_keeps_the_sample_grid() {
    let mut sound = left_tone();
    let mut out = Vec::new();
    run_to(&mut sound, 262_145, &mut out);
    let next = sound.next_sample_edge();
    sound.reset(MasterCycle(700));
    assert_eq!(sound.next_sample_edge(), next);
    assert_eq!(sound.next_deadline(), Some(MasterCycle(1024)));
    assert_eq!(read16(&sound, 0x82), 0);
    assert_eq!(read16(&sound, 0x88), 0x0200);
    assert_eq!(sound.fifo(0).sample(), 0);
    restore(&sound);
}

#[test]
fn restore_rejects_impossible_state() {
    let mut state = SoundState::COLD;
    state.fifos[1].count = 8;
    assert_eq!(
        <Sound as Stateful>::validate(&state, &()),
        Err(StateError::InvalidScalar)
    );
    let mut state = SoundState::COLD;
    state.at = 349;
    assert_eq!(
        <Sound as Stateful>::validate(&state, &()),
        Err(StateError::InvalidScalar)
    );
}

#[test]
fn debugger_monitor_mixes_only_selected_pwm_sources_on_the_pcm_grid() {
    let mut sound = Sound::power_on();
    let mut monitor = SoundMonitor::new(&sound);
    sound.psg.write_reg(0x84, 0x80);
    let pwm = MonitorPwm {
        shares: [[1024, 0], [0, 0], [0, 0], [0, 0], [0, 2048], [0, 0]],
        bias: 0x200,
        powered: true,
    };
    assert_eq!(monitor.advance(GbaCut::new(0), &sound, Some(pwm), 1), None);
    let at = GbaCut::new(GbaTimebase::AUDIO_SAMPLE);
    let canonical = sound.publish_sample(at).unwrap();
    assert_eq!(canonical.frame, [0, 0]);
    assert_eq!(
        monitor.advance(at, &sound, None, 1),
        Some(PcmSample {
            index: 0,
            frame: [2048, 0]
        })
    );
}
