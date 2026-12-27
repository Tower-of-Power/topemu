// SPDX-License-Identifier: MPL-2.0
//! The first-board console on project-authored programs, and its circuits
//! against the figures of `docs/research/channelf/hardware.md`.

use top_channelf::{
    Model, Timing,
    board::Board,
    cartridge::Inserted,
    ports::{Panel, button, switch},
    ram_board::{RamBoard, RamPorts},
    slot::{Cartridge, Empty, PsuSet},
    smi_board::{RAM_BASE, RAM_LEN, SmiBoard},
    tone::{self, Envelope},
    video::{COLUMNS, Colour, ROWS, Video, WriteLatches, cell},
};
use top_f8::{ROM_LEN, Romc};
use top_state::MemId;

const CELLS_ID: MemId = MemId {
    path: *b"CELL",
    key: 0,
};
const RAM_ID: MemId = MemId {
    path: *b"CART",
    key: 1,
};

/// A console whose first firmware chip holds `program` at 0000.
fn console(program: &[u8]) -> Board {
    let mut first = Box::new([0x2b; ROM_LEN]);
    first[..program.len()].copy_from_slice(program);
    Board::new(
        Timing::FIRST_NTSC,
        [first, Box::new([0x2b; ROM_LEN])],
        CELLS_ID,
    )
}

/// Runs at least this many CPU clocks.
fn run(board: &mut Board, cartridge: &mut impl Cartridge, panel: Panel, clocks: u32) {
    let mut elapsed = 0;
    while elapsed < clocks {
        let (cycle, _) = board.step_cycle(cartridge, panel);
        elapsed += u32::from(cycle.length.phi());
        assert!(!board.state().conflict, "two drivers in {cycle:?}");
    }
}

#[test]
fn single_source_mame_profiles_wrap_after_the_partial_pal_row() {
    assert_eq!(Model::FirstNtsc.timing(), Timing::FIRST_NTSC);
    assert_eq!(Model::SecondNtsc.timing(), Timing::FIRST_NTSC);
    for model in [Model::FirstPal, Model::SecondPal] {
        let timing = model.timing();
        assert_eq!(timing.tick_rate, 16_000_000);
        assert_eq!(timing.ticks_per_phi, 8);
        assert_eq!(timing.phi_per_line, 128);
        assert_eq!(timing.ticks_per_line(), 1024);
        assert_eq!(timing.ticks_per_frame(), 319_488);
        let mut video = Video::new(timing, CELLS_ID);
        for line in 0_u16..312 {
            assert_eq!(u16::from(video.row_counter()), line / 5);
            assert_eq!(video.end_line(WriteLatches::default()), line == 311);
        }
        assert_eq!(video.row_counter(), 0);
    }
    // 60.5307 frames a second: 161,079,525 Hz over 2,661,120 ticks.
    let timing = Timing::FIRST_NTSC;
    let millihertz = timing.tick_rate * 1000 / u64::from(timing.ticks_per_frame());
    assert_eq!(millihertz, 60_530);
}

#[test]
fn a_program_draws_one_cell_at_the_next_retrace() {
    // LI 40; OUTS 1 (red). LI column; OUTS 4. LI row; OUTS 5.
    // LI 20; OUTS 0; CLR; OUTS 0. BR to itself.
    let (column, row) = (37_u8, 21_u8);
    let program = [
        0x20,
        0x40,
        0xb1,
        0x20,
        !column & 0x7f,
        0xb4,
        0x20,
        !row & 0x3f,
        0xb5,
        0x20,
        0x20,
        0xb0,
        0x70,
        0xb0,
        0x90,
        0xff,
    ];
    let mut board = console(&program);
    let mut slot = Empty;
    while !board.video().state().pending {
        board.step_cycle(&mut slot, Panel::default());
    }
    let position = (usize::from(column), usize::from(row));
    assert_eq!(
        board.video().cell(position.0, position.1),
        Some(cell::BACKGROUND)
    );
    // A line is 112 CPU clocks, so one of them ends within that time.
    run(&mut board, &mut slot, Panel::default(), 112);
    assert!(!board.video().state().pending);
    let red: Vec<_> = (0..ROWS)
        .flat_map(|row| (0..COLUMNS).map(move |column| (column, row)))
        .filter(|&(column, row)| board.video().cell(column, row) == Some(cell::RED))
        .collect();
    assert_eq!(red, [position]);
}

