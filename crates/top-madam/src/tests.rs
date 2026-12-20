// SPDX-License-Identifier: MPL-2.0
//! Unit tests for MADAM CORE1 registers, aborts, fences, wait states and state codec.

extern crate alloc;

use alloc::vec::Vec;
use top_state::{MemBlock, MemClass, MemId, Pod, Put, StateError};

use crate::{
    CEL_BURST_MAX, CEL_CCB_FETCH_B_TICKS, CEL_CCB_SETUP_B_TICKS, CEL_PIXEL_WRITE_B_TICKS,
    CEL_TRANSPARENT_B_TICKS, CHUNK, COLD_MSYSBITS, COLD_PBUS_LEN, CelCommitOutcome, CelEndRecord,
    CelFetchWord, CelPhase, MAX_CEL_FETCH_WORDS, MAX_VDL_ENTRY_WORDS, Madam, MadamBusRegion,
    MadamRevision, MadamState, PRIV_SPORT_RANGE, SAM_KEY, SAM_MEM_LEN, SAM_PAGE_BYTES,
    SAM_VDL_CURR_OFFSET, SAM_VDL_PREV_OFFSET, SportFunction, SportOutcome, SportRequest, VERSION,
    WINDOW_SIZE, abort, ccb_flags, cel_ctl0, cel_status, decode_regctl0_width, mctl,
    read_sam_row_pixel,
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
    assert_eq!(VERSION, 5);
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
fn sport_aborts_on_serial_clocks_and_out_of_range_set() {
    let mut madam = Madam::power_on(MadamRevision::Green);
    let mut vram = new_vram();
    let mut sam = new_sam();

    // SPORT while serial clocks run aborts with ABORT::SPORT_SERIAL.
    assert_eq!(
        madam.sport_write(0x0320_0000 | (4 << 2), 0xFFFF_FFFF, true, &mut vram, &sam),
        SportOutcome::AbortedSerialClocks
    );
    assert_eq!(madam.abort(), abort::SPORT_SERIAL);
    madam.write_word(0x0020, 0);

    // Out-of-range VRAM set latches PRIV_SPORT_RANGE and ABORT::ADDR_RANGE.
    assert_eq!(
        madam.sport_read(0x0320_0000 | (1 << 11), false, &vram, &mut sam),
        SportOutcome::AbortedRange
    );
    assert_eq!(madam.peek_word(0x0024) & PRIV_SPORT_RANGE, PRIV_SPORT_RANGE);
    assert_eq!(madam.abort(), abort::ADDR_RANGE);
}

#[test]
fn vdl_dma_fetches_chains_steps_lrform_and_high_vertical() {
    let mut madam = Madam::power_on(MadamRevision::Green);
    let dram = alloc::vec![0u8; 2 * 1024 * 1024];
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
    let rec1 = madam
        .fetch_vdl_entry(true, &dram, vram.bytes(), &mut buf)
        .unwrap();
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
            .fetch_vdl_entry(false, &dram, vram.bytes(), &mut buf)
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
        .fetch_vdl_entry(false, &dram, vram.bytes(), &mut buf)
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
            .fetch_vdl_entry(false, &dram, vram.bytes(), &mut buf)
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
    madam.write_word(0x0130, 0x0000_1414);
    madam.write_word(0x0134, (239 << 16) | 319);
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
    assert!(ends[0].raise_spr_irq);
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
    madam.write_word(0x0130, 0x0000_1414);
    madam.write_word(0x0134, (239 << 16) | 319);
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
        1,                       // TLHPCNT=1 (2 pixels)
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
    madam.write_word(0x0134, (10 << 16) | 10); // inclusive clip [0..=10, 0..=10]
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

    // CCB #3 at 0x0280: LAST, YOXY=0 (inherits (9, 9)), MARIA point fill, 16bpp inline PRE0/PRE1.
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
    assert!(ends_pause[0].raise_spr_irq);
    assert!(madam.cel_paused());
    assert!(!madam.cel_busy());
    assert_eq!(madam.peek_word(0x0120), 0x1F00_1F00);
    assert_eq!(madam.plut()[0], 0x1111);
    assert_eq!(madam.plut()[1], 0x2222);
    assert_eq!(madam.peek_word(0x05A4), 0x0000_0240);

    // Resume via SPRCNTU -> runs CCB #2 and CCB #3 to completion.
    madam.write_word(0x0108, 1); // SPRCNTU
    assert!(madam.cel_busy());
    let (_, ends_done) = drive_cel_to_stop(&mut madam, &mut dram, &mut vram, 10, 50_000, 50_000);
    assert_eq!(ends_done.len(), 2);
    assert!(!ends_done[0].raise_spr_irq);
    assert!(ends_done[1].raise_spr_irq);
    // CCB #2 drew (9,9)=0x7C00, (10,9)=0x001F, (9,10)=0x03E0, (10,10)=0x7FE0;
    // then CCB #3 inherited (9,9) and overwrote (9,9) with 0x4444 via MARIA!
    assert_eq!(read_fb_pixel(&vram, 0, 320, 9, 9), 0x4444);
    assert_eq!(read_fb_pixel(&vram, 0, 320, 10, 9), 0x001F);
    assert_eq!(read_fb_pixel(&vram, 0, 320, 9, 10), 0x03E0);
    assert_eq!(read_fb_pixel(&vram, 0, 320, 10, 10), 0x7FE0);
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
    assert!(packed_ends[0].raise_spr_irq);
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
            s.cel_pending_addr = 0x0030_0000;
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
