// SPDX-License-Identifier: MPL-2.0

use alloc::{vec, vec::Vec};
use core::num::NonZeroU64;
use top_cart::nes::{
    container::HardwareFields,
    loader::{self, GeometryError, Inference, Load, LoadError, Provenance},
};
use top_state::{Pod, Put, StateError, StateHash, file, xxh64};
use top_time::NesTimebase;

use super::{
    CpuReadResult, Mirroring, Nes, NesBoardTrait, NesCartState, NesConfig, Vrc24Board,
    state::NesScalars,
};
use super::{prelude::*, tests::tamper};
use crate::{Play, RunOutcome, System, Time};

const M2: u64 = NesTimebase::NTSC_CPU_TICKS;
const INSTANCE: NonZeroU64 = NonZeroU64::MIN;
const HEADER: usize = 16;
const PRG_BANK: usize = 0x2000;
const CHR_BANK: usize = 0x400;
const CIRAM: [u8; 2048] = [0; 2048];

fn image(mapper: u8, submapper: u8, chr_units: u8) -> Vec<u8> {
    let chr_start = HEADER + PRG_BANK * 32;
    let mut image = vec![0; chr_start + usize::from(chr_units) * 8 * CHR_BANK];
    image[..4].copy_from_slice(b"NES\x1a");
    image[4] = 16;
    image[5] = chr_units;
    image[6] = mapper << 4;
    image[7] = (mapper & 0xf0) | 8;
    image[8] = submapper << 4;
    image[11] = if chr_units == 0 { 7 } else { 0 };
    for (bank, bytes) in (0u8..32).zip(image[HEADER..chr_start].chunks_exact_mut(PRG_BANK)) {
        bytes.fill(bank);
    }
    for (bank, bytes) in (0u16..).zip(image[chr_start..].chunks_exact_mut(CHR_BANK)) {
        bytes[..2].copy_from_slice(&bank.to_le_bytes());
    }
    image
}

fn board(rom: &[u8]) -> Vrc24Board {
    let Load::Cartridge(cart) = loader::load(rom, &HardwareFields::default()).unwrap() else {
        panic!("fixture must resolve as a cartridge");
    };
    cart.to_vrc24().unwrap()
}

fn prg(board: &Vrc24Board, addr: u16) -> u8 {
    board.peek_cpu(addr, 0).resolve(0)
}

fn chr(board: &Vrc24Board, addr: u16) -> u16 {
    u16::from_le_bytes([
        board.peek_ppu(addr, &CIRAM),
        board.peek_ppu(addr + 1, &CIRAM),
    ])
}

#[test]
fn explicit_pcb_wiring_selects_each_chr_register() {
    for (mapper, submapper, a0, a1) in [
        (21, 1, 0x02, 0x04),
        (21, 2, 0x40, 0x80),
        (22, 0, 0x02, 0x01),
        (23, 1, 0x01, 0x02),
        (23, 2, 0x04, 0x08),
        (23, 3, 0x01, 0x02),
        (25, 1, 0x02, 0x01),
        (25, 2, 0x08, 0x04),
        (25, 3, 0x02, 0x01),
    ] {
        let vrc2 = mapper == 22 || submapper == 3;
        let mut board = board(&image(mapper, submapper, if vrc2 { 16 } else { 64 }));
        for group in 0..4 {
            let base = 0xb000 + (group << 12);
            board.write_cpu(base, 0x05 + u8::try_from(group).unwrap(), 0);
            board.write_cpu(base | a0, 0x10, 0);
            board.write_cpu(base | a1, 0x0b, 0);
            board.write_cpu(base | a0 | a1, 0x12, 0);
            let high = if vrc2 { 0 } else { 256 };
            let first = high + 5 + group;
            let second = high + 0x2b;
            let raw = board.save_state().chr_banks;
            let index = usize::from(group) * 2;
            assert_eq!(raw[index..index + 2], [first, second]);
            let shift = u8::from(mapper == 22);
            assert_eq!(
                chr(&board, group * 0x800),
                first >> shift,
                "{mapper}.{submapper}"
            );
            assert_eq!(
                chr(&board, group * 0x800 + 0x400),
                second >> shift,
                "{mapper}.{submapper}"
            );
        }
    }
}

