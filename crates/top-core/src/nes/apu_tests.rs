// SPDX-License-Identifier: MPL-2.0
//! Native DMC bus and canonical PCM witnesses (ADR-0029 §4.2, rows 5 and 8).

use alloc::{vec, vec::Vec};
use core::num::NonZeroU64;
use top_bus::av::{AudioSink, PcmBatch, audio_digest};

use super::{Core1Snapshot, DmcTransfer, NES_APU_SOURCE, Nes, NesConfig, NesConsoleProfile};
use super::{prelude::*, tests::tamper};
use crate::{Play, RunOutcome, System, Time};

const CPU: u64 = 24;
const CODE: [u8; 20] = [
    0xa9, 0x8f, 0x8d, 0x10, 0x40, // Rate 15 and IRQ enable.
    0xa9, 0x02, 0x8d, 0x12, 0x40, // Sample at $C080.
    0xa9, 0x00, 0x8d, 0x13, 0x40, // One byte.
    0xa9, 0x10, 0x8d, 0x15, 0x40, // Enable reader. Write at M2 30.
];

fn image(tail: &[u8]) -> Vec<u8> {
    let mut image = vec![0; 16 + 16_384];
    image[..5].copy_from_slice(b"NES\x1a\x01");
    let prg = &mut image[16..];
    prg[..CODE.len()].copy_from_slice(&CODE);
    prg[CODE.len()..CODE.len() + tail.len()].copy_from_slice(tail);
    prg[0x0080] = 0xff;
    prg[0x3ffc..0x3ffe].copy_from_slice(&0xc000u16.to_le_bytes());
    image
}

fn new(config: NesConfig, rom: &[u8]) -> System<Nes> {
    System::nes_power_on(config, rom, NonZeroU64::MIN).unwrap()
}

fn run(sys: &mut System<Nes>, at: u64) {
    let mut slot = sys.slot();
    let target = Time::nes(at);
    assert_eq!(
        sys.run_until(&mut Play, target, &mut slot),
        RunOutcome::Reached(target)
    );
}

#[test]
fn dmc_reader_halts_on_get_after_either_enable_phase_and_irq_is_acknowledged_by_write() {
    let rom = image(&[
        0xad, 0x15, 0x40, // Held during load, then reads DMC IRQ.
        0x85, 0x00, // Store observed status.
        0xa9, 0x00, 0x8d, 0x15, 0x40, // Acknowledge DMC IRQ.
        0x4c, 0x1e, 0xc0,
    ]);
    for (initial_put_phase, fetch) in [(false, 36), (true, 35)] {
        let mut config = NesConfig::ntsc();
        config.initial_put_phase = initial_put_phase;
        let mut sys = new(config, &rom);
        run(&mut sys, (fetch + 1) * CPU);
        assert_eq!(
            tamper(&mut sys, |m| m.dma.take_dmc_sample()),
            Some(DmcTransfer {
                address: 0xc080,
                byte: 0xff,
                m2_cycle: fetch
            })
        );
        assert_eq!(sys.peek_cpu(0x4015) & 0x90, 0x80);
        assert!(sys.machine().sample_lines().irq_low);
        run(&mut sys, 64 * CPU);
        assert_eq!(sys.peek_cpu(0) & 0x90, 0x80);
        assert_eq!(sys.peek_cpu(0x4015) & 0x90, 0);
        assert!(!sys.machine().sample_lines().irq_low);
    }
}

#[test]
fn real_dmc_repeated_read_clocks_both_controller_wirings() {
    for port in [0, 1] {
        let rom = image(&[
            0xad,
            0x16 + u8::try_from(port).unwrap(),
            0x40, // Data read on M2 34, the DMC halt.
            0x85,
            0x00, // Store controller bit.
            0x4c,
            0x19,
            0xc0,
        ]);
        for (profile, shifts, bit) in [
            (NesConsoleProfile::Nes001, 2, 1),
            (NesConsoleProfile::FamicomRf, 3, 0),
        ] {
            let mut sys = new(NesConfig::new(profile), &rom);
            tamper(&mut sys, |m| m.joy.shift[port] = 0x02);
            run(&mut sys, 56 * CPU);
            assert_eq!(
                tamper(&mut sys, |m| m.dma.take_dmc_sample()).map(|sample| sample.m2_cycle),
                Some(36)
            );
            assert_eq!(sys.machine().joy.shifts_done[port], shifts);
            assert_eq!(sys.peek_cpu(0) & 1, bit);
        }
    }
}

