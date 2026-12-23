// SPDX-License-Identifier: MPL-2.0

use alloc::{boxed::Box, vec, vec::Vec};
use core::num::NonZeroU64;
use top_cart::nes::{
    container::HardwareFields,
    loader::{self, Load},
};
use top_state::{Pod, StateError, file, xxh64};
use top_time::NesTimebase;

use super::{
    CpuReadResult, DiscreteState, Mirroring, Mmc1Board, Mmc1Config, Mmc1State, Mmc1Variant,
    Mmc3State, Nes, NesBoardTrait, NesCartState, NesConfig, state::NesScalars,
};
use super::{prelude::*, tests::tamper};
use crate::{Play, RunOutcome, System, Time};

const PRG: usize = 0x4000;
const CHR: usize = 0x1000;
const RAM: usize = 0x2000;
const INSTANCE: NonZeroU64 = NonZeroU64::MIN;
const CIRAM: [u8; 2048] = [0; 2048];

fn tagged_chips(banks: u8, unit: usize) -> Box<[u8]> {
    let mut bytes = vec![0; usize::from(banks) * unit];
    for (tag, bank) in (0..banks).zip(bytes.chunks_exact_mut(unit)) {
        bank.fill(tag);
    }
    bytes.into_boxed_slice()
}

fn board(
    variant: Mmc1Variant,
    prg_banks: u8,
    chr_banks: u8,
    ram: usize,
    nvram: usize,
) -> Mmc1Board {
    Mmc1Board::new(
        tagged_chips(prg_banks, PRG),
        tagged_chips(chr_banks, CHR),
        Mmc1Config {
            variant,
            prg_ram_len: ram,
            prg_nvram_len: nvram,
            chr_ram_len: usize::from(chr_banks == 0) * RAM,
            payload_sha256: [0; 32],
        },
        None,
    )
    .unwrap()
}

fn serial(board: &mut impl NesBoardTrait, addr: u16, value: u8, cycle: &mut u64) {
    for bit in 0..5 {
        board.write_cpu(addr, (value >> bit) & 1, *cycle);
        *cycle += 2;
    }
}

fn cpu_byte(board: &impl NesBoardTrait, addr: u16) -> u8 {
    board.peek_cpu(addr, 0x95).resolve(0x95)
}

#[test]
fn rmw_write_is_suppressed_but_adjacent_reset_is_accepted() {
    let mut cart = board(Mmc1Variant::Standard, 8, 8, 0, 0);
    let mut cycle = 0;
    serial(&mut cart, 0x8000, 0x12, &mut cycle);
    cart.write_cpu(0xe000, 1, cycle);
    cart.write_cpu(0xe000, 0, cycle + 1);
    assert_eq!(cart.save_state().shift, 0x18);
    cart.write_cpu(0xe000, 0x80, cycle + 2);
    assert_eq!(cart.save_state().shift, 0x10);
    assert_eq!(cart.save_state().control, 0x1e);
    assert_eq!(cart.save_state().prg, 0x10);
    cart.write_cpu(0x8000, 0, cycle + 3);
    assert_eq!(cart.save_state().shift, 0x10);

    // Only the address on the fifth strobe selects the destination.
    for bit in 0u8..4 {
        cart.write_cpu(0x8000, (5 >> bit) & 1, cycle + 5 + 2 * u64::from(bit));
    }
    cart.write_cpu(0xffff, 0, cycle + 13);
    assert_eq!(cart.save_state().prg, 5);
    assert_eq!(cart.save_state().control, 0x1e);
}

