// SPDX-License-Identifier: MPL-2.0
//! Expected values come from the native section of the crate header (#462, §5
//! vectors and read masks) and from arithmetic on the documented clocks.

use super::*;
use top_state::{Pod, Put};

fn write(apu: &mut AgbApu, writes: &[(u8, u8)]) {
    for &(offset, value) in writes {
        apu.write_reg(offset, value);
    }
}

fn enabled() -> AgbApu {
    let mut apu = AgbApu::power_on([[0; 16]; 2]);
    write(&mut apu, &[(0x84, 0x80)]);
    apu
}

fn half(apu: &AgbApu, offset: u8) -> u16 {
    u16::from_le_bytes([apu.peek_reg(offset), apu.peek_reg(offset + 1)])
}

struct Bytes<'a>(&'a mut [u8]);

impl Put for Bytes<'_> {
    fn put(&mut self, data: &[u8]) {
        let (head, tail) = core::mem::take(&mut self.0).split_at_mut(data.len());
        head.copy_from_slice(data);
        self.0 = tail;
    }
}

fn restore(apu: &AgbApu) -> AgbApu {
    let mut bytes = [0; AgbApu::WIRE_LEN];
    apu.put(&mut Bytes(&mut bytes));
    let mut out = AgbApu::power_on([[0; 16]; 2]);
    out.get(&mut bytes.as_slice()).unwrap();
    <AgbApu as Stateful>::validate(&out, &()).unwrap();
    out
}

#[test]
fn native_reads_return_zero_for_unused_and_write_only_bits() {
    let mut apu = enabled();
    for offset in (0x60..=0x81).filter(|&offset| offset != 0x70) {
        apu.write_reg(offset, 0xff);
    }
    // Last, so the CH3 trigger above cannot move the bank bit.
    apu.write_reg(0x70, 0xff);
    for (offset, mask) in [
        (0x60, 0x007f),
        (0x62, 0xffc0),
        (0x64, 0x4000),
        (0x66, 0),
        (0x68, 0xffc0),
        (0x6a, 0),
        (0x6c, 0x4000),
        (0x6e, 0),
        (0x70, 0x00e0),
        (0x72, 0xe000),
        (0x74, 0x4000),
        (0x76, 0),
        (0x78, 0xff00),
        (0x7a, 0),
        (0x7c, 0x40ff),
        (0x7e, 0),
        (0x80, 0xff77),
    ] {
        assert_eq!(half(&apu, offset), mask, "offset {offset:#04x}");
    }
}

#[test]
fn wave_banks_swap_after_thirty_two_fetches() {
    let mut apu = enabled();
    // Bank bit clear exposes bank 1, bank bit set exposes bank 0.
    write(&mut apu, &[(0x90, 0xc5), (0x70, 0x40), (0x90, 0xa3)]);
    assert_eq!(apu.peek_reg(0x90), 0xa3);
    write(
        &mut apu,
        &[(0x70, 0xe0), (0x73, 0x80), (0x74, 0xff), (0x75, 0x87)],
    );
    assert_eq!(apu.peek_reg(0x90), 0xc5);
    assert_eq!(apu.stem_levels()[2], 0);
    apu.advance(1);
    assert_eq!(apu.stem_levels()[2], 24);
    apu.advance(1);
    assert_eq!(apu.stem_levels()[2], -60);
    apu.advance(30);
    assert_eq!(apu.peek_reg(0x90), 0xa3);
    apu.advance(1);
    assert_eq!(apu.stem_levels()[2], 48);
}

#[test]
fn wave_gain_centres_the_nibble_before_scaling() {
    let mut apu = enabled();
    write(
        &mut apu,
        &[
            (0x70, 0x40),
            (0x90, 0x08),
            (0x91, 0xf0),
            (0x70, 0x80),
            (0x73, 0x20),
            (0x74, 0xff),
            (0x75, 0x87),
        ],
    );
    for level in [-128, 0, 112] {
        apu.advance(1);
        assert_eq!(apu.stem_levels()[2], level);
    }
    // Codes 0, 2, 3 and the forced bit give gains 0, 2, 1 and 3 quarters.
    for (volume, level) in [(0x00, 0), (0x40, 56), (0x60, 28), (0x80, 84)] {
        apu.write_reg(0x73, volume);
        assert_eq!(apu.stem_levels()[2], level);
    }
}

#[test]
fn pulse_starts_high_at_phase_zero_in_every_duty() {
    let patterns: [[i16; 8]; 4] = [
        [120, -120, -120, -120, -120, -120, -120, -120],
        [120, 120, -120, -120, -120, -120, -120, -120],
        [120, 120, 120, 120, -120, -120, -120, -120],
        [120, 120, 120, 120, 120, 120, -120, -120],
    ];
    for (duty, pattern) in (0u8..4).zip(patterns) {
        let mut apu = enabled();
        write(
            &mut apu,
            &[(0x68, duty << 6), (0x69, 0xf0), (0x6c, 0xff), (0x6d, 0x87)],
        );
        assert_eq!(apu.stem_levels()[1], pattern[0]);
        // Idle trigger: the 2-tick period plus the 2-tick start delay.
        apu.advance(3);
        assert_eq!(apu.stem_levels()[1], pattern[0]);
        apu.advance(1);
        for &level in pattern.iter().skip(1) {
            assert_eq!(apu.stem_levels()[1], level, "duty {duty}");
            apu.advance(2);
        }
        assert_eq!(apu.stem_levels()[1], pattern[0]);
    }
}

