// SPDX-License-Identifier: MPL-2.0
//! Runs small programs of our own on the assembled console.

use alloc::{boxed::Box, vec, vec::Vec};

use top_i8244::{CHARACTER_ROM_LEN, CharacterRom};
use top_odyssey2::profile::Clock;

use crate::{Board, Cartridge, Firmware, Key, LaunchError, Machine, Model, Sink, stick};

/// Records what the console sends.
#[derive(Default)]
struct Screen {
    /// Line, half dot and colour of every half dot outside blanking.
    dots: Vec<(u16, u16, u8)>,
    frames: Vec<i16>,
    fields: Vec<u64>,
}

impl Sink for Screen {
    fn half_dot(&mut self, _: u64, line: u16, half_dot: u16, colour: Option<u8>) {
        if let Some(colour) = colour {
            self.dots.push((line, half_dot, colour));
        }
    }

    fn frame(&mut self, _: u64, frame: [i16; 2]) {
        self.frames.push(frame[0]);
    }

    fn field(&mut self, tick: u64) {
        self.fields.push(tick);
    }
}

fn firmware(parts: &[(usize, &[u8])]) -> Box<Firmware> {
    let mut image = Box::new([0; 1024]);
    for (at, bytes) in parts {
        image[*at..at + bytes.len()].copy_from_slice(bytes);
    }
    image
}

fn console(model: Model, parts: &[(usize, &[u8])], cartridge: Option<Cartridge>) -> Machine {
    let characters = CharacterRom([0; CHARACTER_ROM_LEN]);
    Machine::new(model, firmware(parts), characters, cartridge)
}

/// Runs `cycles` machine cycles.
fn run(machine: &mut Machine, cycles: u64) -> Screen {
    let mut screen = Screen::default();
    let end = machine.now() + cycles * machine.timebase().machine_cycle();
    machine.run_until(end, &mut screen);
    assert_eq!(machine.now(), end);
    screen
}

/// Register r of bank 0.
fn reg(machine: &Machine, r: usize) -> u8 {
    machine.cpu().registers().ram[r]
}

#[test]
fn board_clocks_agree_with_the_time_domain() {
    for model in [
        Model::Odyssey2,
        Model::VideopacG7000,
        Model::PhilipsC52,
        Model::OdysseyBrazil,
    ] {
        let grid = console(model, &[], None).timebase();
        let clock: Clock = model.clock();
        assert_eq!(
            grid.rate(),
            (
                clock.ticks_per_second_numerator,
                clock.ticks_per_second_denominator
            )
        );
        assert_eq!(grid.oscillator(), u64::from(clock.oscillator));
        assert_eq!(grid.machine_cycle(), u64::from(clock.machine_cycle));
        assert_eq!(grid.half_dot(), u64::from(clock.half_dot));
        assert_eq!(grid.line(), u64::from(clock.line));
        assert_eq!(grid.field(), u64::from(clock.frame()));
    }
}

/// Position of the first half dot drawn in another colour than the one
/// before it, on line 0.
fn first_change(screen: &Screen) -> Option<(u16, u8)> {
    screen
        .dots
        .windows(2)
        .find(|pair| pair[0].2 != pair[1].2)
        .map(|pair| (pair[1].1, pair[1].2))
}

#[test]
fn a_port_change_acts_in_state_5_of_the_first_cycle() {
    // MOV A,#0x7f; OUTL P1,A: luminance low.
    let program: &[u8] = &[0x23, 0x7f, 0x39, 0x04, 0x03];
    // NTSC: OUTL starts at tick 120 and state 5 at 168, half dot 56 from
    // power-on, which is drawn first. Position 1 is the half dot of tick 0.
    let mut machine = console(Model::Odyssey2, &[(0, program)], None);
    assert_eq!(first_change(&run(&mut machine, 8)), Some((58, 8)));
    // PAL: tick 180 + 72 = 252; the half dot of tick 250 is number 50.
    let mut machine = console(Model::VideopacG7000, &[(0, program)], None);
    assert_eq!(first_change(&run(&mut machine, 8)), Some((52, 8)));
}

#[test]
fn a_video_write_acts_at_the_end_of_its_strobe() {
    // Port 1 selects the video chip; R0 = $A3; A = background red; MOVX.
    let program: &[u8] = &[0x23, 0xb7, 0x39, 0xb8, 0xa3, 0x23, 0x20, 0x90, 0x04, 0x08];
    // MOVX is machine cycles 8 and 9. Two states into the second is tick
    // 564, the half dot numbered 188.
    let mut machine = console(Model::Odyssey2, &[(0, program)], None);
    assert_eq!(first_change(&run(&mut machine, 14)), Some((190, 1)));
}

