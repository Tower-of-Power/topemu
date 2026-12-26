// SPDX-License-Identifier: MPL-2.0
//! Synthetic mapper continuations and pin-level witnesses for ADR-0029 row 9.

use alloc::{vec, vec::Vec};
use core::num::NonZeroU64;

use top_cart::nes::{container::HardwareFields, loader};
use top_state::{Pod, StateError, file, xxh64};
use top_time::{NesTimingProfile, Time};

use super::{
    CpuReadResult, LoadError, Mirroring, Nes, NesBoard, NesBoardTrait, NesCartState, NesConfig,
    NesMachine, NesPowerOnError, state::NesScalars,
};
use super::{prelude::*, tests::tamper};
use crate::{Play, RunOutcome, System};

const HEADER: usize = 16;
const PRG: usize = 128 * 1024;
const CHR: usize = 64 * 1024;
const CIRAM: [u8; 2048] = [0; 2048];
const INSTANCE: NonZeroU64 = NonZeroU64::MIN;

fn image(mapper: u8, submapper: u8, chr_rom: bool, flags: u8) -> Vec<u8> {
    let chr = if chr_rom { CHR } else { 0 };
    let mut rom = vec![0; HEADER + PRG + chr];
    rom[..4].copy_from_slice(b"NES\x1a");
    rom[4] = 8;
    rom[5] = if chr_rom { 8 } else { 0 };
    rom[6] = (mapper << 4) | flags;
    rom[7] = (mapper & 0xf0) | 8;
    rom[8] = submapper << 4;
    rom[11] = if chr_rom { 0 } else { 7 };
    for (bank, bytes) in (0u8..=u8::MAX).zip(rom[HEADER..HEADER + PRG].chunks_exact_mut(8192)) {
        bytes.fill(bank);
    }
    for (bank, bytes) in (0u8..=u8::MAX).zip(rom[HEADER + PRG..].chunks_exact_mut(1024)) {
        bytes.fill(bank);
    }
    let fixed = HEADER + PRG - 8192;
    rom[fixed..fixed + 3].copy_from_slice(&[0x4c, 0x00, 0xe0]); // JMP $E000
    rom[HEADER + PRG - 6..HEADER + PRG].copy_from_slice(&[0, 0xe0, 0, 0xe0, 0, 0xe0]);
    rom
}

fn board(rom: &[u8]) -> NesBoard {
    let loader::Load::Cartridge(resolved) = loader::load(rom, &HardwareFields::default()).unwrap()
    else {
        panic!("expected cartridge");
    };
    NesBoard::from_resolved(&resolved).unwrap()
}

fn mmc3(submapper: u8) -> NesBoard {
    board(&image(4, submapper, true, 0))
}

fn write(cart: &mut NesBoard, addr: u16, value: u8) {
    cart.write_cpu(addr, value, 0);
}

fn clock(cart: &mut NesBoard) {
    cart.observe_ppu_addr(0x2000, 0);
    for edge in 1..=3 {
        cart.tick_m2(edge);
    }
    cart.observe_ppu_addr(0x3000, 3);
}

#[test]
fn standard_and_alternate_zero_reload_and_countdown() {
    for submapper in [0, 4] {
        let mut cart = mmc3(submapper);
        write(&mut cart, 0xe001, 0);
        clock(&mut cart);
        assert_eq!(cart.irq_asserted(), submapper == 0);

        write(&mut cart, 0xe000, 0);
        assert!(!cart.irq_asserted());
        write(&mut cart, 0xc001, 0);
        write(&mut cart, 0xe001, 0);
        assert!(!cart.irq_asserted());
        clock(&mut cart);
        assert!(cart.irq_asserted()); // Explicit zero reload on both revisions.

        write(&mut cart, 0xe000, 0);
        write(&mut cart, 0xe001, 0);
        clock(&mut cart);
        assert_eq!(cart.irq_asserted(), submapper == 0);

        write(&mut cart, 0xe000, 0);
        write(&mut cart, 0xc000, 2);
        write(&mut cart, 0xc001, 0);
        write(&mut cart, 0xe001, 0);
        for counter in [2, 1, 0] {
            clock(&mut cart);
            assert_eq!(cart.save_state().mmc3.irq_counter, counter);
            assert_eq!(cart.irq_asserted(), counter == 0);
        }
        let before = cart.save_state();
        cart.reset_m2_only();
        assert_eq!(cart.save_state(), before);
    }
}

