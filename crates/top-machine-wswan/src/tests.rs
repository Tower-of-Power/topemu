// SPDX-License-Identifier: MPL-2.0
//! Unit tests. The programs are written here, byte by byte; no cartridge
//! image is needed.

extern crate std;

use std::{boxed::Box, vec, vec::Vec};

use top_v30mz::Bus;
use top_wswan::{
    keys::{Button, Held},
    model::Model,
    timing,
    video::{LINE_DOTS, VideoMode},
};

use crate::{Board, Machine, board::OPEN_MEMORY_VALUE};

const ROM_BYTES: usize = 0x2_0000;

/// A 128 KiB cartridge that starts `program` at `4000:0000`, the first byte
/// of the image, with `handler` at `4000:0040`.
fn cartridge(program: &[u8], handler: &[u8]) -> Box<[u8]> {
    let mut rom = vec![0u8; ROM_BYTES];
    rom[..program.len()].copy_from_slice(program);
    rom[0x40..0x40 + handler.len()].copy_from_slice(handler);
    let start = ROM_BYTES - 16;
    rom[start..start + 5].copy_from_slice(&[0xEA, 0x00, 0x00, 0x00, 0x40]);
    rom.into_boxed_slice()
}

fn board(model: Model) -> Board {
    let rom: Vec<u8> = (0..ROM_BYTES)
        .map(|at| (at >> 8) as u8 ^ at as u8)
        .collect();
    Board::new(model, rom.into_boxed_slice(), 0x8000, None)
}

fn write_ports(board: &mut Board, writes: &[(u16, u8)]) {
    for &(port, value) in writes {
        board.port_out(port, value, 0);
    }
}

// --- Whole machine -------------------------------------------------------

/// The program sets the shade table and the background and halts; the
/// picture is the background shade everywhere.
#[test]
fn program_sets_the_background() {
    for model in [Model::Aswan, Model::Sphinx, Model::Sphinx2] {
        // MOV AL, 0x54; OUT 0x1E, AL; MOV AL, 5; OUT 0x01, AL; CLI; HLT.
        let program = [0xB0, 0x54, 0xE6, 0x1E, 0xB0, 0x05, 0xE6, 0x01, 0xFA, 0xF4];
        let mut machine = Machine::new(model, cartridge(&program, &[]), 0, None);
        assert_eq!(machine.frame.len(), LINE_DOTS * 144);
        machine.run_frame();
        assert!(machine.frame.iter().all(|&dot| dot == 5));
        assert!(machine.cpu.halted);
        assert_eq!(machine.board.line, 0);
    }
}