#[test]
fn fields_interrupt_and_lines_count() {
    // The handler reads the status register, counts in R7 and returns. The
    // main program enables the interrupt and counts T1 edges.
    let handler: &[u8] = &[0x80, 0x1f, 0x93];
    let main: &[u8] = &[
        0x23, 0xb7, 0x39, 0xb8, 0xa1, 0x27, 0x62, 0x05, 0x45, 0x04, 0x19,
    ];
    let parts = [(0, [0x04, 0x10].as_slice()), (3, handler), (0x10, main)];
    // Line edges per field: see `top-i8244` note 4.
    for (model, lines) in [(Model::Odyssey2, 242_u64), (Model::VideopacG7000, 243)] {
        let mut machine = console(model, &parts, None);
        let mut screen = Screen::default();
        let field = machine.timebase().field();
        machine.run_until(3 * field, &mut screen);
        assert_eq!(reg(&machine, 7), 3);
        assert_eq!(screen.fields.len(), 3);
        for pair in screen.fields.windows(2) {
            assert_eq!(pair[1] - pair[0], field);
        }
        // Every picture has 243 lines of 366 half dots. Three NTSC fields
        // are not whole machine cycles, so the run ends inside line 0 of
        // the next one.
        let extra = (machine.now() - 3 * field) / machine.timebase().half_dot();
        assert_eq!(extra, if lines == 242 { 5 } else { 0 });
        assert_eq!(screen.dots.len() as u64, 3 * 243 * 366 + extra);
        // On PAL the last blank ends 10 ticks before the field does, after
        // the sample of the last cycle. The next cycle counts it.
        run(&mut machine, 1);
        assert_eq!(u64::from(machine.cpu().registers().timer), 3 * lines % 256);
    }
}

#[test]
fn a_status_read_releases_the_interrupt_before_the_sample() {
    // Wait for INT with JNI, then read the status register.
    let program: &[u8] = &[
        0x23, 0xb7, 0x39, 0xb8, 0xa1, 0x86, 0x09, 0x04, 0x05, 0x80, 0x04, 0x0a,
    ];
    let mut machine = console(Model::Odyssey2, &[(0, program)], None);
    let limit = 2 * machine.timebase().field();
    while machine.cpu().registers().opcode != 0x80 {
        assert!(machine.now() < limit);
        run(&mut machine, 1);
    }
    // One cycle of the MOVX is done; its strobe has not ended.
    assert!(machine.video().signals().int_low);
    run(&mut machine, 1);
    assert!(!machine.video().signals().int_low);
    assert!(!machine.cpu().registers().int_sampled);
}

#[test]
fn keyboard_and_joysticks_reach_the_program() {
    // Port 1 enables the scanner. IN A,P2 with row 2; INS A,BUS with row 0
    // and 1.
    let program: &[u8] = &[
        0x23, 0xfb, 0x39, 0x23, 0xf2, 0x3a, 0x0a, 0xaf, 0x23, 0xf0, 0x3a, 0x08, 0xae, 0x23, 0xf1,
        0x3a, 0x08, 0xad, 0x04, 0x12,
    ];
    let mut machine = console(Model::Odyssey2, &[(0, program)], None);
    machine.set_key(Key::T, true);
    machine.set_joystick(0, stick::UP | stick::BUTTON);
    machine.set_joystick(1, stick::LEFT);
    run(&mut machine, 40);
    // Column 4 reads as 7 - 4 in bits 5 to 7, and bit 4 is low.
    assert_eq!(reg(&machine, 7), 0x62);
    assert_eq!(reg(&machine, 6), 0xee);
    assert_eq!(reg(&machine, 5), 0xf7);
}

#[test]
fn external_accesses_follow_port_1() {
    // RAM selected: write $5A to location 5, read it back into R7. Copy
    // mode: write $5B to the same address, which reaches the video chip
    // only.
    let program: &[u8] = &[
        0x23, 0xaf, 0x39, 0xb8, 0x05, 0x23, 0x5a, 0x90, 0x27, 0x80, 0xaf, 0x23, 0xe7, 0x39, 0xff,
        0x17, 0x90, 0x04, 0x11,
    ];
    let mut machine = console(Model::Odyssey2, &[(0, program)], None);
    run(&mut machine, 40);
    assert_eq!(reg(&machine, 7), 0x5a);
    assert_eq!(machine.external_ram().read(5), Some(0x5a));
    assert_eq!(machine.video().peek(5), 0x5b);
}

