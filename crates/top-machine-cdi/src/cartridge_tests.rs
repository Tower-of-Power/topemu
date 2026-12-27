// SPDX-License-Identifier: MPL-2.0
//! Digital Video Cartridge (G2, F2 and G4): memory, DMA, shared interrupts
//! and save states. The interrupt tests follow the single-source contract
//! in `top-cdi::dvc` quirks 4 and 6–8.

extern crate alloc;

use alloc::{sync::Arc, vec, vec::Vec};
use core::num::NonZeroU64;

use top_bus::{CycleKind, CycleReq, CycleStatus, Size, Timing, Transaction};
use top_cdi::board::In4Owner;
use top_cdi::dvc::{
    self, DECODER_DRAM_BASE, DECODER_DRAM_BYTES, DECODER_DRAM_UNLOCK_WRITES, PixelClock,
    REGISTERS_BASE, ROM_BASE, ROM_BYTES, SYSTEM_RAM_BASE, SYSTEM_RAM_BYTES,
};
use top_scc68070::interrupts::Pin;
use top_state::{StateError, Stateful};
use top_time::Time;

use super::*;
use crate::{
    board::Target,
    drive_tests::{FIRST, SECTOR, disc, set},
    machine_tests::{hash, launch, load_file, run_to, save_file},
    tests::{
        Asm, CDIC, CLOCK, CSR1, HZ50, LINE, Seen, busy, iack, read, read_byte, run, script,
        settled, write, write_byte,
    },
};

const PIXEL_CLOCK_REG: u32 = REGISTERS_BASE + 0x1000;
const AUDIO_REG: u32 = REGISTERS_BASE + 0x3000;
const AUDIO_VECTOR: u32 = AUDIO_REG + 0x0c;
const AUDIO_STATUS: u32 = AUDIO_REG + 0x1a;
const AUDIO_ENABLE: u32 = AUDIO_REG + 0x1c;
const VIDEO_TIMER: u32 = REGISTERS_BASE + 0x4064;
const TIMER_RELOAD: u32 = REGISTERS_BASE + 0x40ae;
const POLL_EDGE: u64 = 56 * 8 * dvc::DECODER_CLOCK;
const VIDEO_GCR: u32 = REGISTERS_BASE + 0x40da;
const VIDEO_ENABLE: u32 = REGISTERS_BASE + 0x4060;
const VIDEO_STATUS: u32 = REGISTERS_BASE + 0x4062;
const VIDEO_CONTROL: u32 = REGISTERS_BASE + 0x40dc;
const VSYNC: u16 = 0x0800;
const CDIC_AUDIO: u32 = CDIC + 0x3ff4;
const CDIC_VECTOR: u32 = CDIC + 0x3ffc;
const ROM_MIRROR: u32 = ROM_BASE + 0x0002_0000;
const DMA_CSR: u32 = 0x8000_4000;
const DMA_DCR: u32 = 0x8000_4004;
const DMA_OCR: u32 = 0x8000_4005;
const DMA_SCR: u32 = 0x8000_4006;
const DMA_CCR: u32 = 0x8000_4007;
const DMA_MTC: u32 = 0x8000_400a;
const DMA_MAR: u32 = 0x8000_400c;

/// A deterministic 128 KiB cartridge ROM with distinct words at the start and
/// end and an executable subroutine at offset 0:
///   `MOVE.W #$CAFE, ($00D0_0100).L`
///   `RTS`
fn sample_cartridge_rom() -> Arc<[u8]> {
    let mut rom = vec![0u8; ROM_BYTES];
    let sub: [u16; 5] = [0x33fc, 0xcafe, 0x00d0, 0x0100, 0x4e75];
    for (cell, word) in rom[..10].chunks_exact_mut(2).zip(sub) {
        cell.copy_from_slice(&word.to_be_bytes());
    }
    rom[0x0001_fffe..ROM_BYTES].copy_from_slice(&0x5a3c_u16.to_be_bytes());
    rom.into()
}

fn board_with_cartridge(cartridge_rom: Option<Arc<[u8]>>) -> Board {
    let mut board = Board::with_cartridge(
        HZ50,
        Some(Asm::default().spin().rom().into()),
        cartridge_rom,
    )
    .unwrap();
    // Complete the four boot-overlay reads so normal address decode applies.
    let _ = script(
        &mut board,
        0,
        LINE,
        &[read(0), read(2), read(4), read(6)],
        &mut Seen::default(),
    );
    board
}

