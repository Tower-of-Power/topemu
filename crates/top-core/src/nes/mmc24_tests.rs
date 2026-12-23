// SPDX-License-Identifier: MPL-2.0

use alloc::{vec, vec::Vec};
use core::num::NonZeroU64;
use top_cart::nes::{
    container::HardwareFields,
    loader::{self, GeometryError, Load},
};
use top_state::{MemClass, MemId, Pod, StateError, StateHash, file, xxh64};
use top_time::NesTimebase;

use super::{
    CpuReadResult, LoadError, Mirroring, Mmc24Board, Mmc24Variant, Nes, NesBoardTrait,
    NesCartState, NesConfig, state::NesScalars,
};
use super::{prelude::*, tests::tamper};
use crate::{Play, RunOutcome, System, Time};

const INSTANCE: NonZeroU64 = NonZeroU64::MIN;
const HEADER: usize = 16;
const PRG_LEN: usize = 0x20000;
const CHR_LEN: usize = 0x10000;
const CIRAM: [u8; 2048] = [0; 2048];

fn image(variant: Mmc24Variant, prg_memory: u8) -> Vec<u8> {
    let chr_start = HEADER + PRG_LEN;
    let mut rom = vec![0; chr_start + CHR_LEN];
    rom[..4].copy_from_slice(b"NES\x1a");
    rom[4] = 8;
    rom[5] = 8;
    rom[6] = (variant as u8) << 4 | 1 | (u8::from(prg_memory >> 4 != 0) << 1);
    rom[7] = 8;
    rom[10] = prg_memory;
    for (bank, bytes) in (0u8..).zip(rom[HEADER..chr_start].chunks_exact_mut(0x2000)) {
        bytes.fill(bank);
    }
    for (bank, bytes) in (0u8..).zip(rom[chr_start..].chunks_exact_mut(0x1000)) {
        bytes.fill(bank);
    }
    rom
}

fn board(rom: &[u8]) -> Mmc24Board {
    let Load::Cartridge(cart) = loader::load(rom, &HardwareFields::default()).unwrap() else {
        panic!("fixture must resolve as a cartridge");
    };
    cart.to_mmc24().unwrap()
}

fn prg(board: &Mmc24Board, addr: u16) -> u8 {
    board.peek_cpu(addr, 0).resolve(0x55)
}

fn set_chr_banks(board: &mut Mmc24Board) {
    for (addr, value) in [(0xbfff, 0xe1), (0xc001, 2), (0xd000, 3), (0xefff, 4)] {
        board.write_cpu(addr, value, 0);
    }
}

#[test]
fn exact_trigger_ranges_switch_after_the_fetch() {
    for variant in [Mmc24Variant::Mmc2, Mmc24Variant::Mmc4] {
        let mut board = board(&image(variant, 7));
        set_chr_banks(&mut board);
        let cold = board.save_state();
        assert_eq!(cold.latch_fe, [true; 2]);

        // Exercise every byte around and inside the trigger ranges.
        for (window, tile_addresses, banks) in [
            (0x0000, [0x0fd8, 0x0fe8], [1, 2]),
            (0x1000, [0x1fd8, 0x1fe8], [3, 4]),
        ] {
            for (base, from, to) in [
                (tile_addresses[0], banks[1], banks[0]),
                (tile_addresses[1], banks[0], banks[1]),
            ] {
                for addr in base - 1..=base + 8 {
                    board.load_state(cold).unwrap();
                    if from == banks[0] {
                        board.read_ppu(tile_addresses[0], &CIRAM, 0);
                    }
                    assert_eq!(board.read_ppu(addr, &CIRAM, 0), from);
                    let width = if variant == Mmc24Variant::Mmc2 && window == 0 {
                        1
                    } else {
                        8
                    };
                    let expected = if (base..base + width).contains(&addr) {
                        to
                    } else {
                        from
                    };
                    assert_eq!(
                        board.read_ppu(window, &CIRAM, 0),
                        expected,
                        "{variant:?} ${addr:04X}"
                    );
                    let other = if window == 0 { 4 } else { 2 };
                    assert_eq!(board.peek_ppu(window ^ 0x1000, &CIRAM), other);
                }
            }
        }
    }
}

#[test]
fn peeking_writing_or_driving_ppu_addresses_does_not_clock_latches() {
    for variant in [Mmc24Variant::Mmc2, Mmc24Variant::Mmc4] {
        let mut board = board(&image(variant, 7));
        set_chr_banks(&mut board);
        for active_fe in [true, false] {
            if !active_fe {
                board.read_ppu(0x0fd8, &CIRAM, 0);
                board.read_ppu(0x1fd8, &CIRAM, 0);
            }
            let before = board.save_state();
            let mut ciram = CIRAM;
            for base in [0x0fd8, 0x0fe8, 0x1fd8, 0x1fe8] {
                let bank = (if base < 0x1000 { 1 } else { 3 }) + u8::from(active_fe);
                for addr in base..base + 8 {
                    assert_eq!(board.peek_ppu(addr, &CIRAM), bank);
                    board.observe_ppu_addr(addr, 0);
                    board.write_ppu(addr, 0xff, &mut ciram, 0);
                    assert_eq!(board.peek_ppu(addr, &CIRAM), bank);
                    assert_eq!(board.save_state(), before);
                }
            }
        }
    }
}