/// 16 KiB for the latched board. Every bank loads its number into R7.
fn banks() -> Cartridge {
    let mut dump = vec![0; 0x4000];
    for (number, bank) in (0..).zip(dump.chunks_exact_mut(0x800)) {
        bank[..4].copy_from_slice(&[0xbf, number, 0x84, 0x02]);
    }
    Cartridge::from_dump(dump).unwrap()
}

#[test]
fn a_latched_cartridge_starts_in_its_last_bank() {
    // JMP $400.
    let mut machine = console(Model::Odyssey2, &[(0, &[0x84, 0x00])], Some(banks()));
    run(&mut machine, 8);
    assert_eq!(reg(&machine, 7), 7);
    // Write 3 to $80 with the RAM selected, apply the latch, JMP $400.
    let program: &[u8] = &[
        0x23, 0xaf, 0x39, 0xb8, 0x80, 0x23, 0x03, 0x90, 0x23, 0xae, 0x39, 0x84, 0x00,
    ];
    let mut machine = console(Model::Odyssey2, &[(0, program)], Some(banks()));
    run(&mut machine, 24);
    assert_eq!(reg(&machine, 7), 3);
}

#[test]
fn an_empty_slot_reads_ones() {
    // JMP $400; $FF is MOV A,R7. PC runs on.
    let mut machine = console(Model::Odyssey2, &[(0, &[0x84, 0x00])], None);
    run(&mut machine, 5);
    assert_eq!(machine.cpu().registers().pc, 0x403);
    assert_eq!(machine.cpu().registers().opcode, 0xff);
}

#[test]
fn impossible_cartridges_are_refused() {
    let refused = Err(LaunchError::CartridgeLength(0x801));
    assert_eq!(Cartridge::from_dump(vec![0; 0x801]), refused);
    assert_eq!(Cartridge::new(Board::Standard, vec![0; 0x801]), refused);
    let cartridge = Cartridge::new(Board::DataReadable, vec![0; 0x1000]).unwrap();
    assert_eq!(cartridge.board(), Board::DataReadable);
}

#[test]
fn the_reset_key_restarts_the_processor_only() {
    // MOV R7,#0x55; MOV A,#0xaf; OUTL P1,A; loop.
    let program: &[u8] = &[0xbf, 0x55, 0x23, 0xaf, 0x39, 0x04, 0x05];
    let mut machine = console(Model::Odyssey2, &[(0, program)], None);
    run(&mut machine, 101);
    let beam = machine.video().registers().half_dot;
    machine.reset();
    assert_eq!(machine.cpu().registers().pc, 0);
    assert_eq!(machine.cpu().registers().p1, 0xff);
    assert_eq!(reg(&machine, 7), 0x55);
    assert_eq!(machine.video().registers().half_dot, beam);
}

#[test]
fn sound_reaches_the_receiver() {
    // Shift register all ones, then volume 15 with the output enabled.
    let mut program = vec![0x23, 0xb7, 0x39, 0x23, 0xff];
    for address in 0xa7..=0xa9 {
        program.extend([0xb8, address, 0x90]);
    }
    program.extend([0xb8, 0xaa, 0x23, 0xaf, 0x90, 0x04, 0x13]);
    let mut machine = console(Model::Odyssey2, &[(0, &program)], None);
    let mut screen = Screen::default();
    machine.run_until(machine.timebase().field(), &mut screen);
    // The ones recirculate: the level rises once and stays.
    screen.frames.dedup();
    assert_eq!(
        screen.frames.len(),
        3,
        "silence, the rising sample, the level"
    );
    assert_eq!(screen.frames[2], 15 * 1_024);
}

#[test]
fn two_runs_are_equal() {
    let program: &[u8] = &[0x23, 0xb7, 0x39, 0xb8, 0xa3, 0x17, 0x90, 0x04, 0x05];
    let mut first = console(Model::PhilipsC52, &[(0, program)], None);
    let mut second = console(Model::PhilipsC52, &[(0, program)], None);
    let (a, b) = (run(&mut first, 9_000), run(&mut second, 9_000));
    assert!(a.dots == b.dots && a.frames == b.frames && a.fields == b.fields);
    assert_eq!(first.cpu().registers(), second.cpu().registers());
}
