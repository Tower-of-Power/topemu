// SPDX-License-Identifier: MPL-2.0
//! Bus-level tests of the assembly. No firmware and no media: the socket
//! holds a synthetic image and the cartridge slot a counting pattern.

extern crate alloc;

use alloc::{sync::Arc, vec::Vec};

use top_coleco::{
    cart::{Cartridge, Standard},
    controller::{Encoder, HandController, KEY_CODES, Pin9Edge, SuperAction},
    memory::FIRMWARE_LEN,
    profile::FirmwareRole,
    sgm, timing,
};

use super::board::{INT_PULSE_TICKS, ONE_SHOT_TICKS};
use super::*;

/// Every byte is the low byte of its offset, inverted in the firmware so
/// that the two images never agree at one offset.
fn firmware() -> Arc<[u8]> {
    (0..FIRMWARE_LEN)
        .map(|offset| !offset.to_le_bytes()[0])
        .collect::<Vec<_>>()
        .into()
}

fn cartridge() -> Cartridge {
    let rom = (0..0x4000usize)
        .map(|offset| offset.to_le_bytes()[0])
        .collect::<Vec<_>>();
    Cartridge::Standard(Standard::new(rom.into()).unwrap())
}

fn machine(expansion: Expansion) -> Board {
    let config = Config {
        expansion,
        ..Config::default()
    };
    Board::new(config, Some(firmware()), cartridge()).unwrap()
}

fn read_port(machine: &mut Board, tick: u64, port: u8) -> u8 {
    machine.read_port(tick, port, &mut ()).unwrap()
}

fn write_port(machine: &mut Board, tick: u64, port: u8, value: u8) {
    machine.write_port(tick, port, value, &mut ()).unwrap();
}

#[test]
fn firmware_is_required() {
    let error = Board::new(Config::default(), None, Cartridge::Empty).err();
    assert_eq!(
        error,
        Some(LaunchError::MissingFirmware {
            role: FirmwareRole::Console
        })
    );
}

#[test]
fn memory_cycles_reach_each_region() {
    let mut machine = machine(Expansion::None);
    assert_eq!(machine.read_memory(0x0012), 0xed);
    assert_eq!(machine.read_memory(0x8012), 0x12);
    // The console RAM answers at every 1 KiB of its 8 KiB select.
    machine.write_memory(0x6005, 0x5a);
    for mirror in 0..8u16 {
        assert_eq!(machine.read_memory(0x6005 + mirror * 0x400), 0x5a);
    }
    // Neither ROM accepts a write.
    machine.write_memory(0x0012, 0);
    machine.write_memory(0x8012, 0);
    assert_eq!(machine.read_memory(0x0012), 0xed);
    assert_eq!(machine.read_memory(0x8012), 0x12);
}

#[test]
fn undriven_reads_return_ones() {
    let mut machine = machine(Expansion::None);
    // An expansion select, the cartridge past its ROM, whatever went before.
    machine.write_memory(0x4000, 0x99);
    for address in [0x2000, 0x4000, 0x5fff, 0xc000, 0xffff] {
        assert_eq!(machine.read_memory(address), 0xff);
    }
    for port in [0x00, 0x52, 0x7f, 0x80, 0x9f, 0xc0, 0xdf] {
        assert_eq!(read_port(&mut machine, 0, port), 0xff);
    }
}

#[test]
fn every_strobe_address_moves_the_controller_latch() {
    let mut machine = machine(Expansion::None);
    let mut hand = HandController::default();
    hand.set_direction(Direction::Up, true);
    hand.set_key(Key::Digit5, true);
    *machine.controllers_mut() =
        ControllerBay::Separate([PortDevice::Hand(hand), PortDevice::Empty]);
    assert_eq!(machine.controller_mode(), ControllerMode::Keypad);
    let keypad = 0x70 | KEY_CODES[Key::Digit5 as usize];
    for offset in 0..0x20u8 {
        // The value written does not matter, only the strobe.
        write_port(&mut machine, 0, 0x80 + offset, offset);
        assert_eq!(read_port(&mut machine, 0, 0xfc), keypad);
        assert_eq!(read_port(&mut machine, 0, 0xff), 0x7f);
        write_port(&mut machine, 0, 0xc0 + offset, offset);
        assert_eq!(read_port(&mut machine, 0, 0xfc), 0x7e);
    }
}

