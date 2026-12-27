// SPDX-License-Identifier: MPL-2.0
//! A host at the registers of the VIA, in the order of the Cuda's crate
//! header, and the edges of the two clocks.

use alloc::vec::Vec;
use core::num::NonZeroU64;

use top_pippin::map::{IO_BASE, Interrupt};
use top_ppc::{Access, Bus, Size};
use top_state::Slot;
use top_time::civil::CivilTime;

use super::*;
use crate::{
    Kept, Launch, Machine, Pippin, PippinExt,
    applejack::{Input, Unit, switch},
    tests::{LOOP, Program, RESET, hash, run_to},
};

const CORE: u64 = PippinTimebase::CORE_CLOCK;
const VIA_BASE: u32 = IO_BASE + 0x1_6000;
/// Registers of the VIA by number.
const DATA_B: u32 = 0;
const DIRECTION_B: u32 = 2;
const SHIFT: u32 = 10;
const AUXILIARY: u32 = 11;
const FLAGS: u32 = 13;
const ENABLES: u32 = 14;
const SHIFT_FLAG: u8 = 4;
/// Shift modes with the clock of the Cuda.
const IN: u8 = 0x0C;
const OUT: u8 = 0x1C;

fn read(machine: &mut Machine, register: u32) -> u8 {
    let address = VIA_BASE + register * 0x200;
    let value = machine.board.read(address, Size::Byte, Access::Read);
    assert_eq!(machine.board.refusal, None);
    value.unwrap() as u8
}

fn write(machine: &mut Machine, register: u32, value: u8) {
    let address = VIA_BASE + register * 0x200;
    let done = machine.board.write(address, Size::Byte, value.into());
    assert_eq!((done, machine.board.refusal), (Ok(()), None));
}

/// A machine that loops with its I/O controller open, and the VIA set up.
fn start(program: &mut Program) -> Machine {
    set_up(program.open_io().word(LOOP).machine())
}

fn set_up(mut machine: Machine) -> Machine {
    machine.run(200).unwrap();
    write(&mut machine, DATA_B, TIP | BYTEACK);
    write(&mut machine, DIRECTION_B, TIP | BYTEACK);
    write(&mut machine, AUXILIARY, IN);
    read(&mut machine, SHIFT);
    machine
}

/// Runs until a byte is through.
fn wait(machine: &mut Machine) {
    let end = machine.clock() + 2_000_000;
    while read(machine, FLAGS) & SHIFT_FLAG == 0 {
        machine.run(200).unwrap();
        assert!(machine.clock() < end, "the Cuda does not go on");
    }
}

fn send(machine: &mut Machine, packet: &[u8]) {
    write(machine, AUXILIARY, OUT);
    let mut lines = BYTEACK;
    for (index, &byte) in packet.iter().enumerate() {
        write(machine, SHIFT, byte);
        if index > 0 {
            lines ^= BYTEACK;
        }
        write(machine, DATA_B, lines);
        wait(machine);
    }
    // The flag comes with the last falling edge. As Apple's driver does, wait
    // 200 microseconds before the shift register turns round.
    machine.run(13_200).unwrap();
    write(machine, AUXILIARY, IN);
    read(machine, SHIFT);
    write(machine, DATA_B, TIP | BYTEACK);
}

/// Sends a packet and reads the answer, at most `limit` bytes.
fn ask(machine: &mut Machine, packet: &[u8], limit: usize) -> Vec<u8> {
    send(machine, packet);
    // The call for attention.
    wait(machine);
    assert_eq!(read(machine, DATA_B) & TREQ, 0);
    read(machine, SHIFT);
    let mut lines = BYTEACK;
    let mut answer = Vec::new();
    loop {
        write(machine, DATA_B, lines);
        wait(machine);
        let last = read(machine, DATA_B) & TREQ != 0;
        answer.push(read(machine, SHIFT));
        if last || answer.len() == limit {
            break;
        }
        lines ^= BYTEACK;
    }
    write(machine, DATA_B, TIP | BYTEACK);
    wait(machine);
    read(machine, SHIFT);
    answer
}

