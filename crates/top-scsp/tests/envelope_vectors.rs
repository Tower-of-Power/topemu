// SPDX-License-Identifier: MPL-2.0
//! SCSP-13. Sega's SCSP User's Manual ST-077-R2-052594, pp. 35, 40–45
//! and 72–73, specifies the controls and segment diagrams. Sample indices,
//! scaling arithmetic and the fetch cutoff follow the R-08 derivation and
//! chip rule 3 (single-source, Mednafen, U-4840). Sample zero executes key-on.

use top_scsp::{Config, DacSample, SLOT_STRIDE, Scsp, reg, stage};

/// One slot per rate. Start the decay bank with instant attack, then
/// disable scaling before the first decay. Use the same rate on both
/// sides of DL so the whole trace runs up to the ten-bit limit.
fn rate_bank(decay: bool) -> Scsp {
    let mut chip = Scsp::new(Config);
    for rate in 0..32_u16 {
        let base = u32::from(rate) * SLOT_STRIDE;
        let rates = if decay {
            rate << 11 | rate << 6 | 31
        } else {
            rate
        };
        chip.write(base + 6, 1);
        chip.write(base + 8, rates);
        chip.write(base + 10, if decay { 0x0400 } else { 0x3C00 });
        chip.write(base, 0x0820);
    }
    chip.write(0, 0x1820);
    chip.run_sample();
    for index in 0..32 {
        chip.write(index * SLOT_STRIDE + 10, 0x3FE0);
    }
    chip
}

#[test]
fn all_32_rates_follow_the_sample_grid_in_attack_and_decay() {
    // Each row gives the spacing in samples and four successive increments,
    // starting one spacing after sample zero. Slow odd rates skip the fourth
    // beat. Rates 25, 27 and 29 alternate magnitudes.
    let rows: [(usize, [u16; 4]); 32] = [
        (1, [0, 0, 0, 0]),
        (4096, [1, 1, 1, 0]),
        (2048, [1, 0, 1, 0]),
        (2048, [1, 1, 1, 0]),
        (1024, [1, 0, 1, 0]),
        (1024, [1, 1, 1, 0]),
        (512, [1, 0, 1, 0]),
        (512, [1, 1, 1, 0]),
        (256, [1, 0, 1, 0]),
        (256, [1, 1, 1, 0]),
        (128, [1, 0, 1, 0]),
        (128, [1, 1, 1, 0]),
        (64, [1, 0, 1, 0]),
        (64, [1, 1, 1, 0]),
        (32, [1, 0, 1, 0]),
        (32, [1, 1, 1, 0]),
        (16, [1, 0, 1, 0]),
        (16, [1, 1, 1, 0]),
        (8, [1, 0, 1, 0]),
        (8, [1, 1, 1, 0]),
        (4, [1, 0, 1, 0]),
        (4, [1, 1, 1, 0]),
        (2, [1, 0, 1, 0]),
        (2, [1, 1, 1, 0]),
        (2, [1, 1, 1, 1]),
        (2, [1, 2, 1, 2]),
        (2, [2, 2, 2, 2]),
        (2, [2, 4, 2, 4]),
        (2, [4, 4, 4, 4]),
        (2, [4, 8, 4, 8]),
        (2, [8, 8, 8, 8]),
        (2, [8, 8, 8, 8]),
    ];
    let mut attack = rate_bank(false);
    let mut decay = rate_bank(true);
    let mut falling = [640_u16; 32];
    let mut rising = [0_u16; 32];
    // Include the first repeat of the slowest nonzero row.
    for sample in 1..=20_480_usize {
        attack.run_sample();
        decay.run_sample();
        for (rate, &(spacing, pattern)) in rows.iter().enumerate() {
            if sample % spacing == 0 {
                let increment = pattern[(sample / spacing - 1) % 4];
                let drop = ((falling[rate] + 1) * increment).div_ceil(16);
                falling[rate] = falling[rate].saturating_sub(drop);
                rising[rate] = (rising[rate] + increment).min(1023);
            }
            let actual = (
                attack.state().playback[rate].level,
                decay.state().playback[rate].level,
            );
            assert_eq!(
                actual,
                (falling[rate], rising[rate]),
                "rate {rate}, sample {sample}"
            );
        }
    }
}

