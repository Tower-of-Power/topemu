// SPDX-License-Identifier: MPL-2.0

use alloc::{vec, vec::Vec};
use core::num::NonZeroU64;
use top_bus::av::{
    Aperture, AudioSink, FieldInfo, FieldWriter, Parity, PcmBatch, PixelCode, SourceId, SourceLine,
    SourceSpan, audio_digest,
};
use top_cart::nes::{
    container::HardwareFields,
    loader::{self, Load},
};
use top_state::{Pod, StateError, file, xxh64};
use top_time::NesTimebase;

use super::{
    CpuReadResult, DiscreteBoard, Mirroring, Nes, NesBoardTrait, NesCartState, NesConfig,
    PpuRevision, nesv_digest, state::NesScalars,
};
use super::{prelude::*, tests::tamper};
use crate::{Play, RunOutcome, System, Time};

const INSTANCE: NonZeroU64 = NonZeroU64::MIN;
const HEADER: usize = 16;
const PRG: usize = 0x4000;
const CHR: usize = 0x2000;
const CIRAM: [u8; 2048] = [0; 2048];

fn image(mapper: u8, submapper: u8, prg: u8, chr: u8, chr_ram_shift: u8) -> Vec<u8> {
    let chr_start = HEADER + usize::from(prg) * PRG;
    let mut image = vec![0; chr_start + usize::from(chr) * CHR];
    image[..4].copy_from_slice(b"NES\x1a");
    image[4] = prg;
    image[5] = chr;
    image[6] = mapper << 4;
    image[7] = (mapper & 0xf0) | 0x08;
    image[8] = submapper << 4;
    image[11] = chr_ram_shift;
    for (bank, bytes) in (0u8..).zip(image[HEADER..chr_start].chunks_exact_mut(PRG)) {
        bytes.fill(bank);
    }
    for (bank, bytes) in (0u8..).zip(image[chr_start..].chunks_exact_mut(CHR / 2)) {
        bytes.fill(bank);
    }
    image
}

fn board(image: &[u8]) -> DiscreteBoard {
    let Load::Cartridge(cart) = loader::load(image, &HardwareFields::default()).unwrap() else {
        panic!("fixture must resolve as a cartridge");
    };
    cart.to_discrete().unwrap()
}

fn prg(board: &DiscreteBoard, addr: u16) -> u8 {
    board.peek_cpu(addr, 0).resolve(0x55)
}

#[test]
fn uxrom_switches_four_megabytes_and_retains_latches_and_chr_ram_on_reset() {
    let mut rom = image(2, 1, 0, 0, 7);
    rom[9] = 1; // 256 PRG units in NES 2.0.
    rom.resize(HEADER + 256 * PRG, 0);
    for (bank, bytes) in (0u8..=255).zip(rom[HEADER..].chunks_exact_mut(PRG)) {
        bytes.fill(bank);
    }
    let mut board = board(&rom);
    assert_eq!(prg(&board, 0x8000), 0);
    assert_eq!(prg(&board, 0xc000), 255);
    assert_eq!(board.peek_cpu(0x6000, 0xad), CpuReadResult::OpenBus);
    board.write_cpu(0xc000, 254, 1);
    let mut ciram = CIRAM;
    board.write_ppu(0x1234, 0xab, &mut ciram, 1);
    let before = board.save_state();
    assert_eq!(prg(&board, 0x8000), 254);
    assert_eq!(board.peek_ppu(0x1234, &CIRAM), 0xab);
    assert_eq!(board.save_state(), before);
    board.reset_m2_only();
    assert_eq!(board.save_state(), before);
    assert_eq!(board.peek_ppu(0x1234, &CIRAM), 0xab);
}

#[test]
fn cnrom_mirrors_16k_prg_and_selects_8k_chr() {
    let mut board = board(&image(3, 1, 1, 4, 0));
    assert_eq!(prg(&board, 0x8080), prg(&board, 0xc080));
    board.write_cpu(0xffff, 0xff, 1);
    assert_eq!(board.peek_ppu(0, &CIRAM), 6);
    assert_eq!(board.peek_ppu(0x1000, &CIRAM), 7);
}

#[test]
fn axrom_selects_bank_and_ciram_page() {
    let mut board = board(&image(7, 1, 32, 0, 7));
    let mut ciram = CIRAM;
    board.write_ppu(0x2400, 0x5a, &mut ciram, 0);
    board.write_cpu(0x8000, 0xff, 1);
    assert_eq!(prg(&board, 0x8000), 30);
    assert_eq!(board.mirroring(), Mirroring::OneScreenHigh);
    board.write_ppu(0x2800, 0xa5, &mut ciram, 1);
    assert_eq!(board.peek_ppu(0x2000, &ciram), 0xa5);
    board.write_cpu(0xffff, 0, 2);
    assert_eq!(board.mirroring(), Mirroring::OneScreenLow);
    assert_eq!(board.peek_ppu(0x2c00, &ciram), 0x5a);
}

