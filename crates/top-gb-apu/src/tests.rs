// SPDX-License-Identifier: MPL-2.0

use super::*;
use top_state::Put;

fn write(apu: &mut Apu, writes: &[(u8, u8)]) {
    for &(address, value) in writes {
        apu.write_gb_reg(address, value, BusContext::default());
    }
}

fn powered(variant: Variant) -> Apu {
    let mut apu = Apu::power_on(variant, [0; 16]);
    write(&mut apu, &[(0x26, 0x80)]);
    apu
}

fn step(apu: &mut Apu, ticks: u64) {
    apu.advance_apu_ticks(ticks, |_, _| {});
}

fn sequencer(apu: &mut Apu, count: u8) {
    for _ in 0..count {
        apu.div_apu_rising_edge();
        apu.div_apu_falling_edge();
    }
}

#[test]
fn sweep_immediate_and_second_overflow_and_negate() {
    let mut apu = powered(Variant::Dmg);
    write(
        &mut apu,
        &[(0x10, 0x11), (0x12, 0xf0), (0x13, 0x00), (0x14, 0x86)],
    );
    assert_eq!(apu.active_mask(), 0);

    write(&mut apu, &[(0x13, 0xe8), (0x14, 0x83)]);
    assert_eq!(apu.sweep.shadow, 1000);
    assert_eq!(apu.active_mask(), 1);
    sequencer(&mut apu, 3);
    assert_eq!(apu.frequency(0), 1500);
    assert_eq!(apu.active_mask(), 0);

    write(&mut apu, &[(0x10, 0x09), (0x14, 0x83)]);
    assert_eq!(apu.sweep.remaining, 8);
    assert_eq!(apu.active_mask(), 1);
    write(&mut apu, &[(0x10, 0x01)]);
    assert_eq!(apu.active_mask(), 0);
}

#[test]
fn sweep_shadow_ignores_frequency_writes_and_zero_shift_has_no_writeback() {
    let mut apu = powered(Variant::Dmg);
    write(
        &mut apu,
        &[(0x10, 0x19), (0x12, 0xf0), (0x13, 0x00), (0x14, 0x84)],
    );
    write(&mut apu, &[(0x13, 0x01)]);
    assert_eq!(apu.sweep.shadow, 1024);
    sequencer(&mut apu, 3);
    assert_eq!(apu.frequency(0), 512);
    write(&mut apu, &[(0x10, 0x18)]);
    sequencer(&mut apu, 4);
    assert_eq!(apu.frequency(0), 512);
}

#[test]
fn pulse_duty_initial_gate_phase_and_inactive_clock() {
    let expected = [
        [0, 0, 0, 0, 0, 0, 0, 15],
        [15, 0, 0, 0, 0, 0, 0, 15],
        [15, 0, 0, 0, 0, 15, 15, 15],
        [0, 15, 15, 15, 15, 15, 15, 0],
    ];
    for (duty, pattern) in (0u8..4).zip(expected) {
        let mut apu = powered(Variant::Dmg);
        write(
            &mut apu,
            &[(0x16, duty << 6), (0x17, 0xf0), (0x18, 0xff), (0x19, 0x87)],
        );
        assert_eq!(apu.digital_outputs()[1], 0);
        step(&mut apu, 4);
        for position in [1, 2, 3, 4, 5, 6, 7, 0] {
            assert_eq!(apu.digital_outputs()[1], pattern[position]);
            step(&mut apu, 2);
        }
        let position = apu.pulses[1].position;
        write(&mut apu, &[(0x19, 0x87)]);
        assert_eq!(apu.pulses[1].position, position);
        write(&mut apu, &[(0x16, (duty << 6) | 63), (0x19, 0x47)]);
        sequencer(&mut apu, 1);
        assert_eq!(apu.active_mask(), 0);
        step(&mut apu, 2);
        assert_eq!(apu.pulses[1].position, (position + 1) & 7);
    }
}

#[test]
fn wave_uses_stale_latch_then_exposes_only_the_fetch_byte() {
    let mut apu = powered(Variant::Dmg);
    write(
        &mut apu,
        &[
            (0x30, 0xa5),
            (0x31, 0xe7),
            (0x1a, 0x80),
            (0x1c, 0x20),
            (0x1d, 0xfe),
            (0x1e, 0x87),
        ],
    );
    step(&mut apu, 4);
    assert_eq!(apu.digital_outputs()[2], 0);
    assert_eq!(apu.peek_gb_reg(0x3f), 0xff);
    step(&mut apu, 1);
    assert_eq!(apu.digital_outputs()[2], 5);
    assert_eq!(apu.peek_gb_reg(0x3f), 0xa5);
    write(&mut apu, &[(0x3f, 0x39), (0x1c, 0x40)]);
    assert_eq!(apu.digital_outputs()[2], 2);
    step(&mut apu, 1);
    assert_eq!(apu.peek_gb_reg(0x30), 0xff);
    write(&mut apu, &[(0x3f, 0x81), (0x1a, 0)]);
    assert_eq!(apu.peek_gb_reg(0x30), 0x39);
    assert_eq!(apu.peek_gb_reg(0x3f), 0);
}