#[test]
fn prg_chr_and_ciram_follow_the_control_modes() {
    let mut cart = board(Mmc1Variant::Standard, 8, 8, 0, 0);
    let mut cycle = 0;
    serial(&mut cart, 0xe000, 5, &mut cycle);
    serial(&mut cart, 0xa000, 3, &mut cycle);
    serial(&mut cart, 0xc000, 7, &mut cycle);
    let mut ciram = CIRAM;
    ciram[0] = 0x34;
    ciram[1024] = 0x56;
    for (mode, low, high, mirror, nametables) in [
        (0, 4, 5, Mirroring::OneScreenLow, [0x34; 4]),
        (1, 4, 5, Mirroring::OneScreenHigh, [0x56; 4]),
        (2, 0, 5, Mirroring::Vertical, [0x34, 0x56, 0x34, 0x56]),
        (3, 5, 7, Mirroring::Horizontal, [0x34, 0x34, 0x56, 0x56]),
    ] {
        serial(&mut cart, 0x8000, (mode << 2) | mode, &mut cycle);
        assert_eq!(
            [cpu_byte(&cart, 0x8000), cpu_byte(&cart, 0xc000)],
            [low, high]
        );
        assert_eq!(cart.mirroring(), mirror);
        assert_eq!(
            [0x2000, 0x2400, 0x2800, 0x2c00].map(|addr| cart.peek_ppu(addr, &ciram)),
            nametables
        );
        assert_eq!([0, 0x1000].map(|addr| cart.peek_ppu(addr, &ciram)), [2, 3]);
    }
    serial(&mut cart, 0x8000, 0x1f, &mut cycle);
    assert_eq!([0, 0x1000].map(|addr| cart.peek_ppu(addr, &ciram)), [3, 7]);
    cart.write_ppu(0, 0xff, &mut ciram, cycle);
    assert_eq!(cart.peek_ppu(0, &ciram), 3);
}

fn nes2(prg: u8, chr: u8, submapper: u8, ram: u8) -> Vec<u8> {
    let prg_end = 16 + usize::from(prg) * PRG;
    let mut image = vec![0; prg_end + usize::from(chr) * 2 * CHR];
    image[..4].copy_from_slice(b"NES\x1a");
    image[4] = prg;
    image[5] = chr;
    image[6] = 0x10 | if ram & 0xf0 != 0 { 2 } else { 0 };
    image[7] = 8;
    image[8] = submapper << 4;
    image[10] = ram;
    image[11] = if chr == 0 { 7 } else { 0 };
    image[16..prg_end].copy_from_slice(&tagged_chips(prg, PRG));
    image
}

fn resolve(image: &[u8]) -> Box<loader::ResolvedCartridge<'_>> {
    let Load::Cartridge(cart) = loader::load(image, &HardwareFields::default()).unwrap() else {
        panic!("expected an NES cartridge");
    };
    cart
}

#[test]
fn serom_submapper_ignores_prg_mode_and_bank() {
    let image = nes2(2, 2, 5, 0);
    let mut cart = resolve(&image).to_mmc1().unwrap();
    let mut cycle = 0;
    for mode in [0, 4, 8, 12] {
        serial(&mut cart, 0x8000, mode, &mut cycle);
        serial(&mut cart, 0xe000, 15, &mut cycle);
        assert_eq!([cpu_byte(&cart, 0x8000), cpu_byte(&cart, 0xc000)], [0, 1]);
    }
    serial(&mut cart, 0xa000, 2, &mut cycle);
    assert_eq!(cart.mirroring(), Mirroring::OneScreenLow);
    assert_eq!(cart.peek_cpu(0x6000, 0), CpuReadResult::OpenBus);
}

#[test]
fn snrom_disables_ram_from_both_registers_and_reset_retains_state() {
    let mut cart = board(Mmc1Variant::Snrom, 8, 0, RAM, 0);
    let mut cycle = 0;
    assert_eq!(cart.save_state(), Mmc1State::cold());
    assert_eq!(cart.peek_cpu(0x6000, 0), CpuReadResult::OpenBus);
    serial(&mut cart, 0xe000, 0, &mut cycle);
    cart.write_cpu(0x6000, 0x63, cycle);
    serial(&mut cart, 0xa000, 0x10, &mut cycle);
    cart.write_cpu(0x6000, 0x01, cycle);
    assert_eq!(cart.peek_cpu(0x6000, 0), CpuReadResult::OpenBus);
    serial(&mut cart, 0xa000, 0, &mut cycle);
    assert_eq!(cpu_byte(&cart, 0x6000), 0x63);
    serial(&mut cart, 0xe000, 0x10, &mut cycle);
    assert_eq!(cart.peek_cpu(0x6000, 0), CpuReadResult::OpenBus);
    cart.write_cpu(0xe000, 1, cycle);
    let before = cart.save_state();
    let mut ciram = CIRAM;
    cart.write_ppu(0x1012, 0x32, &mut ciram, cycle);
    cart.reset_m2_only();
    assert_eq!(cart.peek_ppu(0x1012, &ciram), 0x32);
    assert_eq!(cpu_byte(&cart, 0x6000), 0x95);
    assert_eq!(cart.save_state(), before);
    cart.write_cpu(0xe000, 1, cycle + 1);
    assert_eq!(cart.save_state().shift, before.shift);
}