#[test]
fn legacy_pin_pairs_are_ored_and_labelled_inferred() {
    for (mapper, a0, a1) in [
        (21, [0x02, 0x40], [0x04, 0x80]),
        (23, [0x01, 0x04], [0x02, 0x08]),
        (25, [0x02, 0x08], [0x01, 0x04]),
    ] {
        let rom = image(mapper, 0, 64);
        let Load::Cartridge(cart) = loader::load(&rom, &HardwareFields::default()).unwrap() else {
            panic!("fixture must resolve as a cartridge");
        };
        assert_eq!(
            cart.board.submapper.provenance,
            Provenance::Inferred(Inference::SubmapperZero)
        );
        let mut board = cart.to_vrc24().unwrap();
        board.write_cpu(0xb000, 3, 0);
        for (low, high) in [
            (a0[0], a1[1]),
            (a0[1], a1[0]),
            (a0[0] | a0[1], a1[0] | a1[1]),
        ] {
            board.write_cpu(0xb000 | low, 0x10, 0);
            board.write_cpu(0xb000 | high, 0x0b, 0);
            board.write_cpu(0xb000 | low | high, 0x13, 0);
            assert_eq!(chr(&board, 0), 0x103);
            assert_eq!(chr(&board, 0x400), 0x13b);
            board.write_cpu(0xb000 | low, 0, 0);
            board.write_cpu(0xb000 | low | high, 0, 0);
        }
    }
}

#[test]
fn vrc2_microwire_drives_only_d0_and_only_without_wram() {
    for (mapper, submapper) in [(22, 0), (23, 3), (25, 3)] {
        let mut rom = image(mapper, submapper, 1);
        let mut chip = board(&rom);
        assert_eq!(chip.peek_cpu(0x6000, 0xab).resolve(0xab), 0xaa);
        chip.write_cpu(0x6fff, 0x81, 0);
        assert_eq!(chip.peek_cpu(0x6000, 0xa8).resolve(0xa8), 0xa9);
        chip.write_cpu(0x7000, 0, 0);
        assert_eq!(chip.peek_cpu(0x6fff, 0).resolve(0), 1);
        assert_eq!(chip.peek_cpu(0x7000, 0), CpuReadResult::OpenBus);
        for addr in 0x9000..=0x9003 {
            chip.write_cpu(addr, 3, 0);
            assert_eq!(chip.mirroring(), Mirroring::Horizontal);
            chip.write_cpu(addr, 2, 0);
            assert_eq!(chip.mirroring(), Mirroring::Vertical);
        }
        chip.write_cpu(0x8000, 7, 0);
        assert_eq!([prg(&chip, 0x8000), prg(&chip, 0xc000)], [7, 30]);
        let before = chip.save_state();
        for addr in 0xf000..=0xf003 {
            chip.write_cpu(addr, 0xff, 0);
        }
        chip.tick_m2(1);
        chip.reset_m2_only();
        assert_eq!(chip.save_state(), before);
        assert!(!chip.irq_asserted());

        rom[10] = 7; // 8 KiB volatile WRAM.
        let mut with_ram = board(&rom);
        with_ram.write_cpu(0x6000, 0xa6, 0);
        with_ram.write_cpu(0x7000, 0x5b, 0);
        assert_eq!(prg(&with_ram, 0x6000), 0xa6);
        assert_eq!(prg(&with_ram, 0x7000), 0x5b);
        assert_eq!(with_ram.save_state().microwire, 0);
    }
}

