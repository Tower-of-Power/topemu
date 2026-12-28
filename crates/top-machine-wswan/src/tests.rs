// SPDX-License-Identifier: MPL-2.0
//! Unit tests. The programs are written here, byte by byte; no cartridge
//! image is needed.

extern crate std;

use std::{boxed::Box, vec, vec::Vec};

use top_v30mz::Bus;
use top_wswan::{
    cart::{Mapper, SaveType},
    eeprom::Part,
    keys::{Button, Held},
    model::Model,
    timing,
    video::{LINE_DOTS, VideoMode},
};

use crate::{Board, Cartridge, Machine, board::OPEN_MEMORY_VALUE, cartridge::ImageTooSmall};

const ROM_BYTES: usize = 0x2_0000;

/// A 128 KiB cartridge that starts `program` at `4000:0000`, the first byte
/// of the image, with `handler` at `4000:0040`.
fn cartridge(program: &[u8], handler: &[u8]) -> Box<[u8]> {
    let mut rom = vec![0u8; ROM_BYTES];
    rom[..program.len()].copy_from_slice(program);
    rom[0x40..0x40 + handler.len()].copy_from_slice(handler);
    let start = ROM_BYTES - 16;
    rom[start..start + 5].copy_from_slice(&[0xEA, 0x00, 0x00, 0x00, 0x40]);
    // The 16-bit bus without a wait state.
    rom[start + 12] = 0x04;
    rom.into_boxed_slice()
}

/// A 2003 board with `save` bytes of save RAM.
fn slot(rom: Box<[u8]>, save: u32) -> Cartridge {
    Cartridge::new(rom, Mapper::Bandai2003, SaveType::Ram { bytes: save })
}

fn board(model: Model) -> Board {
    let mut rom: Vec<u8> = (0..ROM_BYTES)
        .map(|at| (at >> 8) as u8 ^ at as u8)
        .collect();
    // The 16-bit bus without a wait state.
    rom[ROM_BYTES - 4] = 0x04;
    Board::new(model, slot(rom.into_boxed_slice(), 0x8000), None)
}

fn write_ports(board: &mut Board, writes: &[(u16, u8)]) {
    for &(port, value) in writes {
        board.port_out(port, value, 0);
    }
}

/// Colour word of a panel shade.
const fn grey(shade: u16) -> u16 {
    (15 - shade) * 0x111
}

// --- Whole machine -------------------------------------------------------

/// The program sets the shade table and the background and halts; the
/// picture is the background shade everywhere.
#[test]
fn program_sets_the_background() {
    for model in [Model::Aswan, Model::Sphinx, Model::Sphinx2] {
        // MOV AL, 0x54; OUT 0x1E, AL; MOV AL, 5; OUT 0x01, AL; CLI; HLT.
        let program = [0xB0, 0x54, 0xE6, 0x1E, 0xB0, 0x05, 0xE6, 0x01, 0xFA, 0xF4];
        let mut machine = Machine::new(model, slot(cartridge(&program, &[]), 0), None);
        assert_eq!(dots(&machine.board).len(), LINE_DOTS * 144);
        machine.run_frame();
        assert!(dots(&machine.board).iter().all(|&dot| dot == grey(5)));
        assert!(machine.cpu.halted);
        assert_eq!(machine.board.line, 0);
    }
}

/// The vertical blank interrupt reaches the handler once per frame, through
/// the vector base, the enable port and the acknowledge port.
#[test]
fn vertical_blank_interrupt() {
    let program = [
        0x31, 0xC0, 0x8E, 0xD8, // XOR AX, AX; MOV DS, AX
        0xC7, 0x06, 0x18, 0x01, 0x40, 0x00, // MOV WORD [0x0118], 0x0040
        0xC7, 0x06, 0x1A, 0x01, 0x00, 0x40, // MOV WORD [0x011A], 0x4000
        0xB0, 0x40, 0xE6, 0xB0, // MOV AL, 0x40; OUT 0xB0, AL
        0xB0, 0x40, 0xE6, 0xB2, // MOV AL, 0x40; OUT 0xB2, AL
        0xFB, 0xF4, 0xEB, 0xFD, // STI; HLT; JMP to the HLT
    ];
    let handler = [
        0xFE, 0x06, 0x00, 0x02, // INC BYTE [0x0200]
        0x50, 0xB0, 0x40, 0xE6, 0xB6, 0x58, 0xCF, // acknowledge; IRET
    ];
    let mut machine = Machine::new(Model::Aswan, slot(cartridge(&program, &handler), 0), None);
    for frames in 1..=3 {
        machine.run_frame();
        assert_eq!(machine.board.ram.bytes()[0x0200], frames);
    }
    assert_eq!(machine.cpu.regs.gpr[4], 0x2000);
}

/// A frame takes the documented number of processor clocks: a loop of known
/// length runs the expected number of times.
#[test]
fn frame_length_in_clocks() {
    // WAIT (10 clocks, in which the prefetch queue fills); INC AX (1 clock);
    // JMP back to the start (4 clocks).
    let mut machine = Machine::new(
        Model::Aswan,
        slot(cartridge(&[0x9B, 0x40, 0xEB, 0xFC], &[]), 0),
        None,
    );
    let start = machine.cpu.regs.gpr[0];
    machine.run_frame();
    let turns = u32::from(machine.cpu.regs.gpr[0].wrapping_sub(start));
    let expected = timing::CLOCKS_PER_FRAME / 15;
    assert!(turns.abs_diff(expected) <= 2, "{turns} of {expected}");
}

/// The same program gives the same state twice.
#[test]
fn runs_are_repeatable() {
    let run = || {
        // INC BYTE [BX]; INC BX; JMP to the start.
        let program = [0xFE, 0x07, 0x43, 0xEB, 0xFB];
        let mut machine = Machine::new(Model::Sphinx, slot(cartridge(&program, &[]), 0), None);
        machine.run_frame();
        machine.run_frame();
        (machine.scalars(), machine.board.ram.bytes().to_vec())
    };
    assert_eq!(run(), run());
}

// --- Memory --------------------------------------------------------------

/// Upper internal RAM exists in colour mode only.
#[test]
fn internal_ram_depends_on_the_mode() {
    let mut board = board(Model::Sphinx);
    board.write(0x0_4000, 0x55, 0);
    assert_eq!(board.read(0x0_4000, 0), OPEN_MEMORY_VALUE);
    board.port_out(0x60, 0x80, 0);
    assert_eq!(board.read(0x0_4000, 0), 0x00);
    board.write(0x0_4000, 0x55, 0);
    assert_eq!(board.read(0x0_4000, 0), 0x55);
    // The mono chip has no port 0x60.
    let mut mono = Board::new(Model::Aswan, slot(Box::default(), 0), None);
    mono.port_out(0x60, 0x80, 0);
    assert!(!mono.colour_mode());
    assert_eq!(mono.video_mode(), VideoMode::Mono);
}

/// The boot ROM covers the reset vector until port `0xA0` bit 0 is set, and
/// cannot come back.
#[test]
fn boot_rom_lock_out() {
    let mut boot = vec![0u8; 0x1000];
    boot[0xFF0] = 0xB7;
    let rom = cartridge(&[], &[]);
    let mut board = Board::new(Model::Aswan, slot(rom, 0), Some(boot.into_boxed_slice()));
    assert_eq!(board.read(0xF_FFF0, 0), 0xB7);
    board.port_out(0xA0, 0x05, 0);
    assert_eq!(board.read(0xF_FFF0, 0), 0xEA);
    board.port_out(0xA0, 0x04, 0);
    assert_eq!(board.read(0xF_FFF0, 0), 0xEA);
}

