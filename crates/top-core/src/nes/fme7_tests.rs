// SPDX-License-Identifier: MPL-2.0

use alloc::{vec, vec::Vec};
use core::num::NonZeroU64;
use top_ay::{AyChip, AyOutput, VARIANT_SUNSOFT_5B, YM_DAC_TABLE};
use top_bus::av::{AudioSink, PcmBatch, audio_digest};
use top_cart::nes::{
    container::{Console, HardwareFields},
    loader::{self, Diagnostic, Load, LoadError},
};
use top_state::{MemClass, Pod, Put, StateError, StateHash, file, xxh64};
use top_time::NesTimebase;

use super::{
    AudioStrobe, CpuReadResult, ExpansionAudioRouting, Fme7Board, Mirroring, Nes, NesBoard,
    NesBoardTrait, NesCartState, NesConfig, NesConsoleProfile, Sunsoft5bAudio, Sunsoft5bState,
    scale_sunsoft5b, state::NesScalars,
};
use super::{prelude::*, tests::tamper};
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

fn unif_chunk(image: &mut Vec<u8>, tag: [u8; 4], bytes: &[u8]) {
    image.extend_from_slice(&tag);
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
        unif_chunk(&mut unif, *b"MAPR", name);
        unif_chunk(&mut unif, *b"PRG0", &rom[HEADER..chr_start]);
        unif_chunk(&mut unif, *b"CHR0", &rom[chr_start..]);
        let Load::Cartridge(resolved) = loader::load(&unif, &HardwareFields::default()).unwrap()
        else {
            panic!("UNIF fixture must resolve as a cartridge");
        };
        assert_eq!(resolved.board.expansion_audio.value, audio);
        assert!(
            !resolved
                .diagnostics
                .contains(&Diagnostic::UnsupportedExpansionAudio)
        );
        let NesBoard::Fme7(mut cart) = NesBoard::from_resolved(&resolved).unwrap() else {
            panic!("expected mapper 69 control board");
        };
        assert_eq!(cart.has_expansion_audio(), audio);
        command(&mut cart, 9, 2);
        command(&mut cart, 13, 0x81);
        cart.tick_m2(1);
        let expected_tick = audio.then_some(AudioStrobe::TickM2 { m2_cycle: 1 });
        assert_eq!(cart.audio_strobe(), expected_tick);
        assert_eq!(cart.audio_strobe(), None);
        let before = cart.save_state();
        for addr in [0xc000, 0xdfff, 0xe000, 0xffff] {
            let expected = audio.then_some(AudioStrobe::WriteReg { addr, value: 0xff });
            assert_eq!(cart.write_cpu(addr, 0xff, 1), expected);
            assert_eq!(cart.audio_strobe(), None);
        }
        assert_eq!(cart.save_state(), before);
        assert_eq!(cart.peek_cpu(0x8000, 0), CpuReadResult::Driven(2));
        assert_eq!(cart.peek_cpu(0xe000, 0), CpuReadResult::Driven(3));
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
            let (proposal, _, edges) = timing.machine().cpu.in_flight()?;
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
        let count = u16::try_from(underflow - 1).unwrap();
        tamper(&mut machine, |m| arm_irq(&mut m.cart, count));
        run(&mut machine, sample - cycle_ticks + 1);
        assert_eq!(
            machine.machine().sample_lines().irq_low,
            underflow < write_cycle
        );
        run(&mut machine, sample + 1);
        assert_eq!(machine.machine().sample_lines().irq_low, sampled);
        if underflow < write_cycle {
            assert_eq!(machine.machine().cart.save_state().fme7.irq_counter, 0xfffe);
        }
        run(&mut machine, sample + cycle_ticks + 1);
        let before = machine.machine().cart.save_state().fme7;
        assert!(!machine.machine().sample_lines().irq_low);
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
    tamper(&mut machine, |m| {
        let cart = &mut m.cart;
        command(cart, 8, 0xc0);
        assert_eq!(cart.write_cpu(0x7137, 0x5e, 0), None);
        command(cart, 0, 6);
        let mut ciram = CIRAM;
        cart.write_ppu(0x234, 0x97, &mut ciram, 0);
        arm_irq(cart, 900);
    });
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
    assert!(uninterrupted.machine().cart.irq_asserted());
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
    assert_eq!(
        tamper(&mut source, |m| m.cart.write_cpu(0x7137, 0, 0)),
        None
    );
    source.load(&mut slot).unwrap();

    for mut restored in [file_restored, pos_restored, source] {
        assert_eq!(restored.cut(), Time::nes(SPLIT));
        assert_eq!(restored.peek_cpu(0x7137), 0x5e);
        assert_eq!(restored.peek_ppu(0x234), 0x97);
        run(&mut restored, END);
        assert_eq!(digest(&mut restored), expected);
    }
}

