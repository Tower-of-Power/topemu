// SPDX-License-Identifier: MPL-2.0
//! Focused unit tests for `BoardProfile` clocks, physical address decode,
//! `G1Timing` latching, ROM shutoff during G1 DMA, G2 timeout vs. attached
//! expansion, standard `top-maple` controller replies, free clocks and atomic
//! restore guards.

use top_holly::bus_dma::{
    G1Target, GDAPRO_KEY, ProtectionRange, SB_G1CRC, SB_G1GDRC, SB_G1RRC, SB_G1SYSM, SB_GDAPRO,
    SB_GDDIR, SB_GDEN, SB_GDLEN, SB_GDST, SB_GDSTAR,
};
use top_holly::maple::{MapleStepOutcome, RawHeader, SB_MDAPRO, SB_MDEN, SB_MDST, SB_MDSTAR};
use top_holly::sb::{SB_ISTERR, error};
use top_holly_board::{
    BoardClocks, BoardProfile, FreeClocks, HollyBoard, HollyBoardState, SyntheticEndpoints, Target,
    decode,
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

/// Where the program of [`run_free_clock_log`] writes.
const LOG: u32 = 0x0C00_2000;

/// Runs `parts` parts of a program that keeps a log in main RAM of
/// `SPG_STATUS`, `SB_ISTNRM` and a running timer, and changes the pixel clock
/// every time.
/// With `each_part` the free clocks come up to the present before every part.
/// Returns the board and the number of parts that reached a device.
fn run_free_clock_log(each_part: bool, parts: usize) -> (HollyBoard, usize) {
    const PROGRAM: u32 = 0xAC00_1000;
    const WORDS: [u16; 16] = [
        0x2480, // mov.b r8, @r4    start timer 0
        0x6012, // mov.l @r1, r0    SPG_STATUS
        0x2202, // mov.l r0, @r2
        0x7204, // add #4, r2
        0x6092, // mov.l @r9, r0    SB_ISTNRM
        0x2202, // mov.l r0, @r2
        0x7204, // add #4, r2
        0x6032, // mov.l @r3, r0    TCNT0
        0x2202, // mov.l r0, @r2
        0x7204, // add #4, r2
        0x2562, // mov.l r6, @r5    FB_R_CTRL
        0x267A, // xor r7, r6
        0x0009, // nop
        0x0009, // nop
        0xAFF1, // bra to the second word
        0x0009, // nop
    ];
    let profile = BoardProfile::ATOMISWAVE;
    let mut board = HollyBoard::power_on(profile);
    let mut ep = SyntheticEndpoints::new(0x1000, 0x1000);
    for (at, word) in (PROGRAM..).step_by(2).zip(WORDS) {
        board.write16(at & 0x1FFF_FFFF, word, &mut ep);
    }
    // An `HBlank` interrupt in the middle of every line.
    board.write32(0x005F_80C8, 0x0100_2000, &mut ep);
    let regs = &mut board.sh4_mut().cpu.regs;
    regs.pc = PROGRAM;
    regs.r[1] = 0xA05F_810C;
    regs.r[2] = LOG | 0xA000_0000;
    regs.r[3] = 0xFFD8_000C;
    regs.r[4] = 0xFFD8_0004;
    regs.r[5] = 0xA05F_8044;
    regs.r[6] = 0x0080_0000;
    regs.r[7] = 0x0080_0000;
    regs.r[8] = 1;
    regs.r[9] = 0xA05F_6900;

    let core = profile.clocks.core_ticks;
    let (mut raster, mut render, mut crystal, mut on_chip) = (0, 0, 0, [0; 3]);
    let (mut next, mut step) = (0, 0);
    let mut touched = 0;
    for left in (0..=parts).rev() {
        if each_part || left == 0 {
            board.settle_free(
                &mut ep,
                FreeClocks {
                    raster: &mut raster,
                    render: &mut render,
                    crystal: &mut crystal,
                    on_chip: &mut on_chip,
                },
            );
        }
        if left == 0 {
            break;
        }
        board.move_to(next);
        if !board.sh4().cpu.mid_step() {
            step = next;
        }
        let part = board.part_cpu_free(
            &mut ep,
            FreeClocks {
                raster: &mut raster,
                render: &mut render,
                crystal: &mut crystal,
                on_chip: &mut on_chip,
            },
        );
        touched += usize::from(part.touched);
        next = if part.event.is_some() {
            next.max(step + u64::from(board.sh4().cpu.clocks()) * core)
        } else {
            next + core
        };
    }
    (board, touched)
}

#[test]
fn free_clocks_settle_at_an_access_as_they_do_at_every_part() {
    const PARTS: usize = 40_000;
    let (lazy, touched) = run_free_clock_log(false, PARTS);
    let (each, same) = run_free_clock_log(true, PARTS);
    // Nobody runs the raster events here, so a poll that finds the raster behind
    // one of them is a device access.
    assert!(touched >= same, "{touched} {same}");
    assert!(touched > PARTS / 20 && touched < PARTS / 2, "{touched}");
    let differ = lazy
        .main_ram()
        .bytes()
        .iter()
        .zip(each.main_ram().bytes())
        .position(|(lazy, each)| lazy != each);
    assert_eq!(differ, None, "first address of main RAM that differs");
    assert_eq!(lazy.save_state(), each.save_state());

    // The log is worth comparing: the line, the interrupts and the timer moved
    // on.
    let log = &lazy.main_ram().bytes()[0x2000..0x6000];
    for column in 0..3 {
        let word = |row: usize| &log[12 * row + 4 * column..][..4];
        assert_ne!(word(0), word(1000), "column {column}");
    }
}

#[test]
fn a_poll_in_the_boot_rom_touches_nothing_before_the_next_event() {
    const LOOP: [u16; 3] = [
        0x6012, // mov.l @r1, r0
        0xAFFD, // bra to the first word
        0x0009, // nop
    ];
    for (register, moves_raster) in [(0xA05F_810C, true), (0xA05F_6900, false)] {
        let profile = BoardProfile::ATOMISWAVE;
        let mut board = HollyBoard::power_on(profile);
        let mut ep = SyntheticEndpoints::new(0x1000, 0x1000);
        let bytes: Vec<u8> = LOOP.iter().flat_map(|word| word.to_le_bytes()).collect();
        ep.load_boot_bytes(0, &bytes);
        board.sh4_mut().cpu.regs.pc = 0xA000_0000;
        board.sh4_mut().cpu.regs.r[1] = register;

        let (mut raster, mut render, mut crystal, mut on_chip) = (0, 0, 0, [0; 3]);
        let pixel = profile.clocks.pixel_ticks(false);
        let event = u64::from(board.spg().clocks_to_event(board.core())) * pixel;
        let mut touched_at = None;
        for now in (0..2 * event).step_by(usize::try_from(profile.clocks.core_ticks).unwrap()) {
            board.move_to(now);
            let part = board.part_cpu_free(
                &mut ep,
                FreeClocks {
                    raster: &mut raster,
                    render: &mut render,
                    crystal: &mut crystal,
                    on_chip: &mut on_chip,
                },
            );
            if part.touched {
                touched_at = Some(now);
                break;
            }
            // At most the raster moves, and the event keeps its tick.
            assert_eq!((render, crystal, on_chip), (0, 0, [0; 3]));
            let left = u64::from(board.spg().clocks_to_event(board.core()));
            assert_eq!(raster + left * pixel, event);
            assert!(moves_raster || raster == 0, "{register:08X}");
        }
        assert!(
            touched_at.is_some_and(|at| at >= event),
            "{register:08X} {touched_at:?}"
        );
    }
}