/// Save RAM, ROM banks and the wait states of the cartridge bus.
#[test]
fn cartridge_windows() {
    let mut board = board(Model::Sphinx);
    board.port_out(0x60, 0x00, 0);
    board.write(0x1_0123, 0x77, 0);
    assert_eq!(board.read(0x1_0123, 0), 0x77);
    // The 32 KiB repeat inside the 64 KiB window.
    assert_eq!(board.read(0x1_8123, 0), 0x77);
    assert_eq!(board.take_wait(), 0);
    board.port_out(0x60, 0x02, 0);
    board.read(0x1_0123, 0);
    assert_eq!(board.take_wait(), 1);
    // ROM bank 0 of a 128 KiB image, then bank 1.
    board.port_out(0xC2, 0x00, 0);
    assert_eq!(board.read(0x2_0102, 0), 0x01 ^ 0x02);
    board.port_out(0xC2, 0x01, 0);
    assert_eq!(board.port_in(0xC2, 0), 0x01);
    assert_eq!(board.read(0x2_0302, 0), 0x03 ^ 0x02);
    assert_eq!(board.take_wait(), 0);
    board.port_out(0xA0, 0x0C, 0);
    board.read(0x2_0000, 0);
    assert_eq!(board.take_wait(), 1);
    // The mono chip always waits on save RAM.
    let mut mono = Board::new(Model::Aswan, slot(Box::default(), 0x2000), None);
    mono.read(0x1_0000, 0);
    assert_eq!(mono.take_wait(), 1);
}

/// Clocks a word takes more than a byte without a wait state, and what an
/// instruction fetch brings, on each bus.
#[test]
fn bus_widths() {
    // A port, its value, an address and what is expected there.
    let cases = [
        // Internal RAM, and the save RAM without and with its wait state.
        (0x60, 0x00, 0x0_0100, 0, true),
        (0x60, 0x00, 0x1_0100, 1, false),
        (0x60, 0x02, 0x1_0100, 3, false),
        // The ROM on both bus widths and with the wait state.
        (0xA0, 0x04, 0x2_0100, 0, true),
        (0xA0, 0x0C, 0x2_0100, 1, true),
        (0xA0, 0x00, 0x2_0100, 1, false),
        (0xA0, 0x08, 0x2_0100, 3, false),
    ];
    for (port, value, address, wait, word) in cases {
        let mut board = board(Model::Sphinx);
        board.port_out(port, value, 0);
        let expected = u16::from_le_bytes([board.read(address, 0), board.read(address + 1, 0)]);
        board.take_wait();
        assert_eq!(board.read_word(address, 0), expected);
        assert_eq!(board.take_wait(), wait, "{port:#x} {value:#x} {address:#x}");
        board.write_word(address, expected, 0);
        assert_eq!(board.take_wait(), wait, "{port:#x} {value:#x} {address:#x}");
        let fetched = board.fetch(address);
        assert_eq!(fetched.low, expected as u8);
        assert_eq!(fetched.high, word.then_some((expected >> 8) as u8));
        assert_eq!(board.fetch(address + 1).high, None);
        // Reading ahead costs the processor's own accesses nothing.
        assert_eq!(board.take_wait(), 0);
    }
    // The ports of the cartridge are on an 8-bit bus with a wait state of
    // their own; those of the system chip are not.
    for (value, byte, word) in [(0x00, 0, 1), (0x08, 1, 3)] {
        let mut board = board(Model::Sphinx);
        board.port_out(0x60, value, 0);
        board.port_in(0xC2, 0);
        assert_eq!(board.take_wait(), byte);
        board.port_in_word(0xC2, 0);
        assert_eq!(board.take_wait(), word);
        board.port_out_word(0xC2, 0x0100, 0);
        assert_eq!(board.take_wait(), word);
        board.port_in_word(0x10, 0);
        assert_eq!(board.take_wait(), 0);
    }
}

/// Instruction fetches see a bank, the bus width and the wait state change at
/// once, on images with and without room for a whole bank, and never the ROM
/// under the boot ROM.
#[test]
fn fetches_follow_the_mapping() {
    let mut board = board(Model::Sphinx);
    for (port, value) in [
        (0xC2, 0),
        (0xC2, 1),
        (0xA0, 0x0C),
        (0xA0, 0x00),
        (0xA0, 0x04),
    ] {
        board.port_out(port, value, 0);
        for address in [0x2_0302, 0x2_0303, 0x2_FFFE, 0x3_0000, 0x4_1234, 0xF_FFF0] {
            let fetched = board.fetch(address);
            board.take_wait();
            assert_eq!(fetched.low, board.read(address, 0), "{address:#x}");
            assert_eq!(fetched.wait, board.take_wait());
            let high = fetched.high.unwrap_or_else(|| board.read(address + 1, 0));
            assert_eq!(high, board.read(address + 1, 0), "{address:#x}");
        }
    }
    let boot = vec![0x5A; Model::Aswan.boot_rom_bytes() as usize].into_boxed_slice();
    let rom = cartridge(&[], &[]);
    let mut board = Board::new(Model::Aswan, slot(rom, 0), Some(boot));
    assert_eq!(board.fetch(0xF_0000).low, 0);
    assert_eq!(board.fetch(0xF_FFF0).low, 0x5A);
    board.port_out(0xA0, 0x05, 0);
    assert_eq!(board.fetch(0xF_FFF0).low, 0xEA);
}

// --- Ports ---------------------------------------------------------------

#[test]
fn unmapped_port_reads_open_bus() {
    let mut board = board(Model::Aswan);
    assert_eq!(board.port_in(0x0100, 0), 0x90);
    assert_eq!(board.port_in(0x00C4, 0), 0x90);
    // The colour chips answer the same in mono mode and zero in colour mode.
    let mut board = self::board(Model::Sphinx);
    assert_eq!(board.port_in(0x0100, 0), 0x90);
    board.port_out(0x60, 0x80, 0);
    assert_eq!(board.port_in(0x0100, 0), 0x00);
}

/// Every system chip port on every model: a port without a register reads
/// open bus after a write, and the masks of the system registers hold.
#[test]
fn system_ports_after_a_write() {
    for model in [Model::Aswan, Model::Sphinx, Model::Sphinx2] {
        for index in 0..=0xB7u8 {
            let mut board = self::board(model);
            board.port_out(u16::from(index), 0xFF, 0);
            let read = board.port_in(u16::from(index), 0);
            if !top_wswan::map::soc_port_exists(model, index) {
                assert_eq!(read, 0x90, "{model:?} port {index:#04x}");
            }
        }
        let after = |index: u16, value: u8| {
            let mut board = self::board(model);
            board.port_out(index, value, 0);
            board.port_in(index, 0)
        };
        let colour = model.is_colour();
        assert_eq!(after(0x60, 0x7F), if colour { 0x6F } else { 0x90 });
        let chip = if model == Model::Sphinx2 { 0x80 } else { 0 };
        assert_eq!(after(0x62, 0x7F), if colour { 1 | chip } else { 0x90 });
        // The two status bits stay as the boot ROM left them.
        assert_eq!(after(0xA0, 0x7D), if colour { 0x8F } else { 0x8D });
        assert_eq!(after(0xA3, 0xFF), 0x0F);
        assert_eq!(after(0xB7, 0xFF), 0x10);
        // The DMA registers answer in colour mode only.
        if colour {
            let mut board = self::board(model);
            board.port_out(0x4A, 0x34, 0);
            assert_eq!(board.port_in(0x4A, 0), 0);
            board.port_out(0x60, 0x80, 0);
            assert_eq!(board.port_in(0x4A, 0), 0);
            board.port_out(0x4A, 0x34, 0);
            assert_eq!(board.port_in(0x4A, 0), 0x34);
        }
    }
}

/// The line counter runs from 0 to 158, and the compare port raises its
/// interrupt at the start of the line it names.
#[test]
fn line_counter_and_compare() {
    let mut board = board(Model::Aswan);
    write_ports(&mut board, &[(0x03, 100), (0xB0, 0x20), (0xB2, 0x10)]);
    for line in 1..=158u8 {
        board.begin_line();
        assert_eq!(board.port_in(0x02, 0), line);
        assert_eq!(board.interrupt_line(), line >= 100);
    }
    assert_eq!(board.interrupt_acknowledge(), 0x24);
    board.port_out(0xB6, 0x10, 0);
    assert!(!board.interrupt_line());
    board.begin_line();
    assert_eq!(board.port_in(0x02, 0), 0);
}

/// Both timers through their ports: the horizontal one counts lines, the
/// vertical one frames.
#[test]
fn timers_through_ports() {
    let mut board = board(Model::Aswan);
    write_ports(
        &mut board,
        &[(0xB2, 0xA0), (0xA4, 3), (0xA6, 2), (0xA2, 0x05)],
    );
    board.horizontal_blank();
    assert_eq!(board.port_in(0xA8, 0), 2);
    board.horizontal_blank();
    board.horizontal_blank();
    assert_eq!(board.port_in(0xB4, 0), 0x80);
    board.port_out(0xB6, 0x80, 0);
    // To the second vertical blank.
    for _ in 0..timing::LINES_PER_FRAME + 144 {
        board.begin_line();
    }
    assert_eq!(board.line, 144);
    assert_eq!(board.port_in(0xB4, 0), 0x20);
}