struct Bytes(Vec<u8>);

impl Put for Bytes {
    fn put(&mut self, bytes: &[u8]) {
        self.0.extend_from_slice(bytes);
    }
}

#[derive(Default)]
struct Pcm {
    first: u64,
    frames: Vec<[i16; 2]>,
}

impl AudioSink for Pcm {
    fn push(&mut self, batch: PcmBatch<'_>) {
        if self.frames.is_empty() {
            self.first = batch.first;
        }
        assert_eq!(batch.rate, 48_000);
        assert_eq!(
            batch.first,
            self.first + u64::try_from(self.frames.len()).unwrap()
        );
        self.frames.extend_from_slice(batch.frames);
    }
}

fn image_with_submapper(prg_units: u8, chr_units: u8, prg_memory: u8, submapper: u8) -> Vec<u8> {
    let mut rom = image(prg_units, chr_units, prg_memory);
    rom[8] = submapper << 4;
    rom
}

fn boot_submapper(config: NesConfig, submapper: u8, code: &[u8]) -> System<Nes> {
    let mut rom = image_with_submapper(2, 0, 7, submapper);
    let fixed = HEADER + 3 * PRG_BANK_BYTES;
    rom[fixed..fixed + code.len()].copy_from_slice(code);
    let vectors = rom.len() - 6;
    rom[vectors..].copy_from_slice(&[0, 0xe0, 0, 0xe0, 0, 0xe0]);
    System::nes_power_on_ines(config, &rom, INSTANCE).unwrap()
}

fn emit_5b_write(code: &mut Vec<u8>, reg: u8, val: u8) {
    code.extend_from_slice(&[0xa9, reg, 0x8d, 0x00, 0xc0, 0xa9, val, 0x8d, 0x00, 0xe0]);
}

fn emit_halt_loop(code: &mut Vec<u8>) {
    let loop_addr = 0xe000u16 + u16::try_from(code.len()).unwrap();
    let [lo, hi] = loop_addr.to_le_bytes();
    code.extend_from_slice(&[0x4c, lo, hi]);
}

fn sunsoft5b_synth_program() -> Vec<u8> {
    let mut code = Vec::new();
    for &(reg, val) in &[
        (0x00u8, 0x02u8), // Tone A period = 2
        (0x01, 0x00),
        (0x02, 0x05), // Tone B period = 5
        (0x03, 0x00),
        (0x04, 0x09), // Tone C period = 9
        (0x05, 0x00),
        (0x06, 0x02), // Noise period = 2
        (0x07, 0x2c), // Tone A/B + Noise B enabled; Ch C gate always open
        (0x08, 0x10), // Channel A uses 32-step YM envelope
        (0x09, 0x0f), // Channel B fixed max volume 15
        (0x0a, 0x0a), // Channel C fixed volume 10
        (0x0b, 0x02), // Envelope period = 2
        (0x0c, 0x00),
        (0x0d, 0x0e), // Continue + Attack + Alternate (triangle envelope)
    ] {
        emit_5b_write(&mut code, reg, val);
    }
    emit_halt_loop(&mut code);
    code
}

fn run_audio(machine: &mut System<Nes>, target: u64, output: &mut Pcm) {
    let target = Time::nes(target);
    assert_eq!(
        machine.nes_run_until_audio(&mut Play, target, output),
        RunOutcome::Reached(target)
    );
}