#[test]
fn programs_read_the_buttons_and_both_controllers() {
    // CLR; OUTS 0, 1, 4. INS 0; LR 0,A. INS 1; LR 1,A. INS 4; LR 2,A.
    // LI 40; OUTS 0. INS 1; LR 3,A. INS 4; LR 4,A. BR to itself.
    let program = [
        0x70, 0xb0, 0xb1, 0xb4, 0xa0, 0x50, 0xa1, 0x51, 0xa4, 0x52, 0x20, 0x40, 0xb0, 0xa1, 0x53,
        0xa4, 0x54, 0x90, 0xff,
    ];
    let panel = Panel {
        buttons: button::START | button::TIME,
        right: switch::PUSH | switch::FORWARD,
        left: switch::PULL | switch::LEFT,
    };
    let mut board = console(&program);
    run(&mut board, &mut Empty, panel, 400);
    let read = &board.cpu().registers().scratchpad[..5];
    // Pressed reads 0. Port 0 bit 6 silences the left controller and only
    // bits 7 and 6 of the right one.
    assert_eq!(read, [0x06, 0x77, 0xbd, 0x37, 0x00]);
}

#[test]
fn a_cartridge_of_program_storage_units_runs_and_calls_the_firmware() {
    // Firmware: JMP 0800. At 0010: LIS 7; POP.
    let mut firmware = [0x2b; 0x20];
    firmware[..3].copy_from_slice(&[0x29, 0x08, 0x00]);
    firmware[0x10..0x12].copy_from_slice(&[0x77, 0x1c]);
    // Cartridge, 1.5 KiB: JMP 0C04; there PI 0010; LR 5,A; BR to itself.
    let mut image = vec![0x2b; 0x600];
    image[..3].copy_from_slice(&[0x29, 0x0c, 0x04]);
    image[0x404..0x40a].copy_from_slice(&[0x28, 0x00, 0x10, 0x55, 0x90, 0xff]);
    let mut cartridge = PsuSet::from_image(&image);
    assert_eq!(cartridge.len(), 2);
    let mut board = console(&firmware);
    run(&mut board, &mut cartridge, Panel::default(), 400);
    assert_eq!(board.cpu().registers().scratchpad[5], 7);
    // Every device followed the program counter.
    let pc0 = board.firmware()[0].state().address.pc0;
    assert!((0x0c08..=0x0c0a).contains(&pc0));
    for index in 0..2 {
        let chip = cartridge.chip(index).expect("the chip exists");
        assert_eq!(chip.state().address.pc0, pc0);
    }
}

#[test]
fn a_cartridge_with_a_3853_has_ram_and_a_timer_interrupt() {
    // Firmware: JMP 0800.
    // Cartridge: DCI 2800; LI 5A; ST; DCI 2800; CLR; LM; LR 5,A.
    // LIS 9; OUTS C; CLR; OUTS D; LIS 3; OUTS E; LI 97; OUTS F; EI;
    // BR to itself. At 0900: LI A5; LR 6,A; BR to itself.
    let mut rom = vec![0x2b; 0x200];
    let program = [
        0x2a, 0x28, 0x00, 0x20, 0x5a, 0x17, 0x2a, 0x28, 0x00, 0x70, 0x16, 0x55, 0x79, 0xbc, 0x70,
        0xbd, 0x73, 0xbe, 0x20, 0x97, 0xbf, 0x1b, 0x90, 0xff,
    ];
    rom[..program.len()].copy_from_slice(&program);
    rom[0x100..0x105].copy_from_slice(&[0x20, 0xa5, 0x56, 0x90, 0xff]);
    let mut cartridge = SmiBoard::with_ram(rom.into_boxed_slice(), RAM_BASE, RAM_LEN, RAM_ID);
    let mut board = console(&[0x29, 0x08, 0x00]);
    run(&mut board, &mut cartridge, Panel::default(), 1000);
    assert_eq!(cartridge.ram().and_then(|ram| ram.get(0)), Some(0x5a));
    let registers = board.cpu().registers();
    assert_eq!(registers.scratchpad[5], 0x5a);
    assert_eq!(registers.scratchpad[6], 0xa5);
    // The interrupted loop's address is on the stack of every device.
    let stack = cartridge.smi().state().address.pc1;
    assert_eq!(stack, 0x0816);
    assert_eq!(board.firmware()[0].state().address.pc1, stack);
}

