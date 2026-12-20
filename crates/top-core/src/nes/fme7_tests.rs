// SPDX-License-Identifier: MPL-2.0

use alloc::{vec, vec::Vec};
use core::num::NonZeroU64;
use top_cart::nes::{
    container::HardwareFields,
    loader::{self, Diagnostic, Load},
};
use top_state::{MemClass, Pod, StateError, StateHash, file, xxh64};
use top_time::NesTimebase;

use super::{
    CpuReadResult, Fme7Board, Fme7State, Mirroring, Nes, NesBoard, NesBoardTrait, NesCartState,
    NesConfig, state::NesScalars,
};
use crate::{Play, RunOutcome, System, Time};

const INSTANCE: NonZeroU64 = NonZeroU64::MIN;
const HEADER: usize = 16;
const PRG_BANK_BYTES: usize = 8192;
const CHR_BANK_BYTES: usize = 1024;
const CIRAM: [u8; 2048] = [0; 2048];

fn image(prg_units: u8, chr_units: u8, prg_memory: u8) -> Vec<u8> {
    let chr_start = HEADER + usize::from(prg_units) * 2 * PRG_BANK_BYTES;
    let mut image = vec![0; chr_start + usize::from(chr_units) * 8 * CHR_BANK_BYTES];
    image[..4].copy_from_slice(b"NES\x1a");
    image[4] = prg_units;
    image[5] = chr_units;
    image[6] = 0x50 | (u8::from(prg_memory >> 4 != 0) << 1);
    image[7] = 0x48;
    image[10] = prg_memory;
    if chr_units == 0 {
        image[11] = 7; // 8 KiB CHR-RAM.
    }
    for (bank, bytes) in (0u8..=255).zip(image[HEADER..chr_start].chunks_exact_mut(PRG_BANK_BYTES))
    {
        bytes.fill(bank);
    }
    for (bank, bytes) in (0u8..=255).zip(image[chr_start..].chunks_exact_mut(CHR_BANK_BYTES)) {
        bytes.fill(bank);
    }
    image
}

fn board(image: &[u8]) -> Fme7Board {
    let Load::Cartridge(cart) = loader::load(image, &HardwareFields::default()).unwrap() else {
        panic!("fixture must resolve as a cartridge");
    };
    cart.to_fme7().unwrap()
}

fn command(board: &mut impl NesBoardTrait, cmd: u8, value: u8) {
    // The full address ranges decode, and the command latch ignores the high nibble.
    assert_eq!(board.write_cpu(0x9fff, 0xf0 | cmd, 0), None);
    assert_eq!(board.write_cpu(0xbfff, value, 0), None);
}

#[test]
fn chr_prg_and_ciram_commands_select_every_window() {
    let mut cart = board(&image(32, 32, 0));
    for cmd in 0..8 {
        command(&mut cart, cmd, 255 - cmd);
    }
    for slot in 0..8u8 {
        let start = u16::from(slot) * 0x400;
        assert_eq!(cart.peek_ppu(start, &CIRAM), 255 - slot);
        assert_eq!(cart.peek_ppu(start + 0x3ff, &CIRAM), 255 - slot);
    }
    assert_eq!(cart.peek_cpu(0xe000, 0), CpuReadResult::Driven(63));
    for (cmd, addr, bank) in [(9, 0x8000, 62), (10, 0xa000, 61), (11, 0xc000, 60)] {
        command(&mut cart, cmd, 0xc0 | bank);
        assert_eq!(cart.peek_cpu(addr, 0), CpuReadResult::Driven(bank));
        assert_eq!(cart.peek_cpu(addr + 0x1fff, 0), CpuReadResult::Driven(bank));
    }
    assert_eq!(cart.peek_cpu(0xffff, 0), CpuReadResult::Driven(63));
    for (selector, mode, page_values) in [
        (0, Mirroring::Vertical, [0x12, 0x34, 0x12, 0x34]),
        (1, Mirroring::Horizontal, [0x12, 0x12, 0x34, 0x34]),
        (2, Mirroring::OneScreenLow, [0x12; 4]),
        (3, Mirroring::OneScreenHigh, [0x34; 4]),
    ] {
        command(&mut cart, 12, 0xfc | selector);
        assert_eq!(cart.mirroring(), mode);
        let mut ciram = CIRAM;
        ciram[0x21] = 0x12;
        ciram[0x421] = 0x34;
        for (addr, expected) in (0x2021..0x3021).step_by(0x400).zip(page_values) {
            assert_eq!(cart.peek_ppu(addr, &ciram), expected);
        }
    }
}