#[test]
fn invalid_nesc_latches_are_rejected_atomically() {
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
    let start = frame + 23;
    let end = start + NesCartState::FILE_LEN;

    let mut positional = vec![0; source.nes_positional_len()];
    let mut scratch = source.state_scratch();
    source.nes_encode(&mut positional, &mut scratch).unwrap();
    let positional_header_len = 4 + 2 + 4 + 4 + 8 + 16 + 1 + 8;
    let cart_offset = positional_header_len + NesScalars::CART_OFFSET;

    let valid = source.machine().cart.save_state();
    let mut bad_command = valid;
    bad_command.fme7.command = 16;
    let mut non_cold_5b_on_silent_fme7 = valid;
    non_cold_5b_on_silent_fme7.sunsoft5b.selector = 0x07;

    let mut target = boot(LOOP);
    let before = digest(&mut target);
    for bad in [bad_command, non_cold_5b_on_silent_fme7] {
        let mut raw = Bytes(Vec::new());
        bad.put_file(&mut raw);
        let mut file_bytes = portable.clone();
        file_bytes[start..end].copy_from_slice(&raw.0);
        let checksum = xxh64(0, &file_bytes[frame..end]);
        file_bytes[end..end + 8].copy_from_slice(&checksum.to_be_bytes());
        assert_eq!(
            target.nes_load_file(&file_bytes, &mut tools),
            Err(file::Error::Scalar(StateError::InvalidScalar))
        );
        assert_eq!(digest(&mut target), before);

        raw.0.clear();
        bad.put(&mut raw);
        let mut pos_bytes = positional.clone();
        pos_bytes[cart_offset..cart_offset + NesCartState::WIRE_LEN].copy_from_slice(&raw.0);
        assert_eq!(
            target.nes_decode(&pos_bytes, &mut scratch),
            Err(StateError::InvalidScalar)
        );
        assert_eq!(target.cut(), Time::nes(0));
        assert_eq!(digest(&mut target), before);
    }
}

#[test]
fn sunsoft5b_register_select_upper_nibble_gating_and_no_gpio() {
    assert_eq!(Sunsoft5bState::cold().variant, VARIANT_SUNSOFT_5B);
    let mut unit = Sunsoft5bAudio::cold();
    assert_eq!(unit.audio_sample(), 0);
    assert_eq!(unit.save_state(), Sunsoft5bState::cold());

    // Mirrored $C000–$DFFF select and $E000–$FFFF data writes populate R0..R13.
    unit.write_reg(0xdfff, 0x07);
    unit.write_reg(0xffff, 0xff); // R7 bits 7:6 (GPIO dir) masked off on 5B.
    assert_eq!(unit.chip().peek_register(0x07), Some(0x3f));

    unit.write_reg(0xc123, 0x08);
    unit.write_reg(0xe456, 0xff); // R8 bits 7:5 masked off.
    assert_eq!(unit.chip().peek_register(0x08), Some(0x1f));

    // R14 and R15 have no GPIO hardware on Sunsoft 5B.
    for reg in [0x0eu8, 0x0f] {
        unit.write_reg(0xc000, reg);
        unit.write_reg(0xe000, 0xaa);
        assert_eq!(unit.chip().peek_register(reg), Some(0x00));
    }

    // Nonzero upper nibble in $C000–$DFFF is latched and inhibits $E000–$FFFF writes.
    let before = *unit.chip().registers();
    for gated in [0x10u8, 0x27, 0x88, 0xf0, 0xff] {
        unit.write_reg(0xc000, gated);
        assert_eq!(unit.chip().selector(), gated);
        unit.write_reg(0xe000, 0x00);
        assert_eq!(*unit.chip().registers(), before);
    }

    // Restoring zero upper nibble re-enables register writes.
    unit.write_reg(0xc000, 0x08);
    unit.write_reg(0xe000, 0x0f);
    assert_eq!(unit.chip().peek_register(0x08), Some(0x0f));
    assert_eq!(unit.output().a, YM_DAC_TABLE[31]);
    assert_eq!(unit.audio_sample(), scale_sunsoft5b(unit.output()));
    assert_eq!(unit.audio_sample(), 10_922);

    // Three full-volume channels map monotonically to Q15 peak i16::MAX (32_767).
    unit.write_reg(0xc000, 0x09);
    unit.write_reg(0xe000, 0x0f);
    unit.write_reg(0xc000, 0x0a);
    unit.write_reg(0xe000, 0x0f);
    assert_eq!(unit.output().mix, 98_301);
    assert_eq!(unit.audio_sample(), i16::MAX);

    // Verify full-system write-only behavior: $C000–$FFFF CPU reads still return PRG-ROM.
    let mut code = Vec::new();
    emit_5b_write(&mut code, 0x07, 0x3f);
    emit_5b_write(&mut code, 0x08, 0x0f);
    emit_5b_write(&mut code, 0x88, 0x00); // Upper nibble nonzero -> must not clear R8.
    emit_halt_loop(&mut code);
    let mut sys = boot_submapper(NesConfig::new(NesConsoleProfile::FamicomRf), 1, &code);
    run(&mut sys, 80 * NesTimebase::NTSC_CPU_TICKS);
    let psg = sys.nes_sunsoft5b().expect("5B unit mounted on 69.1");
    assert_eq!(psg.chip().selector(), 0x88);
    assert_eq!(psg.chip().peek_register(0x08), Some(0x0f));
    assert_eq!(sys.nes_expansion_sample(), 10_922);
    assert_eq!(sys.peek_cpu(0xe000), 0xa9); // First opcode byte of fixed bank.
}