/// The sprite table is copied during line 144, one word per clock: a write
/// reaches the copy only where the copy has not been yet.
#[test]
fn sprite_table_copy() {
    let mut board = board(Model::Aswan);
    // The table at 0x1000, from sprite 1 on.
    write_ports(&mut board, &[(0x04, 0x08), (0x05, 0x01)]);
    board.write(0x0_1004, 0x11, 0);
    for _ in 0..144 {
        board.begin_line();
    }
    assert_eq!(board.beam.sprites()[0], 0x00);
    // Word 0 and word 150 of the copy, at clock 100.
    board.write(0x0_1004, 0x22, 100);
    board.write(0x0_1004 + 300, 0x33, 100);
    // The last word of the copy is the second of entry 0; from clock 200 on
    // it comes from entry 1, because the first sprite is read all the time.
    board.write(0x0_1002, 0x44, 150);
    board.write(0x0_1006, 0x55, 150);
    board.port_out(0x05, 0x02, 200);
    board.begin_line();
    let copy = board.beam.sprites();
    assert_eq!((copy[0], copy[300], copy[510]), (0x11, 0x33, 0x55));
    board.write(0x0_1004, 0x66, 0);
    board.begin_line();
    assert_eq!(board.beam.sprites()[0], 0x11);
}

/// General DMA copies words from ROM and charges `5 + 2 * words` clocks.
#[test]
fn general_dma() {
    let setup = [
        (0x40, 0x00),
        (0x41, 0x02),
        (0x42, 0x02),
        (0x44, 0x00),
        (0x45, 0x10),
        (0x46, 0x04),
        (0x47, 0x00),
        (0xC2, 0x00),
    ];
    let mut board = board(Model::Sphinx);
    write_ports(&mut board, &setup);
    // The bank port of the cartridge has its wait state at power-on.
    board.take_wait();
    // In mono mode the unit is not reachable, its registers included.
    board.port_out(0x48, 0x80, 0);
    assert_eq!(board.take_wait(), 0);
    write_ports(&mut board, &[(0x60, 0x80)]);
    assert_eq!(board.port_in(0x46, 0), 0);
    write_ports(&mut board, &setup);
    write_ports(&mut board, &[(0x48, 0x80)]);
    assert_eq!(transfer(&mut board), [5, 2, 2]);
    assert_eq!(
        board.ram.bytes()[0x1000..0x1005],
        [0x02, 0x03, 0x00, 0x01, 0x00]
    );
    assert_eq!(board.port_in(0x46, 0), 0);
    assert_eq!(board.port_in(0x48, 0), 0);
    // A source on save RAM is refused.
    write_ports(&mut board, &setup);
    write_ports(&mut board, &[(0x42, 0x01), (0x48, 0x80)]);
    assert_eq!(transfer(&mut board), []);
    assert_eq!(board.port_in(0x46, 0), 4);
    // It stops in the middle when the source leaves the RAM.
    write_ports(
        &mut board,
        &[(0x40, 0xFC), (0x41, 0xFF), (0x42, 0x00), (0x46, 0x08)],
    );
    board.port_out(0x48, 0x80, 0);
    assert_eq!(transfer(&mut board), [5, 2, 2]);
    assert_eq!(board.port_in(0x46, 0), 4);
    assert_eq!(board.port_in(0x42, 0), 1);
}

/// The clocks of each step of the general DMA that is running.
fn transfer(board: &mut Board) -> Vec<u32> {
    core::iter::from_fn(|| board.transferring().then(|| board.transfer_step())).collect()
}

/// Sends an EEPROM command to the interface at port `base`.
fn eeprom_send(board: &mut Board, base: u16, command: u16, control: u8) {
    let [low, high] = command.to_le_bytes();
    write_ports(
        board,
        &[(base + 2, low), (base + 3, high), (base + 4, control)],
    );
}

fn eeprom_word(board: &mut Board, base: u16) -> [u8; 2] {
    [board.port_in(base, 0), board.port_in(base + 1, 0)]
}

/// Write and read back through ports `0xBA-0xBE`. A colour chip takes the
/// long commands in colour mode and the short ones in mono mode. Without a
/// boot ROM the part is enabled for writes.
#[test]
fn internal_eeprom_through_ports() {
    for (model, mode, write, read) in [
        (Model::Aswan, 0x00, 0x0142u16, 0x0182u16),
        (Model::Sphinx, 0x00, 0x0142, 0x0182),
        (Model::Sphinx, 0x80, 0x1402, 0x1802),
    ] {
        let mut board = board(model);
        write_ports(&mut board, &[(0x60, mode), (0xBA, 0x34), (0xBB, 0x12)]);
        eeprom_send(&mut board, 0xBA, write, 0x20);
        eeprom_send(&mut board, 0xBA, read, 0x10);
        assert_eq!(eeprom_word(&mut board, 0xBA), [0x34, 0x12]);
        assert_eq!(board.port_in(0xBE, 0) & 0x03, 0x03);
        assert_eq!(board.eeprom.memory.bytes()[4..6], [0x34, 0x12]);
        assert_eq!(board.port_in(0xBF, 0), if mode == 0 { 0x90 } else { 0x00 });
    }
    // With a boot ROM it waits for the enable command.
    let boot = Some(vec![0; 0x1000].into());
    let mut board = Board::new(Model::Aswan, slot(Box::default(), 0), boot);
    eeprom_send(&mut board, 0xBA, 0x0142, 0x20);
    board.port_out(0xBA, 0x34, 0);
    assert_eq!(board.eeprom.memory.bytes()[4..6], [0, 0]);
    eeprom_send(&mut board, 0xBA, 0x0130, 0x40);
    eeprom_send(&mut board, 0xBA, 0x0142, 0x20);
    assert_eq!(board.eeprom.memory.bytes()[4..6], [0x34, 0]);
}

// --- Cartridge -----------------------------------------------------------

/// An image with the footer bytes 10 to 13 given.
fn image(bytes: usize, footer: [u8; 4]) -> Box<[u8]> {
    let mut rom = vec![0u8; bytes];
    rom[bytes - 6..bytes - 2].copy_from_slice(&footer);
    rom.into_boxed_slice()
}

/// The footer gives the mapper and the save hardware.
#[test]
fn cartridge_from_the_footer() {
    for (code, save, part) in [
        (0x00, 0, None),
        (0x01, 0x8000, None),
        (0x02, 0x8000, None),
        (0x03, 0x2_0000, None),
        (0x04, 0x4_0000, None),
        (0x05, 0x8_0000, None),
        (0x10, 0, Some((Part::C46, 128))),
        (0x50, 0, Some((Part::C76, 1024))),
        (0x20, 0, Some((Part::C86, 2048))),
        (0x77, 0, None),
    ] {
        for (chip, mapper) in [
            (0, Mapper::Bandai2001),
            (1, Mapper::Bandai2003),
            (9, Mapper::Bandai2001),
        ] {
            let cartridge = Cartridge::from_rom(image(0x1_0000, [0, code, 0, chip])).unwrap();
            assert_eq!(cartridge.mapper, mapper);
            assert_eq!(cartridge.save.len(), save, "type {code:#04x}");
            let found = cartridge
                .eeprom
                .as_ref()
                .map(|(part, eeprom)| (*part, eeprom.memory.len()));
            assert_eq!(found, part, "type {code:#04x}");
        }
    }
    let small = Cartridge::from_rom(image(0xFFFF, [0; 4]));
    assert_eq!(small.err(), Some(ImageTooSmall));
}

