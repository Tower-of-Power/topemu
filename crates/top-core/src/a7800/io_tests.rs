// SPDX-License-Identifier: MPL-2.0
//! Board tests of `io.rs`: button modes, 2600 devices and the light gun.

use alloc::{vec, vec::Vec};

use top_6502::Direction;
use top_bus::av::{FrameSink, PcmBatch, PixelCode, Span};
use top_cart::a7800::Controller;
use top_time::{A7800Timebase as Clock, Time};

use super::{
    A7800, A7800Ext, A7800StateExt, BusMaster, Config, Input, System,
    decode::Decode,
    tests::{configured, tamper},
};
use crate::SubmitError;

const SWCHA: u16 = 0x0280;
const SWCHB: u16 = 0x0282;
const SWBCNT: u16 = 0x0283;
const VBLANK: u16 = 0x0001;
const INPT4: u16 = 0x000c;
const INPT5: u16 = 0x000d;

/// `JMP $F000`.
const IDLE: &[u8] = &[0x4c, 0, 0xf0];
/// Enable MARIA, open the two-write HALT gate and spin.
const MARIA_ON: &[u8] = &[0xa9, 2, 0x85, 8, 0x85, 8, 0x4c, 6, 0xf0];

fn machine(controllers: [Controller; 2], program: &[u8]) -> System<A7800> {
    let mut config = Config::default();
    config.cartridge.controllers = controllers;
    configured(config, program)
}

fn run(system: &mut System<A7800>, edge: u64) {
    system.a7800_run_until(Time::a7800(edge)).unwrap();
}

fn submit(system: &mut System<A7800>, at: u64, input: Input) {
    system.a7800_submit_input(Time::a7800(at), input).unwrap();
}

fn poke(system: &mut System<A7800>, address: u16, data: u8) {
    let at = system.cut().edge;
    tamper(system, |m| {
        let cycle = Decode::new(m.bus.control, address, BusMaster::Sally, false);
        m.transfer(cycle, address, Direction::Write(data), at);
    });
}

fn peek(system: &System<A7800>, address: u16) -> u8 {
    system.a7800_peek(BusMaster::Sally, address)
}

fn high(system: &System<A7800>, address: u16) -> bool {
    peek(system, address) & 0x80 != 0
}

/// INPT0 to INPT3.
fn analog(system: &System<A7800>) -> [bool; 4] {
    [8, 9, 10, 11].map(|address| high(system, address))
}

fn positional(system: &System<A7800>) -> Vec<u8> {
    let mut out = vec![0; system.a7800_positional_len()];
    system
        .a7800_encode(&mut out, &mut system.state_scratch())
        .unwrap();
    out
}

#[test]
fn proline_modes_follow_the_port_b_pin_levels() {
    let mut system = machine([Controller::ProLine; 2], IDLE);
    // Left button on the left jack, right button on the right one.
    submit(
        &mut system,
        0,
        Input::Pad {
            port: 0,
            buttons: 1,
        },
    );
    submit(
        &mut system,
        0,
        Input::Pad {
            port: 1,
            buttons: 0x100,
        },
    );
    run(&mut system, 1000);
    assert_eq!(analog(&system), [false, true, true, false]);
    assert!(!high(&system, INPT4) && !high(&system, INPT5));

    poke(&mut system, SWCHB, 0);
    poke(&mut system, SWBCNT, 0x04);
    assert!(high(&system, INPT4) && !high(&system, INPT5));
    poke(&mut system, SWBCNT, 0x14);
    assert!(high(&system, INPT4) && high(&system, INPT5));
    assert_eq!(analog(&system), [false, true, true, false]);
    poke(&mut system, SWCHB, 0x04);
    assert!(!high(&system, INPT4) && high(&system, INPT5));

    poke(&mut system, VBLANK, 0x80);
    run(&mut system, 1100);
    assert_eq!(analog(&system), [false; 4]);
    poke(&mut system, VBLANK, 0);
    run(&mut system, 1200);
    assert_eq!(analog(&system), [false, true, true, false]);
}