#[test]
fn the_3853_board_decodes_rom_before_ram() {
    let rom = vec![0x11; 0x100].into_boxed_slice();
    let mut board = SmiBoard::with_ram(rom, 0x0880, 0x100, RAM_ID);
    let ram = board.ram_mut().expect("the board has RAM");
    assert!(ram.fill(0, 0x100, 0x22));
    for (address, byte) in [
        (0x07ff, None),
        (0x0800, Some(0x11)),
        (0x08ff, Some(0x11)),
        (0x0900, Some(0x22)),
        (0x097f, Some(0x22)),
        (0x0980, None),
    ] {
        board.smi_mut().state_mut().address.dc0 = address;
        assert_eq!(board.drive(Romc::ReadData), byte, "{address:04X}");
        board.commit(Romc::WriteData, 6, 0x33);
    }
    // Only the two RAM addresses outside the ROM took the write.
    let mut written = board.ram().expect("the board has RAM").bytes().to_vec();
    written.retain(|&byte| byte == 0x33);
    assert_eq!(written.len(), 2);
}

fn latches(colour: u8, column: u8, row: u8) -> WriteLatches {
    WriteLatches {
        port1: colour << 6,
        port4: !column,
        port5: !row,
    }
}

#[test]
fn the_write_sequencer_lands_one_cell_per_line_and_loses_early_requests() {
    let mut video = Video::new(Timing::FIRST_NTSC, CELLS_ID);
    // Without a request a retrace writes nothing.
    video.end_line(latches(cell::BLUE, 1, 1));
    assert_eq!(video.cell(1, 1), Some(cell::BACKGROUND));
    // The strobe alone holds the sequencer; releasing it arms the write.
    video.write_port0(0x20);
    video.end_line(latches(cell::BLUE, 1, 1));
    assert_eq!(video.cell(1, 1), Some(cell::BACKGROUND));
    video.write_port0(0x00);
    video.end_line(latches(cell::BLUE, 1, 1));
    assert_eq!(video.cell(1, 1), Some(cell::BLUE));
    video.end_line(latches(cell::RED, 2, 1));
    assert_eq!(video.cell(2, 1), Some(cell::BACKGROUND));
    // Two requests in one line land once, with the last latches.
    for _ in 0..2 {
        video.write_port0(0x20);
        video.write_port0(0x00);
    }
    video.end_line(latches(cell::GREEN, 127, 63));
    video.end_line(latches(cell::RED, 0, 0));
    assert_eq!(video.cell(127, 63), Some(cell::GREEN));
    assert_eq!(video.cell(0, 0), Some(cell::BACKGROUND));
    assert_eq!(video.cell(128, 0), None);
    assert_eq!(video.cell(0, 64), None);
}

#[test]
fn a_frame_has_264_lines_and_66_rows() {
    let mut video = Video::new(Timing::FIRST_NTSC, CELLS_ID);
    let mut rows = Vec::new();
    let mut lines = 0;
    loop {
        rows.push(video.row_counter());
        lines += 1;
        if video.end_line(WriteLatches::default()) {
            break;
        }
    }
    assert_eq!(lines, 264);
    let expected: Vec<u8> = (0..66).flat_map(|row| [row; 4]).collect();
    assert_eq!(rows, expected);
    assert_eq!(video.row_counter(), 0);
}

/// The lengths of the runs of equal level over one frame, in rows.
fn runs(select: u8) -> Vec<(bool, usize)> {
    let mut runs: Vec<(bool, usize)> = Vec::new();
    for row in 0..66 {
        let level = tone::level(select << 6, row);
        match runs.last_mut() {
            Some((last, length)) if *last == level => *length += 1,
            _ => runs.push((level, 1)),
        }
    }
    runs
}

#[test]
fn tones_follow_the_row_counter() {
    assert_eq!(runs(0), [(false, 66)]);
    // Half periods of 2 and 4 rows. The reset at row 66 leaves the last
    // phase low, so it joins the first one of the next frame.
    let high = runs(1);
    assert_eq!(high.len(), 33);
    assert!(high.iter().all(|&(_, length)| length == 2));
    assert_eq!((high[0].0, high[32].0), (false, false));
    let middle = runs(2);
    assert_eq!(middle.len(), 17);
    assert!(middle[..16].iter().all(|&(_, length)| length == 4));
    assert_eq!(middle[16], (false, 2));
    let low = [(false, 40), (true, 8), (false, 8), (true, 8), (false, 2)];
    assert_eq!(runs(3), low);
}