#[test]
fn prg_windows_and_ciram_follow_mapper_registers() {
    for (variant, cold, switched) in [
        (Mmc24Variant::Mmc2, [0, 13, 14, 15], [3, 13, 14, 15]),
        (Mmc24Variant::Mmc4, [0, 1, 14, 15], [6, 7, 14, 15]),
    ] {
        let mut board = board(&image(variant, 7));
        let windows = [0x8000, 0xa000, 0xc000, 0xe000];
        assert_eq!(windows.map(|addr| prg(&board, addr)), cold);
        board.write_cpu(0x9fff, 5, 0);
        assert_eq!(windows.map(|addr| prg(&board, addr)), cold);
        board.write_cpu(0xafff, 0xf3, 0);
        assert_eq!(windows.map(|addr| prg(&board, addr)), switched);

        let mut ciram = CIRAM;
        board.write_cpu(0xf123, 0xfe, 0);
        board.write_ppu(0x2000, 0x5a, &mut ciram, 0);
        assert_eq!(board.peek_ppu(0x2800, &ciram), 0x5a);
        assert_eq!(board.peek_ppu(0x2400, &ciram), 0);
        board.write_cpu(0xffff, 0xff, 0);
        assert_eq!(board.cold_mirroring(), Mirroring::Vertical);
        assert_eq!(board.mirroring(), Mirroring::Horizontal);
        assert_eq!(board.peek_ppu(0x2400, &ciram), 0x5a);
        assert_eq!(board.peek_ppu(0x2800, &ciram), 0);
    }
}

#[test]
fn cartridge_ram_trainer_dirty_tracking_and_m2_reset() {
    let mut no_ram = board(&image(Mmc24Variant::Mmc2, 0));
    no_ram.write_cpu(0x6000, 9, 0);
    assert_eq!(no_ram.peek_cpu(0x6000, 0), CpuReadResult::OpenBus);
    assert!(!no_ram.nvram_dirty());

    for variant in [Mmc24Variant::Mmc2, Mmc24Variant::Mmc4] {
        for (shift, class) in [(7, MemClass::Volatile), (0x70, MemClass::Durable)] {
            let mut rom = image(variant, shift);
            rom[6] |= 4;
            drop(rom.splice(HEADER..HEADER, [0x6a; 512]));
            let mut board = board(&rom);
            let block = board.prg_ram_block().unwrap();
            assert_eq!(
                block.id(),
                MemId {
                    path: [3, 0, 0, 0],
                    key: 1
                }
            );
            assert_eq!(block.class(), class);
            assert_eq!(prg(&board, 0x6fff), 0);
            assert_eq!(prg(&board, 0x7000), 0x6a);
            assert_eq!(prg(&board, 0x71ff), 0x6a);
            assert_eq!(prg(&board, 0x7200), 0);
            assert!(!board.nvram_dirty());
            board.write_cpu(0x7000, 0x6a, 0);
            assert!(!board.nvram_dirty());
            board.write_cpu(0x7000, 0x96, 0);
            assert_eq!(board.nvram_dirty(), class == MemClass::Durable);

            set_chr_banks(&mut board);
            board.write_cpu(0xa000, 3, 0);
            board.write_cpu(0xf000, 1, 0);
            board.read_ppu(0x0fd8, &CIRAM, 0);
            let before = board.save_state();
            board.reset_m2_only();
            assert_eq!(board.save_state(), before);
            assert_eq!(prg(&board, 0x7000), 0x96);
            assert_eq!(board.nvram_dirty(), class == MemClass::Durable);
            board.clear_nvram_dirty();
            assert!(!board.nvram_dirty());
        }
    }
}

