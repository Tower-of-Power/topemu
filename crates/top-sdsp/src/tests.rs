// SPDX-License-Identifier: MPL-2.0

use super::{Dsp, ENDX, FLG, KOFF, KON, MUTE, MVOLL, MVOLR, SampleStems, rate_fires};

#[test]
fn mirror_reset_and_staged_register_writes() {
    let mut dsp = Dsp::new();
    dsp.write_register(0xad, 0x5a);
    assert_eq!(dsp.read_register(0x2d), 0);
    dsp.write_register(0x2d, 0xa5);
    assert_eq!(dsp.read_register(0xad), 0xa5);
    assert_eq!(dsp.read_register(0x6c), 0);
    assert_eq!(dsp.flags, 0xe0);

    let mut ram = [];
    dsp.pipe.looped = 1;
    dsp.tick(&mut ram); // T0 stages ENDX for voice 0.
    assert_eq!(dsp.pipe.end_buffer, 1);
    dsp.tick(&mut ram); // T1 stages OUTX for voice 0.
    dsp.write_register(0x7c, 0xff);
    dsp.tick(&mut ram); // T2 commits ENDX and stages ENVX for voice 0.
    assert_eq!(dsp.registers[ENDX], 0);
    dsp.write_register(0x39, 0xe2);
    dsp.write_register(0x38, 0xb7);
    dsp.tick(&mut ram); // T3 commits OUTX.
    dsp.tick(&mut ram); // T4 commits ENVX.
    assert_eq!(dsp.read_register(0x09), 0xe2);
    assert_eq!(dsp.read_register(0x08), 0xb7);
    assert_eq!(dsp.read_register(0x38), 0xb7);

    dsp.write_register(0x6c, 0x1f);
    dsp.reset();
    assert_eq!(dsp.registers[FLG], 0x1f);
    assert_eq!(dsp.flags, 0xe0);
    assert_eq!(dsp.step(), 0);
    assert!(!dsp.at_second_slot());
}

#[test]
fn rate_period_and_noise() {
    let periods = [
        0, 15, 20, 24, 30, 40, 48, 60, 80, 96, 120, 160, 192, 240, 320, 384, 480, 640, 768, 960,
        1280, 1536, 1920, 2560, 3072, 3840, 5120, 6144, 7680, 10240, 15360, 30720,
    ];
    for (rate, expected) in (0..32_u8).zip(periods) {
        assert_eq!(
            (0..30_720)
                .filter(|counter| rate_fires(*counter, rate))
                .count(),
            expected,
            "rate {rate}"
        );
    }
    assert!(rate_fires(496, 2));
    assert!(rate_fires(744, 3));
    assert!(!rate_fires(495, 2));
    assert!(!rate_fires(743, 3));

    let mut dsp = Dsp::new();
    dsp.clock_misc();
    assert_eq!(dsp.counter, 30_719);
    assert_eq!(dsp.noise, 0x4000);
    dsp.write_register(0x6c, 0x1f);
    for expected in [
        0x2000, 0x1000, 0x0800, 0x0400, 0x0200, 0x0100, 0x0080, 0x0040, 0x0020, 0x0010, 0x0008,
        0x0004, 0x0002, 0x4001, 0x6000, 0x3000,
    ] {
        dsp.clock_misc();
        assert_eq!(dsp.noise, expected);
    }
}

#[test]
fn directory_page_and_source_offset_wrap_in_physical_aram() {
    let mut dsp = Dsp::new();
    dsp.pipe.directory = 0xff;
    dsp.pipe.source_number = 0x40;
    dsp.source(2);
    assert_eq!(dsp.pipe.sample_address, 0);

    let mut ram = [0, 0, 0x78, 0x56];
    dsp.tick_slot(&mut ram); // T0, directory low byte.
    ram[2] = 0;
    dsp.tick_slot(&mut ram); // T0, directory high byte.
    assert_eq!(dsp.pipe.next_brr_address, 0x5678);
}

#[test]
fn key_poll_cadence_keeps_external_kon_and_clears_the_internal_pulse() {
    let mut dsp = Dsp::new();
    let mut ram = [];
    dsp.write_register(0x4c, 1);
    dsp.write_register(0x5c, 2);
    for (active, on, off) in [(false, 0, 0), (true, 1, 2), (false, 1, 2), (true, 0, 2)] {
        for _ in 0..32 {
            dsp.tick(&mut ram);
        }
        assert_eq!(dsp.every_other_sample, active);
        assert_eq!(dsp.key_on, on);
        assert_eq!(dsp.key_off, off);
        assert_eq!(dsp.registers[KON], 1);
        assert_eq!(dsp.registers[KOFF], 2);
    }
}

#[test]
fn final_clamp_mute_and_t27_sample() {
    let mut dsp = Dsp::new();
    let mut ram = [];
    dsp.step = 26;
    dsp.main = [i16::MIN, 30_000];
    dsp.echo.filtered = [18_000, -20_000];
    dsp.registers[MVOLL] = 0x80;
    dsp.registers[MVOLR] = 0x80;
    dsp.write_register(0x2c, 0x7f);
    dsp.write_register(0x3c, 0x7f);
    dsp.write_register(0x6c, 0);
    dsp.tick(&mut ram);
    assert_eq!(dsp.take_sample(), None);
    dsp.tick(&mut ram);
    assert_eq!(
        dsp.take_sample(),
        Some(SampleStems {
            echo: [18_000, -20_000],
            output: [i16::MAX, i16::MIN],
            ..SampleStems::default()
        })
    );
    assert_eq!(dsp.main, [0; 2]);

    dsp.step = 27;
    dsp.left_output = 12_345;
    dsp.write_register(0x6c, MUTE);
    dsp.write_register(0x2d, 0xff);
    dsp.tick(&mut ram);
    assert_eq!(dsp.take_sample().unwrap().output, [0; 2]);
    assert_eq!(dsp.pipe.pitch_modulation, 0xfe);
}

#[test]
fn echo_edl_zero_and_split_write_disable() {
    let mut dsp = Dsp::new();
    let mut ram = [0; 0x200];
    dsp.write_register(0x6c, 0);
    dsp.write_register(0x6d, 1);
    for _ in 0..32 {
        dsp.tick(&mut ram);
    }
    for _ in 0..2 {
        ram[0x100..0x105].fill(0xff);
        for _ in 0..32 {
            dsp.tick(&mut ram);
        }
        assert_eq!(&ram[0x100..0x105], &[0, 0, 0, 0, 0xff]);
    }
    ram[0x100..0x105].fill(0x77);
    for _ in 0..29 {
        dsp.tick(&mut ram);
    }
    dsp.write_register(0x6c, 0x20); // Left already latched writes enabled.
    dsp.tick_slot(&mut ram);
    assert!(dsp.at_second_slot());
    assert_eq!(&ram[0x100..0x105], &[0, 0x77, 0x77, 0x77, 0x77]);
    let mut restored = dsp.clone();
    let mut restored_ram = ram;
    for _ in 0..3 {
        dsp.tick(&mut ram);
        restored.tick(&mut restored_ram);
    }
    assert_eq!(dsp, restored);
    assert_eq!(ram, restored_ram);
    assert_eq!(&ram[0x100..0x105], &[0, 0, 0x77, 0x77, 0x77]);
}