#[test]
fn sorom_bank_zero_is_durable_and_bank_one_is_volatile() {
    let mut cart = board(Mmc1Variant::Sorom, 8, 0, RAM, RAM);
    let mut cycle = 0;
    serial(&mut cart, 0xe000, 0, &mut cycle);
    serial(&mut cart, 0xa000, 8, &mut cycle);
    cart.write_cpu(0x6123, 0x65, cycle);
    assert!(!cart.nvram_dirty());
    assert_eq!(cart.extra_prg_ram_block().unwrap().get(0x123), Some(0x65));
    serial(&mut cart, 0xa000, 0, &mut cycle);
    assert_eq!(cpu_byte(&cart, 0x6123), 0);
    cart.write_cpu(0x6123, 0x87, cycle);
    assert!(cart.nvram_dirty());
    assert_eq!(cart.prg_ram_block().unwrap().get(0x123), Some(0x87));
    cart.clear_nvram_dirty();
    assert!(!cart.nvram_dirty());

    serial(&mut cart, 0x8000, 0x1c, &mut cycle);
    serial(&mut cart, 0xc000, 8, &mut cycle);
    assert_eq!(cpu_byte(&cart, 0x6123), 0x65);
    serial(&mut cart, 0x8000, 0x0c, &mut cycle);
    assert_eq!(cpu_byte(&cart, 0x6123), 0x87);
}

#[test]
fn surom_uses_the_selected_chr_register_for_both_prg_windows() {
    let mut cart = board(Mmc1Variant::Surom, 32, 0, RAM, 0);
    let mut cycle = 0;
    serial(&mut cart, 0xe000, 5, &mut cycle);
    serial(&mut cart, 0xa000, 16, &mut cycle);
    assert_eq!([cpu_byte(&cart, 0x8000), cpu_byte(&cart, 0xc000)], [21, 31]);
    serial(&mut cart, 0xc000, 0, &mut cycle);
    assert_eq!([cpu_byte(&cart, 0x8000), cpu_byte(&cart, 0xc000)], [21, 31]);
    serial(&mut cart, 0x8000, 0x18, &mut cycle);
    assert_eq!([cpu_byte(&cart, 0x8000), cpu_byte(&cart, 0xc000)], [0, 5]);
    serial(&mut cart, 0xa000, 16, &mut cycle);
    assert_eq!([cpu_byte(&cart, 0x8000), cpu_byte(&cart, 0xc000)], [16, 21]);
    let before = cart.save_state();
    assert_eq!(cart.peek_ppu(0x1000, &CIRAM), 0);
    assert_eq!(cpu_byte(&cart, 0x8000), 16);
    assert_eq!(cart.save_state(), before);
}

#[test]
fn sxrom_selects_four_ram_banks_independently_of_the_prg_half() {
    let mut cart = board(Mmc1Variant::Sxrom, 32, 0, 0, 4 * RAM);
    let mut cycle = 0;
    serial(&mut cart, 0xe000, 0, &mut cycle);
    for bank in 0..4 {
        serial(&mut cart, 0xa000, bank << 2, &mut cycle);
        cart.write_cpu(0x6000, 0xa0 + bank, cycle);
    }
    for bank in 0..4 {
        serial(&mut cart, 0xa000, 0x10 | (bank << 2), &mut cycle);
        assert_eq!(cpu_byte(&cart, 0x6000), 0xa0 + bank);
        assert_eq!(cpu_byte(&cart, 0x8000), 16);
        assert_eq!(cpu_byte(&cart, 0xc000), 31);
    }
}

fn unif(name: &str, prg_banks: u8, battery: bool) -> Vec<u8> {
    fn chunk(image: &mut Vec<u8>, id: [u8; 4], bytes: &[u8]) {
        image.extend_from_slice(&id);
        image.extend_from_slice(&u32::try_from(bytes.len()).unwrap().to_le_bytes());
        image.extend_from_slice(bytes);
    }
    let mut image = vec![0; 32];
    image[..4].copy_from_slice(b"UNIF");
    chunk(&mut image, *b"MAPR", name.as_bytes());
    if battery {
        chunk(&mut image, *b"BATR", &[1]);
    }
    chunk(&mut image, *b"PRG0", &tagged_chips(prg_banks, PRG));
    image
}

