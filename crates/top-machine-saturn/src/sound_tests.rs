// SPDX-License-Identifier: MPL-2.0
//! The sound processor with programs written for these tests, in the sound RAM.

use alloc::vec::Vec;

use top_bus::Master;
use top_saturn::bus::{Access, Width};
use top_smpc::Command;
use top_state::Stateful;
use top_time::Time;

use crate::machine::Machine;
use crate::machine_tests::{command, machine, restored, rom, same, until};
use crate::sound;

const ENTRY: u32 = 0x3FC;
/// The words that the programs count in.
const STARTS: u32 = 0x1004;
const LOOPS: u32 = 0x1000;
const INTERRUPTS: u32 = 0x1008;

/// `addq.l #1, STARTS.w`, the first instruction of each program.
const COUNT_START: [u16; 2] = [0x52B8, 0x1004];
/// `addq.l #1, LOOPS.w; bra` to itself.
const LOOP: [u16; 3] = [0x52B8, 0x1000, 0x60FA];
/// `bra` to itself.
const STAY: u16 = 0x60FE;

/// `move.w #value, register` of the SCSP.
fn set(register: u16, value: u16) -> [u16; 4] {
    [0x33FC, value, 0x0010, register]
}

fn put(machine: &mut Machine, address: u32, words: &[u16]) {
    for (at, word) in (address..).step_by(2).zip(words) {
        let scsp = &mut machine.devices.hw.scsp;
        assert!(scsp.write_sound_ram(at, &word.to_be_bytes()));
    }
}

/// A console with `program` in the sound RAM and the sound processor held.
fn held(rom: &[u8], program: &[u16]) -> Machine {
    let mut machine = machine(rom);
    // The stack, and the entry of the program.
    put(&mut machine, 0, &[0, 0x8000, 0, 0x03FC]);
    put(&mut machine, ENTRY, &COUNT_START);
    put(&mut machine, ENTRY + 4, program);
    machine
}

fn count(machine: &Machine, address: u32) -> u32 {
    let at = address as usize;
    let bytes = machine.devices.hw.scsp.sound_ram();
    u32::from_be_bytes(bytes[at..at + 4].try_into().unwrap())
}

fn samples(machine: &mut Machine, count: u64) {
    let length = count * machine.devices.time.sound_sample();
    let target = Time::saturn(machine.now().edge + length);
    machine.run_until(target).unwrap();
}

#[test]
fn the_reset_line_starts_and_stops_the_processor() {
    let mut machine = held(&rom(false, |_| {}), &LOOP);
    samples(&mut machine, 4);
    assert_eq!(count(&machine, STARTS), 0);
    command(&mut machine, Command::Sndon);
    samples(&mut machine, 4);
    assert_eq!(count(&machine, STARTS), 1);
    // The loop has eight accesses of six clocks, and two clocks inside.
    let before = count(&machine, LOOPS);
    samples(&mut machine, 100);
    let loops = count(&machine, LOOPS) - before;
    assert!(loops.abs_diff(100 * 256 / 50) <= 1, "{loops} loops");
    // It starts again although it is on.
    command(&mut machine, Command::Sndon);
    samples(&mut machine, 4);
    assert_eq!(count(&machine, STARTS), 2);
    command(&mut machine, Command::Sndoff);
    let before = count(&machine, LOOPS);
    samples(&mut machine, 10);
    assert_eq!(count(&machine, LOOPS), before);
    assert_eq!(count(&machine, STARTS), 2);
}