/// Enable, write, erase and read in the three sizes, through the ports. The
/// three commands go to the last word of the part.
#[test]
fn cartridge_eeprom() {
    for (code, bits, words) in [(0x10, 6, 64u16), (0x50, 10, 512), (0x20, 10, 1024)] {
        let cartridge = Cartridge::from_rom(image(0x1_0000, [0, code, 0, 0])).unwrap();
        let mut board = Board::new(Model::Aswan, cartridge, None);
        let last = words - 1;
        let command = |opcode: u16| ((4 | opcode) << bits) | last;
        let enable = (4 << bits) | (3 << (bits - 2));
        write_ports(&mut board, &[(0xC4, 0xCD), (0xC5, 0xAB)]);
        eeprom_send(&mut board, 0xC4, command(1), 0x20);
        eeprom_send(&mut board, 0xC4, command(2), 0x10);
        assert_eq!(eeprom_word(&mut board, 0xC4), [0, 0], "not enabled");
        eeprom_send(&mut board, 0xC4, enable, 0x40);
        eeprom_send(&mut board, 0xC4, command(1), 0x20);
        // No protection on a cartridge: bit 7 is the abort bit.
        board.port_out(0xC8, 0x80, 0);
        eeprom_send(&mut board, 0xC4, command(2), 0x10);
        assert_eq!(eeprom_word(&mut board, 0xC4), [0xCD, 0xAB]);
        assert_eq!(board.port_in(0xC8, 0), 0x03);
        eeprom_send(&mut board, 0xC4, command(3), 0x40);
        eeprom_send(&mut board, 0xC4, command(2), 0x10);
        assert_eq!(eeprom_word(&mut board, 0xC4), [0xFF, 0xFF]);
        let (_, eeprom) = board.cartridge.eeprom.as_ref().unwrap();
        assert_eq!(eeprom.memory.len(), usize::from(words) * 2);
        assert_eq!(eeprom.memory.bytes()[usize::from(last) * 2..], [0xFF, 0xFF]);
    }
}

/// The wide bank registers and the pins are on the 2003 only.
#[test]
fn ports_of_the_two_mappers() {
    let with = |mapper| {
        // 32 MiB, every 64 KiB bank marked with its number.
        let mut rom = vec![0u8; 0x200_0000];
        for (bank, bytes) in rom.chunks_exact_mut(0x1_0000).enumerate() {
            bytes[..2].copy_from_slice(&(bank as u16).to_le_bytes());
        }
        let cartridge = Cartridge::new(rom.into_boxed_slice(), mapper, SaveType::None);
        Board::new(Model::Aswan, cartridge, None)
    };
    let marks = |board: &mut Board, window: u32| {
        u16::from_le_bytes([board.read(window, 0), board.read(window + 1, 0)])
    };
    let mut new = with(Mapper::Bandai2003);
    write_ports(
        &mut new,
        &[(0xD2, 0x23), (0xD3, 0xFD), (0xD4, 0x45), (0xD5, 0x00)],
    );
    assert_eq!(marks(&mut new, 0x2_0000), 0x123);
    assert_eq!(marks(&mut new, 0x3_0000), 0x045);
    // Two high bits exist, and the low byte is the 8-bit register.
    assert_eq!((new.port_in(0xD3, 0), new.port_in(0xC2, 0)), (0x01, 0x23));
    new.port_out(0xC2, 0x24, 0);
    assert_eq!(new.port_in(0xD2, 0), 0x24);
    assert_eq!(marks(&mut new, 0x2_0000), 0x124);
    write_ports(&mut new, &[(0xCC, 0xF5), (0xCD, 0xFF)]);
    assert_eq!((new.port_in(0xCC, 0), new.port_in(0xCD, 0)), (0x05, 0x05));

    let mut old = with(Mapper::Bandai2001);
    write_ports(&mut old, &[(0xC2, 0x10), (0xD2, 0x23), (0xD3, 0x01)]);
    assert_eq!(marks(&mut old, 0x2_0000), 0x010);
    for index in 0xCA..=0xD5 {
        if index != 0xCF {
            assert_eq!(old.port_in(index, 0), 0x90, "port {index:#04x}");
        }
    }
    old.port_out(0xCF, 0x07, 0);
    assert_eq!(old.port_in(0xC0, 0), 0x07);
}

/// The clock answers on the 2003 and drives the cartridge interrupt.
#[test]
fn cartridge_clock() {
    let mut board = board(Model::Sphinx);
    // Power-on: 1 Hz, active in the first half of the second.
    write_ports(&mut board, &[(0xB2, 0x04), (0xCA, 0x13)]);
    board.advance(1);
    assert_eq!(board.port_in(0xB4, 0), 0x04);
    // The command started at clock 0 is over at clock 128.
    assert_eq!(board.port_in(0xCA, 126), 0x13);
    assert_eq!(board.port_in(0xCA, 127), 0x83);
    assert_eq!(board.port_in(0xCB, 127), 0x82);
    assert_eq!(board.port_in(0xCA, 127), 0x03);
    write_ports(&mut board, &[(0xCB, 0x00), (0xCA, 0x12)]);
    board.advance(1_000);
    board.port_out(0xB6, 0x04, 0);
    assert_eq!(board.port_in(0xB4, 0), 0x00);

    let rom = vec![0u8; ROM_BYTES].into_boxed_slice();
    let old = Cartridge::new(rom, Mapper::Bandai2001, SaveType::None);
    let mut old = Board::new(Model::Aswan, old, None);
    write_ports(&mut old, &[(0xB2, 0x04), (0xCA, 0x13)]);
    old.advance(1_000);
    assert_eq!((old.port_in(0xCA, 0), old.port_in(0xB4, 0)), (0x90, 0x00));
}

/// Port 0xCE shows the ROM in the save window, and a flash takes commands
/// there. The banks of the window are those of the save RAM.
#[test]
fn cartridge_flash() {
    let image = |bytes: usize| {
        let mut rom = vec![0xF0u8; bytes];
        for (bank, bytes) in rom.chunks_exact_mut(0x1_0000).enumerate() {
            bytes[0] = bank as u8;
        }
        slot(rom.into_boxed_slice(), 0x8000)
    };
    assert!(!image(0x10_0000).fit_flash(0));
    let mut cartridge = image(0x8_0000);
    assert!(cartridge.fit_flash(0));
    let mut board = Board::new(Model::Aswan, cartridge, None);
    board.write(0x1_0000, 0x77, 0);
    write_ports(&mut board, &[(0xCE, 0xFF), (0xC1, 0x03)]);
    assert_eq!(board.port_in(0xCE, 0), 0x01);
    assert_eq!(board.read(0x1_0000, 0), 0x03);
    for (address, value) in [
        (0x1_0AAA, 0xAA),
        (0x1_0555, 0x55),
        (0x1_0AAA, 0xA0),
        (0x1_1234, 0x3C),
    ] {
        board.write(address, value, 0);
    }
    // The part answers with status in every window until it is done.
    write_ports(&mut board, &[(0xC2, 0x03)]);
    assert_eq!(board.read(0x2_1234, 24) & 0x80, 0x80);
    assert_eq!(board.read(0x2_1234, 25), 0x30);
    board.advance(25);
    assert_eq!(board.cartridge.rom()[0x3_1234], 0x30);
    // Back to the save RAM, which kept its byte.
    write_ports(&mut board, &[(0xCE, 0x00), (0xC1, 0x00)]);
    assert_eq!(board.read(0x1_0000, 0), 0x77);
}

