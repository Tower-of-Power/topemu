// SPDX-License-Identifier: MPL-2.0
//! The sound processor with programs written for these tests, in the sound RAM.

use alloc::vec::Vec;

use top_bus::{CycleKind, Master};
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

/// Run just the audio pair to a sound clock, including sub-sample cuts.
fn sound_to(machine: &mut Machine, clocks: u64) {
    let time = machine.devices.time;
    let hw = &mut machine.devices.hw;
    sound::run(
        &mut hw.sound_cpu,
        &mut hw.board.sound,
        &mut hw.scsp,
        time,
        clocks * time.sound_cpu_clock(),
    );
}

/// Program the manual interrupt with byte writes through the main bus.
pub(super) fn request_level(machine: &mut Machine, level: u16) {
    let devices = &mut machine.devices;
    for (bit, port) in [0x05B0_0425, 0x05B0_0427, 0x05B0_0429]
        .into_iter()
        .enumerate()
    {
        let value = if level & (1 << bit) != 0 { 0x20 } else { 0 };
        devices.transact(Access::write(port, Width::Byte), value);
    }
    devices.transact(Access::write(0x05B0_0421, Width::Byte), 0x20);
    devices.transact(Access::write(0x05B0_041F, Width::Byte), 0x20);
}

#[test]
fn each_programmed_level_wakes_stop_only_at_its_own_autovector() {
    let image = rom(false, |_| {});
    for level in 0..=7 {
        let mut machine = held(&image, &[0x4E72, 0x2000, STAY]);
        put(&mut machine, 4 * (24 + u32::from(level)), &[0, 0x0600]);
        let mut handler = set(0x0422, 0x20).to_vec();
        handler.extend([0x52B8, 0x1008, 0x4E73]);
        put(&mut machine, 0x600, &handler);
        command(&mut machine, Command::Sndon);
        samples(&mut machine, 3);
        request_level(&mut machine, level);
        assert_eq!(machine.devices.hw.scsp.sound_interrupt(), level);
        samples(&mut machine, 5);
        assert_eq!(
            count(&machine, INTERRUPTS),
            u32::from(level != 0),
            "level {level}"
        );
        let pending = machine.devices.hw.scsp.read(0x420).unwrap();
        assert_eq!(pending & 0x20 != 0, level == 0);
    }
}

#[test]
fn sndon_consumes_a_held_seven_but_the_next_edge_interrupts_at_mask_seven() {
    let mut machine = held(&rom(false, |_| {}), &LOOP);
    put(&mut machine, 4 * 31, &[0, 0x0600]);
    put(&mut machine, 0x600, &[0x52B8, 0x1008, 0x4E73]);
    request_level(&mut machine, 7);
    samples(&mut machine, 1);
    assert_eq!(machine.devices.hw.board.sound.received().edge_id, 1);
    command(&mut machine, Command::Sndon);
    samples(&mut machine, 3);
    assert!(count(&machine, LOOPS) > 0);
    assert_eq!(count(&machine, INTERRUPTS), 0);
    // Neither the reset entry nor the loop lowers the interrupt mask.
    machine
        .devices
        .transact(Access::write(0x05B0_0423, Width::Byte), 0x20);
    samples(&mut machine, 1);
    request_level(&mut machine, 7);
    samples(&mut machine, 3);
    assert_eq!(machine.devices.hw.board.sound.received().edge_id, 2);
    assert_eq!(count(&machine, INTERRUPTS), 1);
}

#[test]
fn a_masked_request_can_be_promoted_and_the_next_level_survives_acknowledge() {
    // STOP at mask 3. Software is level 3 and DMA is level 4. Acknowledge
    // must pick 4, not the bitwise union 7, and leave both sources set.
    let mut machine = held(&rom(false, |_| {}), &[0x4E72, 0x2300, STAY]);
    put(&mut machine, 4 * 28, &[0, 0x0600]);
    put(&mut machine, 4 * 29, &[0, 0x0700]);
    // Copy SCIPD to RAM before explicitly clearing DMA.
    let mut first = [0x31F9, 0x0010, 0x0420, 0x1010].to_vec();
    first.extend(set(0x422, 0x10));
    first.push(0x4E73);
    put(&mut machine, 0x600, &first);
    let mut second = set(0x422, 0x20).to_vec();
    second.extend([0x52B8, 0x1008, 0x4E73]);
    put(&mut machine, 0x700, &second);
    command(&mut machine, Command::Sndon);
    samples(&mut machine, 3);
    request_level(&mut machine, 3);
    samples(&mut machine, 3);
    let write = |address| Access::write(address, Width::Word);
    machine.devices.transact(write(0x05B0_0428), 0x10);
    machine.devices.transact(write(0x05B0_041E), 0x30);
    machine.devices.transact(write(0x05B0_0416), 0x1000);
    samples(&mut machine, 5);
    assert_eq!(count(&machine, 0x1010) >> 16 & 0x30, 0x30);
    assert_eq!(machine.devices.hw.scsp.sound_interrupt(), 3);
    assert_eq!(count(&machine, INTERRUPTS), 0);
    // Change the pending software source from 3 to 5.
    machine.devices.transact(write(0x05B0_0426), 0);
    machine.devices.transact(write(0x05B0_0428), 0x30);
    samples(&mut machine, 5);
    assert_eq!(count(&machine, INTERRUPTS), 1);
    assert_eq!(machine.devices.hw.scsp.sound_interrupt(), 0);
}