#[test]
fn prg_window_gates_writes_and_tracks_battery_across_all_ram_banks() {
    let mut rom = image(32, 1, 0xd0); // 512 KiB PRG-NVRAM.
    rom[6] |= 4;
    drop(rom.splice(HEADER..HEADER, [0x6a; 512]));
    let mut cart = board(&rom);
    let ram = cart.prg_ram_block().unwrap();
    assert_eq!(ram.len(), 512 * 1024);
    assert_eq!(ram.class(), MemClass::Durable);
    assert!(!cart.nvram_dirty());

    for bank in [0x17, 0x97] {
        command(&mut cart, 8, bank);
        assert_eq!(cart.peek_cpu(0x6000, 0), CpuReadResult::Driven(0x17));
        assert_eq!(cart.write_cpu(0x7000, 0x99, 0), None);
    }
    command(&mut cart, 8, 0x40);
    assert_eq!(cart.peek_cpu(0x7000, 0x9b), CpuReadResult::OpenBus);
    assert_eq!(cart.peek_cpu(0x7000, 0x9b).resolve(0x9b), 0x9b);
    assert_eq!(cart.write_cpu(0x7000, 0x99, 0), None);
    assert!(!cart.nvram_dirty());

    command(&mut cart, 8, 0xc0);
    assert_eq!(cart.peek_cpu(0x7000, 0), CpuReadResult::Driven(0x6a));
    assert_eq!(cart.peek_cpu(0x71ff, 0), CpuReadResult::Driven(0x6a));
    for bank in 0..64 {
        command(&mut cart, 8, 0xc0 | bank);
        assert_eq!(cart.write_cpu(0x7000, bank, 0), None);
    }
    for bank in 0..64 {
        command(&mut cart, 8, 0xc0 | bank);
        assert_eq!(cart.peek_cpu(0x7000, 0), CpuReadResult::Driven(bank));
    }
    assert!(cart.nvram_dirty());
    cart.clear_nvram_dirty();
    assert_eq!(cart.write_cpu(0x7000, 63, 0), None); // Same byte, already confirmed.
    assert!(!cart.nvram_dirty());

    let mut absent = board(&image(2, 1, 0));
    command(&mut absent, 8, 0xc0);
    assert_eq!(absent.peek_cpu(0x7000, 0), CpuReadResult::OpenBus);
}