#[test]
fn wave_retrigger_copies_selected_byte_or_majority_block() {
    let mut apu = powered(Variant::Dmg);
    write(
        &mut apu,
        &[
            (0x30, 0x33),
            (0x31, 0x55),
            (0x34, 0x0f),
            (0x35, 0xf0),
            (0x36, 0x66),
            (0x37, 0x77),
            (0x1a, 0x80),
            (0x1d, 0xff),
            (0x1e, 0x87),
        ],
    );
    step(&mut apu, 3);
    write(&mut apu, &[(0x1e, 0x87)]);
    assert_eq!(apu.wave_ram[0], 0x33);
    step(&mut apu, 4);
    write(&mut apu, &[(0x1e, 0x87)]);
    assert_eq!(apu.wave_ram[0], 0x55);
    step(&mut apu, 12);
    write(&mut apu, &[(0x1e, 0x87)]);
    assert_eq!(&apu.wave_ram[..4], &[0x55, 0xf0, 0x66, 0x77]);
    assert_eq!(apu.wave_ram[4], 0x55);
}

#[test]
fn noise_prescaler_lfsr_width_and_high_shift_freeze() {
    for (control, first_feedback) in [(0, 0x4000), (8, 0x4040)] {
        let mut apu = powered(Variant::Dmg);
        write(&mut apu, &[(0x21, 0xf0), (0x22, control), (0x23, 0x80)]);
        step(&mut apu, 2);
        assert_eq!(apu.noise.shift_register, 0);
        step(&mut apu, 4);
        assert_eq!(apu.noise.shift_register, first_feedback);
        step(&mut apu, 28);
        assert_eq!(apu.digital_outputs()[3], if control == 8 { 15 } else { 0 });
        for shift in [0xe0, 0xf0] {
            let before = apu.noise.shift_register;
            write(&mut apu, &[(0x22, shift)]);
            step(&mut apu, 70_000);
            assert_eq!(apu.noise.shift_register, before);
        }
    }
}

#[test]
fn envelope_step_seven_pace_zero_and_zombie_wrap() {
    let mut apu = powered(Variant::Dmg);
    write(&mut apu, &[(0x17, 0xe9), (0x19, 0x80)]);
    sequencer(&mut apu, 7);
    assert_eq!(apu.envelopes[1].volume, 14);
    sequencer(&mut apu, 1);
    assert!(apu.envelopes[1].locked);
    write(&mut apu, &[(0x17, 0xf8)]);
    assert_eq!(apu.envelopes[1].volume, 0);
    write(&mut apu, &[(0x19, 0x80)]);
    assert_eq!(apu.envelopes[1].remaining, 8);
    sequencer(&mut apu, 64);
    assert_eq!(apu.envelopes[1].volume, 15);
}

#[test]
fn early_silicon_applies_bus_precharge_during_envelope_write() {
    let mut volumes = [0; 2];
    for (variant, result) in [Variant::Dmg, Variant::CgbE].into_iter().zip(&mut volumes) {
        let mut apu = powered(variant);
        write(&mut apu, &[(0x17, 0x50), (0x19, 0x80), (0x17, 0x51)]);
        *result = apu.envelopes[1].volume;
    }
    assert_eq!(volumes, [7, 4]);
}

#[test]
fn length_extra_clock_power_survival_and_skip_edge() {
    let mut apu = Apu::power_on(Variant::Dmg, [0x34; 16]);
    write(&mut apu, &[(0x16, 0xff), (0x17, 0xf0)]);
    assert_eq!(apu.peek_gb_reg(0x16), 0x3f);
    assert_eq!(apu.peek_gb_reg(0x17), 0);
    assert_eq!(apu.peek_gb_reg(0x26), 0x70);
    apu.set_div_apu_level(true);
    write(&mut apu, &[(0x26, 0xff), (0x17, 0xf0), (0x19, 0xc0)]);
    assert_eq!(apu.peek_gb_reg(0x26), 0xf2);
    apu.div_apu_falling_edge();
    assert_eq!(apu.voices[1].length, 1);
    sequencer(&mut apu, 1);
    assert_eq!(apu.active_mask(), 0);

    write(&mut apu, &[(0x16, 0x3f), (0x19, 0x80), (0x19, 0x40)]);
    assert_eq!(apu.active_mask(), 0);
    write(&mut apu, &[(0x19, 0xc0)]);
    assert_eq!(apu.voices[1].length, 63);
    write(&mut apu, &[(0x26, 0)]);
    assert_eq!(apu.voices[1].length, 63);
    assert_eq!(apu.peek_gb_reg(0x3f), 0x34);
    assert_eq!(apu.peek_gb_reg(0x26), 0x70);
}