#[test]
fn the_edges_of_a_clock_are_exact() {
    for clock in [&VIA, &CUDA] {
        assert_eq!(clock.edges(0), 0);
        for edge in (1..3 * clock.clocks).step_by(7) {
            let tick = clock.tick(edge);
            assert_eq!((clock.edges(tick - 1), clock.edges(tick)), (edge - 1, edge));
        }
        let hour = 3_600 * PippinTimebase::TICKS_PER_SECOND;
        assert_eq!(clock.edges(hour) % 3_600, 0);
        assert!(clock.edges(u64::MAX) > clock.edges(PippinTimebase::HORIZON));
    }
    let second = PippinTimebase::TICKS_PER_SECOND;
    assert_eq!(
        (VIA.edges(second), CUDA.edges(second)),
        (783_360, 2_097_152)
    );
}

#[test]
fn a_timer_of_the_via_interrupts_at_its_edge() {
    let mut machine = start(&mut Program::new());
    write(&mut machine, ENABLES, 0xC0);
    write(&mut machine, 4, 100);
    write(&mut machine, 5, 0);
    let written = machine.board.now;
    let bit = Interrupt::Via.mask();
    let level = |machine: &Machine| machine.board().interrupts().read(0x2C).unwrap() & bit != 0;
    assert!(!level(&machine));
    while !level(&machine) {
        machine.advance().unwrap();
    }
    // 102 clocks after the write, at the first part that starts then.
    let due = VIA.tick(VIA.edges(written) + 102);
    let seen = machine.board.now;
    assert!(due <= seen && seen < due + 4 * CORE, "{due} {seen}");
    // The read of the counter takes the interrupt back.
    read(&mut machine, 4);
    assert!(!level(&machine));
}

#[test]
fn the_clock_and_the_parameter_memory_answer() {
    let program = Program::new().open_io().word(LOOP).clone();
    let mut kept = Kept {
        parameters: [0; 256],
        seconds: 1_000,
    };
    kept.parameters[0x10] = 0xA5;
    let seconds = |away, now| {
        let launch = Launch {
            kept: Some(&kept),
            away,
            now,
            ..program.launch()
        };
        let mut machine = set_up(Machine::new(launch).unwrap());
        let answer = ask(&mut machine, &[1, 3], 100);
        assert_eq!(answer[..3], [1, 0, 3]);
        let memory = ask(&mut machine, &[1, 7, 0, 0x10], 4);
        assert_eq!(memory, [1, 0, 7, 0xA5]);
        u32::from_be_bytes(answer[3..].try_into().unwrap())
    };
    assert_eq!(seconds(Some(50), CivilTime::MIN), 1_050);
    assert_eq!(seconds(None, CivilTime::MIN), 2_082_844_800);
    let mut machine = start(&mut Program::new());
    let desktop = machine.board().desktop();
    assert_eq!(desktop.cuda().seconds(), 3_029_529_600);
    ask(&mut machine, &[1, 9, 0, 0, 0, 7], 100);
    let cuda = machine.board().desktop().cuda();
    assert_eq!((cuda.kept().seconds, cuda.date_writes()), (7, 1));
}

#[test]
fn an_empty_desktop_bus_does_not_answer() {
    let mut machine = start(&mut Program::new());
    // Talk to register 3 of address 3, and a reset of the bus.
    assert_eq!(ask(&mut machine, &[0, 0x3F], 100), [0, 0x82, 0x3F]);
    assert_eq!(ask(&mut machine, &[0, 0x00], 100), [0, 0x80, 0x00]);
}

#[test]
fn a_controller_answers_the_program() {
    let mut machine = start(&mut Program::new());
    let ports = &mut machine.board.desktop.ports;
    assert!(ports.plug(1, Unit::AppleJack));
    // The full form of register 0, then a poll with nothing new.
    assert_eq!(ask(&mut machine, &[0, 0x3B, 0, 0x46], 100), [0, 0x80, 0x3B]);
    let input = Input {
        switches: switch::RED,
        right: -3,
        down: 5,
    };
    assert!(machine.board.desktop.ports.input(1, input));
    let report = [0, 0x80, 0x3C, 0x85, 0xFD, 0xBF, 0xFF];
    assert_eq!(ask(&mut machine, &[0, 0x3C], 100), report);
    assert_eq!(ask(&mut machine, &[0, 0x3C], 100), [0, 0x82, 0x3C]);
    // The reset button does not reach the unit.
    let before = *machine.board.desktop.ports();
    machine.reset();
    assert_eq!(*machine.board.desktop.ports(), before);
}