#[test]
fn loader_checks_latch_board_memory_submappers_and_unif_variants() {
    let rom = image(Mmc24Variant::Mmc4, 0);
    assert!(matches!(
        loader::load(&rom, &HardwareFields::default()),
        Err(LoadError::Geometry(GeometryError::PrgMemory {
            ram: 0,
            nvram: 0
        }))
    ));
    let mut rom = image(Mmc24Variant::Mmc2, 7);
    rom[8] = 0x10;
    assert!(matches!(
        loader::load(&rom, &HardwareFields::default()),
        Err(LoadError::UnsupportedSubmapper {
            mapper: 9,
            submapper: 1
        })
    ));

    for (name, ram_len, battery) in [
        (b"NES-PNROM\0".as_slice(), 0, false),
        (b"HVC-PEEOROM\0".as_slice(), 8192, false),
        (b"NES-FJROM\0".as_slice(), 8192, false),
        (b"NES-FKROM\0".as_slice(), 8192, true),
    ] {
        let mut unif = vec![0; 32];
        unif[..4].copy_from_slice(b"UNIF");
        for (tag, data) in [
            (b"MAPR", name),
            (b"PRG0", &rom[HEADER..HEADER + PRG_LEN]),
            (b"CHR0", &rom[HEADER + PRG_LEN..]),
        ] {
            unif.extend_from_slice(tag);
            unif.extend_from_slice(&u32::try_from(data.len()).unwrap().to_le_bytes());
            unif.extend_from_slice(data);
        }
        let board = board(&unif);
        assert_eq!(board.prg_ram_len(), ram_len);
        assert_eq!(board.battery(), battery);
    }
}

fn boot(variant: Mmc24Variant) -> System<Nes> {
    let mut rom = image(variant, 0x70);
    let mut program = Vec::new();
    for (addr, value) in [
        (0xa000u16, 5u8),
        (0xb000, 1),
        (0xc000, 2),
        (0xd000, 3),
        (0xe000, 4),
        (0x6000, 0xa5),
    ] {
        let [lo, hi] = addr.to_le_bytes();
        program.extend_from_slice(&[0xa9, value, 0x8d, lo, hi]);
    }
    for [hi, lo] in [[0x0f, 0xd8], [0x1f, 0xd8], [0x0f, 0xe8], [0x1f, 0xe8]] {
        program.extend_from_slice(&[
            0xa9, hi, 0x8d, 6, 0x20, // LDA #hi / STA $2006
            0xa9, lo, 0x8d, 6, 0x20, // LDA #lo / STA $2006
            0xad, 7, 0x20, // LDA $2007
        ]);
    }
    // Leave a different RAM byte beyond the cut to exercise Slot rollback.
    program.extend_from_slice(&[0xa9, 0x5a, 0x8d, 0, 0x60]);
    let pc = 0xe000 + u16::try_from(program.len()).unwrap();
    let [lo, hi] = pc.to_le_bytes();
    program.extend_from_slice(&[0x4c, lo, hi]);
    let start = HEADER + PRG_LEN - 0x2000;
    rom[start..start + program.len()].copy_from_slice(&program);
    rom[HEADER + PRG_LEN - 6..HEADER + PRG_LEN].copy_from_slice(&[0, 0xe0, 0, 0xe0, 0, 0xe0]);
    let mut system = System::nes_power_on_ines(NesConfig::ntsc(), &rom, INSTANCE).unwrap();
    // Allow the short fixture to write PPUADDR immediately after reset.
    tamper(&mut system, |m| m.ppu.state.flags &= !top_ppu::FLAG_WARM_UP);
    system
}

fn run(machine: &mut System<Nes>, target: Time) {
    assert_eq!(
        machine.nes_run_until_video(&mut Play, target, &mut ()),
        RunOutcome::Reached(target)
    );
}

fn mid_latch_cut(machine: &mut System<Nes>, latch_fe: [bool; 2]) -> Time {
    for cycle in 1..128 {
        let cut = Time::nes(cycle * NesTimebase::NTSC_CPU_TICKS);
        run(machine, cut);
        if machine.machine().cart.save_state().mmc24.latch_fe == latch_fe {
            assert_eq!(machine.peek_ppu(0), 1 + u8::from(latch_fe[0]));
            assert_eq!(machine.peek_ppu(0x1000), 3 + u8::from(latch_fe[1]));
            assert_eq!(machine.peek_cpu(0x6000), 0xa5);
            return cut;
        }
    }
    panic!("CPU did not reach tile-latch state {latch_fe:?}");
}

#[derive(Clone, Copy)]
enum SnapshotForm {
    File,
    Positional,
    Slot,
}

fn restore(machine: &mut System<Nes>, variant: Mmc24Variant, form: SnapshotForm, target: Time) {
    match form {
        SnapshotForm::File => {
            let mut tools = machine.nes_file_tools().unwrap();
            let mut bytes = vec![0; tools.size_bound()];
            let len = machine.nes_save_file(&mut bytes, &mut tools).unwrap();
            let mut restored = boot(variant);
            restored.nes_load_file(&bytes[..len], &mut tools).unwrap();
            *machine = restored;
        }
        SnapshotForm::Positional => {
            let mut scratch = machine.state_scratch();
            let mut bytes = vec![0; machine.nes_positional_len()];
            machine.nes_encode(&mut bytes, &mut scratch).unwrap();
            let mut restored = boot(variant);
            restored.nes_decode(&bytes, &mut scratch).unwrap();
            *machine = restored;
        }
        SnapshotForm::Slot => {
            let mut slot = machine.slot();
            machine.save(&mut slot).unwrap();
            run(machine, target);
            assert_eq!(machine.peek_cpu(0x6000), 0x5a);
            machine.load(&mut slot).unwrap();
        }
    }
}