#[test]
fn dac_nr50_nr51_and_vin_are_independent_stems() {
    let mut apu = powered(Variant::Dmg);
    write(
        &mut apu,
        &[(0x12, 0xf0), (0x17, 0xf0), (0x24, 0x8f), (0x25, 0x12)],
    );
    let stems = apu.current_stems([42, -31]);
    assert_eq!(stems.volumes, [1, 8]);
    assert_eq!(stems.channels, [[15, 0], [0, 15], [0; 2], [0; 2]]);
    assert_eq!(stems.vin, [42, -31]);
    assert_eq!(stems.dac_enabled, 3);
    assert_eq!(stems.active, 0);
    write(&mut apu, &[(0x17, 7), (0x19, 0x80)]);
    assert_eq!(apu.current_stems([0; 2]).channels[1], [0; 2]);
    assert_eq!(apu.read_pcm12(), 0xff);
}

struct Bytes<'a>(&'a mut [u8]);

impl Put for Bytes<'_> {
    fn put(&mut self, data: &[u8]) {
        let (head, tail) = core::mem::take(&mut self.0).split_at_mut(data.len());
        head.copy_from_slice(data);
        self.0 = tail;
    }
}

#[test]
fn gbap_wire_round_trip_preserves_pending_edges_and_validates() {
    let mut apu = powered(Variant::Dmg);
    write(
        &mut apu,
        &[(0x12, 0x91), (0x14, 0xc0), (0x1a, 0x80), (0x1e, 0x80)],
    );
    step(&mut apu, 13);
    apu.div_apu_rising_edge();
    let mut bytes = [0; Apu::WIRE_LEN];
    apu.put(&mut Bytes(&mut bytes));
    let mut staged = Apu::power_on(Variant::Dmg, [0; 16]);
    staged.get(&mut bytes.as_slice()).unwrap();
    Apu::validate(&staged, &Variant::Dmg).unwrap();
    let mut restored = Apu::power_on(Variant::Dmg, [0; 16]);
    restored.load_scalars(&staged);
    assert_eq!(apu, restored);
    step(&mut apu, 2143);
    step(&mut restored, 2143);
    assert_eq!(apu, restored);
    staged.wave.position = 32;
    assert_eq!(
        Apu::validate(&staged, &Variant::Dmg),
        Err(StateError::InvalidScalar)
    );
}

#[test]
fn cgb_pcm12_pcm34_readback_and_dmg_mask() {
    let mut cgb = powered(Variant::CgbE);
    // Start CH1 (50% duty, vol 10), CH2 (50% duty, vol 6), CH3 (wave $A5, 100%), CH4 (vol 12).
    write(
        &mut cgb,
        &[
            (0x11, 0x80),
            (0x12, 0xa0),
            (0x13, 0xff),
            (0x14, 0x87),
            (0x16, 0x80),
            (0x17, 0x60),
            (0x18, 0xff),
            (0x19, 0x87),
            (0x30, 0x95),
            (0x1a, 0x80),
            (0x1c, 0x20),
            (0x1d, 0xf8),
            (0x1e, 0x87),
            (0x21, 0xc0),
            (0x22, 0x08),
            (0x23, 0x80),
        ],
    );
    // Step pulses past initial suppression (duty 50% step 0 is high after first wrap -> step 1 is 0, step 5..7 & 0 high).
    step(&mut cgb, 12);
    let outs = cgb.digital_outputs();
    assert_eq!(cgb.read_pcm12(), (outs[1] << 4) | outs[0]);
    assert_eq!(cgb.read_pcm34(), (outs[3] << 4) | outs[2]);
    assert_eq!(cgb.peek_gb_reg(0x76), (outs[1] << 4) | outs[0]);
    assert_eq!(cgb.peek_gb_reg(0x77), (outs[3] << 4) | outs[2]);
    // CH3 played nibble from wave_ram[0] ($95 -> 5 or 9) and is nonzero.
    assert!(outs[2] != 0);

    // AGB-GB also exposes PCM12/PCM34; DMG/MGB return $FF.
    let mut agb = powered(Variant::AgbGbHost);
    assert_eq!(agb.read_pcm12(), 0x00);
    assert_eq!(agb.read_pcm34(), 0x00);
    let mut dmg = powered(Variant::Dmg);
    assert_eq!(dmg.read_pcm12(), 0xff);
    assert_eq!(dmg.read_pcm34(), 0xff);
}

