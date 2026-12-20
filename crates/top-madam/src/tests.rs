// SPDX-License-Identifier: MPL-2.0
//! Unit tests for MADAM CORE1 registers, aborts, fences, wait states and state codec.

extern crate alloc;

use alloc::vec::Vec;
use top_state::{Pod, Put, StateError};

use crate::{
    CHUNK, COLD_MSYSBITS, COLD_PBUS_LEN, Madam, MadamBusRegion, MadamRevision, MadamState, VERSION,
    WINDOW_SIZE, abort, mctl,
};

struct ByteSink(Vec<u8>);

impl Put for ByteSink {
    fn put(&mut self, bytes: &[u8]) {
        self.0.extend_from_slice(bytes);
    }
}

#[test]
fn cold_defaults_match_retail_board_spec() {
    assert_eq!(CHUNK, *b"MADA");
    assert_eq!(VERSION, 2);
    assert_eq!(WINDOW_SIZE, 0x800);

    let green = Madam::power_on(MadamRevision::Green);
    assert_eq!(green.peek_word(0x0000), 0x0102_0000);
    assert_eq!(green.peek_word(0x0004), COLD_MSYSBITS);
    assert_eq!(green.peek_word(0x0004), 0x0000_0029);
    assert_eq!(green.peek_word(0x0574), COLD_PBUS_LEN);
    assert_eq!(green.peek_word(0x07F0), 0x01);
    assert!(green.validate().is_ok());

    let preen = Madam::power_on(MadamRevision::Preen);
    assert_eq!(preen.peek_word(0x0000), 0x0102_2000);

    let anvil = Madam::power_on(MadamRevision::Anvil);
    assert_eq!(anvil.peek_word(0x0000), 0x0400_0000);
}

#[test]
fn abort_latches_first_fault_until_clear_write() {
    let mut madam = Madam::power_on(MadamRevision::Green);
    assert_eq!(madam.peek_word(0x0020), 0);

    madam.record_abort(abort::ROM_WRITE);
    assert_eq!(madam.peek_word(0x0020), abort::ROM_WRITE);

    // Second fault must not overwrite the latched first fault.
    madam.record_abort(abort::BITE);
    assert_eq!(madam.peek_word(0x0020), abort::ROM_WRITE);

    // Clear write resets ABORT so a later fault latches cleanly.
    madam.write_word(0x0020, 0);
    assert_eq!(madam.peek_word(0x0020), 0);
    madam.record_abort(abort::CLIOT);
    assert_eq!(madam.peek_word(0x0020), abort::CLIOT);
}

#[test]
fn fence_write_halfword_readback_and_user_write_gating() {
    let mut madam = Madam::power_on(MadamRevision::Green);
    // Fences disabled at power-on (MCTL bit 16 clear).
    assert!(madam.fence_allows_user_write(0x0000_0000));
    assert!(madam.fence_allows_user_write(0x0020_0000));

    madam.write_word(0x0218, 0x1234_0001);
    madam.write_word(0x021C, 0xABCD_0002);
    madam.write_word(0x0238, 0x0000_0004);
    madam.write_word(0x023C, 0x8000_0000);

    assert_eq!(madam.peek_word(0x0230), 0x1234);
    assert_eq!(madam.peek_word(0x0234), 0x0001);
    assert_eq!(madam.peek_word(0x0238), 0xABCD);
    assert_eq!(madam.peek_word(0x023C), 0x0002);
    assert_eq!(madam.peek_word(0x0270), 0x0000);
    assert_eq!(madam.peek_word(0x0274), 0x0004);
    assert_eq!(madam.peek_word(0x0278), 0x8000);
    assert_eq!(madam.peek_word(0x027C), 0x0000);

    // Enable fences.
    madam.write_word(0x0008, mctl::FENCE_EN);
    // DRAM block 0 (0x0000_0000..0x0000_7FFF) allowed (fence[0] bit 0 = 1).
    assert!(madam.fence_allows_user_write(0x0000_0000));
    // DRAM block 1 (0x0000_8000..0x0000_FFFF) blocked (fence[0] bit 1 = 0).
    assert!(!madam.fence_allows_user_write(0x0000_8000));
    // DRAM block 33 (0x0010_8000) allowed (fence[1] bit 1 = 1).
    assert!(madam.fence_allows_user_write(0x0010_8000));
    // VRAM block 2 (0x0020_8000) allowed (fence[2] bit 2 = 1).
    assert!(madam.fence_allows_user_write(0x0020_8000));
    // VRAM block 0 (0x0020_0000) blocked (fence[2] bit 0 = 0).
    assert!(!madam.fence_allows_user_write(0x0020_0000));
    // VRAM block 63 (0x002F_C000) allowed (fence[3] bit 31 = 1).
    assert!(madam.fence_allows_user_write(0x002F_C000));
}