#[test]
fn sunsoft5b_tone_noise_envelope_and_log_volume_match_top_ay() {
    // Check all 32 YM/5B envelope DAC steps and all 16 fixed volumes against S-NES-EXP / top-ay.
    for fixed in 0u8..16 {
        let mut unit = Sunsoft5bAudio::cold();
        unit.write_reg(0xc000, 0x07);
        unit.write_reg(0xe000, 0x3f); // All gates open (tone & noise disabled).
        unit.write_reg(0xc000, 0x08);
        unit.write_reg(0xe000, fixed);
        let expected_dac = if fixed == 0 {
            0
        } else {
            YM_DAC_TABLE[usize::from(fixed * 2 + 1)]
        };
        assert_eq!(unit.output(), AyOutput::from_channels([expected_dac, 0, 0]));
        assert_eq!(unit.audio_sample(), scale_sunsoft5b(unit.output()));
    }

    // Run real 6502 code on a 69.1 Famicom RF machine and verify cycle-exact cadence
    // against an independent AyChip(Sunsoft5b) across tone, noise, and 32-step envelope.
    let code = sunsoft5b_synth_program();
    let cpu_ticks = NesTimebase::NTSC_CPU_TICKS;
    let mut sys = boot_submapper(NesConfig::new(NesConsoleProfile::FamicomRf), 1, &code);
    // Let the 14 register writes complete and settle into the JMP loop.
    let setup_cycles = 220u64;
    run(&mut sys, setup_cycles * cpu_ticks);

    let psg = sys.nes_sunsoft5b().expect("5B PSG mounted");
    assert_eq!(psg.chip().peek_register(0x00), Some(0x02));
    assert_eq!(psg.chip().peek_register(0x02), Some(0x05));
    assert_eq!(psg.chip().peek_register(0x04), Some(0x09));
    assert_eq!(psg.chip().peek_register(0x06), Some(0x02));
    assert_eq!(psg.chip().peek_register(0x07), Some(0x2c));
    assert_eq!(psg.chip().peek_register(0x08), Some(0x10));
    assert_eq!(psg.chip().peek_register(0x09), Some(0x0f));
    assert_eq!(psg.chip().peek_register(0x0a), Some(0x0a));
    assert_eq!(psg.chip().peek_register(0x0b), Some(0x02));
    assert_eq!(psg.chip().peek_register(0x0d), Some(0x0e));

    let mut reference = AyChip::from_snapshot(&psg.chip().snapshot()).unwrap();
    let mut saw_tone_change = false;
    let mut saw_noise_change = false;
    let mut saw_env_change = false;
    let mut saw_nonzero = false;
    let start_tone = reference.tone_bits();
    let start_lfsr = reference.lfsr();
    let start_env = reference.env_level();

    for step in 1..=512u64 {
        run(&mut sys, (setup_cycles + step) * cpu_ticks);
        let expected_out = reference.tick_m2(1);
        let live = sys.nes_sunsoft5b().unwrap();
        assert_eq!(live.output(), expected_out, "M2 step {step}");
        assert_eq!(
            sys.nes_expansion_sample(),
            scale_sunsoft5b(expected_out),
            "scaled sample at M2 step {step}"
        );
        saw_tone_change |= live.chip().tone_bits() != start_tone;
        saw_noise_change |= live.chip().lfsr() != start_lfsr;
        saw_env_change |= live.chip().env_level() != start_env;
        saw_nonzero |= sys.nes_expansion_sample() > 0;
    }
    assert!(saw_tone_change);
    assert!(saw_noise_change);
    assert!(saw_env_change);
    assert!(saw_nonzero);

    // Console soft reset retains Sunsoft 5B PSG state and held sample (U-1151).
    let before_state = sys.nes_sunsoft5b().unwrap().save_state();
    let before_sample = sys.nes_expansion_sample();
    sys.nes_reset();
    assert_eq!(sys.nes_sunsoft5b().unwrap().save_state(), before_state);
    assert_eq!(sys.nes_expansion_sample(), before_sample);
}