#[test]
fn cgb_wave_ram_redirects_without_retrigger_corruption_and_agb_blocks() {
    let mut cgb = powered(Variant::CgbE);
    write(
        &mut cgb,
        &[
            (0x30, 0x33),
            (0x31, 0x55),
            (0x32, 0x77),
            (0x1a, 0x80),
            (0x1c, 0x20),
            (0x1d, 0xfe),
            (0x1e, 0x87),
        ],
    );
    // Step to fetch byte 0 (pos 1) then advance past fetch window: CGB STILL redirects all offsets to byte 0!
    step(&mut cgb, 6);
    assert_eq!(cgb.peek_gb_reg(0x3f), 0x33);
    write(&mut cgb, &[(0x3e, 0x9a)]);
    assert_eq!(cgb.wave_ram[0], 0x9a);
    assert_eq!(cgb.wave_ram[14], 0x00);

    // Retrigger on remaining == 1 does NOT corrupt wave RAM on CGB (unlike DMG/MGB).
    let before = cgb.wave_ram;
    while cgb.wave.remaining != 1 {
        step(&mut cgb, 1);
    }
    write(&mut cgb, &[(0x1e, 0x87)]);
    assert_eq!(cgb.wave_ram, before);

    // AGB-GB returns $FF and ignores writes for all of $FF30-$FF3F while CH3 is active.
    let mut agb = powered(Variant::AgbGbHost);
    write(
        &mut agb,
        &[
            (0x30, 0xab),
            (0x1a, 0x80),
            (0x1c, 0x20),
            (0x1d, 0xfe),
            (0x1e, 0x87),
        ],
    );
    step(&mut agb, 5);
    assert_eq!(agb.peek_gb_reg(0x30), 0xff);
    write(&mut agb, &[(0x30, 0x12)]);
    assert_eq!(agb.wave_ram[0], 0xab);
}

#[test]
fn cgb_revisions_power_off_lengths_early_extra_clock_and_stop_clock() {
    // CGB clears length counters on NR52 power-off and ignores NRx1 while powered off.
    let mut cgb = powered(Variant::CgbE);
    write(&mut cgb, &[(0x16, 0x20)]);
    assert_eq!(cgb.voices[1].length, 32);
    write(&mut cgb, &[(0x26, 0x00)]);
    assert_eq!(cgb.voices[1].length, 0);
    write(&mut cgb, &[(0x16, 0x10)]);
    assert_eq!(cgb.voices[1].length, 0);

    // CGB-0/A/B extra length clock fires on NR14..NR34 write even when bit 6 is 0 (odd next step).
    for (variant, expect_extra) in [
        (Variant::Cgb0, true),
        (Variant::CgbB, true),
        (Variant::CgbC, false),
        (Variant::CgbE, false),
    ] {
        let mut apu = powered(variant);
        sequencer(&mut apu, 1); // step is now 1 (odd -> extra clock window)
        write(&mut apu, &[(0x16, 0x3e), (0x19, 0x00)]); // len=2, bit6=0
        let expected = if expect_extra { 1 } else { 2 };
        assert_eq!(apu.voices[1].length, expected);
    }

    // During STOP, CGB keeps the 2 MHz APU clock running while DMG freezes it.
    let mut cgb_stop = powered(Variant::CgbE);
    write(
        &mut cgb_stop,
        &[(0x16, 0x80), (0x17, 0xf0), (0x18, 0xff), (0x19, 0x87)],
    );
    cgb_stop.set_stopped(true);
    let pos_before = cgb_stop.pulses[1].position;
    step(&mut cgb_stop, 8);
    assert_ne!(cgb_stop.pulses[1].position, pos_before);

    let mut dmg_stop = powered(Variant::Dmg);
    write(
        &mut dmg_stop,
        &[(0x16, 0x80), (0x17, 0xf0), (0x18, 0xff), (0x19, 0x87)],
    );
    dmg_stop.set_stopped(true);
    let dmg_pos = dmg_stop.pulses[1].position;
    step(&mut dmg_stop, 8);
    assert_eq!(dmg_stop.pulses[1].position, dmg_pos);

    // AGB-GB inverts CH3 digital polarity and ignores external VIN.
    let mut agb = powered(Variant::AgbGbHost);
    write(&mut agb, &[(0x24, 0xff), (0x25, 0x44)]);
    let stems = agb.current_stems([50, -50]);
    assert_eq!(stems.vin, [0, 0]);
    assert_eq!(stems.channels[2], [15, 15]);
}