fn cpu_write(machine: &mut NesMachine, addr: u16, value: u8) {
    machine.cpu_bus().1.write(addr, value);
}

fn set_ppu_address(machine: &mut NesMachine, addr: u16) {
    let [high, low] = addr.to_be_bytes();
    cpu_write(machine, 0x2006, high);
    cpu_write(machine, 0x2006, low);
}

fn ppu_dots(machine: &mut NesMachine, count: u8) {
    for _ in 0..count {
        let _ = machine.ppu.tick_dot_on_bus(
            NesTimingProfile::Ntsc,
            &mut machine.cart,
            machine.board.m2_cycle,
        );
    }
}

#[test]
fn witness_row_9_manual_ppu_addresses_at_two_three_and_four_m2_edges() {
    for edges in 2..=4 {
        let mut machine = NesMachine::cold_with_board(NesConfig::ntsc(), mmc3(0)).unwrap();
        machine.ppu.state.flags = 0;
        cpu_write(&mut machine, 0xc001, 0);
        cpu_write(&mut machine, 0xe001, 0);
        set_ppu_address(&mut machine, 0x2000);
        ppu_dots(&mut machine, 3);
        for edge in 1..=edges {
            machine.board.m2_cycle = edge;
            machine.cart.tick_m2(edge);
        }

        // Raw $3000 has A12 high even though CIRAM aliases it to $2000.
        set_ppu_address(&mut machine, 0x3000);
        ppu_dots(&mut machine, 2);
        assert!(!machine.sample_lines().irq_low);
        let before = machine.cart.save_state();
        let _ = machine.peek_ppu(0x3000);
        let _ = machine.peek_cpu(0x8000);
        assert_eq!(machine.cart.save_state(), before);
        ppu_dots(&mut machine, 1);
        assert_eq!(machine.sample_lines().irq_low, edges >= 3);

        cpu_write(&mut machine, 0xe000, 0);
        cpu_write(&mut machine, 0xe001, 0);
        for edge in edges + 1..=edges + 4 {
            machine.cart.tick_m2(edge);
        }
        set_ppu_address(&mut machine, 0x1000); // A12 stays high.
        ppu_dots(&mut machine, 3);
        assert!(!machine.sample_lines().irq_low);

        set_ppu_address(&mut machine, 0x0fff);
        ppu_dots(&mut machine, 3);
        for edge in edges + 5..=edges + 7 {
            machine.cart.tick_m2(edge);
        }
        cpu_write(&mut machine, 0x2007, 0); // Auto-increment raises A12.
        assert!(machine.sample_lines().irq_low);
    }
}

#[test]
fn mc_acc_clocks_falling_edges_one_and_nine_and_reload_resets_divider() {
    let mut cart = mmc3(3);
    write(&mut cart, 0xc000, 1);
    write(&mut cart, 0xc001, 0);
    write(&mut cart, 0xe001, 0);
    for pulse in 1..=9 {
        cart.observe_ppu_addr(0x1000, 0);
        assert!(!cart.irq_asserted(), "rising edge {pulse}");
        cart.observe_ppu_addr(0, 0);
        assert_eq!(cart.save_state().mmc3.irq_counter, u8::from(pulse < 9));
        assert_eq!(cart.irq_asserted(), pulse == 9, "falling edge {pulse}");
    }
    write(&mut cart, 0xe000, 0);
    write(&mut cart, 0xc000, 0);
    write(&mut cart, 0xc001, 0);
    write(&mut cart, 0xe001, 0);
    cart.observe_ppu_addr(0x1000, 0);
    cart.observe_ppu_addr(0, 0);
    assert!(cart.irq_asserted());
}