fn digest(machine: &mut System<Nes>) -> StateHash {
    let (mut scratch, mut cache) = machine.hash_tools();
    machine.state_hash(&mut scratch, &mut cache).unwrap()
}

#[test]
fn split_and_restored_continuations_match_across_both_tile_latches() {
    let target = Time::nes(384 * NesTimebase::NTSC_CPU_TICKS);
    for variant in [Mmc24Variant::Mmc2, Mmc24Variant::Mmc4] {
        let mut continuous = boot(variant);
        run(&mut continuous, target);
        assert_eq!(continuous.peek_ppu(0), 2);
        assert_eq!(continuous.peek_ppu(0x1000), 4);
        assert_eq!(continuous.peek_cpu(0x6000), 0x5a);
        let expected = digest(&mut continuous);

        for latch_fe in [[false, true], [true, false]] {
            for form in [
                SnapshotForm::File,
                SnapshotForm::Positional,
                SnapshotForm::Slot,
            ] {
                let mut restored = boot(variant);
                let cut = mid_latch_cut(&mut restored, latch_fe);
                let before = digest(&mut restored);
                restore(&mut restored, variant, form, target);
                assert_eq!(restored.cut(), cut);
                assert_eq!(restored.peek_ppu(0), 1 + u8::from(latch_fe[0]));
                assert_eq!(restored.peek_ppu(0x1000), 3 + u8::from(latch_fe[1]));
                assert_eq!(restored.peek_cpu(0x6000), 0xa5);
                assert_eq!(digest(&mut restored), before);
                run(&mut restored, target);
                assert_eq!(digest(&mut restored), expected);
            }
        }
    }
}

#[test]
fn invalid_nesc_scalars_are_rejected_atomically() {
    let variant = Mmc24Variant::Mmc4;
    let mut source = boot(variant);
    mid_latch_cut(&mut source, [false, true]);
    let mut tools = source.nes_file_tools().unwrap();
    let mut portable = vec![0; tools.size_bound()];
    let len = source.nes_save_file(&mut portable, &mut tools).unwrap();
    portable.truncate(len);
    let frame = portable
        .windows(9)
        .position(|window| window == b"NESC\x03\x00\x00\x00\x01")
        .unwrap();
    let start = frame + 23;
    let end = start + NesCartState::FILE_LEN;
    let mut positional = vec![0; source.nes_positional_len()];
    let mut scratch = source.state_scratch();
    source.nes_encode(&mut positional, &mut scratch).unwrap();
    let positional_header_len = 4 + 2 + 4 + 4 + 8 + 16 + 1 + 8;
    let cart_offset = positional_header_len + NesScalars::CART_OFFSET;

    let mut target = boot(variant);
    let before = digest(&mut target);
    let scalar_error = file::Error::Scalar(StateError::InvalidScalar);
    let payload_error = file::Error::Payload(
        file::Key {
            tag: *b"NESC",
            path: [3, 0, 0, 0],
            kind: 1,
        },
        StateError::InvalidScalar,
    );
    for (file_offset, positional_offset, bad, error) in [
        (7, 0, 0xff, scalar_error),  // Unknown cartridge kind.
        (299, 54, 8, scalar_error),  // Valid register value beyond this PRG chip.
        (307, 55, 16, scalar_error), // Valid register value beyond this CHR chip.
        (318, 59, 2, payload_error), // Invalid tile latch encoding.
        (327, 61, 2, scalar_error),  // Unsupported four-screen mirroring.
    ] {
        let mut corrupt_file = portable.clone();
        corrupt_file[start + file_offset] = bad;
        let checksum = xxh64(0, &corrupt_file[frame..end]);
        corrupt_file[end..end + 8].copy_from_slice(&checksum.to_be_bytes());
        assert_eq!(target.nes_load_file(&corrupt_file, &mut tools), Err(error));
        let mut modified_stream = positional.clone();
        modified_stream[cart_offset + positional_offset] = bad;
        assert_eq!(
            target.nes_decode(&modified_stream, &mut scratch),
            Err(StateError::InvalidScalar)
        );
        assert_eq!(target.cut(), Time::nes(0));
        assert_eq!(digest(&mut target), before);
    }
    target.nes_load_file(&portable, &mut tools).unwrap();
    assert_eq!(digest(&mut target), digest(&mut source));
}
