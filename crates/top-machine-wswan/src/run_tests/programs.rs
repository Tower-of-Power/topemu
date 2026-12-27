// SPDX-License-Identifier: MPL-2.0
//! TEST1. Original cartridge programs exercising the public observations in
//! `docs/research/wswan/README.md` §14. The guest records its own readings
//! with STOS. All waits have a fixed host-side deadline, including on failure.

use top_v30mz::regs::{ZF, gpr};

use super::{Cartridge, FRAME, Machine, Model, file, image, load, out, power_on, run_to};

const MODELS: [Model; 3] = [Model::Aswan, Model::Sphinx, Model::Sphinx2];
const REPORT: usize = 0x0600;

/// Enter with the firmware-free registers, ES = 0 and DI at the report.
/// The footer selects a 16-bit bus, a 2003 with clock and a 93C46.
fn cartridge(body: &[u8]) -> Cartridge {
    let start = [0xFA, 0xFC, 0xBF, 0, 6]; // CLI, CLD, MOV DI,0600h
    let mut rom = image(&[&start[..], body, &[0xF4]].concat());
    let end = rom.len();
    rom[end - 11..].fill(0);
    rom[end - 5..end - 2].copy_from_slice(&[0x10, 4, 1]);
    Cartridge::from_rom(rom).unwrap()
}

fn report(machine: &Machine, length: usize) -> &[u8] {
    let model = machine.board.model;
    assert!(
        machine.cpu.halted,
        "{model:?} timed out at {:?}",
        machine.cpu.regs
    );
    let end = usize::from(machine.cpu.regs.gpr[gpr::DI]);
    assert_eq!(end, REPORT + length, "{model:?} incomplete report");
    &machine.board.ram.bytes()[REPORT..end]
}

/// IN AL,02h / CMP AL,line / JNE back.
fn wait_line(line: u8) -> [u8; 6] {
    [0xE4, 2, 0x3C, line, 0x75, 0xFA]
}

/// Boot registers (`WSHWTest`), the model-dependent MUL flag (U-4372),
/// and the 1000-round empty loop measured on a Color (U-4360). Read the
/// line counter on the guest bus, with the loop at an even address.
#[test]
fn wswan_boot_multiply_and_scanline_timing() {
    let body = [
        0x8C, 0xD8, 0xAB, // DS
        0x89, 0xE0, 0xAB, // SP
        0xB0, 0x11, 0xB3, 0x10, 0xF6, 0xE3, 0xAB, // 17 * 16
        0x9C, 0x58, 0xAB, // PUSHF, POP AX, STOSW
        0xBA, 2, 0, 0xB9, 0xE8, 3, // DX = line port, CX = 1000
        0xEC, 0xAA, 0x90, // starting line, align the loop
        0x90, 0x90, 0x90, 0xEC, 0x49, 0x75, 0xF9, // 3 NOP, IN AL,DX, DEC CX, JNZ
        0xEC, 0xAA, // ending line
    ];
    for model in MODELS {
        let mut machine = Machine::new(model, cartridge(&body), None);
        machine.run_frame();
        let data = report(&machine, 10);
        let ds = if model == Model::Aswan { 0xFF } else { 0xFE };
        assert_eq!(data[..6], [0, ds, 0, 0x20, 0x10, 1], "{model:?}");
        let flags = u16::from_le_bytes([data[6], data[7]]);
        assert_eq!(flags & ZF != 0, model != Model::Aswan, "{model:?}");
        let lines = data[9] - data[8];
        assert!(lines.abs_diff(54) <= 1, "{model:?}: {lines} lines");
    }
}

/// A tick with the source masked must not consume the next comparison.
/// HLT with IF clear wakes without vectoring (V30MZ quirk 11). Each wake
/// records the line, pending mask, vector and counter, then acknowledges it.
#[test]
fn wswan_stopped_timers_wake_after_ack_and_restore() {
    let mut code = out(&[(0xB0, 0x40), (0xA4, 1), (0xA6, 1)]);
    code.extend(wait_line(2));
    code.extend([0xE4, 0xB4, 0xAA]); // masked
    for (mask, counter) in [(0x80, 0xA8), (0x20, 0xAA)] {
        code.extend(out(&[(0xB2, mask)]));
        for _ in 0..2 {
            code.push(0xF4);
            for port in [2, 0xB4, 0xB0, counter] {
                code.extend([0xE4, port, 0xAA]);
            }
            code.extend(out(&[(0xB6, mask)]));
            code.extend([0xE4, 0xB4, 0xAA]); // clear until the next tick
        }
    }
    for model in MODELS {
        let boot = || power_on(model, cartridge(&code));
        let mut system = boot();
        run_to(&mut system, FRAME);
        let first = [
            0, // masked
            2, 0x80, 0x47, 1, 0, // HBlank
            3, 0x80, 0x47, 1, 0, // next HBlank
            144, 0x20, 0x45, 1, 0, // VBlank
        ];
        assert_eq!(report(system.machine(), first.len()), first, "{model:?}");
        let mut restored = boot();
        load(&mut restored, &file(&system)).unwrap();
        for run in [&mut system, &mut restored] {
            run_to(run, FRAME * 2);
            let data = report(run.machine(), first.len() + 5);
            assert_eq!(data[first.len()..], [144, 0x20, 0x45, 1, 0], "{model:?}");
        }
        assert!(file(&system) == file(&restored), "{model:?}");
    }
}