#[test]
fn sound_cpu_lfo_writes_take_effect_on_the_scsp_sample_grid() {
    // The sound processor comes out of reset after the first sample.
    // Change to the fastest rate during the initial 1020-sample interval.
    let program = [
        set(0x0012, 0x7DEF), // Square waves, full depth.
        set(0x0002, 0x2000),
        set(0x0006, 8),
        set(0x000A, 0x8000), // Envelope off.
        set(0x0000, 0x1820),
    ];
    let mut program: Vec<u16> = program.into_iter().flatten().collect();
    program.push(STAY);
    let image = rom(false, |_| {});
    let mut machine = held(&image, &program);
    put(&mut machine, 0x2000, &[0x4000; 9]);
    command(&mut machine, Command::Sndon);
    until(&mut machine, |m| m.devices.hw.scsp.state().time == 1020);
    let state = machine.devices.hw.scsp.state();
    assert_eq!((state.lfo[0].phase, state.lfo[0].remaining), (1, 1));
    assert_eq!(state.playback[0].output, 16_256);
    let mut copy = restored(&machine, &image);
    for console in [&mut machine, &mut copy] {
        until(console, |m| m.devices.hw.scsp.state().time == 1146);
        let state = console.devices.hw.scsp.state();
        assert_eq!(state.lfo[0].phase, 127);
        assert_eq!(state.playback[0].output, 16_256);
        until(console, |m| m.devices.hw.scsp.state().time == 1147);
        let state = console.devices.hw.scsp.state();
        assert_eq!(state.lfo[0].phase, 128);
        assert_eq!(state.playback[0].output, 1040);
        // The unprogrammed neighbour is still on the slowest setting.
        assert_eq!(state.lfo[1].phase, 2);
    }
    same(&machine, &copy);
}

#[test]
fn sound_cpu_routes_slot_31_to_slot_4_and_the_main_bus_reads_both_banks() {
    // Slot 31 writes +1. Five slots later, slot 4 reads it on both
    // inputs. A one-word loop keeps the carrier's base address at zero.
    let program = [
        set(0x03E2, 0x2000),
        set(0x03E6, 1),
        set(0x03EC, 0x100),
        set(0x03E0, 0x0820),
        set(0x0082, 0x2100),
        set(0x0086, 1),
        set(0x008C, 0x100),
        set(0x008E, 0xF000 | 0x3B << 6 | 0x3B),
        set(0x0080, 0x1820),
    ];
    let mut program: Vec<u16> = program.into_iter().flatten().collect();
    program.push(STAY);
    let mut machine = held(&rom(false, |_| {}), &program);
    put(&mut machine, 0x2000, &[1]);
    put(&mut machine, 0x2100, &[100, 900]);
    command(&mut machine, Command::Sndon);
    until(&mut machine, |m| {
        m.devices.hw.scsp.state().playback[31].output == 1
    });
    assert_eq!(machine.devices.hw.scsp.state().playback[4].output, 100);
    samples(&mut machine, 2);
    assert_eq!(machine.devices.hw.scsp.state().playback[4].output, 900);
    for address in [0x05B0_063E, 0x05B0_067E] {
        assert_eq!(
            machine.devices.hw.read(Access::read(address, Width::Word)),
            1
        );
    }
    machine.devices.reset_chips();
    let reset = machine.devices.hw.scsp.state();
    assert_eq!(reset.stack, [0; 64]);
    assert_eq!(reset.playback[31].output, 0);
}

#[test]
fn sound_cpu_programs_an_effect_visible_in_sound_ram_and_on_the_main_bus() {
    // Invert MEMS 0 with coefficient -1 and write the result to both
    // EFREG 0 and the word at byte address 2000h on the following step.
    let program = [
        set(0xE02, 0x1234),
        set(0x700, 0x8000),
        set(0x780, 0x1000),
        set(0x802, 0xA000),
        set(0x804, 2),
        set(0x80E, 0x100),
        set(0x80C, 0xD000),
    ];
    let mut program: Vec<u16> = program.into_iter().flatten().collect();
    program.push(STAY);
    let mut machine = held(&rom(false, |_| {}), &program);
    command(&mut machine, Command::Sndon);
    samples(&mut machine, 12);
    for address in [0x05B0_0EC0, 0x05A0_2000] {
        assert_eq!(
            machine.devices.hw.read(Access::read(address, Width::Word)),
            0xEDCC
        );
    }
    machine.devices.reset_chips();
    let state = machine.devices.hw.scsp.state();
    assert_eq!(state.dsp, top_scsp::Dsp::POWER_ON);
    assert_eq!(state.efreg, [0; 16]);
}

