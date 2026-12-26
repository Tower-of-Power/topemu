// SPDX-License-Identifier: MPL-2.0
//! The C7010 chess module in the cartridge slot, tested with synthetic 8048
//! and NSC800 programs of our own.

use alloc::{boxed::Box, vec, vec::Vec};
use core::num::NonZeroU64;

use top_core::{Play, RunOutcome};
use top_i8244::CHARACTER_ROM_LEN;
use top_state::file::Directory;
use top_time::Time;

use crate::{
    CHESS_CONSOLE_ROM_LEN, CHESS_CRYSTAL_HZ, CHESS_RAM_LEN, CHESS_ROM_LEN, Cartridge, CharacterRom,
    Firmware, Machine, Model, Odyssey2, Odyssey2Ext, Sink,
    chess::{chess_t_due, expected_chess_clock},
};

struct Quiet;

impl Sink for Quiet {
    fn half_dot(&mut self, _: u64, _: u16, _: u16, _: Option<u8>) {}
}

/// Synthetic 8048 firmware:
/// - `$00`: enable chess latches (`P1 = $EE`, `BANK1 = 1` running)
/// - `$03`: write `$42` to `$80` (`to_chess` latch)
/// - `$0A`: poll `$A0` (`to_console` latch), copy to R5, loop until `$84`
/// - `$10`: assert NSC800 `/RESET` (`P1 = $EC`, `BANK1 = 0`) and spin
fn handshake_firmware() -> Box<Firmware> {
    let program: &[u8] = &[
        0x23, 0xee, 0x39, // $00: MOV A,#$EE; OUTL P1,A
        0x23, 0x42, // $03: MOV A,#$42
        0xb8, 0x80, 0x90, // $05: MOV R0,#$80; MOVX @R0,A
        0xb8, 0xa0, // $08: MOV R0,#$A0
        0x80, // $0A: MOVX A,@R0
        0xad, // $0B: MOV R5,A
        0xd3, 0x84, // $0C: XRL A,#$84
        0x96, 0x0a, // $0E: JNZ $0A
        0x23, 0xec, 0x39, // $10: MOV A,#$EC; OUTL P1,A (assert /RESET)
        0x04, 0x13, // $13: JMP $13
    ];
    let mut image = Box::new([0; 1024]);
    image[..program.len()].copy_from_slice(program);
    image
}

/// Synthetic NSC800 (Z80) program:
/// - `$0000`: set SP to `$E7FE`
/// - `$0003`: poll `IN A, ($00)` until it reads `$42`
/// - `$0009`: store `$42` to `$E010`, read it back from mirror `$F810`
/// - `$000F`: double it (`$84`) and send via `OUT ($00), A`
/// - `$0012`: spin at `$0012`
fn handshake_module_rom() -> Box<[u8; CHESS_ROM_LEN]> {
    let program: &[u8] = &[
        0x31, 0xfe, 0xe7, // $0000: LD SP,$E7FE
        0xdb, 0x00, // $0003: IN A,($00)
        0xfe, 0x42, // $0005: CP $42
        0x20, 0xfa, // $0007: JR NZ,$0003
        0x32, 0x10, 0xe0, // $0009: LD ($E010),A
        0x3a, 0x10, 0xf8, // $000C: LD A,($F810)
        0x87, // $000F: ADD A,A
        0xd3, 0x00, // $0010: OUT ($00),A
        0x18, 0xfe, // $0012: JR $0012
    ];
    let mut rom = Box::new([0; CHESS_ROM_LEN]);
    rom[..program.len()].copy_from_slice(program);
    rom
}

fn chess_cartridge() -> Cartridge {
    Cartridge::chess(Box::new([0; CHESS_CONSOLE_ROM_LEN]), handshake_module_rom())
}

#[test]
fn chess_clock_tracks_crystal_rate_across_models() {
    for model in [
        Model::Odyssey2,
        Model::VideopacG7000,
        Model::PhilipsC52,
        Model::OdysseyBrazil,
    ] {
        let grid = Machine::new(
            model,
            Box::new([0; 1024]),
            CharacterRom([0; CHARACTER_ROM_LEN]),
            None,
        )
        .timebase();
        assert_eq!(chess_t_due(grid, 0), 0);
        assert_eq!(expected_chess_clock(grid, 0), 0);
        // Every cut matches the exact invariant due(n - 1) < cut <= due(n).
        let cycle = grid.machine_cycle();
        for k in 1..=200_u64 {
            let cut = k * cycle;
            let n = expected_chess_clock(grid, cut);
            assert!(n > 0);
            assert!(chess_t_due(grid, n - 1) < cut, "{model:?} cut={cut} n={n}");
            assert!(chess_t_due(grid, n) >= cut, "{model:?} cut={cut} n={n}");
        }
        // One full second of family ticks holds CHESS_CRYSTAL_HZ edges.
        let (rate, parts) = grid.rate();
        let one_second = rate.div_ceil(parts);
        let edges = expected_chess_clock(grid, one_second);
        let expected = u64::from(CHESS_CRYSTAL_HZ);
        assert!(
            edges.abs_diff(expected) <= 1,
            "{model:?}: edges={edges} expected={expected}"
        );
    }
}