#[test]
fn unif_selects_named_wiring_and_legacy_battery_geometry_matches_the_board() {
    for (name, prg, variant) in [
        ("HVC-SNROM\0", 8, Mmc1Variant::Snrom),
        ("NES-SOROM\0", 8, Mmc1Variant::Sorom),
        ("NES-SUROM\0", 32, Mmc1Variant::Surom),
        ("NES-SXROM\0", 32, Mmc1Variant::Sxrom),
        ("NES-SH1ROM\0", 2, Mmc1Variant::Serom),
    ] {
        let image = unif(name, prg, variant != Mmc1Variant::Serom);
        let resolved = resolve(&image);
        let cart = resolved.to_mmc1().unwrap();
        assert_eq!(cart.board_identity_bytes()[4], variant as u8);
        if variant == Mmc1Variant::Sorom {
            assert_eq!(cart.prg_ram_block().unwrap().len(), RAM);
            assert_eq!(cart.extra_prg_ram_block().unwrap().len(), RAM);
            assert!(resolved.battery_ram().is_some());
        }
    }

    for units in [0, 2] {
        let mut image = nes2(8, 0, 0, 0);
        image[6] = 0x16;
        image[7] = 0;
        image[8] = units;
        image[11] = 0;
        drop(image.splice(16..16, [0x5a; 512]));
        let resolved = resolve(&image);
        let mut cart = resolved.to_mmc1().unwrap();
        assert!(resolved.battery_ram().is_some());
        assert_eq!(cart.prg_ram_len(), usize::from(units.max(1)) * RAM);
        assert_eq!(cart.prg_ram_block().unwrap().len(), RAM);
        assert_eq!(cart.peek_cpu(0x7000, 0), CpuReadResult::OpenBus);
        serial(&mut cart, 0xe000, 0, &mut 0);
        assert_eq!(cpu_byte(&cart, 0x7000), 0x5a);
        assert_eq!(cpu_byte(&cart, 0x71ff), 0x5a);
    }
}

fn boot_sorom() -> System<Nes> {
    let mut image = nes2(4, 0, 0, 0x77);
    let code = [
        0xa2, 5, // LDX #5
        0xa9, 0, // LDA #0
        0x8d, 0, 0xe0, // STA $E000 (enable RAM after five writes)
        0xca, // DEX
        0xd0, 0xfa, // BNE to STA
        0xa9, 0x63, 0x8d, 0, 0x60, // Write battery RAM
        0xa9, 8, 0xa2, 5, // Select volatile bank through CHR register 0
        0x8d, 0, 0xa0, 0x4a, 0xca, 0xd0, 0xf9, // STA, LSR A, DEX, BNE
        0xa9, 0x86, 0x8d, 0, 0x60, // Write volatile RAM
        0xee, 0, 0xe0, // INC $E000 (ROM reads as 3, writes 3 then 4)
        0xa2, 4, 0xa9, 0, // Finish the in-flight PRG bank selection
        0x8d, 0, 0xe0, 0xca, 0xd0, 0xfa, // STA, DEX, BNE
        0x4c, 44, 0xc0, // JMP to self
    ];
    let fixed = 16 + 3 * PRG;
    image[fixed..fixed + code.len()].copy_from_slice(&code);
    let vectors = image.len() - 6;
    image[vectors..].copy_from_slice(&[0, 0xc0, 0, 0xc0, 0, 0xc0]);
    System::nes_power_on_ines(NesConfig::ntsc(), &image, INSTANCE).unwrap()
}

fn run(machine: &mut System<Nes>, target: Time) {
    assert_eq!(
        machine.nes_run_until_video(&mut Play, target, &mut ()),
        RunOutcome::Reached(target)
    );
}

fn rmw_split(machine: &mut System<Nes>) -> Time {
    for tick in 1..=200 {
        let cut = Time::nes(tick * NesTimebase::NTSC_CPU_TICKS);
        run(machine, cut);
        let state = machine.machine().cart.save_state().mmc1;
        if state.chr[0] == 8 && state.shift == 0x18 {
            return cut;
        }
    }
    panic!("did not reach the first INC write");
}

