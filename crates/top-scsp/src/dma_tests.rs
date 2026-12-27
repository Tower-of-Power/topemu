// SPDX-License-Identifier: MPL-2.0
//! SCSP-09. Synthetic transfers for rules 15 and 16. Completion timing,
//! counter retention, wrapping and monitor latching are single-source
//! (Mednafen). U-4846 covers the limits and prohibited accesses.

use super::*;

fn pending(chip: &Scsp) -> (u16, u16) {
    (
        chip.read(reg::SCIPD).unwrap(),
        chip.read(reg::MCIPD).unwrap(),
    )
}

#[test]
fn byte_writes_build_an_aligned_block_and_only_the_execute_lane_starts_it() {
    let mut chip = Scsp::new(Config);
    assert!(chip.write_sound_ram(0x5_ABFC, &[0xAB, 0xCD, 0x98, 0x76, 0x54, 0x32]));
    // Load the last two words of the first program step.
    chip.write_lanes(reg::DMEAL, 0xAB12, 0xFF00);
    chip.write_lanes(reg::DMEAL + 1, 0x00FD, 0xFF);
    chip.write_lanes(reg::DMEAH + 1, 0xFF05, 0xFF);
    chip.write_lanes(reg::DMEAH, 0x58FF, 0xFF00);
    chip.write_lanes(reg::DGATE + 1, 0xFF05, 0xFF);
    assert_eq!(chip.read(reg::DMEAL), Some(0));
    assert_eq!(chip.read(reg::DMEAH), Some(0));
    assert_eq!(chip.read(reg::DGATE), Some(0));
    assert_eq!(pending(&chip), (0, 0));
    assert_eq!(chip.state().mpro[0], [0; 4]);
    chip.write_lanes(reg::DGATE, 0x90FF, 0xFF00);
    assert_eq!(chip.state().mpro[0], [0, 0, 0xABCD, 0x9876]);
    assert_eq!(chip.state().mpro[1][0], 0);
    assert_eq!(chip.read(reg::DGATE), Some(0));
    assert_eq!(pending(&chip), (0x10, 0x10));
    assert_eq!(chip.state().time, 0);
    // The programmed addresses and count can be reused in reverse.
    chip.write(reg::MPRO + 4, 0x0102);
    chip.write(reg::MPRO + 6, 0x0304);
    chip.write_lanes(reg::DGATE, 0x3000, 0xFF00);
    assert_eq!(chip.read(reg::DGATE), Some(0x2000));
    assert_eq!(
        &chip.sound_ram()[0x5_ABFC..0x5_AC02],
        [1, 2, 3, 4, 0x54, 0x32]
    );
}

#[test]
fn gate_clears_only_the_destination_in_either_direction() {
    let mut chip = Scsp::new(Config);
    assert!(chip.write_sound_ram(0, &[1, 2, 3, 4, 5, 6, 7, 8]));
    for (offset, value) in [(0, 9), (2, 10), (4, 11), (6, 12)] {
        chip.write(reg::SOUS + offset, value);
    }
    chip.write(reg::DMEAL, 2);
    chip.write(reg::DMEAH, 0x602);
    chip.write(reg::DGATE, 0x6004);
    assert_eq!(chip.read(reg::DGATE), Some(0x6000));
    assert_eq!(pending(&chip), (0, 0));
    assert_eq!(&chip.sound_ram()[..8], [1, 2, 3, 4, 5, 6, 7, 8]);
    chip.write(reg::DGATE, 0x7004);
    assert_eq!(&chip.sound_ram()[..8], [1, 2, 0, 0, 0, 0, 7, 8]);
    assert_eq!(&chip.state().stack[..4], [9, 10, 11, 12]);
    assert!(chip.write_sound_ram(2, &[3, 4, 5, 6]));
    chip.write(reg::DGATE, 0x5004);
    assert_eq!(chip.read(reg::DGATE), Some(0x4000));
    assert_eq!(&chip.state().stack[..4], [9, 0, 0, 12]);
    assert_eq!(&chip.sound_ram()[..8], [1, 2, 3, 4, 5, 6, 7, 8]);
}

#[test]
fn a_block_uses_the_dsp_port_masks_and_ignores_writes_to_external_inputs() {
    let mut chip = Scsp::new(Config);
    assert!(chip.write_sound_ram(0, &[0xFF, 0xFE, 0x81, 0x02, 0xAB, 0xCD]));
    chip.write(reg::DMEAH, 0xEBC); // MIXS 15 followed by EFREG 0.
    chip.write(reg::DGATE, 0x1006);
    assert_eq!(chip.state().mixs[15], -0x7_EFD2);
    assert_eq!(chip.read(reg::EFREG), Some(0xABCD));
    chip.write(reg::DMEAL, 6);
    chip.write(reg::DGATE, 0x3006);
    assert_eq!(&chip.sound_ram()[6..12], [0, 14, 0x81, 2, 0xAB, 0xCD]);
    chip.run_sample_with_input([42, -7]);
    chip.write(reg::DMEAH, 0xEDE);
    chip.write(reg::DGATE, 0x1006);
    assert_eq!(chip.read(reg::EFREG + 30), Some(14));
    assert_eq!(chip.state().exts, [42, -7]);
}