#[test]
fn mmc6_ram_protection_trainer_mirrors_and_battery() {
    let mut rom = image(4, 1, true, 6);
    rom[10] = 0x40; // 1 KiB of PRG-NVRAM.
    drop(rom.splice(HEADER..HEADER, [0x6a; 512]));
    let mut cart = board(&rom);
    let read = |cart: &NesBoard, addr| cart.peek_cpu(addr, 0xd5).resolve(0xd5);
    assert_eq!(cart.prg_ram_len(), 1024);
    assert!(cart.battery());
    assert!(!cart.nvram_dirty());

    write(&mut cart, 0xa001, 0x30); // Low read and write, high disabled.
    assert_eq!(read(&cart, 0x7000), 0xd5); // Master off.
    write(&mut cart, 0x8000, 0x20);
    assert_eq!(read(&cart, 0x6000), 0xd5);
    assert_eq!(read(&cart, 0x7000), 0x6a);
    assert_eq!(read(&cart, 0x7dff), 0x6a);
    assert_eq!(read(&cart, 0x7200), 0xd5); // One half disabled: open bus (U-1142).
    write(&mut cart, 0x7c00, 0xa1);
    write(&mut cart, 0x7200, 0xa2);
    assert!(cart.nvram_dirty());
    assert_eq!(read(&cart, 0x7000), 0xa1);
    cart.clear_nvram_dirty();

    write(&mut cart, 0xa001, 0xb0); // Both readable, high write-protected.
    assert_eq!(read(&cart, 0x7200), 0);
    write(&mut cart, 0x7200, 0xa2);
    assert!(!cart.nvram_dirty());
    write(&mut cart, 0xa001, 0xd0); // High read/write; low write bit alone.
    write(&mut cart, 0x7000, 0xa3);
    write(&mut cart, 0x7e00, 0xb2);
    assert_eq!(read(&cart, 0x7000), 0xd5);
    assert_eq!(read(&cart, 0x7200), 0xb2);
    write(&mut cart, 0x8000, 0);
    write(&mut cart, 0x7200, 0xa2);
    assert_eq!(read(&cart, 0x7200), 0xd5);
    write(&mut cart, 0x8000, 0x20);
    assert_eq!(read(&cart, 0x7200), 0xb2); // Protection retained.
    write(&mut cart, 0xa001, 0x30);
    assert_eq!(read(&cart, 0x7000), 0xa1);
    write(&mut cart, 0xa001, 0x50); // Neither half readable.
    assert_eq!(read(&cart, 0x7000), 0xd5);
    assert_eq!(read(&cart, 0x7200), 0xd5);
}

#[test]
fn mmc3_bank_modes_and_standard_ram_protection() {
    let mut rom = image(4, 0, true, 2);
    rom[10] = 0x70;
    let mut cart = board(&rom);
    write(&mut cart, 0x8000, 6);
    write(&mut cart, 0x8001, 0x45);
    write(&mut cart, 0x8000, 7);
    write(&mut cart, 0x8001, 8);
    assert_eq!(cart.peek_cpu(0x8003, 0), CpuReadResult::Driven(5));
    assert_eq!(cart.peek_cpu(0xa003, 0), CpuReadResult::Driven(8));
    write(&mut cart, 0x8000, 0xc0);
    write(&mut cart, 0x8001, 0x0b);
    assert_eq!(cart.peek_cpu(0x8003, 0), CpuReadResult::Driven(14));
    assert_eq!(cart.peek_cpu(0xc003, 0), CpuReadResult::Driven(5));
    assert_eq!(cart.peek_ppu(0x1000, &CIRAM), 10);
    assert_eq!(cart.peek_ppu(0x1400, &CIRAM), 11);
    write(&mut cart, 0xa000, 0);
    assert_eq!(cart.mirroring(), Mirroring::Vertical);
    write(&mut cart, 0xa000, 1);
    assert_eq!(cart.mirroring(), Mirroring::Horizontal);

    write(&mut cart, 0x6000, 0xca);
    assert_eq!(cart.peek_cpu(0x6000, 0), CpuReadResult::OpenBus);
    write(&mut cart, 0xa001, 0x80);
    assert_eq!(cart.peek_cpu(0x6000, 0), CpuReadResult::Driven(0));
    write(&mut cart, 0x6000, 0xca);
    assert!(cart.nvram_dirty());
    cart.clear_nvram_dirty();
    write(&mut cart, 0xa001, 0xc0);
    write(&mut cart, 0x6000, 0xfe);
    assert_eq!(cart.peek_cpu(0x6000, 0), CpuReadResult::Driven(0xca));
    assert!(!cart.nvram_dirty());
}