/// The state after the boot ROM: registers, ports and the last cartridge in
/// the console's EEPROM.
#[test]
fn start_without_a_boot_rom() {
    for (model, footer_9, footer_12, system, protected) in [
        (Model::Aswan, 0x00, 0x04, 0x85, true),
        (Model::Aswan, 0x80, 0x08, 0x89, false),
        (Model::Sphinx, 0x05, 0x04, 0x87, true),
        (Model::Sphinx2, 0x80, 0x0C, 0x8F, false),
    ] {
        let mut rom = image(0x1_0000, [0, 0, footer_12, 1]);
        rom[0xFFF6..0xFFFA].copy_from_slice(&[0x12, 0x01, 0x34, footer_9]);
        let cartridge = Cartridge::from_rom(rom).unwrap();
        let mut machine = Machine::new(model, cartridge, None);
        let colour = model.is_colour();
        let regs = &machine.cpu.regs;
        assert_eq!(regs.gpr[0], 0xFF00 | u16::from(system));
        assert_eq!(regs.gpr[4], 0x2000);
        assert_eq!((regs.seg[1], regs.ip), (0xFFFF, 0));
        assert_eq!(regs.seg[3], if colour { 0xFE00 } else { 0xFF00 });
        let board = &mut machine.board;
        assert_eq!(board.port_in(0xA0, 0), system);
        assert_eq!(board.port_in(0xBE, 0) & 0x80 != 0, protected);
        assert_eq!(board.eeprom.memory.bytes()[0x76..0x79], [0x12, 0x01, 0x34]);
        assert_eq!(board.port_in(0x14, 0) & 0x01, 0x01);
        assert_eq!(board.port_in(0xB5, 0) & 0x70, 0x40);
        if colour {
            assert_eq!(board.eeprom.memory.bytes()[0x80..0x83], [0x12, 0x01, 0x34]);
            assert_eq!(board.port_in(0x60, 0), 0x0A);
            assert_eq!(
                (board.ram.bytes()[0xFDFF], board.ram.bytes()[0xFE00]),
                (0x00, 0xFF)
            );
        } else {
            assert_eq!(board.port_in(0x1C, 0), 0x20);
            assert_eq!(board.port_in(0x31, 0), 0x75);
        }
    }
    // With a boot ROM the processor starts at reset and nothing is applied.
    let cartridge = slot(cartridge(&[], &[]), 0);
    let boot = Some(vec![0x90; 0x1000].into());
    let mut machine = Machine::new(Model::Aswan, cartridge, boot);
    assert_eq!(machine.cpu.regs, top_v30mz::Registers::RESET);
    assert_eq!(machine.board.port_in(0xA0, 0), 0x04);
    assert_eq!(machine.board.eeprom.memory.bytes()[0x76..0x79], [0, 0, 0]);
}

// --- Serial port ---------------------------------------------------------

/// The send interrupt follows the buffer, and nothing arrives by itself.
#[test]
fn serial_interrupt() {
    let mut board = board(Model::Aswan);
    write_ports(&mut board, &[(0xB2, 0x09), (0xB3, 0xC0)]);
    assert_eq!(board.port_in(0xB4, 0), 0x01);
    assert_eq!(board.port_in(0xB3, 0), 0xC4);
    // A full buffer lets the acknowledge stand.
    write_ports(&mut board, &[(0xB1, 0x55), (0xB6, 0xFF)]);
    assert_eq!(board.port_in(0xB4, 0), 0);
    assert_eq!(board.port_in(0xB3, 0), 0xC0);
    board.advance(799);
    assert_eq!(board.port_in(0xB4, 0), 0);
    board.advance(1);
    assert_eq!(board.port_in(0xB4, 0), 0x01);
    // Turned off, it drops the line.
    write_ports(&mut board, &[(0xB3, 0x00), (0xB6, 0xFF)]);
    assert_eq!(board.port_in(0xB4, 0), 0);
    assert_eq!(board.port_in(0xB1, 0), 0);
}

// --- Line events ---------------------------------------------------------

/// The last line port sets the number of lines, and a frame that never
/// reaches line 144 has no vertical blank.
#[test]
fn frame_length_register() {
    for (last, lines, blanks) in [(158u8, 159, 1), (200, 201, 1), (144, 145, 1), (143, 144, 0)] {
        let mut board = board(Model::Aswan);
        write_ports(&mut board, &[(0x16, last), (0xB2, 0x40)]);
        let (mut count, mut seen) = (0, 0);
        loop {
            board.begin_line();
            count += 1;
            if board.port_in(0xB4, 0) == 0x40 {
                seen += 1;
                board.port_out(0xB6, 0x40, 0);
            }
            if board.line == 0 {
                break;
            }
        }
        assert_eq!((count, seen), (lines, blanks), "last line {last}");
    }
}

/// The horizontal timer counts once per line at clock 224, also in the lines
/// a long DMA transfer runs over.
#[test]
fn horizontal_timer_position() {
    // INC AX (1 clock); JMP back to it (4 clocks).
    let mut machine = Machine::new(
        Model::Sphinx,
        slot(cartridge(&[0x40, 0xEB, 0xFD], &[]), 0),
        None,
    );
    write_ports(
        &mut machine.board,
        &[(0xA4, 0xFF), (0xA5, 0x00), (0xA2, 0x01)],
    );
    while machine.board.line_clock < timing::HBLANK_CLOCK {
        assert_eq!(machine.board.port_in(0xA8, 0), 0xFF);
        machine.step();
    }
    assert_eq!(machine.board.port_in(0xA8, 0), 0xFE);
    machine.run_line();
    assert_eq!(machine.board.port_in(0xA8, 0), 0xFE);
    // 1024 words: 2053 clocks, eight lines and five clocks.
    write_ports(
        &mut machine.board,
        &[
            (0x60, 0x80),
            (0x42, 0x04),
            (0x45, 0x40),
            (0x47, 0x08),
            (0xA0, 0x04),
            (0x48, 0x80),
        ],
    );
    let line = machine.board.line;
    for _ in 0..9 {
        machine.run_line();
    }
    assert_eq!(machine.board.line, line + 9);
    assert_eq!(machine.board.port_in(0xA8, 0), 0xFE - 9);
}

/// A press raises the key interrupt once, at line 144; a held button and a
/// button of a group that is not selected do not.
#[test]
fn key_interrupt() {
    let mut board = board(Model::Aswan);
    write_ports(&mut board, &[(0xB2, 0x02), (0xB5, 0x40)]);
    let frame = |board: &mut Board, button: Option<Button>| {
        board.held = Held::default();
        if let Some(button) = button {
            board.held.set(button, true);
        }
        for _ in 0..timing::LINES_PER_FRAME {
            board.begin_line();
        }
        let raised = board.port_in(0xB4, 0) == 0x02;
        board.port_out(0xB6, 0xFF, 0);
        raised
    };
    assert!(!frame(&mut board, None));
    assert!(frame(&mut board, Some(Button::A)));
    assert!(!frame(&mut board, Some(Button::A)));
    assert!(frame(&mut board, Some(Button::B)));
    assert!(!frame(&mut board, None));
    assert!(!frame(&mut board, Some(Button::X1)));
}

/// What the DMA ports keep of a write of all ones.
#[test]
fn dma_port_masks() {
    let mut board = board(Model::Sphinx);
    board.port_out(0x60, 0x80, 0);
    let expected = [
        0xFE, 0xFF, 0x0F, 0, 0xFE, 0xFF, 0xFE, 0xFF, 0x40, // general
        0, 0xFF, 0xFF, 0x0F, 0, 0xFF, 0xFF, 0x0F, 0, 0xDF, 0, // sound
    ];
    for (index, expected) in (0x40u16..).zip(expected) {
        let value = if index == 0x48 { 0x7F } else { 0xFF };
        board.port_out(index, value, 0);
        assert_eq!(board.port_in(index, 0), expected, "port {index:#04x}");
    }
}

// --- Picture -------------------------------------------------------------

/// The rest of a line, from its horizontal blank to the next start.
fn end_line(board: &mut Board) {
    board.horizontal_blank();
    board.begin_line();
}

fn end_frame(board: &mut Board) {
    end_line(board);
    while board.line != 0 {
        end_line(board);
    }
}

/// The colour words of the picture.
fn dots(board: &Board) -> Vec<u16> {
    let words = board.picture.bytes().chunks_exact(2);
    words
        .map(|word| u16::from_be_bytes([word[0], word[1]]))
        .collect()
}

fn row(board: &Board, line: usize) -> Vec<u16> {
    dots(board)[line * LINE_DOTS..][..LINE_DOTS].to_vec()
}

/// Shades 0 to 7 in the shade table, and palettes that map colour n to
/// shade n. Tile 1 is solid colour 1. Screen 1 has its map at 0x0800.
fn picture_board(model: Model) -> Board {
    let mut board = board(model);
    write_ports(
        &mut board,
        &[
            (0x1C, 0x10),
            (0x1D, 0x32),
            (0x1E, 0x54),
            (0x1F, 0x76),
            (0x07, 0x01),
        ],
    );
    for palette in 0..16 {
        write_ports(
            &mut board,
            &[(0x20 + 2 * palette, 0x10), (0x21 + 2 * palette, 0x32)],
        );
    }
    for at in 0..8 {
        board.write(0x2010 + 2 * at, 0xFF, 0);
    }
    board
}