#[test]
fn completion_follows_register_effects_and_latches_on_both_sides() {
    let mut chip = Scsp::new(Config);
    chip.write(reg::SCILV1, 0x10);
    chip.write(reg::SCILV2, 0x10);
    // From SCIEB through SCIRE. Enable DMA, set the manual bit, then
    // acknowledge both. Only the subsequent completion should remain.
    assert!(chip.write_sound_ram(0, &[0, 0x10, 0, 0x20, 0, 0x30]));
    chip.write(reg::DMEAH, 0x41E);
    chip.write(reg::DGATE, 0x1006);
    assert_eq!(pending(&chip), (0x10, 0x10));
    assert_eq!(chip.sound_interrupt(), 6);
    assert!(!chip.main_interrupt());
    chip.write(reg::MCIEB, 0x10);
    assert!(chip.main_interrupt());
    chip.write(reg::SCIRE, 0x10);
    assert_eq!(chip.sound_interrupt(), 0);
    assert!(chip.main_interrupt());
    chip.write(reg::MCIRE, 0x10);
    assert_eq!(pending(&chip), (0, 0));
    chip.write(reg::DMEAH, 0x600);
    chip.write(reg::DGATE, 0x1001); // No whole words.
    assert_eq!(chip.state().stack[0], 0);
    assert_eq!(pending(&chip), (0x10, 0x10));
}

#[test]
fn the_dma_controller_cannot_reprogram_itself_or_hide_the_following_timer() {
    let mut chip = Scsp::new(Config);
    assert!(chip.write_sound_ram(0, &[0, 8, 0, 0, 0x10, 8, 0, 0xFF]));
    chip.write(reg::DMEAH, 0x412);
    chip.write(reg::DGATE, 0x1008);
    assert_eq!(chip.state().common_at(reg::DMEAL), 0);
    assert_eq!(chip.state().common_at(reg::DMEAH), 0x412);
    assert_eq!(chip.state().common_at(reg::DGATE), 8);
    assert_eq!(chip.state().reload[0], 0x1FF);
    chip.write(reg::DGATE, 0x3008);
    // Prohibited reads leave their destinations alone. TIMA reads zero.
    assert_eq!(&chip.sound_ram()[..8], [0, 8, 0, 0, 0x10, 8, 0, 0]);
    // The controller addresses are skipped even during a gated transfer.
    assert!(chip.write_sound_ram(0, &[0xAB; 8]));
    chip.write(reg::DGATE, 0x7008);
    assert_eq!(&chip.sound_ram()[..6], [0xAB; 6]);
    assert_eq!(&chip.sound_ram()[6..8], [0, 0]);
    chip.run_sample();
    assert_eq!(chip.state().timers[0], 0xFF);
    assert_ne!(pending(&chip).0 & interrupt::TIMER_A, 0);
}

#[test]
fn crossing_fitted_ram_does_not_alias_zero_and_the_two_counters_wrap_separately() {
    let mut chip = Scsp::new(Config);
    assert!(chip.write_sound_ram(0, &[1, 2, 3, 4]));
    assert!(chip.write_sound_ram(0x7_FFFE, &[5, 6]));
    chip.write(reg::DMEAL, 0xFFFE);
    chip.write(reg::DMEAH, 0x7600);
    chip.write(reg::SOUS + 2, 0xFFFF);
    chip.write(reg::DGATE, 0x1004);
    assert_eq!(&chip.state().stack[..2], [0x0506, 0]);
    chip.write(reg::SOUS, 0xABCD);
    chip.write(reg::DGATE, 0x3004);
    assert_eq!(&chip.sound_ram()[0x7_FFFE..], [0xAB, 0xCD]);
    assert_eq!(&chip.sound_ram()[..4], [1, 2, 3, 4]);
    chip.write(reg::DMEAH, 0xF600);
    chip.write(reg::DGATE, 0x1006);
    assert_eq!(&chip.state().stack[..3], [0, 0x0102, 0x0304]);
    chip.write(reg::DMEAL, 0);
    chip.write(reg::DMEAH, 0xFFE);
    chip.write(reg::DGATE, 0x1004);
    assert_eq!(chip.read(0), Some(0x0304));
    chip.write(reg::DGATE, 0x3004);
    assert_eq!(&chip.sound_ram()[..4], [0, 0, 3, 4]);
}