#[test]
fn vrc4_prg_swap_wram_gate_trainer_and_battery() {
    let mut rom = image(21, 1, 1);
    rom[6] |= 6; // Trainer and battery-backed RAM.
    rom[10] = 0x50; // 2 KiB NVRAM mirrored through the aperture.
    drop(rom.splice(HEADER..HEADER, [0x6a; 512]));
    let mut board = board(&rom);
    assert_eq!(prg(&board, 0x7000), 0x6a);
    assert_eq!(prg(&board, 0x71ff), 0x6a);
    assert_eq!(prg(&board, 0x7200), 0);
    assert!(!board.nvram_dirty());

    board.write_cpu(0x8006, 0xe7, 0);
    board.write_cpu(0xa002, 9, 0);
    let prg_windows = |chip: &Vrc24Board| [0x8000, 0xa000, 0xc000, 0xe000].map(|a| prg(chip, a));
    assert_eq!(prg_windows(&board), [7, 9, 30, 31]);
    board.write_cpu(0x9004, 2, 0);
    assert_eq!(prg_windows(&board), [30, 9, 7, 31]);
    assert_eq!(board.peek_cpu(0x7000, 0), CpuReadResult::OpenBus);
    board.write_cpu(0x7000, 0xa7, 0);
    assert!(!board.nvram_dirty());
    board.write_cpu(0x9006, 3, 0);
    assert_eq!(prg(&board, 0x7000), 0x6a);
    board.write_cpu(0x7000, 0xa7, 0);
    assert!(board.nvram_dirty());
    board.clear_nvram_dirty();
    let before = board.save_state();
    board.reset_m2_only();
    assert_eq!(board.save_state(), before);
    assert_eq!(prg(&board, 0x7000), 0xa7);
    assert!(!board.nvram_dirty());
}

#[test]
fn vrc4_mirroring_routes_each_ciram_page() {
    let mut board = board(&image(23, 1, 1));
    let mut ciram = CIRAM;
    ciram[0] = 0x54;
    ciram[0x400] = 0xab;
    for (mode, mirroring, pages) in [
        (0, Mirroring::Vertical, [0x54, 0xab, 0x54, 0xab]),
        (1, Mirroring::Horizontal, [0x54, 0x54, 0xab, 0xab]),
        (2, Mirroring::OneScreenLow, [0x54; 4]),
        (3, Mirroring::OneScreenHigh, [0xab; 4]),
    ] {
        board.write_cpu(0x9001, 0x80 | mode, 0);
        assert_eq!(board.mirroring(), mirroring);
        assert_eq!(
            [0x2000, 0x2400, 0x2800, 0x2c00].map(|a| board.peek_ppu(a, &ciram)),
            pages
        );
    }
}

fn arm(board: &mut impl NesBoardTrait, reload: u8, control: u8) {
    // Mapper 23.1 has CPU A0/A1 wired directly to chip A0/A1.
    board.write_cpu(0xf000, reload & 0x0f, 0);
    board.write_cpu(0xf001, reload >> 4, 0);
    board.write_cpu(0xf002, control, 0);
}

#[test]
fn scanline_irq_carries_exact_114_114_113_m2_cadence() {
    let mut board = board(&image(23, 1, 1));
    arm(&mut board, 0xff, 3);
    assert_eq!(board.save_state().irq_prescaler, 341);
    for m2 in 1..=341 {
        board.tick_m2(m2);
        let expected = match m2 {
            114 => Some(340),
            228 => Some(339),
            341 => Some(341),
            _ => None,
        };
        assert_eq!(board.irq_asserted(), expected.is_some(), "M2 {m2}");
        if let Some(remainder) = expected {
            assert_eq!(board.save_state().irq_prescaler, remainder);
            assert_eq!(board.save_state().irq_counter, 0xff);
            board.write_cpu(0xf003, 0xff, m2);
            assert!(!board.irq_asserted());
            assert_eq!(board.save_state().irq_prescaler, remainder);
        }
    }
}