/// A line is shown during the next one, and the back colour counts as it
/// stands at each dot.
#[test]
fn colours_change_inside_a_line() {
    let mut board = picture_board(Model::Aswan);
    board.port_out(0x01, 2, 0);
    end_line(&mut board);
    // Line 1 shows line 0.
    board.port_out(0x01, 3, 100);
    end_line(&mut board);
    assert_eq!(row(&board, 0)[..100], [grey(2); 100]);
    assert_eq!(row(&board, 0)[100..], [grey(3); 124]);
    // The palette RAM does the same in colour mode.
    let mut board = picture_board(Model::Sphinx);
    board.port_out(0x60, 0x80, 0);
    end_frame(&mut board);
    end_line(&mut board);
    board.write(0xFE00, 0x5A, 50);
    end_line(&mut board);
    // The palette RAM starts white.
    assert_eq!(row(&board, 0)[..50], [0xFFF; 50]);
    assert_eq!(row(&board, 0)[50..], [0xF5A; 174]);
}

/// Scroll and windows are latched when a line starts; the tiles are read at
/// clock 224.
#[test]
fn line_latch() {
    let mut board = picture_board(Model::Aswan);
    // Screen 1 shows tile 1 in the first cell of the first row only.
    board.write(0x0800, 0x01, 0);
    write_ports(&mut board, &[(0x00, 0x01), (0x01, 0x07)]);
    end_line(&mut board);
    // Line 1: the scroll waits for line 2.
    board.port_out(0x10, 4, 10);
    end_line(&mut board);
    end_line(&mut board);
    end_line(&mut board);
    // Line 0 started before the screen was on.
    assert_eq!(row(&board, 0)[0], grey(7));
    assert_eq!(row(&board, 1)[..8], [grey(1); 8]);
    assert_eq!(row(&board, 2)[..4], [grey(1); 4]);
    assert_eq!(row(&board, 2)[4..8], [grey(0); 4]);
    // Line 4: a map write before clock 224 shows in the same line.
    end_line(&mut board);
    assert_eq!(board.line, 5);
    board.write(0x0800, 0x00, 20);
    end_line(&mut board);
    end_line(&mut board);
    assert_eq!(row(&board, 4)[..4], [grey(1); 4]);
    assert_eq!(row(&board, 5)[..4], [grey(0); 4]);
}

/// The number of sprites is the one of the start of line 144.
#[test]
fn sprite_count_latch() {
    let mut board = picture_board(Model::Aswan);
    // Sprite 0 at the top left corner, tile 1.
    write_ports(&mut board, &[(0x04, 0x08), (0x00, 0x04), (0x01, 0x07)]);
    board.write(0x1000, 0x01, 0);
    for _ in 0..144 {
        end_line(&mut board);
    }
    board.port_out(0x06, 1, 1);
    end_frame(&mut board);
    end_line(&mut board);
    end_line(&mut board);
    assert_eq!(row(&board, 0)[0], grey(7));
    end_frame(&mut board);
    end_line(&mut board);
    end_line(&mut board);
    assert_eq!(
        row(&board, 0)[..9],
        [&[grey(1); 8][..], &[grey(7)]].concat()
    );
}

/// A mode change waits for the next frame.
#[test]
fn video_mode_latch() {
    let mut board = picture_board(Model::Sphinx);
    board.port_out(0x01, 4, 0);
    for _ in 0..10 {
        end_line(&mut board);
    }
    board.port_out(0x60, 0x80, 0);
    board.write(0xFE08, 0x23, 0);
    board.write(0xFE09, 0xF1, 0);
    end_frame(&mut board);
    assert!(dots(&board).iter().all(|&dot| dot == grey(4)));
    end_frame(&mut board);
    assert!(dots(&board).iter().all(|&dot| dot == 0x123));
}

/// What a panel shows that is off, asleep, or has a short or endless frame.
#[test]
fn white_panel() {
    let picture = |writes: &[(u16, u8)]| {
        let mut board = picture_board(Model::Aswan);
        board.port_out(0x01, 7, 0);
        write_ports(&mut board, writes);
        end_frame(&mut board);
        dots(&board)
    };
    let dark = |picture: &[u16]| picture.iter().take_while(|&&dot| dot == grey(7)).count();
    let white = |picture: &[u16]| picture.iter().filter(|&&dot| dot == 0xFFF).count();
    for (writes, lines) in [
        (&[][..], 144),
        (&[(0x14, 0x00)], 0),
        (&[(0x1A, 0x01)], 0),
        (&[(0x16, 0xFF)], 0),
        (&[(0x16, 100)], 100),
        (&[(0x16, 143)], 143),
        (&[(0x16, 144)], 144),
    ] {
        let picture = picture(writes);
        assert_eq!(dark(&picture), lines * LINE_DOTS, "{writes:?}");
        assert_eq!(white(&picture), (144 - lines) * LINE_DOTS, "{writes:?}");
    }
    // A boot ROM turns the panel on itself.
    let mut board = Board::new(
        Model::Aswan,
        slot(Box::default(), 0),
        Some(vec![0; 0x1000].into()),
    );
    assert_eq!(board.port_in(0x14, 0), 0);
}

/// What the display ports keep of a write of all ones.
#[test]
fn display_port_masks() {
    let read = |model, writes: &[(u16, u8)], index| {
        let mut board = board(model);
        write_ports(&mut board, writes);
        board.port_out(index, 0xFF, 0);
        board.port_in(index, 0)
    };
    for (index, aswan, sphinx, sphinx2) in [
        (0x00, 0x3F, 0x3F, 0x3F),
        (0x01, 0x07, 0xFF, 0xFF),
        (0x04, 0x1F, 0x3F, 0x3F),
        (0x05, 0x7F, 0x7F, 0x7F),
        (0x07, 0x77, 0xFF, 0xFF),
        (0x14, 0xF1, 0xF3, 0x01),
        (0x15, 0x3F, 0x3F, 0x3F),
        (0x17, 0xFF, 0xFF, 0x00),
        (0x1B, 0x00, 0x00, 0x00),
        (0x26, 0x77, 0x77, 0x77),
        (0x28, 0x70, 0x70, 0x70),
        (0x29, 0x77, 0x77, 0x77),
        (0x38, 0x70, 0x70, 0x70),
    ] {
        let colour = &[(0x60, 0x80)];
        assert_eq!(read(Model::Aswan, &[], index), aswan, "port {index:#04x}");
        assert_eq!(
            read(Model::Sphinx, colour, index),
            sphinx,
            "port {index:#04x}"
        );
        assert_eq!(
            read(Model::Sphinx2, colour, index),
            sphinx2,
            "port {index:#04x}"
        );
        // In mono mode a colour chip reads back what the mono chip does.
        if matches!(index, 0x01 | 0x04 | 0x07) {
            assert_eq!(read(Model::Sphinx, &[], index), aswan, "port {index:#04x}");
        }
    }
    // The panel timing can be written until the boot ROM is locked out.
    let boot = Some(vec![0; 0x2000].into());
    let mut board = Board::new(Model::Sphinx2, slot(Box::default(), 0), boot);
    write_ports(&mut board, &[(0x70, 0x12), (0xA0, 0x01), (0x70, 0x34)]);
    assert_eq!(board.port_in(0x70, 0), 0x12);
}

// --- Sound ---------------------------------------------------------------

/// A frame gives its samples, and a program hears its own wave.
#[test]
fn samples_of_a_frame() {
    let mut machine = Machine::new(Model::Aswan, slot(cartridge(&[0xFA, 0xF4], &[]), 0), None);
    for at in 0..16 {
        machine.board.write(0x40 + at, 0xFF, 0);
    }
    write_ports(
        &mut machine.board,
        &[(0x8F, 1), (0x88, 0xFF), (0x90, 1), (0x91, 0x03)],
    );
    machine.board.set_headphones(false);
    for _ in 0..2 {
        machine.run_frame();
        let samples = machine.board.sound.samples();
        assert!(samples.len().abs_diff(318) <= 1, "{}", samples.len());
        // Both sides at 225: 450 >> 1, times 128.
        assert!(samples.iter().all(|&sample| sample == [225 * 128; 2]));
    }
}