#[test]
fn the_tone_halves_in_9_ms_and_restarts_on_another_selection() {
    let mut envelope = Envelope::POWER_ON;
    assert_eq!(envelope.output(true), 0);
    envelope.write_port5(0x40);
    assert_eq!((envelope.output(true), envelope.output(false)), (0xffff, 0));
    // 144 lines of 62.58 microseconds are 9.01 ms.
    for _ in 0..144 {
        envelope.end_line();
    }
    let half = envelope.output(true);
    assert!((0x7f00..=0x8000).contains(&half), "{half:04X}");
    // The row bits of the port and the same tone again change nothing.
    envelope.write_port5(0x7f);
    assert_eq!(envelope.output(true), half);
    envelope.write_port5(0x80);
    assert_eq!(envelope.output(true), 0xffff);
    envelope.write_port5(0);
    assert_eq!(envelope.output(true), 0);
}

#[test]
fn a_program_makes_the_board_sound() {
    // LI 40; OUTS 5; BR to itself.
    let mut board = console(&[0x20, 0x40, 0xb5, 0x90, 0xff]);
    let mut rows = [None; 66];
    let mut elapsed = 0;
    while elapsed < 29_568 {
        let (cycle, _) = board.step_cycle(&mut Empty, Panel::default());
        elapsed += u32::from(cycle.length.phi());
        rows[usize::from(board.video().row_counter())] = Some(board.sound());
    }
    // Rows 2 and 3 of every 4 sound, each group fainter than the last.
    let mut last = u16::MAX;
    for (row, sound) in rows.iter().enumerate().skip(1) {
        let sound = sound.expect("the row was reached");
        assert_eq!(sound > 0, row & 2 != 0, "row {row}");
        if sound > 0 {
            assert!(sound < last, "row {row}");
            last = sound;
        }
    }
}

/// A `.chf` file: hardware type 3, a ROM at 0800 and 2 KiB of RAM at 2800.
fn container(rom: &[u8]) -> Vec<u8> {
    let mut file = b"CHANNEL F       ".to_vec();
    file.extend([0x30, 0, 0, 0, 0, 1, 3, 0]);
    file.resize(0x30, 0);
    let size = u16::try_from(rom.len()).expect("a small ROM");
    let packet = (0x10 + size).next_multiple_of(16);
    file.extend(b"CHIP");
    file.extend(u32::from(packet).to_le_bytes());
    file.extend([0, 0, 0, 0, 0x00, 0x08]);
    file.extend(size.to_le_bytes());
    file.extend(rom);
    file.resize(0x30 + usize::from(packet), 0);
    file.extend(b"CHIP");
    file.extend([0x10, 0, 0, 0, 1, 0, 0, 0, 0x00, 0x28, 0x00, 0x08]);
    file
}

#[test]
fn image_files_run_on_the_board_they_ask_for() {
    // Firmware: JMP 0800. Cartridge: DCI 2800; LI 5A; ST; DCI 2800; CLR;
    // LM; LR 5,A; BR to itself.
    let program = [
        0x2a, 0x28, 0x00, 0x20, 0x5a, 0x17, 0x2a, 0x28, 0x00, 0x70, 0x16, 0x55, 0x90, 0xff,
    ];
    for (file, expected) in [
        // Without RAM the load reads the undriven bus.
        (program.to_vec(), 0xff),
        (container(&program), 0x5a),
    ] {
        let image = top_cart::channelf::load(&file).expect("a good image");
        let mut cartridge = Inserted::new(image, RAM_ID);
        let mut board = console(&[0x29, 0x08, 0x00]);
        run(&mut board, &mut cartridge, Panel::default(), 400);
        assert_eq!(board.cpu().registers().scratchpad[5], expected);
    }
}

/// A write to an I/O port as the CPU makes it.
fn write_port(cartridge: &mut impl Cartridge, port: u8, data: u8) {
    cartridge.commit(Romc::Idle, 6, port);
    cartridge.commit(Romc::PortWrite, 6, data);
}

fn read_port(cartridge: &mut impl Cartridge, port: u8) -> Option<u8> {
    cartridge.commit(Romc::Idle, 6, port);
    let data = cartridge.drive(Romc::PortRead);
    cartridge.commit(Romc::PortRead, 6, data.unwrap_or(0xff));
    data
}