#[test]
fn sound_cpu_dma_keys_a_slot_and_interrupts_both_processors() {
    // Load the first seven words of slot 31 from RAM. Enable the
    // level-three autovector and the sound request before the transfer.
    let program = [
        set(0x0424, 0x10),
        set(0x0426, 0x10),
        set(0x041E, 0x10),
        set(0x042A, 0x10),
        set(0x0408, 0xF800),
        set(0x0412, 0x2000),
        set(0x0414, 0x03E0),
        set(0x0416, 0x100E),
    ];
    let mut program: Vec<u16> = program.into_iter().flatten().collect();
    // STOP, then copy the slot monitor to RAM in a loop after the interrupt.
    program.extend([0x4E72, 0x2000, 0x31F9, 0x0010, 0x0408, 0x1010, 0x60F6]);
    let mut machine = held(&rom(false, |_| {}), &program);
    put(&mut machine, 0x2000, &[0x1820, 0x2100, 0, 1, 0, 0, 0x100]);
    put(&mut machine, 0x2100, &[0x4321]);
    put(&mut machine, 4 * 27, &[0, 0x0600]);
    let mut handler = set(0x0422, 0x10).to_vec();
    handler.extend([0x52B8, 0x1008, 0x4E73]); // Count and return.
    put(&mut machine, 0x600, &handler);
    command(&mut machine, Command::Sndon);
    samples(&mut machine, 20);
    assert_eq!(count(&machine, INTERRUPTS), 1);
    // Attack with attenuation 640. SDIR bypasses it only in the audio path.
    assert_eq!(count(&machine, 0x1010), 0x0014_0000);
    let devices = &mut machine.devices;
    assert_eq!(
        devices.transact(Access::read(0x05B0_0408, Width::Word), 0),
        20
    );
    assert_eq!(devices.hw.scsp.state().playback[31].output, 0x4321);
    assert_eq!(devices.hw.scsp.sound_interrupt(), 0);
    assert!(devices.hw.board.sound_line);
    let source = top_scu::Source::SoundRequest.bit();
    assert_ne!(devices.scu.state().status & source, 0);
    let slot = Access::read(0x05B0_03E0, Width::Long);
    assert_eq!(devices.transact(slot, 0), 0x0820_2100);
    devices.transact(Access::write(0x05B0_042E, Width::Word), 0x10);
    assert!(!devices.hw.board.sound_line);
}

#[test]
fn main_bus_dma_replays_a_staged_command_and_reset_keeps_the_copied_words() {
    let image = rom(false, |_| {});
    let mut machine = machine(&image);
    let devices = &mut machine.devices;
    devices.transact(Access::write(0x05B0_0800, Width::Long), 0xABCD_1234);
    devices.transact(Access::write(0x05B0_0412, Width::Word), 0xFFFC);
    devices.transact(Access::write(0x05B0_0417, Width::Byte), 4);
    let mut copy = restored(&machine, &image);
    for console in [&mut machine, &mut copy] {
        let devices = &mut console.devices;
        // DMEA high and DRGA, then only the high byte of the command.
        devices.transact(Access::write(0x05B0_0414, Width::Word), 0x7800);
        devices.transact(Access::write(0x05B0_0416, Width::Byte), 0x30);
        let ram = Access::read(0x05A7_FFFC, Width::Long);
        assert_eq!(devices.transact(ram, 0), 0xABCD_1234);
        assert_eq!(devices.hw.scsp.read(0x416), Some(0x2000));
        assert_eq!(devices.hw.scsp.read(0x420), Some(0x10));
        devices.reset_chips();
        assert_eq!(devices.hw.scsp.read(0x416), Some(0));
        assert_eq!(devices.hw.scsp.read(0x420), Some(0));
        assert_eq!(devices.hw.scsp.read(0x42C), Some(0));
        assert_eq!(devices.transact(ram, 0), 0xABCD_1234);
    }
    same(&machine, &copy);
}