#[test]
fn a_one_clock_pulse_cannot_wake_stop_but_two_matching_samples_can() {
    for width in [1, 2] {
        let mut machine = held(&rom(false, |_| {}), &[0x4E72, 0x2000, STAY]);
        put(&mut machine, 4 * 30, &[0, 0x0600]);
        put(&mut machine, 0x600, &[0x52B8, 0x1008, 0x4E73]);
        let time = machine.devices.time;
        machine.devices.hw.board.sound.reset(time, true, 0);
        sound_to(&mut machine, 512);
        assert_eq!(count(&machine, STARTS), 1);
        let chip = &mut machine.devices.hw.scsp;
        chip.write(0x426, 0x20);
        chip.write(0x428, 0x20);
        chip.write(0x41E, 0x20);
        chip.write(0x420, 0x20);
        sound_to(&mut machine, 512 + width);
        machine.devices.hw.scsp.write(0x422, 0x20);
        sound_to(&mut machine, 1024);
        assert_eq!(count(&machine, INTERRUPTS), u32::from(width == 2));
    }
}

#[test]
fn a_level_seven_gap_inside_a_bus_cycle_rearms_only_after_two_clocks() {
    for gap in [1, 2] {
        let mut machine = held(&rom(false, |_| {}), &LOOP);
        put(&mut machine, 4 * 31, &[0, 0x0600]);
        put(&mut machine, 0x600, &[0x52B8, 0x1008, 0x4E73]);
        let time = machine.devices.time;
        let period = time.sound_cpu_clock();
        machine.devices.hw.board.sound.reset(time, true, 0);
        sound_to(&mut machine, 512);
        let hw = &mut machine.devices.hw;
        for offset in [0x424, 0x426, 0x428, 0x41E, 0x420] {
            hw.scsp.write(offset, 0x20);
        }
        sound_to(&mut machine, 1024);
        assert_eq!(count(&machine, INTERRUPTS), 1);
        // Find an access with enough clocks remaining for both changes.
        // The CPU cannot poll in between, but the receiver keeps running.
        let start = (1024..1100)
            .find(|&clock| {
                sound_to(&mut machine, clock);
                machine.devices.hw.sound_cpu.now() >= (clock + 4) * period
            })
            .unwrap();
        let hw = &mut machine.devices.hw;
        hw.scsp.write(0x422, 0x20);
        hw.board.sound.drive(time, &hw.scsp, start * period);
        hw.scsp.write(0x420, 0x20);
        hw.board.sound.drive(time, &hw.scsp, (start + gap) * period);
        sound_to(&mut machine, 1536);
        assert_eq!(count(&machine, INTERRUPTS), 1 + u32::from(gap == 2));
    }
}

#[test]
fn sndoff_during_a_reset_instruction_keeps_the_processor_held() {
    let mut machine = held(&rom(false, |_| {}), &[0x4E70, STAY]);
    let time = machine.devices.time;
    let hw = &mut machine.devices.hw;
    hw.board.sound.reset(time, true, 0);
    let mut asserted = false;
    for clock in 1..=256 {
        let tick = time.sound_cpu_clock() * clock;
        sound::run_seen(
            &mut hw.sound_cpu,
            &mut hw.board.sound,
            &mut hw.scsp,
            time,
            tick,
            &mut |req| asserted |= req.kind == CycleKind::Pin && req.data != 0,
        );
        if asserted {
            hw.board.sound.reset(time, false, tick);
            break;
        }
    }
    assert!(asserted);
    sound_to(&mut machine, 1024);
    assert!(machine.devices.hw.board.sound.is_held());
    assert!(machine.devices.hw.sound_cpu.held_in_reset());
    assert_eq!(count(&machine, STARTS), 1);
    put(&mut machine, ENTRY + 4, &[STAY]);
    machine
        .devices
        .hw
        .board
        .sound
        .reset(time, true, time.sound_cpu_clock() * 1024);
    sound_to(&mut machine, 1536);
    assert_eq!(count(&machine, STARTS), 2);
}