#[test]
fn dvc_launch_validates_cartridge_rom_size() {
    let sys: Arc<[u8]> = busy().into();
    let short: Arc<[u8]> = vec![0u8; 65_536].into();
    assert_eq!(
        Board::with_cartridge(HZ50, Some(sys.clone()), Some(short.clone())).err(),
        Some(LaunchError::CartridgeRomSize(65_536))
    );
    assert_eq!(
        Machine::new(Launch {
            cartridge_rom: Some(short),
            ..launch(HZ50, &sys)
        })
        .err(),
        Some(LaunchError::CartridgeRomSize(65_536))
    );

    let board = Board::with_cartridge(HZ50, Some(sys), Some(sample_cartridge_rom()))
        .expect("valid 128 KiB");
    assert!(board.has_cartridge());
    assert_eq!(board.cartridge_rom().map(<[u8]>::len), Some(ROM_BYTES));
    assert_eq!(
        board.cartridge_ram().map(<[u8]>::len),
        Some(SYSTEM_RAM_BYTES)
    );
    assert_eq!(
        board.cartridge_decoder_dram().map(<[u8]>::len),
        Some(DECODER_DRAM_BYTES)
    );
    assert_eq!(board.cartridge_state(), dvc::State::RESET);
}

#[test]
fn dvc_absent_leaves_cartridge_space_undriven() {
    let mut board = settled(HZ50);
    assert!(!board.has_cartridge());
    assert_eq!(board.cartridge_state(), dvc::State::ABSENT);
    let from = LINE + 200 * CLOCK;
    let ops = [
        // Enable MCD212 bus-error timer.
        write(CSR1, 1),
        read(SYSTEM_RAM_BASE),
        read(PIXEL_CLOCK_REG),
        read(ROM_BASE),
        read(DECODER_DRAM_BASE),
    ];
    let done = script(&mut board, from, 7 * LINE, &ops, &mut Seen::default());
    assert_eq!(done.len(), ops.len());
    assert_eq!(done[0].status, CycleStatus::Ok);
    for cycle in &done[1..] {
        assert_eq!(cycle.status, CycleStatus::BusError);
    }
}

#[test]
fn dvc_system_ram_and_mirrored_rom_answer_in_four_clocks() {
    let cart = sample_cartridge_rom();
    let mut board = board_with_cartridge(Some(cart));
    let from = LINE + 200 * CLOCK;
    let ram_tail = SYSTEM_RAM_BASE + u32::try_from(SYSTEM_RAM_BYTES - 2).unwrap();
    let rom_end = ROM_BASE + 0x0001_fffe;
    let mirror_end = ROM_MIRROR + 0x0001_fffe;
    let ops = [
        write(SYSTEM_RAM_BASE, 0x1234),
        read(SYSTEM_RAM_BASE),
        write_byte(ram_tail + 1, 0xab),
        read_byte(ram_tail + 1),
        read(ROM_BASE),
        read(ROM_MIRROR),
        read(rom_end),
        read(mirror_end),
        // Writes to ROM must be ignored.
        write(ROM_BASE, 0x0000),
        read(ROM_BASE),
    ];
    let done = script(&mut board, from, 3 * LINE, &ops, &mut Seen::default());
    assert_eq!(done.len(), ops.len());
    for cycle in &done {
        assert_eq!(cycle.status, CycleStatus::Ok);
        assert_eq!((cycle.end - cycle.grant) / CLOCK, 4);
    }
    assert_eq!(done[1].data, 0x1234);
    assert_eq!(done[3].data, 0xab);
    assert_eq!(done[4].data, 0x33fc);
    assert_eq!(done[5].data, 0x33fc);
    assert_eq!(done[6].data, 0x5a3c);
    assert_eq!(done[7].data, 0x5a3c);
    assert_eq!(done[9].data, 0x33fc);

    // Execute code directly from the mirrored cartridge ROM with Cpu<Scc68070>.
    let program = Asm::default()
        // JSR ($00E6_0000).L
        .words(&[0x4eb9])
        .long(ROM_MIRROR)
        // STOP #$2700
        .words(&[0x4e72, 0x2700])
        .rom();
    let machine = Machine::new(Launch {
        cartridge_rom: Some(sample_cartridge_rom()),
        ..launch(HZ50, &program.into())
    })
    .unwrap();
    let mut player = Cdi::power_on(machine, NonZeroU64::MIN).unwrap();
    run_to(&mut player, 2 * LINE);
    let ram = player.machine().board().cartridge_ram().unwrap();
    assert_eq!(u16::from_be_bytes([ram[0x100], ram[0x101]]), 0xcafe);
}