#[test]
fn joystick_fire_grounds_pin_6_in_both_button_modes() {
    let mut system = machine([Controller::Joystick, Controller::None], IDLE);
    submit(
        &mut system,
        0,
        Input::Pad {
            port: 0,
            buttons: (1 << 4) | 1,
        },
    );
    run(&mut system, 1000);
    for swbcnt in [0, 0x14] {
        poke(&mut system, SWCHB, 0);
        poke(&mut system, SWBCNT, swbcnt);
        assert_eq!(peek(&system, SWCHA), 0xef);
        assert_eq!(analog(&system), [false; 4]);
        assert!(!high(&system, INPT4) && high(&system, INPT5));
    }
}

#[test]
fn paddles_charge_through_their_pots_after_a_dump() {
    // Dump with VBLANK D7, release, spin.
    let mut system = machine(
        [Controller::Paddles, Controller::None],
        &[0xa9, 0x80, 0x85, 1, 0xa9, 0, 0x85, 1, 0x4c, 8, 0xf0],
    );
    submit(
        &mut system,
        0,
        Input::Paddles {
            port: 0,
            resistance: [0, u16::MAX],
            fire: [true, false],
        },
    );
    run(&mut system, 4 * Clock::TIA_LINE);
    assert_eq!(analog(&system), [true, false, false, false]);
    assert_eq!(peek(&system, SWCHA), 0x7f);
    assert!(high(&system, INPT4));
    run(&mut system, 400 * Clock::TIA_LINE);
    assert_eq!(analog(&system), [true, true, false, false]);
}

#[test]
fn gun_trigger_is_high_while_pulled_and_ports_refuse_other_devices() {
    let mut system = machine([Controller::ProLine, Controller::LightGun], IDLE);
    let gun = |port, trigger| Input::Gun {
        port,
        x: 0,
        y: 0,
        offscreen: true,
        trigger,
    };
    for input in [
        gun(0, true),
        gun(2, true),
        Input::Pad {
            port: 1,
            buttons: 1,
        },
        Input::Paddles {
            port: 0,
            resistance: [0; 2],
            fire: [false; 2],
        },
    ] {
        assert_eq!(
            system.a7800_submit_input(Time::a7800(0), input),
            Err(SubmitError::Invalid)
        );
    }
    run(&mut system, 100);
    assert_eq!(peek(&system, SWCHA), 0xfe);
    submit(&mut system, 100, gun(1, true));
    run(&mut system, 101);
    assert_eq!(peek(&system, SWCHA), 0xff);
    assert_eq!(analog(&system), [false; 4]);
    assert!(high(&system, INPT5));
}

const X: u16 = 80;
const Y: u16 = 100;

fn aim(offscreen: bool, trigger: bool) -> Input {
    Input::Gun {
        port: 0,
        x: X,
        y: Y,
        offscreen,
        trigger,
    }
}

/// A gun on the left jack before a screen of one background colour, drawn by
/// empty display lists.
fn gun_screen(background: u8) -> System<A7800> {
    let mut system = machine([Controller::LightGun, Controller::None], MARIA_ON);
    tamper(&mut system, |m| {
        m.maria.write_register(0x2c, 0x18);
        m.maria.write_register(0x30, 0);
        m.maria.write_register(0x20, background);
        m.maria.write_register(0x3c, 0x40);
        for entry in 0..20 {
            assert!(m.bus.ram.write(3 * entry, &[0x0f, 0x19, 0]));
        }
        assert!(m.bus.ram.write(0x100, &[0, 0]));
    });
    system
}

/// The edge at which the sensor reports the first of the two dots of a pixel.
fn sensed(line: u16, column: u16) -> u64 {
    (u64::from(line) * 454 + 134 + 2 * u64::from(column) + 56) * Clock::MARIA_DOT
}