#[test]
fn color_dreams_latches_low_two_prg_bits_and_high_four_chr_bits() {
    let mut rom = board(&image(11, 1, 16, 16, 0));
    rom.write_cpu(0x8000, 0xfe, 1);
    assert_eq!(prg(&rom, 0x8000), 4);
    assert_eq!(rom.peek_ppu(0, &CIRAM), 30);

    let mut ram = board(&image(11, 1, 4, 0, 9));
    ram.write_cpu(0x8000, 0x30, 1);
    let mut ciram = CIRAM;
    ram.write_ppu(0x1234, 0x55, &mut ciram, 1);
    ram.write_cpu(0x8000, 0, 2);
    assert_eq!(ram.peek_ppu(0x1234, &ciram), 0);
    ram.write_cpu(0x8000, 0x30, 3);
    assert_eq!(ram.peek_ppu(0x1234, &ciram), 0x55);
}

#[test]
fn mapper_34_infers_bnrom_and_samples_conflicts_from_the_old_bank() {
    let mut rom = image(34, 0, 8, 0, 7);
    // iNES has no NES 2.0 RAM fields or submapper.
    rom[7] &= 0xf0;
    rom[11] = 0;
    rom[HEADER] = 2;
    rom[HEADER + 4 * PRG] = 1;
    let mut board = board(&rom);
    board.write_cpu(0x8000, 3, 1);
    assert_eq!(prg(&board, 0x8001), 4);
    board.write_cpu(0x8000, 3, 2);
    assert_eq!(prg(&board, 0x8001), 2);
}

#[test]
fn nina001_registers_write_through_to_battery_ram_and_trainer_is_visible() {
    let mut rom = image(34, 0, 4, 4, 0);
    rom[7] &= 0xf0; // Legacy CHR-ROM selects NINA-001.
    rom[6] |= 0x06; // Battery and trainer.
    drop(rom.splice(HEADER..HEADER, [0x6a; 512]));
    let mut board = board(&rom);
    assert_eq!(prg(&board, 0x7000), 0x6a);
    assert_eq!(prg(&board, 0x71ff), 0x6a);
    assert_eq!(prg(&board, 0x7200), 0);
    assert_eq!(board.mirroring(), Mirroring::Horizontal);
    assert!(!board.nvram_dirty());
    for (address, value) in [(0x7ffd, 0xa1), (0x7ffe, 0xb2), (0x7fff, 0xc5)] {
        board.write_cpu(address, value, 1);
        assert_eq!(prg(&board, address), value);
    }
    assert_eq!(prg(&board, 0x8000), 2);
    assert_eq!(board.peek_ppu(0, &CIRAM), 2);
    assert_eq!(board.peek_ppu(0x1000, &CIRAM), 5);
    board.write_cpu(0x8000, 0, 1);
    assert_eq!(prg(&board, 0x8000), 2);
    assert!(board.nvram_dirty());
    board.clear_nvram_dirty();
    let before = board.save_state();
    board.reset_m2_only();
    assert_eq!(board.save_state(), before);
    assert_eq!(prg(&board, 0x7fff), 0xc5);
    assert!(!board.nvram_dirty());

    let system = System::nes_power_on_ines(NesConfig::ntsc(), &rom, INSTANCE).unwrap();
    let battery = system.nes_battery_ram().unwrap();
    assert_eq!(battery.len(), 8192);
    assert_eq!(battery[0x1000], 0x6a);
    assert_eq!(system.nes_initial_battery_ram(), Some(battery));
}

#[test]
fn gxrom_latches_separate_two_bit_prg_and_chr_selectors() {
    let mut board = board(&image(66, 0, 8, 4, 0));
    board.write_cpu(0x8000, 0xe9, 1);
    assert_eq!(prg(&board, 0x8000), 4);
    assert_eq!(board.peek_ppu(0, &CIRAM), 2);
}