#[test]
fn fme7_vs_sunsoft5b_gating_and_expansion_audio_routing() {
    let code = sunsoft5b_synth_program();
    let horizon = 25_000u64;

    // Submapper 69.3 is refused as an unsupported submapper.
    let bad_sub = image_with_submapper(2, 0, 0, 3);
    assert_eq!(
        loader::load(&bad_sub, &HardwareFields::default()),
        Err(LoadError::UnsupportedSubmapper {
            mapper: 69,
            submapper: 3
        })
    );

    // 69.0 (fallback) and 69.2 (silent FME-7/5A) never mount 5B audio even on Famicom RF.
    for silent_sub in [0u8, 2] {
        let silent_rom = image_with_submapper(2, 0, 0, silent_sub);
        let Load::Cartridge(silent_resolved) =
            loader::load(&silent_rom, &HardwareFields::default()).unwrap()
        else {
            panic!("mapper 69 fixture must resolve");
        };
        assert!(!silent_resolved.board.expansion_audio.value);
        assert_eq!(silent_resolved.console.value, Console::Nes);
        assert!(silent_resolved.diagnostics.is_empty());

        let mut sys = boot_submapper(
            NesConfig::new(NesConsoleProfile::FamicomRf),
            silent_sub,
            &code,
        );
        assert!(sys.nes_sunsoft5b().is_none());
        let mut pcm = Pcm::default();
        run_audio(&mut sys, horizon, &mut pcm);
        assert_eq!(sys.nes_expansion_sample(), 0);
        assert!(!pcm.frames.is_empty());
        assert!(pcm.frames.iter().all(|&frame| frame == [0, 0]));
    }

    // 69.1 resolves audible 5B with Famicom default console and zero unsupported diagnostics.
    let audible_rom = image_with_submapper(2, 0, 0, 1);
    let Load::Cartridge(audible_resolved) =
        loader::load(&audible_rom, &HardwareFields::default()).unwrap()
    else {
        panic!("69.1 fixture must resolve");
    };
    assert!(audible_resolved.board.expansion_audio.value);
    assert_eq!(audible_resolved.console.value, Console::Famicom);
    assert!(audible_resolved.diagnostics.is_empty());

    // Stock NES-001 (StockNesNone) steps the 5B chip internally but mutes its mixer return.
    let mut stock_nes = boot_submapper(NesConfig::ntsc(), 1, &code);
    assert!(stock_nes.nes_sunsoft5b().is_some());
    let mut pcm_stock = Pcm::default();
    run_audio(&mut stock_nes, horizon, &mut pcm_stock);
    assert!(stock_nes.nes_expansion_sample() > 0);
    assert!(pcm_stock.frames.iter().all(|&frame| frame == [0, 0]));

    // Routed consoles (Famicom RF, AV Famicom, modded NES-001, adapter passthrough)
    // emit non-zero 48 kHz PCM and carry distinct machine identities.
    let routed_configs = [
        NesConfig::new(NesConsoleProfile::FamicomRf),
        NesConfig::new(NesConsoleProfile::AvFamicom),
        NesConfig::ntsc().with_expansion_routing(ExpansionAudioRouting::Nes001ExpAudioMod),
        NesConfig::ntsc().with_expansion_routing(ExpansionAudioRouting::AdapterPassthrough),
    ];
    let mut fingerprints = Vec::new();
    let mut routed_digests = Vec::new();
    for config in routed_configs {
        let mut sys = boot_submapper(config, 1, &code);
        fingerprints.push(sys.nes_identity_fingerprint());
        let mut pcm = Pcm::default();
        run_audio(&mut sys, horizon, &mut pcm);
        assert!(pcm.frames.iter().any(|&frame| frame[0] != 0));
        routed_digests.push(audio_digest(pcm.first, &pcm.frames));
    }
    // All four NTSC routed configs produce identical canonical AUD1 PCM for this audio-only loop.
    for &aud in &routed_digests[1..] {
        assert_eq!(aud, routed_digests[0]);
    }
    assert_ne!(
        routed_digests[0],
        audio_digest(pcm_stock.first, &pcm_stock.frames)
    );
    for (i, lhs) in fingerprints.iter().enumerate() {
        for rhs in &fingerprints[i + 1..] {
            assert_ne!(lhs, rhs);
        }
    }
}