#[test]
fn dvc_decoder_dram_unlocks_after_64_register_writes_and_tracks_pixel_clock() {
    let mut board = board_with_cartridge(Some(sample_cartridge_rom()));
    let from = LINE + 200 * CLOCK;
    let last_dram = DECODER_DRAM_BASE + u32::try_from(DECODER_DRAM_BYTES - 2).unwrap();

    let mut ops = vec![
        // Enable bus-error timer; decoder DRAM is locked after reset.
        write(CSR1, 1),
        read(DECODER_DRAM_BASE),
        // Write 1: switch pixel clock to VideoCd (13.5 MHz).
        write(PIXEL_CLOCK_REG, 0x0001),
    ];
    // Writes 2..=63 across mirrored register sub-windows: still locked.
    for i in 1..(DECODER_DRAM_UNLOCK_WRITES - 1) {
        let mirror = u32::from(i & 3) << 16;
        let addr = if i & 1 == 0 {
            VIDEO_GCR | mirror
        } else {
            (AUDIO_REG + 4) | mirror
        };
        ops.push(write(addr, u32::from(i)));
    }
    let locked_probe_index = ops.len();
    ops.push(read(DECODER_DRAM_BASE));
    // Write 64: unlocks decoder DRAM.
    ops.push(write(VIDEO_GCR, 4));
    let dram_write_index = ops.len();
    ops.push(write(DECODER_DRAM_BASE, 0xbeef));
    ops.push(read(DECODER_DRAM_BASE));
    ops.push(write(last_dram, 0x4224));
    ops.push(read(last_dram));
    // Mirrored pixel clock clear switches back to Cdi.
    ops.push(write(PIXEL_CLOCK_REG | 0x0003_0000, 0x0000));
    // Unimplemented / write-only register reads return $FFFF.
    ops.push(read(PIXEL_CLOCK_REG));
    ops.push(read(VIDEO_GCR));

    let done = script(&mut board, from, 8 * LINE, &ops, &mut Seen::default());
    assert_eq!(done.len(), ops.len());
    assert_eq!(done[1].status, CycleStatus::BusError);
    assert_eq!(done[locked_probe_index].status, CycleStatus::BusError);
    for cycle in &done[dram_write_index..] {
        assert_eq!(cycle.status, CycleStatus::Ok);
        assert_eq!((cycle.end - cycle.grant) / CLOCK, 4);
    }
    assert_eq!(done[dram_write_index + 1].data, 0xbeef);
    assert_eq!(done[dram_write_index + 3].data, 0x4224);
    assert_eq!(done[dram_write_index + 5].data, 0xffff);
    assert_eq!(done[dram_write_index + 6].data, 0xffff);
    assert_eq!(
        board.cartridge_state(),
        dvc::State {
            register_writes: DECODER_DRAM_UNLOCK_WRITES,
            ..dvc::State::RESET
        }
    );
    let dram = board.cartridge_decoder_dram().unwrap();
    assert_eq!([dram[0], dram[1]], [0xbe, 0xef]);
    assert_eq!(
        [dram[DECODER_DRAM_BYTES - 2], dram[DECODER_DRAM_BYTES - 1]],
        [0x42, 0x24]
    );
}

#[test]
fn dvc_slave_reset_relocks_decoder_dram_and_keeps_ram() {
    let mut board = board_with_cartridge(Some(sample_cartridge_rom()));
    let from = LINE + 200 * CLOCK;
    let mut ops = vec![write(SYSTEM_RAM_BASE, 0x1357), write(PIXEL_CLOCK_REG, 1)];
    for _ in 1..DECODER_DRAM_UNLOCK_WRITES {
        ops.push(write(VIDEO_GCR, 4));
    }
    ops.push(write(DECODER_DRAM_BASE, 0x2468));
    let done = script(&mut board, from, 3 * LINE, &ops, &mut Seen::default());
    assert_eq!(done.len(), ops.len());
    assert!(board.cartridge_state().decoder_dram_unlocked());
    assert_eq!(board.cartridge_state().pixel_clock, PixelClock::VideoCd);

    board.reset(3 * LINE);
    assert_eq!(
        board.cartridge_state(),
        dvc::State {
            clock_origin: 3 * LINE,
            timer_start: 3 * LINE,
            ..dvc::State::RESET
        }
    );
    assert!(!board.cartridge_state().decoder_dram_unlocked());
    // Both RAM banks keep their contents across board reset (note 8).
    let ram = board.cartridge_ram().unwrap();
    assert_eq!([ram[0], ram[1]], [0x13, 0x57]);
    let dram = board.cartridge_decoder_dram().unwrap();
    assert_eq!([dram[0], dram[1]], [0x24, 0x68]);
}