#[test]
fn frame_interrupt_holds_nmi_until_the_status_read() {
    let mut machine = machine(Expansion::None);
    // Register 1: display on, frame interrupt enabled.
    write_port(&mut machine, 1_000, 0xbf, 0xe0);
    write_port(&mut machine, 2_000, 0xbf, 0x81);
    assert!(!machine.nmi_asserted());
    let tick = VideoStandard::Ntsc.field_ticks();
    machine.advance_video(tick, &mut ()).unwrap();
    assert!(machine.nmi_asserted());
    assert_ne!(read_port(&mut machine, tick, 0xbf) & 0x80, 0);
    assert!(!machine.nmi_asserted());
}

#[test]
fn an_encoder_edge_pulls_int_and_its_own_status_bit() {
    let mut machine = machine(Expansion::None);
    let mut encoder = Encoder::default();
    let falling = (0..4)
        .map(|_| encoder.step(true))
        .find(|edge| *edge == Pin9Edge::Falling)
        .unwrap();
    machine.encoder_edge(ControllerPort::One, Pin9Edge::Rising, 50);
    assert!(!machine.int_asserted(50));
    machine.encoder_edge(ControllerPort::Two, falling, 100);
    assert!(machine.int_asserted(100));
    assert_eq!(read_port(&mut machine, 100, 0xfc) & 0x80, 0);
    assert_eq!(read_port(&mut machine, 100, 0xff) & 0x80, 0x80);
    // The interrupt pulse is the short one; the status bit outlives it.
    let released = 100 + INT_PULSE_TICKS;
    assert!(machine.int_asserted(released - 1));
    assert!(!machine.int_asserted(released));
    assert_eq!(read_port(&mut machine, released, 0xff) & 0x80, 0x80);
    let end = 100 + ONE_SHOT_TICKS;
    assert_eq!(read_port(&mut machine, end - 1, 0xff) & 0x80, 0x80);
    assert_eq!(read_port(&mut machine, end, 0xff) & 0x80, 0);
}

/// What an interrupt handler sees: D7 set, D4 low and the rotation on D5.
#[test]
fn turning_a_speed_roller_interrupts_once_per_pulse() {
    for (forward, direction) in [(true, 0x00), (false, 0x20)] {
        let mut machine = machine(Expansion::None);
        *machine.controllers_mut() = ControllerBay::Separate([
            PortDevice::Empty,
            PortDevice::SuperAction(SuperAction::RELEASED),
        ]);
        write_port(&mut machine, 0, 0xc0, 0);
        let mut interrupts = 0;
        for step in 1..=40u64 {
            let tick = step * 100_000;
            machine.turn(ControllerPort::One, forward, tick);
            assert!(!machine.int_asserted(tick));
            machine.turn(ControllerPort::Two, forward, tick);
            if machine.int_asserted(tick) {
                interrupts += 1;
                let byte = read_port(&mut machine, tick, 0xff);
                assert_eq!(byte & 0xb0, 0x80 | direction);
            }
        }
        assert_eq!(interrupts, 10);
    }
}

/// Even ports are data and odd ports are control in the whole video range.
#[test]
fn video_ports_repeat_every_two_addresses() {
    let mut machine = machine(Expansion::None);
    let mut tick = 0;
    for offset in (0..0x20u8).step_by(2) {
        let (data, control) = (0xa0 + offset, 0xa1 + offset);
        let mut write = |port, value| {
            tick += 5_000;
            write_port(&mut machine, tick, port, value);
        };
        // Set a write address, store a byte, then set it again for reading.
        write(control, offset);
        write(control, 0x40);
        write(data, 0xc0 | offset);
        write(control, offset);
        write(control, 0x00);
        tick += 5_000;
        assert_eq!(read_port(&mut machine, tick, data), 0xc0 | offset);
    }
}

