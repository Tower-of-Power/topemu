// SPDX-License-Identifier: MPL-2.0
//! Focused unit tests for `BoardProfile` clocks, physical address decode,
//! `G1Timing` latching, ROM shutoff during G1 DMA, G2 timeout vs. attached
//! expansion, standard `top-maple` controller replies and atomic restore guards.

use top_holly::bus_dma::{
    G1Target, GDAPRO_KEY, ProtectionRange, SB_G1CRC, SB_G1GDRC, SB_G1RRC, SB_G1SYSM, SB_GDAPRO,
    SB_GDDIR, SB_GDEN, SB_GDLEN, SB_GDST, SB_GDSTAR,
};
use top_holly::maple::{MapleStepOutcome, RawHeader, SB_MDAPRO, SB_MDEN, SB_MDST, SB_MDSTAR};
use top_holly::sb::{SB_ISTERR, error};
use top_holly_board::{
    BoardClocks, BoardProfile, HollyBoard, HollyBoardState, SyntheticEndpoints, Target, decode,
};
use top_maple::Controller;
use top_maple::frame::{Address, Command};
use top_state::StateError;

#[test]
fn clock_grids_divide_ticks_per_second_exactly() {
    for (name, clocks, core_hz, bus_hz, module_hz) in [
        (
            "DC",
            BoardClocks::DREAMCAST,
            199_500_000,
            99_750_000,
            49_875_000,
        ),
        (
            "AW",
            BoardClocks::ATOMISWAVE,
            200_000_000,
            100_000_000,
            50_000_000,
        ),
        (
            "NAOMI",
            BoardClocks::NAOMI,
            200_000_000,
            100_000_000,
            50_000_000,
        ),
    ] {
        for (ticks, hz) in [
            (clocks.core_ticks, core_hz),
            (clocks.bus_ticks, bus_hz),
            (clocks.module_ticks, module_hz),
            (clocks.video_ticks, 27_000_000),
            (clocks.pixel_ticks(false), 13_500_000),
            (clocks.audio_master_ticks, 33_868_800),
            (clocks.native_sample_ticks, 44_100),
            (clocks.host_sample_ticks, 48_000),
            (clocks.maple_bit_ticks, 2_000_000),
        ] {
            assert_eq!(ticks * hz, clocks.ticks_per_second, "{name} {hz} Hz");
        }
        assert_eq!(
            clocks.clock_ratio().numerator.get(),
            clocks.ticks_per_second
        );
        assert_eq!(clocks.clock_ratio().denominator.get(), 1);
        assert_eq!(clocks.ticks_from_ns(1_000_000_000), clocks.ticks_per_second);
        assert_eq!(clocks.ns_from_ticks(clocks.ticks_per_second), 1_000_000_000);
    }
}