#[test]
fn dvc_dma_transfers_between_cdic_and_cartridge_ram() {
    let mut board = board_with_cartridge(Some(sample_cartridge_rom()));
    let from = LINE + 200 * CLOCK;
    let ops = [
        write(CDIC, 0x1122),
        write(CDIC + 2, 0x3344),
        write_byte(DMA_CSR, 0xff),
        write_byte(DMA_DCR, 0x00),
        write_byte(DMA_OCR, 0x90),
        write_byte(DMA_SCR, 0x04),
        write(DMA_MTC, 2),
        write(DMA_MAR, SYSTEM_RAM_BASE >> 16),
        write(DMA_MAR + 2, SYSTEM_RAM_BASE & 0xffff),
        write_byte(DMA_CCR, 0x80),
        write(CDIC + 0x3ff8, 0x8000),
    ];
    let done = script(&mut board, from, 2 * LINE, &ops, &mut Seen::default());
    assert_eq!(done.len(), ops.len());
    // Run long enough for DMA channel 1 to finish copying both words.
    let mut idle = crate::tests::Script::new(2 * LINE, &[]);
    run(&mut board, &mut idle, 2 * LINE, 3 * LINE, &mut ());
    let ram = board.cartridge_ram().unwrap();
    assert_eq!(&ram[..4], &[0x11, 0x22, 0x33, 0x44]);
}

#[test]
fn shared_in4_keeps_the_first_vector_until_its_source_is_served() {
    // End the CDIC write one clock before, on, or one clock after retrace.
    // The simultaneous case is the board's CDIC-first choice (U-4605).
    for (lead, cdic_first) in [(5, true), (4, true), (3, false)] {
        let mut board = board_with_cartridge(Some(sample_cartridge_rom()));
        let field = board.next_field();
        let from = field - lead * CLOCK;
        let setup = [
            write(CDIC_VECTOR, 0x81),
            write_byte(VIDEO_CONTROL | 0x1_0000, 0x02),
            write_byte(VIDEO_CONTROL + 1, 0xd4),
            write_byte(VIDEO_ENABLE | 0x2_0000, 0x08),
        ];
        script(&mut board, LINE, from, &setup, &mut Seen::default());
        let (first, second, vectors) = if cdic_first {
            (CDIC_AUDIO, VIDEO_STATUS, [0x81, 0x5a])
        } else {
            (VIDEO_STATUS, CDIC_AUDIO, [0x5a, 0x81])
        };
        let at = field + 24 * CLOCK;
        let ops = [
            write(CDIC_AUDIO, 0x8000),
            iack(4),
            iack(4),
            read(first),
            iack(4),
        ];
        let done = script(&mut board, from, at, &ops, &mut Seen::default());
        assert!(done.iter().all(|op| op.status == CycleStatus::Ok));
        assert_eq!(done[0].end, from + 4 * CLOCK);
        assert_eq!(done[1].data, vectors[0]);
        assert_eq!(done[2].data, vectors[0]);
        assert_eq!(done[3].data, if cdic_first { 0x8000 } else { 0x0900 });
        assert_eq!(done[4].data, vectors[1]);
        assert_eq!(board.wires.ipl.level, 4);
        assert_eq!(board.wires.ipl.since, field.min(done[0].end));
        let ops = [read(second), iack(4)];
        let done = script(&mut board, at, at + LINE, &ops, &mut Seen::default());
        assert_eq!(done[0].data, if cdic_first { 0x0900 } else { 0x8000 });
        assert_eq!(done[1].status, CycleStatus::BusError);
        assert_eq!(board.wires.in4, In4Owner::None);
        assert_eq!(board.wires.ipl.level, 0);
    }
}

#[test]
fn saved_in4_must_match_the_fitted_devices_and_the_processor_pin() {
    let invalid = Err(StateError::InvalidScalar);
    let mut board = settled(HZ50);
    assert_eq!(Board::validate(&board.scalars()), Ok(()));
    board.wires.in4 = In4Owner::Cartridge;
    assert_eq!(Board::validate(&board.scalars()), invalid);

    // The processor and IPL agree, but neither device is requesting.
    board.wires.in4 = In4Owner::None;
    board.chip.interrupts.set_pin(Pin::In4, true);
    board.wires.ipl.level = 4;
    assert_eq!(Board::validate(&board.scalars()), invalid);
}

#[test]
fn a_status_read_ending_at_retrace_takes_the_new_flag() {
    let mut board = board_with_cartridge(Some(sample_cartridge_rom()));
    let edge = board.next_field();
    let from = edge - 4 * CLOCK;
    let setup = [write(VIDEO_ENABLE, u32::from(VSYNC))];
    script(&mut board, LINE, from, &setup, &mut Seen::default());
    let ops = [
        read_byte(VIDEO_STATUS | 0x3_0000),
        read(VIDEO_STATUS),
        iack(4),
    ];
    let done = script(&mut board, from, edge + LINE, &ops, &mut Seen::default());
    assert_eq!((done[0].end, done[0].data), (edge, 9));
    assert_eq!(done[1].data, 0);
    assert_eq!(done[2].status, CycleStatus::BusError);
    assert_eq!(board.wires.ipl.since, 0);

    let next = board.next_field();
    script(&mut board, edge + LINE, next, &[], &mut Seen::default());
    assert_eq!(board.wires.in4, In4Owner::None);
    script(&mut board, next, next + 1, &[], &mut Seen::default());
    assert_eq!(board.wires.in4, In4Owner::Cartridge);
    board.reset(next + 1);
    assert_eq!(
        board.cartridge_state(),
        dvc::State {
            clock_origin: next + 1,
            timer_start: next + 1,
            ..dvc::State::RESET
        }
    );
    assert_eq!(board.wires.in4, In4Owner::None);
    assert_eq!(board.wires.ipl.level, 0);
}