#[test]
fn the_serial_bus_reaches_the_clock_generator() {
    let mut machine = start(&mut Program::new());
    let before = machine.board.generator.clock();
    // D2, N2 and P2 in one transfer.
    let write = [1, 0x25, 0x52, 1, 0x52, 20, 25, 0x02];
    assert_eq!(ask(&mut machine, &write, 100), [1, 0, 0x25]);
    let after = machine.board.generator.clock();
    assert_ne!(before, after);
    // 20 MHz * 25 / (20 * 2).
    assert_eq!(after.hertz / after.divider, 12_500_000);
    let read = [1, 0x25, 0x52, 0, 0x53];
    assert_eq!(ask(&mut machine, &read, 6), [1, 0, 0x25, 0x41, 20, 25]);
    // No register 9, no device at 0x50; the encoder takes a write only.
    let nine = [1, 0x25, 0x52, 9, 0x52, 0];
    assert_eq!(ask(&mut machine, &nine, 100), [2, 5, 1, 0x25]);
    assert_eq!(ask(&mut machine, &[1, 0x22, 0xA0, 0], 100), [2, 5, 1, 0x22]);
    assert_eq!(ask(&mut machine, &[1, 0x22, 0x88, 0, 1], 100), [1, 0, 0x22]);
    assert_eq!(ask(&mut machine, &[1, 0x22, 0x89], 100), [2, 5, 1, 0x22]);
}

#[test]
fn the_power_switch() {
    // The program counts its starts in memory.
    let mut program = Program::new();
    program
        .open_io()
        .set(1, 0x4000)
        // lwz r2, 0(r1); addi r2, r2, 1; stw r2, 0(r1)
        .words(&[0x8041_0000, 0x3842_0001, 0x9041_0000, LOOP]);
    let mut machine = set_up(program.machine());
    let starts = |machine: &Machine| {
        let bytes = &machine.board().memory().ram().bytes()[0x4000..0x4004];
        u32::from_be_bytes(bytes.try_into().unwrap())
    };
    let first = starts(&machine);
    send(&mut machine, &[1, 0x11]);
    machine.run(50_000).unwrap();
    assert_eq!(starts(&machine), first.wrapping_add(1));
    assert!(!machine.board().desktop().is_off() && !machine.is_halted());

    let mut machine = set_up(machine);
    send(&mut machine, &[1, 0x0A]);
    machine.run(50_000).unwrap();
    assert!(machine.board().desktop().is_off() && machine.is_halted());
    let (at, tb) = (machine.board.desktop.at, machine.cpu().reg.tb);
    machine.run(100_000).unwrap();
    let now = machine.now().edge;
    machine.board.settle(now);
    // The Cuda and its clock go on.
    assert!(machine.board.desktop.at > at + 50_000 * CORE);
    assert_eq!((machine.cpu().reg.tb, machine.cpu().reg.pc), (tb, RESET));
    assert_eq!(starts(&machine), first.wrapping_add(1));
    machine.reset();
    assert!(!machine.board().desktop().is_off());
    machine.run(200).unwrap();
    assert_eq!(starts(&machine), first.wrapping_add(2));
}

/// Stores a byte in a register of the VIA, through `r30` and `r31`.
fn store(program: &mut Program, register: u32, value: u8) {
    program
        .set(30, VIA_BASE + register * 0x200)
        .set(31, value.into())
        .word(38 << 26 | 31 << 21 | 30 << 16);
}

/// Sends the first byte of a packet with a timer running, then reads the
/// flags in a loop.
fn busy() -> Program {
    let mut program = Program::new();
    program.open_io();
    for (register, value) in [
        (DATA_B, TIP | BYTEACK),
        (DIRECTION_B, TIP | BYTEACK),
        // Free-running timer 1.
        (AUXILIARY, OUT | 0x40),
        (4, 40),
        (5, 0),
        (ENABLES, 0xC4),
        (SHIFT, 0x01),
        (DATA_B, BYTEACK),
    ] {
        store(&mut program, register, value);
    }
    program
        .set(1, VIA_BASE + FLAGS * 0x200)
        // lbz r2, 0(r1); b -4
        .words(&[0x8841_0000, 0x4BFF_FFFC]);
    program
}

