// SPDX-License-Identifier: MPL-2.0
//! Unit tests for MADAM CORE1 registers, aborts, fences, wait states and state codec.

extern crate alloc;

use alloc::vec::Vec;
use top_state::{MemBlock, MemClass, MemId, Pod, Put, StateError};

use crate::{
    CHUNK, COLD_MSYSBITS, COLD_PBUS_LEN, MAX_VDL_ENTRY_WORDS, Madam, MadamBusRegion, MadamRevision,
    MadamState, PRIV_SPORT_RANGE, SAM_KEY, SAM_MEM_LEN, SAM_PAGE_BYTES, SAM_VDL_CURR_OFFSET,
    SAM_VDL_PREV_OFFSET, SportFunction, SportOutcome, SportRequest, VERSION, WINDOW_SIZE, abort,
    mctl, read_sam_row_pixel,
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
    assert_eq!(VERSION, 4);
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