#[test]
fn all_length_bits_count_bytes_and_stop_before_the_next_word() {
    let mut chip = Scsp::new(Config);
    chip.write(0, 0x0ABC);
    chip.write(2, 0xDEAD);
    chip.write(4, 0x1234);
    chip.write(reg::MPRO + 0x3FE, 0x5678);
    assert!(chip.write_sound_ram(0xFFE, &[0xCA, 0xFE]));
    // Beyond the documented maximum (U-4846). At the largest encoded
    // length the last word wraps from register FFEh to register zero.
    chip.write(reg::DMEAH, 4);
    chip.write(reg::DGATE, 0x3FFE);
    assert_eq!(&chip.sound_ram()[..2], [0x12, 0x34]);
    assert_eq!(&chip.sound_ram()[0xBFA..0xBFC], [0x56, 0x78]);
    assert_eq!(&chip.sound_ram()[0xFFC..0x1000], [0x0A, 0xBC, 0xCA, 0xFE]);
    assert_eq!(pending(&chip), (0x10, 0x10));
}

#[test]
fn the_monitor_latches_before_advance_and_dma_sees_only_the_read_fields() {
    let mut chip = Scsp::new(Config);
    chip.run_sample();
    assert_eq!(chip.read(reg::MONITOR), Some(0x7F));
    // Select slot 31 by DMA. It starts at a nonzero SA in 8-bit mode
    // with an attack held at full volume and 128 samples per period.
    assert!(chip.write_sound_ram(0, &[0xFF, 0xFF]));
    chip.write(reg::DMEAH, 0x408);
    chip.write(reg::DGATE, 0x1002);
    chip.write_lanes(reg::MONITOR + 1, 0, 0xFF);
    assert_eq!(chip.read(reg::MONITOR), Some(0x7F));
    let base = 31 * SLOT_STRIDE;
    chip.write(base + 2, 0x3000);
    chip.write(base + 6, 0x6000);
    chip.write(base + 8, 0x20);
    chip.write(base + 12, 0xFF);
    chip.write(base + 16, 0x3800);
    chip.write(base, 0x1830);
    for _ in 0..32 {
        chip.run_sample();
    }
    assert_eq!(chip.state().playback[31].address, 0x1000);
    assert_eq!(chip.read(reg::MONITOR), Some(0));
    chip.write(base + 8, 0); // Reveal the held attenuation 640.
    chip.run_sample();
    chip.write_lanes(reg::MONITOR, 0, 0xFF00);
    chip.write(reg::DGATE, 0x3002);
    assert_eq!(&chip.sound_ram()[..2], [0, 0x94]);
    chip.run_sample();
    assert_eq!(chip.read(reg::MONITOR), Some(0x7F));
}

#[test]
fn the_monitor_hides_a_stopped_address_and_bypassed_attenuation_independently() {
    let mut chip = Scsp::new(Config);
    // At 128 samples per period this one-shot reaches LSA on page one
    // and stops one period later with a nonzero page still in the slot.
    chip.write(4, 0x1000);
    chip.write(6, 0x1080);
    chip.write(0x0A, 0x8000);
    chip.write(0x10, 0x3800);
    chip.write(0, 0x1800);
    for _ in 0..33 {
        chip.run_sample();
    }
    assert_eq!(chip.read(reg::MONITOR), Some(0x80));
    chip.write(0x0A, 0);
    chip.run_sample();
    let slot = &chip.state().playback[0];
    assert!(!slot.playing);
    assert_eq!(slot.address, 0x1000);
    assert_eq!(slot.level, 640);
    assert_eq!(chip.read(reg::MONITOR), Some(0x14));
}

#[test]
fn saved_dma_words_reject_reserved_bits_and_a_busy_strobe() {
    file::assert_locked_layout(Scsp::CHUNK, 5, file::layout::<ScspState>());
    let mut chip = Scsp::new(Config);
    chip.write(reg::DMEAL, 0xFFFF);
    chip.write(reg::DMEAH, 0xFFFF);
    chip.write(reg::DGATE, 0xEFFF);
    let state = *chip.state();
    assert_eq!(state.common_at(reg::DMEAL), 0xFFFE);
    assert_eq!(state.common_at(reg::DMEAH), 0xFFFE);
    assert_eq!(state.common_at(reg::DGATE), 0x6FFE);
    Scsp::validate(&state, &Config).unwrap();
    for (port, mask) in [
        (reg::DMEAL, 1),
        (reg::DMEAH, 1),
        (reg::DGATE, 1),
        (reg::DGATE, 0x1000),
        (reg::DGATE, 0x8000),
    ] {
        let mut bad = state;
        *bad.common_mut(port) |= mask;
        assert_eq!(
            Scsp::validate(&bad, &Config),
            Err(StateError::InvalidScalar)
        );
    }
}