#[test]
fn a_cut_changes_nothing_inside_a_transfer() {
    let program = busy();
    let end = 7_000;
    let power_on = || Pippin::power_on(program.launch(), NonZeroU64::MIN).unwrap();
    let mut whole = power_on();
    run_to(&mut whole, end);
    let expected = hash(&mut whole);
    let via = whole.machine().board().desktop().via();
    // The byte is through and the timer has run out.
    assert_eq!(via.flags & 0x44, 0x44);

    let mut parts = power_on();
    let mut first: Slot<Machine> = parts.slot();
    let mut kept: Slot<Machine> = parts.slot();
    parts.save(&mut first).unwrap();
    let mut clock = 0;
    while clock < end {
        clock = (clock + 1 + clock * 5 % 23).min(end);
        run_to(&mut parts, clock);
        parts.save(&mut kept).unwrap();
        parts.load(&mut first).unwrap();
        parts.load(&mut kept).unwrap();
    }
    assert_eq!(hash(&mut parts), expected);
}

/// Turns on the small frame of the output tests.
fn picture(machine: &mut Machine) {
    let frame = [
        (0x34, 10),
        (0x3C, 18),
        (0x40, 40),
        (0x54, 2),
        (0x58, 5),
        (0x64, 6),
        (0x20, 1 << 4),
    ];
    for (offset, value) in frame {
        let address = 0xF080_0000 + offset;
        let done = machine.board.write(address, Size::Word, value << 20);
        assert_eq!((done, machine.board.refusal), (Ok(()), None));
    }
}

/// As a cut does, brings every device to the present moment after each part,
/// while a command changes the pixel clock and its answer goes out.
#[test]
fn stopping_at_every_part_changes_nothing_in_an_answer() {
    let run = |cuts: bool| {
        let mut machine = start(&mut Program::new());
        picture(&mut machine);
        assert!(machine.board.beam.is_running());
        let first = machine.board.generator.clock();
        send(&mut machine, &[1, 0x25, 0x52, 1, 0x52, 20, 25, 0x02]);
        let go = |machine: &mut Machine, clocks: u64| {
            let end = machine.clock() + clocks;
            while machine.clock() < end {
                machine.advance().unwrap();
                if cuts {
                    let now = machine.now().edge;
                    machine.board.settle(now);
                }
            }
            let now = machine.now().edge;
            machine.board.settle(now);
        };
        // The command and the call, then the first byte of the answer.
        go(&mut machine, 15_000);
        assert_ne!(machine.board.generator.clock(), first);
        assert_eq!(read(&mut machine, DATA_B) & TREQ, 0);
        assert_ne!(read(&mut machine, FLAGS) & SHIFT_FLAG, 0);
        read(&mut machine, SHIFT);
        write(&mut machine, DATA_B, BYTEACK);
        go(&mut machine, 15_000);
        assert_eq!(read(&mut machine, SHIFT), 1);
        machine
    };
    let (whole, parts) = (run(false), run(true));
    assert_eq!(whole.clock(), parts.clock());
    let (left, right) = (&whole.board, &parts.board);
    assert_eq!(left.desktop.via, right.desktop.via);
    assert_eq!(left.desktop.cuda, right.desktop.cuda);
    assert_eq!(left.desktop.wires, right.desktop.wires);
    assert_eq!(left.desktop.at, right.desktop.at);
    assert_eq!(left.generator, right.generator);
    assert_eq!(left.beam, right.beam);
    assert_eq!(whole.cpu(), parts.cpu());
}

#[test]
fn a_reset_beyond_the_cut_is_a_valid_state() {
    let mut system = Pippin::power_on(busy().launch(), NonZeroU64::MIN).unwrap();
    run_to(&mut system, 4_001);
    system.pippin_reset(&mut ()).unwrap();
    let mut slot = system.slot();
    system.save(&mut slot).unwrap();
    system.load(&mut slot).unwrap();
    run_to(&mut system, 9_000);
    assert!(!system.pippin_is_off());
}