#[test]
fn sensor_sees_a_bright_pixel_after_its_latency_and_not_a_dark_one() {
    // Seven lines above the aim the disc spans columns 77 to 83.
    let (first, last) = (sensed(Y - 7, X - 3), sensed(Y - 7, X + 3));
    for (background, lit) in [(0x0f, true), (0, false)] {
        let mut system = gun_screen(background);
        submit(&mut system, 0, aim(false, false));
        run(&mut system, first);
        assert!(high(&system, INPT4));
        run(&mut system, first + 1);
        assert_eq!(high(&system, INPT4), !lit);
        run(&mut system, last + Clock::MARIA_DOT + 1);
        assert_eq!(high(&system, INPT4), !lit);
        run(&mut system, last + 2 * Clock::MARIA_DOT + 1);
        assert!(high(&system, INPT4));
    }
}

/// The gun games draw the screen of a shot this way: `CTRL` = `$7F` and a
/// white background.
#[test]
fn sensor_sees_the_background_with_display_dma_off() {
    let mut system = gun_screen(0x0e);
    tamper(&mut system, |m| m.maria.write_register(0x3c, 0x7f));
    submit(&mut system, 0, aim(false, false));
    run(&mut system, sensed(Y, X));
    assert!(!system.a7800_maria().display_dma());
    run(&mut system, sensed(Y, X) + 1);
    assert!(!high(&system, INPT4));
}

#[test]
fn latch_catches_an_unread_pulse_and_offscreen_aim_sees_nothing() {
    for (background, offscreen, lit) in
        [(0x0f, false, true), (0, false, false), (0x0f, true, false)]
    {
        let mut system = gun_screen(background);
        submit(&mut system, 0, aim(offscreen, false));
        // Past the program's MARIA enable. `$0001` also lands in INPTCTRL while
        // it is unlocked, so the value keeps bit 1 set.
        run(&mut system, 3000);
        poke(&mut system, VBLANK, 0x42);
        run(&mut system, sensed(Y + 20, 0));
        assert_eq!(high(&system, INPT4), !lit);
    }
}

struct Pixels;