#[test]
fn mapper_206_fixed_windows_and_strict_decode() {
    let mut cart = board(&image(206, 0, true, 1));
    write(&mut cart, 0x9ffe, 0xc6);
    write(&mut cart, 0x9fff, 0xfd);
    assert_eq!(cart.peek_cpu(0x8003, 0), CpuReadResult::Driven(13));
    assert_eq!(cart.peek_cpu(0xc003, 0), CpuReadResult::Driven(14));
    assert_eq!(cart.peek_cpu(0xe003, 0), CpuReadResult::Driven(15));
    write(&mut cart, 0x8000, 0xc0);
    write(&mut cart, 0x8001, 0xff);
    assert_eq!(cart.peek_ppu(0, &CIRAM), 62);
    assert_eq!(cart.peek_ppu(0x400, &CIRAM), 63);
    assert_eq!(cart.peek_ppu(0x1000, &CIRAM), 0);
    let state = cart.save_state();
    for addr in [0xa000, 0xa001, 0xbfff, 0xc000, 0xc001, 0xe001, 0xffff] {
        write(&mut cart, addr, 1);
    }
    clock(&mut cart);
    assert_eq!(cart.save_state(), state);
    assert_eq!(cart.mirroring(), Mirroring::Vertical);
    assert_eq!(cart.peek_cpu(0x6000, 0), CpuReadResult::OpenBus);
    assert!(cart.prg_ram_block().is_none());
    assert!(!cart.irq_asserted());
}

/// Mapper 206 image with the first 32 KiB of PRG-ROM only.
fn image_206_32k(submapper: u8) -> Vec<u8> {
    let mut rom = image(206, submapper, true, 1);
    rom[4] = 2;
    drop(rom.drain(HEADER + 32 * 1024..HEADER + PRG));
    rom
}

fn prg_pages(cart: &NesBoard) -> [CpuReadResult; 4] {
    [0x8003, 0xa003, 0xc003, 0xe003].map(|addr| cart.peek_cpu(addr, 0))
}

#[test]
fn mapper_206_submapper_1_does_not_bank_prg_rom() {
    let direct = [0, 1, 2, 3].map(CpuReadResult::Driven);
    let mut cart = board(&image_206_32k(1));
    let mut banked = board(&image_206_32k(0));
    assert_eq!(prg_pages(&cart), direct);
    for (register, value) in [(6, 3), (7, 0), (2, 5), (0, 9)] {
        for target in [&mut cart, &mut banked] {
            write(target, 0x8000, register);
            write(target, 0x8001, value);
        }
    }
    assert_eq!(prg_pages(&cart), direct);
    assert_eq!(prg_pages(&banked), [3, 0, 2, 3].map(CpuReadResult::Driven));
    // Bits 7 and 6 of the select register do not exist on this chip.
    write(&mut cart, 0x9ffe, 0xc6);
    write(&mut cart, 0x9fff, 0xff);
    assert_eq!(prg_pages(&cart), direct);
    assert_eq!(cart.save_state().mmc3.banks[6], 0x0f);

    // CHR banks, pads, RAM and IRQ are those of submapper 0.
    assert_eq!(cart.peek_ppu(0x1000, &CIRAM), 5);
    assert_eq!(cart.peek_ppu(0x0000, &CIRAM), 8);
    assert_eq!(cart.peek_ppu(0x0400, &CIRAM), 9);
    let state = cart.save_state();
    for addr in [0xa000, 0xa001, 0xc000, 0xc001, 0xe001] {
        write(&mut cart, addr, 1);
    }
    clock(&mut cart);
    assert_eq!(cart.save_state(), state);
    assert!(!cart.irq_asserted());
    assert_eq!(cart.mirroring(), Mirroring::Vertical);
    assert_eq!(cart.peek_cpu(0x6000, 0), CpuReadResult::OpenBus);

    assert_ne!(cart.board_identity_bytes(), banked.board_identity_bytes());
    let mut restored = board(&image_206_32k(1));
    restored.load_state(&state).unwrap();
    assert_eq!(restored.save_state(), state);
    let mut invalid = state;
    invalid.mmc3.irq_latch = 1;
    assert_eq!(
        restored.load_state(&invalid),
        Err(StateError::InvalidScalar)
    );
}