/// A byte every `divisor` windows to channel 2, 7 clocks each, until the
/// length is used up.
#[test]
fn sound_dma_to_channel_2() {
    for (bits, divisor) in [(0u8, 6u32), (1, 4), (2, 2), (3, 1)] {
        let mut board = board(Model::Sphinx);
        write_ports(&mut board, &[(0x60, 0x80), (0x4B, 0x10), (0x4E, 3)]);
        for (at, value) in (0x1000..).zip([0x11, 0x22, 0x33]) {
            board.write(at, value, 0);
        }
        board.port_out(0x52, 0x80 | bits, 0);
        for (value, control) in [(0x11, 0x80), (0x22, 0x80), (0x33, 0x00)] {
            board.advance(128);
            assert_eq!(board.port_in(0x89, 0), value, "divisor {divisor}");
            assert_eq!(board.port_in(0x52, 0), control | bits);
            assert_eq!(board.take_wait(), 7);
            board.advance(128 * (divisor - 1));
            assert_eq!(board.port_in(0x89, 0), value);
            assert_eq!(board.take_wait(), 0);
        }
        board.advance(128 * 12);
        assert_eq!(board.take_wait(), 0);
        assert_eq!(
            (board.port_in(0x4A, 0), board.port_in(0x4B, 0)),
            (0x03, 0x10)
        );
        // It does not start again with a length of zero.
        board.port_out(0x52, 0x80, 0);
        assert_eq!(board.port_in(0x52, 0), 0);
    }
}

/// Repeat, direction, hold, a slow source and the Hyper Voice target.
#[test]
fn sound_dma_modes() {
    let start = |control| {
        let mut board = board(Model::Sphinx);
        write_ports(
            &mut board,
            &[(0x60, 0x80), (0x4A, 0x01), (0x4B, 0x10), (0x4E, 2)],
        );
        for (at, value) in (0x1000..).zip([0x11, 0x22, 0x33]) {
            board.write(at, value, 0);
        }
        board.port_out(0x52, control, 0);
        board
    };
    let bytes = |board: &mut Board| {
        [(); 4].map(|()| {
            board.advance(128);
            board.port_in(0x89, 0)
        })
    };
    let mut up = start(0x8B);
    assert_eq!(bytes(&mut up), [0x22, 0x33, 0x22, 0x33]);
    let mut down = start(0xCB);
    assert_eq!(bytes(&mut down), [0x22, 0x11, 0x22, 0x11]);
    let mut hold = start(0x87);
    hold.port_out(0x89, 0x55, 0);
    assert_eq!(bytes(&mut hold), [0; 4]);
    assert_eq!((hold.port_in(0x4A, 0), hold.port_in(0x4E, 0)), (0x01, 2));
    // Cartridge ROM with the wait state costs one clock more.
    let mut slow = start(0x00);
    slow.port_out(0xA0, 0x08, 0);
    slow.port_out(0x4C, 0x04, 0);
    slow.port_out(0x52, 0x83, 0);
    slow.advance(128);
    assert_eq!(slow.take_wait(), 8);
    // Hyper Voice, both sides, signed.
    let mut voice = start(0x00);
    write_ports(&mut voice, &[(0x6A, 0x88), (0x6B, 0x60), (0x52, 0x93)]);
    voice.advance(256);
    assert_eq!(voice.sound.registers().hyper_voice_left, 0x3300);
    assert_eq!(voice.sound.registers().hyper_voice_right, 0x3300);
    assert_eq!(voice.port_in(0x89, 0), 0);
}

/// Port `0x1A` shows the volume, and the output for 128 frames after the
/// sound button.
#[test]
fn volume_icons() {
    let mut board = board(Model::Sphinx);
    assert_eq!(board.port_in(0x1A, 0), 0x0C);
    board.volume_button();
    assert_eq!(board.port_in(0x1A, 0), 0x14);
    for _ in 0..127 {
        end_frame(&mut board);
    }
    assert_eq!(board.port_in(0x1A, 0), 0x14);
    end_frame(&mut board);
    assert_eq!(board.port_in(0x1A, 0), 0x04);
}

// --- KARNAK mapper and Pocket Challenge V2 -------------------------------

/// KARNAK provides 2003-class extended banking, GPO and ROM-in-save-window,
/// removes the S-3511A clock (`0xCA`-`0xCB`), and exposes `0xD6`/`0xD8`/`0xD9`
/// only when fitted.
#[test]
fn karnak_extended_banking_absent_rtc_and_port_gating() {
    let mut rom = vec![0u8; 0x200_0000];
    for (bank, bytes) in rom.chunks_exact_mut(0x1_0000).enumerate() {
        bytes[..2].copy_from_slice(&(bank as u16).to_le_bytes());
    }
    // Footer byte 13 = 0 (shared by Bandai 2001 and KARNAK), save = 32 KiB SRAM.
    let len = rom.len();
    rom[len - 5] = 0x02;
    rom[len - 3] = 0x00;

    let standard = Cartridge::from_rom(rom.clone().into_boxed_slice()).unwrap();
    assert_eq!(standard.mapper, Mapper::Bandai2001);
    let pcv2 = Cartridge::from_pcv2_rom(rom.into_boxed_slice()).unwrap();
    assert_eq!(pcv2.mapper, Mapper::Karnak);
    assert!(pcv2.rtc.clock.is_none());
    assert_eq!(pcv2.save.len(), 0x8000);

    let mut board = Board::new(Model::Aswan, pcv2, None);
    let marks = |board: &mut Board, window: u32| {
        u16::from_le_bytes([board.read(window, 0), board.read(window + 1, 0)])
    };

    // Wide 10-bit bank registers (0xD0-0xD5) and 0xC0/0xCF mirror work on KARNAK.
    write_ports(
        &mut board,
        &[
            (0xD2, 0x23),
            (0xD3, 0x01),
            (0xD4, 0x45),
            (0xD5, 0x00),
            (0xCF, 0x07),
        ],
    );
    assert_eq!(marks(&mut board, 0x2_0000), 0x123);
    assert_eq!(marks(&mut board, 0x3_0000), 0x045);
    assert_eq!(
        (board.port_in(0xD3, 0), board.port_in(0xC0, 0)),
        (0x01, 0x07)
    );

    // GPO (0xCC/0xCD) and ROM-in-save-window (0xCE) match 2003 interface.
    write_ports(&mut board, &[(0xCC, 0x0A), (0xCD, 0x0F)]);
    assert_eq!(
        (board.port_in(0xCC, 0), board.port_in(0xCD, 0)),
        (0x0A, 0x0A)
    );
    write_ports(&mut board, &[(0xCE, 0x01), (0xD0, 0x12), (0xD1, 0x01)]);
    assert_eq!(board.port_in(0xCE, 0), 0x01);
    assert_eq!(marks(&mut board, 0x1_0000), 0x112);
    board.port_out(0xCE, 0x00, 0);

    // RTC ports (0xCA/0xCB) and undocumented 0xD7 read open bus on KARNAK.
    write_ports(&mut board, &[(0xCA, 0x13), (0xCB, 0x55), (0xD7, 0xAA)]);
    assert_eq!(board.port_in(0xCA, 0), 0x90);
    assert_eq!(board.port_in(0xCB, 0), 0x90);
    assert_eq!(board.port_in(0xD7, 0), 0x90);

    // KARNAK ports (0xD6/0xD8/0xD9) answer on KARNAK and ignore writes to 0xD9.
    assert_eq!(board.port_in(0xD6, 0), 0x00);
    assert_eq!(board.port_in(0xD8, 0), 0x00);
    assert_eq!(board.port_in(0xD9, 0), 0x80);
    board.port_out(0xD9, 0x33, 0);
    assert_eq!(board.port_in(0xD9, 0), 0x80);
    // Side-effect-free peek matches live port_in.
    for index in [0xCA, 0xCB, 0xCC, 0xCD, 0xCE, 0xD6, 0xD7, 0xD8, 0xD9] {
        assert_eq!(
            board.peek_port(index),
            board.port_in(index, 0),
            "port {index:#04x}"
        );
    }

    // Bandai 2001 and Bandai 2003 keep 0xD6/0xD8/0xD9 as open bus.
    for mapper in [Mapper::Bandai2001, Mapper::Bandai2003] {
        let mut other = Board::new(
            Model::Aswan,
            Cartridge::new(
                vec![0; ROM_BYTES].into_boxed_slice(),
                mapper,
                SaveType::None,
            ),
            None,
        );
        write_ports(&mut other, &[(0xD6, 0x80), (0xD8, 0x77)]);
        for index in [0xD6, 0xD8, 0xD9] {
            assert_eq!(
                other.port_in(index, 0),
                0x90,
                "{mapper:?} port {index:#04x}"
            );
        }
    }
}