#[test]
fn sunsoft5b_split_and_restore_matches_audio_and_machine_digests() {
    let code = sunsoft5b_synth_program();
    let config = NesConfig::new(NesConsoleProfile::FamicomRf);
    let end = 32_000u64;

    let mut uninterrupted = boot_submapper(config, 1, &code);
    let mut whole_pcm = Pcm::default();
    run_audio(&mut uninterrupted, end, &mut whole_pcm);
    let expected_audio = audio_digest(whole_pcm.first, &whole_pcm.frames);
    let expected_hash = digest(&mut uninterrupted);
    let expected_psg = uninterrupted.nes_sunsoft5b().unwrap().save_state();
    assert!(whole_pcm.frames.iter().any(|&frame| frame[0] != 0));

    // Cut mid-div2, mid-prescaler, and mid-48kHz-sample across File, Positional, and Slot.
    for split in [5_313u64, 12_765, 19_001] {
        let mut source = boot_submapper(config, 1, &code);
        let mut prefix_pcm = Pcm::default();
        run_audio(&mut source, split, &mut prefix_pcm);

        let mut tools = source.nes_file_tools().unwrap();
        let mut portable = vec![0; tools.size_bound()];
        let len = source.nes_save_file(&mut portable, &mut tools).unwrap();

        let mut scratch = source.state_scratch();
        let mut positional = vec![0; source.nes_positional_len()];
        source.nes_encode(&mut positional, &mut scratch).unwrap();

        let mut slot = source.slot();
        source.save(&mut slot).unwrap();

        let mut file_restored = boot_submapper(config, 1, &code);
        file_restored
            .nes_load_file(&portable[..len], &mut tools)
            .unwrap();
        let mut pos_restored = boot_submapper(config, 1, &code);
        pos_restored.nes_decode(&positional, &mut scratch).unwrap();
        // Advance `source` past the split before restoring its slot.
        run(&mut source, split + 317);
        source.load(&mut slot).unwrap();

        for mut restored in [file_restored, pos_restored, source] {
            assert_eq!(restored.cut(), Time::nes(split));
            let mut resumed_pcm = Pcm {
                first: prefix_pcm.first,
                frames: prefix_pcm.frames.clone(),
            };
            run_audio(&mut restored, end, &mut resumed_pcm);
            assert_eq!(resumed_pcm.frames, whole_pcm.frames);
            assert_eq!(
                audio_digest(resumed_pcm.first, &resumed_pcm.frames),
                expected_audio
            );
            assert_eq!(restored.nes_sunsoft5b().unwrap().save_state(), expected_psg);
            assert_eq!(digest(&mut restored), expected_hash);
        }
    }
}