/// The vertical blank interrupt reaches the handler once per frame, through
/// the vector base, the enable port and the acknowledge port.
#[test]
fn vertical_blank_interrupt() {
    let program = [
        0xBC, 0x00, 0x20, // MOV SP, 0x2000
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
    let mut machine = Machine::new(Model::Aswan, cartridge(&program, &handler), 0, None);
    for frames in 1..=3 {
        machine.run_frame();
        assert_eq!(machine.board.ram[0x0200], frames);
    }
    assert_eq!(machine.cpu.regs.gpr[4], 0x2000);
}

/// A frame takes the documented number of processor clocks: a loop of known
/// length runs the expected number of times.
#[test]
fn frame_length_in_clocks() {
    // INC AX (1 clock); JMP back to it (4 clocks, even target).
    let mut machine = Machine::new(Model::Aswan, cartridge(&[0x40, 0xEB, 0xFD], &[]), 0, None);
    machine.run_frame();
    let turns = u32::from(machine.cpu.regs.gpr[0]);
    let expected = timing::CLOCKS_PER_FRAME / 5;
    assert!(turns.abs_diff(expected) <= 2, "{turns} of {expected}");
}

/// The same program gives the same state twice.
#[test]
fn runs_are_repeatable() {
    let run = || {
        // INC BYTE [BX]; INC BX; JMP to the start.
        let program = [0xFE, 0x07, 0x43, 0xEB, 0xFB];
        let mut machine = Machine::new(Model::Sphinx, cartridge(&program, &[]), 0, None);
        machine.run_frame();
        machine.run_frame();
        (machine.cpu, machine.line_clock, machine.board.ram)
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
    let mut mono = Board::new(Model::Aswan, Box::default(), 0, None);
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
    let mut board = Board::new(Model::Aswan, rom, 0, Some(boot.into_boxed_slice()));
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
    let mut mono = Board::new(Model::Aswan, Box::default(), 0x2000, None);
    mono.read(0x1_0000, 0);
    assert_eq!(mono.take_wait(), 1);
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
        assert_eq!(after(0xA0, 0xFF), if colour { 0x0F } else { 0x0D });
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

/// The sprite table is copied at line 144; later writes wait for the next
/// frame.
#[test]
fn sprite_table_latch() {
    let mut board = board(Model::Aswan);
    board.port_out(0x04, 0x08, 0);
    board.write(0x0_1000, 0x11, 0);
    for _ in 0..143 {
        board.begin_line();
    }
    assert_eq!(board.sprite_table[0], 0x00);
    board.begin_line();
    assert_eq!(board.sprite_table[0], 0x11);
    board.write(0x0_1000, 0x22, 0);
    board.begin_line();
    assert_eq!(board.sprite_table[0], 0x11);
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
    // In mono mode the unit is not reachable, its registers included.
    board.port_out(0x48, 0x80, 0);
    assert_eq!(board.take_wait(), 0);
    write_ports(&mut board, &[(0x60, 0x80)]);
    assert_eq!(board.port_in(0x46, 0), 0);
    write_ports(&mut board, &setup);
    write_ports(&mut board, &[(0x48, 0x80)]);
    assert_eq!(board.ram[0x1000..0x1005], [0x02, 0x03, 0x00, 0x01, 0x00]);
    assert_eq!(board.take_wait(), 9);
    assert_eq!(board.port_in(0x46, 0), 0);
    assert_eq!(board.port_in(0x48, 0), 0);
    // A source on save RAM is refused.
    write_ports(&mut board, &setup);
    write_ports(&mut board, &[(0x42, 0x01), (0x48, 0x80)]);
    assert_eq!(board.take_wait(), 0);
    assert_eq!(board.port_in(0x46, 0), 4);
}

/// Write enable, write and read back through ports `0xBA-0xBE`.
#[test]
fn internal_eeprom_through_ports() {
    for (model, enable, write, read) in [
        (Model::Aswan, 0x0130u16, 0x0142u16, 0x0182u16),
        (Model::Sphinx, 0x1300, 0x1402, 0x1802),
    ] {
        let mut board = board(model);
        let send = |board: &mut Board, command: u16, control: u8| {
            let [low, high] = command.to_le_bytes();
            write_ports(board, &[(0xBC, low), (0xBD, high), (0xBE, control)]);
        };
        send(&mut board, enable, 0x40);
        write_ports(&mut board, &[(0xBA, 0x34), (0xBB, 0x12)]);
        send(&mut board, write, 0x20);
        send(&mut board, read, 0x10);
        assert_eq!(board.port_in(0xBA, 0), 0x34);
        assert_eq!(board.port_in(0xBB, 0), 0x12);
        assert_eq!(board.port_in(0xBE, 0) & 0x03, 0x03);
        assert_eq!(board.eeprom_memory[4..6], [0x34, 0x12]);
    }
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
    let mut machine = Machine::new(Model::Sphinx, cartridge(&[0x40, 0xEB, 0xFD], &[]), 0, None);
    write_ports(
        &mut machine.board,
        &[(0xA4, 0xFF), (0xA5, 0x00), (0xA2, 0x01)],
    );
    while machine.line_clock < timing::HBLANK_CLOCK {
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
