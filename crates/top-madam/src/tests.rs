// SPDX-License-Identifier: MPL-2.0
//! Unit tests for MADAM CORE1 registers, aborts, fences, wait states and state codec.

extern crate alloc;

use alloc::vec::Vec;
use top_state::{MemBlock, MemClass, MemId, Pod, Put, StateError};

use crate::{
    CEL_BURST_MAX, CEL_CCB_FETCH_B_TICKS, CEL_CCB_SETUP_B_TICKS, CEL_CLIPPED_B_TICKS,
    CEL_PACKED_EOL_B_TICKS, CEL_PACKED_PKT_HDR_B_TICKS, CEL_PACKED_ROW_HDR_B_TICKS,
    CEL_PACKED_TRANSPARENT_PKT_B_TICKS, CEL_PIXEL_READ_B_TICKS, CEL_PIXEL_WRITE_B_TICKS,
    CEL_TRANSPARENT_B_TICKS, CHUNK, COLD_MSYSBITS, COLD_PBUS_LEN, CelCommitOutcome,
    CelCornerEngineMode, CelEndRecord, CelFetchWord, CelPacketMode, CelPhase, CelRmwState,
    CelTimingPolicy, MATRIX_BIGNUM_NEG, MATRIX_BIGNUM_POS, MAX_CEL_FETCH_WORDS,
    MAX_VDL_ENTRY_WORDS, Madam, MadamBusRegion, MadamRevision, MadamState, MatrixPhase,
    PRIV_CEL_RANGE, PRIV_SPORT_RANGE, SAM_KEY, SAM_MEM_LEN, SAM_PAGE_BYTES, SAM_VDL_CURR_OFFSET,
    SAM_VDL_PREV_OFFSET, SportFunction, SportOutcome, SportRequest, VERSION, WINDOW_SIZE, abort,
    ccb_flags, cel_corner_engine_mode, cel_ctl0, cel_status, decode_regctl0_width, matrix_ctrl,
    matrix_op, matrix_status, mctl, read_sam_row_pixel,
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
    assert_eq!(VERSION, 9);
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

    let bad_v2: [fn(&mut MadamState); 7] = [
        |s| s.sport_sam_page = 512,
        |s| s.vdl_curr_addr = 0x0020_0001,
        |s| s.vdl_prev_addr = 0x0100_0000,
        |s| s.vdl_next_addr = 0x0020_0002,
        |s| {
            s.vdl_active = true;
            s.vdl_lines_rem = 512;
        },
        |s| {
            s.vdl_active = true;
            s.vdl_hold = true;
            s.vdl_lines_rem = 1;
        },
        |s| s.vdl_row_pixels = 1025,
    ];
    for mutate in bad_v2 {
        let mut bad = orig;
        mutate(&mut bad);
        assert_eq!(
            Madam::from_state(bad).err(),
            Some(StateError::InvalidScalar)
        );
    }
}

fn new_vram() -> MemBlock {
    MemBlock::new(
        MemId {
            path: [0; 4],
            key: 17,
        },
        MemClass::Volatile,
        1024 * 1024,
    )
}

fn new_sam() -> MemBlock {
    MemBlock::new(
        MemId {
            path: [2, 0, 0, 0],
            key: SAM_KEY,
        },
        MemClass::Volatile,
        SAM_MEM_LEN,
    )
}

#[test]
fn sport_copy_clone_flash_fill_cbr_and_faults() {
    let mut madam = Madam::power_on(MadamRevision::Green);
    let mut vram = new_vram();
    let mut sam = new_sam();

    let req = SportRequest::decode(0x0320_0000 | (2 << 13) | (1 << 11) | (7 << 2));
    assert_eq!(req.function, SportFunction::FlashFill);
    assert_eq!(req.set, 1);
    assert_eq!(req.page, 7);

    // Populate page 1 (0x0800..0x1000) and page 2 (0x1000..0x1800).
    for word in 0..512usize {
        let off = SAM_PAGE_BYTES + word * 4;
        assert!(vram.write(off, &0x1122_3344_u32.to_be_bytes()));
        let off2 = 2 * SAM_PAGE_BYTES + word * 4;
        assert!(vram.write(off2, &0xAA55_FF00_u32.to_be_bytes()));
    }

    // Read page 1 into SAM, then overwrite page 1 in VRAM to prove SAM isolation.
    assert_eq!(
        madam.sport_read(0x0320_0000 | (1 << 2), false, &vram, &mut sam),
        SportOutcome::LoadedSam {
            vram_offset: SAM_PAGE_BYTES
        }
    );
    assert!(madam.peek_sport_sam_valid());
    assert_eq!(madam.peek_sport_sam_page(), 1);
    assert!(vram.write(SAM_PAGE_BYTES, &0xDEAD_BEEF_u32.to_be_bytes()));

    // Masked copy from SAM to page 2 (mask updates only upper halfword).
    assert_eq!(
        madam.sport_write(0x0320_0000 | (2 << 2), 0xFFFF_0000, false, &mut vram, &sam),
        SportOutcome::WroteVram {
            vram_offset: 2 * SAM_PAGE_BYTES
        }
    );
    assert_eq!(
        &vram.bytes()[2 * SAM_PAGE_BYTES..2 * SAM_PAGE_BYTES + 4],
        &0x1122_FF00_u32.to_be_bytes()
    );

    // Reuse SAM to clone into page 3 with full mask.
    assert_eq!(
        madam.sport_write(0x0320_0000 | (3 << 2), 0xFFFF_FFFF, false, &mut vram, &sam),
        SportOutcome::WroteVram {
            vram_offset: 3 * SAM_PAGE_BYTES
        }
    );
    assert_eq!(
        &vram.bytes()[3 * SAM_PAGE_BYTES..3 * SAM_PAGE_BYTES + 4],
        &0x1122_3344_u32.to_be_bytes()
    );

    // Set flash color (function 1) and flash-fill page 4 (function 2) with low-half mask.
    assert_eq!(
        madam.sport_write(0x0320_0000 | (1 << 13), 0x7C00_03E0, false, &mut vram, &sam),
        SportOutcome::Done
    );
    assert_eq!(madam.peek_sport_flash_color(), 0x7C00_03E0);
    assert!(vram.write(4 * SAM_PAGE_BYTES, &0x1234_5678_u32.to_be_bytes()));
    assert_eq!(
        madam.sport_write(
            0x0320_0000 | (2 << 13) | (4 << 2),
            0x0000_FFFF,
            false,
            &mut vram,
            &sam
        ),
        SportOutcome::WroteVram {
            vram_offset: 4 * SAM_PAGE_BYTES
        }
    );
    assert_eq!(
        &vram.bytes()[4 * SAM_PAGE_BYTES..4 * SAM_PAGE_BYTES + 4],
        &0x1234_03E0_u32.to_be_bytes()
    );

    // CBR reset (function 3) clears flash color and SAM valid flag.
    assert_eq!(
        madam.sport_write(0x0320_0000 | (3 << 13), 0, false, &mut vram, &sam),
        SportOutcome::Done
    );
    assert_eq!(madam.peek_sport_flash_color(), 0);
    assert!(!madam.peek_sport_sam_valid());
}

#[test]
fn sport_serial_abort_precedes_priv_and_suppresses_transfers() {
    let mut madam = Madam::power_on(MadamRevision::Green);
    let mut vram = new_vram();
    let mut sam = new_sam();
    let other_bank = 0x0320_0800;
    assert!(sam.write(crate::SAM_SPORT_OFFSET, &[0xAA; 4]));
    assert!(vram.write(0, &[0xBB; 4]));

    for addr in [0x0320_0000, other_bank] {
        assert_eq!(
            madam.sport_read(addr, true, &vram, &mut sam),
            SportOutcome::AbortedSerialClocks
        );
        assert_eq!(
            madam.sport_write(addr, u32::MAX, true, &mut vram, &sam),
            SportOutcome::AbortedSerialClocks
        );
    }
    assert_eq!(madam.abort(), abort::SPORT_SERIAL);
    assert_eq!(madam.peek_word(0x0024), 0);
    madam.write_word(0x0020, 0);

    assert_eq!(
        madam.sport_read(other_bank, false, &vram, &mut sam),
        SportOutcome::PrivRange
    );
    assert_eq!(madam.peek_word(0x0024), PRIV_SPORT_RANGE);
    assert_eq!(madam.abort(), 0);
    assert_eq!(sam.bytes()[..4], [0xAA; 4]);
    assert!(!madam.peek_sport_sam_valid());
    assert_eq!(vram.bytes()[..4], [0xBB; 4]);
}