#[test]
fn camerica_variants_keep_distinct_write_decodes_and_mirroring() {
    let mut bf9093 = board(&image(71, 0, 8, 0, 7));
    let mut bf9097 = board(&image(71, 1, 8, 0, 7));
    bf9093.write_cpu(0x9000, 2, 1);
    assert_eq!(prg(&bf9093, 0x8000), 2);
    assert_eq!(bf9093.mirroring(), Mirroring::Horizontal);

    assert_eq!(bf9097.mirroring(), Mirroring::OneScreenHigh);
    bf9097.write_cpu(0xbfff, 0x10, 1);
    assert_eq!(bf9097.mirroring(), Mirroring::OneScreenLow);
    bf9097.write_cpu(0x8000, 0, 2);
    assert_eq!(bf9097.mirroring(), Mirroring::OneScreenHigh);
    assert_eq!(prg(&bf9097, 0x8000), 0);
    bf9097.write_cpu(0xc000, 3, 3);
    assert_eq!(prg(&bf9097, 0x8000), 3);
    assert_eq!(prg(&bf9093, 0xc000), 7);
    assert_eq!(prg(&bf9097, 0xc000), 7);
}

#[test]
fn resolved_submapper_matrix_applies_conflicts_before_latching() {
    for (mapper, prg, chr, chr_ram, default_conflicts, value) in [
        (2, 8, 0, 7, false, 1),
        (3, 2, 2, 0, false, 1),
        (7, 4, 0, 7, false, 1),
        (11, 4, 2, 0, true, 0x11),
        (66, 4, 2, 0, false, 0x11),
    ] {
        for sub in 0..=2 {
            let mut board = board(&image(mapper, sub, prg, chr, chr_ram));
            let original = board.save_state();
            board.write_cpu(0x8000, value, 1); // The ROM byte at this address is 0.
            let conflicts = sub == 2 || (sub == 0 && default_conflicts);
            assert_eq!(
                board.save_state() == original,
                conflicts,
                "mapper {mapper}, submapper {sub}"
            );
        }
    }
}

fn boot() -> System<Nes> {
    let mut rom = image(2, 1, 8, 0, 7);
    // Select a nonzero bank, enable pulse 1, and loop on the selected window.
    let code = [
        0xa9, 2, 0x8d, 0, 0x80, // STA $8000
        0xa9, 1, 0x8d, 0x15, 0x40, // Enable pulse 1
        0xa9, 0xbf, 0x8d, 0, 0x40, // Select duty and constant volume
        0xa9, 0x30, 0x8d, 2, 0x40, // Pulse period low
        0xa9, 0x08, 0x8d, 3, 0x40, // Pulse period high and length reload
        0xad, 0, 0x80, 0x85, 0x10, 0x4c, 25, 0xc0,
    ];
    let fixed = HEADER + 7 * PRG;
    rom[fixed..fixed + code.len()].copy_from_slice(&code);
    let vectors = rom.len() - 6;
    rom[vectors..].copy_from_slice(&[0, 0xc0, 0, 0xc0, 0, 0xc0]);
    System::nes_power_on_ines(NesConfig::ntsc(), &rom, INSTANCE).unwrap()
}

fn run(machine: &mut System<Nes>, target: Time) {
    assert_eq!(
        machine.nes_run_until_video(&mut Play, target, &mut ()),
        RunOutcome::Reached(target)
    );
}

#[derive(Clone, Copy)]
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
            let later = Time::nes(machine.cut().edge + 251);
            run(machine, later);
            tamper(machine, |m| m.cart.write_cpu(0x8000, 3, 0));
            machine.load(&mut slot).unwrap();
        }
    }
}

#[derive(Default)]
struct Pcm {
    first: Option<u64>,
    samples: Vec<[i16; 2]>,
}

impl AudioSink for Pcm {
    fn push(&mut self, batch: PcmBatch<'_>) {
        let first = *self.first.get_or_insert(batch.first);
        assert_eq!(
            batch.first,
            first + u64::try_from(self.samples.len()).unwrap()
        );
        self.samples.extend_from_slice(batch.frames);
    }
}