impl FrameSink for Pixels {
    fn span(&mut self, _: Span, _: &[PixelCode]) {}
    fn pcm(&mut self, _: PcmBatch<'_>) {}
}

#[test]
fn sensor_does_not_depend_on_video_capture() {
    let end = sensed(Y, X) + 1;
    let mut plain = gun_screen(0x0f);
    let mut captured = gun_screen(0x0f);
    for system in [&mut plain, &mut captured] {
        submit(system, 0, aim(false, false));
    }
    run(&mut plain, end);
    captured
        .a7800_run_until_av(Time::a7800(end), &mut Pixels)
        .unwrap();
    assert!(!high(&plain, INPT4) && !high(&captured, INPT4));
    assert_eq!(positional(&plain), positional(&captured));
}

#[test]
fn gun_movie_replays_across_a_mid_field_restore() {
    let movie = [
        (0, aim(false, false)),
        (sensed(Y - 9, 0), aim(false, true)),
        (sensed(Y - 2, X), aim(true, false)),
        (sensed(Y + 2, 0), aim(false, false)),
    ];
    let start = || {
        let mut system = gun_screen(0x0f);
        for (at, input) in movie {
            submit(&mut system, at, input);
        }
        system
    };
    let end = sensed(Y + 20, 0);
    let mut straight = start();
    run(&mut straight, end);
    let expected = positional(&straight);
    // Inside the window with queued inputs, and with pixels in flight.
    for cut in [
        sensed(Y - 7, X - 3) + 1,
        sensed(Y, X) - 500,
        sensed(Y + 2, X) + 11,
    ] {
        let mut recorded = start();
        run(&mut recorded, cut);
        let mut tools = recorded.a7800_file_tools().unwrap();
        let mut file = vec![0; tools.bound];
        let used = recorded.a7800_save_file(&mut file, &mut tools).unwrap();

        let mut restored = gun_screen(0x0f);
        let mut tools = restored.a7800_file_tools().unwrap();
        restored.a7800_load_file(&file[..used], &mut tools).unwrap();
        assert_eq!(high(&restored, INPT4), high(&recorded, INPT4));
        run(&mut restored, end);
        assert_eq!(positional(&restored), expected);
    }
}

#[test]
fn driving_and_trackball_resolve_shared_encoder_and_fire_levels() {
    let mut system = machine([Controller::Driving, Controller::Trackball], IDLE);
    submit(
        &mut system,
        100,
        Input::Driving {
            port: 0,
            steps: 1,
            fire: true,
        },
    );
    submit(
        &mut system,
        100,
        Input::Trackball {
            port: 1,
            dx: 1,
            dy: 0,
            fire: true,
        },
    );
    run(&mut system, 101);
    assert_eq!(peek(&system, SWCHA), 0xd6);
    assert!(!high(&system, INPT4) && !high(&system, INPT5));
    submit(
        &mut system,
        102,
        Input::Trackball {
            port: 1,
            dx: -1,
            dy: 1,
            fire: false,
        },
    );
    run(&mut system, 103);
    assert_eq!(peek(&system, SWCHA), 0xd9);
    assert!(high(&system, INPT5));
}

#[test]
fn mice_use_their_own_pin_order() {
    // Shared 2600 I/O items 38–39: single-source (Stella), adopted under U-1845.
    let mut system = machine([Controller::StMouse, Controller::AmigaMouse], IDLE);
    for port in 0..2 {
        submit(
            &mut system,
            100,
            Input::Mouse {
                port,
                dx: 1,
                dy: 1,
                fire: port == 1,
            },
        );
    }
    run(&mut system, 101);
    assert_eq!(peek(&system, SWCHA), 0x5c);
    assert!(high(&system, INPT4) && !high(&system, INPT5));
}

#[test]
fn keypad_reads_row_changes_from_both_riot_registers() {
    let mut system = machine([Controller::Keypad, Controller::None], IDLE);
    submit(
        &mut system,
        100,
        Input::Keypad {
            port: 0,
            rows: [0b100, 0, 0, 0],
        },
    );
    run(&mut system, 101);
    assert!(high(&system, INPT4));
    poke(&mut system, SWCHA, 0);
    assert!(high(&system, INPT4));
    poke(&mut system, SWCHA + 1, 0x10);
    assert!(!high(&system, INPT4));
    poke(&mut system, SWCHA, 0x10);
    assert!(high(&system, INPT4));
}

#[test]
fn snes_adapter_latches_all_twelve_buttons_and_obeys_the_pin_six_supply() {
    let mut system = machine([Controller::None, Controller::Snes2Atari], IDLE);
    let buttons = 0x0a53;
    submit(&mut system, 100, Input::Pad { port: 1, buttons });
    run(&mut system, 101);
    poke(&mut system, SWCHA, 3);
    poke(&mut system, SWCHA + 1, 3);
    poke(&mut system, SWCHA, 1);
    // A changed host sample during the shift is visible on the next latch.
    submit(
        &mut system,
        101,
        Input::Pad {
            port: 1,
            buttons: 0,
        },
    );
    run(&mut system, 102);
    for bit in 0..16 {
        assert_eq!(high(&system, INPT5), buttons & (1 << bit) == 0, "bit {bit}");
        poke(&mut system, SWCHA, 0);
        poke(&mut system, SWCHA, 1);
    }
    assert!(!high(&system, INPT5));
    poke(&mut system, SWBCNT, 0x10);
    assert!(high(&system, INPT5));
    poke(&mut system, SWBCNT, 0);
    assert!(!high(&system, INPT5));
    poke(&mut system, SWCHA, 3);
    assert!(high(&system, INPT5));
}

#[test]
fn eeprom_acks_via_swcha_and_commits_on_stop() {
    let mut system = machine([Controller::None, Controller::AtariVox], IDLE);
    run(&mut system, 1000);
    poke(&mut system, SWCHA, 12);
    poke(&mut system, SWCHA + 1, 12);
    // START by driving SDA low through SWACNT, then lower SCL.
    poke(&mut system, SWCHA + 1, 8);
    poke(&mut system, SWCHA, 8);
    poke(&mut system, SWCHA + 1, 12);
    poke(&mut system, SWCHA, 0);
    for byte in [0xa0, 0, 0x22, 0x35] {
        for bit in (0..8).rev() {
            let sda = u8::from(byte & (1 << bit) != 0) << 2;
            for pins in [sda, sda | 8, sda] {
                poke(&mut system, SWCHA, pins);
            }
        }
        poke(&mut system, SWCHA, 12);
        assert_eq!(peek(&system, SWCHA) & 4, 0);
        poke(&mut system, SWCHA, 4);
        assert_eq!(peek(&system, SWCHA) & 4, 4);
    }
    assert_eq!(system.a7800_eeprom().unwrap()[0x22], 0xff);
    for pins in [0, 8, 12] {
        poke(&mut system, SWCHA, pins);
    }
    assert_eq!(system.a7800_eeprom().unwrap()[0x22], 0x35);
}

#[test]
fn eeprom_file_retains_a_partial_transaction() {
    let mut program = Vec::new();
    let mut store = |value, register| program.extend_from_slice(&[0xa9, value, 0x8d, register, 2]);
    for (value, register) in [(12, 0x80), (12, 0x81), (8, 0x80), (0, 0x80)] {
        store(value, register);
    }
    for byte in [0xa0, 0, 0x22, 0x35] {
        for bit in (0..8).rev() {
            let sda = u8::from(byte & (1 << bit) != 0) << 2;
            for pins in [sda, sda | 8, sda] {
                store(pins, 0x80);
            }
        }
        for pins in [4, 12, 4] {
            store(pins, 0x80);
        }
    }
    for pins in [0, 8, 12] {
        store(pins, 0x80);
    }
    let idle = 0xf000 + u16::try_from(program.len()).unwrap();
    let [lo, hi] = idle.to_le_bytes();
    program.extend([0x4c, lo, hi]);
    let controllers = [Controller::None, Controller::AtariVox];
    let mut original = machine(controllers, &program);
    let mut restored = machine(controllers, &program);
    assert_eq!(original.a7800_eeprom().unwrap().len(), super::EEPROM_LEN);
    run(&mut original, 603 * Clock::CPU_SLOW);
    assert_eq!(original.a7800_eeprom().unwrap()[0x22], 0xff);
    let mut tools = original.a7800_file_tools().unwrap();
    let mut bytes = vec![0; tools.bound];
    let written = original.a7800_save_file(&mut bytes, &mut tools).unwrap();
    let mut restore_tools = restored.a7800_file_tools().unwrap();
    restored
        .a7800_load_file(&bytes[..written], &mut restore_tools)
        .unwrap();
    run(&mut original, 800 * Clock::CPU_SLOW);
    run(&mut restored, 800 * Clock::CPU_SLOW);
    assert_eq!(restored.a7800_eeprom().unwrap()[0x22], 0x35);
    assert_eq!(positional(&original), positional(&restored));
}

#[test]
fn cold_eeprom_image_is_checked_and_bound_to_the_state_identity() {
    use core::num::NonZeroU64;

    use super::{Bios, PowerOnError};

    let mut config = Config::default();
    let mut bytes = vec![0xff; super::EEPROM_LEN];
    let boot = |config, eeprom: Option<&[u8]>| {
        let bios = vec![0xea; 4096];
        let payload = vec![0x5a; 32_768];
        A7800::power_on_expanded(
            config,
            &payload,
            Bios::synthetic(&bios),
            NonZeroU64::MIN,
            None,
            super::SaveMedia {
                hsc: super::HscMedia::default(),
                eeprom,
                bupchip: None,
            },
        )
    };
    assert!(matches!(
        boot(config, Some(&bytes)),
        Err(PowerOnError::EepromSize { expected: None, .. })
    ));
    config.cartridge.controllers[1] = Controller::AtariVox;
    assert!(matches!(
        boot(config, Some(&bytes[..32])),
        Err(PowerOnError::EepromSize {
            expected: Some(super::EEPROM_LEN),
            ..
        })
    ));
    let erased = boot(config, None).unwrap();
    assert_eq!(
        erased.a7800_fingerprint(),
        boot(config, Some(&bytes)).unwrap().a7800_fingerprint()
    );
    bytes[0x22] = 0x35;
    let seeded = boot(config, Some(&bytes)).unwrap();
    assert_eq!(seeded.a7800_eeprom(), Some(bytes.as_slice()));
    assert_ne!(erased.a7800_fingerprint(), seeded.a7800_fingerprint());
}

#[test]
fn a_swap_is_an_input_that_the_state_carries() {
    let mut original = machine([Controller::ProLine; 2], IDLE);
    let pad = Input::Pad {
        port: 0,
        buttons: 1,
    };
    let wheel = Input::Driving {
        port: 0,
        steps: 1,
        fire: true,
    };
    // A sample still queued for the pad goes when the pad is unplugged.
    submit(&mut original, 200, pad);
    submit(
        &mut original,
        100,
        Input::Attach {
            port: 0,
            controller: Controller::Driving,
        },
    );
    assert_eq!(
        original.a7800_controllers(),
        [Controller::Driving, Controller::ProLine]
    );
    assert_eq!(
        original.a7800_submit_input(Time::a7800(150), pad),
        Err(SubmitError::Invalid)
    );
    submit(&mut original, 150, wheel);

    let mut restored = machine([Controller::ProLine; 2], IDLE);
    let mut tools = original.a7800_file_tools().unwrap();
    let mut bytes = vec![0; tools.bound];
    let written = original.a7800_save_file(&mut bytes, &mut tools).unwrap();
    let mut restore_tools = restored.a7800_file_tools().unwrap();
    restored
        .a7800_load_file(&bytes[..written], &mut restore_tools)
        .unwrap();
    assert_eq!(restored.a7800_controllers(), original.a7800_controllers());
    assert_eq!(restored.a7800_fingerprint(), original.a7800_fingerprint());
    run(&mut original, 300);
    run(&mut restored, 300);
    assert_eq!(positional(&original), positional(&restored));
}

#[test]
fn the_save_device_needs_its_memory_from_power_on() {
    let eeprom = |controller| Input::Attach {
        port: 1,
        controller,
    };
    let mut without = machine([Controller::ProLine; 2], IDLE);
    assert_eq!(
        without.a7800_submit_input(Time::a7800(1), eeprom(Controller::AtariVox)),
        Err(SubmitError::Invalid)
    );
    let mut fitted = machine([Controller::ProLine, Controller::AtariVox], IDLE);
    assert_eq!(
        fitted.a7800_submit_input(
            Time::a7800(1),
            Input::Attach {
                port: 0,
                controller: Controller::AtariVox
            }
        ),
        Err(SubmitError::Invalid)
    );
    submit(&mut fitted, 1, eeprom(Controller::Joystick));
    run(&mut fitted, 100);
    submit(&mut fitted, 100, eeprom(Controller::AtariVox));
    run(&mut fitted, 200);
    assert_eq!(fitted.a7800_controllers()[1], Controller::AtariVox);
}

#[test]
fn a_swap_queued_earlier_keeps_the_next_one_and_its_samples() {
    let attach = |controller| Input::Attach {
        port: 0,
        controller,
    };
    let mut system = machine([Controller::ProLine; 2], IDLE);
    submit(&mut system, 200, attach(Controller::Keypad));
    submit(
        &mut system,
        201,
        Input::Keypad {
            port: 0,
            rows: [1, 0, 0, 0],
        },
    );
    submit(&mut system, 100, attach(Controller::Driving));
    assert_eq!(system.a7800_controllers()[0], Controller::Keypad);
    run(&mut system, 300);
    assert_eq!(system.a7800_controllers()[0], Controller::Keypad);
}