fn digest(machine: &mut System<Nes>) -> u64 {
    let (mut scratch, mut cache) = machine.hash_tools();
    machine.state_hash(&mut scratch, &mut cache).unwrap()
}

#[test]
fn file_positional_and_slot_continue_the_same_rmw_and_restore_both_ram_chips() {
    let mut source = boot_sorom();
    let split = rmw_split(&mut source);
    let expected_split = digest(&mut source);
    let target = Time::nes(split.edge + 5000);

    let mut tools = source.nes_file_tools().unwrap();
    let mut portable = vec![0; tools.size_bound()];
    let len = source.nes_save_file(&mut portable, &mut tools).unwrap();
    let mut by_file = boot_sorom();
    by_file.nes_load_file(&portable[..len], &mut tools).unwrap();

    let mut scratch = source.state_scratch();
    let mut positional = vec![0; source.nes_positional_len()];
    source.nes_encode(&mut positional, &mut scratch).unwrap();
    let mut by_position = boot_sorom();
    by_position.nes_decode(&positional, &mut scratch).unwrap();

    let mut slot = source.slot();
    source.save(&mut slot).unwrap();
    run(&mut source, target);
    let expected_end = digest(&mut source);
    assert_eq!(source.peek_cpu(0x8000), 1);
    tamper(&mut source, |m| {
        let cart = &mut m.cart;
        assert!(cart.prg_ram_block_mut().unwrap().set(0, 0));
        assert!(cart.extra_prg_ram_block_mut().unwrap().set(0, 0));
    });
    source.load(&mut slot).unwrap();

    for restored in [&mut by_file, &mut by_position, &mut source] {
        assert_eq!(digest(restored), expected_split);
        assert_eq!(restored.peek_cpu(0x6000), 0x86);
        assert_eq!(restored.nes_battery_ram().unwrap().first(), Some(&0x63));
        run(restored, target);
        assert_eq!(digest(restored), expected_end);
    }
}

#[test]
fn invalid_mmc1_shifter_is_rejected_atomically() {
    let mut source = boot_sorom();
    rmw_split(&mut source);
    let mut tools = source.nes_file_tools().unwrap();
    let mut portable = vec![0; tools.size_bound()];
    let len = source.nes_save_file(&mut portable, &mut tools).unwrap();
    let frame = portable[..len]
        .windows(9)
        .position(|window| window == b"NESC\x03\x00\x00\x00\x01")
        .unwrap();
    let body = frame + 23;
    let end = body + NesCartState::FILE_LEN;
    // Field headers precede the tag, discrete state, MMC3 state, MMC1 state, and shifter.
    let file_shift = body + 5 * 7 + u8::FILE_LEN + DiscreteState::FILE_LEN + Mmc3State::FILE_LEN;
    assert_eq!(portable[file_shift], 0x18);
    portable[file_shift] = 0;
    let checksum = xxh64(0, &portable[frame..end]);
    portable[end..end + 8].copy_from_slice(&checksum.to_be_bytes());

    let mut scratch = source.state_scratch();
    let mut positional = vec![0; source.nes_positional_len()];
    source.nes_encode(&mut positional, &mut scratch).unwrap();
    let positional_header_len = 4 + 2 + 4 + 4 + 8 + 16 + 1 + 8;
    let cart = positional_header_len + NesScalars::CART_OFFSET;
    let positional_shift = cart + u8::WIRE_LEN + DiscreteState::WIRE_LEN + Mmc3State::WIRE_LEN;
    assert_eq!(positional[positional_shift], 0x18);
    positional[positional_shift] = 0;

    let mut target = boot_sorom();
    let before = digest(&mut target);
    assert_eq!(
        target.nes_load_file(&portable[..len], &mut tools),
        Err(file::Error::Scalar(StateError::InvalidScalar))
    );
    assert_eq!(digest(&mut target), before);
    assert_eq!(
        target.nes_decode(&positional, &mut scratch),
        Err(StateError::InvalidScalar)
    );
    assert_eq!(digest(&mut target), before);
    assert_eq!(target.cut(), Time::nes(0));
}