#[test]
fn every_sound_port_reaches_the_sound_chip() {
    let mut machine = machine(Expansion::None);
    let mut tick = 0;
    for port in 0xe0..=0xffu8 {
        // Channel 1 attenuation, a new value for each port.
        let attenuation = port & 0x0f;
        write_port(&mut machine, tick, port, 0x90 | attenuation);
        // The chip takes the byte within its next 32 clocks.
        tick += 32 * u64::from(timing::PSG_INPUT_TICKS);
        machine.advance_sound(tick, &mut ());
        assert_eq!(machine.sound().tone_registers().1[0], attenuation);
    }
}

#[test]
fn pulses_of_both_connectors_overlap_on_one_line() {
    let mut machine = machine(Expansion::None);
    machine.encoder_edge(ControllerPort::One, Pin9Edge::Falling, 0);
    machine.encoder_edge(ControllerPort::Two, Pin9Edge::Falling, 1_000);
    assert!(machine.int_asserted(INT_PULSE_TICKS));
    assert!(!machine.int_asserted(1_000 + INT_PULSE_TICKS));
    // A second edge on a running one-shot starts its time again.
    machine.encoder_edge(ControllerPort::One, Pin9Edge::Falling, 2_000);
    assert!(machine.int_asserted(1_999 + INT_PULSE_TICKS));
    assert_eq!(
        read_port(&mut machine, 1_999 + ONE_SHOT_TICKS, 0xfc) & 0x80,
        0x80
    );
}

#[test]
fn module_ports_need_the_module() {
    let mut bare = machine(Expansion::None);
    write_port(&mut bare, 0, sgm::RAM_ENABLE_PORT, 1);
    bare.write_memory(0x2000, 0x77);
    assert_eq!(bare.read_memory(0x2000), 0xff);
    assert_eq!(bare.module_sound(), None);

    let mut fitted = machine(Expansion::SuperGameModule);
    write_port(&mut fitted, 0, sgm::RAM_ENABLE_PORT, 1);
    fitted.write_memory(0x2000, 0x77);
    fitted.write_memory(0x6005, 0x5a);
    assert_eq!(fitted.read_memory(0x2000), 0x77);
    // The module RAM has no 1 KiB mirrors.
    assert_ne!(fitted.read_memory(0x6005), fitted.read_memory(0x6405));
    // The firmware socket goes away and comes back.
    write_port(
        &mut fitted,
        0,
        sgm::FIRMWARE_SELECT_PORT,
        sgm::FIRMWARE_HIDDEN,
    );
    fitted.write_memory(0x0012, 0x33);
    assert_eq!(fitted.read_memory(0x0012), 0x33);
    write_port(
        &mut fitted,
        0,
        sgm::FIRMWARE_SELECT_PORT,
        sgm::FIRMWARE_VISIBLE,
    );
    assert_eq!(fitted.read_memory(0x0012), 0xed);
}

/// Cutting the time between two writes anywhere gives the same sound chip
/// clocks: the remainder of the division is carried, never dropped.
#[test]
fn module_sound_clock_does_not_depend_on_the_cuts() {
    let mut whole = machine(Expansion::SuperGameModule);
    let mut cut = machine(Expansion::SuperGameModule);
    for machine in [&mut whole, &mut cut] {
        // Channel A: shortest useful tone, tone enabled, full volume.
        for (register, value) in [(0u8, 3u8), (1, 0), (7, 0x3e), (8, 0x0f)] {
            write_port(machine, 0, sgm::AY_SELECT_PORT, register);
            write_port(machine, 0, sgm::AY_WRITE_PORT, value);
        }
        write_port(machine, 0, sgm::AY_SELECT_PORT, 8);
        assert_eq!(read_port(machine, 0, sgm::AY_READ_PORT), 0x0f);
    }
    let mut levels = Vec::new();
    let mut reached = 0;
    for step in 1..=400u64 {
        let target = step * 1_237;
        whole.advance_sound(target, &mut ());
        // 1,237 is no multiple of the 90-tick clock, nor is 77.
        while reached < target {
            reached = (reached + 77).min(target);
            cut.advance_sound(reached, &mut ());
        }
        assert_eq!(whole.module_sound(), cut.module_sound());
        levels.extend(whole.module_sound().map(|output| output.a));
    }
    assert!(levels.contains(&0));
    assert!(levels.iter().any(|level| *level != 0));
    assert_eq!(400 * 1_237 / u64::from(timing::AY_INPUT_TICKS), 5_497);
}