#[test]
fn decode_boundaries_across_all_three_profiles() {
    let dc = &BoardProfile::DREAMCAST;
    let aw = &BoardProfile::ATOMISWAVE;
    let naomi = &BoardProfile::NAOMI;

    // Boot & backup apertures.
    assert_eq!(decode(0x0001_FFFF, aw), Target::Boot(0x0001_FFFF));
    assert_eq!(decode(0x0002_0000, aw), Target::Unmapped(0x0002_0000));
    assert_eq!(decode(0x001F_FFFF, dc), Target::Boot(0x001F_FFFF));
    assert_eq!(decode(0x001F_FFFF, naomi), Target::Boot(0x001F_FFFF));

    assert_eq!(decode(0x0020_7FFF, naomi), Target::Backup(0x7FFF));
    assert_eq!(decode(0x0020_8000, naomi), Target::Unmapped(0x0020_8000));
    assert_eq!(decode(0x0021_FFFF, aw), Target::Backup(0x1_FFFF));
    assert_eq!(decode(0x0021_FFFF, dc), Target::Backup(0x1_FFFF));

    // Wave RAM boundaries: 2 MiB on DC/AW, 8 MiB on NAOMI.
    assert_eq!(decode(0x009F_FFFF, dc), Target::SoundRam(0x001F_FFFF));
    assert_eq!(decode(0x00A0_0000, dc), Target::Unmapped(0x00A0_0000));
    assert_eq!(decode(0x009F_FFFF, aw), Target::SoundRam(0x001F_FFFF));
    assert_eq!(decode(0x00A0_0000, aw), Target::Unmapped(0x00A0_0000));
    assert_eq!(decode(0x00A0_0000, naomi), Target::SoundRam(0x0020_0000));
    assert_eq!(decode(0x00FF_FFFF, naomi), Target::SoundRam(0x007F_FFFF));

    // VRAM boundaries: 8 MiB on DC/AW, 16 MiB on NAOMI.
    assert_eq!(decode(0x047F_FFFF, dc), Target::Texture64(0x007F_FFFF));
    assert_eq!(decode(0x0480_0000, dc), Target::Unmapped(0x0480_0000));
    assert_eq!(decode(0x0480_0000, naomi), Target::Texture64(0x0080_0000));
    assert_eq!(decode(0x04FF_FFFF, naomi), Target::Texture64(0x00FF_FFFF));
    assert_eq!(decode(0x0580_0000, naomi), Target::Texture32(0x0080_0000));
    assert_eq!(decode(0x05FF_FFFF, naomi), Target::Texture32(0x00FF_FFFF));

    // Main RAM mirrors: 16 MiB (4x) on DC/AW, 32 MiB (2x) on NAOMI.
    assert_eq!(decode(0x0D00_0000, aw), Target::MainRam(0));
    assert_eq!(decode(0x0D00_0000, naomi), Target::MainRam(0x0100_0000));
    assert_eq!(decode(0x0EFF_FFFF, naomi), Target::MainRam(0x00FF_FFFF));
    assert_eq!(decode(0x0FFF_FFFF, naomi), Target::MainRam(0x01FF_FFFF));
}

#[test]
fn g1_timing_rom_shutoff_and_side_effect_free_peek() {
    const G1: u32 = 0x005F_7400;
    let profile = BoardProfile::ATOMISWAVE.with_g1_system_mode(0x0000_00A5);
    let mut board = HollyBoard::power_on(profile);
    let mut ep = SyntheticEndpoints::new(0x2000, 0x2000);
    ep.load_boot_bytes(0, &[0xDE, 0xAD, 0xBE, 0xEF]);

    // G1Timing register latching and SB_G1SYSM readback.
    assert_eq!(board.read32(G1 + SB_G1SYSM, &mut ep), 0x0000_00A5);
    board.write32(G1 + SB_G1RRC, 0x1234, &mut ep);
    board.write32(G1 + SB_G1CRC, 0x5678, &mut ep);
    board.write32(G1 + SB_G1GDRC, 0x9ABC, &mut ep);
    assert_eq!(board.g1_timing().read_cycle(G1Target::Rom), 0x1234);
    assert_eq!(board.g1_timing().read_cycle(G1Target::Pio), 0x5678);
    assert_eq!(board.g1_timing().read_cycle(G1Target::Dma), 0x9ABC);

    // Start G1 DMA so Channel::Drive is busy; CPU boot read must return 0 and raise error,
    // while peek32 stays side-effect-free and still sees the boot ROM bytes.
    board.write32(
        G1 + SB_GDAPRO,
        ProtectionRange::encode(GDAPRO_KEY, 0x40, 0x4F),
        &mut ep,
    );
    board.write32(G1 + SB_GDSTAR, 0x0C00_1000, &mut ep);
    board.write32(G1 + SB_GDLEN, 32, &mut ep);
    board.write32(G1 + SB_GDDIR, 1, &mut ep);
    board.write32(G1 + SB_GDEN, 1, &mut ep);
    board.write32(G1 + SB_GDST, 1, &mut ep);

    assert_eq!(board.peek32(0x0000_0000, &ep), 0xEFBE_ADDE);
    assert_eq!(board.irq().read(SB_ISTERR), Some(0));

    assert_eq!(board.read32(0x0000_0000, &mut ep), 0);
    assert_ne!(
        board.irq().read(SB_ISTERR).unwrap_or(0) & (1 << error::G1_ROM_FLASH_ACCESS_DURING_DMA),
        0
    );
}