#[test]
fn pcsc_resyncs_hcnt_and_hcnt_writes_require_mctl_gate() {
    let mut madam = Madam::power_on(MadamRevision::Green);
    assert_eq!(madam.hcnt(), 0);

    // HCNT write ignored while MCTL bit 21 is clear.
    madam.write_word(0x0040, 0x0123);
    assert_eq!(madam.hcnt(), 0);

    // Enable HCNT writes via MCTL bit 21.
    madam.write_word(0x0008, mctl::HCNT_WRITE_EN);
    madam.write_word(0x0040, 0x2123);
    assert_eq!(madam.hcnt(), 0x0123);

    // CLIO PCSC pulse resets HCNT to 1.
    madam.on_pcsc();
    assert_eq!(madam.hcnt(), 1);
    assert_eq!(madam.peek_word(0x0040), 1);
}

#[test]
fn plut_and_matrix_and_soft_reset_preserve_config() {
    let mut madam = Madam::power_on(MadamRevision::Green);
    madam.write_word(0x0180, 0x1234_5678);
    assert_eq!(madam.peek_word(0x0180), 0x1234);
    assert_eq!(madam.peek_word(0x0184), 0x5678);

    madam.write_word(0x07F0, 0x14);
    assert_eq!(madam.peek_word(0x07F0), 0x15);
    madam.write_word(0x07F4, 0x04);
    assert_eq!(madam.peek_word(0x07F4), 0x11);
    madam.write_word(0x07FC, 0x02);
    assert_eq!(madam.peek_word(0x07F8), 0x20);

    madam.write_word(0x0008, mctl::VIDEO_DMA | mctl::FENCE_EN);
    madam.write_word(0x0028, 0xB0);
    madam.soft_reset();
    assert_eq!(madam.peek_word(0x0028), 0x00);
    assert_eq!(madam.peek_word(0x0008), mctl::VIDEO_DMA | mctl::FENCE_EN);
    assert_eq!(madam.peek_word(0x0004), COLD_MSYSBITS);
}

#[test]
fn wait_state_table_matches_specification() {
    let mut madam = Madam::power_on(MadamRevision::Green);
    assert_eq!(
        madam.cpu_cycle_b_ticks(MadamBusRegion::Internal, false, false),
        2
    );
    assert_eq!(madam.cpu_cycle_b_ticks(MadamBusRegion::Ram, true, false), 2);
    assert_eq!(
        madam.cpu_cycle_b_ticks(MadamBusRegion::Ram, false, false),
        5
    );
    assert_eq!(madam.cpu_cycle_b_ticks(MadamBusRegion::Ram, false, true), 3);
    assert_eq!(
        madam.cpu_cycle_b_ticks(MadamBusRegion::Madam, false, true),
        5
    );
    assert_eq!(
        madam.cpu_cycle_b_ticks(MadamBusRegion::Madam, true, false),
        2
    );
    assert_eq!(
        madam.cpu_cycle_b_ticks(MadamBusRegion::Clio, false, true),
        5
    );
    assert_eq!(
        madam.cpu_cycle_b_ticks(MadamBusRegion::Clio, true, false),
        3
    );
    assert_eq!(
        madam.cpu_cycle_b_ticks(MadamBusRegion::Rom, false, false),
        35
    );
    assert_eq!(
        madam.cpu_cycle_b_ticks(MadamBusRegion::SportRead, false, false),
        7
    );
    assert_eq!(
        madam.cpu_cycle_b_ticks(MadamBusRegion::SportWrite, false, false),
        6
    );
    assert_eq!(
        madam.cpu_cycle_b_ticks(MadamBusRegion::SlowBusShort, false, false),
        7
    );
    assert_eq!(
        madam.cpu_cycle_b_ticks(MadamBusRegion::SlowBusLong, false, false),
        13
    );

    // Programmed SLTIME overrides default ROM / SlowBus timings (+2 rule).
    madam.write_word(0x000C, 0x0000_0005 | (0x08 << 5) | (0x03 << 10));
    assert_eq!(
        madam.cpu_cycle_b_ticks(MadamBusRegion::Rom, false, false),
        28
    );
    assert_eq!(
        madam.cpu_cycle_b_ticks(MadamBusRegion::SlowBusLong, false, false),
        10
    );
    assert_eq!(
        madam.cpu_cycle_b_ticks(MadamBusRegion::SlowBusShort, false, false),
        5
    );
}