#[test]
fn chess_synthetic_handshake_between_8048_and_nsc800() {
    let mut machine = Machine::new(
        Model::VideopacG7000,
        handshake_firmware(),
        CharacterRom([0; CHARACTER_ROM_LEN]),
        Some(chess_cartridge()),
    );
    machine.run_until(120_000, &mut Quiet);

    // 8048 sent 0x42, NSC800 wrote it to RAM $E010, read it back via mirror
    // $F810, doubled it to 0x84, and returned it through the console latch.
    assert_eq!(machine.cpu().registers().ram[5], 0x84);
    let board = machine.chess_board().unwrap();
    assert_eq!(board.to_chess(), 0x42);
    assert_eq!(board.to_console(), 0x84);
    assert!(board.reset_held());
    assert_eq!(machine.chess_ram().unwrap().len(), CHESS_RAM_LEN);
    assert_eq!(machine.chess_ram().unwrap()[0x10], 0x42);
    assert!(machine.chess_cpu().unwrap().state().held_in_reset());

    // Pressing the console RESET key brings port 1 high, releasing the
    // NSC800 from reset while preserving the latches and RAM.
    machine.reset();
    let board = machine.chess_board().unwrap();
    assert!(!board.reset_held());
    assert_eq!(board.to_chess(), 0x42);
    assert_eq!(board.to_console(), 0x84);
    assert_eq!(machine.chess_ram().unwrap()[0x10], 0x42);

    // Advance past the reset release so the NSC800 resumes execution from $0000.
    machine.run_until(180_000, &mut Quiet);
    assert!(!machine.chess_cpu().unwrap().state().held_in_reset());
    assert_eq!(machine.chess_board().unwrap().to_console(), 0x84);
}

#[test]
fn chess_determinism_and_savestate_roundtrip() {
    let instance = NonZeroU64::new(1).unwrap();
    let boot = || {
        Odyssey2::power_on(
            Model::VideopacG7000,
            handshake_firmware(),
            CharacterRom([0; CHARACTER_ROM_LEN]),
            Some(chess_cartridge()),
            instance,
        )
        .unwrap()
    };

    let mid = Time::odyssey2(1_800);
    let end = Time::odyssey2(126_000);

    let mut first = boot();
    let mut recovery = first.slot();
    assert!(matches!(
        first.run_until(&mut Play, mid, &mut recovery),
        RunOutcome::Reached(reached) if reached == mid
    ));
    let mut scratch = first.state_scratch();
    let (bytes, entries) = first.odyssey2_file_requirements(&mut scratch).unwrap();
    let mut file = vec![0; bytes];
    let length = first.odyssey2_save_file(&mut file, &mut scratch).unwrap();

    assert!(matches!(
        first.run_until(&mut Play, end, &mut recovery),
        RunOutcome::Reached(reached) if reached == end
    ));

    let mut restored = boot();
    let mut dir = Directory::new(entries);
    restored
        .odyssey2_load_file(&file[..length], &mut scratch, &mut dir)
        .unwrap();
    let mut recovery2 = restored.slot();
    assert!(matches!(
        restored.run_until(&mut Play, end, &mut recovery2),
        RunOutcome::Reached(reached) if reached == end
    ));

    assert_eq!(first.machine().scalars(), restored.machine().scalars());
    assert_eq!(first.machine().chess_ram(), restored.machine().chess_ram());
    assert_eq!(restored.machine().cpu().registers().ram[5], 0x84);
    assert_eq!(restored.machine().chess_ram().unwrap()[0x10], 0x42);

    // Check that a second fresh run matches byte for byte.
    let mut replay = boot();
    let mut recovery3 = replay.slot();
    assert!(matches!(
        replay.run_until(&mut Play, end, &mut recovery3),
        RunOutcome::Reached(reached) if reached == end
    ));
    let mut end_file_a = vec![0; bytes];
    let mut end_file_b = vec![0; bytes];
    let len_a = first
        .odyssey2_save_file(&mut end_file_a, &mut scratch)
        .unwrap();
    let len_b = replay
        .odyssey2_save_file(&mut end_file_b, &mut scratch)
        .unwrap();
    assert_eq!(&end_file_a[..len_a], &end_file_b[..len_b]);
}

#[test]
fn chess_state_validation_rejects_mismatched_module_and_corrupt_file() {
    let bare = Machine::new(
        Model::VideopacG7000,
        Box::new([0; 1024]),
        CharacterRom([0; CHARACTER_ROM_LEN]),
        None,
    );
    let fitted = Machine::new(
        Model::VideopacG7000,
        handshake_firmware(),
        CharacterRom([0; CHARACTER_ROM_LEN]),
        Some(chess_cartridge()),
    );
    let bare_scalars = bare.scalars();
    let fitted_scalars = fitted.scalars();
    assert!(Machine::validate_cut(&fitted_scalars, &fitted.params, Time::odyssey2(0)).is_ok());

    // Mismatched presence between launch parameters and state is rejected.
    assert!(Machine::validate_cut(&bare_scalars, &fitted.params, Time::odyssey2(0)).is_err());
    assert!(Machine::validate_cut(&fitted_scalars, &bare.params, Time::odyssey2(0)).is_err());

    // Save and reload via the state file codec after corrupting a byte.
    let mut buf = Vec::new();
    let mut system = Odyssey2::power_on(
        Model::VideopacG7000,
        handshake_firmware(),
        CharacterRom([0; CHARACTER_ROM_LEN]),
        Some(chess_cartridge()),
        NonZeroU64::new(1).unwrap(),
    )
    .unwrap();
    let mut scratch = system.state_scratch();
    let (size, entries) = system.odyssey2_file_requirements(&mut scratch).unwrap();
    buf.resize(size, 0);
    let len = system.odyssey2_save_file(&mut buf, &mut scratch).unwrap();
    // Corrupting the payload causes load to fail cleanly.
    buf[len - 1] ^= 0xff;
    assert!(
        system
            .odyssey2_load_file(&buf[..len], &mut scratch, &mut Directory::new(entries))
            .is_err()
    );
}