fn encode_sunsoft5b_fixture(
    source: &System<Nes>,
) -> (Vec<u8>, usize, usize, Vec<u8>, usize, NesCartState) {
    let mut tools = source.nes_file_tools().unwrap();
    let mut portable = vec![0; tools.size_bound()];
    let len = source.nes_save_file(&mut portable, &mut tools).unwrap();
    portable.truncate(len);

    let frame = portable
        .windows(9)
        .position(|w| w == b"NESC\x03\x00\x00\x00\x01")
        .unwrap();
    let start = frame + 23;

    let mut positional = vec![0; source.nes_positional_len()];
    let mut scratch = source.state_scratch();
    source.nes_encode(&mut positional, &mut scratch).unwrap();
    let positional_header_len = 4 + 2 + 4 + 4 + 8 + 16 + 1 + 8;
    let cart_offset = positional_header_len + NesScalars::CART_OFFSET;

    let mut valid = source.machine().cart.save_state();
    valid.sunsoft5b = source.nes_sunsoft5b().unwrap().save_state();
    (portable, frame, start, positional, cart_offset, valid)
}

#[test]
fn invalid_sunsoft5b_cart_snapshots_are_rejected_atomically() {
    let code = sunsoft5b_synth_program();
    let config = NesConfig::new(NesConsoleProfile::FamicomRf);
    let mut source = boot_submapper(config, 1, &code);
    run(&mut source, 12_765);
    assert!(source.nes_expansion_sample() > 0);

    let (portable, frame, start, positional, cart_offset, valid) =
        encode_sunsoft5b_fixture(&source);
    let end = start + NesCartState::FILE_LEN;

    let mut bad_variant = valid;
    bad_variant.sunsoft5b.variant = 0; // AY-3-8910 tag instead of Sunsoft 5B (3).
    let mut bad_r14 = valid;
    bad_r14.sunsoft5b.regs[14] = 1; // Absent GPIO A register on 5B.
    let mut bad_r7_gpio = valid;
    bad_r7_gpio.sunsoft5b.regs[7] |= 0x40; // Unused GPIO direction bit on 5B.
    let mut bad_lfsr = valid;
    bad_lfsr.sunsoft5b.lfsr = 0; // Zero LFSR forbidden.
    let mut bad_div_phase = valid;
    bad_div_phase.sunsoft5b.clock_div_phase = 2; // Out-of-range divide-by-2 phase.
    let mut bad_held = valid;
    bad_held.sunsoft5b.held[0] ^= 1; // Inconsistent with live register/gate state.

    let mut target = boot_submapper(config, 1, &code);
    let mut tools = target.nes_file_tools().unwrap();
    let mut scratch = target.state_scratch();
    let before_hash = digest(&mut target);
    let before_psg = target.nes_sunsoft5b().unwrap().save_state();
    for bad in [
        bad_variant,
        bad_r14,
        bad_r7_gpio,
        bad_lfsr,
        bad_div_phase,
        bad_held,
    ] {
        let mut raw = Bytes(Vec::new());
        bad.put_file(&mut raw);
        let mut file_bytes = portable.clone();
        file_bytes[start..end].copy_from_slice(&raw.0);
        let checksum = xxh64(0, &file_bytes[frame..end]);
        file_bytes[end..end + 8].copy_from_slice(&checksum.to_be_bytes());
        assert_eq!(
            target.nes_load_file(&file_bytes, &mut tools),
            Err(file::Error::Scalar(StateError::InvalidScalar))
        );
        assert_eq!(target.cut(), Time::nes(0));
        assert_eq!(target.nes_sunsoft5b().unwrap().save_state(), before_psg);
        assert_eq!(digest(&mut target), before_hash);

        raw.0.clear();
        bad.put(&mut raw);
        let mut pos_bytes = positional.clone();
        pos_bytes[cart_offset..cart_offset + NesCartState::WIRE_LEN].copy_from_slice(&raw.0);
        assert_eq!(
            target.nes_decode(&pos_bytes, &mut scratch),
            Err(StateError::InvalidScalar)
        );
        assert_eq!(target.cut(), Time::nes(0));
        assert_eq!(target.nes_sunsoft5b().unwrap().save_state(), before_psg);
        assert_eq!(digest(&mut target), before_hash);
    }
}