#[test]
fn a_cartridge_interrupt_wakes_the_scc68070_and_selects_its_handler() {
    let handler = 0x0040_0100;
    let mut program = Asm::default()
        .move_long(handler, 4 * 0x5a)
        .move_word(0x02d4, VIDEO_CONTROL)
        .move_word(VSYNC, VIDEO_ENABLE)
        .words(&[0x4e72, 0x2000]) // STOP, all levels enabled
        .move_word(0xcafe, SYSTEM_RAM_BASE + 2)
        .spin();
    while program.here() < handler {
        program = program.words(&[0x4e71]);
    }
    let rom = program
        .words(&[0x33f9]) // MOVE.W VISR to cartridge RAM
        .long(VIDEO_STATUS)
        .long(SYSTEM_RAM_BASE)
        .words(&[0x4e73])
        .rom();
    let mut player = dvc_player(1, &rom.into(), Some(sample_cartridge_rom()));
    let at = player.machine().board().next_field();
    run_to(&mut player, at);
    assert_eq!(
        &player.machine().board().cartridge_ram().unwrap()[..4],
        &[0; 4]
    );
    run_to(&mut player, at + 2 * LINE);
    let board = player.machine().board();
    assert_eq!(&board.cartridge_ram().unwrap()[..4], &[9, 0, 0xca, 0xfe]);
    assert_eq!(board.wires.in4, In4Owner::None);
}

#[test]
fn a_sector_arriving_while_the_cartridge_owns_in4_survives_save_and_load() {
    let rom: Arc<[u8]> = Asm::default()
        .move_word(0x02d4, VIDEO_CONTROL)
        .move_word(VSYNC, VIDEO_ENABLE)
        .move_word(0x81, CDIC_VECTOR)
        .move_long(0x0002_0000, CDIC + 0x3c02)
        .move_word(0x29, CDIC + 0x3c00)
        .move_word(0xc000, CDIC + 0x3ffe)
        .words(&[0x4e72, 0x2700])
        .rom()
        .into();
    let media = disc(0x57, 2, 0);
    let boot = |id| {
        let machine = Machine::new(Launch {
            cartridge_rom: Some(sample_cartridge_rom()),
            discs: set(&[&media]),
            ..launch(HZ50, &rom)
        })
        .unwrap();
        Cdi::power_on(machine, NonZeroU64::new(id).unwrap()).unwrap()
    };
    let mut player = boot(1);
    let arrival = FIRST * SECTOR;
    run_to(&mut player, arrival);
    assert!(!player.machine().board().disc_interface().interrupt());
    assert_eq!(player.machine().board().wires.in4, In4Owner::Cartridge);
    run_to(&mut player, arrival + 1);
    assert!(player.machine().board().disc_interface().interrupt());
    let state = player.machine().scalars();
    let mut bad = state.board;
    bad.wires.in4 = In4Owner::None;
    assert_eq!(Board::validate(&bad), Err(StateError::InvalidScalar));
    bad = state.board;
    bad.cartridge.video_enable = 0;
    assert_eq!(Board::validate(&bad), Err(StateError::InvalidScalar));
    bad = state.board;
    bad.wires.ipl.level = 0;
    assert_eq!(Board::validate(&bad), Err(StateError::InvalidScalar));

    let mut slot = player.slot();
    player.save(&mut slot).unwrap();
    let file = save_file(&player);
    let end = arrival + SECTOR + 1;
    run_to(&mut player, end);
    let expected = hash(&mut player);
    for id in [2, 3] {
        let mut loaded = boot(id);
        if id == 2 {
            loaded.load(&mut slot).unwrap();
        } else {
            assert!(load_file(&mut loaded, &file));
        }
        let board = loaded.machine().board();
        assert_eq!(board.wires.in4, In4Owner::Cartridge);
        assert!(board.cartridge_state().interrupt());
        assert!(board.disc_interface().interrupt());
        run_to(&mut loaded, end);
        assert_eq!(hash(&mut loaded), expected);
    }
}