#[test]
fn state_pod_round_trip_and_validation() {
    let mut madam = Madam::power_on(MadamRevision::Anvil);
    madam.write_word(0x0008, mctl::VIDEO_DMA | mctl::HCNT_WRITE_EN);
    madam.write_word(0x0040, 0x0245);
    madam.write_word(0x0044, 1 << 5);
    madam.write_word(0x0580, 0x0021_0000);
    madam.record_abort(abort::USER_MMIO);

    let orig = *madam.state();
    let mut wire = ByteSink(Vec::new());
    orig.put_file(&mut wire);
    let mut restored = MadamState::power_on(MadamRevision::Green);
    let mut slice = wire.0.as_slice();
    restored.get_file(&mut slice).unwrap();
    assert!(slice.is_empty());
    assert_eq!(restored, orig);
    assert!(Madam::from_state(restored).is_ok());

    let mut invalid = orig;
    invalid.hcnt = 0x2000;
    assert_eq!(
        Madam::from_state(invalid).err(),
        Some(StateError::InvalidScalar)
    );
}

#[test]
fn pbus_channel_eight_masks_alignment_and_only_advances_at_commits() {
    let mut madam = Madam::power_on(MadamRevision::Green);
    madam.write_word(0x570, 0x101);
    madam.write_word(0x574, 7);
    madam.write_word(0x578, 0x202);
    madam.write_word(0x57C, 0x303);
    assert_eq!(madam.peek_word(0x570), 0x100);
    assert_eq!(madam.peek_word(0x574), 4);
    assert_eq!(madam.peek_word(0x578), 0x200);
    assert_eq!(madam.peek_word(0x57C), 0x303);
    assert!(!madam.grant_pbus(6));

    madam.write_word(8, mctl::PBUS_DMA | mctl::VIDEO_DMA);
    assert!(madam.grant_pbus(6));
    let granted = *madam.state();
    assert_eq!(madam.commit_pbus(5), None);
    assert_eq!(*madam.state(), granted);
    let first = madam.commit_pbus(6).unwrap();
    assert_eq!(
        (first.destination, first.source, first.complete),
        (0x100, 0x200, false)
    );
    assert_eq!(madam.commit_pbus(6), None);
    assert_eq!(madam.peek_word(0x574), 0);
    assert!(madam.grant_pbus(10));
    let final_beat = madam.commit_pbus(10).unwrap();
    assert_eq!(
        (
            final_beat.destination,
            final_beat.source,
            final_beat.complete
        ),
        (0x104, 0x204, true)
    );
    assert_eq!(madam.peek_word(0x574), COLD_PBUS_LEN);
    assert_eq!(madam.mctl(), mctl::VIDEO_DMA);
    assert_eq!(madam.peek_word(0x57C), 0x303);

    let mut malformed = *madam.state();
    malformed.pbus_effect = Some(10);
    assert_eq!(madam.load_state(malformed), Err(StateError::InvalidScalar));
    assert_eq!(madam.state().pbus_effect(), None);
}