/// `WSHWTest` sweep write result. Restart more often than once per 32 lines
/// over two periods. Once writes stop, check two steps including wrap.
#[test]
fn wswan_sweep_restarts_then_wraps() {
    let mut code = out(&[(0x84, 0xFE), (0x85, 7), (0x8C, 1), (0x90, 0x44)]);
    for line in [16, 32, 48, 64] {
        code.extend(wait_line(line));
        code.extend(out(&[(0x8D, 0)]));
    }
    for line in [65, 97, 129] {
        code.extend(wait_line(line));
        code.extend([0xE5, 0x84, 0xAB]); // IN AX,84h, STOSW
    }
    for model in MODELS {
        let mut machine = Machine::new(model, cartridge(&code), None);
        machine.run_frame();
        assert_eq!(report(&machine, 6), [0xFE, 7, 0xFF, 7, 0, 0], "{model:?}");
    }
}

/// Both DMA units consume the same data. The first copied word supplies
/// the backdrop and the last byte becomes the voice sample. On ASWAN the
/// same program must leave the destination, shade and direct sample alone.
#[test]
fn wswan_dma_to_palette_and_headphones() {
    let mut code = out(&[(0x60, 0x80), (0x1C, 0x50), (1, 1)]);
    code.extend([
        0x31, 0xC0, 0x8E, 0xD8, // DS = 0
        0xC7, 6, 0, 0x10, 0x2A, 5, // [1000h] = 052Ah
        0xC7, 6, 2, 0x10, 0x77, 0x42, // [1002h] = 4277h
    ]);
    code.extend(out(&[(0x41, 0x10), (0x45, 0x12), (0x46, 4), (0x48, 0x80)]));
    code.extend([
        0xA1, 0, 0x12, 0xAB, // record the first word after DMA
        0xA3, 2, 0xFE, // palette 0, colour 1
    ]);
    code.extend(out(&[
        (0x89, 0x20),
        (0x94, 6), // full left, half right
        (0x90, 0x20),
        (0x91, 8),
        (0x4B, 0x12),
        (0x4E, 4),
        (0x52, 0x83),
    ]));
    for model in MODELS {
        let mut machine = Machine::new(model, cartridge(&code), None);
        machine.run_frame();
        machine.run_frame(); // port 60h takes effect on the next scan
        let (word, pixel, voice): (_, u16, i16) = match model {
            Model::Aswan => ([0, 0], 0xAAA, 0x20),
            Model::Sphinx | Model::Sphinx2 => ([0x2A, 5], 0x52A, 0x42),
        };
        assert_eq!(report(&machine, 2), word, "{model:?}");
        let picture = machine.board.picture.bytes();
        assert_eq!(picture.len(), 224 * 144 * 2);
        assert!(
            picture.chunks_exact(2).all(|p| p == pixel.to_be_bytes()),
            "{model:?}"
        );
        let samples = machine.board.sound.samples();
        assert_eq!(samples.len(), 318, "{model:?}");
        assert!(
            samples.iter().all(|&s| s == [voice * 32, voice * 16]),
            "{model:?}"
        );
    }
}

/// The two EEPROM ports address separate chips. Use short commands on
/// both in mono mode and poll the 2003 clock through the same guest bus.
#[test]
fn wswan_eeprom_and_clock_readback() {
    let mut code = out(&[(0xC6, 0x30), (0xC7, 1), (0xC8, 0x40)]); // enable cart writes
    for (port, data) in [(0xBA, 0x1234_u16), (0xC4, 0xABCD)] {
        let [lo, hi] = data.to_le_bytes();
        code.extend(out(&[
            (port, lo),
            (port + 1, hi),
            (port + 2, 0x42), // write word 2
            (port + 3, 1),
            (port + 4, 0x20),
        ]));
    }
    for port in [0xBA, 0xC4] {
        code.extend(out(&[(port + 2, 0x82), (port + 4, 0x10)])); // read word 2
        code.extend([0xE5, port, 0xAB]);
    }
    code.extend(out(&[(0xCA, 0x13)])); // read clock status
    code.extend([
        0xE4, 0xCA, 0xA8, 0x80, 0x74, 0xFA, 0xAA, // poll ready and record
        0xE4, 0xCB, 0xAA, 0xE4, 0xCA, 0xAA, // data and status after read
    ]);
    for model in MODELS {
        let mut machine = Machine::new(model, cartridge(&code), None);
        machine.run_frame();
        assert_eq!(
            report(&machine, 7),
            [0x34, 0x12, 0xCD, 0xAB, 0x83, 0x82, 3],
            "{model:?}"
        );
    }
}