#[test]
fn cycle_irq_control_reload_ack_and_m2_pause() {
    let mut board = board(&image(23, 1, 1));
    arm(&mut board, 0xfe, 7);
    board.tick_m2(1);
    assert_eq!(board.save_state().irq_counter, 0xff);
    assert!(!board.irq_asserted());
    board.tick_m2(2);
    assert!(board.irq_asserted());
    assert_eq!(board.save_state().irq_counter, 0xfe);
    assert_eq!(board.save_state().irq_prescaler, 341);
    let before = board.save_state();
    assert_eq!(board.peek_cpu(0xf003, 0), CpuReadResult::Driven(31));
    assert_eq!(chr(&board, 0), 0);
    board.reset_m2_only();
    assert_eq!(board.save_state(), before);

    board.write_cpu(0xf003, 0, 2);
    assert!(!board.irq_asserted());
    board.tick_m2(3);
    board.tick_m2(4);
    assert!(board.irq_asserted());
    board.write_cpu(0xf002, 5, 4); // A=1, E=0, M=1.
    assert!(!board.irq_asserted());
    board.tick_m2(5);
    assert_eq!(board.save_state().irq_counter, 0xfe);
    board.write_cpu(0xf003, 0, 5); // E follows A without a reload.
    board.write_cpu(0xf000, 0x0c, 5);
    board.tick_m2(6);
    assert_eq!(board.save_state().irq_counter, 0xff);
    board.tick_m2(7);
    assert!(board.irq_asserted());
    assert_eq!(board.save_state().irq_counter, 0xfc);

    arm(&mut board, 0xff, 6); // E=1, A=0, M=1.
    assert!(!board.irq_asserted());
    board.tick_m2(8);
    assert!(board.irq_asserted());
    board.write_cpu(0xf003, 0, 8);
    board.tick_m2(9);
    assert!(!board.irq_asserted());
    assert_eq!(board.save_state().irq_control, 4);
}

#[test]
fn irq_ack_witness_at_t_minus_one_t_and_t_plus_one() {
    // ADR-0029 witness row 10. Phase 3 clocks M2, Phase 4 applies the CPU
    // write in the same witness cycle, then the next CPU sample sees the line.
    for (control, t) in [(2, 114), (6, 1)] {
        for (register, value) in [(0xf002, control & !2), (0xf003, 0)] {
            for ack_at in [t - 1, t, t + 1] {
                let mut board = board(&image(23, 1, 1));
                arm(&mut board, 0xff, control);
                for m2 in 0..=t + 1 {
                    if m2 != 0 {
                        board.tick_m2(m2);
                    }
                    if m2 == t {
                        assert_eq!(board.irq_asserted(), ack_at >= t);
                    }
                    if m2 == ack_at {
                        board.write_cpu(register, value, m2);
                        assert!(!board.irq_asserted());
                    }
                    if m2 == t {
                        assert_eq!(board.irq_asserted(), ack_at > t);
                    }
                }
            }
        }
    }
}

fn boot() -> System<Nes> {
    let mut rom = image(23, 1, 0);
    rom[6] |= 2;
    rom[10] = 0x70;
    let fixed = HEADER + PRG_BANK * 31;
    let code = [0x58, 0x4c, 0x01, 0xe0]; // CLI; JMP $E001.
    rom[fixed..fixed + code.len()].copy_from_slice(&code);
    let irq = [0xe6, 0x10, 0x8d, 0x03, 0xf0, 0x40]; // INC $10; STA $F003; RTI.
    rom[fixed + 0x10..fixed + 0x10 + irq.len()].copy_from_slice(&irq);
    let vectors = rom.len() - 6;
    rom[vectors..].copy_from_slice(&[0, 0xe0, 0, 0xe0, 0x10, 0xe0]);
    System::nes_power_on_ines(NesConfig::ntsc(), &rom, INSTANCE).unwrap()
}

fn run(machine: &mut System<Nes>, edge: u64) {
    let target = Time::nes(edge);
    assert_eq!(
        machine.nes_run_until_video(&mut Play, target, &mut ()),
        RunOutcome::Reached(target)
    );
}

#[test]
fn console_samples_vrc4_irq_and_writes_acknowledge() {
    let mut system = boot();
    tamper(&mut system, |m| arm(&mut m.cart, 0xff, 2));
    run(&mut system, 114 * M2);
    assert!(!system.machine().sample_lines().irq_low);
    run(&mut system, 114 * M2 + 1);
    assert!(system.machine().sample_lines().irq_low);
    run(&mut system, 160 * M2);
    assert_eq!(system.peek_cpu(0x10), 1);
    assert!(!system.machine().sample_lines().irq_low);
    run(&mut system, 400 * M2);
    assert_eq!(system.peek_cpu(0x10), 1);
}