#[test]
fn irq_wrap_acknowledge_and_m2_only_reset_preserve_the_right_latches() {
    let mut cart = board(&image(2, 0, 0x70)); // 8 KiB PRG-NVRAM.
    assert_eq!(cart.save_state().irq_control, 0);
    command(&mut cart, 14, 0x34);
    command(&mut cart, 15, 0x12);
    assert_eq!(cart.save_state().irq_counter, 0x1234);

    command(&mut cart, 14, 0);
    command(&mut cart, 15, 0);
    command(&mut cart, 13, 1);
    cart.tick_m2(1);
    assert_eq!(cart.save_state().irq_counter, 0); // IRQ enabled, counting stopped.
    assert!(!cart.irq_asserted());

    command(&mut cart, 13, 0x80);
    cart.tick_m2(2);
    assert_eq!(cart.save_state().irq_counter, 0xffff);
    assert!(!cart.irq_asserted());
    command(&mut cart, 13, 0xff);
    cart.tick_m2(3);
    assert_eq!(cart.save_state().irq_counter, 0xfffe);
    assert!(!cart.irq_asserted()); // Enabling IRQ does not replay the disabled wrap.
    command(&mut cart, 14, 0);
    command(&mut cart, 15, 0);
    cart.tick_m2(4);
    assert_eq!(cart.save_state().irq_counter, 0xffff);
    assert!(cart.irq_asserted());
    cart.tick_m2(5);
    assert!(cart.irq_asserted());

    command(&mut cart, 8, 0xff); // All 64 selectors mirror the single 8 KiB RAM chip.
    assert_eq!(cart.write_cpu(0x7000, 0x76, 5), None);
    command(&mut cart, 0, 6);
    let mut ciram = CIRAM;
    cart.write_ppu(0, 0xa5, &mut ciram, 5);
    command(&mut cart, 4, 6);
    let before = cart.save_state();
    assert_eq!(cart.peek_cpu(0x7000, 0), CpuReadResult::Driven(0x76));
    assert_eq!(cart.peek_ppu(0x1000, &CIRAM), 0xa5);
    assert_eq!(cart.save_state(), before);
    cart.reset_m2_only();
    assert_eq!(cart.save_state(), before);
    assert!(cart.nvram_dirty());
    assert_eq!(cart.peek_cpu(0x7000, 0), CpuReadResult::Driven(0x76));
    assert_eq!(cart.peek_ppu(0x1000, &CIRAM), 0xa5);
    command(&mut cart, 13, 0x81); // Same control bits still acknowledge.
    assert!(!cart.irq_asserted());
    assert_eq!(cart.save_state().irq_counter, 0xfffe);
    cart.tick_m2(6);
    assert_eq!(cart.save_state().irq_counter, 0xfffd);
}

fn unif_chunk(image: &mut Vec<u8>, tag: &[u8; 4], bytes: &[u8]) {
    image.extend_from_slice(tag);
    image.extend_from_slice(&u32::try_from(bytes.len()).unwrap().to_le_bytes());
    image.extend_from_slice(bytes);
}

#[test]
fn sunsoft_unif_variants_gate_audio_and_keep_control_active() {
    for (name, audio) in [
        (b"SUNSOFT-FME-7\0".as_slice(), false),
        (b"SUNSOFT-5B\0".as_slice(), true),
    ] {
        let mut unif = vec![0; 32];
        unif[..4].copy_from_slice(b"UNIF");
        let rom = image(2, 1, 0);
        let chr_start = HEADER + 4 * PRG_BANK_BYTES;
        unif_chunk(&mut unif, b"MAPR", name);
        unif_chunk(&mut unif, b"PRG0", &rom[HEADER..chr_start]);
        unif_chunk(&mut unif, b"CHR0", &rom[chr_start..]);
        let Load::Cartridge(resolved) = loader::load(&unif, &HardwareFields::default()).unwrap()
        else {
            panic!("UNIF fixture must resolve as a cartridge");
        };
        assert_eq!(resolved.board.expansion_audio.value, audio);
        assert_eq!(
            resolved
                .diagnostics
                .contains(&Diagnostic::UnsupportedExpansionAudio),
            audio
        );
        let NesBoard::Fme7(mut cart) = NesBoard::from_resolved(&resolved).unwrap() else {
            panic!("expected mapper 69 control board");
        };
        assert_eq!(cart.expansion_audio_unsupported(), audio);
        command(&mut cart, 9, 2);
        command(&mut cart, 13, 0x81);
        cart.tick_m2(1);
        let before = cart.save_state();
        for addr in [0xc000, 0xdfff, 0xe000, 0xffff] {
            assert_eq!(cart.write_cpu(addr, 0xff, 1), None);
            assert_eq!(cart.audio_strobe(), None);
        }
        assert_eq!(cart.save_state(), before);
        assert_eq!(cart.peek_cpu(0x8000, 0), CpuReadResult::Driven(2));
        assert!(cart.irq_asserted());
    }
}