#[test]
fn hold_masks_the_attack_without_delaying_either_decay() {
    // Fig. 4.14. Identical notes panned apart, with EGHOLD only on the
    // right. AR/D1R = 30, DL = 1, D2R = 27, RR = 25. Monitor the right.
    let mut chip = Scsp::new(Config);
    assert!(chip.write_sound_ram(0, &0x4000_i16.to_be_bytes()));
    chip.write(reg::COMMON, 15);
    chip.write(reg::MONITOR, 1 << 11);
    for (base, hold, pan) in [(0, 0, 0xFF00), (SLOT_STRIDE, 0x20, 0xEF00)] {
        chip.write(base + 6, 1);
        chip.write(base + 8, 0xDF9E | hold);
        chip.write(base + 10, 0x3C39);
        chip.write(base + 0x16, pan);
        chip.write(base, 0x1820);
    }
    // Sample, stage, internal attenuation, ordinary PCM. Stage decisions
    // see zero and DL one period after the step that reaches each one.
    for (sample, segment, level, left) in [
        (0, stage::ATTACK, 640, 15),
        (2, stage::ATTACK, 319, 512),
        (4, stage::ATTACK, 159, 3072),
        (6, stage::ATTACK, 79, 7168),
        (8, stage::ATTACK, 39, 11_264),
        (10, stage::ATTACK, 19, 13_824),
        (12, stage::ATTACK, 9, 15_104),
        (14, stage::ATTACK, 4, 15_744),
        (16, stage::ATTACK, 1, 16_128),
        (18, stage::ATTACK, 0, 16_256),
        (19, stage::DECAY_1, 0, 16_256),
        (20, stage::DECAY_1, 8, 15_232),
        (26, stage::DECAY_1, 32, 12_160),
        (27, stage::DECAY_2, 32, 12_160),
        (28, stage::DECAY_2, 36, 11_648),
        (30, stage::DECAY_2, 38, 11_392),
        (31, stage::RELEASE, 38, 11_392),
        (32, stage::RELEASE, 40, 11_136),
        (34, stage::RELEASE, 41, 11_008),
    ] {
        while chip.state().time < sample {
            chip.run_sample();
        }
        if sample == 31 {
            chip.write(0, 0x0020);
            chip.write(SLOT_STRIDE, 0x1020);
        }
        let held = segment == stage::ATTACK;
        let right = if held { 16_256 } else { left };
        let output = chip.run_sample();
        assert_eq!(output, DacSample::Bits16([left, right]), "n={sample}");
        for slot in &chip.state().playback[..2] {
            assert_eq!((slot.stage, slot.level), (segment, level), "n={sample}");
        }
        let monitor = u16::from(segment) << 5 | if held { 0 } else { level >> 5 };
        assert_eq!(chip.read(reg::MONITOR), Some(monitor), "n={sample}");
    }
}

#[test]
fn key_off_takes_the_current_attack_or_decay_level_and_rekey_restarts_phase() {
    // Figs. 4.8, 4.12 and 4.13. Slot 0 attacks, slot 1 starts at full
    // volume and decays. A request alone does nothing. Slot 31 executes
    // both requests on a step, after the increments of the old segments.
    let mut chip = Scsp::new(Config);
    for (base, rates, scaling) in [(0, 24, 0x3C00), (SLOT_STRIDE, 0x041F, 0x3A00)] {
        chip.write(base + 6, 100);
        chip.write(base + 8, rates);
        chip.write(base + 10, scaling);
        chip.write(base, 0x1820);
    }
    chip.run_sample();
    chip.write(0, 0x0020);
    chip.write(SLOT_STRIDE, 0x0020);
    chip.run_sample();
    assert_eq!(chip.state().playback[0].stage, stage::ATTACK);
    assert_eq!(chip.state().playback[1].stage, stage::DECAY_1);
    chip.write(31 * SLOT_STRIDE, 0x1000);
    for _ in 2..=66 {
        chip.run_sample();
        for (index, level) in [(0, 599), (1, 8)] {
            let slot = chip.state().playback[index];
            // RR = 0 freezes release even with scaling enabled.
            assert_eq!((slot.stage, slot.level), (stage::RELEASE, level));
        }
    }
    chip.write(0, 0x1820);
    chip.run_sample(); // n = 67
    let slot = chip.state().playback[0];
    assert_eq!(
        (slot.address, slot.level, slot.stage),
        (1, 640, stage::ATTACK)
    );
    chip.write(0, 0x1820); // Executing the same key again cannot restart it.
    chip.run_sample();
    let slot = chip.state().playback[0];
    assert_eq!(
        (slot.address, slot.level, slot.stage),
        (2, 599, stage::ATTACK)
    );
    assert_eq!(chip.state().playback[1].address, 69);
}