fn dvc_program() -> Arc<[u8]> {
    let mut asm = Asm::default()
        .move_word(0xabcd, SYSTEM_RAM_BASE)
        .move_word(1, PIXEL_CLOCK_REG);
    for _ in 1..DECODER_DRAM_UNLOCK_WRITES {
        asm = asm.move_word(4, VIDEO_GCR);
    }
    asm.move_word(0x55aa, DECODER_DRAM_BASE)
        .words(&[0x4eb9])
        .long(ROM_BASE)
        .spin()
        .rom()
        .into()
}

fn dvc_player(
    instance: u64,
    rom: &Arc<[u8]>,
    cart_rom: Option<Arc<[u8]>>,
) -> crate::machine_tests::Player {
    let machine = Machine::new(Launch {
        cartridge_rom: cart_rom,
        ..launch(HZ50, rom)
    })
    .unwrap();
    Cdi::power_on(machine, NonZeroU64::new(instance).unwrap()).unwrap()
}

#[test]
fn dvc_savestate_round_trip_and_launch_identity() {
    let rom = dvc_program();
    let cart = sample_cartridge_rom();

    let end = 4 * LINE;
    let mut whole = dvc_player(1, &rom, Some(cart.clone()));
    run_to(&mut whole, end);
    let expected = hash(&mut whole);
    assert_eq!(
        whole.machine().board().cartridge_state().pixel_clock,
        PixelClock::VideoCd
    );
    assert!(
        whole
            .machine()
            .board()
            .cartridge_state()
            .decoder_dram_unlocked()
    );
    assert_eq!(
        &whole.machine().board().cartridge_ram().unwrap()[0x100..0x102],
        &[0xca, 0xfe]
    );
    assert_eq!(
        &whole.machine().board().cartridge_decoder_dram().unwrap()[..2],
        &[0x55, 0xaa]
    );

    // Memory blocks stay strictly ordered by (path, key) with DVC fitted.
    let mut blocks = Vec::new();
    whole.machine().blocks(|block| blocks.push(block.id()));
    assert!(blocks.is_sorted_by_key(|id| (id.path, id.key)));
    assert!(
        blocks
            .iter()
            .any(|id| id.path == [6, 1, 0, 0] && id.key == 1)
    );
    assert!(
        blocks
            .iter()
            .any(|id| id.path == [6, 1, 0, 0] && id.key == 2)
    );

    // Mid-run save/restore via both Slot and portable file matches whole run.
    let mid = LINE / 2;
    let mut player = dvc_player(2, &rom, Some(cart.clone()));
    run_to(&mut player, mid);
    let mut slot = player.slot();
    player.save(&mut slot).unwrap();
    let file = save_file(&player);

    let mut from_slot = dvc_player(3, &rom, Some(cart.clone()));
    from_slot.load(&mut slot).unwrap();
    run_to(&mut from_slot, end);
    assert_eq!(hash(&mut from_slot), expected);

    let mut from_file = dvc_player(4, &rom, Some(cart.clone()));
    assert!(load_file(&mut from_file, &file));
    run_to(&mut from_file, end);
    assert_eq!(hash(&mut from_file), expected);

    // State files refuse mismatched cartridge presence or cartridge ROM image.
    let mut without_cart = dvc_player(5, &rom, None);
    assert!(!load_file(&mut without_cart, &file));
    let no_cart_file = save_file(&without_cart);
    assert!(!load_file(&mut from_file, &no_cart_file));

    let mut patched_cart = (*cart).to_vec();
    *patched_cart.last_mut().unwrap() ^= 1;
    let mut other_cart = dvc_player(6, &rom, Some(patched_cart.into()));
    assert!(!load_file(&mut other_cart, &file));
}