fn boot(code: &[u8]) -> System<Nes> {
    let mut rom = image(2, 0, 7);
    let fixed = HEADER + 3 * PRG_BANK_BYTES;
    rom[fixed..fixed + code.len()].copy_from_slice(code);
    let vectors = rom.len() - 6;
    rom[vectors..].copy_from_slice(&[0, 0xe0, 0, 0xe0, 0, 0xe0]);
    System::nes_power_on_ines(NesConfig::ntsc(), &rom, INSTANCE).unwrap()
}

fn run(machine: &mut System<Nes>, target: u64) {
    let target = Time::nes(target);
    assert_eq!(
        machine.nes_run_until_video(&mut Play, target, &mut ()),
        RunOutcome::Reached(target)
    );
}

fn arm_irq(cart: &mut NesBoard, counter: u16) {
    let [low, high] = counter.to_le_bytes();
    command(cart, 14, low);
    command(cart, 15, high);
    command(cart, 13, 0x81);
}

#[test]
fn scheduler_witness_irq_wrap_vs_acknowledge_cycle() {
    // ADR-0029 row 10. Run a real CPU store to the selected IRQ control register.
    let code = [0xa9, 0, 0x8d, 0, 0xa0, 0x4c, 5, 0xe0]; // LDA #0; STA $A000; JMP $E005.
    let cycle_ticks = NesTimebase::NTSC_CPU_TICKS;
    let mut timing = boot(&code);
    let (sample, effect) = (1..32)
        .find_map(|cycle| {
            run(&mut timing, cycle * cycle_ticks + 1);
            let (proposal, _, edges) = timing.machine.sys.cpu.in_flight()?;
            (proposal.pin_address == 0xa000).then(|| (edges.sample.unwrap(), edges.effect.unwrap()))
        })
        .expect("STA $A000 bus cycle");
    let write_cycle = (effect + 1) / cycle_ticks - 1;
    for (underflow, sampled, wrapped) in [
        (write_cycle + 1, false, false), // Ack in t-1; the counter stops at zero.
        (write_cycle, true, true), // Ack in t, after Phase 3 and before the next cycle's sample.
        (write_cycle - 1, true, true), // Ack in t+1; the preceding cycle already saw IRQ.
    ] {
        let mut machine = boot(&code);
        arm_irq(
            &mut machine.machine.sys.cart,
            u16::try_from(underflow - 1).unwrap(),
        );
        run(&mut machine, sample - cycle_ticks + 1);
        assert_eq!(
            machine.machine.sys.sample_lines().irq_low,
            underflow < write_cycle
        );
        run(&mut machine, sample + 1);
        assert_eq!(machine.machine.sys.sample_lines().irq_low, sampled);
        if underflow < write_cycle {
            assert_eq!(
                machine.machine.sys.cart.save_state().fme7.irq_counter,
                0xfffe
            );
        }
        run(&mut machine, sample + cycle_ticks + 1);
        let before = machine.machine.sys.cart.save_state().fme7;
        assert!(!machine.machine.sys.sample_lines().irq_low);
        assert_eq!(before.irq_control, 0);
        if wrapped {
            assert!(before.irq_counter >= 0xfffe);
        } else {
            assert_eq!(before.irq_counter, 0);
        }
    }
}

const LOOP: &[u8] = &[0x4c, 0, 0xe0];
const SPLIT: u64 = 12_765;
const END: u64 = 65_536;

fn split_source() -> System<Nes> {
    let mut machine = boot(LOOP);
    let cart = &mut machine.machine.sys.cart;
    command(cart, 8, 0xc0);
    assert_eq!(cart.write_cpu(0x7137, 0x5e, 0), None);
    command(cart, 0, 6);
    let mut ciram = CIRAM;
    cart.write_ppu(0x234, 0x97, &mut ciram, 0);
    arm_irq(cart, 900);
    machine
}

fn digest(machine: &mut System<Nes>) -> StateHash {
    let (mut scratch, mut cache) = machine.hash_tools();
    machine.state_hash(&mut scratch, &mut cache).unwrap()
}