#[test]
fn vdl_dma_fetches_chains_steps_lrform_and_high_vertical() {
    let mut madam = Madam::power_on(MadamRevision::Green);
    let mut vram = new_vram();
    let mut sam = new_sam();

    // Write 4 LRFORM rows at VRAM 0x0020_0000 (modulo 320 -> stride 0x500):
    // word 0 = (row0=0x1001, row1=0x2002), word 320 = (row2=0x3003, row3=0x4004).
    assert!(vram.write(0x0000, &0x1001_2002_u32.to_be_bytes()));
    assert!(vram.write(0x0500, &0x3003_4004_u32.to_be_bytes()));

    // VDL #1 at 0x0021_0000: persistence=2, 1 cmd, BITMAP, LOAD_CURRENT, LOAD_PREVIOUS,
    // relative link (+4 bytes after entry+16 => 0x0021_0014).
    let vdl1_base = 0x0001_0000usize;
    let vdl1_words: [u32; 5] = [
        (1 << 21) | (1 << 18) | (1 << 16) | (1 << 15) | (1 << 9) | 2,
        0x0020_0000,
        0x0020_0000,
        4,
        0xE100_0000,
    ];
    for (i, w) in vdl1_words.iter().enumerate() {
        assert!(vram.write(vdl1_base + i * 4, &w.to_be_bytes()));
    }

    // VDL #2 at 0x0021_0014: persistence=0 (hold), HIGH_VERTICAL, BITMAP, LOAD_CURRENT=row0.
    let vdl2_base = 0x0001_0014usize;
    let vdl2_words: [u32; 4] = [
        (1 << 21) | (1 << 19) | (1 << 16),
        0x0020_0000,
        0x0020_0000,
        0,
    ];
    for (i, w) in vdl2_words.iter().enumerate() {
        assert!(vram.write(vdl2_base + i * 4, &w.to_be_bytes()));
    }

    madam.write_word(0x0580, 0x0021_0000);
    madam.write_word(0x0008, mctl::CLUT_DMA | mctl::VIDEO_DMA);

    let mut buf = [0u32; MAX_VDL_ENTRY_WORDS];
    // Line 0 (forced): loads VDL #1, captures curr=row0, prev=row0, steps curr->row1, prev->row0.
    let rec1 = madam.fetch_vdl_entry(true, vram.bytes(), &mut buf).unwrap();
    assert_eq!(rec1.addr, 0x0021_0000);
    assert_eq!(rec1.word_count, 5);
    let cap0 = madam.capture_vdl_rows(4, &vram, &mut sam);
    assert_eq!((cap0.curr_addr, cap0.prev_addr), (0x0020_0000, 0x0020_0000));
    assert_eq!(
        read_sam_row_pixel(sam.bytes(), SAM_VDL_CURR_OFFSET, 0),
        0x1001
    );
    madam.consume_vdl_line();
    assert_eq!(madam.peek_vdl_state().lines_rem, 1);

    // Line 1 (persistence=1 remaining): no VDL fetch, captures curr=row1, prev=row0.
    assert!(
        madam
            .fetch_vdl_entry(false, vram.bytes(), &mut buf)
            .is_none()
    );
    let cap1 = madam.capture_vdl_rows(4, &vram, &mut sam);
    assert_eq!((cap1.curr_addr, cap1.prev_addr), (0x0020_0002, 0x0020_0000));
    assert_eq!(
        read_sam_row_pixel(sam.bytes(), SAM_VDL_CURR_OFFSET, 0),
        0x2002
    );
    assert_eq!(
        read_sam_row_pixel(sam.bytes(), SAM_VDL_PREV_OFFSET, 0),
        0x1001
    );
    madam.consume_vdl_line();
    assert_eq!(madam.peek_vdl_state().lines_rem, 0);

    // Line 2: persistence exhausted -> fetches VDL #2 via relative link at 0x0021_0014.
    let rec2 = madam
        .fetch_vdl_entry(false, vram.bytes(), &mut buf)
        .unwrap();
    assert_eq!(rec2.addr, 0x0021_0014);
    assert_eq!(rec2.word_count, 4);
    assert!(madam.peek_vdl_state().hold);
    let cap2 = madam.capture_vdl_rows(4, &vram, &mut sam);
    assert_eq!(cap2.curr_addr, 0x0020_0000);
    // HIGH_VERTICAL steps by +4*320 = +0x500 preserving bit 1 = 0 -> row 2 (0x3003).
    madam.consume_vdl_line();
    let cap3 = madam.capture_vdl_rows(4, &vram, &mut sam);
    assert_eq!(cap3.curr_addr, 0x0020_0500);
    assert_eq!(
        read_sam_row_pixel(sam.bytes(), SAM_VDL_CURR_OFFSET, 0),
        0x3003
    );
    // Persistence 0 holds indefinitely.
    assert!(
        madam
            .fetch_vdl_entry(false, vram.bytes(), &mut buf)
            .is_none()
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

#[test]
fn either_channel_eight_cancel_discards_a_held_grant() {
    for (offset, value) in [(8, 0), (0x574, u32::MAX)] {
        let mut madam = Madam::power_on(MadamRevision::Green);
        madam.write_word(0x574, 4);
        madam.write_word(8, mctl::PBUS_DMA);
        assert!(madam.grant_pbus(6));
        madam.write_word(offset, value);
        assert!(!madam.state().pbus_requested());
        assert_eq!(madam.state().pbus_effect(), None);
        assert_eq!(madam.commit_pbus(6), None);
        assert_eq!(madam.peek_word(0x570), 0);
        assert_eq!(madam.peek_word(0x578), 0);
        madam.write_word(0x574, 4);
        madam.write_word(8, mctl::PBUS_DMA);
        assert!(madam.grant_pbus(10));
        assert!(madam.commit_pbus(10).is_some());
    }
}

#[test]
fn audio_dma_stack_reloads_clears_next_and_enforces_inter_burst_gap() {
    use crate::{AUDIO_DMA_IDLE, AUDIO_INTER_BURST_B_TICKS, AudioDmaDirection, EO_CRC_BASE};

    let mut madam = Madam::power_on(MadamRevision::Green);
    // Program EI channel 0 (0x0400..=0x040C): NextAddr/NextLen first, then CurAddr/CurLen clears them.
    madam.write_word(0x0408, 0x0001_0007);
    madam.write_word(0x040C, 0x0000_000B);
    assert_eq!(madam.peek_word(0x0408), 0x0001_0004);
    assert_eq!(madam.peek_word(0x040C), 0x0000_0008);
    madam.write_word(0x0400, 0x0300_1003);
    assert_eq!(madam.peek_word(0x0400), 0x0000_1000);
    assert_eq!(madam.peek_word(0x0408), 0);
    madam.write_word(0x0404, 0x0000_0004);
    assert_eq!(madam.peek_word(0x0404), 4);
    assert_eq!(madam.peek_word(0x040C), 0);

    // Program reload pair for auto-loop on EOL.
    madam.write_word(0x0408, 0x0000_2000);
    madam.write_word(0x040C, 0x0000_0000);

    // Grant a 3-word burst at bus_period = 10.
    assert!(madam.grant_audio_dma(0, 3, 20));
    assert!(!madam.grant_pbus(20));

    let b0 = madam.commit_audio_dma(20, 10).unwrap();
    assert_eq!(
        (
            b0.crc,
            b0.channel,
            b0.direction,
            b0.address,
            b0.eol,
            b0.eod,
            b0.burst_complete
        ),
        (
            0,
            0,
            AudioDmaDirection::RamToDspp,
            0x1000,
            false,
            false,
            false
        )
    );
    assert_eq!(madam.state().audio_beats_left(), 2);
    assert!(madam.grant_audio_continuation(40));

    let b1 = madam.commit_audio_dma(40, 10).unwrap();
    assert_eq!(
        (b1.address, b1.eol, b1.eod, b1.burst_complete),
        (0x1004, true, false, false)
    );
    // Auto-loop reloaded CurAddr/CurLen from NextAddr/NextLen.
    assert_eq!(madam.peek_word(0x0400), 0x2000);
    assert_eq!(madam.peek_word(0x0404), 0);
    assert!(madam.grant_audio_continuation(60));

    // Clear NextAddr before beat 3 so beat 3 hits EOD and completes the burst.
    madam.write_word(0x0408, 0);
    let b2 = madam.commit_audio_dma(60, 10).unwrap();
    assert_eq!(
        (b2.address, b2.eol, b2.eod, b2.burst_complete),
        (0x2000, true, true, true)
    );
    assert_eq!(madam.peek_word(0x0404), COLD_PBUS_LEN);
    assert!(madam.state().audio_cur_len_negative(0));
    assert_eq!(madam.state().audio_channel(), AUDIO_DMA_IDLE);
    assert_eq!(
        madam.state().audio_gap_until(),
        60 + AUDIO_INTER_BURST_B_TICKS * 10
    );
    assert!(!madam.grant_audio_dma(0, 1, 220));

    // EO channel 2 (CRC 18, offset 0x0520) single-word EOD burst.
    madam.write_word(0x0520, 0x0000_3000);
    madam.write_word(0x0524, 0);
    assert!(madam.grant_audio_dma(EO_CRC_BASE + 2, 1, 220));
    let eo = madam.commit_audio_dma(220, 10).unwrap();
    assert_eq!(
        (
            eo.crc,
            eo.channel,
            eo.direction,
            eo.address,
            eo.eol,
            eo.eod,
            eo.burst_complete
        ),
        (
            18,
            2,
            AudioDmaDirection::DsppToRam,
            0x3000,
            true,
            true,
            true
        )
    );
}

#[test]
fn audio_dma_validation_rejects_malformed_states() {
    let madam = Madam::power_on(MadamRevision::Green);
    let mutations: [fn(&mut MadamState); 4] = [
        |s| s.audio_channel = 13,
        |s| {
            s.audio_channel = 0;
            s.audio_beats_left = 4;
            s.audio_effect = Some(100);
        },
        |s| {
            s.audio_channel = 0;
            s.audio_beats_left = 1;
            s.audio_effect = None;
        },
        |s| s.audio_gap_until = u64::MAX,
    ];
    for mutate in mutations {
        let mut bad = *madam.state();
        mutate(&mut bad);
        assert_eq!(
            Madam::from_state(bad).err(),
            Some(StateError::InvalidScalar)
        );
    }
}

fn new_dram() -> MemBlock {
    MemBlock::new(
        MemId {
            path: [0; 4],
            key: 16,
        },
        MemClass::Volatile,
        2 * 1024 * 1024,
    )
}

fn write_words(block: &mut MemBlock, offset: usize, words: &[u32]) {
    for (idx, &w) in words.iter().enumerate() {
        assert!(block.write(offset + idx * 4, &w.to_be_bytes()));
    }
}

fn read_fb_pixel(vram: &MemBlock, base_off: usize, width: usize, x: usize, y: usize) -> u16 {
    let off = base_off + 4 * (x + width * (y >> 1)) + 2 * (y & 1);
    u16::from_be_bytes([vram.bytes()[off], vram.bytes()[off + 1]])
}

fn drive_cel_to_stop(
    madam: &mut Madam,
    dram: &mut MemBlock,
    vram: &mut MemBlock,
    bus_period: u64,
    start_at: u64,
    max_ticks: u64,
) -> (u64, Vec<CelEndRecord>) {
    let mut at = start_at;
    let mut ends = Vec::new();
    let mut log = [CelFetchWord { addr: 0, data: 0 }; MAX_CEL_FETCH_WORDS];
    while madam.cel_active() && at < start_at + max_ticks {
        let _ = madam.commit_cel(at, bus_period, dram, vram, Some(&mut log));
        if let Some(end) = madam.advance_cel_internal(at) {
            ends.push(end);
        }
        if madam.cel_active() && madam.state().cel_effect().is_none() {
            let _ = madam.grant_cel(at, bus_period, dram, vram, false);
            if madam.state().cel_phase() == CelPhase::EndCcb {
                if let Some(end) = madam.advance_cel_internal(at) {
                    ends.push(end);
                }
            }
        }
        let next = if let Some(eff) = madam.state().cel_effect() {
            eff
        } else if madam.cel_active() {
            madam.state().cel_ready_at().max(at + bus_period)
        } else {
            break;
        };
        at = next;
    }
    (at, ends)
}

#[test]
fn cel_regctl0_width_decode_and_unpacked_16bpp_and_8bpp_rendering() {
    assert_eq!(decode_regctl0_width(0x14), 320);
    assert_eq!(decode_regctl0_width(0x24), 384);
    assert_eq!(decode_regctl0_width(0x02), 512);
    assert_eq!(decode_regctl0_width(0x22), 640);
    assert_eq!(decode_regctl0_width(0x08), 1024);
    assert_eq!(decode_regctl0_width(0x01), 32);

    let mut madam = Madam::power_on(MadamRevision::Green);
    let mut dram = new_dram();
    let mut vram = new_vram();

    // Configure 320-wide LRFORM framebuffer at VRAM 0x0020_0000, clip [0..=319, 0..=239].
    madam.write_word(0x0120, 0x1F00_1F00);
    madam.write_word(0x0130, 0x0000_1414);
    madam.write_word(0x0134, (239 << 16) | 0x13F);
    madam.write_word(0x013C, 0x0020_0000);
    // Select math blue LSB for output bit 0 (`[29:28] = 2`), bit 15 = 0.
    madam.write_word(0x0110, 2 << cel_ctl0::BIT0_SHIFT);
    // Seed destination pixel (3, 4) with sentinel 0x5555 so transparency is observable.
    assert!(vram.write(4 * (3 + 320 * 2), &0x5555_u16.to_be_bytes()));

    // 16bpp unpacked uncoded source at DRAM 0x1000:
    // SKIPX = 1, TLHPCNT = 2 (3 samples/row -> 2 retained: col 1 & col 2), VCNT = 1 (2 rows),
    // WOFFSET10 = 0 (stride = 8 bytes = 4 halfwords/row).
    // Row 0: [skip=0x7FFF, px0=0x7C01 (red+b0), px1=0x0000 (transparent), pad]
    // Row 1: [skip=0x7FFF, px0=0x03E0 (green),  px1=0x001F (blue),        pad]
    write_words(
        &mut dram,
        0x1000,
        &[0x7FFF_7C01, 0x0000_0000, 0x7FFF_03E0, 0x001F_0000],
    );

    let pre0_16 = (1 << 24) | (1 << 6) | (1 << 4) | 6; // SKIPX=1, VCNT=1, LINEAR, 16bpp
    let pre1_16 = (1 << 12) | 2; // WOFFSET=0, TLLSB=01 (raw bit 0), TLHPCNT=2
    let ccb_16: [u32; 12] = [
        ccb_flags::LAST
            | ccb_flags::NPABS
            | ccb_flags::SPABS
            | ccb_flags::LDSIZE
            | ccb_flags::CCBPRE
            | ccb_flags::YOXY
            | ccb_flags::ACW,
        0,
        0x0000_1000,
        0,
        2 << 16, // X = 2
        4 << 16, // Y = 4
        1 << 20, // HDX = 1.0
        0,
        0,
        1 << 16, // VDY = 1.0
        pre0_16,
        pre1_16,
    ];
    write_words(&mut dram, 0x0200, &ccb_16);

    madam.write_word(0x05A4, 0x0000_0200);
    madam.write_word(0x0100, 1); // SPRSTRT
    assert!(madam.cel_busy());

    let bus_p = 10u64;
    let (end_at, ends) = drive_cel_to_stop(&mut madam, &mut dram, &mut vram, bus_p, 100, 50_000);
    assert!(!madam.cel_busy());
    assert_eq!(
        madam.peek_word(0x0028) & cel_status::SPREND,
        cel_status::SPREND
    );
    assert_eq!(ends.len(), 1);
    // Exact timing: 44 setup + 3 opaque pixels * 1 + 1 transparent * 2 = 49 B-ticks.
    assert_eq!(
        end_at - 100,
        (CEL_CCB_SETUP_B_TICKS + 3 * CEL_PIXEL_WRITE_B_TICKS + CEL_TRANSPARENT_B_TICKS) * bus_p
    );

    assert_eq!(read_fb_pixel(&vram, 0, 320, 2, 4), 0x7C01);
    assert_eq!(read_fb_pixel(&vram, 0, 320, 3, 4), 0x5555); // transparent untouched
    assert_eq!(read_fb_pixel(&vram, 0, 320, 2, 5), 0x03E0);
    assert_eq!(read_fb_pixel(&vram, 0, 320, 3, 5), 0x001F);
}

#[test]
fn cel_unpacked_8bpp_rep8_bgnd_and_noblk_rendering() {
    let mut madam = Madam::power_on(MadamRevision::Green);
    let mut dram = new_dram();
    let mut vram = new_vram();
    madam.write_word(0x0120, 0x1F00_1F00);
    madam.write_word(0x0130, 0x0000_1414);
    madam.write_word(0x0134, (239 << 16) | 0x13F);
    madam.write_word(0x013C, 0x0020_0000);
    madam.write_word(0x0110, 2 << cel_ctl0::BIT0_SHIFT);
    let bus_p = 10u64;

    // 8bpp unpacked uncoded with REP8=1 vs REP8=0, plus BGND + !NOBLK black promotion (0x0400)
    // and BGND + NOBLK (0x0000).
    // Row bytes: [0xE3 (R=7,G=0,B=3), 0x00 (black)]
    write_words(&mut dram, 0x1200, &[0xE300_0000, 0x0000_0000]);
    let ccb_8_rep: [u32; 12] = [
        ccb_flags::LAST
            | ccb_flags::SPABS
            | ccb_flags::LDSIZE
            | ccb_flags::CCBPRE
            | ccb_flags::YOXY
            | ccb_flags::ACW
            | ccb_flags::BGND,
        0,
        0x0000_1200,
        0,
        10 << 16,
        6 << 16,
        1 << 20,
        0,
        0,
        1 << 16,
        (1 << 4) | (1 << 3) | 5, // VCNT=0, LINEAR, REP8=1, 8bpp
        (1 << 12) | 1,           // TLLSB=bit 0, TLHPCNT=1 (2 pixels)
    ];
    write_words(&mut dram, 0x0300, &ccb_8_rep);
    madam.write_word(0x05A4, 0x0000_0300);
    madam.write_word(0x0100, 1);
    let (_, ends2) = drive_cel_to_stop(&mut madam, &mut dram, &mut vram, bus_p, 1000, 50_000);
    assert_eq!(ends2.len(), 1);
    // 0xE3 with REP8=1: R=31 (0x7C00), G=0, B=31 (0x001F) -> 0x7C1F.
    assert_eq!(read_fb_pixel(&vram, 0, 320, 10, 6), 0x7C1F);
    // 0x00 with BGND=1, NOBLK=0 -> promoted to 0x0400.
    assert_eq!(read_fb_pixel(&vram, 0, 320, 11, 6), 0x0400);

    // REP8=0 and NOBLK=1: 0xE3 -> R=28 (0x7000), G=0, B=24 (0x0018); 0x00 -> 0x0000.
    let ccb_8_norep: [u32; 8] = [
        ccb_flags::LAST
            | ccb_flags::SPABS
            | ccb_flags::CCBPRE
            | ccb_flags::YOXY
            | ccb_flags::ACW
            | ccb_flags::BGND
            | ccb_flags::NOBLK,
        0,
        0x0000_1200,
        0,
        10 << 16,
        7 << 16,
        (1 << 4) | 5, // REP8=0, LINEAR, 8bpp
        1,
    ];
    write_words(&mut dram, 0x0340, &ccb_8_norep);
    madam.write_word(0x05A4, 0x0000_0340);
    madam.write_word(0x0100, 1);
    let _ = drive_cel_to_stop(&mut madam, &mut dram, &mut vram, bus_p, 2000, 50_000);
    assert_eq!(read_fb_pixel(&vram, 0, 320, 10, 7), 0x7018);
    assert_eq!(read_fb_pixel(&vram, 0, 320, 11, 7), 0x0000);
}

#[test]
fn cel_ccb_list_relative_ptrs_skip_yoxy_ldplut_lrform_clip_winding_and_pause() {
    let mut madam = Madam::power_on(MadamRevision::Green);
    let mut dram = new_dram();
    let mut vram = new_vram();

    madam.write_word(0x0130, 0x0000_1414); // width = 320
    madam.write_word(0x0134, (11 << 16) | 0xA); // inclusive clip [0..=10, 0..=11]
    madam.write_word(0x013C, 0x0020_0000);
    madam.write_word(0x0110, (2 << cel_ctl0::BIT0_SHIFT) | cel_ctl0::ASCALL);

    // Seed PLUT table at DRAM 0x0800 (16 words).
    write_words(&mut dram, 0x0800, &[0x1111_2222, 0x3333_4444]);

    // LRFORM 16bpp source at DRAM 0x1000 (with embedded PRE0/PRE1 at 0x1000..0x1008):
    // 1 row pair (2 rows), 2 pixels wide (cols 0..2).
    // Word 0: (even=0x7C00, odd=0x03E0), Word 1: (even=0x001F, odd=0x7FE0).
    let pre0_lr = (1 << 4) | 6; // VCNT=0 (1 pair = 2 rows), LINEAR, 16bpp
    let pre1_lr = (1 << 12) | (1 << 11) | 1; // TLLSB=01, LRFORM=1, TLHPCNT=1 (width 2)
    write_words(
        &mut dram,
        0x1000,
        &[pre0_lr, pre1_lr, 0x7C00_03E0, 0x001F_7FE0],
    );

    // CCB #1 at 0x0200: SKIP + LDSIZE + LDPPMP + LDPLUT, relative NEXTPTR -> 0x0240.
    // Relative NEXTPTR base = 0x0200 + 8 = 0x0208 -> offset = 0x38.
    // Relative PLUTPTR base = 0x0200 + 16 = 0x0210 -> offset = 0x5F0 (= 0x0800).
    let ccb1: [u32; 11] = [
        ccb_flags::SKIP | ccb_flags::LDSIZE | ccb_flags::LDPPMP | ccb_flags::LDPLUT,
        0x0000_0038,
        0,
        0x0000_05F0,
        99 << 16, // suppressed by SKIP
        99 << 16,
        1 << 20, // HDX = 1.0
        0,
        0,
        1 << 16, // VDY = 1.0
        0x1F00_1F00,
    ];
    write_words(&mut dram, 0x0200, &ccb1);

    // CCB #2 at 0x0240: draws LRFORM source at (9, 9) -> clips col 10 (writable) and 11 (clipped)!
    // Relative NEXTPTR -> 0x0280 (0x0248 + 0x38), relative SOURCEPTR -> 0x1000 (0x024C + 0x0DB4).
    let ccb2: [u32; 6] = [
        ccb_flags::YOXY | ccb_flags::ACW,
        0x0000_0038,
        0x0000_0DB4,
        0,
        9 << 16,
        9 << 16,
    ];
    write_words(&mut dram, 0x0240, &ccb2);

    // CCB #3 at 0x0280: LAST, YOXY=0 (inherits (9, 11)), MARIA point fill, 16bpp inline PRE0/PRE1.
    write_words(&mut dram, 0x1400, &[0x4444_0000]);
    let ccb3: [u32; 8] = [
        ccb_flags::LAST | ccb_flags::SPABS | ccb_flags::CCBPRE | ccb_flags::MARIA | ccb_flags::ACW,
        0,
        0x0000_1400,
        0,
        0,
        0,
        (1 << 4) | 6,
        (1 << 12), // 1x1
    ];
    write_words(&mut dram, 0x0280, &ccb3);

    madam.write_word(0x05A4, 0x0000_0200);
    madam.write_word(0x0100, 1); // SPRSTRT
    // Request pause right after CCB #1 fetches.
    madam.write_word(0x010C, 1); // SPRPAUS
    let (_, ends_pause) = drive_cel_to_stop(&mut madam, &mut dram, &mut vram, 10, 0, 50_000);
    assert_eq!(ends_pause.len(), 1);
    assert!(madam.cel_paused());
    assert!(madam.cel_busy());
    assert_eq!(
        madam.peek_word(0x0028) & 0xF0,
        cel_status::SPRON | cel_status::SPRPAU | cel_status::SPREND
    );
    assert_eq!(madam.peek_word(0x0120), 0x1F00_1F00);
    assert_eq!(madam.plut()[0], 0x1111);
    assert_eq!(madam.plut()[1], 0x2222);
    assert_eq!(madam.peek_word(0x05A4), 0x0000_0240);

    // Resume via SPRCNTU -> runs CCB #2 and CCB #3 to completion.
    madam.write_word(0x0108, 1); // SPRCNTU
    assert!(madam.cel_busy());
    let (_, ends_done) = drive_cel_to_stop(&mut madam, &mut dram, &mut vram, 10, 50_000, 50_000);
    assert_eq!(ends_done.len(), 2);
    // CCB #2 drew (9,9)=0x7C00, (10,9)=0x001F, (9,10)=0x03E0, (10,10)=0x7FE0;
    // then CCB #3 inherited the stepped origin (9,11).
    assert_eq!(read_fb_pixel(&vram, 0, 320, 9, 9), 0x7C00);
    assert_eq!(read_fb_pixel(&vram, 0, 320, 10, 9), 0x001F);
    assert_eq!(read_fb_pixel(&vram, 0, 320, 9, 10), 0x03E0);
    assert_eq!(read_fb_pixel(&vram, 0, 320, 10, 10), 0x7FE0);
    assert_eq!(read_fb_pixel(&vram, 0, 320, 9, 11), 0x4444);
}

#[test]
fn cel_sprstop_and_packed_boundary_handling() {
    let mut madam = Madam::power_on(MadamRevision::Green);
    let mut dram = new_dram();
    let mut vram = new_vram();
    write_words(
        &mut dram,
        0x0240,
        &[ccb_flags::LAST | ccb_flags::SKIP, 0, 0, 0, 0, 0],
    );

    // Verify SPRSTOP aborts in-flight CEL work cleanly.
    madam.write_word(0x05A4, 0x0000_0240);
    madam.write_word(0x0100, 1);
    assert!(madam.grant_cel(100_000, 10, &dram, &vram, false));
    assert_eq!(
        madam.state().cel_effect(),
        Some(100_000 + CEL_CCB_FETCH_B_TICKS * 10)
    );
    madam.write_word(0x0104, 1); // SPRSTOP
    assert!(!madam.cel_busy());
    assert!(!madam.cel_active());
    assert_eq!(madam.state().cel_effect(), None);
    assert_eq!(
        madam.commit_cel(100_020, 10, &mut dram, &mut vram, None),
        CelCommitOutcome::None
    );

    // Verify packed / coded CCBs walk cleanly without hanging (CEL2 boundary).
    let ccb_packed: [u32; 7] = [
        ccb_flags::LAST | ccb_flags::PACKED | ccb_flags::CCBPRE | ccb_flags::ACW,
        0,
        0x0000_1000,
        0,
        0,
        0,
        0x0000_0015, // coded/packed
    ];
    write_words(&mut dram, 0x0400, &ccb_packed);
    madam.write_word(0x05A4, 0x0000_0400);
    madam.write_word(0x0100, 1);
    let (_, packed_ends) = drive_cel_to_stop(&mut madam, &mut dram, &mut vram, 10, 110_000, 50_000);
    assert_eq!(packed_ends.len(), 1);
}

#[test]
fn cel_waits_for_whole_cpu_cycles_in_pauses_and_after_a_burst() {
    let wait = |phase, burst, pause: u64, idle| {
        let mut madam = Madam::power_on(MadamRevision::Green);
        madam.state.cel_phase = phase;
        madam.state.cel_burst_count = burst;
        madam.state.cel_ready_at = 1000 + pause;
        madam.yield_cel_to_cpu(1000, 30, || idle);
        let state = madam.state();
        (state.cel_ready_at() - 1000, state.cel_burst_count())
    };
    let scan = CelPhase::ScanPixel;
    // No pause: only a full burst gives the bus away, for one cycle.
    assert_eq!(wait(scan, 3, 0, false), (0, 3));
    assert_eq!(wait(scan, CEL_BURST_MAX, 0, false), (30, 0));
    // A pause ends with a CPU cycle, unless the CPU is off the bus.
    assert_eq!(wait(scan, 1, 10, false), (30, 1));
    assert_eq!(wait(scan, 1, 30, false), (30, 1));
    assert_eq!(wait(scan, 1, 40, false), (60, 1));
    assert_eq!(wait(scan, 1, 10, true), (10, 1));
    // Setup and list fetches do not wait here.
    assert_eq!(wait(CelPhase::SetupWait, 1, 10, false), (10, 1));
}

#[test]
fn cel_state_validation_rejects_malformed_states() {
    let madam = Madam::power_on(MadamRevision::Green);
    let mutations: [fn(&mut MadamState); 10] = [
        |s| s.cel_ccb_addr = 0x0000_0002,
        |s| s.cel_src_y = 2049,
        |s| {
            s.cel_phase = CelPhase::ScanPixel;
            s.cel_quad_x = 10;
            s.cel_quad_x_end = 5;
        },
        |s| {
            s.cel_phase = CelPhase::ScanPixel;
            s.cel_burst_count = CEL_BURST_MAX + 1;
        },
        |s| s.cel_effect = Some(100),
        |s| {
            s.cel_phase = CelPhase::FetchCcb;
            s.cel_ccb_addr = 0x0200;
            s.cel_effect = Some(100);
            s.mctl = mctl::PBUS_DMA;
            s.dma_stack[(0x0574 - 0x0400) / 4] = 0;
            s.pbus_effect = Some(100);
        },
        |s| {
            s.cel_phase = CelPhase::ScanPixel;
            s.cel_effect = Some(100);
            s.cel_pending_addr = 0x0100_0000;
        },
        |s| {
            s.cel_phase = CelPhase::ScanPixel;
            s.cel_effect = Some(100);
            s.cel_pending_addr = 0x0020_0001;
        },
        |s| s.cel_ready_at = u64::MAX,
        |s| s.cel_ready_at = 50, // non-zero while Idle
    ];
    for mutate in mutations {
        let mut bad = *madam.state();
        mutate(&mut bad);
        assert_eq!(
            Madam::from_state(bad).err(),
            Some(StateError::InvalidScalar)
        );
    }
}

#[test]
fn cel_packed_state_validation_rejects_malformed_states() {
    let madam = Madam::power_on(MadamRevision::Green);
    let packed_mutations: [fn(&mut MadamState); 11] = [
        |s| s.cel_pkt_mode = CelPacketMode::NeedRowHeader,
        |s| {
            s.cel_phase = CelPhase::ScanPixel;
            s.cel_flags = ccb_flags::PACKED;
            s.cel_pkt_mode = CelPacketMode::Inactive;
        },
        |s| {
            s.cel_phase = CelPhase::ScanPixel;
            s.cel_flags = 0;
            s.cel_pkt_mode = CelPacketMode::NeedRowHeader;
        },
        |s| {
            s.cel_phase = CelPhase::ScanPixel;
            s.cel_flags = ccb_flags::PACKED;
            s.cel_pkt_mode = CelPacketMode::NeedRowHeader;
            s.cel_pkt_row_addr = 0x0000_1002;
        },
        |s| {
            s.cel_phase = CelPhase::ScanPixel;
            s.cel_flags = ccb_flags::PACKED;
            s.cel_pkt_mode = CelPacketMode::NeedPacket;
            s.cel_pkt_row_bits = 32;
        },
        |s| {
            s.cel_phase = CelPhase::ScanPixel;
            s.cel_flags = ccb_flags::PACKED;
            s.cel_pkt_mode = CelPacketMode::NeedPacket;
            s.cel_pkt_row_bits = 72;
        },
        |s| {
            s.cel_phase = CelPhase::ScanPixel;
            s.cel_flags = ccb_flags::PACKED;
            s.cel_pkt_mode = CelPacketMode::NeedPacket;
            s.cel_pkt_row_bits = 64;
            s.cel_pkt_bit_pos = 65;
        },
        |s| {
            s.cel_phase = CelPhase::ScanPixel;
            s.cel_flags = ccb_flags::PACKED;
            s.cel_pkt_mode = CelPacketMode::Literal;
            s.cel_pkt_row_bits = 64;
            s.cel_pkt_rem = 0;
        },
        |s| {
            s.cel_phase = CelPhase::ScanPixel;
            s.cel_flags = ccb_flags::PACKED;
            s.cel_pkt_mode = CelPacketMode::Literal;
            s.cel_pkt_row_bits = 64;
            s.cel_pkt_rem = 65;
        },
        |s| {
            s.cel_phase = CelPhase::ScanPixel;
            s.cel_flags = ccb_flags::PACKED;
            s.cel_pkt_mode = CelPacketMode::NeedPacket;
            s.cel_pkt_row_bits = 64;
            s.cel_pkt_skip_rem = 16;
        },
        |s| {
            s.cel_phase = CelPhase::ScanPixel;
            s.cel_flags = ccb_flags::PACKED;
            s.cel_pkt_mode = CelPacketMode::NeedRowHeader;
            s.cel_effect = Some(100);
            s.cel_pending_addr = 0x0020_0000;
        },
    ];
    for mutate in packed_mutations {
        let mut bad = *madam.state();
        mutate(&mut bad);
        assert_eq!(
            Madam::from_state(bad).err(),
            Some(StateError::InvalidScalar)
        );
    }
}

/// MSB-first bit packer for synthetic unpacked sub-byte and packed CEL fixtures.
struct BitWriter {
    bytes: Vec<u8>,
    bit_pos: usize,
}

impl BitWriter {
    fn new() -> Self {
        Self {
            bytes: Vec::new(),
            bit_pos: 0,
        }
    }

    fn push(&mut self, value: u32, width: u8) {
        for shift in (0..width).rev() {
            let bit = ((value >> shift) & 1) != 0;
            let byte_idx = self.bit_pos >> 3;
            let bit_in_byte = 7 - (self.bit_pos & 7);
            if byte_idx >= self.bytes.len() {
                self.bytes.push(0);
            }
            if bit {
                self.bytes[byte_idx] |= 1 << bit_in_byte;
            }
            self.bit_pos += 1;
        }
    }

    fn finish_words(mut self, min_words: usize) -> Vec<u32> {
        let target_bytes = self.bytes.len().div_ceil(4).max(min_words) * 4;
        self.bytes.resize(target_bytes, 0);
        self.bytes
            .chunks_exact(4)
            .map(|c| u32::from_be_bytes([c[0], c[1], c[2], c[3]]))
            .collect()
    }
}

fn setup_cel_fb(madam: &mut Madam) {
    madam.write_word(0x0120, 0x1F00_1F00);
    madam.write_word(0x0130, 0x0000_1414);
    madam.write_word(0x0134, (239 << 16) | 0x13F);
    madam.write_word(0x0138, 0x0020_0000);
    madam.write_word(0x013C, 0x0020_0000);
    // Output bit 0 = math blue LSB, FB_LSB = bit 0, IPNLSB = source bit 0, ASCALL enabled.
    madam.write_word(
        0x0110,
        (2 << cel_ctl0::BIT0_SHIFT)
            | (1 << cel_ctl0::FB_LSB_SHIFT)
            | (1 << cel_ctl0::IPNLSB_SHIFT)
            | cel_ctl0::ASCALL,
    );
}

fn build_unit_ccb(
    flags: u32,
    src_ptr: u32,
    plut_ptr: u32,
    x: u32,
    y: u32,
    pre0: u32,
    pre1: Option<u32>,
) -> Vec<u32> {
    let mut words = alloc::vec![
        flags
            | ccb_flags::LAST
            | ccb_flags::SPABS
            | ccb_flags::PPABS
            | ccb_flags::LDSIZE
            | ccb_flags::CCBPRE
            | ccb_flags::YOXY,
        0,
        src_ptr,
        plut_ptr,
        x << 16,
        y << 16,
        1 << 20,
        0,
        0,
        1 << 16,
        pre0,
    ];
    if let Some(p1) = pre1 {
        words.push(p1);
    }
    words
}

fn run_single_ccb(
    madam: &mut Madam,
    dram: &mut MemBlock,
    vram: &mut MemBlock,
    ccb_addr: usize,
    ccb_words: &[u32],
    start_at: u64,
) -> (u64, Vec<CelEndRecord>) {
    write_words(dram, ccb_addr, ccb_words);
    madam.write_word(0x05A4, u32::try_from(ccb_addr).unwrap());
    madam.write_word(0x0100, 1);
    drive_cel_to_stop(madam, dram, vram, 10, start_at, 200_000)
}

fn seed_32_entry_plut(madam: &mut Madam, dram: &mut MemBlock, addr: usize) -> [u16; 32] {
    let mut entries = [0u16; 32];
    for (idx, slot) in entries.iter_mut().enumerate() {
        let code = u16::try_from(idx + 1).unwrap();
        *slot = ((code & 0x1F) << 10) | (((code * 3) & 0x1F) << 5) | (code & 0x1F);
        if *slot == 0 {
            *slot = 0x7C21;
        }
    }
    entries[28] = 0x0000;
    let mut words = [0u32; 16];
    for i in 0..16usize {
        words[i] = (u32::from(entries[i * 2]) << 16) | u32::from(entries[i * 2 + 1]);
        madam.write_word(0x0180 + u32::try_from(i * 4).unwrap(), words[i]);
    }
    write_words(dram, addr, &words);
    entries
}

#[test]
fn cel_coded_unpacked_1_2_4_bpp_plut_pluta_and_cycle_costs() {
    let mut madam = Madam::power_on(MadamRevision::Green);
    let mut dram = new_dram();
    let mut vram = new_vram();
    setup_cel_fb(&mut madam);
    let plut_entries = seed_32_entry_plut(&mut madam, &mut dram, 0x0800);

    // 1 bpp coded unpacked (PLUTA = 0x0D -> indices 26, 27; LDPLUT = 4 words = +8 B-ticks).
    let mut w1 = BitWriter::new();
    w1.push(0, 1);
    w1.push(1, 1);
    write_words(&mut dram, 0x1000, &w1.finish_words(2));
    let ccb1 = build_unit_ccb(
        ccb_flags::ACW | ccb_flags::LDPLUT | 0x0D,
        0x1000,
        0x0800,
        0,
        0,
        1,
        Some((1 << 12) | 1),
    );
    let (end1, _) = run_single_ccb(&mut madam, &mut dram, &mut vram, 0x0200, &ccb1, 0);
    assert_eq!(
        end1,
        (CEL_CCB_SETUP_B_TICKS + 4 * 2 + 2 * CEL_PIXEL_WRITE_B_TICKS) * 10
    );
    assert_eq!(read_fb_pixel(&vram, 0, 320, 0, 0), plut_entries[26]);
    assert_eq!(read_fb_pixel(&vram, 0, 320, 1, 0), plut_entries[27]);

    // 2 bpp coded unpacked (PLUTA = 0x0F masked by 0x0E -> 28..=31; entry 28 = transp).
    assert!(vram.write(2, &0x5A5A_u16.to_be_bytes()));
    let mut w2 = BitWriter::new();
    for v in 0..4u32 {
        w2.push(v, 2);
    }
    write_words(&mut dram, 0x1040, &w2.finish_words(2));
    let ccb2 = build_unit_ccb(
        ccb_flags::ACW | ccb_flags::LDPLUT | 0x0F,
        0x1040,
        0x0800,
        0,
        1,
        2,
        Some((1 << 12) | 3),
    );
    let (end2, _) = run_single_ccb(&mut madam, &mut dram, &mut vram, 0x0240, &ccb2, 10_000);
    assert_eq!(
        end2 - 10_000,
        (CEL_CCB_SETUP_B_TICKS + 4 * 2 + 3 * CEL_PIXEL_WRITE_B_TICKS + CEL_TRANSPARENT_B_TICKS)
            * 10
    );
    assert_eq!(read_fb_pixel(&vram, 0, 320, 0, 1), 0x5A5A);
    assert_eq!(read_fb_pixel(&vram, 0, 320, 1, 1), plut_entries[29]);
    assert_eq!(read_fb_pixel(&vram, 0, 320, 2, 1), plut_entries[30]);
    assert_eq!(read_fb_pixel(&vram, 0, 320, 3, 1), plut_entries[31]);

    // 4 bpp coded unpacked (PLUTA=0x0F -> 16..=31; SKIPX=1, VCNT=1 (2 rows), WOFFSET8=1 (12B)).
    let mut w4_r0 = BitWriter::new();
    for v in [0u32, 1, 2, 3] {
        w4_r0.push(v, 4);
    }
    let mut w4_r1 = BitWriter::new();
    for v in [0u32, 4, 5, 6] {
        w4_r1.push(v, 4);
    }
    write_words(&mut dram, 0x1080, &w4_r0.finish_words(3));
    write_words(&mut dram, 0x108C, &w4_r1.finish_words(3));
    let ccb4 = build_unit_ccb(
        ccb_flags::ACW | ccb_flags::LDPLUT | 0x0F,
        0x1080,
        0x0800,
        0,
        2,
        (1 << 24) | (1 << 6) | 3, // SKIPX=1, VCNT=1 (2 rows), coded 4bpp
        Some((1 << 12) | (1 << 24) | 3), // WOFFSET8=1 (12B stride), TLHPCNT=3 -> 3 retained/row
    );
    let (end4, _) = run_single_ccb(&mut madam, &mut dram, &mut vram, 0x0280, &ccb4, 20_000);
    assert_eq!(
        end4 - 20_000,
        (CEL_CCB_SETUP_B_TICKS + 8 * 2 + 6 * CEL_PIXEL_WRITE_B_TICKS) * 10
    );
    assert_eq!(read_fb_pixel(&vram, 0, 320, 0, 2), plut_entries[17]);
    assert_eq!(read_fb_pixel(&vram, 0, 320, 2, 2), plut_entries[19]);
    assert_eq!(read_fb_pixel(&vram, 0, 320, 0, 3), plut_entries[20]);
    assert_eq!(read_fb_pixel(&vram, 0, 320, 2, 3), plut_entries[22]);
}

#[test]
fn cel_coded_unpacked_6_8_16_bpp_and_cycle_costs() {
    let mut madam = Madam::power_on(MadamRevision::Green);
    let mut dram = new_dram();
    let mut vram = new_vram();
    setup_cel_fb(&mut madam);
    let plut_entries = seed_32_entry_plut(&mut madam, &mut dram, 0x0800);

    // 6 bpp coded unpacked (crosses byte and 32-bit word boundaries; PLUTA ignored).
    let mut w6 = BitWriter::new();
    for v in [0x01u32, 0x22, 0x03, 0x24, 0x05, 0x26] {
        w6.push(v, 6);
    }
    write_words(&mut dram, 0x10C0, &w6.finish_words(2));
    let six_bit_ccb = build_unit_ccb(
        ccb_flags::ACW | ccb_flags::LDPLUT | 0x0F,
        0x10C0,
        0x0800,
        0,
        3,
        4,
        Some((1 << 12) | 5),
    );
    let (six_bit_end, _) =
        run_single_ccb(&mut madam, &mut dram, &mut vram, 0x02C0, &six_bit_ccb, 0);
    assert_eq!(
        six_bit_end,
        (CEL_CCB_SETUP_B_TICKS + 16 * 2 + 6 * CEL_PIXEL_WRITE_B_TICKS) * 10
    );
    for col in 0..6usize {
        assert_eq!(read_fb_pixel(&vram, 0, 320, col, 3), plut_entries[col + 1]);
    }

    // 8 bpp and 16 bpp coded unpacked (high AMV/P bits ignored for PLUT index [4:0]).
    write_words(&mut dram, 0x1100, &[0xE7A9_0000, 0]);
    let ccb8 = build_unit_ccb(
        ccb_flags::ACW | 0x0F,
        0x1100,
        0,
        0,
        4,
        5,
        Some((1 << 12) | 1),
    );
    let (end8, _) = run_single_ccb(&mut madam, &mut dram, &mut vram, 0x0300, &ccb8, 10_000);
    assert_eq!(
        end8 - 10_000,
        (CEL_CCB_SETUP_B_TICKS + 2 * CEL_PIXEL_WRITE_B_TICKS) * 10
    );
    assert_eq!(read_fb_pixel(&vram, 0, 320, 0, 4), plut_entries[7]);
    assert_eq!(read_fb_pixel(&vram, 0, 320, 1, 4), plut_entries[9]);

    write_words(&mut dram, 0x1140, &[0x92AB_3F0C, 0]);
    let word_ccb = build_unit_ccb(
        ccb_flags::ACW | 0x0F,
        0x1140,
        0,
        0,
        5,
        6,
        Some((1 << 12) | 1),
    );
    let (word_end, _) = run_single_ccb(&mut madam, &mut dram, &mut vram, 0x0340, &word_ccb, 20_000);
    assert_eq!(
        word_end - 20_000,
        (CEL_CCB_SETUP_B_TICKS + 2 * CEL_PIXEL_WRITE_B_TICKS) * 10
    );
    assert_eq!(read_fb_pixel(&vram, 0, 320, 0, 5), plut_entries[0x0B]);
    assert_eq!(read_fb_pixel(&vram, 0, 320, 1, 5), plut_entries[0x0C]);
}

#[test]
fn cel_coded_plutpos_ipnlsb_bgnd_and_noblk() {
    let mut madam = Madam::power_on(MadamRevision::Green);
    let mut dram = new_dram();
    let mut vram = new_vram();
    setup_cel_fb(&mut madam);

    // Entry 0 = 0x8000 (P/V=1, RGB=0), Entry 1 = 0x8421 (V=1, R=1, G=1, B=1, H=1),
    // Entry 2 = 0x0010 (V=0, R=0, G=0, B=16, H=0 -> bit 4 = 1).
    madam.write_word(0x0180, 0x8000_8421);
    madam.write_word(0x0184, 0x0010_0000);
    write_words(&mut dram, 0x1000, &[0x00_01_02_00, 0]);

    // Select bit15 = pos_v (3), bit0 = pos_h (3), IPNLSB = bit 4 (2), PLUTPOS = 1, BGND = 1.
    madam.write_word(
        0x0110,
        (3 << cel_ctl0::BIT15_SHIFT) | (3 << cel_ctl0::BIT0_SHIFT) | (2 << cel_ctl0::IPNLSB_SHIFT),
    );
    let ccb = build_unit_ccb(
        ccb_flags::ACW | ccb_flags::PLUTPOS | ccb_flags::BGND,
        0x1000,
        0,
        0,
        0,
        5, // coded 8bpp
        Some((2 << 12) | 2),
    );
    let _ = run_single_ccb(&mut madam, &mut dram, &mut vram, 0x0200, &ccb, 0);
    // Entry 0: black promoted to R=1 (0x0400), PLUTPOS V=1/H=0 -> 0x8400.
    assert_eq!(read_fb_pixel(&vram, 0, 320, 0, 0), 0x8400);
    // Entry 1: R=1, G=1, B=(0|bit4=0)=0, PLUTPOS V=1/H=1 -> 0x8421.
    assert_eq!(read_fb_pixel(&vram, 0, 320, 1, 0), 0x8421);
    // Entry 2: B=16|bit4=17, bit0=pos_h=0 -> 0x0010.
    assert_eq!(read_fb_pixel(&vram, 0, 320, 2, 0), 0x0010);

    // Same entries with bit0 = math blue LSB (2), IPNLSB = bit 4 (2), BGND + NOBLK.
    madam.write_word(
        0x0110,
        (2 << cel_ctl0::BIT0_SHIFT) | (1 << cel_ctl0::IPNLSB_SHIFT),
    );
    let ccb_noblk = build_unit_ccb(
        ccb_flags::ACW | ccb_flags::BGND | ccb_flags::NOBLK,
        0x1000,
        0,
        0,
        1,
        5,
        Some((2 << 12) | 2),
    );
    let _ = run_single_ccb(&mut madam, &mut dram, &mut vram, 0x0240, &ccb_noblk, 10_000);
    assert_eq!(read_fb_pixel(&vram, 0, 320, 0, 1), 0x0000);
    assert_eq!(read_fb_pixel(&vram, 0, 320, 2, 1), 0x0011);
}

#[test]
fn cel_packed_woffset8_packets_skipx_and_cycle_costs() {
    let mut madam = Madam::power_on(MadamRevision::Green);
    let mut dram = new_dram();
    let mut vram = new_vram();
    setup_cel_fb(&mut madam);

    // PLUT: 0 = 0x0000 (decoded transparent), 1 = 0x7C00, 2 = 0x03E0, 3 = 0x001F, 4 = 0x7FE0.
    madam.write_word(0x0180, 0x0000_7C00);
    madam.write_word(0x0184, 0x03E0_001F);
    madam.write_word(0x0188, 0x7FE0_0000);
    // Sentinel at (2, 0) and (3, 0) to prove `10` transparent packet bypasses BGND=1.
    assert!(vram.write(4 * 2, &0x4242_u16.to_be_bytes()));
    assert!(vram.write(4 * 3, &0x4343_u16.to_be_bytes()));

    // Coded 4 bpp packed (`WOFFSET8` = 0 -> 8B/row, 2 rows):
    // Row 0: lit(2): [1, 2], transp(2), rep(3): 3, eol(00).
    let mut r0 = BitWriter::new();
    r0.push(0, 8); // WOFFSET8 = 0 (2 words = 8 bytes)
    r0.push(1, 2);
    r0.push(1, 6); // lit count=2
    r0.push(1, 4);
    r0.push(2, 4);
    r0.push(2, 2);
    r0.push(1, 6); // transp count=2
    r0.push(3, 2);
    r0.push(2, 6); // rep count=3
    r0.push(3, 4);
    r0.push(0, 2); // EOL
    // Row 1: rep(1): 0 (decoded black, BGND=1 -> 0x0400), lit(1): [4], eol(00).
    let mut r1 = BitWriter::new();
    r1.push(0, 8); // WOFFSET8 = 0
    r1.push(3, 2);
    r1.push(0, 6); // rep count=1
    r1.push(0, 4);
    r1.push(1, 2);
    r1.push(0, 6); // lit count=1
    r1.push(4, 4);
    r1.push(0, 2); // EOL
    write_words(&mut dram, 0x1000, &r0.finish_words(2));
    write_words(&mut dram, 0x1008, &r1.finish_words(2));

    let ccb = build_unit_ccb(
        ccb_flags::ACW | ccb_flags::PACKED | ccb_flags::BGND,
        0x1000,
        0,
        0,
        0,
        (1 << 6) | 3, // VCNT=1 (2 rows), coded 4bpp
        None,
    );
    let (end_at, _) = run_single_ccb(&mut madam, &mut dram, &mut vram, 0x0200, &ccb, 0);
    let row0_ticks = CEL_PACKED_ROW_HDR_B_TICKS
        + CEL_PACKED_PKT_HDR_B_TICKS
        + 2 * CEL_PIXEL_WRITE_B_TICKS
        + CEL_PACKED_TRANSPARENT_PKT_B_TICKS
        + CEL_PACKED_PKT_HDR_B_TICKS
        + 3 * CEL_PIXEL_WRITE_B_TICKS
        + CEL_PACKED_EOL_B_TICKS;
    let row1_ticks = CEL_PACKED_ROW_HDR_B_TICKS
        + CEL_PACKED_PKT_HDR_B_TICKS
        + CEL_PIXEL_WRITE_B_TICKS
        + CEL_PACKED_PKT_HDR_B_TICKS
        + CEL_PIXEL_WRITE_B_TICKS
        + CEL_PACKED_EOL_B_TICKS;
    assert_eq!(
        end_at,
        (CEL_CCB_SETUP_B_TICKS + row0_ticks + row1_ticks) * 10
    );

    assert_eq!(read_fb_pixel(&vram, 0, 320, 0, 0), 0x7C00);
    assert_eq!(read_fb_pixel(&vram, 0, 320, 1, 0), 0x03E0);
    assert_eq!(read_fb_pixel(&vram, 0, 320, 2, 0), 0x4242);
    assert_eq!(read_fb_pixel(&vram, 0, 320, 3, 0), 0x4343);
    assert_eq!(read_fb_pixel(&vram, 0, 320, 4, 0), 0x001F);
    assert_eq!(read_fb_pixel(&vram, 0, 320, 5, 0), 0x001F);
    assert_eq!(read_fb_pixel(&vram, 0, 320, 6, 0), 0x001F);
    assert_eq!(read_fb_pixel(&vram, 0, 320, 0, 1), 0x0400);
    assert_eq!(read_fb_pixel(&vram, 0, 320, 1, 1), 0x7FE0);
}

#[test]
fn cel_packed_inline_pre0_skipx_and_1_2_6_bpp() {
    let mut madam = Madam::power_on(MadamRevision::Green);
    let mut dram = new_dram();
    let mut vram = new_vram();
    setup_cel_fb(&mut madam);
    madam.write_word(0x0180, 0x0000_7C00);
    madam.write_word(0x0184, 0x03E0_001F);
    madam.write_word(0x0188, 0x7FE0_7C1F);

    // Packed SKIPX=2 with CCBPRE=0 (inline PRE0 at SOURCEPTR, data starts at +4).
    let mut rs = BitWriter::new();
    rs.push(0, 8);
    rs.push(1, 2);
    rs.push(2, 6); // lit count=3: [1, 2, 4] -> skip 1 & 2, draw 4 at (0, 2)
    rs.push(1, 4);
    rs.push(2, 4);
    rs.push(4, 4);
    rs.push(0, 2);
    let mut inline_src = alloc::vec![(2 << 24) | 3]; // PRE0: SKIPX=2, coded 4bpp
    inline_src.extend_from_slice(&rs.finish_words(2));
    write_words(&mut dram, 0x1040, &inline_src);
    let ccb_skip: [u32; 10] = [
        ccb_flags::LAST
            | ccb_flags::SPABS
            | ccb_flags::LDSIZE
            | ccb_flags::YOXY
            | ccb_flags::ACW
            | ccb_flags::PACKED,
        0,
        0x1040,
        0,
        0,
        2 << 16,
        1 << 20,
        0,
        0,
        1 << 16,
    ];
    let (end_skip, _) = run_single_ccb(&mut madam, &mut dram, &mut vram, 0x0240, &ccb_skip, 0);
    assert_eq!(
        end_skip,
        (CEL_CCB_SETUP_B_TICKS
            + CEL_PACKED_ROW_HDR_B_TICKS
            + CEL_PACKED_PKT_HDR_B_TICKS
            + 2 * CEL_CLIPPED_B_TICKS
            + CEL_PIXEL_WRITE_B_TICKS
            + CEL_PACKED_EOL_B_TICKS)
            * 10
    );
    assert_eq!(read_fb_pixel(&vram, 0, 320, 0, 2), 0x7FE0);

    // Packed 1 bpp (`WOFFSET8`, PLUTA=0x01 -> entries 2, 3) and 6 bpp (`WOFFSET8`).
    let mut r1 = BitWriter::new();
    r1.push(0, 8);
    r1.push(1, 2);
    r1.push(1, 6); // lit count=2: [0, 1] -> entries 2, 3
    r1.push(0, 1);
    r1.push(1, 1);
    r1.push(0, 2);
    write_words(&mut dram, 0x1080, &r1.finish_words(2));
    let ccb_1p = build_unit_ccb(
        ccb_flags::ACW | ccb_flags::PACKED | 0x01,
        0x1080,
        0,
        0,
        3,
        1,
        None,
    );
    let _ = run_single_ccb(&mut madam, &mut dram, &mut vram, 0x0280, &ccb_1p, 10_000);
    assert_eq!(read_fb_pixel(&vram, 0, 320, 0, 3), 0x03E0);
    assert_eq!(read_fb_pixel(&vram, 0, 320, 1, 3), 0x001F);

    let mut r6 = BitWriter::new();
    r6.push(0, 8);
    r6.push(1, 2);
    r6.push(2, 6); // lit count=3: [1, 0x24 (idx 4), 5]
    r6.push(1, 6);
    r6.push(0x24, 6);
    r6.push(5, 6);
    r6.push(0, 2);
    write_words(&mut dram, 0x10C0, &r6.finish_words(2));
    let ccb_6p = build_unit_ccb(ccb_flags::ACW | ccb_flags::PACKED, 0x10C0, 0, 0, 4, 4, None);
    let _ = run_single_ccb(&mut madam, &mut dram, &mut vram, 0x02C0, &ccb_6p, 20_000);
    assert_eq!(read_fb_pixel(&vram, 0, 320, 0, 4), 0x7C00);
    assert_eq!(read_fb_pixel(&vram, 0, 320, 1, 4), 0x7FE0);
    assert_eq!(read_fb_pixel(&vram, 0, 320, 2, 4), 0x7C1F);
}

#[test]
fn cel_packed_woffset10_8bpp_16bpp_rep8_and_transparent_bypass_cost() {
    let mut madam = Madam::power_on(MadamRevision::Green);
    let mut dram = new_dram();
    let mut vram = new_vram();
    setup_cel_fb(&mut madam);

    // Packed uncoded 8 bpp (`WOFFSET10` 2-byte header) with REP8=1: lit(2) [0xE3, 0x1C], EOL.
    let mut r8 = BitWriter::new();
    r8.push(0, 16); // WOFFSET10 = 0 (8 bytes)
    r8.push(1, 2);
    r8.push(1, 6);
    r8.push(0xE3, 8);
    r8.push(0x1C, 8);
    r8.push(0, 2);
    write_words(&mut dram, 0x1000, &r8.finish_words(2));
    let ccb8 = build_unit_ccb(
        ccb_flags::ACW | ccb_flags::PACKED,
        0x1000,
        0,
        0,
        0,
        (1 << 4) | (1 << 3) | 5, // LINEAR, REP8=1, 8bpp
        None,
    );
    let _ = run_single_ccb(&mut madam, &mut dram, &mut vram, 0x0200, &ccb8, 0);
    assert_eq!(read_fb_pixel(&vram, 0, 320, 0, 0), 0x7C1F);
    assert_eq!(read_fb_pixel(&vram, 0, 320, 1, 0), 0x03E0);

    // Packed uncoded 16 bpp (`WOFFSET10` = 1 -> 12 bytes, IPNLSB=1): rep(2) 0x7C01, lit(1) 0x001F, EOL.
    let mut r16 = BitWriter::new();
    r16.push(1, 16); // WOFFSET10 = 1 (3 words = 12 bytes)
    r16.push(3, 2);
    r16.push(1, 6); // rep count=2
    r16.push(0x7C01, 16);
    r16.push(1, 2);
    r16.push(0, 6); // lit count=1
    r16.push(0x001F, 16);
    r16.push(0, 2);
    write_words(&mut dram, 0x1040, &r16.finish_words(3));
    let ccb16 = build_unit_ccb(
        ccb_flags::ACW | ccb_flags::PACKED,
        0x1040,
        0,
        0,
        1,
        (1 << 4) | 6, // LINEAR, 16bpp
        None,
    );
    let _ = run_single_ccb(&mut madam, &mut dram, &mut vram, 0x0240, &ccb16, 10_000);
    assert_eq!(read_fb_pixel(&vram, 0, 320, 0, 1), 0x7C01);
    assert_eq!(read_fb_pixel(&vram, 0, 320, 1, 1), 0x7C01);
    assert_eq!(read_fb_pixel(&vram, 0, 320, 2, 1), 0x001F);
}

#[test]
fn cel_packed_transparent_bypass_beats_decoded_transparent_cost() {
    let mut madam = Madam::power_on(MadamRevision::Green);
    let mut dram = new_dram();
    let mut vram = new_vram();
    setup_cel_fb(&mut madam);

    // Compare 8-pixel transparent packet (`10`) vs 8 decoded-zero pixels (`11` of 0x00).
    let mut fast_t = BitWriter::new();
    fast_t.push(0, 16);
    fast_t.push(2, 2);
    fast_t.push(7, 6); // transparent count=8
    fast_t.push(0, 2);
    write_words(&mut dram, 0x1080, &fast_t.finish_words(2));
    let ccb_fast = build_unit_ccb(
        ccb_flags::ACW | ccb_flags::PACKED,
        0x1080,
        0,
        0,
        2,
        (1 << 4) | 5,
        None,
    );
    let (end_fast, _) = run_single_ccb(&mut madam, &mut dram, &mut vram, 0x0280, &ccb_fast, 0);

    let mut slow_t = BitWriter::new();
    slow_t.push(0, 16);
    slow_t.push(3, 2);
    slow_t.push(7, 6); // repeat count=8 of 0x00
    slow_t.push(0, 8);
    slow_t.push(0, 2);
    write_words(&mut dram, 0x10C0, &slow_t.finish_words(2));
    let ccb_slow = build_unit_ccb(
        ccb_flags::ACW | ccb_flags::PACKED,
        0x10C0,
        0,
        0,
        2,
        (1 << 4) | 5,
        None,
    );
    let (end_slow, _) = run_single_ccb(&mut madam, &mut dram, &mut vram, 0x02C0, &ccb_slow, 10_000);

    assert_eq!(
        end_fast,
        (CEL_CCB_SETUP_B_TICKS
            + CEL_PACKED_ROW_HDR_B_TICKS
            + CEL_PACKED_TRANSPARENT_PKT_B_TICKS
            + CEL_PACKED_EOL_B_TICKS)
            * 10
    );
    assert_eq!(
        end_slow - 10_000,
        (CEL_CCB_SETUP_B_TICKS
            + CEL_PACKED_ROW_HDR_B_TICKS
            + CEL_PACKED_PKT_HDR_B_TICKS
            + 8 * CEL_TRANSPARENT_B_TICKS
            + CEL_PACKED_EOL_B_TICKS)
            * 10
    );
    assert!(end_fast < end_slow - 10_000);
}

#[test]
fn cel_lrform_coded_16bpp_sub16bpp_and_stale_pre1_isolation() {
    let mut madam = Madam::power_on(MadamRevision::Green);
    let mut dram = new_dram();
    let mut vram = new_vram();
    setup_cel_fb(&mut madam);

    // PLUT entries 1..=8.
    let colors: [u16; 9] = [
        0x0000, 0x7C00, 0x03E0, 0x001F, 0x7FE0, 0x7C1F, 0x03FF, 0x4210, 0x7FFF,
    ];
    for i in 0..4usize {
        madam.write_word(
            0x0180 + u32::try_from(i * 4).unwrap(),
            (u32::from(colors[i * 2]) << 16) | u32::from(colors[i * 2 + 1]),
        );
    }
    madam.write_word(0x0190, u32::from(colors[8]) << 16);

    // 4 bpp coded LRFORM (1 row pair = 2 rows, 6 pixels wide -> spans 2 words per row pair).
    // Word 0: even=[1,2,3,4] (0x1234), odd=[5,6,7,8] (0x5678).
    // Word 1: even=[8,7,0,0] (0x8700), odd=[4,3,0,0] (0x4300).
    write_words(&mut dram, 0x1000, &[0x1234_5678, 0x8700_4300]);
    let ccb_4_lr = build_unit_ccb(
        ccb_flags::ACW,
        0x1000,
        0,
        0,
        0,
        3,                               // VCNT=0 (1 pair = 2 rows), coded 4bpp
        Some((1 << 12) | (1 << 11) | 5), // LRFORM=1, TLHPCNT=5 (6 px)
    );
    let _ = run_single_ccb(&mut madam, &mut dram, &mut vram, 0x0200, &ccb_4_lr, 0);
    for (col, idx) in [1usize, 2, 3, 4, 8, 7].into_iter().enumerate() {
        assert_eq!(read_fb_pixel(&vram, 0, 320, col, 0), colors[idx]);
    }
    for (col, idx) in [5usize, 6, 7, 8, 4, 3].into_iter().enumerate() {
        assert_eq!(read_fb_pixel(&vram, 0, 320, col, 1), colors[idx]);
    }

    // 6 bpp coded LRFORM (3 pixels per row: pixel 2 crosses word 0 -> word 1 lane boundary!).
    // Even lane 18 bits: [1 (000001), 2 (000010), 3 (000011)] -> 0000_0100_0010_0000 | 1100_0000...
    //   word0 high = 0x0420, word1 high = 0xC000.
    // Odd lane 18 bits:  [4 (000100), 5 (000101), 6 (000110)] -> 0001_0000_0101_0001 | 1000_0000...
    //   word0 low  = 0x1051, word1 low  = 0x8000.
    write_words(&mut dram, 0x1040, &[0x0420_1051, 0xC000_8000]);
    let ccb_6_lr = build_unit_ccb(
        ccb_flags::ACW,
        0x1040,
        0,
        0,
        2,
        4,                               // VCNT=0 (1 pair = 2 rows), coded 6bpp
        Some((1 << 12) | (1 << 11) | 2), // LRFORM=1, TLHPCNT=2 (3 px)
    );
    let _ = run_single_ccb(&mut madam, &mut dram, &mut vram, 0x0240, &ccb_6_lr, 10_000);
    assert_eq!(read_fb_pixel(&vram, 0, 320, 0, 2), colors[1]);
    assert_eq!(read_fb_pixel(&vram, 0, 320, 1, 2), colors[2]);
    assert_eq!(read_fb_pixel(&vram, 0, 320, 2, 2), colors[3]);
    assert_eq!(read_fb_pixel(&vram, 0, 320, 0, 3), colors[4]);
    assert_eq!(read_fb_pixel(&vram, 0, 320, 1, 3), colors[5]);
    assert_eq!(read_fb_pixel(&vram, 0, 320, 2, 3), colors[6]);

    // Follow immediately with a 1-row packed CCB (inheriting stale PRE1 with LRFORM=1!).
    // Must draw ONLY 1 row (row 4), NOT 2 rows (row 5 stays 0)!
    let mut rp = BitWriter::new();
    rp.push(0, 8);
    rp.push(1, 2);
    rp.push(0, 6);
    rp.push(1, 4);
    rp.push(0, 2);
    let words = rp.finish_words(2);
    write_words(&mut dram, 0x1080, &words);
    write_words(&mut dram, 0x1088, &words); // would draw row 5 if LRFORM leaked
    let ccb_p = build_unit_ccb(ccb_flags::ACW | ccb_flags::PACKED, 0x1080, 0, 0, 4, 3, None);
    let _ = run_single_ccb(&mut madam, &mut dram, &mut vram, 0x0280, &ccb_p, 20_000);
    assert_eq!(read_fb_pixel(&vram, 0, 320, 0, 4), colors[1]);
    assert_eq!(read_fb_pixel(&vram, 0, 320, 0, 5), 0x0000);
}

#[test]
fn cel_twd_acw_accw_winding_and_packed_super_clipping() {
    let mut madam = Madam::power_on(MadamRevision::Green);
    let mut dram = new_dram();
    let mut vram = new_vram();
    setup_cel_fb(&mut madam);

    // 2x2 unpacked 16bpp source: all 0x7C00 (row 0 col 0 opaque).
    write_words(
        &mut dram,
        0x1000,
        &[0x7C00_7C00, 0x0000_0000, 0x03E0_03E0, 0x0000_0000],
    );
    // Perspective bow-tie: row 0 has HDX=-1 (CCW), HDDX=+2 flips row 1 to HDX=+1 (CW).
    // Spec note 9 / FLAGS table: TWD terminates on wrong winding of first renderable region
    // (residual U-1032 subtlety: whether a later bow-tie flip after a drawn first region also
    // terminates or only the first renderable region is tested).
    let make_twd_ccb = |extra_flags: u32, src: u32, y_pos: u32| -> [u32; 14] {
        [
            ccb_flags::LAST
                | ccb_flags::SPABS
                | ccb_flags::LDSIZE
                | ccb_flags::LDPRS
                | ccb_flags::CCBPRE
                | ccb_flags::YOXY
                | extra_flags,
            0,
            src,
            0,
            10 << 16,
            y_pos << 16,
            0xFFF0_0000, // HDX = -1.0 (Q12.20)
            0,
            0,
            1 << 16, // VDY = +1.0 (Q16.16)
            2 << 20, // HDDX = +2.0 (flips row 1 to HDX = +1.0)
            0,
            (1 << 6) | (1 << 4) | 6, // VCNT=1 (2 rows), LINEAR, 16bpp
            (1 << 12) | 1,           // TLLSB=01, TLHPCNT=1 (2 px)
        ]
    };

    // Case A: ACW + TWD -> terminates immediately on row 0 col 0, row 1 NOT drawn.
    let ccb_twd_on = make_twd_ccb(ccb_flags::ACW | ccb_flags::TWD, 0x1000, 10);
    let (end_a, _) = run_single_ccb(&mut madam, &mut dram, &mut vram, 0x0200, &ccb_twd_on, 0);
    assert_eq!(end_a, CEL_CCB_SETUP_B_TICKS * 10);
    assert_eq!(read_fb_pixel(&vram, 0, 320, 10, 11), 0x0000);

    // Case B: ACW without TWD -> skips row 0 wrong-winding samples, draws row 1 (CW).
    let ccb_twd_off = make_twd_ccb(ccb_flags::ACW, 0x1000, 10);
    let (end_b, _) = run_single_ccb(
        &mut madam,
        &mut dram,
        &mut vram,
        0x0240,
        &ccb_twd_off,
        10_000,
    );
    assert_eq!(
        end_b - 10_000,
        (CEL_CCB_SETUP_B_TICKS + 2 * CEL_CLIPPED_B_TICKS + 2 * CEL_PIXEL_WRITE_B_TICKS) * 10
    );
    assert_eq!(read_fb_pixel(&vram, 0, 320, 10, 11), 0x03E0);
    assert_eq!(read_fb_pixel(&vram, 0, 320, 11, 11), 0x03E0);

    // Case C: leading transparent pixel on row 0 col 0, opaque wrong-winding on col 1 with TWD.
    write_words(
        &mut dram,
        0x1040,
        &[0x0000_7C00, 0x0000_0000, 0x03E0_03E0, 0x0000_0000],
    );
    let ccb_lead_t = make_twd_ccb(ccb_flags::ACW | ccb_flags::TWD, 0x1040, 20);
    let (end_c, _) = run_single_ccb(
        &mut madam,
        &mut dram,
        &mut vram,
        0x0280,
        &ccb_lead_t,
        20_000,
    );
    assert_eq!(
        end_c - 20_000,
        (CEL_CCB_SETUP_B_TICKS + CEL_TRANSPARENT_B_TICKS) * 10
    );
    assert_eq!(read_fb_pixel(&vram, 0, 320, 10, 21), 0x0000);

    // Case D: ACCW only -> draws row 0 (CCW, spanning x = 9 and x = 8) and skips row 1 (CW).
    let ccb_accw = make_twd_ccb(ccb_flags::ACCW, 0x1000, 30);
    let _ = run_single_ccb(&mut madam, &mut dram, &mut vram, 0x02C0, &ccb_accw, 30_000);
    assert_eq!(read_fb_pixel(&vram, 0, 320, 9, 30), 0x7C00);
    assert_eq!(read_fb_pixel(&vram, 0, 320, 8, 30), 0x7C00);
    assert_eq!(read_fb_pixel(&vram, 0, 320, 10, 31), 0x0000);
}

#[test]
fn cel_packed_alsc_super_clipping() {
    let mut madam = Madam::power_on(MadamRevision::Green);
    let mut dram = new_dram();
    let mut vram = new_vram();
    setup_cel_fb(&mut madam);

    // Packed ALSC (source line super-clipping) skips remainder of clipped row 0.
    madam.write_word(0x0134, (39 << 16) | 0x14); // clip [0..=20, 0..=39]
    let mut pr0 = BitWriter::new();
    pr0.push(0, 16);
    pr0.push(3, 2);
    pr0.push(15, 6); // 16 opaque pixels starting past CLIPX (x = 25)
    pr0.push(0xFF, 8);
    pr0.push(0, 2);
    write_words(&mut dram, 0x1080, &pr0.finish_words(2));
    let ccb_alsc = build_unit_ccb(
        ccb_flags::ACW | ccb_flags::PACKED | ccb_flags::ALSC,
        0x1080,
        0,
        25,
        35,
        (1 << 4) | 5,
        None,
    );
    let (end_alsc, _) = run_single_ccb(&mut madam, &mut dram, &mut vram, 0x0300, &ccb_alsc, 0);
    // Row 0 terminates on first sample via ALSC (1 B-tick) instead of 16 clipped samples!
    assert_eq!(
        end_alsc,
        (CEL_CCB_SETUP_B_TICKS
            + CEL_PACKED_ROW_HDR_B_TICKS
            + CEL_PACKED_PKT_HDR_B_TICKS
            + CEL_CLIPPED_B_TICKS)
            * 10
    );
}

#[test]
fn cel_depth_code_0_clears_a_screen_like_1_bpp() {
    // One stretched sample covers 320 x 240, as a retail title clears its
    // screens (spec note 6). The row is 17 samples wide and the rest clips.
    let clear = |depth: u32, linear: u32| {
        let mut madam = Madam::power_on(MadamRevision::Green);
        let mut dram = new_dram();
        let mut vram = new_vram();
        setup_cel_fb(&mut madam);
        let plut = seed_32_entry_plut(&mut madam, &mut dram, 0x0800);
        // The CCB must load the palette itself.
        for idx in 0..16 {
            madam.write_word(0x0180 + idx * 4, 0);
        }
        // Leftovers that the clear has to remove.
        write_words(&mut vram, 0, &alloc::vec![0x6667_6869; 320 * 120]);
        let mut ccb = build_unit_ccb(
            ccb_flags::ACW | ccb_flags::LDPLUT | ccb_flags::BGND,
            0x1000,
            0x0800,
            0,
            0,
            linear | depth,
            Some((1 << 12) | 0x10), // TLLSB = source blue bit 0
        );
        ccb[6] = 320 << 20;
        ccb[9] = 240 << 16;
        write_words(&mut dram, 0x0200, &ccb);
        madam.write_word(0x05A4, 0x0200);
        madam.write_word(0x0100, 1);
        let (end, ends) = drive_cel_to_stop(&mut madam, &mut dram, &mut vram, 10, 0, 100_000_000);
        assert_eq!(ends.len(), 1);
        let count = |wanted: &[u16]| {
            (0..240)
                .flat_map(|y| (0..320).map(move |x| (x, y)))
                .filter(|&(x, y)| wanted.contains(&read_fb_pixel(&vram, 0, 320, x, y)))
                .count()
        };
        (end, count(&[plut[0]]), count(&[0x6667, 0x6869]))
    };
    let one_bpp = clear(1, 0);
    assert_eq!((one_bpp.1, one_bpp.2), (320 * 240, 0), "1 bpp control");
    assert_eq!(clear(0, 0), one_bpp, "depth code 0");
    // LINEAR with depth code 0 and depth code 7 stay reserved (U-1030).
    assert_eq!(clear(0, 1 << 4).2, 320 * 240);
    assert_eq!(clear(7, 0).2, 320 * 240);
}

#[test]
fn cel_reserved_bpp_and_linear_low_bpp_finish_cleanly() {
    let mut madam = Madam::power_on(MadamRevision::Green);
    let mut dram = new_dram();
    let mut vram = new_vram();
    setup_cel_fb(&mut madam);

    // Reserved BPP 7 and reserved LINEAR=1 below 8 bpp (U-1030) finish cleanly.
    for (idx, pre0) in [
        7u32,
        1 << 4,
        (1 << 4) | 1,
        (1 << 4) | 2,
        (1 << 4) | 3,
        (1 << 4) | 4,
    ]
    .into_iter()
    .enumerate()
    {
        let ccb = build_unit_ccb(ccb_flags::ACW, 0x1000, 0, 0, 0, pre0, Some(1));
        let (_, ends) = run_single_ccb(
            &mut madam,
            &mut dram,
            &mut vram,
            0x0200,
            &ccb,
            u64::try_from(idx).unwrap() * 10_000,
        );
        assert_eq!(ends.len(), 1);
    }
}

#[test]
fn cel_malformed_packed_streams_no_panic_or_hang() {
    let mut madam = Madam::power_on(MadamRevision::Green);
    let mut dram = new_dram();
    let mut vram = new_vram();
    setup_cel_fb(&mut madam);

    // 1. Malformed packed row with missing EOL (all 1s -> repeat/literal hitting DMA bound).
    write_words(&mut dram, 0x1100, &[0x00FF_FFFF, 0xFFFF_FFFF]);
    let ccb_no_eol = build_unit_ccb(ccb_flags::ACW | ccb_flags::PACKED, 0x1100, 0, 0, 0, 3, None);
    let (_, ends_mal) = run_single_ccb(&mut madam, &mut dram, &mut vram, 0x0240, &ccb_no_eol, 0);
    assert_eq!(ends_mal.len(), 1);
    assert!(madam.validate().is_ok());

    // 2. Truncated 16-bit repeat payload right at the 64-bit DMA row boundary.
    let mut trunc = BitWriter::new();
    trunc.push(0, 16); // WOFFSET10 = 0 (64 bits)
    for _ in 0..5 {
        trunc.push(2, 2);
        trunc.push(0, 6);
    }
    trunc.push(3, 2);
    trunc.push(0, 6); // repeat header ends at bit 64 with 0 payload bits left!
    write_words(&mut dram, 0x1140, &trunc.finish_words(2));
    let ccb_trunc = build_unit_ccb(
        ccb_flags::ACW | ccb_flags::PACKED,
        0x1140,
        0,
        0,
        0,
        (1 << 4) | 6,
        None,
    );
    let (_, ends_trunc) =
        run_single_ccb(&mut madam, &mut dram, &mut vram, 0x0280, &ccb_trunc, 10_000);
    assert_eq!(ends_trunc.len(), 1);
    assert!(madam.validate().is_ok());

    // 3. Transparent flood (> 2048 pixels in one packed row) caps safely at MAX_CEL_EXTENT.
    let mut flood = BitWriter::new();
    flood.push(10, 8); // WOFFSET8 = 10 (48 bytes = 384 bits)
    for _ in 0..40 {
        flood.push(2, 2);
        flood.push(63, 6); // 40 * 64 = 2560 > 2048 transparent pixels!
    }
    flood.push(0, 2);
    write_words(&mut dram, 0x1180, &flood.finish_words(12));
    let ccb_flood = build_unit_ccb(ccb_flags::ACW | ccb_flags::PACKED, 0x1180, 0, 0, 0, 3, None);
    let (_, ends_flood) =
        run_single_ccb(&mut madam, &mut dram, &mut vram, 0x02C0, &ccb_flood, 20_000);
    assert_eq!(ends_flood.len(), 1);
    assert!(madam.validate().is_ok());

    // 4. Out-of-range packed row address latches PRIV_CEL_RANGE and ends cleanly.
    let ccb_oob = build_unit_ccb(
        ccb_flags::ACW | ccb_flags::PACKED,
        0x0030_0000,
        0,
        0,
        0,
        3,
        None,
    );
    let (_, ends_oob) = run_single_ccb(&mut madam, &mut dram, &mut vram, 0x0300, &ccb_oob, 30_000);
    assert_eq!(ends_oob.len(), 1);
    assert_eq!(madam.peek_word(0x0024) & PRIV_CEL_RANGE, PRIV_CEL_RANGE);
}

#[test]
fn cel_coded_6_and_16_bpp_plutpos_source_p_and_uncoded_8_pos_h() {
    let mut madam = Madam::power_on(MadamRevision::Green);
    let mut dram = new_dram();
    let mut vram = new_vram();
    setup_cel_fb(&mut madam);

    // Entry 1 = 0x0420 (PLUT P=0, R=1, G=1, B=0), Entry 2 = 0x8420 (PLUT P=1, R=1, G=1, B=0).
    madam.write_word(0x0180, 0x0000_0420);
    madam.write_word(0x0184, 0x8420_0000);
    madam.write_word(
        0x0110,
        (3 << cel_ctl0::BIT15_SHIFT) | (3 << cel_ctl0::BIT0_SHIFT),
    );

    // Coded 6 bpp: sample 0 = 0x21 (src P=1, idx=1 -> 0x8420), sample 1 = 0x02 (src P=0, idx=2 -> 0x0420).
    write_words(&mut dram, 0x1000, &[0x8420_0000, 0]);
    let six_bit_ccb = build_unit_ccb(
        ccb_flags::ACW | ccb_flags::PLUTPOS,
        0x1000,
        0,
        0,
        0,
        4, // coded 6 bpp
        Some(1),
    );
    let _ = run_single_ccb(&mut madam, &mut dram, &mut vram, 0x0200, &six_bit_ccb, 0);
    assert_eq!(read_fb_pixel(&vram, 0, 320, 0, 0), 0x8420);
    assert_eq!(read_fb_pixel(&vram, 0, 320, 1, 0), 0x0420);

    // Coded 16 bpp: sample 0 = 0x8001 (src P=1, idx=1 -> 0x8420), sample 1 = 0x0002 (src P=0, idx=2 -> 0x0420).
    write_words(&mut dram, 0x1020, &[0x8001_0002, 0]);
    let word_ccb = build_unit_ccb(
        ccb_flags::ACW | ccb_flags::PLUTPOS,
        0x1020,
        0,
        0,
        1,
        6, // coded 16 bpp
        Some(1),
    );
    let _ = run_single_ccb(&mut madam, &mut dram, &mut vram, 0x0240, &word_ccb, 10_000);
    assert_eq!(read_fb_pixel(&vram, 0, 320, 0, 1), 0x8420);
    assert_eq!(read_fb_pixel(&vram, 0, 320, 1, 1), 0x0420);

    // Uncoded 8 bpp REP8=1: 0x02 -> B5=0x15 (pos_h=1), 0x01 -> B5=0x0A (pos_h=0).
    write_words(&mut dram, 0x1040, &[0x0201_0000, 0]);
    let ccb8 = build_unit_ccb(
        ccb_flags::ACW | ccb_flags::PLUTPOS,
        0x1040,
        0,
        0,
        2,
        (1 << 4) | (1 << 3) | 5, // LINEAR, REP8, 8 bpp
        Some(1),
    );
    let _ = run_single_ccb(&mut madam, &mut dram, &mut vram, 0x0280, &ccb8, 20_000);
    assert_eq!(read_fb_pixel(&vram, 0, 320, 0, 2), 0x0015);
    assert_eq!(read_fb_pixel(&vram, 0, 320, 1, 2), 0x000A);
}

#[test]
fn cel_packed_skipx_across_transparent_run() {
    let mut madam = Madam::power_on(MadamRevision::Green);
    let mut dram = new_dram();
    let mut vram = new_vram();
    setup_cel_fb(&mut madam);

    madam.write_word(0x0180, 0x0000_7C00);
    assert!(vram.write(0, &0x4242_u16.to_be_bytes()));

    // Coded 4 bpp packed with SKIPX=2: transp(3) discards 2 and advances X to 1, lit(1) writes 0x7C00.
    let mut row = BitWriter::new();
    row.push(0, 8); // WOFFSET8 = 0
    row.push(2, 2);
    row.push(2, 6); // transp count = 3
    row.push(1, 2);
    row.push(0, 6); // lit count = 1
    row.push(1, 4); // PLUT entry 1 = 0x7C00
    row.push(0, 2); // EOL
    write_words(&mut dram, 0x1000, &row.finish_words(2));

    let ccb = build_unit_ccb(
        ccb_flags::ACW | ccb_flags::PACKED,
        0x1000,
        0,
        0,
        0,
        (2 << 24) | 3, // SKIPX=2, coded 4 bpp
        None,
    );
    let _ = run_single_ccb(&mut madam, &mut dram, &mut vram, 0x0200, &ccb, 0);
    assert_eq!(read_fb_pixel(&vram, 0, 320, 0, 0), 0x4242);
    assert_eq!(read_fb_pixel(&vram, 0, 320, 1, 0), 0x7C00);
}

fn write_fb_pixel(vram: &mut MemBlock, base_off: usize, width: usize, x: usize, y: usize, px: u16) {
    let off = base_off + 4 * (x + width * (y >> 1)) + 2 * (y & 1);
    assert!(vram.write(off, &px.to_be_bytes()));
}

const fn rgb555(r: u16, g: u16, b: u16) -> u16 {
    ((r & 0x1F) << 10) | ((g & 0x1F) << 5) | (b & 0x1F)
}

const fn pixc_half(
    primary_sel: u16,
    ms_sel: u16,
    mf_bits: u16,
    div_code: u16,
    second_sel: u16,
    av_bits: u16,
    halve: u16,
) -> u16 {
    ((primary_sel & 1) << 15)
        | ((ms_sel & 3) << 13)
        | ((mf_bits & 7) << 10)
        | ((div_code & 3) << 8)
        | ((second_sel & 3) << 6)
        | ((av_bits & 0x1F) << 1)
        | (halve & 1)
}

fn build_pixc_ccb(
    flags: u32,
    src_ptr: u32,
    x: u32,
    y: u32,
    ppmpc: u32,
    pre0: u32,
    pre1: u32,
) -> Vec<u32> {
    alloc::vec![
        flags
            | ccb_flags::LAST
            | ccb_flags::SPABS
            | ccb_flags::LDSIZE
            | ccb_flags::LDPPMP
            | ccb_flags::CCBPRE
            | ccb_flags::YOXY
            | ccb_flags::ACW,
        0,
        src_ptr,
        0,
        x << 16,
        y << 16,
        1 << 20,
        0,
        0,
        1 << 16,
        ppmpc,
        pre0,
        pre1,
    ]
}

#[test]
fn cel_pixc_mf_df_truncation_halving_clamp_and_wrap() {
    let mut madam = Madam::power_on(MadamRevision::Green);
    let mut dram = new_dram();
    let mut vram = new_vram();
    setup_cel_fb(&mut madam);

    // Source pixel: R=31, G=29, B=17.
    let src = rgb555(31, 29, 17);
    write_words(&mut dram, 0x1000, &[u32::from(src) << 16, 0]);
    let pre0 = (1 << 4) | 6; // 1x1 linear 16 bpp
    let pre1 = 1 << 12; // TLLSB=01

    // Sweep every MF (0..=7 => *1..=*8) and DF (0=/16, 1=/2, 2=/4, 3=/8) with clamp.
    let mut tick = 0u64;
    for mult_code in 0..8u16 {
        for div_code in 0..4u16 {
            let half = pixc_half(0, 0, mult_code, div_code, 0, 0, 0);
            let ppmpc = (u32::from(half) << 16) | u32::from(half);
            let col = u32::from(mult_code * 4 + div_code);
            let ccb = build_pixc_ccb(ccb_flags::NOBLK, 0x1000, col, 0, ppmpc, pre0, pre1);
            let _ = run_single_ccb(&mut madam, &mut dram, &mut vram, 0x0200, &ccb, tick);
            tick += 5_000;

            let shift = match div_code {
                0 => 4u32,
                1 => 1u32,
                2 => 2u32,
                _ => 3u32,
            };
            let factor = mult_code + 1;
            let exp_r = ((31 * factor) >> shift).min(31);
            let exp_g = ((29 * factor) >> shift).min(31);
            let exp_b = ((17 * factor) >> shift).min(31);
            assert_eq!(
                read_fb_pixel(&vram, 0, 320, usize::from(mult_code * 4 + div_code), 0),
                rgb555(exp_r, exp_g, exp_b),
                "mf={mult_code} df={div_code}"
            );
        }
    }

    // Overflow with 2D=1 halves BEFORE clamping: 31*8/2 = 124 -> >>1 = 62 -> clamp 31;
    // 17*8/2 = 68 -> >>1 = 34 -> clamp 31; 15*4/2 = 30 -> >>1 = 15; 15*8/2 = 60 -> >>1 = 30!
    let src_mid = rgb555(15, 31, 17);
    write_words(&mut dram, 0x1020, &[u32::from(src_mid) << 16, 0]);
    let half_div2 = pixc_half(0, 0, 7, 1, 0, 0, 1); // *8 /2 -> *4, then 2D=/2 -> *2
    let ccb_halve = build_pixc_ccb(0, 0x1020, 0, 1, u32::from(half_div2), pre0, pre1);
    let _ = run_single_ccb(&mut madam, &mut dram, &mut vram, 0x0200, &ccb_halve, tick);
    tick += 5_000;
    // R=15*4=60 >>1 = 30, G=31*4=124 >>1 = 62 -> clamp 31, B=17*4=68 >>1 = 34 -> clamp 31.
    assert_eq!(read_fb_pixel(&vram, 0, 320, 0, 1), rgb555(30, 31, 31));

    // Same *8/2 without 2D, with USEAV wrap=1 (av=0b00100): 15*4=60&31=28, 31*4=124&31=28, 17*4=68&31=4.
    let half_wrap = pixc_half(0, 0, 7, 1, 0, 0b00100, 0);
    let ccb_wrap = build_pixc_ccb(
        ccb_flags::USEAV,
        0x1020,
        1,
        1,
        u32::from(half_wrap),
        pre0,
        pre1,
    );
    let _ = run_single_ccb(&mut madam, &mut dram, &mut vram, 0x0200, &ccb_wrap, tick);
    assert_eq!(read_fb_pixel(&vram, 0, 320, 1, 1), rgb555(28, 28, 4));
}

#[test]
fn cel_pixc_2s_av_immediate_and_useav_subtract_clamp_wrap() {
    let mut madam = Madam::power_on(MadamRevision::Green);
    let mut dram = new_dram();
    let mut vram = new_vram();
    setup_cel_fb(&mut madam);
    let pre0 = (1 << 4) | 6;
    let pre1 = 1 << 12;

    // 1. 2S=01 with USEAV=0: unsigned AV immediate = 10 added to src=(25, 10, 0) -> (31, 20, 10).
    write_words(&mut dram, 0x1000, &[u32::from(rgb555(25, 10, 0)) << 16, 0]);
    let p_av = pixc_half(0, 0, 7, 3, 1, 10, 0);
    let ccb_av = build_pixc_ccb(0, 0x1000, 0, 0, u32::from(p_av), pre0, pre1);
    let _ = run_single_ccb(&mut madam, &mut dram, &mut vram, 0x0200, &ccb_av, 0);
    assert_eq!(read_fb_pixel(&vram, 0, 320, 0, 0), rgb555(31, 20, 10));

    // 2. 2S=01 with USEAV=1 yields 0 secondary (U-1031): src=(25, 10, 0) + 0 = (25, 10, 0).
    let p_av_useav = pixc_half(0, 0, 7, 3, 1, 0b01000, 0);
    let ccb_av_u = build_pixc_ccb(
        ccb_flags::USEAV,
        0x1000,
        1,
        0,
        u32::from(p_av_useav),
        pre0,
        pre1,
    );
    let _ = run_single_ccb(&mut madam, &mut dram, &mut vram, 0x0200, &ccb_av_u, 10_000);
    assert_eq!(read_fb_pixel(&vram, 0, 320, 1, 0), rgb555(25, 10, 0));

    // 3. USEAV subtract with clamp vs wrap: src=(25, 10, 8), fb=(10, 20, 8).
    write_words(&mut dram, 0x1020, &[u32::from(rgb555(25, 10, 8)) << 16, 0]);
    write_fb_pixel(&mut vram, 0, 320, 2, 0, rgb555(10, 20, 8));
    write_fb_pixel(&mut vram, 0, 320, 3, 0, rgb555(10, 20, 8));
    let p_sub_clamp = pixc_half(0, 0, 7, 3, 2, 0b00001, 0); // sub=1, wrap=0
    let ccb_sub_clamp = build_pixc_ccb(
        ccb_flags::USEAV,
        0x1020,
        2,
        0,
        u32::from(p_sub_clamp),
        pre0,
        pre1,
    );
    let _ = run_single_ccb(
        &mut madam,
        &mut dram,
        &mut vram,
        0x0200,
        &ccb_sub_clamp,
        20_000,
    );
    assert_eq!(read_fb_pixel(&vram, 0, 320, 2, 0), rgb555(15, 0, 0));

    let p_sub_wrap = pixc_half(0, 0, 7, 3, 2, 0b00101, 0); // sub=1, wrap=1
    let ccb_sub_wrap = build_pixc_ccb(
        ccb_flags::USEAV,
        0x1020,
        3,
        0,
        u32::from(p_sub_wrap),
        pre0,
        pre1,
    );
    let _ = run_single_ccb(
        &mut madam,
        &mut dram,
        &mut vram,
        0x0200,
        &ccb_sub_wrap,
        30_000,
    );
    // (25-10)&31=15, (10-20)&31=22, (8-8)&31=0.
    assert_eq!(read_fb_pixel(&vram, 0, 320, 3, 0), rgb555(15, 22, 0));
}

#[test]
fn cel_pixc_useav_sign_extend_sdv_and_2s_decoded() {
    let mut madam = Madam::power_on(MadamRevision::Green);
    let mut dram = new_dram();
    let mut vram = new_vram();
    setup_cel_fb(&mut madam);
    let pre0 = (1 << 4) | 6;
    let pre1 = 1 << 12;

    // 1. USEAV sign-extend + sdv=1 (/2): src=(20, 20, 20), fb=(28=-4, 10=+10, 16=-16)
    //    -> (20 + (-2), 20 + 5, 20 + (-8)) = (18, 25, 12).
    write_words(&mut dram, 0x1040, &[u32::from(rgb555(20, 20, 20)) << 16, 0]);
    write_fb_pixel(&mut vram, 0, 320, 4, 0, rgb555(28, 10, 16));
    let p_sext = pixc_half(0, 0, 7, 3, 2, (1 << 3) | 2, 0);
    let ccb_se = build_pixc_ccb(
        ccb_flags::USEAV,
        0x1040,
        4,
        0,
        u32::from(p_sext),
        pre0,
        pre1,
    );
    let _ = run_single_ccb(&mut madam, &mut dram, &mut vram, 0x0200, &ccb_se, 0);
    assert_eq!(read_fb_pixel(&vram, 0, 320, 4, 0), rgb555(18, 25, 12));

    // 2. USEAV sign-extend + sub=1 + wrap=1: src=(2, 2, 2), fb=(30=-2, 10=+10, 0=0) -> (4, 24, 2).
    write_words(&mut dram, 0x1060, &[u32::from(rgb555(2, 2, 2)) << 16, 0]);
    write_fb_pixel(&mut vram, 0, 320, 5, 0, rgb555(30, 10, 0));
    let p_ssw = pixc_half(0, 0, 7, 3, 2, 0b00111, 0);
    let ccb_ssw = build_pixc_ccb(ccb_flags::USEAV, 0x1060, 5, 0, u32::from(p_ssw), pre0, pre1);
    let _ = run_single_ccb(&mut madam, &mut dram, &mut vram, 0x0200, &ccb_ssw, 10_000);
    assert_eq!(read_fb_pixel(&vram, 0, 320, 5, 0), rgb555(4, 24, 2));

    // 3. USEAV sdv=3 (decoded low 2 bits: 0->/1, 1->/2, 2->/4, 3->/8).
    write_words(
        &mut dram,
        0x1080,
        &[
            (u32::from(rgb555(4, 5, 6)) << 16) | u32::from(rgb555(7, 0, 0)),
            0,
        ],
    );
    write_fb_pixel(&mut vram, 0, 320, 6, 0, rgb555(16, 16, 16));
    write_fb_pixel(&mut vram, 0, 320, 7, 0, rgb555(16, 16, 16));
    let p_sdv3 = pixc_half(0, 0, 7, 3, 2, 3 << 3, 0);
    let ccb_sdv3 = build_pixc_ccb(
        ccb_flags::USEAV,
        0x1080,
        6,
        0,
        u32::from(p_sdv3),
        pre0,
        pre1 | 1,
    );
    let _ = run_single_ccb(&mut madam, &mut dram, &mut vram, 0x0200, &ccb_sdv3, 20_000);
    assert_eq!(read_fb_pixel(&vram, 0, 320, 6, 0), rgb555(20, 13, 10));
    assert_eq!(read_fb_pixel(&vram, 0, 320, 7, 0), rgb555(9, 16, 16));

    // 4. 2S=11 (decoded CEL) with 1S=1 (framebuffer): fb*4/8 + src -> (20, 31, 10).
    write_words(&mut dram, 0x10A0, &[u32::from(rgb555(10, 25, 3)) << 16, 0]);
    write_fb_pixel(&mut vram, 0, 320, 8, 0, rgb555(20, 20, 15));
    let p_2s11 = pixc_half(1, 0, 3, 3, 3, 0, 0);
    let ccb_2s11 = build_pixc_ccb(0, 0x10A0, 8, 0, u32::from(p_2s11), pre0, pre1);
    let _ = run_single_ccb(&mut madam, &mut dram, &mut vram, 0x0200, &ccb_2s11, 30_000);
    assert_eq!(read_fb_pixel(&vram, 0, 320, 8, 0), rgb555(20, 31, 10));
}

#[test]
fn cel_pixc_ms_amv_coded_8_16_and_decoded_ms2_ms3() {
    let mut madam = Madam::power_on(MadamRevision::Green);
    let mut dram = new_dram();
    let mut vram = new_vram();
    setup_cel_fb(&mut madam);

    // PLUT[1] = rgb555(24, 24, 24).
    madam.write_word(0x0180, u32::from(rgb555(24, 24, 24)));

    // 1. Coded 8 bpp common AMV in [7:5]: code 3 (*4) with DF=3 (/8) -> (12, 12, 12);
    //    code 5 (*6) -> (18, 18, 18).
    let p_amv = pixc_half(0, 1, 0, 3, 0, 0, 0); // 1S=src, MS=AMV, DF=/8
    write_words(&mut dram, 0x1000, &[((0x61u32 << 24) | (0xA1u32 << 16)), 0]);
    let ccb_c8 = build_pixc_ccb(0, 0x1000, 0, 0, u32::from(p_amv), 5, 1);
    let _ = run_single_ccb(&mut madam, &mut dram, &mut vram, 0x0200, &ccb_c8, 0);
    assert_eq!(read_fb_pixel(&vram, 0, 320, 0, 0), rgb555(12, 12, 12));
    assert_eq!(read_fb_pixel(&vram, 0, 320, 1, 0), rgb555(18, 18, 18));

    // 2. Coded 16 bpp separate R/G/B AMVs [13:11]=7 (*8), [10:8]=3 (*4), [7:5]=1 (*2), idx=1.
    let raw_c16: u16 = (7 << 11) | (3 << 8) | (1 << 5) | 1;
    write_words(&mut dram, 0x1020, &[u32::from(raw_c16) << 16, 0]);
    let ccb_c16 = build_pixc_ccb(0, 0x1020, 2, 0, u32::from(p_amv), 6, 0);
    let _ = run_single_ccb(&mut madam, &mut dram, &mut vram, 0x0200, &ccb_c16, 10_000);
    assert_eq!(read_fb_pixel(&vram, 0, 320, 2, 0), rgb555(24, 12, 6));

    // 3. Format without AMV (uncoded 16 bpp) defaults AMV to factor 1: 24 * 1 / 2 = 12.
    let p_amv_div2 = pixc_half(0, 1, 0, 1, 0, 0, 0);
    write_words(&mut dram, 0x1040, &[u32::from(rgb555(24, 16, 8)) << 16, 0]);
    let ccb_noamv = build_pixc_ccb(
        0,
        0x1040,
        3,
        0,
        u32::from(p_amv_div2),
        (1 << 4) | 6,
        1 << 12,
    );
    let _ = run_single_ccb(&mut madam, &mut dram, &mut vram, 0x0200, &ccb_noamv, 20_000);
    assert_eq!(read_fb_pixel(&vram, 0, 320, 3, 0), rgb555(12, 8, 4));

    // 4. MS=2 (decoded upper 3 bits MF, low 2 bits DF) and MS=3 (decoded MF, PIXC DF=/8).
    //    src=(23, 13, 28), fb=(16, 10, 20) -> MS=2: (12, 20, 10), MS=3: (12, 5, 20).
    write_words(&mut dram, 0x1060, &[u32::from(rgb555(23, 13, 28)) << 16, 0]);
    write_fb_pixel(&mut vram, 0, 320, 4, 0, rgb555(16, 10, 20));
    write_fb_pixel(&mut vram, 0, 320, 5, 0, rgb555(16, 10, 20));
    let p_ms2 = pixc_half(1, 2, 0, 0, 0, 0, 0);
    let ccb_ms2 = build_pixc_ccb(0, 0x1060, 4, 0, u32::from(p_ms2), (1 << 4) | 6, 1 << 12);
    let _ = run_single_ccb(&mut madam, &mut dram, &mut vram, 0x0200, &ccb_ms2, 30_000);
    assert_eq!(read_fb_pixel(&vram, 0, 320, 4, 0), rgb555(12, 20, 10));

    let p_ms3 = pixc_half(1, 3, 0, 3, 0, 0, 0);
    let ccb_ms3 = build_pixc_ccb(0, 0x1060, 5, 0, u32::from(p_ms3), (1 << 4) | 6, 1 << 12);
    let _ = run_single_ccb(&mut madam, &mut dram, &mut vram, 0x0200, &ccb_ms3, 40_000);
    assert_eq!(read_fb_pixel(&vram, 0, 320, 5, 0), rgb555(12, 5, 20));
}

#[test]
fn cel_pixc_pxor_and_pover_half_selection() {
    let mut madam = Madam::power_on(MadamRevision::Green);
    let mut dram = new_dram();
    let mut vram = new_vram();
    setup_cel_fb(&mut madam);
    let pre0 = (1 << 4) | 6;
    let pre1 = 1 << 12;

    // 1. PXOR mode: src^fb -> (16, 31, 0), and equal src^fb -> black promoted to 0x0400.
    write_words(
        &mut dram,
        0x1000,
        &[
            (u32::from(rgb555(31, 0, 15)) << 16) | u32::from(rgb555(15, 31, 15)),
            0,
        ],
    );
    write_fb_pixel(&mut vram, 0, 320, 0, 0, rgb555(15, 31, 15));
    write_fb_pixel(&mut vram, 0, 320, 1, 0, rgb555(15, 31, 15));
    let p_xor = pixc_half(0, 0, 7, 3, 2, 0, 0);
    let ccb_xor = build_pixc_ccb(
        ccb_flags::PXOR,
        0x1000,
        0,
        0,
        u32::from(p_xor),
        pre0,
        pre1 | 1,
    );
    let _ = run_single_ccb(&mut madam, &mut dram, &mut vram, 0x0200, &ccb_xor, 0);
    assert_eq!(read_fb_pixel(&vram, 0, 320, 0, 0), rgb555(16, 31, 0));
    assert_eq!(read_fb_pixel(&vram, 0, 320, 1, 0), 0x0400);

    // 2. POVER modes: low half = opaque (0x1F00), high half = 50/50 translucent (0x1F81).
    let dual_ppmpc = (0x1F81u32 << 16) | 0x1F00u32;
    write_words(&mut dram, 0x1020, &[0x03E0_83E0, 0]);
    for col in 0..6usize {
        let fb = if (col & 1) != 0 { 0xFC00 } else { 0x7C00 };
        write_fb_pixel(&mut vram, 0, 320, col, 1, fb);
    }
    // POVER=00 (decoded P): col 0 opaque green, col 1 translucent (15,15,0).
    let ccb_p0 = build_pixc_ccb(0, 0x1020, 0, 1, dual_ppmpc, pre0, pre1 | 1);
    let _ = run_single_ccb(&mut madam, &mut dram, &mut vram, 0x0200, &ccb_p0, 10_000);
    assert_eq!(read_fb_pixel(&vram, 0, 320, 0, 1), 0x03E0);
    assert_eq!(read_fb_pixel(&vram, 0, 320, 1, 1), 0x3DE0);

    // POVER=10 (force p=0): both opaque green.
    let ccb_p2 = build_pixc_ccb(2 << 7, 0x1020, 2, 1, dual_ppmpc, pre0, pre1 | 1);
    let _ = run_single_ccb(&mut madam, &mut dram, &mut vram, 0x0200, &ccb_p2, 20_000);
    assert_eq!(read_fb_pixel(&vram, 0, 320, 2, 1), 0x03E0);
    assert_eq!(read_fb_pixel(&vram, 0, 320, 3, 1), 0x03E0);

    // POVER=11 (force p=1): both translucent.
    let ccb_p3 = build_pixc_ccb(3 << 7, 0x1020, 4, 1, dual_ppmpc, pre0, pre1 | 1);
    let _ = run_single_ccb(&mut madam, &mut dram, &mut vram, 0x0200, &ccb_p3, 30_000);
    assert_eq!(read_fb_pixel(&vram, 0, 320, 4, 1), 0x3DE0);
    assert_eq!(read_fb_pixel(&vram, 0, 320, 5, 1), 0x3DE0);

    // POVER=01 (reserved, U-1031): falls back to per-pixel decoded P without forcing an FB read.
    // Source [0x03E0 (P=0), 0x83E0 (P=1)]; col 6 FB bit15=1 (0xFC00) still draws opaque green,
    // col 7 FB bit15=0 (0x7C00) draws translucent (15,15,0) via RMW.
    write_fb_pixel(&mut vram, 0, 320, 6, 1, 0xFC00);
    write_fb_pixel(&mut vram, 0, 320, 7, 1, 0x7C00);
    let ccb_p1 = build_pixc_ccb(1 << 7, 0x1020, 6, 1, dual_ppmpc, pre0, pre1 | 1);
    let (end_p1, _) = run_single_ccb(&mut madam, &mut dram, &mut vram, 0x0200, &ccb_p1, 40_000);
    assert_eq!(
        end_p1 - 40_000,
        (CEL_CCB_SETUP_B_TICKS
            + CEL_PIXEL_WRITE_B_TICKS
            + CEL_PIXEL_READ_B_TICKS
            + CEL_PIXEL_WRITE_B_TICKS)
            * 10
    );
    assert_eq!(read_fb_pixel(&vram, 0, 320, 6, 1), 0x03E0);
    assert_eq!(read_fb_pixel(&vram, 0, 320, 7, 1), 0x3DE0);
}

#[test]
fn cel_pixc_fb_lsb_cfbsub_swaphv_and_dual_surfaces() {
    let mut madam = Madam::power_on(MadamRevision::Green);
    let mut dram = new_dram();
    let mut vram = new_vram();
    setup_cel_fb(&mut madam);
    let pre0 = (1 << 4) | 6;
    let pre1 = 1 << 12;

    // FB at read surface 0x0024_0000 (stride 384 = 0x24): V=1, R=0, G=1 (bit5=1), B=16 (bit4=1, bit0=0).
    write_fb_pixel(&mut vram, 0x0004_0000, 384, 0, 2, 0x8030);
    madam.write_word(0x0130, 0x0000_1424); // write width=320 (0x14), read width=384 (0x24)
    madam.write_word(0x0138, 0x0024_0000); // REGCTL2 read base
    madam.write_word(0x013C, 0x0020_0000); // REGCTL3 write base
    write_words(&mut dram, 0x1060, &[0x0400_0000, 0]);
    let p_fb_copy = pixc_half(1, 0, 7, 3, 0, 0, 0); // copy FB directly (1S=FB *8/8)

    for (sel, exp_b0) in [(0u32, 0u16), (1, 0), (2, 1), (3, 1)] {
        madam.write_word(
            0x0110,
            (2 << cel_ctl0::BIT0_SHIFT) | (sel << cel_ctl0::FB_LSB_SHIFT),
        );
        let ccb_lsb = build_pixc_ccb(0, 0x1060, 0, 2, u32::from(p_fb_copy), pre0, pre1);
        let _ = run_single_ccb(
            &mut madam,
            &mut dram,
            &mut vram,
            0x0200,
            &ccb_lsb,
            u64::from(sel) * 5_000,
        );
        assert_eq!(read_fb_pixel(&vram, 0, 320, 0, 2), 0x0030 | exp_b0);
    }

    // CFBDSUB routes FB bit15/bit0 (V=1, H=0) to output bit15/bit0 with BIT15=3, BIT0=3.
    madam.write_word(
        0x0110,
        (3 << cel_ctl0::BIT15_SHIFT)
            | (3 << cel_ctl0::BIT0_SHIFT)
            | cel_ctl0::CFBDSUB
            | (1 << cel_ctl0::FB_LSB_SHIFT),
    );
    let ccb_cfb = build_pixc_ccb(0, 0x1060, 0, 2, u32::from(p_fb_copy), pre0, pre1);
    let _ = run_single_ccb(&mut madam, &mut dram, &mut vram, 0x0200, &ccb_cfb, 30_000);
    assert_eq!(read_fb_pixel(&vram, 0, 320, 0, 2), 0x8030);

    // With SWAPHV enabled and NOSWAP clear, CFBDSUB (V=1, H=0) swaps to (V=0, H=1) -> 0x0031.
    madam.write_word(
        0x0110,
        (3 << cel_ctl0::BIT15_SHIFT)
            | (3 << cel_ctl0::BIT0_SHIFT)
            | cel_ctl0::SWAPHV
            | cel_ctl0::CFBDSUB
            | (1 << cel_ctl0::FB_LSB_SHIFT),
    );
    let _ = run_single_ccb(&mut madam, &mut dram, &mut vram, 0x0200, &ccb_cfb, 40_000);
    assert_eq!(read_fb_pixel(&vram, 0, 320, 0, 2), 0x0031);
}

#[test]
fn cel_pixc_translucency_shadows_scaled_quad_and_rmw_timing() {
    let mut madam = Madam::power_on(MadamRevision::Green);
    let mut dram = new_dram();
    let mut vram = new_vram();
    setup_cel_fb(&mut madam);

    // Seed a 2x2 patch at (0,0)..(1,1) with 4 distinct colors for a scaled 2x2 shadow quad.
    write_fb_pixel(&mut vram, 0, 320, 0, 0, 0x7FFF); // white -> 50% shadow 0x3DEF
    write_fb_pixel(&mut vram, 0, 320, 1, 0, 0x7C00); // red   -> 50% shadow 0x3C00
    write_fb_pixel(&mut vram, 0, 320, 0, 1, 0x03E0); // green -> 50% shadow 0x01E0
    write_fb_pixel(&mut vram, 0, 320, 1, 1, 0x001F); // blue  -> 50% shadow 0x000F

    // 1x1 black source with BGND=1 scaled 2x2 (HDX=2.0, VDY=2.0), shadow PIXC = 0x8F00.
    write_words(&mut dram, 0x1000, &[0x0000_0000, 0]);
    let ccb_shadow: [u32; 13] = [
        ccb_flags::LAST
            | ccb_flags::SPABS
            | ccb_flags::LDSIZE
            | ccb_flags::LDPPMP
            | ccb_flags::CCBPRE
            | ccb_flags::YOXY
            | ccb_flags::ACW
            | ccb_flags::BGND,
        0,
        0x1000,
        0,
        0,
        0,
        2 << 20, // HDX = 2.0
        0,
        0,
        2 << 16, // VDY = 2.0
        0x8F00_8F00,
        (1 << 4) | 6,
        1 << 12,
    ];
    write_words(&mut dram, 0x0200, &ccb_shadow);
    madam.write_word(0x05A4, 0x0200);
    madam.write_word(0x0100, 1);

    // Manually step and record every ReadFbPixel / WrotePixel outcome to verify ordering & timing.
    let bus_p = 10u64;
    let mut at = 0u64;
    let mut read_count = 0usize;
    let mut write_count = 0usize;
    while madam.cel_active() && at < 50_000 {
        match madam.commit_cel(at, bus_p, &mut dram, &mut vram, None) {
            CelCommitOutcome::ReadFbPixel(_) => {
                assert_eq!(read_count, write_count, "each FB read precedes its write");
                assert_eq!(madam.state().cel_rmw_state(), CelRmwState::WriteReady);
                read_count += 1;
            }
            CelCommitOutcome::WrotePixel(_) => {
                assert_eq!(read_count, write_count + 1);
                assert_eq!(madam.state().cel_rmw_state(), CelRmwState::None);
                write_count += 1;
            }
            CelCommitOutcome::FetchedCcb(_) | CelCommitOutcome::None => {}
        }
        let _ = madam.advance_cel_internal(at);
        if madam.cel_active() && madam.state().cel_effect().is_none() {
            let _ = madam.grant_cel(at, bus_p, &dram, &vram, false);
            if madam.state().cel_phase() == CelPhase::EndCcb {
                let _ = madam.advance_cel_internal(at);
            }
        }
        at = if let Some(eff) = madam.state().cel_effect() {
            eff
        } else if madam.cel_active() {
            madam.state().cel_ready_at().max(at + bus_p)
        } else {
            break;
        };
    }

    assert_eq!((read_count, write_count), (4, 4));
    assert_eq!(
        at,
        (CEL_CCB_SETUP_B_TICKS + 4 * (CEL_PIXEL_READ_B_TICKS + CEL_PIXEL_WRITE_B_TICKS)) * bus_p
    );
    assert_eq!(read_fb_pixel(&vram, 0, 320, 0, 0), 0x3DEF);
    assert_eq!(read_fb_pixel(&vram, 0, 320, 1, 0), 0x3C00);
    assert_eq!(read_fb_pixel(&vram, 0, 320, 0, 1), 0x01E0);
    assert_eq!(read_fb_pixel(&vram, 0, 320, 1, 1), 0x000F);
}

#[test]
fn cel_rmw_state_validation_rejects_malformed_states() {
    let madam = Madam::power_on(MadamRevision::Green);
    let mutations: [fn(&mut MadamState); 10] = [
        |s| s.cel_rmw_state = CelRmwState::ReadingFb,
        |s| s.cel_rmw_state = CelRmwState::WriteReady,
        |s| {
            s.cel_phase = CelPhase::ScanPixel;
            s.cel_rmw_state = CelRmwState::ReadingFb;
            s.cel_quad_x_end = 1;
            s.cel_quad_y_end = 1;
            // Missing cel_effect while ReadingFb.
        },
        |s| {
            s.cel_phase = CelPhase::ScanPixel;
            s.cel_rmw_state = CelRmwState::ReadingFb;
            s.cel_effect = Some(100);
            s.cel_pending_addr = 0x0020_0000;
            s.cel_pending_pixel = 1; // must be 0 while ReadingFb
            s.cel_quad_x_end = 1;
            s.cel_quad_y_end = 1;
        },
        |s| {
            s.cel_phase = CelPhase::ScanPixel;
            s.cel_rmw_state = CelRmwState::ReadingFb;
            s.cel_effect = Some(100);
            s.cel_pending_addr = 0x0020_0000;
            // Not inside an active quad (quad_x_end == 0).
        },
        |s| {
            s.cel_phase = CelPhase::ScanPixel;
            s.cel_rmw_state = CelRmwState::ReadingFb;
            s.cel_effect = Some(100);
            s.cel_pending_addr = 0x0100_0000; // out of RAM range
            s.cel_quad_x_end = 1;
            s.cel_quad_y_end = 1;
        },
        |s| {
            s.cel_phase = CelPhase::ScanPixel;
            s.cel_rmw_state = CelRmwState::WriteReady;
            s.cel_effect = Some(100); // must be None while WriteReady
            s.cel_pending_addr = 0x0020_0000;
            s.cel_quad_x_end = 1;
            s.cel_quad_y_end = 1;
        },
        |s| {
            s.cel_phase = CelPhase::ScanPixel;
            s.cel_rmw_state = CelRmwState::WriteReady;
            s.cel_pending_addr = 0x0020_0001; // unaligned
            s.cel_quad_x_end = 1;
            s.cel_quad_y_end = 1;
        },
        |s| {
            s.cel_phase = CelPhase::ScanPixel;
            s.cel_rmw_state = CelRmwState::WriteReady;
            s.cel_pending_addr = 0x0020_0000;
            // Not inside an active quad.
        },
        |s| {
            s.cel_phase = CelPhase::ScanPixel;
            s.cel_flags = ccb_flags::PACKED;
            s.cel_pkt_mode = CelPacketMode::NeedRowHeader;
            s.cel_rmw_state = CelRmwState::WriteReady;
            s.cel_pending_addr = 0x0020_0000;
            s.cel_quad_x_end = 1;
            s.cel_quad_y_end = 1;
        },
    ];
    for mutate in mutations {
        let mut bad = *madam.state();
        mutate(&mut bad);
        assert_eq!(
            Madam::from_state(bad).err(),
            Some(StateError::InvalidScalar)
        );
    }
}

struct PerspCcbParams {
    flags: u32,
    src_ptr: u32,
    pos_x: i32,
    pos_y: i32,
    hd_x: i32,
    hd_y: i32,
    vd_x: i32,
    vd_y: i32,
    dd_x: i32,
    dd_y: i32,
    ppmpc: u32,
    pre0: u32,
    pre1: u32,
}

fn build_persp_ccb(p: &PerspCcbParams) -> [u32; 15] {
    let i32_bits = |v: i32| u32::from_be_bytes(v.to_be_bytes());
    [
        p.flags
            | ccb_flags::LAST
            | ccb_flags::SPABS
            | ccb_flags::LDSIZE
            | ccb_flags::LDPRS
            | ccb_flags::LDPPMP
            | ccb_flags::CCBPRE
            | ccb_flags::YOXY,
        0,
        p.src_ptr,
        0,
        i32_bits(p.pos_x),
        i32_bits(p.pos_y),
        i32_bits(p.hd_x),
        i32_bits(p.hd_y),
        i32_bits(p.vd_x),
        i32_bits(p.vd_y),
        i32_bits(p.dd_x),
        i32_bits(p.dd_y),
        p.ppmpc,
        p.pre0,
        p.pre1,
    ]
}

#[test]
fn cel_corner_engine_modes_and_perspective_trapezoid_stepping() {
    assert_eq!(cel_corner_engine_mode(0, 0), CelCornerEngineMode::Single);
    assert_eq!(
        cel_corner_engine_mode(ccb_flags::ACE, 0),
        CelCornerEngineMode::DualUncoupled
    );
    assert_eq!(
        cel_corner_engine_mode(ccb_flags::ACE | ccb_flags::LCE, 0),
        CelCornerEngineMode::DualCoupled
    );
    assert_eq!(
        cel_corner_engine_mode(0, 1 << 11),
        CelCornerEngineMode::DualCoupled
    );
    assert_eq!(
        cel_corner_engine_mode(ccb_flags::PACKED, 1 << 11),
        CelCornerEngineMode::Single
    );

    let mut madam = Madam::power_on(MadamRevision::Green);
    let mut dram = new_dram();
    let mut vram = new_vram();
    setup_cel_fb(&mut madam);

    for row in 0..4usize {
        write_words(&mut dram, 0x1000 + row * 8, &[0x7C00_7C00, 0x7C00_7C00]);
    }
    let ccb = build_persp_ccb(&PerspCcbParams {
        flags: ccb_flags::ACW | ccb_flags::ACE | ccb_flags::LCE,
        src_ptr: 0x1000,
        pos_x: 0,
        pos_y: 0,
        hd_x: 2 << 20,
        hd_y: 0,
        vd_x: 0,
        vd_y: 1 << 16,
        dd_x: 1 << 19,
        dd_y: 0,
        ppmpc: 0x1F00_1F00,
        pre0: (3 << 6) | (1 << 4) | 6,
        pre1: (1 << 12) | 3,
    });
    let _ = run_single_ccb(&mut madam, &mut dram, &mut vram, 0x0200, &ccb, 0);
    assert_eq!(madam.corner_engine_mode(), CelCornerEngineMode::DualCoupled);

    for (row, width) in [(0usize, 8usize), (1, 10), (2, 12), (3, 14)] {
        for col in 0..width {
            assert_eq!(read_fb_pixel(&vram, 0, 320, col, row), 0x7C00);
        }
        assert_eq!(read_fb_pixel(&vram, 0, 320, width, row), 0x0000);
    }
}

#[test]
fn cel_subpixel_shared_edge_adjacent_cels_zero_gaps_zero_double_draws() {
    let mut madam = Madam::power_on(MadamRevision::Green);
    let mut dram = new_dram();
    let mut vram = new_vram();
    setup_cel_fb(&mut madam);

    // Source color R=10; additive PIXC (0x1F80) adds 10 per hit (0=gap, 10=exact, 20=double-draw).
    let src_px = rgb555(10, 0, 0);
    write_words(&mut dram, 0x1000, &[u32::from(src_px) << 16, 0]);
    let pre0_1x1 = (1 << 4) | 6;
    let pre1_1x1 = 1 << 12;

    // 1. Two adjacent CELs sharing subpixel diagonal edge (3.75, 0.25) -> (6.25, 4.25).
    let ccb_left = build_persp_ccb(&PerspCcbParams {
        flags: ccb_flags::ACW,
        src_ptr: 0x1000,
        pos_x: 0x0000_4000,
        pos_y: 0x0000_4000,
        hd_x: 0x0038_0000,
        hd_y: 0,
        vd_x: 0,
        vd_y: 4 << 16,
        dd_x: 0x0028_0000,
        dd_y: 0,
        ppmpc: 0x1F80_1F80,
        pre0: pre0_1x1,
        pre1: pre1_1x1,
    });
    let ccb_right = build_persp_ccb(&PerspCcbParams {
        flags: ccb_flags::ACW,
        src_ptr: 0x1000,
        pos_x: 0x0003_C000,
        pos_y: 0x0000_4000,
        hd_x: 0x0068_0000,
        hd_y: 0,
        vd_x: 0x0002_8000,
        vd_y: 4 << 16,
        dd_x: -(0x0028_0000),
        dd_y: 0,
        ppmpc: 0x1F80_1F80,
        pre0: pre0_1x1,
        pre1: pre1_1x1,
    });
    let _ = run_single_ccb(&mut madam, &mut dram, &mut vram, 0x0200, &ccb_left, 0);
    let _ = run_single_ccb(&mut madam, &mut dram, &mut vram, 0x0240, &ccb_right, 20_000);
    for row in 1..=4usize {
        for col in 1..=10usize {
            assert_eq!(read_fb_pixel(&vram, 0, 320, col, row), src_px);
        }
        assert_eq!(read_fb_pixel(&vram, 0, 320, 0, row), 0);
        assert_eq!(read_fb_pixel(&vram, 0, 320, 11, row), 0);
    }

    // 2. Two vertically adjacent CELs sharing subpixel horizontal edge y = 12.625.
    let ccb_top = build_persp_ccb(&PerspCcbParams {
        flags: ccb_flags::ACW,
        src_ptr: 0x1000,
        pos_x: 0x0000_4000,
        pos_y: 0x000A_4000,
        hd_x: 4 << 20,
        hd_y: 0,
        vd_x: 0,
        vd_y: 0x0002_6000,
        dd_x: 0,
        dd_y: 0,
        ppmpc: 0x1F80_1F80,
        pre0: pre0_1x1,
        pre1: pre1_1x1,
    });
    let ccb_bot = build_persp_ccb(&PerspCcbParams {
        flags: ccb_flags::ACW,
        src_ptr: 0x1000,
        pos_x: 0x0000_4000,
        pos_y: 0x000C_A000,
        hd_x: 4 << 20,
        hd_y: 0,
        vd_x: 0,
        vd_y: 0x0002_A000,
        dd_x: 0,
        dd_y: 0,
        ppmpc: 0x1F80_1F80,
        pre0: pre0_1x1,
        pre1: pre1_1x1,
    });
    let _ = run_single_ccb(&mut madam, &mut dram, &mut vram, 0x0280, &ccb_top, 40_000);
    let _ = run_single_ccb(&mut madam, &mut dram, &mut vram, 0x02C0, &ccb_bot, 60_000);
    for row in 11..=15usize {
        for col in 1..=4usize {
            assert_eq!(read_fb_pixel(&vram, 0, 320, col, row), src_px);
        }
    }
}

#[test]
fn cel_subpixel_3x3_perspective_internal_edges_zero_gaps_zero_overlaps() {
    let mut madam = Madam::power_on(MadamRevision::Green);
    let mut dram = new_dram();
    let mut vram = new_vram();
    setup_cel_fb(&mut madam);

    let src_px = rgb555(10, 0, 0);
    let pair = (u32::from(src_px) << 16) | u32::from(src_px);
    for row in 0..3usize {
        write_words(&mut dram, 0x1000 + row * 8, &[pair, pair]);
    }
    let ccb = build_persp_ccb(&PerspCcbParams {
        flags: ccb_flags::ACW | ccb_flags::ACE | ccb_flags::LCE,
        src_ptr: 0x1000,
        pos_x: 0x0001_4000,
        pos_y: 0x0000_8000,
        hd_x: 2 << 20,
        hd_y: 1 << 18,
        vd_x: 1 << 15,
        vd_y: 2 << 16,
        dd_x: 1 << 19,
        dd_y: 1 << 17,
        ppmpc: 0x1F80_1F80,
        pre0: (2 << 6) | (1 << 4) | 6,
        pre1: (1 << 12) | 2,
    });
    let _ = run_single_ccb(&mut madam, &mut dram, &mut vram, 0x0200, &ccb, 0);

    let mut drawn = 0usize;
    for row in 0..16usize {
        for col in 0..20usize {
            let px = read_fb_pixel(&vram, 0, 320, col, row);
            assert!(
                px == 0 || px == src_px,
                "double-draw at ({col}, {row}): 0x{px:04X}"
            );
            if px == src_px {
                drawn += 1;
            }
        }
    }
    assert_eq!(drawn, 49);
}

#[test]
fn cel_degenerate_quads_and_pinched_triangle() {
    let mut madam = Madam::power_on(MadamRevision::Green);
    let mut dram = new_dram();
    let mut vram = new_vram();
    setup_cel_fb(&mut madam);

    write_words(&mut dram, 0x1000, &[0x7C00_7C00, 0x03E0_03E0]);
    let pre0_1 = (1 << 4) | 6;
    let pre1_1 = 1 << 12;

    // 1. Zero-width, zero-height, and collinear quads skip cleanly without triggering TWD.
    for (idx, (hx, hy, vx, vy)) in [
        (0, 0, 0, 4 << 16),
        (4 << 20, 0, 0, 0),
        (2 << 20, 2 << 20, 2 << 16, 2 << 16),
    ]
    .into_iter()
    .enumerate()
    {
        let ccb = build_persp_ccb(&PerspCcbParams {
            flags: ccb_flags::ACW | ccb_flags::TWD,
            src_ptr: 0x1000,
            pos_x: 4 << 16,
            pos_y: 4 << 16,
            hd_x: hx,
            hd_y: hy,
            vd_x: vx,
            vd_y: vy,
            dd_x: 0,
            dd_y: 0,
            ppmpc: 0x1F00_1F00,
            pre0: pre0_1,
            pre1: pre1_1,
        });
        let tick = u64::try_from(idx).unwrap() * 5_000;
        let (end_at, _) = run_single_ccb(&mut madam, &mut dram, &mut vram, 0x0200, &ccb, tick);
        assert_eq!(
            end_at - tick,
            (CEL_CCB_SETUP_B_TICKS + CEL_CLIPPED_B_TICKS) * 10
        );
    }
    assert_eq!(read_fb_pixel(&vram, 0, 320, 4, 4), 0);

    // 2. Pinched-apex triangle: p00=p10=(4,0), p11=(8,4), p01=(0,4).
    let ccb_tri = build_persp_ccb(&PerspCcbParams {
        flags: ccb_flags::ACW,
        src_ptr: 0x1000,
        pos_x: 4 << 16,
        pos_y: 0,
        hd_x: 0,
        hd_y: 0,
        vd_x: -(4 << 16),
        vd_y: 4 << 16,
        dd_x: 8 << 20,
        dd_y: 0,
        ppmpc: 0x1F00_1F00,
        pre0: pre0_1,
        pre1: pre1_1,
    });
    let _ = run_single_ccb(&mut madam, &mut dram, &mut vram, 0x0200, &ccb_tri, 20_000);
    for (x, y) in [(3, 1), (4, 1), (2, 2), (5, 2), (1, 3), (6, 3)] {
        assert_eq!(read_fb_pixel(&vram, 0, 320, x, y), 0x7C00);
    }
}

#[test]
fn cel_vertical_bowtie_winding_and_twd() {
    let mut madam = Madam::power_on(MadamRevision::Green);
    let mut dram = new_dram();
    let mut vram = new_vram();
    setup_cel_fb(&mut madam);
    write_words(&mut dram, 0x1000, &[0x7C00_7C00, 0x03E0_03E0]);

    // Vertical bowtie (0,0)-(4,0)-(0,4)-(4,4): ACW, ACCW, ACW|ACCW, and ACCW|TWD.
    for (idx, (x_off, flags)) in [
        (20i32, ccb_flags::ACW),
        (30, ccb_flags::ACCW),
        (40, ccb_flags::ACW | ccb_flags::ACCW),
        (50, ccb_flags::ACCW | ccb_flags::TWD),
    ]
    .into_iter()
    .enumerate()
    {
        let ccb = build_persp_ccb(&PerspCcbParams {
            flags,
            src_ptr: 0x1000,
            pos_x: x_off << 16,
            pos_y: 0,
            hd_x: 4 << 20,
            hd_y: 0,
            vd_x: 4 << 16,
            vd_y: 4 << 16,
            dd_x: -(8 << 20),
            dd_y: 0,
            ppmpc: 0x1F00_1F00,
            pre0: (1 << 4) | 6,
            pre1: 1 << 12,
        });
        let tick = u64::try_from(idx).unwrap() * 5_000;
        let (end_at, _) = run_single_ccb(&mut madam, &mut dram, &mut vram, 0x0200, &ccb, tick);
        if (flags & ccb_flags::TWD) != 0 {
            assert_eq!(end_at - tick, CEL_CCB_SETUP_B_TICKS * 10);
        }
    }
    assert_eq!(read_fb_pixel(&vram, 0, 320, 21, 1), 0x7C00);
    assert_eq!(read_fb_pixel(&vram, 0, 320, 21, 3), 0);
    assert_eq!(read_fb_pixel(&vram, 0, 320, 31, 1), 0);
    assert_eq!(read_fb_pixel(&vram, 0, 320, 31, 3), 0x7C00);
    assert_eq!(read_fb_pixel(&vram, 0, 320, 41, 1), 0x7C00);
    assert_eq!(read_fb_pixel(&vram, 0, 320, 41, 2), 0);
    assert_eq!(read_fb_pixel(&vram, 0, 320, 41, 3), 0x7C00);
    assert_eq!(read_fb_pixel(&vram, 0, 320, 51, 3), 0);
}

#[test]
fn cel_horizontal_bowtie_twd_first_region_and_maria_point_fill() {
    let mut madam = Madam::power_on(MadamRevision::Green);
    let mut dram = new_dram();
    let mut vram = new_vram();
    setup_cel_fb(&mut madam);

    // 1. Horizontal bowtie (0,0)-(4,4)-(4,0)-(0,4) with ACW | ACCW draws both lobes.
    write_words(&mut dram, 0x1000, &[0x7C00_0000, 0]);
    let ccb_hbow = build_persp_ccb(&PerspCcbParams {
        flags: ccb_flags::ACW | ccb_flags::ACCW,
        src_ptr: 0x1000,
        pos_x: 0,
        pos_y: 0,
        hd_x: 4 << 20,
        hd_y: 4 << 20,
        vd_x: 0,
        vd_y: 4 << 16,
        dd_x: 0,
        dd_y: -(8 << 20),
        ppmpc: 0x1F00_1F00,
        pre0: (1 << 4) | 6,
        pre1: 1 << 12,
    });
    let _ = run_single_ccb(&mut madam, &mut dram, &mut vram, 0x0200, &ccb_hbow, 0);
    assert_eq!(read_fb_pixel(&vram, 0, 320, 0, 1), 0x7C00);
    assert_eq!(read_fb_pixel(&vram, 0, 320, 1, 1), 0);
    assert_eq!(read_fb_pixel(&vram, 0, 320, 3, 1), 0x7C00);
    for col in 0..4usize {
        assert_eq!(read_fb_pixel(&vram, 0, 320, col, 2), 0x7C00);
    }

    // 2. TWD applies only to the first renderable region: row 0 (CW) draws, row 1 (CCW) skips.
    write_words(&mut dram, 0x1040, &[0x7C00_0000, 0, 0x03E0_0000, 0]);
    let ccb_twd_after = build_persp_ccb(&PerspCcbParams {
        flags: ccb_flags::ACW | ccb_flags::TWD,
        src_ptr: 0x1040,
        pos_x: 10 << 16,
        pos_y: 10 << 16,
        hd_x: 1 << 20,
        hd_y: 0,
        vd_x: 0,
        vd_y: 1 << 16,
        dd_x: -(2 << 20),
        dd_y: 0,
        ppmpc: 0x1F00_1F00,
        pre0: (1 << 6) | (1 << 4) | 6,
        pre1: 1 << 12,
    });
    let (end_twd, _) = run_single_ccb(
        &mut madam,
        &mut dram,
        &mut vram,
        0x0200,
        &ccb_twd_after,
        10_000,
    );
    assert_eq!(read_fb_pixel(&vram, 0, 320, 10, 10), 0x7C00);
    assert_eq!(read_fb_pixel(&vram, 0, 320, 9, 11), 0);
    assert_eq!(
        end_twd - 10_000,
        (CEL_CCB_SETUP_B_TICKS + CEL_PIXEL_WRITE_B_TICKS + CEL_CLIPPED_B_TICKS) * 10
    );

    // 3. MARIA needs a winding enable, then uses inclusive point clipping.
    madam.write_word(0x0134, (15 << 16) | 15);
    for (idx, (x_pos, winding)) in [(14i32, 0), (15, ccb_flags::ACW), (16, ccb_flags::ACCW)]
        .into_iter()
        .enumerate()
    {
        let ccb_maria = build_persp_ccb(&PerspCcbParams {
            flags: ccb_flags::MARIA | winding,
            src_ptr: 0x1000,
            pos_x: x_pos << 16,
            pos_y: 15 << 16,
            hd_x: 0,
            hd_y: 0,
            vd_x: 0,
            vd_y: 0,
            dd_x: 0,
            dd_y: 0,
            ppmpc: 0x1F00_1F00,
            pre0: (1 << 4) | 6,
            pre1: 1 << 12,
        });
        let _ = run_single_ccb(
            &mut madam,
            &mut dram,
            &mut vram,
            0x0200,
            &ccb_maria,
            20_000 + u64::try_from(idx).unwrap() * 10_000,
        );
    }
    assert_eq!(read_fb_pixel(&vram, 0, 320, 14, 15), 0);
    assert_eq!(read_fb_pixel(&vram, 0, 320, 15, 15), 0x7C00);
    assert_eq!(read_fb_pixel(&vram, 0, 320, 16, 15), 0);
}

#[test]
fn cel_clipping_four_edges_and_acsc_row0_termination() {
    let mut madam = Madam::power_on(MadamRevision::Green);
    let mut dram = new_dram();
    let mut vram = new_vram();
    setup_cel_fb(&mut madam);

    // Inclusive clip window [0..=7, 0..=5].
    madam.write_word(0x0134, (5 << 16) | 7);
    write_words(&mut dram, 0x1000, &[0x7C00_7C00, 0x7C00_7C00]);

    let ccb_clip = build_persp_ccb(&PerspCcbParams {
        flags: ccb_flags::ACW,
        src_ptr: 0x1000,
        pos_x: -(2 << 16),
        pos_y: -(2 << 16),
        hd_x: 12 << 20,
        hd_y: 0,
        vd_x: 0,
        vd_y: 10 << 16,
        dd_x: 0,
        dd_y: 0,
        ppmpc: 0x1F00_1F00,
        pre0: (1 << 4) | 6,
        pre1: 1 << 12,
    });
    let _ = run_single_ccb(&mut madam, &mut dram, &mut vram, 0x0200, &ccb_clip, 0);
    for row in 0..=5usize {
        for col in 0..=7usize {
            assert_eq!(read_fb_pixel(&vram, 0, 320, col, row), 0x7C00);
        }
        assert_eq!(read_fb_pixel(&vram, 0, 320, 8, row), 0);
    }
    assert_eq!(read_fb_pixel(&vram, 0, 320, 0, 6), 0);

    // ACSC row-0 termination on all four edges (0 pixel ticks when ASCALL=1).
    for (idx, (px, py, hx, vy)) in [
        (-(1 << 16), 0, -(1 << 20), 1 << 16),
        (8 << 16, 0, 1 << 20, 1 << 16),
        (0, -(1 << 16), 1 << 20, -(1 << 16)),
        (0, 6 << 16, 1 << 20, 1 << 16),
    ]
    .into_iter()
    .enumerate()
    {
        let ccb = build_persp_ccb(&PerspCcbParams {
            flags: ccb_flags::ACW | ccb_flags::ACSC,
            src_ptr: 0x1000,
            pos_x: px,
            pos_y: py,
            hd_x: hx,
            hd_y: 0,
            vd_x: 0,
            vd_y: vy,
            dd_x: 0,
            dd_y: 0,
            ppmpc: 0x1F00_1F00,
            pre0: (3 << 6) | (1 << 4) | 6,
            pre1: (1 << 12) | 3,
        });
        let tick = 10_000 + u64::try_from(idx).unwrap() * 5_000;
        let (end_at, _) = run_single_ccb(&mut madam, &mut dram, &mut vram, 0x0200, &ccb, tick);
        assert_eq!(end_at - tick, CEL_CCB_SETUP_B_TICKS * 10);
    }
}

#[test]
fn cel_acsc_mid_cel_alsc_four_edges_ascall_gate_and_lrform_bypass() {
    let mut madam = Madam::power_on(MadamRevision::Green);
    let mut dram = new_dram();
    let mut vram = new_vram();
    setup_cel_fb(&mut madam);
    madam.write_word(0x0134, (5 << 16) | 7);

    for row in 0..4usize {
        write_words(&mut dram, 0x1040 + row * 8, &[0x03E0_03E0, 0x03E0_03E0]);
    }
    // 1. Mid-CEL ACSC termination at row 1 start vs ASCALL=0.
    let ccb_mid_acsc = build_persp_ccb(&PerspCcbParams {
        flags: ccb_flags::ACW | ccb_flags::ACSC,
        src_ptr: 0x1040,
        pos_x: 0,
        pos_y: 4 << 16,
        hd_x: 1 << 20,
        hd_y: 0,
        vd_x: 0,
        vd_y: 2 << 16,
        dd_x: 0,
        dd_y: 0,
        ppmpc: 0x1F00_1F00,
        pre0: (3 << 6) | (1 << 4) | 6,
        pre1: (1 << 12) | 3,
    });
    let (end_acsc, _) = run_single_ccb(&mut madam, &mut dram, &mut vram, 0x0200, &ccb_mid_acsc, 0);
    assert_eq!(
        end_acsc,
        (CEL_CCB_SETUP_B_TICKS + 8 * CEL_PIXEL_WRITE_B_TICKS) * 10
    );

    madam.write_word(0x0110, 2 << cel_ctl0::BIT0_SHIFT); // ASCALL = 0
    let (end_no_ascall, _) = run_single_ccb(
        &mut madam,
        &mut dram,
        &mut vram,
        0x0200,
        &ccb_mid_acsc,
        20_000,
    );
    assert_eq!(
        end_no_ascall - 20_000,
        (CEL_CCB_SETUP_B_TICKS + 8 * CEL_PIXEL_WRITE_B_TICKS + 12 * CEL_CLIPPED_B_TICKS) * 10
    );

    // 2. ALSC skips remaining columns past CLIPX=7; LRFORM bypasses super-clipping.
    madam.write_word(0x0110, (2 << cel_ctl0::BIT0_SHIFT) | cel_ctl0::ASCALL);
    let ccb_alsc = build_persp_ccb(&PerspCcbParams {
        flags: ccb_flags::ACW | ccb_flags::ALSC,
        src_ptr: 0x1040,
        pos_x: 7 << 16,
        pos_y: 0,
        hd_x: 1 << 20,
        hd_y: 0,
        vd_x: 0,
        vd_y: 1 << 16,
        dd_x: 0,
        dd_y: 0,
        ppmpc: 0x1F00_1F00,
        pre0: (1 << 4) | 6,
        pre1: (1 << 12) | 3,
    });
    let (line_clip_end, _) =
        run_single_ccb(&mut madam, &mut dram, &mut vram, 0x0200, &ccb_alsc, 40_000);
    assert_eq!(
        line_clip_end - 40_000,
        (CEL_CCB_SETUP_B_TICKS + CEL_PIXEL_WRITE_B_TICKS + CEL_CLIPPED_B_TICKS) * 10
    );

    // LRFORM with ACSC|ALSC|ASCALL outside CLIPX scans all 8 samples instead of super-clipping.
    let ccb_lr_bypass = build_persp_ccb(&PerspCcbParams {
        flags: ccb_flags::ACW | ccb_flags::ACSC | ccb_flags::ALSC,
        src_ptr: 0x1040,
        pos_x: 9 << 16,
        pos_y: 0,
        hd_x: 1 << 20,
        hd_y: 0,
        vd_x: 0,
        vd_y: 1 << 16,
        dd_x: 0,
        dd_y: 0,
        ppmpc: 0x1F00_1F00,
        pre0: (1 << 4) | 6,
        pre1: (1 << 12) | (1 << 11) | 3,
    });
    let (end_lr, _) = run_single_ccb(
        &mut madam,
        &mut dram,
        &mut vram,
        0x0200,
        &ccb_lr_bypass,
        60_000,
    );
    assert_eq!(
        end_lr - 60_000,
        (CEL_CCB_SETUP_B_TICKS + 8 * CEL_CLIPPED_B_TICKS) * 10
    );
}

#[test]
fn matrix_mac_4x4_3x3_4x1_1x1x4_and_affine_translate() {
    let mut madam = Madam::power_on(MadamRevision::Green);
    let q16 = |n: i32| u32::from_be_bytes((n << 16).to_be_bytes());

    let mat: [u32; 16] = [
        q16(2),
        0,
        0,
        q16(10),
        0,
        q16(-3),
        0,
        q16(-4),
        0,
        0,
        0x0000_8000,
        q16(7),
        0,
        0,
        0,
        q16(1),
    ];
    for (idx, &w) in mat.iter().enumerate() {
        madam.write_word(0x0600 + u32::try_from(idx * 4).unwrap(), w);
    }
    for (idx, &w) in [q16(3), q16(2), q16(6), q16(1)].iter().enumerate() {
        madam.write_word(0x0640 + u32::try_from(idx * 4).unwrap(), w);
    }

    madam.write_word(0x07FC, matrix_op::MAC_4X4);
    assert_eq!(madam.peek_word(0x07F8), matrix_op::MAC_4X4 << 4);
    assert_eq!(madam.peek_word(0x0670), q16(16));
    assert_eq!(madam.peek_word(0x0674), q16(-10));
    assert_eq!(madam.peek_word(0x0678), q16(10));
    assert_eq!(madam.peek_word(0x067C), q16(1));
    madam.write_word(0x07FC, matrix_op::SWAP);

    madam.write_word(0x07FC, matrix_op::MAC_3X3);
    assert_eq!(madam.peek_word(0x07F8), matrix_op::MAC_3X3 << 4);
    assert_eq!(madam.peek_word(0x0670), q16(6));
    assert_eq!(madam.peek_word(0x0674), q16(-6));
    assert_eq!(madam.peek_word(0x0678), q16(3));
    assert_eq!(madam.peek_word(0x067C), q16(1));
    madam.write_word(0x07FC, matrix_op::SWAP);

    madam.write_word(0x07FC, matrix_op::MAC_4X1);
    assert_eq!(madam.peek_word(0x0670), q16(16));
    assert_eq!(madam.peek_word(0x0690), 16);
    assert_eq!(madam.peek_word(0x0694), 0);
    madam.write_word(0x07FC, matrix_op::SWAP);

    madam.write_word(0x0600, 0x0000_0003);
    madam.write_word(0x0640, 0x0000_0005);
    madam.write_word(0x07FC, matrix_op::MUL_1X1X4);
    assert_eq!(madam.peek_word(0x0670), 0);
    assert_eq!(madam.peek_word(0x0690), 15);
    assert_eq!(madam.peek_word(0x067C), q16(10));
}

#[test]
fn matrix_op3_perspective_nz_z_zero_and_bignum_clamps() {
    let mut madam = Madam::power_on(MadamRevision::Green);
    let q16 = |n: i32| u32::from_be_bytes((n << 16).to_be_bytes());

    madam.write_word(0x0600, q16(1));
    madam.write_word(0x0614, q16(1));
    madam.write_word(0x0628, q16(1));
    madam.write_word(0x0640, q16(10));
    madam.write_word(0x0644, q16(-4));
    madam.write_word(0x0648, q16(2));
    madam.write_word(0x0680, q16(160));
    madam.write_word(0x0684, 17);
    madam.write_word(0x068C, 0x1122);
    madam.write_word(0x066C, 0x3344);
    madam.write_word(0x07F0, matrix_ctrl::SIGNED_DIV);

    madam.write_word(0x07FC, matrix_op::MAC_3X3_NZ);
    assert_eq!(madam.peek_word(0x07F8), matrix_op::MAC_3X3_NZ << 4);
    assert_eq!(madam.peek_word(0x0698), q16(80));
    assert_eq!(madam.peek_word(0x0670), q16(800));
    assert_eq!(madam.peek_word(0x0674), q16(-320));
    assert_eq!(madam.peek_word(0x0678), q16(2));
    assert_eq!(madam.peek_word(0x0690), q16(160));
    assert_eq!(madam.peek_word(0x0694), 17);
    assert_eq!(madam.peek_word(0x069C), 0x1122);
    assert_eq!(madam.peek_word(0x067C), 0x3344);
    madam.write_word(0x07FC, matrix_op::SWAP);
    assert_eq!(madam.peek_word(0x0680), q16(160));
    assert_eq!(madam.peek_word(0x0684), 17);

    madam.write_word(0x0648, q16(-4));
    madam.trigger_matrix_at(matrix_op::MAC_3X3_NZ, 100, 10);
    // Swap commits the pending result into the bank that supplied the inputs.
    madam.trigger_matrix_at(matrix_op::SWAP, 110, 10);
    assert_eq!(madam.peek_word(0x0688), q16(-40));
    assert_eq!(madam.peek_word(0x0660), q16(-400));
    assert_eq!(madam.peek_word(0x0680), q16(160));
    assert_eq!(madam.peek_word(0x0684), 17);

    // Z == 0 with BIGNUM off: the quotient and projected axes are zero.
    madam.write_word(0x0648, 0);
    madam.write_word(0x07FC, matrix_op::MAC_3X3_NZ);
    assert_eq!(
        madam.peek_word(0x07F8),
        (matrix_op::MAC_3X3_NZ << 4) | matrix_status::DIV_ZERO
    );
    assert_eq!(madam.peek_word(0x0698), 0);
    assert_eq!(madam.peek_word(0x0670), 0);
    assert_eq!(madam.peek_word(0x0674), 0);
    assert_eq!(madam.peek_word(0x0678), 0);
    madam.write_word(0x07FC, matrix_op::SWAP);
    madam.write_word(0x0680, q16(-1));
    madam.write_word(0x07F0, matrix_ctrl::BIGNUM_EN);
    madam.write_word(0x07FC, matrix_op::MAC_3X3_NZ);
    assert_eq!(madam.peek_word(0x0698), MATRIX_BIGNUM_NEG);
    assert_eq!(madam.peek_word(0x0670), MATRIX_BIGNUM_NEG);
    assert_eq!(madam.peek_word(0x0674), MATRIX_BIGNUM_POS);
    assert_eq!(
        madam.peek_word(0x07F8),
        0x30 | matrix_status::DIV_ZERO | matrix_status::OVERFLOW
    );
    madam.write_word(0x07FC, matrix_op::SWAP);

    // Positive & negative BIGNUM clamps, plus 4 * i32::MIN * i32::MIN accumulator overflow.
    madam.write_word(0x0600, q16(30_000));
    madam.write_word(0x0614, q16(-30_000));
    madam.write_word(0x0640, q16(2));
    madam.write_word(0x0644, q16(2));
    madam.write_word(0x07F0, matrix_ctrl::BIGNUM_EN);
    madam.write_word(0x07FC, matrix_op::MAC_3X3);
    assert_eq!(
        madam.peek_word(0x07F8),
        (matrix_op::MAC_3X3 << 4) | matrix_status::OVERFLOW
    );
    assert_eq!(madam.peek_word(0x0670), MATRIX_BIGNUM_POS);
    assert_eq!(madam.peek_word(0x0674), MATRIX_BIGNUM_NEG);
    madam.write_word(0x07FC, matrix_op::SWAP);

    for idx in 0..4usize {
        madam.write_word(0x0600 + u32::try_from(idx * 4).unwrap(), 0x8000_0000);
        madam.write_word(0x0640 + u32::try_from(idx * 4).unwrap(), 0x8000_0000);
    }
    madam.write_word(0x07FC, matrix_op::MAC_4X4);
    assert_ne!(madam.peek_word(0x07F8) & matrix_status::OVERFLOW, 0);
    assert_eq!(madam.peek_word(0x0670), MATRIX_BIGNUM_POS);
    madam.write_word(0x07FC, matrix_op::SWAP);

    madam.write_word(0x07F4, matrix_ctrl::BIGNUM_EN);
    madam.write_word(0x0600, q16(32_767));
    madam.write_word(0x0640, q16(2));
    madam.write_word(0x07FC, matrix_op::MAC_3X3);
    assert_ne!(madam.peek_word(0x07F8) & matrix_status::OVERFLOW, 0);
    assert_eq!(madam.peek_word(0x0670), 0xFFFE_0000);
}

const MATRIX_BANK_SLOTS: [u32; 12] = [
    0x640, 0x644, 0x648, 0x64C, 0x660, 0x664, 0x668, 0x66C, 0x680, 0x684, 0x688, 0x68C,
];

#[test]
fn matrix_ccb_conversion_slots_and_settled_reciprocals() {
    // Width 4, height 2, numerator 1. The deltas include negative and fractional values.
    let input = [
        0x40000,
        0x20000,
        0x80000,
        0xFFFC_0000,
        0x10000,
        0x60000,
        0xC0000,
        0xFFFC_0000,
        0x10000,
        9,
        0x4000,
        0x8000,
    ];
    let output = [
        0x2000,
        0x20000,
        0x20000,
        0xFFFF_0000,
        0x8000,
        0x30000,
        0x18000,
        0xFFFF_8000,
        0x10000,
        9,
        0x4000,
        0x8000,
    ];
    let mut prediv_output = output;
    prediv_output[1] = 0;
    for (op, width, height, expected) in [
        (matrix_op::CCB_CONV, input[0], input[1], output),
        (matrix_op::CCB_CONV_PREDIV, 0, 0, prediv_output),
        (
            matrix_op::CCB_CONV,
            0,
            input[1],
            [
                0, input[1], 0, 0, output[4], output[5], 0, 0, input[8], input[9], 0, output[11],
            ],
        ),
        (
            matrix_op::CCB_CONV,
            input[0],
            0,
            [
                0, 0, output[2], output[3], 0, 0, 0, 0, input[8], input[9], output[10], 0,
            ],
        ),
    ] {
        let mut madam = Madam::power_on(MadamRevision::Green);
        let mut words = input;
        words[0] = width;
        words[1] = height;
        for (addr, word) in MATRIX_BANK_SLOTS.into_iter().zip(words) {
            madam.write_word(addr, word);
        }
        madam.trigger_matrix_at(op, 100, 10);
        let ready = madam.peek_matrix_state().ready_at;
        assert!(!madam.advance_matrix(ready - 1));
        assert_eq!(madam.peek_word(0x650), width);
        let mut wire = ByteSink(Vec::new());
        madam.state().put_file(&mut wire);
        let mut state = MadamState::power_on(MadamRevision::Green);
        state.get_file(&mut wire.0.as_slice()).unwrap();
        madam.load_state(state).unwrap();
        assert!(madam.advance_matrix(ready));
        assert_eq!(
            MATRIX_BANK_SLOTS.map(|addr| madam.peek_word(addr + 0x10)),
            expected
        );
        let div_zero = op == matrix_op::CCB_CONV && (width == 0 || height == 0);
        assert_eq!(
            madam.peek_word(0x07F8),
            (op << 4) | if div_zero { matrix_status::DIV_ZERO } else { 0 }
        );
    }
}

#[test]
fn matrix_short_divide_signed_unsigned_overflow_and_zero() {
    for (flags, numerator, divisor, expected, exception) in [
        (0x20, 0xFFF1_0000_0000_0000, 0x40000, 0xFFFC_4000, 0),
        (0x20, 0x0001_0000_0000_0000, 0xFFFC_0000, 0xFFFF_C000, 0),
        (0x00, 0x0006_0000_0000_0000, 0x8000, 0x000C_0000, 0),
        (
            0x20,
            0x7FFF_FFFF_FFFF_FFFF,
            1,
            0xFFFF_FFFF,
            matrix_status::OVERFLOW,
        ),
        (
            0x60,
            0x7FFF_FFFF_FFFF_FFFF,
            1,
            MATRIX_BIGNUM_POS,
            matrix_status::OVERFLOW,
        ),
        (
            0x20,
            0xFFFF_8000_0000_0000,
            1,
            0x8000_0000,
            matrix_status::OVERFLOW,
        ),
        (
            0x60,
            0xFFFF_8000_0000_0000,
            1,
            MATRIX_BIGNUM_NEG,
            matrix_status::OVERFLOW,
        ),
        // The widest quotients: 2^63 / 2^16 and (2^64 - 1) / 2^16.
        (
            0x20,
            0x8000_0000_0000_0000,
            0xFFFF_FFFF,
            0,
            matrix_status::OVERFLOW,
        ),
        (
            0x60,
            0x8000_0000_0000_0000,
            0xFFFF_FFFF,
            MATRIX_BIGNUM_POS,
            matrix_status::OVERFLOW,
        ),
        (0x00, u64::MAX, 1, u32::MAX, matrix_status::OVERFLOW),
        (0x00, u64::MAX, u32::MAX, 0x0001_0000, 0),
        (0x20, u64::MAX, 0x8000_0000, 0, 0),
        (0x00, 0x8000_0000_0001_0000, 1, 1, matrix_status::OVERFLOW),
        (
            0x40,
            0x8000_0000_0001_0000,
            1,
            u32::MAX,
            matrix_status::OVERFLOW,
        ),
        (
            0x60,
            u64::MAX,
            0,
            MATRIX_BIGNUM_NEG,
            matrix_status::DIV_ZERO,
        ),
        (0x60, 0, 0, MATRIX_BIGNUM_POS, matrix_status::DIV_ZERO),
        (0x40, u64::MAX, 0, u32::MAX, matrix_status::DIV_ZERO),
        (0x20, u64::MAX, 0, 0, matrix_status::DIV_ZERO),
        (0x00, u64::MAX, 0, 0, matrix_status::DIV_ZERO),
    ] {
        let mut madam = Madam::power_on(MadamRevision::Green);
        madam.write_word(0x07F0, flags);
        let bytes = numerator.to_be_bytes();
        let mut words = [
            divisor,
            1,
            2,
            3,
            4,
            5,
            6,
            7,
            u32::from_be_bytes(bytes[..4].try_into().unwrap()),
            u32::from_be_bytes(bytes[4..].try_into().unwrap()),
            10,
            11,
        ];
        for (addr, word) in MATRIX_BANK_SLOTS.into_iter().zip(words) {
            madam.write_word(addr, word);
        }
        madam.write_word(0x07FC, matrix_op::SHORT_DIV);
        words[10] = expected;
        assert_eq!(
            MATRIX_BANK_SLOTS.map(|addr| madam.peek_word(addr + 0x10)),
            words
        );
        assert_eq!(madam.peek_word(0x07F8), 0xC0 | exception);
    }
}

#[test]
fn matrix_banking_and_timed_early_busy() {
    let mut madam = Madam::power_on(MadamRevision::Green);
    for addr in MATRIX_BANK_SLOTS {
        madam.write_word(addr, addr);
        madam.write_word(addr + 0x10, !addr);
    }
    madam.write_word(0x07F0, matrix_ctrl::BANK);
    assert_ne!(madam.peek_word(0x07F4) & matrix_ctrl::BANK, 0);
    for addr in MATRIX_BANK_SLOTS {
        assert_eq!(madam.peek_word(addr), !addr);
        assert_eq!(madam.peek_word(addr + 0x10), addr);
    }
    madam.write_word(0x07F4, matrix_ctrl::BANK);
    for op in [0xD, 6, 7, 0xA, 0xB, 0xE, 0xF, 0] {
        let before =
            MATRIX_BANK_SLOTS.map(|addr| (madam.peek_word(addr), madam.peek_word(addr + 0x10)));
        let bank = madam.peek_word(0x07F0) & matrix_ctrl::BANK;
        madam.trigger_matrix_at(op | 0xF0, 10, 10);
        assert_eq!(
            madam.peek_word(0x07F0) & matrix_ctrl::BANK,
            bank ^ matrix_ctrl::BANK
        );
        assert_eq!(madam.next_matrix_edge(), None);
        assert_eq!(madam.peek_word(0x07F8), op << 4);
        assert_eq!(
            MATRIX_BANK_SLOTS.map(|addr| (madam.peek_word(addr + 0x10), madam.peek_word(addr))),
            before
        );
    }
    madam.write_word(0x0600, 0x10000);
    madam.write_word(0x0640, 0x30000);
    madam.write_word(0x07F0, matrix_ctrl::EARLY_BUSY);
    madam.trigger_matrix_at(matrix_op::MAC_3X3, 100, 10);
    assert_eq!(madam.next_matrix_edge(), Some(180));
    assert_eq!(madam.peek_word(0x07F8) & 3, 3);
    assert_eq!(madam.peek_word(0x0670), 0x660);
    assert!(!madam.advance_matrix(180));
    assert_eq!(madam.peek_matrix_state().phase, MatrixPhase::Finishing);
    assert_eq!(madam.peek_word(0x07F8) & 3, matrix_status::ACTUAL_BUSY);
    madam.write_word(0x07F4, matrix_ctrl::EARLY_BUSY | matrix_ctrl::BANK);
    assert_eq!(madam.peek_word(0x07F8) & 3, 3);
    assert!(madam.validate().is_ok());
    assert!(madam.advance_matrix(200));
    assert_eq!(madam.peek_word(0x0660), 0x30000);
}

#[test]
fn mada_v9_state_validation_rejects_malformed_states() {
    let base = Madam::power_on(MadamRevision::Green);
    let bad_v9: [fn(&mut MadamState); 10] = [
        |s| s.cel_rendered_any = true,
        |s| {
            s.cel_phase = CelPhase::SetupWait;
            s.cel_rendered_any = true;
        },
        |s| s.matrix_pending_bank = 2,
        |s| s.matrix_pending_status = 0x01,
        |s| s.matrix_pending_out_mask = 0x10,
        |s| s.matrix_pending_out[0] = 1,
        |s| s.matrix_ready_at = 100,
        |s| {
            s.matrix_phase = MatrixPhase::Running;
            s.matrix_early_at = 200;
            s.matrix_ready_at = 100;
            s.matrix_status = 0x03;
        },
        |s| {
            s.matrix_phase = MatrixPhase::Running;
            s.matrix_early_at = 100;
            s.matrix_ready_at = 200;
            s.matrix_status = 0x02;
        },
        |s| {
            s.matrix_phase = MatrixPhase::Finishing;
            s.matrix_ctrl |= matrix_ctrl::EARLY_BUSY;
            s.matrix_early_at = 100;
            s.matrix_ready_at = 200;
            s.matrix_status = 0x03;
        },
    ];
    for mutate in bad_v9 {
        let mut bad = *base.state();
        mutate(&mut bad);
        assert_eq!(
            Madam::from_state(bad).err(),
            Some(StateError::InvalidScalar)
        );
    }
}

#[test]
fn fast_cel_reduces_setup_rmw_and_write_latency_with_identical_pixels() {
    let run_pair = |ppmpc: u32, bg_fill: u16| -> (u64, u64, Vec<u16>, Vec<u16>) {
        let mut out_times = [0u64; 2];
        let mut out_pixels = [Vec::new(), Vec::new()];
        for (idx, policy) in [CelTimingPolicy::Exact, CelTimingPolicy::Fast]
            .into_iter()
            .enumerate()
        {
            let mut madam = Madam::power_on_with_cel_timing(MadamRevision::Green, policy);
            assert_eq!(madam.cel_timing(), policy);
            let mut dram = new_dram();
            let mut vram = new_vram();
            setup_cel_fb(&mut madam);
            for col in 0..4u16 {
                let off = usize::from(col) * 4;
                assert!(vram.write(off, &bg_fill.to_be_bytes()));
            }
            // 4x1 unpacked uncoded 16bpp source row.
            write_words(&mut dram, 0x1000, &[0x7C00_03E0, 0x001F_7FE0]);
            let ccb = [
                ccb_flags::LAST
                    | ccb_flags::SPABS
                    | ccb_flags::LDSIZE
                    | ccb_flags::LDPPMP
                    | ccb_flags::CCBPRE
                    | ccb_flags::YOXY
                    | ccb_flags::ACW
                    | ccb_flags::BGND,
                0,
                0x1000,
                0,
                0,
                0,
                1 << 20,
                0,
                0,
                1 << 16,
                ppmpc,
                0x0000_0016, // PRE0: VCNT=0 (1 row), linear 16bpp
                0x0000_0003, // PRE1: WOFFSET10=0, TLHPCNT=3 (4 pixels)
            ];
            let (end_at, ends) = run_single_ccb(&mut madam, &mut dram, &mut vram, 0x0200, &ccb, 0);
            assert_eq!(ends.len(), 1);
            out_times[idx] = end_at;
            out_pixels[idx] = (0..4u16)
                .map(|col| read_fb_pixel(&vram, 0, 320, usize::from(col), 0))
                .collect();
        }
        (
            out_times[0],
            out_times[1],
            core::mem::take(&mut out_pixels[0]),
            core::mem::take(&mut out_pixels[1]),
        )
    };

    // Opaque 4-pixel draw (bus_period = 10): Exact = 440 + 40 = 480, Fast = 10 + 20 = 30.
    let (exact_opaque, fast_opaque, px_exact, px_fast) = run_pair(0x1F00_1F00, 0x0000);
    assert_eq!(exact_opaque, 480);
    assert_eq!(fast_opaque, 30);
    assert!(fast_opaque < exact_opaque);
    assert_eq!(px_exact, px_fast);

    // 50/50 PIXC RMW blended 4-pixel draw: Exact = 440 + 120 = 560, Fast = 10 + 60 = 70.
    let (exact_rmw, fast_rmw, blend_exact, blend_fast) = run_pair(0x1F81_1F81, 0x4210);
    assert_eq!(exact_rmw, 560);
    assert_eq!(fast_rmw, 70);
    assert!(fast_rmw < exact_rmw);
    assert_eq!(blend_exact, blend_fast);
}

#[test]
fn fast_cel_active_dma_ticks_match_granted_beats() {
    for (policy, fetch_exp, write_exp) in [
        (CelTimingPolicy::Exact, 20u64, 10u64),
        (CelTimingPolicy::Fast, 10u64, 5u64),
    ] {
        let mut madam = Madam::power_on_with_cel_timing(MadamRevision::Green, policy);
        let mut dram = new_dram();
        let mut vram = new_vram();
        setup_cel_fb(&mut madam);
        write_words(&mut dram, 0x1000, &[0x7C00_0000]);
        let ccb = [
            ccb_flags::LAST
                | ccb_flags::SPABS
                | ccb_flags::LDSIZE
                | ccb_flags::CCBPRE
                | ccb_flags::YOXY
                | ccb_flags::ACW
                | ccb_flags::BGND,
            0,
            0x1000,
            0,
            0,
            0,
            1 << 20,
            0,
            0,
            1 << 16,
            0x0000_0016,
            0x0000_0000,
        ];
        write_words(&mut dram, 0x0200, &ccb);
        madam.write_word(0x05A4, 0x0200);
        madam.write_word(0x0100, 1);
        assert!(madam.grant_cel(0, 10, &dram, &vram, false));
        assert_eq!(madam.state().cel_effect(), Some(fetch_exp));
        assert_eq!(madam.state().active_dma_ticks(10, policy), fetch_exp);

        let _ = madam.commit_cel(fetch_exp, 10, &mut dram, &mut vram, None);
        let ready = madam.state().cel_ready_at();
        assert!(madam.advance_cel_internal(ready).is_none());
        assert!(madam.grant_cel(ready, 10, &dram, &vram, false));
        assert_eq!(madam.state().cel_effect(), Some(ready + write_exp));
        assert_eq!(madam.state().active_dma_ticks(10, policy), write_exp);
    }
}

#[test]
fn post_madam_revision_and_status_preserve_live_bits() {
    let mut madam = Madam::power_on(MadamRevision::Green);
    let revision = madam.peek_word(0);
    madam.write_word(0, !revision);
    assert_eq!(madam.peek_word(0), revision);

    madam.state.status = 1;
    madam.write_word(0x0100, 0);
    assert_eq!(madam.peek_word(0x0028), cel_status::SPRON | 1);
    madam.write_word(0x0028, u32::MAX);
    assert_eq!(madam.peek_word(0x0028), cel_status::SPRON | 1);
    madam.write_word(0x0028, 0);
    assert_eq!(madam.peek_word(0x0028), cel_status::SPRON);
    madam.write_word(0x0028, u32::MAX);
    assert_eq!(madam.peek_word(0x0028), cel_status::SPRON);
}

#[test]
fn post_msysbits_mirrors_caps_and_fences_follow_declarations() {
    use crate::RamAddress::{Dram, Vram};
    const MIB: u32 = 1 << 20;
    let mut madam = Madam::power_on(MadamRevision::Green);
    assert_eq!(madam.peek_word(4), COLD_MSYSBITS);
    madam.write_word(4, 0xDEAD_FFC9);
    assert_eq!(madam.peek_word(4), 0xDEAD_FFC9);
    madam.soft_reset();
    assert_eq!(madam.peek_word(4), 0xDEAD_FFC9);
    let layout = madam.ram_layout();
    assert_eq!(layout.decode(3 * MIB + 4), Some(Dram(4)));
    assert_eq!(layout.decode(4 * MIB + 4), Some(Dram(MIB as usize + 4)));
    assert_eq!(layout.decode(5 * MIB), Some(Vram(0)));

    for (bits, dram_mib, granule_kib) in [
        (0x21, 1, 16),
        (0x29, 2, 32),
        (0x41, 4, 64),
        (0x49, 5, 128),
        (0x51, 8, 128),
        (0x62, 14, 256),
        (0x61, 15, 256),
        (0x60, 16, 256),
    ] {
        madam.write_word(4, bits);
        let layout = madam.ram_layout();
        assert_eq!(layout.vram_base(), dram_mib * MIB);
        assert!(layout.decode(16 * MIB).is_none());
        madam.write_word(8, mctl::FENCE_EN);
        madam.write_word(0x0218, 1 << 1);
        let boundary = granule_kib * 1024;
        assert!(!madam.fence_allows_user_write(boundary - 1));
        assert!(madam.fence_allows_user_write(boundary));
        assert!(madam.fence_allows_user_write(boundary + 1));
        if bits & 7 != 0 {
            madam.write_word(0x0238, 1 << 1);
            let boundary = dram_mib * MIB + (bits & 7) * (MIB / 64);
            assert!(!madam.fence_allows_user_write(boundary - 1));
            assert!(madam.fence_allows_user_write(boundary));
            assert!(madam.fence_allows_user_write(boundary + 1));
        }
    }

    madam.write_word(4, 0x49);
    madam.write_word(8, mctl::FENCE_EN | mctl::FENCE_LAYOUT);
    madam.write_word(0x0218, 1);
    assert!(!madam.fence_allows_user_write(MIB - 1));
    assert!(madam.fence_allows_user_write(MIB));
    assert!(madam.fence_allows_user_write(MIB + 1));
    assert!(!madam.fence_allows_user_write(MIB + 64 * 1024));
}

#[test]
fn post_sport_decodes_aliases_and_declared_sets() {
    let mut madam = Madam::power_on(MadamRevision::Green);
    let mut vram = new_vram();
    let mut sam = new_sam();
    let page = 0x166;
    let offset = page as usize * SAM_PAGE_BYTES;
    let addr = 0x032F_1000 | (page << 2);
    assert!(vram.write(offset, &0x1234_5678_u32.to_be_bytes()));
    assert_eq!(
        madam.sport_read(addr, false, &vram, &mut sam),
        SportOutcome::LoadedSam {
            vram_offset: offset
        }
    );
    for set in [0, 1 << 11] {
        for function in [1, 3, 4, 5, 6, 7] {
            let svf = addr | set | (function << 13);
            assert_eq!(
                madam.sport_read(svf, true, &vram, &mut sam),
                SportOutcome::Done
            );
            assert_eq!(
                madam.sport_write(svf, u32::MAX, true, &mut vram, &sam),
                SportOutcome::Done
            );
        }
        assert_eq!(madam.abort(), 0);
        assert_eq!(madam.peek_word(0x0024), 0);
    }

    for bits in [0x28, 0x29, 0x2A, 0x2F] {
        madam.write_word(4, bits);
        madam.write_word(0x0024, 0);
        let expected = if bits & 7 >= 2 {
            SportOutcome::Done
        } else {
            SportOutcome::PrivRange
        };
        let other_bank = addr | (1 << 11);
        assert_eq!(
            madam.sport_read(other_bank, false, &vram, &mut sam),
            expected
        );
        for function in [0, 2] {
            assert_eq!(
                madam.sport_write(
                    other_bank | (function << 13),
                    u32::MAX,
                    function == 2,
                    &mut vram,
                    &sam,
                ),
                expected
            );
        }
        assert_eq!(
            madam.peek_word(0x0024) & PRIV_SPORT_RANGE != 0,
            expected == SportOutcome::PrivRange
        );
        assert_eq!(madam.abort(), 0);
        assert_eq!(&vram.bytes()[offset..offset + 4], &[0x12, 0x34, 0x56, 0x78]);
    }
}

#[test]
fn post_vdl_fetch_and_capture_use_live_fitted_vram() {
    let mut madam = Madam::power_on(MadamRevision::Green);
    let mut vram = new_vram();
    let mut sam = new_sam();
    madam.write_word(8, mctl::CLUT_DMA | mctl::VIDEO_DMA);
    madam.write_word(4, 0x22);
    assert!(vram.write(0, &0x1234_5678_u32.to_be_bytes()));
    let mut buf = [0; MAX_VDL_ENTRY_WORDS];
    for head in [0x000F_FFF0, 0x001F_FFF4, 0x0020_0000] {
        madam.write_word(0x0580, head);
        assert!(
            madam
                .fetch_vdl_entry(true, vram.bytes(), &mut buf)
                .is_none()
        );
    }
    let head = 0x001F_FFF0;
    for (i, word) in [0x0001_8000_u32, 0x0010_0000, 0x000F_FFFE, 0]
        .into_iter()
        .enumerate()
    {
        assert!(vram.write(0x000F_FFF0 + i * 4, &word.to_be_bytes()));
    }
    madam.write_word(0x0580, head);
    assert_eq!(
        madam
            .fetch_vdl_entry(true, vram.bytes(), &mut buf)
            .unwrap()
            .addr,
        head
    );
    let _ = madam.capture_vdl_rows(1, &vram, &mut sam);
    assert_eq!(
        read_sam_row_pixel(sam.bytes(), SAM_VDL_CURR_OFFSET, 0),
        0x1234
    );
    assert_eq!(read_sam_row_pixel(sam.bytes(), SAM_VDL_PREV_OFFSET, 0), 0);
    madam.write_word(4, 0x20);
    assert!(
        madam
            .fetch_vdl_entry(true, vram.bytes(), &mut buf)
            .is_none()
    );
    let _ = madam.capture_vdl_rows(1, &vram, &mut sam);
    assert_eq!(read_sam_row_pixel(sam.bytes(), SAM_VDL_CURR_OFFSET, 0), 0);
}

#[test]
fn post_cel_pending_pixel_commits_through_live_msysbits() {
    let mut madam = Madam::power_on(MadamRevision::Green);
    let mut dram = new_dram();
    let mut vram = new_vram();
    let effect = 100;
    madam.state.cel_phase = CelPhase::ScanPixel;
    madam.state.cel_effect = Some(effect);
    madam.state.cel_pending_addr = 0x0090_0000;
    madam.state.cel_pending_pixel = 0x1234;
    madam.state.cel_quad_x_end = 2;
    madam.state.cel_quad_y_end = 1;
    // A clamped oversized set leaves the pending destination in a DRAM mirror.
    madam.write_word(4, 0x61);
    assert_eq!(
        madam.commit_cel(effect - 1, 10, &mut dram, &mut vram, None),
        CelCommitOutcome::None
    );
    assert_eq!(&dram.bytes()[..2], &[0, 0]);
    assert!(matches!(
        madam.commit_cel(effect, 10, &mut dram, &mut vram, None),
        CelCommitOutcome::WrotePixel(_)
    ));
    assert_eq!(&dram.bytes()[..2], &[0x12, 0x34]);
    assert_eq!(
        madam.commit_cel(effect + 1, 10, &mut dram, &mut vram, None),
        CelCommitOutcome::None
    );
    assert_eq!(&vram.bytes()[..2], &[0, 0]);
}

#[test]
fn cel_pause_request_latches_idle_and_external_pause_preserves_it() {
    let mut madam = Madam::power_on(MadamRevision::Green);
    madam.write_word(0x010C, 0);
    assert_eq!(madam.peek_word(0x28) & 0xF0, cel_status::SPRPRQ);
    madam.write_word(0x0104, 0);
    assert_eq!(madam.peek_word(0x28) & 0xF0, cel_status::SPRPRQ);

    let state = &mut madam.state;
    state.status |= cel_status::SPRON;
    state.cel_phase = CelPhase::EndCcb;
    state.cel_flags = ccb_flags::SKIP;
    state.cel_ccb_addr = 0x200;
    state.cel_next_ccb = 0x240;
    let ended = madam.advance_cel_internal_with_fiq(100, true).unwrap();
    let paused = cel_status::SPRON | cel_status::SPRPAU | cel_status::SPREND;
    assert_eq!(ended.status & 0xF0, paused | cel_status::SPRPRQ);
    madam.write_word(0x0100, 0);
    assert_eq!(madam.peek_word(0x28) & 0xF0, paused | cel_status::SPRPRQ);
    madam.write_word(0x0108, 0);
    assert_eq!(
        madam.peek_word(0x28) & 0xF0,
        cel_status::SPRON | cel_status::SPRPRQ
    );
    assert_eq!(madam.peek_word(0x05A0), 0x240);
}

#[test]
fn cel_shape_writeback_packs_fractions_steps_lrform_and_preserves_skipped_shape() {
    let mut madam = Madam::power_on(MadamRevision::Green);
    let mut dram = new_dram();
    let mut vram = new_vram();
    setup_cel_fb(&mut madam);
    write_words(&mut dram, 0x1000, &[0x7C00_7C00, 0, 0x7C00_7C00, 0]);
    let ccb = build_persp_ccb(&PerspCcbParams {
        flags: ccb_flags::ACW,
        src_ptr: 0x1000,
        pos_x: 0x10000,
        pos_y: 0x18000,
        hd_x: 0x0010_0000,
        hd_y: 0x100,
        vd_x: 0x8400,
        vd_y: 0x10000,
        dd_x: 0x48000,
        dd_y: -0x120,
        ppmpc: 0x1F00_1F00,
        pre0: (1 << 6) | (1 << 4) | 6,
        pre1: (1 << 11) | (1 << 12),
    });
    let _ = run_single_ccb(&mut madam, &mut dram, &mut vram, 0x200, &ccb, 0);
    let addresses = [0x140, 0x144, 0x148, 0x14C, 0x150, 0x154, 0x158, 0x15C];
    let expected = [
        0x0003_0005,
        0x1000_8000,
        0x0000_0001,
        0x8400_0000,
        0x0022_FFFF,
        0x0000_FC80,
        0x0004_FFFF,
        0x8000_FEE0,
    ];
    assert_eq!(addresses.map(|addr| madam.peek_word(addr)), expected);
    let skipped = [ccb_flags::LAST | ccb_flags::SKIP, 0, 0, 0, 0, 0];
    let _ = run_single_ccb(&mut madam, &mut dram, &mut vram, 0x240, &skipped, 20_000);
    assert_eq!(addresses.map(|addr| madam.peek_word(addr)), expected);
}

#[test]
fn cel_blue_only_rgb_and_black_promotion_use_the_correct_pipeline_stage() {
    let mut madam = Madam::power_on(MadamRevision::Green);
    let mut dram = new_dram();
    let mut vram = new_vram();
    setup_cel_fb(&mut madam);
    // Source blue bit 0 makes the input opaque even if TLLSB then clears it.
    madam.write_word(0x0180, 0x8000_0001);
    write_words(&mut dram, 0x1000, &[0x0100_0000, 0]);
    write_words(&mut dram, 0x1040, &[0x0001_8000, 0]);
    for (row, (linear, tllsb, b0pos, expected)) in [
        (false, 0, 2, 0x0400),
        (false, 1, 2, 0x0001),
        (false, 1, 1, 0x0401),
        (true, 0, 2, 0x0400),
        (true, 1, 2, 0x0001),
        (true, 1, 0, 0x0400),
    ]
    .into_iter()
    .enumerate()
    {
        let ccb = build_unit_ccb(
            ccb_flags::ACW,
            if linear { 0x1040 } else { 0x1000 },
            0,
            0,
            u32::try_from(row).unwrap(),
            if linear { 0x16 } else { 5 },
            Some((tllsb << 12) | 1),
        );
        madam.write_word(
            0x0110,
            (b0pos << cel_ctl0::BIT0_SHIFT) | ((tllsb ^ 1) << cel_ctl0::IPNLSB_SHIFT),
        );
        let _ = run_single_ccb(
            &mut madam,
            &mut dram,
            &mut vram,
            0x200,
            &ccb,
            20_000 * u64::try_from(row).unwrap(),
        );
        assert_eq!(read_fb_pixel(&vram, 0, 320, 0, row), expected, "row {row}");
        assert_eq!(
            read_fb_pixel(&vram, 0, 320, 1, row),
            0,
            "row {row}: P-only transparent"
        );
    }
}

#[test]
fn cel_twd_ignores_offscreen_first_region_and_terminates_on_first_visible_wrong_winding() {
    let mut madam = Madam::power_on(MadamRevision::Green);
    let mut dram = new_dram();
    let mut vram = new_vram();
    setup_cel_fb(&mut madam);
    write_words(&mut dram, 0x1000, &[0x7C00_0000, 0, 0x03E0_0000, 0]);
    // First row CCW and fully above the clip, then CW and visible.
    let mut params = PerspCcbParams {
        flags: ccb_flags::ACW | ccb_flags::TWD,
        src_ptr: 0x1000,
        pos_x: 8 << 16,
        pos_y: -(4 << 16),
        hd_x: -(1 << 20),
        hd_y: 0,
        vd_x: 0,
        vd_y: 4 << 16,
        dd_x: 2 << 20,
        dd_y: 0,
        ppmpc: 0x1F00_1F00,
        pre0: (1 << 6) | (1 << 4) | 6,
        pre1: 1 << 12,
    };
    let _ = run_single_ccb(
        &mut madam,
        &mut dram,
        &mut vram,
        0x200,
        &build_persp_ccb(&params),
        0,
    );
    assert_eq!(read_fb_pixel(&vram, 0, 320, 8, 0), 0x03E0);

    // Flip the winding. An offscreen CW region must leave TWD armed for
    // the first visible CCW region, terminating before normal clipped cost.
    params.pos_x = 16 << 16;
    params.hd_x = 1 << 20;
    params.dd_x = -(2 << 20);
    let (_, ends) = run_single_ccb(
        &mut madam,
        &mut dram,
        &mut vram,
        0x200,
        &build_persp_ccb(&params),
        20_000,
    );
    assert_eq!(ends.len(), 1);
    let (end, _) = run_single_ccb(
        &mut madam,
        &mut dram,
        &mut vram,
        0x200,
        &build_persp_ccb(&params),
        40_000,
    );
    assert_eq!(
        end - 40_000,
        (CEL_CCB_SETUP_B_TICKS + CEL_CLIPPED_B_TICKS) * 10
    );
}