#[test]
fn the_ram_limit_splits_a_long_and_the_last_scsp_page_keeps_its_byte_lanes() {
    let program = [
        // move.l #$abcd5678, $7fffe; move.l $7fffe, $1010.w
        0x23FC, 0xABCD, 0x5678, 0x0007, 0xFFFE, 0x21F9, 0x0007, 0xFFFE, 0x1010,
        // move.w #$052a, $1ff41e; move.b #$39, $10041f
        0x33FC, 0x052A, 0x001F, 0xF41E, 0x13FC, 0x0039, 0x0010, 0x041F,
        // move.w $1ff41e, $1014.w; move.w $1ffffe, $1016.w
        0x31F9, 0x001F, 0xF41E, 0x1014, 0x31F9, 0x001F, 0xFFFE, 0x1016, STAY,
    ];
    let mut machine = held(&rom(false, |_| {}), &program);
    put(&mut machine, 0x1016, &[0xFFFF]);
    command(&mut machine, Command::Sndon);
    samples(&mut machine, 5);
    assert_eq!(count(&machine, 0x1010), 0xABCD_0000);
    assert_eq!(count(&machine, 0x1014), 0x0539_0000);
    assert_eq!(count(&machine, 0), 0x8000);
    let read = Access::read(0x05AF_FFFE, Width::Word);
    assert_eq!(machine.devices.transact(read, 0), 0xABCD);
    command(&mut machine, Command::Sndoff);
    // Replace the PC through the main bus while reset is held.
    let write = Access::write(0x05A0_0004, Width::Long);
    machine.devices.transact(write, 0x600);
    put(&mut machine, 0x600, &LOOP);
    command(&mut machine, Command::Sndon);
    samples(&mut machine, 5);
    assert!(count(&machine, LOOPS) > 0);
    assert_eq!(count(&machine, STARTS), 1);
    assert_eq!(machine.devices.hw.scsp.read(0x41E), Some(0x539));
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
fn a_restored_cd_pair_lasts_until_the_next_sample_and_the_effect_can_outlive_it() {
    let image = rom(false, |_| {});
    let mut machine = machine(&image);
    // Supply the first period from a chip with a synthetic CD input.
    // Step 127 negates EX1. Step zero of the next pass writes EFREG 0.
    let mut chip = top_scsp::Scsp::new(top_scsp::Config);
    chip.write(0x700, 0x8000);
    chip.write(0x804, 0x1000);
    chip.write(0xBFA, 0xAC40);
    chip.write(0xBFC, 2);
    chip.run_sample_with_input([0x1234, -7]);
    until(&mut machine, |m| m.devices.hw.scsp.state().time == 1);
    machine.devices.hw.scsp.load_scalars(chip.state());

    let mut copy = restored(&machine, &image);
    for console in [&mut machine, &mut copy] {
        let period = console.timebase().sound_sample();
        console
            .run_until(Time::saturn(period + period / 2))
            .unwrap();
        let inputs = Access::read(0x05B0_0EE0, Width::Long);
        let effect = Access::read(0x05B0_0EC0, Width::Word);
        assert_eq!(console.devices.hw.read(inputs), 0x1234_FFF9);
        assert_eq!(console.devices.hw.read(effect), 0);
        until(console, |m| m.devices.hw.scsp.state().time == 2);
        assert_eq!(console.devices.hw.read(inputs), 0);
        assert_eq!(console.devices.hw.read(effect), 7);
        until(console, |m| m.devices.hw.scsp.state().time == 3);
        assert_eq!(console.devices.hw.read(effect), 0);
    }
    same(&machine, &copy);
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
fn midi_empty_wakes_the_sound_cpu_and_reaches_the_scu_until_refilled() {
    // Select level 4 for the shared group and enable only MIDI output.
    let mut program = set(0x0428, 0x80).to_vec();
    program.extend(set(0x041E, 0x200));
    program.extend(set(0x042A, 0x200));
    // Write first the unused lane, then two bytes through the low lane.
    // With two bytes queued the interrupt cannot arrive before STOP.
    program.extend([
        0x13FC, 0xFF, 0x0010, 0x0406, // move.b #$ff, $100406
        0x31F9, 0x0010, 0x0404, 0x1010, // move.w $100404, $1010.w
        0x13FC, 0x55, 0x0010, 0x0407, // move.b #$55, $100407
        0x13FC, 0xAA, 0x0010, 0x0407, // move.b #$aa, $100407
        0x4E72, 0x2000, STAY,
    ]);
    let mut machine = held(&rom(false, |_| {}), &program);
    put(&mut machine, 4 * 28, &[0, 0x0600]);
    let mut handler = set(0x0422, 0x200).to_vec();
    handler.extend([0x52B8, 0x1008, 0x4E73]);
    put(&mut machine, 0x600, &handler);
    command(&mut machine, Command::Sndon);
    samples(&mut machine, 5);
    assert_eq!(count(&machine, 0x1010) >> 16, 0x0900);
    assert_eq!(count(&machine, INTERRUPTS), 0);
    assert!(!machine.devices.hw.board.sound_line);
    samples(&mut machine, 20);
    assert_eq!(count(&machine, INTERRUPTS), 1);
    let devices = &mut machine.devices;
    assert_eq!(devices.hw.scsp.sound_interrupt(), 0);
    assert!(devices.hw.board.sound_line);
    let source = top_scu::Source::SoundRequest.bit();
    assert_ne!(devices.scu.state().status & source, 0);
    let flags = Access::read(0x05B0_0404, Width::Byte);
    assert_eq!(devices.transact(flags, 0), 9);
    devices.transact(Access::write(0x05B0_0406, Width::Byte), 0);
    assert!(devices.hw.board.sound_line);
    devices.transact(Access::write(0x05B0_0407, Width::Byte), 0);
    assert!(!devices.hw.board.sound_line);
    assert_eq!(devices.transact(flags, 0), 1);
    devices.reset_chips();
    assert_eq!(devices.transact(flags, 0), 9);
    assert_eq!(devices.hw.scsp.read(0x42C), Some(0));
    assert_eq!(devices.hw.scsp.read(0x420), Some(0));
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
fn a_cpu_behind_ipl_requires_an_unseen_reset_outside_its_own_pulse() {
    let image = rom(false, |_| {});
    let mut board = machine(&image);
    let time = board.devices.time;
    let at = crate::processor::LocalTime::from_clocks(1024);
    assert!(board.devices.reach(at, false));
    request_level(&mut board, 7);
    let tick = board.devices.hw.board.clock.origin().time_of(at).edge;

    for pulse in [false, true] {
        // Capture the CPU after reset 1, either running a branch or
        // between the two pin writes of a RESET instruction.
        let program = if pulse { [0x4E70, STAY] } else { [STAY; 2] };
        let mut earlier = held(&image, &program);
        earlier.devices.hw.board.sound.reset(time, true, 0);
        let mut state = board.scalars();
        for clock in 1..=256 {
            sound_to(&mut earlier, clock);
            let cpu = &earlier.devices.hw.sound_cpu;
            cpu.save_scalars(&mut state.sound_cpu);
            if pulse && state.sound_cpu.reset_output() {
                break;
            }
        }
        let now = earlier.devices.hw.sound_cpu.now();
        assert!(now < tick);
        assert_eq!(state.sound_cpu.reset_output(), pulse);
        assert_eq!(state.sound_cpu.reset_seen(), 1);
        // Moving the timestamp of an already seen reset does not move
        // the CPU. A new capture can bridge the gap only if unmasked.
        state.board.sound.reset(time, true, tick);
        assert!(state.board.sound.fits(time, now, tick));
        assert!(Machine::validate(&state, &board.params).is_err());
        state.board.sound.reset(time, true, tick);
        assert_eq!(Machine::validate(&state, &board.params).is_ok(), !pulse);
    }
}

#[test]
fn a_change_on_reset_after_an_unanswered_access_cannot_rewind_ipl() {
    // tst.w $200000 waits until the next reset.
    let mut machine = held(&rom(false, |_| {}), &[0x4A79, 0x0020, 0]);
    let time = machine.devices.time;
    let period = time.sound_cpu_clock();
    machine.devices.hw.board.sound.reset(time, true, 0);
    sound_to(&mut machine, 512);
    let hw = &mut machine.devices.hw;
    let stalled = hw.sound_cpu.now();
    assert!(stalled < 512 * period);
    for offset in [0x424, 0x426, 0x428, 0x41E, 0x420] {
        hw.scsp.write(offset, 0x20);
    }
    hw.board.sound.drive(time, &hw.scsp, 600 * period);
    sound_to(&mut machine, 768);
    let hw = &mut machine.devices.hw;
    assert_eq!(hw.sound_cpu.now(), stalled);
    let high = hw.board.sound.received();
    assert_eq!((high.level, high.since), (7, 602 * period));

    // Change the SCSP between audio runs. The reset edge is excluded
    // from the first run, and the next two samples must qualify zero.
    hw.board.sound.reset(time, true, 1024 * period);
    hw.scsp.write(0x422, 0x20);
    for clock in [1024, 1025] {
        sound_to(&mut machine, clock);
        let hw = &machine.devices.hw;
        assert_eq!(hw.board.sound.received(), high);
        assert!(
            hw.board
                .sound
                .fits(time, hw.sound_cpu.now(), clock * period)
        );
    }
    sound_to(&mut machine, 1026);
    let hw = &machine.devices.hw;
    let low = hw.board.sound.received();
    assert_eq!((low.level, low.since, low.edge_id), (0, 1026 * period, 1));
    assert!(hw.board.sound.fits(time, hw.sound_cpu.now(), 1026 * period));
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
    // Board sound_line must agree with SCSP main_interrupt().
    assert!(refused(
        &|scalars| scalars.board.sound_line = !scalars.board.sound_line
    ));
}

#[test]
fn smpc_sysres_and_clock_change_reset_scsp_while_sndon_sndoff_preserve_it() {
    let image = rom(false, |_| {});
    for reset_command in [Command::Sysres, Command::Ckchg352] {
        // Count start then STOP with mask 7 so level 5 stays pending while idle.
        let mut machine = held(&image, &[0x4E72, 0x2700, STAY]);
        put(&mut machine, 0x2000, &[0x1357, 0x2468]);
        command(&mut machine, Command::Sndon);
        samples(&mut machine, 4);
        assert_eq!(count(&machine, STARTS), 1);

        // Activate SCSP registers, MIDI, timers, DSP and both interrupt sides.
        let write = |address| Access::write(address, Width::Word);
        machine.devices.transact(write(0x05B0_0400), 0x020F);
        machine
            .devices
            .transact(Access::write(0x05B0_0407, Width::Byte), 0x55);
        machine.devices.transact(write(0x05B0_0418), 0x0080);
        machine.devices.transact(write(0x05B0_0700), 0x4000);
        machine.devices.transact(write(0x05B0_042A), 0x0020);
        machine.devices.transact(write(0x05B0_042C), 0x0020);
        request_level(&mut machine, 5);
        assert!(machine.devices.hw.board.sound_line);
        assert_eq!(machine.devices.hw.scsp.sound_interrupt(), 5);

        // SNDOFF + SNDON only hold/restart the 68EC000; SCSP and sound RAM stay intact.
        command(&mut machine, Command::Sndoff);
        assert!(machine.devices.hw.board.sound.is_held());
        assert_eq!(machine.devices.hw.scsp.read(0x41E), Some(0x0020));
        assert_eq!(machine.devices.hw.scsp.read(0x700), Some(0x4000));
        assert!(machine.devices.hw.board.sound_line);
        assert_eq!(count(&machine, 0x2000), 0x1357_2468);
        command(&mut machine, Command::Sndon);
        samples(&mut machine, 4);
        assert_eq!(count(&machine, STARTS), 2);
        assert_eq!(machine.devices.hw.scsp.read(0x700), Some(0x4000));

        // SYSRES / CKCHG352 resets SCSP state, drops sound_line and holds the
        // 68EC000 in reset, while preserving sound RAM.
        command(&mut machine, reset_command);
        assert_eq!(
            machine.devices.hw.scsp.state(),
            &top_scsp::ScspState::power_on()
        );
        assert!(!machine.devices.hw.board.sound_line);
        assert!(machine.devices.hw.board.sound.is_held());
        assert_eq!(machine.devices.hw.scsp.sound_interrupt(), 0);
        assert_eq!(machine.devices.hw.scsp.read(0x404), Some(0x0900));
        assert_eq!(count(&machine, 0x2000), 0x1357_2468);
        assert!(Machine::validate(&machine.scalars(), &machine.params).is_ok());
    }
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