#[test]
fn dvc_power_cycle_and_state_validation() {
    let rom = dvc_program();
    let cart = sample_cartridge_rom();

    let mut whole = dvc_player(1, &rom, Some(cart.clone()));
    run_to(&mut whole, 4 * LINE);

    // Power cycling preserves cartridge ROM, clears RAM, and resets state.
    let cycled = whole.machine().power_cycled().unwrap();
    assert!(cycled.board().has_cartridge());
    assert_eq!(cycled.board().cartridge_state(), dvc::State::RESET);
    assert!(
        cycled
            .board()
            .cartridge_ram()
            .unwrap()
            .iter()
            .all(|&b| b == 0)
    );
    assert!(
        cycled
            .board()
            .cartridge_decoder_dram()
            .unwrap()
            .iter()
            .all(|&b| b == 0)
    );

    // Scalar validation catches out-of-range write counts and presence mismatch.
    let mut invalid = whole.machine().scalars();
    invalid.board.cartridge.register_writes = DECODER_DRAM_UNLOCK_WRITES + 1;
    assert_eq!(
        Machine::validate(&invalid, &whole.machine().params),
        Err(StateError::InvalidScalar)
    );

    let mut mismatched = whole.machine().scalars();
    mismatched.board.cartridge = dvc::State::ABSENT;
    assert_eq!(
        Machine::validate(&mismatched, &whole.machine().params),
        Err(StateError::InvalidScalar)
    );

    // Forged CartridgeDram granted cycle while decoder DRAM is locked must fail;
    // once unlocked (64 writes), the exact same granted cycle validates.
    let mut fresh = dvc_player(2, &rom, Some(cart));
    run_to(&mut fresh, CLOCK);
    let mut forged = fresh.machine().scalars();
    let req = CycleReq {
        master: CPU,
        seq: 1,
        kind: CycleKind::Read,
        addr: DECODER_DRAM_BASE,
        size: Size::Word,
        data: 0,
        fc: 5,
        request: Time::cdi(0),
        refresh: None,
        extra_clocks: 0,
    };
    let mut record = Transaction::posted(req);
    assert!(record.grant(
        Target::CartridgeDram as u16,
        Timing {
            grant: 0,
            sample: top_bus::SampleAt::None,
            effect: Some(4 * CLOCK),
            end: Some(4 * CLOCK),
        },
        4,
    ));
    forged.board.wires.transaction = record;
    forged.board.wires.physical = DECODER_DRAM_BASE;
    forged.board.cartridge.register_writes = DECODER_DRAM_UNLOCK_WRITES - 1;
    assert_eq!(
        Board::validate_cut(HZ50, &forged.board, fresh.cut()),
        Err(StateError::InvalidScalar)
    );
    forged.board.cartridge.register_writes = DECODER_DRAM_UNLOCK_WRITES;
    assert_eq!(
        Board::validate_cut(HZ50, &forged.board, fresh.cut()),
        Ok(())
    );
}

#[test]
fn masked_audio_poll_can_take_the_vector_while_video_holds_in4() {
    let mut board = board_with_cartridge(Some(sample_cartridge_rom()));
    let setup = [
        write(VIDEO_CONTROL, 0x02d4),
        write(VIDEO_ENABLE, 0x0100),
        write_byte(AUDIO_VECTOR | 0x1_0000, 0xaa),
        write_byte(AUDIO_VECTOR + 1, 0x62),
    ];
    let from = board.align(POLL_EDGE + 1);
    script(&mut board, LINE, POLL_EDGE, &setup, &mut Seen::default());
    assert_eq!(board.wires.in4, In4Owner::None);
    script(&mut board, POLL_EDGE, from, &[], &mut Seen::default());
    assert_eq!(board.wires.in4, In4Owner::Cartridge);
    assert_eq!(board.wires.ipl.since, POLL_EDGE);
    let ops = [
        iack(4),
        read(AUDIO_VECTOR | 0x3_0000),
        write_byte(AUDIO_ENABLE | 0x2_0000, 1),
        iack(4),
        iack(4),
        read_byte(AUDIO_STATUS + 1), // low byte also clears POLL
        read(AUDIO_STATUS),
        iack(4),
        read(VIDEO_STATUS),
        iack(4),
    ];
    let done = script(&mut board, from, from + LINE, &ops, &mut Seen::default());
    assert!(done[..9].iter().all(|op| op.status == CycleStatus::Ok));
    assert_eq!(done[0].data, 0x5a);
    assert_eq!(done[1].data, 0xaa62);
    assert_eq!((done[3].data, done[4].data), (0x62, 0x62));
    assert_eq!((done[5].data, done[6].data), (0, 0));
    assert_eq!(done[7].data, 0x5a);
    assert_eq!(done[8].data, 0x0100);
    assert_eq!(done[9].status, CycleStatus::BusError);
    assert_eq!(board.wires.in4, In4Owner::None);
}

#[test]
fn reloaded_timer_polls_before_a_bus_read_on_the_same_tick() {
    let mut board = board_with_cartridge(Some(sample_cartridge_rom()));
    // A period of 24 decoder clocks is exactly 8000 processor clocks.
    let setup = [
        read(VIDEO_TIMER),
        write_byte(VIDEO_TIMER + 1, 2),
        read(VIDEO_TIMER),
        write(AUDIO_ENABLE, 0x0100),
        write(TIMER_RELOAD, 0xffff),
    ];
    let period = 8_000 * CLOCK;
    let edge = LINE + 20 * CLOCK + period;
    let from = edge - 4 * CLOCK;
    let done = script(&mut board, LINE, from, &setup, &mut Seen::default());
    assert_eq!((done[0].data, done[2].data), (55, 2));
    assert_eq!(done[4].end + period, edge);
    assert_eq!(board.cartridge_state().next_timer(), edge);
    assert_eq!(board.wires.ipl.level, 0);
    let ops = [
        read_byte(AUDIO_STATUS | 0x3_0000),
        read(AUDIO_STATUS),
        read(VIDEO_STATUS),
    ];
    let done = script(&mut board, from, edge + period, &ops, &mut Seen::default());
    assert_eq!((done[0].end, done[0].data), (edge, 1));
    assert_eq!((done[1].data, done[2].data), (0, 0x100));
    assert_eq!(board.wires.ipl.since, 0);
    script(
        &mut board,
        edge + period,
        edge + period + 1,
        &[],
        &mut Seen::default(),
    );
    assert_eq!(board.wires.ipl.level, 4);
    assert_eq!(board.wires.ipl.since, edge + period);
    board.reset(edge + period + 1);
    assert_eq!(board.wires.ipl.level, 0);
    assert_eq!(
        board.cartridge_state().next_timer(),
        edge + period + 1 + POLL_EDGE
    );
}