/// Multi-cycle steps that cross a 1-cartridge-clock KARNAK pulse still latch
/// the cartridge interrupt and release the level line once the pulse passes.
#[test]
fn karnak_multi_cycle_step_does_not_drop_short_timer_pulse() {
    let rom = vec![0u8; ROM_BYTES].into_boxed_slice();
    let mut board = Board::new(
        Model::Aswan,
        Cartridge::new(rom, Mapper::Karnak, SaveType::None),
        None,
    );
    write_ports(&mut board, &[(0xB2, 0x04), (0xD6, 0x80)]);
    // Period 0 = 2 cartridge clocks = 16 CPU clocks; pulse spans clocks 16..24.
    board.advance(15);
    assert_eq!(board.port_in(0xB4, 0), 0x00);
    // Jumping from clock 15 to 25 crosses the entire [16, 24) pulse in one step.
    board.advance(10);
    assert_eq!(board.port_in(0xB4, 0), 0x04);
    assert!(!board.cartridge.interrupt());
    // Acknowledging clears pending because the pulse already ended at clock 24.
    board.port_out(0xB6, 0x04, 0);
    assert_eq!(board.port_in(0xB4, 0), 0x00);

    // Disabling 0xD6 while the pulse is active immediately drops the level line.
    board.advance(7); // clock 32: pulse active (32..40)
    assert!(board.cartridge.interrupt());
    assert_eq!(board.port_in(0xB4, 0), 0x04);
    board.port_out(0xD6, 0x00, 0);
    assert!(!board.cartridge.interrupt());
    board.port_out(0xB6, 0x04, 0);
    assert_eq!(board.port_in(0xB4, 0), 0x00);
}

/// Mid-step writes to `0xD6` and `0xB6` synchronize KARNAK's timer to the
/// access's clock offset so prior expirations are preserved and pre-enable
/// clock edges are not counted.
#[test]
fn karnak_mid_step_control_writes_and_irq_acknowledge_order() {
    let make_board = || {
        let rom = vec![0u8; ROM_BYTES].into_boxed_slice();
        Board::new(
            Model::Aswan,
            Cartridge::new(rom, Mapper::Karnak, SaveType::None),
            None,
        )
    };

    // Disable at clock offset 7 (now=15 -> clock 22) must preserve the clock-16 expiration.
    let mut b1 = make_board();
    write_ports(&mut b1, &[(0xB2, 0x04), (0xD6, 0x80)]);
    b1.advance(15);
    assert_eq!(b1.port_in(0xB4, 0), 0x00);
    b1.port_out(0xD6, 0x00, 7);
    b1.advance(7);
    assert_eq!(b1.port_in(0xB4, 0), 0x04);
    assert!(!b1.cartridge.interrupt());
    b1.port_out(0xB6, 0x04, 0);
    assert_eq!(b1.port_in(0xB4, 0), 0x00);

    // Enable at clock offset 7 (now=15 -> clock 22) must not consume the clock-16 edge.
    let mut b2 = make_board();
    b2.port_out(0xB2, 0x04, 0);
    b2.advance(15);
    b2.port_out(0xD6, 0x80, 7);
    b2.advance(7);
    assert_eq!(b2.cartridge.karnak().unwrap().timer_counter(), 2);
    assert_eq!(b2.port_in(0xB4, 0), 0x00);
    b2.advance(9); // clock 31: 1 edge crossed (at 24), counter -> 1
    assert_eq!(b2.port_in(0xB4, 0), 0x00);
    b2.advance(1); // clock 32: 2nd edge crossed -> fires
    assert_eq!(b2.port_in(0xB4, 0), 0x04);

    // Mid-step 0xB6 acknowledge after the [16, 24) pulse clears it cleanly;
    // mid-step 0xB6 inside [16, 24) re-latches because the level line still holds.
    let mut b3 = make_board();
    write_ports(&mut b3, &[(0xB2, 0x04), (0xD6, 0x80)]);
    b3.advance(15);
    b3.port_out(0xB6, 0x04, 10); // clock 25 (past [16, 24))
    b3.advance(10);
    assert_eq!(b3.port_in(0xB4, 0), 0x00);

    let mut b4 = make_board();
    write_ports(&mut b4, &[(0xB2, 0x04), (0xD6, 0x80)]);
    b4.advance(15);
    b4.port_out(0xB6, 0x04, 5); // clock 20 (inside [16, 24))
    b4.advance(10); // ends at clock 25
    assert_eq!(b4.port_in(0xB4, 0), 0x04);
    assert!(!b4.cartridge.interrupt());
}

/// A V30MZ program services KARNAK timer interrupts, decodes ADPCM nibbles
/// through `0xD8`/`0xD9` into Channel 2 voice mode, and stops cleanly when
/// clearing `0xD6` bit 7.
#[test]
fn karnak_timer_interrupt_and_adpcm_voice_playback_on_cpu() {
    #[rustfmt::skip]
    let program = [
        0x31, 0xC0, 0x8E, 0xD8,             // XOR AX, AX; MOV DS, AX
        0xC7, 0x06, 0x08, 0x01, 0x40, 0x00, // MOV WORD [0x0108], 0x0040 (vec 0x42)
        0xC7, 0x06, 0x0A, 0x01, 0x00, 0x40, // MOV WORD [0x010A], 0x4000
        0xB0, 0x40, 0xE6, 0xB0,             // IRQ base = 0x40
        0xB0, 0x04, 0xE6, 0xB2,             // enable Source::Cartridge (bit 2)
        0xB0, 0x22, 0xE6, 0x90,             // Ch2 enable + voice mode
        0xB0, 0x05, 0xE6, 0x94,             // Ch2 voice full left & right
        0xB0, 0x08, 0xE6, 0x91,             // headphones output on
        0xB0, 0x87, 0xE6, 0xD6,             // KARNAK enable, period 7 (128 CPU clocks)
        0xFB, 0xF4, 0xEB, 0xFD,             // STI; HLT; JMP HLT
    ];
    #[rustfmt::skip]
    let handler = [
        0x50, 0x53,                         // PUSH AX; PUSH BX
        0x8A, 0x1E, 0x00, 0x02,             // MOV BL, [0x0200]
        0x30, 0xFF,                         // XOR BH, BH
        0x80, 0xFB, 0x06,                   // CMP BL, 6
        0x73, 0x16,                         // JAE done
        0x8A, 0x87, 0x20, 0x02,             // MOV AL, [BX + 0x0220]
        0xE6, 0xD8,                         // OUT 0xD8, AL
        0xE4, 0xD9,                         // IN AL, 0xD9
        0x88, 0x87, 0x10, 0x02,             // MOV [BX + 0x0210], AL
        0xE6, 0x89,                         // OUT 0x89, AL (Ch2 voice)
        0xFE, 0xC3,                         // INC BL
        0x88, 0x1E, 0x00, 0x02,             // MOV [0x0200], BL
        0xEB, 0x04,                         // JMP ack
        // done:
        0xB0, 0x00, 0xE6, 0xD6,             // disable KARNAK & reset ADPCM
        // ack:
        0xB0, 0x04, 0xE6, 0xB6,             // acknowledge Cartridge IRQ
        0x5B, 0x58, 0xCF,                   // POP BX; POP AX; IRET
    ];
    let rom = cartridge(&program, &handler);
    let cart = Cartridge::from_pcv2_rom(rom).unwrap();
    let mut machine = Machine::new(Model::Aswan, cart, None);
    let input = [0x77, 0x77, 0x77, 0x77, 0x71, 0x71];
    assert!(machine.board.ram.write(0x0220, &input));

    machine.run_frame();

    assert_eq!(machine.board.ram.bytes()[0x0200], 6);
    assert_eq!(
        &machine.board.ram.bytes()[0x0210..0x0216],
        &[0x85, 0x8E, 0x9F, 0xBF, 0xF9, 0xFF]
    );
    // Disabled after 6 samples, so 0xD9 returned to reset 0x80 and no extra IRQ ran.
    assert_eq!(machine.board.port_in(0xD6, 0), 0x00);
    assert_eq!(machine.board.port_in(0xD9, 0), 0x80);
    // Channel 2 voice produced audible stereo samples during the frame.
    assert!(
        machine
            .board
            .sound
            .samples()
            .iter()
            .any(|&[l, r]| l != 0 && r != 0)
    );
}