#[test]
fn the_one_bit_ram_hangs_on_two_ports() {
    // The port bits of address lines A0 to A9: (first port, second port).
    let lines = [
        (0x00, 0x01),
        (0x00, 0x10),
        (0x04, 0x00),
        (0x02, 0x00),
        (0x00, 0x02),
        (0x00, 0x04),
        (0x00, 0x08),
        (0x00, 0x20),
        (0x00, 0x40),
        (0x00, 0x80),
    ];
    for (ports, base) in [(RamPorts::At20, 0x20), (RamPorts::At24, 0x24)] {
        let mut board = RamBoard::from_image(&[0x55; 0x800], ports, RAM_ID);
        for (line, (first, second)) in lines.into_iter().enumerate() {
            write_port(&mut board, base + 1, second);
            // Bit 0 selects a write, bit 3 is the data.
            write_port(&mut board, base, first | 0x09);
            assert_eq!(
                board.ram().bytes().iter().position(|&bit| bit == 1),
                Some(1 << line)
            );
            // While the line says write, the RAM does not drive bit 7.
            assert_eq!(read_port(&mut board, base), Some(first | 0x09));
            write_port(&mut board, base, first);
            assert_eq!(read_port(&mut board, base), Some(first | 0x80));
            write_port(&mut board, base, first | 0x01);
            write_port(&mut board, base, first);
            assert_eq!(read_port(&mut board, base), Some(first));
            assert!(board.ram().bytes().iter().all(|&bit| bit == 0));
        }
        // The other board's ports are silent.
        assert_eq!(read_port(&mut board, base ^ 0x04), None);
    }
}

fn write_memory(board: &mut SmiBoard, address: u16, data: u8) {
    board.smi_mut().state_mut().address.dc0 = address;
    board.commit(Romc::WriteData, 6, data);
}

fn read_memory(board: &mut SmiBoard, address: u16) -> Option<u8> {
    board.smi_mut().state_mut().address.dc0 = address;
    board.drive(Romc::ReadData)
}

#[test]
fn the_multi_cartridge_banks_8_kib_and_4_kib_steps() {
    // Every 4 KiB block holds its own number.
    let rom: Vec<u8> = (0..64_u8).flat_map(|block| [block; 0x1000]).collect();
    let mut board = SmiBoard::multi(rom.into_boxed_slice(), RAM_ID);
    for bank in 0..32_u8 {
        for half in 0..2_u8 {
            write_memory(&mut board, 0x3abc, bank | half << 5);
            let block = bank * 2 + half;
            assert_eq!(read_memory(&mut board, 0x0800), Some(block));
            let next = (block + 1 < 64).then_some(block + 1);
            assert_eq!(read_memory(&mut board, 0x1800), next);
            assert_eq!(read_memory(&mut board, 0x3000), None);
        }
    }
    write_memory(&mut board, 0x2fff, 0x77);
    assert_eq!(read_memory(&mut board, 0x2fff), Some(0x77));
    assert!(!board.latches().light);
}

#[test]
fn the_ram_board_switches_its_light() {
    let mut board = SmiBoard::with_ram(Box::new([0; 0x1800]), RAM_BASE, RAM_LEN, RAM_ID);
    write_memory(&mut board, 0x8000, 0);
    assert!(board.latches().light);
    write_memory(&mut board, 0x3000, 0);
    assert!(board.latches().light);
    write_memory(&mut board, 0x3800, 0);
    assert!(!board.latches().light);
    assert_eq!(board.latches().bank, 0);
}

#[test]
fn an_empty_slot_reads_all_ones() {
    // DCI 0800; LM; LR 0,A; BR to itself.
    let mut board = console(&[0x2a, 0x08, 0x00, 0x16, 0x50, 0x90, 0xff]);
    run(&mut board, &mut Empty, Panel::default(), 100);
    assert_eq!(board.cpu().registers().scratchpad[0], 0xff);
}

#[test]
fn two_cells_of_each_row_choose_its_background() {
    let mut video = Video::new(Timing::FIRST_NTSC, CELLS_ID);
    let mut draw = |column: u8, colour: u8| {
        video.write_port0(0x20);
        video.write_port0(0x00);
        video.end_line(latches(colour, column, 9));
    };
    draw(0, cell::GREEN);
    draw(1, cell::RED);
    draw(2, cell::BLUE);
    draw(3, cell::BACKGROUND);
    for (first, second, background) in [
        (2, 2, Colour::Black),
        (0, 2, Colour::LightBlue),
        (3, 1, Colour::LightGrey),
        (1, 0, Colour::LightGreen),
    ] {
        for (column, colour) in [(125, first), (126, second)] {
            video.write_port0(0x20);
            video.write_port0(0x00);
            video.end_line(latches(colour, column, 9));
        }
        let shown = [0, 1, 2, 3].map(|column| video.colour(column, 9));
        let expected = if background == Colour::Black {
            [Colour::White, Colour::White, Colour::White, background]
        } else {
            [Colour::Green, Colour::Red, Colour::Blue, background]
        };
        assert_eq!(shown, expected.map(Some));
    }
}