#[test]
fn g2_timeout_and_attached_g2_endpoint() {
    let mut board = HollyBoard::power_on(BoardProfile::ATOMISWAVE);
    let mut ep = SyntheticEndpoints::new(0x1000, 0x1000);

    // Unpopulated G2 modem/cabinet window returns all ones and raises timeout.
    assert_eq!(board.read32(0x0060_0280, &mut ep), u32::MAX);
    assert_ne!(
        board.irq().read(SB_ISTERR).unwrap_or(0) & (1 << error::G2_CPU_ACCESS_TIME_OUT),
        0
    );

    // Enable G2 backing and verify round-trip without new errors.
    board.write32(0x005F_6800 + SB_ISTERR, u32::MAX, &mut ep);
    ep.g2.enabled = true;
    board.write32(0x0060_0280, 0x1234_5678, &mut ep);
    assert_eq!(board.read32(0x0060_0280, &mut ep), 0x1234_5678);
    assert_eq!(board.peek32(0x0060_0280, &ep), 0x1234_5678);
    assert_eq!(board.irq().read(SB_ISTERR), Some(0));
}

#[test]
fn maple_standard_controller_exchange_via_synthetic_endpoints() {
    const TABLE: u32 = 0x0C00_4000;
    const REPLY: u32 = 0x0C00_4400;
    const MAPLE: u32 = 0x005F_6C00;

    let mut board = HollyBoard::power_on(BoardProfile::DREAMCAST);
    let mut ep = SyntheticEndpoints::new(0x1000, 0x1000);
    ep.maple.mount_controller(0, Controller::default());

    let req = RawHeader {
        command: Command::DeviceRequest as u8,
        recipient: Address::main(0).0,
        sender: Address::host(0).0,
        payload_words: 0,
    };
    board.write32(TABLE, 1 << 31, &mut ep); // last entry, port 0, 1 word
    board.write32(TABLE + 4, REPLY, &mut ep);
    board.write32(TABLE + 8, req.to_word(), &mut ep);

    board.write32(MAPLE + SB_MDAPRO, 0x6155_407F, &mut ep);
    board.write32(MAPLE + SB_MDSTAR, TABLE, &mut ep);
    board.write32(MAPLE + SB_MDEN, 1, &mut ep);
    board.write32(MAPLE + SB_MDST, 1, &mut ep);

    assert!(matches!(
        board.step_maple(&mut ep),
        MapleStepOutcome::Completed {
            port: 0,
            total_words: 29, // 1 header + 28 DeviceInfo words
        }
    ));
    let reply_hdr = RawHeader::from_word(board.peek32(REPLY, &ep));
    assert_eq!(reply_hdr.command, Command::DeviceStatus as u8);
    assert_eq!(reply_hdr.payload_words, 28);
}

#[test]
fn restore_rejects_corrupt_wire_and_mismatched_snapshot_atomically() {
    let profile = BoardProfile::ATOMISWAVE;
    let mut board = HollyBoard::power_on(profile);
    let mut ep = SyntheticEndpoints::new(0x1000, 0x1000);
    board.write32(0x0C00_0000, 0xCAFE_BABE, &mut ep);

    let snap = board.save_snapshot();
    let hash_before = board.state_hash();

    // Truncated wire bytes fail cleanly.
    let wire = snap.state.to_wire();
    assert_eq!(
        HollyBoardState::from_wire(profile, &wire[..wire.len() - 4]),
        Err(StateError::Truncated)
    );

    // Wrong memory length in snapshot leaves live RAM untouched.
    let mut bad_snap = snap.clone();
    bad_snap.main_ram = vec![0u8; 64].into_boxed_slice();
    assert_eq!(board.restore_snapshot(&bad_snap), Err(StateError::Layout));
    assert_eq!(board.peek32(0x0C00_0000, &ep), 0xCAFE_BABE);
    assert_eq!(board.state_hash(), hash_before);
}