#[test]
fn key_scaling_clamps_signed_octaves_and_only_starts_instant_attack_at_key_on() {
    // KRS = F disables scaling. FNS cannot move the 31/32 threshold.
    // The negative-sum and live-write cases distinguish the choices in U-4840.
    for (attack, scaling, pitch, start, at_two, at_32) in [
        (17, 0, 0x7BFF, 640, 640, 561), // -1 clamps to zero, steps at 16 and 32
        (31, 15, 0x3BFF, 640, 319, 0),  // disabled, OCT +7
        (16, 14, 0x3800, 640, 319, 0),  // 14 + 7 caps at 15
        (17, 14, 0x3800, 0, 0, 0),
        (31, 1, 0x7800, 640, 319, 0), // 1 + (-1) = 0
        (31, 1, 0, 0, 0, 0),
        (31, 0, 0x03FF, 640, 319, 0),
        (0, 14, 0, 640, 640, 640), // rate zero suppresses even the step at 32
    ] {
        let mut chip = Scsp::new(Config);
        chip.write(6, 0xFFFF);
        chip.write(8, attack);
        chip.write(10, scaling << 10);
        chip.write(0x10, pitch);
        chip.write(0, 0x1820);
        chip.run_sample();
        assert_eq!(chip.state().playback[0].level, start, "pitch {pitch:04X}");
        chip.run_sample();
        chip.run_sample();
        assert_eq!(chip.state().playback[0].level, at_two, "pitch {pitch:04X}");
        for _ in 3..=32 {
            chip.run_sample();
        }
        assert_eq!(chip.state().playback[0].level, at_32, "pitch {pitch:04X}");
    }

    let mut chip = Scsp::new(Config);
    chip.write(6, 64);
    chip.write(8, 31);
    chip.write(0, 0x1820);
    let trace = [640, 640, 319, 319, 319, 319, 319, 319, 159];
    for (sample, expected) in trace.into_iter().enumerate() {
        match sample {
            3 => chip.write(10, 0x0400), // rate 32, no new key
            7 => chip.write(10, 0),
            _ => {}
        }
        chip.run_sample();
        let slot = chip.state().playback[0];
        assert_eq!((slot.stage, slot.level), (stage::ATTACK, expected));
    }
}

#[test]
fn loop_link_waits_for_lsa_or_interrupts_attack_and_can_miss_dl() {
    // Figs. 4.15–4.17. LSA = 3. The last two attacks are still at 599
    // on entering the loop. The transition step leaves 561 (bucket 17).
    // Only the higher attenuation target, DL = 18, is still ahead.
    let mut chip = Scsp::new(Config);
    for (index, rates, control) in [
        (0, 0x001F, 0x7800), // instant, D1R/D2R zero with scaling
        (1, 0x0798, 0x7E40), // D1R 30, DL 18
        (2, 0x0798, 0x7E00), // D1R 30, DL 16
    ] {
        let base = index * SLOT_STRIDE;
        chip.write(base + 4, 3);
        chip.write(base + 6, 5);
        chip.write(base + 8, rates);
        chip.write(base + 10, control);
        chip.write(base, 0x1820);
    }
    for sample in 0..=130 {
        chip.run_sample();
        let slots = &chip.state().playback;
        for slot in &slots[..3] {
            assert_eq!(slot.in_loop, sample >= 3);
        }
        if sample < 4 {
            assert!(slots[..3].iter().all(|slot| slot.stage == stage::ATTACK));
            assert_eq!(slots[0].level, 0);
            assert_eq!(slots[1].level, if sample < 2 { 640 } else { 599 });
        } else {
            assert_eq!(slots[0].level, 0);
            let decay = |end| {
                if sample < end {
                    stage::DECAY_1
                } else {
                    stage::DECAY_2
                }
            };
            assert_eq!(slots[0].stage, decay(5), "n={sample}");
            assert_eq!(slots[1].stage, decay(9), "n={sample}");
            assert_eq!(slots[1].level, 561 + 8 * ((sample - 4) / 2).min(2));
            assert_eq!(slots[2].stage, stage::DECAY_1);
            assert_eq!(slots[2].level, (561 + 8 * ((sample - 4) / 2)).min(1023));
        }
    }
}

#[test]
fn the_last_pcm_fetch_starts_at_3bf_and_release_continues_to_3ff() {
    // Pp. 21 and 72. SDIR lets a ramp reveal the fetch boundary separately
    // from rounding to silence. AR = 0, RR = 24, so 640 + 319 = 3BFh at
    // sample 638. The period that changes 3BFh to 3C0h still reads RAM.
    let mut chip = Scsp::new(Config);
    for word in 638..=641_u16 {
        assert!(chip.write_sound_ram(2 * u32::from(word), &word.to_be_bytes()));
    }
    chip.write(6, 1024);
    chip.write(10, 0x3C18);
    chip.write(12, 0x0100);
    chip.write(0, 0x1820);
    chip.run_sample();
    chip.write(0, 0x1020);
    for _ in 1..638 {
        chip.run_sample();
    }
    for (level, playing, output) in [
        (0x3BF, true, 638),
        (0x3BF, true, 639),
        (0x3C0, true, 640),
        (0x3C0, false, 0),
        (0x3C1, false, 0),
    ] {
        chip.run_sample();
        let slot = chip.state().playback[0];
        assert_eq!(
            (slot.level, slot.playing, slot.output),
            (level, playing, output)
        );
    }
    for _ in 643..=768 {
        chip.run_sample();
    }
    let slot = chip.state().playback[0];
    assert_eq!(
        (slot.address, slot.level, slot.stage),
        (641, 0x3FF, stage::RELEASE)
    );
    chip.write(0, 0x1820);
    chip.run_sample();
    let slot = chip.state().playback[0];
    assert_eq!((slot.playing, slot.address, slot.level), (true, 1, 640));
}