#[test]
fn real_dmc_load_wins_an_overlapping_oam_get() {
    // OAM write at M2 34 blocks the first DMC halt; both halt on PUT 35.
    let rom = image(&[0x8d, 0x14, 0x40, 0x4c, 0x17, 0xc0]);
    let mut system = new(NesConfig::ntsc(), &rom);
    let mut page = [0xa5; 256];
    page[0] = 3;
    page[1] = 6;
    page[255] = 9;
    assert!(tamper(&mut system, |m| m.wram.write(0, &page)));

    run(&mut system, 38 * CPU);
    assert_eq!(system.dma_state().oam_index, 1);
    assert_eq!(system.peek_oam(0), 3);
    assert_eq!(tamper(&mut system, |m| m.dma.take_dmc_sample()), None);

    run(&mut system, 40 * CPU);
    assert_eq!(system.dma_state().oam_index, 1);
    assert_eq!(
        tamper(&mut system, |m| m.dma.take_dmc_sample()),
        Some(DmcTransfer {
            address: 0xc080,
            byte: 0xff,
            m2_cycle: 38
        })
    );

    run(&mut system, 551 * CPU);
    assert_eq!(system.peek_oam(1), 6);
    assert_eq!(system.peek_oam(255), 9);
}

#[test]
fn frame_irq_first_edge_and_acknowledgement_survive_restore() {
    let mut rom = image(&[]);
    rom[16..19].copy_from_slice(&[0x4c, 0x00, 0xc0]);
    let config = NesConfig::ntsc();
    let first_irq = (3 + 29_828) * CPU;
    for cut in [first_irq - 1, first_irq, first_irq + 1] {
        let mut original = new(config, &rom);
        run(&mut original, cut);
        assert_eq!(original.peek_cpu(0x4015) & 0x40 != 0, cut > first_irq);
        let mut restored = new(config, &rom);
        let snapshot = original.nes_capture_core1_snapshot().unwrap();
        restored.nes_restore_core1_snapshot(&snapshot).unwrap();

        // Each of the next two IRQ edges can reassert after a forced status read.
        for at in [first_irq + 1, first_irq + CPU + 1, first_irq + 2 * CPU + 1] {
            for sys in [&mut original, &mut restored] {
                if sys.cut().edge < at {
                    run(sys, at);
                }
                assert!(sys.machine().sample_lines().irq_low);
                let status = tamper(sys, |m| m.cpu_bus().1.read(0x4015, false));
                assert_ne!(status & 0x40, 0);
                assert!(!sys.machine().sample_lines().irq_low);
            }
        }
        run(&mut original, first_irq + 4 * CPU + 1);
        run(&mut restored, first_irq + 4 * CPU + 1);
        assert_eq!(restored.peek_cpu(0x4015) & 0x40, 0);
        assert_eq!(
            restored.nes_capture_core1_snapshot().unwrap(),
            original.nes_capture_core1_snapshot().unwrap()
        );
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

fn audio(sys: &mut System<Nes>, at: u64, output: &mut Pcm) {
    let cut = Time::nes(at);
    assert_eq!(
        sys.nes_run_until_audio(&mut Play, cut, output),
        RunOutcome::Reached(cut)
    );
}

#[test]
fn dma_cut_witnesses_restore_identical_partial_sample_and_pcm() {
    let rom = image(&[0x8d, 0x14, 0x40, 0x4c, 0x17, 0xc0]);
    let config = NesConfig::ntsc();
    let end = 50_000;
    let mut uninterrupted = new(config, &rom);
    let mut whole = Pcm::default();
    audio(&mut uninterrupted, end, &mut whole);
    assert_eq!(NES_APU_SOURCE as u8, 13);
    assert!(whole.frames.iter().any(|frame| frame[0] != 0));

    let dma_get_effect = 39 * CPU - 1;
    let first_pcm = 39_375 / 44;
    for edge in [dma_get_effect, first_pcm] {
        for cut in [edge - 1, edge, edge + 1] {
            let mut split = Pcm::default();
            let mut before = new(config, &rom);
            audio(&mut before, cut, &mut split);
            let bytes = before.nes_capture_core1_snapshot().unwrap().encode();
            let snapshot = Core1Snapshot::decode(&bytes).unwrap();
            let mut restored = new(config, &rom);
            restored.nes_restore_core1_snapshot(&snapshot).unwrap();
            audio(&mut restored, end, &mut split);
            assert_eq!(split.frames, whole.frames);
            assert_eq!(
                audio_digest(split.first, &split.frames),
                audio_digest(whole.first, &whole.frames)
            );
            assert_eq!(
                restored.nes_capture_core1_snapshot().unwrap(),
                uninterrupted.nes_capture_core1_snapshot().unwrap()
            );
        }
    }
}