#[test]
fn all_snapshot_forms_preserve_mapper_continuation_video_and_audio() {
    let target = Time::nes(8 * 341 * NesTimebase::NTSC_PPU_DOT_TICKS);
    let split = Time::nes(12_765);
    let video = |form| {
        let mut machine = boot();
        let mut ciram = CIRAM;
        tamper(&mut machine, |m| {
            m.cart.write_ppu(0x234, 0x97, &mut ciram, 0);
        });
        tamper(&mut machine, |m| {
            let ppu = &mut m.ppu;
            ppu.state.flags = 0;
            ppu.state.mask = 0x0a;
            assert!(ppu.ciram.set(0, 0x23));
            assert!(ppu.palette.write(0, &[0x0f, 0x11, 0x22, 0x33]));
        });
        let mut lines = vec![SourceLine::default(); 32];
        let mut spans = vec![SourceSpan::default(); 64];
        let mut codes = vec![PixelCode(0); 341 * 16];
        let mut writer = FieldWriter::new(&mut lines, &mut spans, &mut codes);
        if let Some(form) = form {
            assert_eq!(
                machine.nes_run_until_video(&mut Play, split, &mut writer),
                RunOutcome::Reached(split)
            );
            assert_eq!(machine.peek_cpu(0x8000), 2);
            restore(&mut machine, form);
            assert_eq!(machine.peek_cpu(0x8000), 2);
            assert_eq!(machine.peek_ppu(0x234), 0x97);
        }
        assert_eq!(
            machine.nes_run_until_video(&mut Play, target, &mut writer),
            RunOutcome::Reached(target)
        );
        let info = FieldInfo {
            index: 0,
            complete: true,
            aperture: Aperture::FullRaster,
            standard: PpuRevision::Rp2c02g.video_standard(),
            start: 0,
            end: target.edge,
            parity: Parity::Even,
            aligned: true,
            start_cut: None,
        };
        let field = writer.finish_source(info, SourceId::NesPpu, 0);
        let digest = nesv_digest(&field, machine.nes_video_metadata()).unwrap();
        let (mut scratch, mut cache) = machine.hash_tools();
        (
            machine.state_hash(&mut scratch, &mut cache).unwrap(),
            digest,
        )
    };
    let audio = |form| {
        let mut machine = boot();
        let mut pcm = Pcm::default();
        if let Some(form) = form {
            assert_eq!(
                machine.nes_run_until_audio(&mut Play, split, &mut pcm),
                RunOutcome::Reached(split)
            );
            restore(&mut machine, form);
        }
        assert_eq!(
            machine.nes_run_until_audio(&mut Play, target, &mut pcm),
            RunOutcome::Reached(target)
        );
        assert!(pcm.samples.iter().any(|sample| *sample != [0, 0]));
        audio_digest(pcm.first.unwrap(), &pcm.samples).unwrap()
    };
    let expected_video = video(None);
    let expected_audio = audio(None);
    for form in [Form::File, Form::Positional, Form::Slot] {
        assert_eq!(video(Some(form)), expected_video);
        assert_eq!(audio(Some(form)), expected_audio);
    }
}

#[test]
fn invalid_cartridge_scalars_are_rejected_before_machine_changes() {
    let mut source = boot();
    run(&mut source, Time::nes(12_765));
    let mut tools = source.nes_file_tools().unwrap();
    let mut portable = vec![0; tools.size_bound()];
    let len = source.nes_save_file(&mut portable, &mut tools).unwrap();
    portable.truncate(len);
    let frame = portable
        .windows(9)
        .position(|w| w == b"NESC\x03\x00\x00\x00\x01")
        .unwrap();
    let start = frame + 23; // File frame header.
    let end = start + NesCartState::FILE_LEN;
    let mut positional = vec![0; source.nes_positional_len()];
    let mut scratch = source.state_scratch();
    source.nes_encode(&mut positional, &mut scratch).unwrap();
    let positional_header_len = 4 + 2 + 4 + 4 + 8 + 16 + 1 + 8;
    let cart_offset = positional_header_len + NesScalars::CART_OFFSET;

    let mut target = boot();
    let (mut hash_scratch, mut cache) = target.hash_tools();
    let before = target.state_hash(&mut hash_scratch, &mut cache).unwrap();
    for (file_offset, positional_offset, bad) in [
        (7, 0, 0),  // NROM tag on a discrete cartridge.
        (22, 1, 8), // PRG bank outside the loaded geometry.
        (46, 4, 4), // Valid mirroring tag, incompatible with fixed H/V.
    ] {
        let mut file_bytes = portable.clone();
        file_bytes[start + file_offset] = bad;
        if positional_offset == 0 {
            file_bytes[start + 22] = 0;
        }
        let checksum = xxh64(0, &file_bytes[frame..end]);
        file_bytes[end..end + 8].copy_from_slice(&checksum.to_be_bytes());
        assert_eq!(
            target.nes_load_file(&file_bytes, &mut tools),
            Err(file::Error::Scalar(StateError::InvalidScalar))
        );
        let mut pos_bytes = positional.clone();
        pos_bytes[cart_offset + positional_offset] = bad;
        if positional_offset == 0 {
            pos_bytes[cart_offset + 1] = 0;
        }
        assert_eq!(
            target.nes_decode(&pos_bytes, &mut scratch),
            Err(StateError::InvalidScalar)
        );
        assert_eq!(target.cut(), Time::nes(0));
        assert_eq!(
            target.state_hash(&mut hash_scratch, &mut cache).unwrap(),
            before
        );
    }
    target.nes_load_file(&portable, &mut tools).unwrap();
    assert_eq!(target.peek_cpu(0x8000), 2);
}