#[test]
fn a_timer_wakes_the_processor_with_its_automatic_vector() {
    let timer = set(0x0418, 0x00F0);
    // Timer A at level 3, then `stop #$2000` and back to it.
    let program = [
        set(0x0424, 0x40),
        set(0x0426, 0x40),
        timer,
        set(0x0422, 0x40),
        set(0x041E, 0x40),
    ];
    let mut program: Vec<u16> = program.into_iter().flatten().collect();
    program.extend([0x4E72, 0x2000, 0x60FA]);
    let mut machine = held(&rom(false, |_| {}), &program);
    put(&mut machine, 4 * 27, &[0, 0x0600]);
    let mut handler = timer.to_vec();
    handler.extend(set(0x0422, 0x40));
    // addq.l #1, INTERRUPTS.w; rte
    handler.extend([0x52B8, 0x1008, 0x4E73]);
    put(&mut machine, 0x600, &handler);
    command(&mut machine, Command::Sndon);
    samples(&mut machine, 100);
    let interrupts = count(&machine, INTERRUPTS);
    assert!((5..=7).contains(&interrupts), "{interrupts} interrupts");
    assert_eq!(count(&machine, STARTS), 1);
}

#[test]
fn level_seven_is_taken_once_for_each_edge() {
    // The processor asks itself: source 5 at level 7, which nobody clears.
    let program = [
        set(0x0424, 0x20),
        set(0x0426, 0x20),
        set(0x0428, 0x20),
        set(0x041E, 0x20),
        set(0x0420, 0x20),
    ];
    let mut program: Vec<u16> = program.into_iter().flatten().collect();
    program.extend(LOOP);
    let mut machine = held(&rom(false, |_| {}), &program);
    put(&mut machine, 4 * 31, &[0, 0x0600]);
    put(&mut machine, 0x600, &[0x52B8, 0x1008, 0x4E73]);
    command(&mut machine, Command::Sndon);
    samples(&mut machine, 20);
    assert_eq!(count(&machine, INTERRUPTS), 1);
    assert!(count(&machine, LOOPS) > 10);
}

#[test]
fn a_request_of_the_sound_processor_reaches_the_scu() {
    let program = [set(0x042A, 0x20), set(0x042C, 0x20)];
    let mut program: Vec<u16> = program.into_iter().flatten().collect();
    program.push(STAY);
    let mut machine = held(&rom(false, |_| {}), &program);
    assert!(!machine.devices.hw.board.sound_line);
    command(&mut machine, Command::Sndon);
    samples(&mut machine, 4);
    assert!(machine.devices.hw.board.sound_line);
}

#[test]
fn bytes_have_lanes_and_the_gap_is_empty() {
    let program = [
        // move.w #$1234, $80000; move.w $80000, $1010.w
        0x33FC, 0x1234, 0x0008, 0x0000, 0x31F9, 0x0008, 0x0000, 0x1010,
        // move.b #$02, $10041E; move.b #$34, $10041F
        0x13FC, 0x0002, 0x0010, 0x041E, 0x13FC, 0x0034, 0x0010, 0x041F,
        // move.b #$56, $1015.w
        0x11FC, 0x0056, 0x1015, STAY,
    ];
    let mut machine = held(&rom(false, |_| {}), &program);
    put(&mut machine, 0x1010, &[0xFFFF, 0, 0x7777]);
    command(&mut machine, Command::Sndon);
    samples(&mut machine, 4);
    assert_eq!(count(&machine, 0), 0x8000);
    assert_eq!(count(&machine, 0x1010), 0);
    assert_eq!(count(&machine, 0x1014), 0x7756_0000);
    let scsp = &machine.devices.hw.scsp;
    assert_eq!(scsp.state().common_at(0x41E), 0x0234);
}