#[test]
fn mapper_206_submapper_1_requires_32_kib_and_other_submappers_stay_refused() {
    let load = |rom: &[u8]| loader::load(rom, &HardwareFields::default()).map(drop);
    assert_eq!(
        load(&image(206, 1, true, 0)),
        Err(LoadError::Geometry(loader::GeometryError::PrgRom {
            bytes: PRG
        }))
    );
    let mut with_ram = image_206_32k(1);
    with_ram[10] = 4; // 1 KiB, which only the mapper 4.1 chip has.
    assert_eq!(
        load(&with_ram),
        Err(LoadError::Geometry(loader::GeometryError::PrgMemory {
            ram: 1024,
            nvram: 0
        }))
    );
    assert_eq!(
        load(&image_206_32k(2)),
        Err(LoadError::UnsupportedSubmapper {
            mapper: 206,
            submapper: 2
        })
    );
}

#[test]
fn mapper_4_refuses_unknown_submappers() {
    for submapper in [2, 5, 15] {
        assert!(matches!(
            System::<Nes>::nes_power_on_ines(
                NesConfig::ntsc(), &image(4, submapper, true, 0), INSTANCE
            ),
            Err(NesPowerOnError::Load(LoadError::UnsupportedSubmapper {
                mapper: 4, submapper: actual
            })) if actual == submapper
        ));
    }
}

#[test]
fn unif_selects_hkrom_mc_acc_mmc3a_and_drrom() {
    let ines = image(4, 0, true, 0);
    for (name, mapper, submapper, ram) in [
        (&b"NES-HKROM\0"[..], 4, 1, 1024),
        (&b"HVC-HKROM\0"[..], 4, 1, 1024),
        (&b"MC-ACC\0"[..], 4, 3, 0),
        (&b"MMC3A\0"[..], 4, 4, 0),
        (&b"NES-DRROM\0"[..], 206, 0, 0),
    ] {
        let mut unif = vec![0; 32];
        unif[..4].copy_from_slice(b"UNIF");
        unif[4] = 7;
        for (tag, bytes) in [
            (b"MAPR", name),
            (b"PRG0", &ines[HEADER..HEADER + PRG]),
            (b"CHR0", &ines[HEADER + PRG..]),
            (b"BATR", &[u8::from(ram != 0)][..]),
        ] {
            unif.extend_from_slice(tag);
            unif.extend_from_slice(&u32::try_from(bytes.len()).unwrap().to_le_bytes());
            unif.extend_from_slice(bytes);
        }
        let loader::Load::Cartridge(resolved) =
            loader::load(&unif, &HardwareFields::default()).unwrap()
        else {
            panic!("expected UNIF cartridge");
        };
        assert_eq!(resolved.board.mapper.value, mapper);
        assert_eq!(resolved.board.submapper.value, submapper);
        let cart = NesBoard::from_resolved(&resolved).unwrap();
        assert_eq!(cart.prg_ram_len(), ram);
        assert_eq!(cart.battery(), ram != 0);
        assert_eq!(cart.mirroring() == Mirroring::FourScreen, mapper == 206);
    }
}