#[test]
fn mapper_continuation_matches_across_file_positional_and_slot_restores() {
    let mut uninterrupted = split_source();
    run(&mut uninterrupted, END);
    assert!(uninterrupted.machine.sys.cart.irq_asserted());
    let expected = digest(&mut uninterrupted);

    let mut source = split_source();
    run(&mut source, SPLIT);
    let mut tools = source.nes_file_tools().unwrap();
    let mut portable = vec![0; tools.size_bound()];
    let len = source.nes_save_file(&mut portable, &mut tools).unwrap();
    let mut scratch = source.state_scratch();
    let mut positional = vec![0; source.nes_positional_len()];
    source.nes_encode(&mut positional, &mut scratch).unwrap();
    let mut slot = source.slot();
    source.save(&mut slot).unwrap();

    let mut file_restored = boot(LOOP);
    file_restored
        .nes_load_file(&portable[..len], &mut tools)
        .unwrap();
    let mut pos_restored = boot(LOOP);
    pos_restored.nes_decode(&positional, &mut scratch).unwrap();
    run(&mut source, SPLIT + 250);
    assert_eq!(source.machine.sys.cart.write_cpu(0x7137, 0, 0), None);
    source.load(&mut slot).unwrap();

    for mut restored in [file_restored, pos_restored, source] {
        assert_eq!(restored.cut(), Time::nes(SPLIT));
        assert_eq!(restored.peek_cpu(0x7137), 0x5e);
        assert_eq!(restored.peek_ppu(0x234), 0x97);
        run(&mut restored, END);
        assert_eq!(digest(&mut restored), expected);
    }
}

#[test]
fn invalid_nesc_latches_are_rejected_atomically() {
    const FIELD_HEADER: usize = 7;
    let mut source = split_source();
    run(&mut source, SPLIT);
    let mut tools = source.nes_file_tools().unwrap();
    let mut portable = vec![0; tools.size_bound()];
    let len = source.nes_save_file(&mut portable, &mut tools).unwrap();
    portable.truncate(len);
    let frame = portable
        .windows(9)
        .position(|w| w == b"NESC\x03\x00\x00\x00\x01")
        .unwrap();
    let payload = frame + 23;
    let payload_end = payload + NesCartState::FILE_LEN;
    // FME-7 is the final cartridge field. The command is its first field.
    let fme7_payload = payload_end - Fme7State::FILE_LEN;
    let fme7_field = fme7_payload - FIELD_HEADER;
    assert_eq!(&portable[fme7_field..fme7_field + 2], &5u16.to_be_bytes());
    let invalid_command = fme7_payload + FIELD_HEADER;
    assert_eq!(portable[invalid_command], 13);
    portable[invalid_command] = 16;
    let checksum = xxh64(0, &portable[frame..payload_end]);
    portable[payload_end..payload_end + 8].copy_from_slice(&checksum.to_be_bytes());

    let mut positional = vec![0; source.nes_positional_len()];
    let mut scratch = source.state_scratch();
    source.nes_encode(&mut positional, &mut scratch).unwrap();
    let positional_header_len = 4 + 2 + 4 + 4 + 8 + 16 + 1 + 8;
    // The positional cartridge is last in NesScalars and ends with FME-7.
    let cart_offset = positional_header_len + NesScalars::WIRE_LEN - NesCartState::WIRE_LEN;
    assert_eq!(positional[cart_offset], 4);
    let command = cart_offset + NesCartState::WIRE_LEN - Fme7State::WIRE_LEN;
    assert_eq!(positional[command], 13);
    positional[command] = 16;

    let mut target = boot(LOOP);
    let before = digest(&mut target);
    assert_eq!(
        target.nes_load_file(&portable, &mut tools),
        Err(file::Error::Scalar(StateError::InvalidScalar))
    );
    assert_eq!(digest(&mut target), before);
    assert_eq!(
        target.nes_decode(&positional, &mut scratch),
        Err(StateError::InvalidScalar)
    );
    assert_eq!(target.cut(), Time::nes(0));
    assert_eq!(digest(&mut target), before);
}