fn start() -> System<Nes> {
    let mut machine = boot();
    tamper(&mut machine, |m| {
        let cart = &mut m.cart;
        arm(cart, 0xfe, 3);
        cart.write_cpu(0x8000, 7, 0);
        cart.write_cpu(0x6000, 0xa9, 0);
        cart.write_cpu(0xb000, 3, 0);
        cart.write_ppu(0, 0x97, &mut [0; 2048], 0);
    });
    machine
}

fn assert_restored(machine: &mut System<Nes>, expected: StateHash) {
    assert_eq!(machine.peek_cpu(0x8000), 7);
    assert_eq!(machine.peek_cpu(0x6000), 0xa9);
    assert_eq!(machine.peek_ppu(0), 0x97);
    run(machine, 900 * M2);
    let (mut scratch, mut cache) = machine.hash_tools();
    assert_eq!(
        machine.state_hash(&mut scratch, &mut cache).unwrap(),
        expected
    );
}

#[test]
fn all_snapshot_forms_match_uninterrupted_run_from_mid_prescaler_cuts() {
    let mut uninterrupted = start();
    run(&mut uninterrupted, 900 * M2);
    let (mut hash_scratch, mut cache) = uninterrupted.hash_tools();
    let digest = uninterrupted
        .state_hash(&mut hash_scratch, &mut cache)
        .unwrap();

    for edge in [57 * M2 + 9, 114 * M2 + 1, 227 * M2 + 13, 228 * M2 + 1] {
        let mut source = start();
        run(&mut source, edge);
        let before = source.machine().cart.save_state();
        let mut tools = source.nes_file_tools().unwrap();
        let mut portable = vec![0; tools.size_bound()];
        let len = source.nes_save_file(&mut portable, &mut tools).unwrap();
        let mut restored = boot();
        restored
            .nes_load_file(&portable[..len], &mut tools)
            .unwrap();
        assert_eq!(restored.machine().cart.save_state(), before);
        assert_restored(&mut restored, digest);

        let mut scratch = source.state_scratch();
        let mut positional = vec![0; source.nes_positional_len()];
        source.nes_encode(&mut positional, &mut scratch).unwrap();
        let mut restored = boot();
        restored.nes_decode(&positional, &mut scratch).unwrap();
        assert_eq!(restored.machine().cart.save_state(), before);
        assert_restored(&mut restored, digest);

        let mut slot = source.slot();
        source.save(&mut slot).unwrap();
        run(&mut source, edge + 251 * M2);
        tamper(&mut source, |m| {
            let cart = &mut m.cart;
            cart.write_cpu(0x8000, 1, 0);
            cart.write_cpu(0x6000, 0, 0);
            cart.write_ppu(0, 0, &mut [0; 2048], 0);
        });
        source.load(&mut slot).unwrap();
        assert_eq!(source.machine().cart.save_state(), before);
        assert_restored(&mut source, digest);
    }
}

struct Bytes(Vec<u8>);

impl Put for Bytes {
    fn put(&mut self, data: &[u8]) {
        self.0.extend_from_slice(data);
    }
}