#[test]
fn noise_sign_follows_the_shifted_out_bit() {
    let mut apu = enabled();
    write(&mut apu, &[(0x79, 0xf0), (0x7c, 0x00), (0x7d, 0x80)]);
    assert_eq!(apu.stem_levels()[3], 0);
    // Divisor code 0 clocks the LFSR at ticks 2, 6, 10, ...
    apu.advance(2);
    assert_eq!(apu.stem_levels()[3], -120);
    // The first one bit enters at bit 14 and leaves on clock 16.
    apu.advance(59);
    assert_eq!(apu.stem_levels()[3], -120);
    apu.advance(1);
    assert_eq!(apu.stem_levels()[3], 120);
}

#[test]
fn free_running_frame_sequencer_clocks_length_every_4096_ticks() {
    let start = |apu: &mut AgbApu| write(apu, &[(0x68, 0x3f), (0x69, 0xf0), (0x6d, 0xc0)]);
    let mut apu = enabled();
    start(&mut apu);
    assert_eq!(apu.peek_reg(0x84), 0x82);
    apu.advance(4095);
    assert_eq!(apu.peek_reg(0x84), 0x82);
    apu.advance(1);
    assert_eq!(apu.peek_reg(0x84), 0x80);

    // Power-on in the high half skips the first falling edge.
    let mut late = AgbApu::power_on([[0; 16]; 2]);
    late.advance(3000);
    write(&mut late, &[(0x84, 0x80)]);
    start(&mut late);
    late.advance(8191 - 3000);
    assert_eq!(late.peek_reg(0x84), 0x82);
    late.advance(1);
    assert_eq!(late.peek_reg(0x84), 0x80);
}

#[test]
fn live_envelope_writes_keep_the_volume_and_a_closed_dac_needs_a_trigger() {
    let mut apu = enabled();
    write(&mut apu, &[(0x69, 0x50), (0x6d, 0x80)]);
    assert_eq!(apu.stem_levels()[1], 40);
    apu.write_reg(0x69, 0x98);
    assert_eq!(apu.stem_levels()[1], 40);
    apu.write_reg(0x69, 0x00);
    assert_eq!((apu.active_mask(), apu.stem_levels()[1]), (0, 0));
    apu.write_reg(0x69, 0xf0);
    assert_eq!(apu.active_mask(), 0);
}

#[test]
fn power_off_clears_controls_and_keeps_both_banks() {
    let mut apu = enabled();
    write(
        &mut apu,
        &[
            (0x90, 0x11),
            (0x70, 0x40),
            (0x90, 0x22),
            (0x80, 0x77),
            (0x81, 0xff),
            (0x73, 0x80),
            (0x84, 0),
        ],
    );
    assert_eq!(half(&apu, 0x80), 0);
    assert_eq!(half(&apu, 0x70), 0);
    assert_eq!(half(&apu, 0x72), 0);
    assert_eq!(apu.wave_banks()[0][0], 0x22);
    assert_eq!(apu.wave_banks()[1][0], 0x11);
    assert_eq!(apu.peek_reg(0x90), 0x11);
    write(&mut apu, &[(0x70, 0xe0), (0x80, 0x77), (0x90, 0x33)]);
    assert_eq!(half(&apu, 0x70), 0);
    assert_eq!(half(&apu, 0x80), 0);
    assert_eq!(apu.peek_reg(0x90), 0x33);
}

#[test]
fn splits_and_restores_do_not_move_any_edge() {
    let mut whole = enabled();
    write(
        &mut whole,
        &[
            (0x90, 0x5a),
            (0x80, 0x77),
            (0x81, 0xff),
            (0x60, 0x11),
            (0x63, 0xf1),
            (0x64, 0x00),
            (0x65, 0x84),
            (0x69, 0x82),
            (0x6d, 0x86),
            (0x70, 0xa0),
            (0x73, 0x20),
            (0x74, 0x80),
            (0x75, 0x87),
            (0x79, 0xa3),
            (0x7c, 0x21),
            (0x7d, 0x80),
        ],
    );
    let mut split = whole;
    whole.advance(100_000);
    let mut left: u64 = 100_000;
    for chunk in [1u64, 7, 333, 2048, 4095].into_iter().cycle() {
        let step = chunk.min(left);
        split.advance(step);
        split = restore(&split);
        left -= step;
        if left == 0 {
            break;
        }
    }
    assert_eq!(split, whole);
}

#[test]
fn a_powered_state_stays_valid_at_every_tick() {
    let mut apu = AgbApu::power_on([[0; 16]; 2]);
    AgbApu::validate(&apu, &()).unwrap();
    apu.write_reg(0x84, 0x80);
    AgbApu::validate(&apu, &()).unwrap();
    for tick in 0..40_000 {
        apu.advance(1);
        assert!(AgbApu::validate(&apu, &()).is_ok(), "tick {tick}: {apu:?}");
    }
}