#[test]
fn mismatched_sunsoft5b_sample_and_board_identity_are_rejected_atomically() {
    let code = sunsoft5b_synth_program();
    let config = NesConfig::new(NesConsoleProfile::FamicomRf);
    let mut source = boot_submapper(config, 1, &code);
    run(&mut source, 12_765);
    assert!(source.nes_expansion_sample() > 0);

    let (portable, _, _, positional, cart_offset, _) = encode_sunsoft5b_fixture(&source);
    let mut target = boot_submapper(config, 1, &code);
    let mut tools = target.nes_file_tools().unwrap();
    let mut scratch = target.state_scratch();
    let before_hash = digest(&mut target);

    // Tampering expansion_sample to disagree with sunsoft5b.held is rejected atomically.
    let bad_sample = source.nes_expansion_sample().wrapping_add(1).to_be_bytes();
    let nesb_frame = portable
        .windows(9)
        .position(|w| w == b"NESB\x00\x00\x00\x00\x01")
        .unwrap();
    let nesb_len = usize::try_from(u32::from_be_bytes(
        portable[nesb_frame + 19..nesb_frame + 23]
            .try_into()
            .unwrap(),
    ))
    .unwrap();
    let nesb_end = nesb_frame + 23 + nesb_len;
    // The NESB v7 shutter field follows expansion_sample, with a 7-byte field header.
    let sample_end = nesb_end - (7 + super::shutter::Shutter::FILE_LEN);
    let sample_range = sample_end - i16::FILE_LEN..sample_end;
    assert_eq!(
        &portable[sample_range.clone()],
        &source.nes_expansion_sample().to_be_bytes()
    );
    let mut bad_file_sample = portable.clone();
    bad_file_sample[sample_range].copy_from_slice(&bad_sample);
    let nesb_crc = xxh64(0, &bad_file_sample[nesb_frame..nesb_end]);
    bad_file_sample[nesb_end..nesb_end + 8].copy_from_slice(&nesb_crc.to_be_bytes());
    assert_eq!(
        target.nes_load_file(&bad_file_sample, &mut tools),
        Err(file::Error::Scalar(StateError::InvalidScalar))
    );
    assert_eq!(digest(&mut target), before_hash);

    let exp_sample_offset = cart_offset - i16::WIRE_LEN;
    assert_eq!(
        &positional[exp_sample_offset..cart_offset],
        &source.nes_expansion_sample().to_be_bytes()
    );
    let mut bad_pos_sample = positional;
    bad_pos_sample[exp_sample_offset..cart_offset].copy_from_slice(&bad_sample);
    assert_eq!(
        target.nes_decode(&bad_pos_sample, &mut scratch),
        Err(StateError::InvalidScalar)
    );
    assert_eq!(digest(&mut target), before_hash);

    // Loading a 69.1 File snapshot into a silent 69.0 FME-7 machine fails on board identity.
    let mut silent = boot_submapper(config, 0, &code);
    let mut silent_tools = silent.nes_file_tools().unwrap();
    let silent_before = digest(&mut silent);
    assert!(silent.nes_load_file(&portable, &mut silent_tools).is_err());
    assert_eq!(digest(&mut silent), silent_before);
}