#[test]
fn invalid_nesc_scalars_are_rejected_atomically() {
    let mut source = start();
    run(&mut source, 57 * M2 + 9);
    let mut tools = source.nes_file_tools().unwrap();
    let mut portable = vec![0; tools.size_bound()];
    let len = source.nes_save_file(&mut portable, &mut tools).unwrap();
    portable.truncate(len);
    let frame = portable
        .windows(9)
        .position(|w| w == b"NESC\x03\x00\x00\x00\x01")
        .unwrap();
    let start = frame + 23;
    let end = start + NesCartState::FILE_LEN;
    let mut positional = vec![0; source.nes_positional_len()];
    let mut scratch = source.state_scratch();
    source.nes_encode(&mut positional, &mut scratch).unwrap();
    let header = 4 + 2 + 4 + 4 + 8 + 16 + 1 + 8;
    let offset = header + NesScalars::CART_OFFSET;

    let mut target = boot();
    let (mut hash_scratch, mut cache) = target.hash_tools();
    let before = target.state_hash(&mut hash_scratch, &mut cache).unwrap();
    let valid = source.machine().cart.save_state();
    let mut wrong_board = NesCartState::cold_nrom();
    wrong_board.kind = 1;
    let mut bad_divider = valid;
    bad_divider.vrc24.irq_prescaler = 342;
    let mut absent_latch = valid;
    absent_latch.vrc24.microwire = 1;
    for bad in [wrong_board, bad_divider, absent_latch] {
        let mut raw = Bytes(Vec::new());
        bad.put_file(&mut raw);
        portable[start..end].copy_from_slice(&raw.0);
        let checksum = xxh64(0, &portable[frame..end]);
        portable[end..end + 8].copy_from_slice(&checksum.to_be_bytes());
        assert_eq!(
            target.nes_load_file(&portable, &mut tools),
            Err(file::Error::Scalar(StateError::InvalidScalar))
        );

        raw.0.clear();
        bad.put(&mut raw);
        positional[offset..offset + NesCartState::WIRE_LEN].copy_from_slice(&raw.0);
        assert_eq!(
            target.nes_decode(&positional, &mut scratch),
            Err(StateError::InvalidScalar)
        );
        assert_eq!(target.cut(), Time::nes(0));
        assert_eq!(
            target.state_hash(&mut hash_scratch, &mut cache).unwrap(),
            before
        );
    }
}

#[test]
fn rejects_geometry_without_defined_vrc24_wiring() {
    let rom = image(23, 1, 1);
    for (fields, error) in [
        (
            HardwareFields {
                prg_ram_bytes: Some(4096),
                prg_nvram_bytes: Some(4096),
                ..HardwareFields::default()
            },
            GeometryError::PrgMemory {
                ram: 4096,
                nvram: 4096,
            },
        ),
        (
            HardwareFields {
                bus_conflicts: Some(true),
                ..HardwareFields::default()
            },
            GeometryError::BusConflicts,
        ),
    ] {
        assert_eq!(loader::load(&rom, &fields), Err(LoadError::Geometry(error)));
    }
}

#[test]
fn legacy_battery_hint_resolves_the_same_ram_as_the_board() {
    let mut rom = image(25, 0, 1);
    rom[6] |= 2;
    rom[7] &= 0xf0;
    for size_hint in [0, 1] {
        rom[8] = size_hint;
        let Load::Cartridge(cart) = loader::load(&rom, &HardwareFields::default()).unwrap() else {
            panic!("fixture must resolve as a cartridge");
        };
        assert_eq!(cart.board.prg_ram_bytes.value, 0);
        assert_eq!(cart.board.prg_nvram_bytes.value, PRG_BANK);
        assert!(cart.battery_ram().is_some());
        let mut board = cart.to_vrc24().unwrap();
        assert_eq!(board.prg_ram_len(), PRG_BANK);
        board.write_cpu(0x6000, 2, 0);
        assert!(board.nvram_dirty());
    }
}

#[test]
fn unif_override_mounts_split_rom_chips_in_chunk_index_order() {
    let mut rom = vec![0; 32];
    rom[..4].copy_from_slice(b"UNIF");
    rom[4] = 7;
    for (tag, bytes) in [
        (b"MAPR", &b"SYNTHETIC\0"[..]),
        (b"PRGF", &[0x5f; PRG_BANK * 2][..]),
        (b"PRG0", &[0x50; PRG_BANK * 2][..]),
    ] {
        rom.extend_from_slice(tag);
        rom.extend_from_slice(&u32::try_from(bytes.len()).unwrap().to_le_bytes());
        rom.extend_from_slice(bytes);
    }
    let fields = HardwareFields {
        mapper: Some(23),
        submapper: Some(1),
        ..HardwareFields::default()
    };
    let Load::Cartridge(cart) = loader::load(&rom, &fields).unwrap() else {
        panic!("fixture must resolve as a cartridge");
    };
    let board = cart.to_vrc24().unwrap();
    assert_eq!(prg(&board, 0x8000), 0x50);
    assert_eq!(prg(&board, 0xe000), 0x5f);
    assert_eq!(board.chr_ram_block().unwrap().len(), PRG_BANK);
}