#[test]
fn four_screen_uses_four_independent_nametables() {
    for mapper in [4, 206] {
        let rom = image(mapper, 0, true, 8);
        let mut system =
            System::<Nes>::nes_power_on_ines(NesConfig::ntsc(), &rom, INSTANCE).unwrap();
        tamper(&mut system, |machine| {
            machine.ppu.state.flags = 0;
            assert_eq!(machine.ppu.ciram.len(), 4096);
            for (address, value) in [
                (0x2000, 0x10),
                (0x2400, 0x21),
                (0x2800, 0x32),
                (0x2c00, 0x43),
            ] {
                set_ppu_address(machine, address);
                ppu_dots(machine, 3);
                cpu_write(machine, 0x2007, value);
            }
            cpu_write(machine, 0xa000, 1);
            assert_eq!(machine.cart.mirroring(), Mirroring::FourScreen);
            for (address, value) in [
                (0x3000, 0x10),
                (0x3400, 0x21),
                (0x3800, 0x32),
                (0x3c00, 0x43),
            ] {
                assert_eq!(machine.peek_ppu(address), value);
            }
        });
    }
}

pub(super) fn boot() -> System<Nes> {
    let mut rom = image(4, 4, false, 8);
    rom[10] = 7; // 8 KiB of volatile PRG-RAM.
    System::nes_power_on_ines(NesConfig::ntsc(), &rom, INSTANCE).unwrap()
}

fn run(machine: &mut System<Nes>, target: u64) {
    let target = Time::nes(target);
    assert_eq!(
        machine.nes_run_until_video(&mut Play, target, &mut ()),
        RunOutcome::Reached(target)
    );
}

#[derive(Clone, Copy, Debug)]
enum Form {
    File,
    Positional,
    Slot,
}

fn restore(machine: &mut System<Nes>, form: Form) {
    match form {
        Form::File => {
            let mut tools = machine.nes_file_tools().unwrap();
            let mut bytes = vec![0; tools.size_bound()];
            let len = machine.nes_save_file(&mut bytes, &mut tools).unwrap();
            let mut restored = boot();
            restored.nes_load_file(&bytes[..len], &mut tools).unwrap();
            *machine = restored;
        }
        Form::Positional => {
            let mut scratch = machine.state_scratch();
            let mut bytes = vec![0; machine.nes_positional_len()];
            machine.nes_encode(&mut bytes, &mut scratch).unwrap();
            let mut restored = boot();
            restored.nes_decode(&bytes, &mut scratch).unwrap();
            *machine = restored;
        }
        Form::Slot => {
            let mut slot = machine.slot();
            machine.save(&mut slot).unwrap();
            let later = machine.cut().edge + 251;
            run(machine, later);
            tamper(machine, |m| write(&mut m.cart, 0xc000, 0xff));
            machine.load(&mut slot).unwrap();
        }
    }
}

fn digest(machine: &mut System<Nes>) -> top_state::StateHash {
    let (mut scratch, mut cache) = machine.hash_tools();
    machine.state_hash(&mut scratch, &mut cache).unwrap()
}