#[test]
fn a_state_brings_the_units_and_their_input_back() {
    let mut system = Pippin::power_on(busy().launch(), NonZeroU64::MIN).unwrap();
    run_to(&mut system, 4_001);
    assert_eq!(system.pippin_plug(2, Unit::AppleJack), Ok(false));
    assert_eq!(system.pippin_input(0, Input::default()), Ok(false));
    let empty = hash(&mut system);
    assert_eq!(system.pippin_plug(0, Unit::AppleJack), Ok(true));
    let input = Input {
        switches: switch::UP | 1 << 5,
        right: 100,
        down: 0,
    };
    assert_eq!(system.pippin_input(0, input), Ok(true));
    let held = hash(&mut system);
    assert_ne!(held, empty);
    let mut slot = system.slot();
    system.save(&mut slot).unwrap();
    assert_eq!(system.pippin_plug(0, Unit::Empty), Ok(true));
    assert_eq!(hash(&mut system), empty);
    system.load(&mut slot).unwrap();
    assert_eq!(hash(&mut system), held);
    let ports = system.machine().board().desktop().ports();
    assert_eq!(ports.unit(0), Some(Unit::AppleJack));
    assert_eq!(
        (ports.switches(0), ports.switches(1)),
        (Some(switch::UP), None)
    );
}

#[test]
fn a_state_with_the_devices_behind_the_cut_is_refused() {
    let machine = Program::new().machine();
    let valid = |at, off, halted| {
        let mut scalars = machine.board.desktop.cuda_scalars();
        (scalars.at, scalars.off) = (at, off);
        scalars.is_valid(500, halted) && scalars.has_reached(100)
    };
    assert!(valid(100, false, false) && valid(500, true, true));
    assert!(!valid(99, false, false) && !valid(501, false, false));
    assert!(!valid(100, true, false));
    let mut scalars = machine.board.desktop.cuda_scalars();
    scalars.wires.transfer = ENCODE + 1;
    assert!(!scalars.is_valid(500, false));
}

#[test]
fn cuda_polls_a_keyboard_and_mouse_on_the_same_wire() {
    let mut machine = start(&mut Program::new());
    let ports = &mut machine.board.desktop.ports;
    assert!(ports.plug(1, Unit::Keyboard));
    assert!(ports.plug(0, Unit::Mouse));
    assert!(ports.set_keys(1, [(1 << 0x38) | 1, 0]));
    assert!(ports.mouse(0, true, -2, 4));
    // The mouse requests service while the Cuda reads Shift and A.
    assert_eq!(ask(&mut machine, &[0, 0x2C], 5), [0, 0x81, 0x2C, 0x38, 0]);
    assert_eq!(ask(&mut machine, &[0, 0x3C], 5), [0, 0x80, 0x3C, 4, 0xFE]);
    assert_eq!(ask(&mut machine, &[0, 0x2C], 5), [0, 0x82, 0x2C]);
}

#[test]
fn pippin_adb_observation_tracks_listen_and_unanswered_talk_until_reset() {
    let mut machine = start(&mut Program::new());
    assert!(machine.board.desktop.ports.plug(1, Unit::AppleJack));
    assert_eq!(ask(&mut machine, &[0, 0x3b, 0, 0x46], 100), [0, 0x80, 0x3b]);
    let desktop = machine.board().desktop();
    let event = desktop.last_adb().unwrap();
    assert_eq!(event.command, 0x3b);
    assert_eq!(event.bytes(), [0, 0x46]);
    assert_eq!(desktop.ports().link(1).unwrap().0.handler, 0x46);
    let at = event.at;
    assert_eq!(ask(&mut machine, &[0, 0x2c], 100), [0, 0x82, 0x2c]);
    let talk = machine.board().desktop().last_adb().unwrap();
    assert!(talk.at.edge > at.edge);
    assert_eq!(talk.command, 0x2c);
    assert!(talk.bytes().is_empty());
    machine.reset();
    assert_eq!(machine.board().desktop().last_adb(), None);
    assert_eq!(
        machine.board().desktop().ports().link(1).unwrap().0.handler,
        0x46
    );
}