#[test]
fn cartridge_timer_validation_catches_missed_or_future_periods() {
    let mut board = board_with_cartridge(Some(sample_cartridge_rom()));
    script(&mut board, LINE, POLL_EDGE + 1, &[], &mut Seen::default());
    let cut = Time::cdi(POLL_EDGE + 1);
    assert_eq!(Board::validate_cut(HZ50, &board.scalars(), cut), Ok(()));
    for start in [0, POLL_EDGE * 2] {
        let mut bad = board.scalars();
        bad.cartridge.timer_start = start;
        assert_eq!(
            Board::validate_cut(HZ50, &bad, cut),
            Err(StateError::InvalidScalar)
        );
    }
    let mut cart = dvc::State::RESET;
    cart.reset(top_time::CdiTimebase::HORIZON - 1);
    cart.write_register(
        dvc::Target::VideoRegister { offset: 0x64 },
        0xffff,
        0xffff,
        cart.clock_origin,
    );
    assert_eq!(cart.next_timer(), u64::MAX);
}

#[test]
fn saved_audio_poll_wakes_the_processor_and_resumes_a_partial_dsp_command() {
    let handler = 0x0040_0200;
    let port = AUDIO_REG + 0x22;
    let data = AUDIO_REG + 0x24;
    let mut program = Asm::default()
        .move_long(handler, 4 * 0x62)
        .move_word(0x62, AUDIO_VECTOR)
        .move_word(0x0100, AUDIO_ENABLE)
        .move_word(1, port)
        .move_word(0x93, data)
        .move_word(7, port)
        .move_word(0x11, data)
        .words(&[0x4e71; 80])
        .words(&[0x33f9]) // MOVE.W AVRH to RAM, latching AVRL
        .long(AUDIO_REG + 0x10)
        .long(SYSTEM_RAM_BASE)
        .words(&[0x4e72, 0x2000]) // STOP with interrupts enabled
        .move_word(0xcafe, SYSTEM_RAM_BASE + 6)
        .spin();
    while program.here() < handler {
        program = program.words(&[0x4e71]);
    }
    let rom = program
        .words(&[0x33f9])
        .long(AUDIO_STATUS)
        .long(SYSTEM_RAM_BASE + 2)
        .words(&[0x33f9])
        .long(AUDIO_REG + 0x12)
        .long(SYSTEM_RAM_BASE + 4)
        .move_word(0x22, data)
        .words(&[0x4e73]) // RTE
        .rom()
        .into();
    let boot = |id| dvc_player(id, &rom, Some(sample_cartridge_rom()));
    let mut player = boot(1);
    run_to(&mut player, POLL_EDGE);
    assert_eq!(player.machine().board().wires.ipl.level, 0);
    let mut slot = player.slot();
    player.save(&mut slot).unwrap();
    run_to(&mut player, POLL_EDGE + 1);
    let board = player.machine().board();
    assert_eq!(board.wires.in4, In4Owner::Cartridge);
    let mut cart = board.cartridge_state();
    let held = cart
        .read_register(dvc::Target::AudioRegister { offset: 0x12 }, POLL_EDGE)
        .unwrap();
    assert!((1..448).contains(&held));
    let file = save_file(&player);
    let end = POLL_EDGE + 2 * LINE;
    run_to(&mut player, end);
    let expected = hash(&mut player);
    let board = player.machine().board();
    let [high, low] = held.to_be_bytes();
    assert_eq!(
        &board.cartridge_ram().unwrap()[..8],
        &[0, 0, 1, 0, high, low, 0xca, 0xfe]
    );
    assert_eq!(
        board.cartridge_state().audio.attenuation(),
        [0x11, 0x22, 0x80, 0]
    );
    assert_eq!(board.wires.in4, In4Owner::None);
    let mut before = boot(2);
    before.load(&mut slot).unwrap();
    let mut after = boot(3);
    assert!(load_file(&mut after, &file));
    for loaded in [&mut before, &mut after] {
        run_to(loaded, end);
        assert_eq!(hash(loaded), expected);
    }
}