fn continuation(cut_in_filter: bool, form: Option<Form>) -> top_state::StateHash {
    let mut machine = boot();
    run(&mut machine, 2003);
    tamper(&mut machine, |sys| {
        write(&mut sys.cart, 0xa001, 0x80);
        write(&mut sys.cart, 0x7000, 0x5a);
        assert!(sys.ppu.ciram.set(0x800, 0xbc));
        let mut ciram = CIRAM;
        sys.cart.write_ppu(0x1234, 0xa5, &mut ciram, 0);
        write(&mut sys.cart, 0xc000, 2);
        write(&mut sys.cart, 0xc001, 0);
        write(&mut sys.cart, 0xe001, 0);
        clock(&mut sys.cart);
        clock(&mut sys.cart);
        assert_eq!(sys.cart.save_state().mmc3.irq_counter, 1);
        if cut_in_filter {
            sys.cart.observe_ppu_addr(0x2000, 0);
            for edge in 1..=2 {
                sys.cart.tick_m2(edge);
            }
            assert_eq!(sys.cart.save_state().mmc3.a12_low_edges, 2);
        }
    });
    let before = digest(&mut machine);
    if let Some(form) = form {
        restore(&mut machine, form);
        assert_eq!(digest(&mut machine), before);
    }
    assert_eq!(machine.peek_cpu(0x7000), 0x5a);
    assert_eq!(machine.peek_ppu(0x2800), 0xbc);
    assert_eq!(machine.peek_ppu(0x1234), 0xa5);
    tamper(&mut machine, |m| {
        let cart = &mut m.cart;
        assert!(!cart.irq_asserted());
        if cut_in_filter {
            cart.tick_m2(3);
            cart.observe_ppu_addr(0x3000, 3);
        } else {
            clock(cart);
        }
        assert!(cart.irq_asserted());
    });
    run(&mut machine, 4097);
    digest(&mut machine)
}

#[test]
fn all_snapshot_forms_resume_mid_a12_filter_and_mid_irq_countdown() {
    for cut_in_filter in [false, true] {
        let expected = continuation(cut_in_filter, None);
        for form in [Form::File, Form::Positional, Form::Slot] {
            assert_eq!(
                continuation(cut_in_filter, Some(form)),
                expected,
                "{form:?}"
            );
        }
    }
}

#[test]
fn invalid_mmc3_scalars_reject_file_and_positional_load_atomically() {
    let mut source = boot();
    run(&mut source, 2003);
    tamper(&mut source, |m| write(&mut m.cart, 0xa001, 0x80));
    tamper(&mut source, |m| write(&mut m.cart, 0x7000, 0xad));
    let mut tools = source.nes_file_tools().unwrap();
    let mut portable = vec![0; tools.size_bound()];
    let len = source.nes_save_file(&mut portable, &mut tools).unwrap();
    let frame = portable[..len]
        .windows(9)
        .position(|window| window == b"NESC\x03\x00\x00\x00\x01")
        .unwrap();
    let start = frame + 23;
    let end = start + NesCartState::FILE_LEN;
    let mut scratch = source.state_scratch();
    let mut positional = vec![0; source.nes_positional_len()];
    source.nes_encode(&mut positional, &mut scratch).unwrap();
    let header = 4 + 2 + 4 + 4 + 8 + 16 + 1 + 8;
    let cart = header + NesScalars::CART_OFFSET;

    let mut target = boot();
    let before = digest(&mut target);
    // Kind, odd R0 (2 KiB alignment), and select's unused bit 5.
    for (file_offset, positional_offset, bad) in [(7, 0, 3), (61, 5, 1), (76, 13, 0x20)] {
        let mut invalid_file = portable[..len].to_vec();
        invalid_file[start + file_offset] = bad;
        let checksum = xxh64(0, &invalid_file[frame..end]);
        invalid_file[end..end + 8].copy_from_slice(&checksum.to_be_bytes());
        assert_eq!(
            target.nes_load_file(&invalid_file, &mut tools),
            Err(file::Error::Scalar(StateError::InvalidScalar))
        );
        assert_eq!(digest(&mut target), before);

        let mut invalid_positional = positional.clone();
        invalid_positional[cart + positional_offset] = bad;
        assert_eq!(
            target.nes_decode(&invalid_positional, &mut scratch),
            Err(StateError::InvalidScalar)
        );
        assert_eq!(target.cut(), Time::nes(0));
        assert_eq!(digest(&mut target), before);
    }
    target.nes_load_file(&portable[..len], &mut tools).unwrap();
    assert_eq!(target.peek_cpu(0x7000), 0xad);
}