#[test]
fn an_access_that_nothing_answers_ends_with_a_reset() {
    // tst.w $200000
    let mut program = [0x4A79, 0x0020, 0x0000].to_vec();
    program.extend(LOOP);
    let rom = rom(false, |_| {});
    let mut machine = held(&rom, &program);
    command(&mut machine, Command::Sndon);
    samples(&mut machine, 20);
    assert_eq!(count(&machine, STARTS), 1);
    assert_eq!(count(&machine, LOOPS), 0);
    // It is far behind the board now, and its state is still a good one.
    let mut copy = restored(&machine, &rom);
    for machine in [&mut machine, &mut copy] {
        // nop, three times
        put(machine, ENTRY + 4, &[0x4E71; 3]);
        command(machine, Command::Sndon);
        // Between the command and the next clock of the processor, too.
        let _ = restored(machine, &rom);
        samples(machine, 4);
        assert_eq!(count(machine, STARTS), 2);
        assert!(count(machine, LOOPS) > 0);
    }
    same(&copy, &machine);
}

#[test]
fn the_reset_instruction_restarts_only_the_processor() {
    let mut program = set(0x041E, 0x20).to_vec();
    program.extend([0x4E70, STAY]);
    let mut machine = held(&rom(false, |_| {}), &program);
    command(&mut machine, Command::Sndon);
    samples(&mut machine, 10);
    assert!(count(&machine, STARTS) > 5);
    let scsp = &machine.devices.hw.scsp;
    assert_eq!(scsp.state().common_at(0x41E), 0x20);
}

#[test]
fn a_cut_changes_nothing_and_a_forged_processor_is_refused() {
    let rom = rom(false, |_| {});
    let mut machine = held(&rom, &LOOP);
    command(&mut machine, Command::Sndon);
    until(&mut machine, |machine| count(machine, LOOPS) > 5);
    for _ in 0..40 {
        machine.step().unwrap();
        let mut copy = restored(&machine, &rom);
        copy.step().unwrap();
        machine.step().unwrap();
        same(&copy, &machine);
    }
    let time = machine.devices.time;
    let refused = |forge: &dyn Fn(&mut crate::state::Scalars)| {
        let mut scalars = machine.scalars();
        assert!(Machine::validate(&scalars, &machine.params).is_ok());
        forge(&mut scalars);
        Machine::validate(&scalars, &machine.params).is_err()
    };
    let position = |tick: u64| {
        let mut cpu = sound::processor(time);
        cpu.skip_to(tick);
        move |scalars: &mut crate::state::Scalars| {
            cpu.save_scalars(&mut scalars.sound_cpu);
        }
    };
    let now = machine.now().edge;
    assert!(!refused(&position(now)));
    assert!(refused(&position(0)), "too far behind");
    assert!(refused(&position(now + time.line())), "too far ahead");
    let late = time.horizon();
    assert!(refused(&|scalars| scalars
        .board
        .sound
        .reset(time, true, late)));
}

#[test]
fn every_request_of_a_field_has_the_time_of_the_saturn() {
    // For ever: addq.b #1, d0; bpl over the reset; reset; move.w $10041E,
    // $10041E; addq.l #1, LOOPS.w. Each half of 256 rounds loops or restarts.
    let program = [
        0x5200, 0x6A02, 0x4E70, 0x33F9, 0x0010, 0x041E, 0x0010, 0x041E, 0x52B8, 0x1000, 0x60EA,
    ];
    let mut machine = held(&rom(false, |_| {}), &program);
    let time = machine.devices.time;
    let field = 263 * time.line();
    let hw = &mut machine.devices.hw;
    let pins = &mut hw.board.sound;
    pins.reset(time, true, 0);
    let (mut requests, mut last) = (0_u64, 0);
    sound::run_seen(
        &mut hw.sound_cpu,
        pins,
        &mut hw.scsp,
        time,
        field,
        &mut |request| {
            let at = request.request;
            assert_eq!(at, Time::saturn(at.edge));
            assert!(at.edge >= last && at.edge < field);
            last = at.edge;
            requests += 1;
        },
    );
    assert!(requests > field / time.sound_cpu_clock() / 20);
    assert!(count(&machine, LOOPS) > 300);
    assert!(count(&machine, STARTS) > 200);
}
