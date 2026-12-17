// SPDX-License-Identifier: MPL-2.0
//! Synthetic board fixtures drive the same RIOT/TIA bus path as the 6507.
extern crate std;

use super::{
    tests::{boot, file, play, positional, program},
    *,
};
use alloc::vec::Vec;

fn with_devices(left: Controller, right: Controller) -> Config {
    Config {
        controllers: [left, right],
        ..Config::default()
    }
}

fn input(machine: &mut System<A2600>, at: u64, change: Input) {
    machine.a2600_submit_input(Time::md(at), change).unwrap();
}

fn write(machine: &mut Machine, addr: u16, data: u8, at: u64) {
    let proposal = Proposal {
        id: 0,
        logical_address: addr,
        pin_address: addr & 0x1fff,
        direction: Direction::Write(data),
        kind: AccessKind::DataWrite,
        logical_sync: false,
        pin_sync: None,
        hold_eligible: false,
    };
    transfer(
        &mut machine.cart,
        &mut machine.riot,
        &mut machine.board,
        InputBus {
            tia: &machine.tia,
            ports: &mut machine.ports,
            config: machine.parameters.config,
        },
        proposal,
        at,
    );
}

#[test]
fn a2600_driving_gray_and_trigger() {
    let rom = program(&[0x02]);
    let mut system = boot(with_devices(Controller::Driving, Controller::Driving), &rom);
    assert_eq!(system.a2600_peek(0x280), 0xff);
    let forward = [0xdf, 0xcf, 0xef, 0xff];
    let backward = [0xfe, 0xfc, 0xfd, 0xff];
    for (tick, (left, right)) in (0..).zip(forward.into_iter().zip(backward)) {
        input(
            &mut system,
            tick,
            Input::Driving {
                port: 0,
                steps: 1,
                fire: tick == 0,
            },
        );
        input(
            &mut system,
            tick,
            Input::Driving {
                port: 1,
                steps: -1,
                fire: false,
            },
        );
        play(&mut system, tick + 1);
        assert_eq!(system.a2600_peek(0x280), left & right);
        assert_eq!(system.a2600_peek(0x0c) & 0x80 == 0, tick == 0);
    }
    input(
        &mut system,
        4,
        Input::Driving {
            port: 0,
            steps: i16::MIN + 1,
            fire: false,
        },
    );
    play(&mut system, 5);
    assert_eq!(system.a2600_peek(0x280), 0xdf);
}

#[test]
fn a2600_keypad_scans_rows_and_uses_ddr_release() {
    let rom = program(&[0x02]);
    let mut system = boot(with_devices(Controller::Keypad, Controller::Joystick), &rom);
    // Column 1 has two keys. A low row wins even when the other is high.
    input(
        &mut system,
        0,
        Input::Keypad {
            port: 0,
            rows: [1, 2, 4, 1],
        },
    );
    play(&mut system, 1);
    let m = &mut system.machine.sys;
    let read = |m: &Machine, at| {
        [8, 9, 12].map(|reg| m.ports.tia_read(&m.tia, reg, 0xff, at, m.parameters.config))
    };
    assert_eq!(read(m, 1), [0x3f, 0x3f, 0xbf]);
    assert_eq!(read(m, 155 * COLOUR_TICKS)[0], 0x3f);
    assert_eq!(read(m, 156 * COLOUR_TICKS)[0], 0xbf);
    // Column two is also keyed high in this matrix. Use an idle row
    // configuration for the slower pull-up threshold.
    let idle = boot(with_devices(Controller::Keypad, Controller::Joystick), &rom);
    let idle = &idle.machine.sys;
    assert_eq!(read(idle, 560 * COLOUR_TICKS)[1], 0x3f);
    assert_eq!(read(idle, 561 * COLOUR_TICKS)[1], 0xbf);
    assert_eq!(read(m, 600 * COLOUR_TICKS), [0xbf; 3]);
    let mut at = 600 * COLOUR_TICKS;
    write(m, 0x280, 0, at);
    for (row, expected) in [
        [0x3f, 0xbf, 0xbf],
        [0xbf, 0x3f, 0xbf],
        [0xbf, 0xbf, 0x3f],
        [0x3f, 0xbf, 0xbf],
    ]
    .into_iter()
    .enumerate()
    {
        // Leave the latch alone and move the one driven-low row via DDR.
        write(m, 0x291, 0x10 << row, at);
        at += 1_500 * COLOUR_TICKS;
        assert_eq!(read(m, at), expected);
    }
    write(m, 0x281, 0, at);
    assert_eq!(read(m, at + 600 * COLOUR_TICKS), [0xbf; 3]);
}

#[test]
fn a2600_paddle_thresholds_and_movement() {
    let rom = program(&[0x02]);
    for standard in [
        VideoStandard::Ntsc,
        VideoStandard::Pal,
        VideoStandard::Secam,
    ] {
        let config = Config {
            standard,
            ..with_devices(Controller::Paddles, Controller::Paddles)
        };
        let mut system = boot(config, &rom);
        input(
            &mut system,
            0,
            Input::Paddles {
                port: 0,
                resistance: [0, 16384],
                fire: [true, false],
            },
        );
        input(
            &mut system,
            0,
            Input::Paddles {
                port: 1,
                resistance: [32768, 65535],
                fire: [false, true],
            },
        );
        play(&mut system, 1);
        assert_eq!(system.a2600_peek(0x280), 0x7b);
        assert_eq!(system.a2600_peek(0x0c) & 0x80, 0x80);
        assert_eq!(system.a2600_peek(0x0d) & 0x80, 0x80);
        for (reg, step) in (8..12).zip([0_u64, 16384, 32768, 65535]) {
            let ohms = step * 1_000_000 / 65_535;
            let threshold_cc = 86_412 * (ohms + 1_800) / 1_001_800;
            play(&mut system, threshold_cc * COLOUR_TICKS);
            assert_eq!(system.a2600_peek(reg) & 0x80, 0, "{standard:?} step {step}");
            play(&mut system, (threshold_cc + 1) * COLOUR_TICKS);
            assert_eq!(
                system.a2600_peek(reg) & 0x80,
                0x80,
                "{standard:?} step {step}"
            );
        }

        // A short dump retains charge. Switching the pot preserves it too.
        let at = system.cut().edge;
        let m = &mut system.machine.sys;
        m.tia.timing.start_clock(Some((1, 0x80)));
        m.ports.vblank(config, 0xff, at, m.tia.timing.vblank_pins());
        assert_eq!(m.ports.tia_read(&m.tia, 8, 0, at, config), 0);
        m.tia.timing.start_clock(Some((1, 0)));
        m.ports
            .vblank(config, 0xff, at + COLOUR_TICKS, m.tia.timing.vblank_pins());
        assert_eq!(
            m.ports.tia_read(&m.tia, 8, 0, at + COLOUR_TICKS, config),
            0x80
        );
        m.ports.jacks[0].sample(A2600InputChange::from_input(Input::Paddles {
            port: 0,
            resistance: [65535; 2],
            fire: [false; 2],
        }));
        m.ports
            .publish(config, 0xff, at + COLOUR_TICKS, m.tia.timing.vblank_pins());
        assert_eq!(
            m.ports.tia_read(&m.tia, 8, 0, at + COLOUR_TICKS, config),
            0x80
        );
    }
}

#[test]
fn a2600_extra_button_polarities_follow_attached_devices() {
    for device in [Controller::SegaPad, Controller::Joy2BPlus] {
        let rom = program(&[0x02]);
        let mut system = boot(with_devices(Controller::BoosterGrip, device), &rom);
        for port in [0, 1] {
            input(
                &mut system,
                0,
                Input::Joypad {
                    port,
                    directions: 9,
                    fire: true,
                    extra: [true; 2],
                },
            );
        }
        let settle = 2_000 * COLOUR_TICKS;
        play(&mut system, settle);
        assert_eq!(system.a2600_peek(0x280), 0x66);
        let levels = |m: &System<A2600>| [8, 9, 10, 11, 12, 13].map(|r| m.a2600_peek(r) >> 7);
        let presence = u8::from(device == Controller::SegaPad);
        assert_eq!(levels(&system), [1, 1, presence, 0, 0, 0]);
        for port in [0, 1] {
            input(
                &mut system,
                settle,
                Input::Joypad {
                    port,
                    directions: 0,
                    fire: false,
                    extra: [false; 2],
                },
            );
        }
        play(&mut system, 2 * settle);
        assert_eq!(levels(&system), [1; 6]); // Booster nodes retain their charge.
    }
}

#[test]
fn a2600_trigger_pulse_between_reads_and_latch_clear() {
    // Cold enable, sample. Clear, re-enable, sample both pins. Clear and
    // sample both again. Pulse the joystick while the 6507 executes NOPs.
    let rom = program(&[
        0xa9, 0x40, 0x85, 1, 0xa5, 12, 0x85, 0x80, 0xa9, 0, 0x85, 1, 0xa9, 0x40, 0x85, 1, 0xea,
        0xea, 0xea, 0xa5, 12, 0x85, 0x81, 0xa5, 13, 0x85, 0x82, 0xa9, 0, 0x85, 1, 0xa5, 12, 0x85,
        0x83, 0xa5, 13, 0x85, 0x84, 0x02,
    ]);
    let mut system = boot(Config::default(), &rom);
    let pulse = CPU_TICKS * 29 + 10;
    for port in [0, 1] {
        for (at, fire) in [(pulse, true), (pulse + 1, false)] {
            input(
                &mut system,
                at,
                Input::Joypad {
                    port,
                    directions: 0,
                    fire,
                    extra: [false; 2],
                },
            );
        }
    }
    play(&mut system, pulse + 2);
    // Saving after the entire pulse must retain the latched low levels.
    let saved = file(&system);
    let mut resumed = boot(Config::default(), &rom);
    let mut tools = resumed.a2600_file_tools().unwrap();
    resumed.a2600_load_file(&saved, &mut tools).unwrap();
    play(&mut system, 75 * CPU_TICKS);
    play(&mut resumed, 75 * CPU_TICKS);
    assert_eq!(positional(&system), positional(&resumed));
    let observed = [0x80, 0x81, 0x82, 0x83, 0x84].map(|addr| system.a2600_peek(addr) >> 6);
    assert_eq!(observed, [0, 0, 0, 2, 2]);
}

#[test]
fn a2600_power_resets_board_but_switches_are_only_levels() {
    // At boot, record a marker and jam. Game Reset must leave the marker
    // intact, while Power restores seeded RAM before rerunning the ROM.
    let rom = program(&[0xa9, 0x42, 0x85, 0x80, 0x02]);
    for standard in [VideoStandard::Ntsc, VideoStandard::Secam] {
        let config = Config {
            standard,
            ..Config::default()
        };
        let mut system = boot(config, &rom);
        let cold = system.a2600_peek(0x80);
        assert_ne!(cold, 0x42);
        let switches = 20 * CPU_TICKS + 3;
        let power = 25 * CPU_TICKS + 3;
        input(
            &mut system,
            switches,
            Input::Switches {
                reset: true,
                select: true,
                colour: true,
                difficulty_a: [false, true],
            },
        );
        input(&mut system, power, Input::PowerOn);
        play(&mut system, switches + 1);
        let expected = if standard == VideoStandard::Ntsc {
            0xbc
        } else {
            0xb4
        };
        assert_eq!(system.a2600_peek(0x282), expected);
        assert_eq!(system.a2600_peek(0x80), 0x42);
        play(&mut system, power + 1);
        assert_eq!(system.a2600_peek(0x80), 0x42);
        let saved = file(&system);
        let mut resumed = boot(config, &rom);
        resumed
            .a2600_load_file(&saved, &mut resumed.a2600_file_tools().unwrap())
            .unwrap();
        play(&mut resumed, 26 * CPU_TICKS + 1);
        assert_eq!(resumed.a2600_peek(0x80), cold);
        assert_eq!(resumed.a2600_peek(0x282), expected);
        play(&mut resumed, 45 * CPU_TICKS);
        assert_eq!(resumed.a2600_peek(0x80), 0x42);
    }
}

// Bit-bang the physical port in two ways. The output latch changes in the
// push-pull fixture; the open-drain fixture leaves it low and changes DDR.
struct Master<'a> {
    system: &'a mut System<A2600>,
    cycle: u64,
    ddr: bool,
}

impl Master<'_> {
    fn lines(&mut self, clock: bool, data: bool) {
        let pins = (u8::from(clock) << 3) | (u8::from(data) << 2);
        let (addr, value) = if self.ddr {
            (0x281, !pins & 0x0c)
        } else {
            (0x280, pins)
        };
        let at = (self.cycle + 1) * CPU_TICKS - 1;
        write(&mut self.system.machine.sys, addr, value, at);
        self.cycle += 1;
    }

    fn sda(&self) -> bool {
        self.system.a2600_peek(0x280) & 4 != 0
    }

    fn start(&mut self) {
        self.lines(false, true);
        self.lines(true, true);
        self.lines(true, false);
        self.lines(false, false);
    }

    fn simultaneous_start(&mut self) {
        self.lines(false, true);
        self.lines(true, false);
        self.lines(false, false);
    }

    fn stop(&mut self) {
        self.lines(false, false);
        self.lines(true, false);
        self.lines(true, true);
    }

    fn bit(&mut self, high: bool) {
        self.lines(false, high);
        self.lines(true, high);
        // Change SDA and SCL together. It must sample the old SDA here.
        self.lines(false, !high);
    }

    fn send(&mut self, byte: u8) -> bool {
        for bit in (0..8).rev() {
            self.bit(byte & (1 << bit) != 0);
        }
        self.lines(false, true);
        let before = self.sda();
        self.lines(true, true);
        assert_eq!(self.sda(), before, "ACK stable across rising edge");
        self.lines(false, true);
        !before
    }

    fn receive(&mut self, ack: bool) -> u8 {
        let mut value = 0;
        for _ in 0..8 {
            let before = self.sda();
            self.lines(true, true);
            assert_eq!(self.sda(), before, "read bit stable across rising edge");
            value = (value << 1) | u8::from(self.sda());
            self.lines(false, true);
        }
        assert!(self.sda(), "SDA released for the ninth clock");
        self.bit(!ack);
        value
    }

    fn address(&mut self, address: u16) {
        self.start();
        let [high, low] = address.to_be_bytes();
        for byte in [0xa0, high, low] {
            assert!(self.send(byte), "ACK for {byte:#04x}");
            assert!(self.sda(), "ACK released after ninth falling edge");
        }
    }

    fn busy_wait(&mut self, from: u64, cycles: u64) {
        self.cycle = from + cycles - 3;
        self.start();
        assert!(!self.send(0xa0));
        self.stop();
        self.start();
        assert!(self.send(0xa0));
        self.stop();
    }
}

#[test]
fn a2600_eeprom_ack_page_wrap_random_current_and_sequential_read() {
    let rom = program(&[0x02]);
    for (standard, busy, device, ddr) in [
        (VideoStandard::Ntsc, 5_966, Controller::SaveKey, false),
        (VideoStandard::Pal, 5_912, Controller::AtariVox, true),
        (VideoStandard::Secam, 5_938, Controller::SaveKey, true),
    ] {
        let config = Config {
            standard,
            ..with_devices(Controller::Joystick, device)
        };
        let mut system = boot(config, &rom);
        assert!(system.a2600_eeprom_dirty().is_none());
        if !ddr {
            write(&mut system.machine.sys, 0x280, 12, 0);
            write(&mut system.machine.sys, 0x281, 12, 0);
        }
        let mut master = Master {
            system: &mut system,
            cycle: 0,
            ddr,
        };
        master.start();
        assert!(!master.send(0xa2));
        master.stop();
        master.address(0x7fc1);
        assert!(master.send(0x4d));
        master.stop();
        master.cycle += busy;
        let baseline = master.system.a2600_eeprom_dirty().unwrap().to_vec();
        master.system.a2600_confirm_eeprom(&baseline).unwrap();
        master.address(0xfffe); // A15 ignored.
        assert!(master.send(0x81));
        assert!(master.send(0xc3));
        assert!(master.send(0x7e)); // Wrap $7FFF → $7FC0.
        assert!(master.system.a2600_eeprom_dirty().is_none());
        master.stop();
        let stopped = master.cycle - 1;
        let image = master.system.a2600_eeprom_dirty().unwrap();
        assert_eq!(
            [image[0x7ffe], image[0x7fff], image[0x7fc0], image[0]],
            [0x81, 0xc3, 0x7e, 0xff]
        );
        master.busy_wait(stopped, busy);

        // A current-address read starts one byte past the page-wrapped write.
        master.start();
        assert!(master.send(0xa1));
        assert_eq!(master.receive(false), 0x4d);
        master.stop();
        master.address(0x7fc0);
        master.simultaneous_start(); // Clock rises before SDA falls in this update.
        assert!(master.send(0xa1));
        assert_eq!(master.receive(false), 0x7e);
        master.stop();
        master.address(0x7ffe);
        master.start();
        assert!(master.send(0xa1));
        assert_eq!(master.receive(true), 0x81);
        assert_eq!(master.receive(true), 0xc3);
        assert_eq!(master.receive(false), 0xff); // Read rolls through $0000.
        master.stop();

        let confirmed = master.system.a2600_eeprom_dirty().unwrap().to_vec();
        master.address(0x1234);
        assert!(master.send(0x55));
        master.bit(true);
        master.stop();
        assert_eq!(
            master.system.a2600_eeprom_dirty(),
            Some(confirmed.as_slice())
        );
        master.address(0x1234);
        assert!(master.send(0x55));
        master.stop();
        master.system.a2600_confirm_eeprom(&confirmed).unwrap();
        assert_eq!(master.system.a2600_eeprom_dirty().unwrap()[0x1234], 0x55);
        let newest = master.system.a2600_eeprom_dirty().unwrap().to_vec();
        master.system.a2600_confirm_eeprom(&newest).unwrap();
        assert!(master.system.a2600_eeprom_dirty().is_none());
    }
}

#[test]
fn a2600_eeprom_file_and_slot_resume_mid_byte() {
    // Emit an original bit-bang program. Every line write takes six CPU cycles.
    let mut code = Vec::new();
    let mut store = |value, register| code.extend_from_slice(&[0xa9, value, 0x8d, register, 2]);
    store(12, 0x80);
    store(12, 0x81);
    store(8, 0x80);
    store(0, 0x80);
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
    code.push(0x02);
    let rom = program(&code);
    let config = with_devices(Controller::Joystick, Controller::SaveKey);
    let mut system = boot(config, &rom);
    let middle = 600 * CPU_TICKS;
    let end = 720 * CPU_TICKS;
    play(&mut system, middle);
    let mut slot = system.slot();
    system.save(&mut slot).unwrap();
    let saved = file(&system);
    let mut resumed = boot(config, &rom);
    resumed
        .a2600_load_file(&saved, &mut resumed.a2600_file_tools().unwrap())
        .unwrap();
    play(&mut system, end);
    play(&mut resumed, end);
    assert_eq!(positional(&system), positional(&resumed));
    assert_eq!(system.a2600_eeprom_dirty().unwrap()[0x22], 0x35);
    let written = positional(&system);
    // A snapshot rollback restores working bytes as well as serial state.
    system.load(&mut slot).unwrap();
    assert!(system.a2600_eeprom_dirty().is_none());
    play(&mut system, end);
    assert_eq!(positional(&system), written);
    let committed = file(&system);
    let mut reloaded = boot(config, &rom);
    reloaded
        .a2600_load_file(&committed, &mut reloaded.a2600_file_tools().unwrap())
        .unwrap();
    assert_eq!(reloaded.a2600_eeprom_dirty().unwrap()[0x22], 0x35);
    input(&mut reloaded, end, Input::PowerOn);
    play(&mut reloaded, end + 1);
    assert_eq!(reloaded.a2600_eeprom_dirty().unwrap()[0x22], 0x35);
}

#[test]
fn a2600_power_reapplies_cartridge_boot_banks_and_ram() {
    let config = Config {
        scheme: Scheme::F8Sc,
        ..Config::default()
    };
    let mut system = boot(config, &alloc::vec![0xea; 8192]);
    let initial_bank = system.a2600_cartridge().banks()[1];
    let initial_ram = system.a2600_cartridge().ram()[0];
    write(&mut system.machine.sys, 0x1ff8, 0, 0);
    write(&mut system.machine.sys, 0x1000, !initial_ram, 0);
    assert_ne!(system.a2600_cartridge().banks()[1], initial_bank);
    assert_ne!(system.a2600_cartridge().ram()[0], initial_ram);
    input(&mut system, 0, Input::PowerOn);
    play(&mut system, 1);
    assert_eq!(system.a2600_cartridge().banks()[1], initial_bank);
    assert_eq!(system.a2600_cartridge().ram()[0], initial_ram);

    let config = Config {
        scheme: Scheme::Cv,
        ..Config::default()
    };
    let mut rom = alloc::vec![0xea; 4096];
    rom[0] = 0x15;
    let mut system = boot(config, &rom);
    assert_eq!(system.a2600_cartridge().ram()[0], 0x15);
    write(&mut system.machine.sys, 0x1400, 0x38, 0);
    assert_eq!(system.a2600_cartridge().ram()[0], 0x38);
    input(&mut system, 0, Input::PowerOn);
    play(&mut system, 1);
    assert_eq!(system.a2600_cartridge().ram()[0], 0x15);
}

pub(super) fn check_controller_roms(load: &impl Fn(&str) -> Vec<u8>) {
    let rom = load("eeprom.a26");
    let mut system = boot(
        with_devices(Controller::Joystick, Controller::SaveKey),
        &rom,
    );
    play(&mut system, 30_000 * CPU_TICKS);
    let ram = system.machine.sys.riot.ram.bytes();
    assert_eq!(&ram[..7], &[0x10, 0xa5, 0xff, 0x81, 0x3c, 0x7e, 0x42]);
    assert_ne!(ram[7], 0, "busy polling must observe a NAK");

    let rom = load("keypad.a26");
    let mut system = boot(with_devices(Controller::Keypad, Controller::Joystick), &rom);
    input(
        &mut system,
        0,
        Input::Keypad {
            port: 0,
            rows: [1, 2, 4, 1],
        },
    );
    play(&mut system, 5_000 * CPU_TICKS);
    assert_eq!(&system.machine.sys.riot.ram.bytes()[..4], &[3, 5, 6, 3]);

    let rom = load("driving.a26");
    let mut system = boot(
        with_devices(Controller::Driving, Controller::Joystick),
        &rom,
    );
    for line in 2..=5 {
        input(
            &mut system,
            line * LINE_TICKS + 1,
            Input::Driving {
                port: 0,
                steps: 1,
                fire: false,
            },
        );
    }
    play(&mut system, 6 * LINE_TICKS);
    assert_eq!(
        &system.machine.sys.riot.ram.bytes()[..5],
        &[0x30, 0x10, 0, 0x20, 0x30]
    );
}

#[test]
fn a2600_guest_reads_observe_pin_changes_at_the_strobe() {
    for (code, strobe, mask) in [
        (
            &[0xad, 0x80, 2, 0x85, 0x80, 0x02][..],
            11 * CPU_TICKS - 1,
            0x10,
        ),
        (&[0xa5, 12, 0x85, 0x80, 0x02][..], 10 * CPU_TICKS - 1, 0x80),
    ] {
        let rom = program(code);
        for at in [strobe - 1, strobe, strobe + 1] {
            let mut system = boot(Config::default(), &rom);
            input(
                &mut system,
                at,
                Input::Joypad {
                    port: 0,
                    directions: 1,
                    fire: true,
                    extra: [false; 2],
                },
            );
            play(&mut system, 20 * CPU_TICKS);
            assert_eq!(
                system.machine.sys.riot.ram.bytes()[0] & mask != 0,
                at > strobe
            );
        }
    }
}

#[test]
fn a2600_latch_pulses_tied_to_vblank_pin_writes() {
    // Clear the cold latch, enable it, read, clear again, re-enable and read.
    let rom = program(&[
        0xa9, 0, 0x85, 1, 0xa9, 0x40, 0x85, 1, 0xa5, 12, 0x85, 0x80, 0xa9, 0, 0x85, 1, 0xa9, 0x40,
        0x85, 1, 0xa5, 12, 0x85, 0x81, 0x02,
    ]);
    let enable = 17 * CPU_TICKS;
    let clear = 28 * CPU_TICKS;
    for edge in [enable, clear] {
        for at in [edge - 2, edge - 1, edge, edge + 1] {
            let mut system = boot(Config::default(), &rom);
            for (tick, fire) in [(at, true), (at + 1, false)] {
                input(
                    &mut system,
                    tick,
                    Input::Joypad {
                        port: 0,
                        directions: 0,
                        fire,
                        extra: [false; 2],
                    },
                );
            }
            play(&mut system, 50 * CPU_TICKS);
            let ram = system.machine.sys.riot.ram.bytes();
            assert_eq!(ram[0] & 0x80 == 0, edge == enable && at >= edge);
            assert_eq!(ram[1] & 0x80, 0x80);
        }
    }
}

#[test]
fn a2600_power_tied_to_cpu_boundary() {
    let rom = program(&[0xa9, 0x42, 0x85, 0x80, 0x02]);
    let edge = 20 * CPU_TICKS;
    for at in [edge - 1, edge, edge + 1] {
        let mut system = boot(Config::default(), &rom);
        let cold = system.machine.sys.riot.ram.bytes()[0];
        input(&mut system, at, Input::PowerOn);
        play(&mut system, edge + 2);
        let expected = if at <= edge { cold } else { 0x42 };
        assert_eq!(system.machine.sys.riot.ram.bytes()[0], expected);
        play(&mut system, edge + CPU_TICKS + 1);
        assert_eq!(system.machine.sys.riot.ram.bytes()[0], cold);
    }
}

#[test]
fn a2600_secam_tv_type_reads_output_latch() {
    let rom = program(&[
        0xad, 0x82, 2, 0x85, 0x80, 0xa9, 8, 0x8d, 0x83, 2, 0x8d, 0x82, 2, 0xad, 0x82, 2, 0x85,
        0x81, 0x02,
    ]);
    let config = Config {
        standard: VideoStandard::Secam,
        ..Config::default()
    };
    let mut system = boot(config, &rom);
    play(&mut system, 40 * CPU_TICKS);
    let ram = system.machine.sys.riot.ram.bytes();
    assert_eq!([ram[0] & 8, ram[1] & 8], [0, 8]);
}

#[test]
fn a2600_earlier_file_loads_after_eeprom_is_persisted() {
    let rom = program(&[0x02]);
    let config = with_devices(Controller::Joystick, Controller::SaveKey);
    let mut system = boot(config, &rom);
    let earlier = file(&system);
    let mut master = Master {
        system: &mut system,
        cycle: 0,
        ddr: true,
    };
    master.address(0x20);
    assert!(master.send(0x42));
    master.stop();
    let written = system.a2600_eeprom_dirty().unwrap().to_vec();
    let disk = tempfile::NamedTempFile::new().unwrap();
    std::fs::write(disk.path(), &written).unwrap();
    system.a2600_confirm_eeprom(&written).unwrap();

    let mut reopened = System::a2600_power_on_with_eeprom(
        config,
        rom.into(),
        Some(std::fs::read(disk.path()).unwrap().into()),
        NonZeroU64::MIN,
    )
    .unwrap();
    assert_ne!(
        reopened.a2600_initial_eeprom_hash(),
        system.a2600_initial_eeprom_hash()
    );
    let mut tools = reopened.a2600_file_tools().unwrap();
    reopened.a2600_load_file(&earlier, &mut tools).unwrap();
    assert_eq!(reopened.a2600_eeprom_dirty().unwrap()[0x20], 0xff);
}

#[test]
fn a2600_rejects_invalid_port_configuration_and_input_bits() {
    let rom = program(&[0x02]);
    assert!(matches!(
        System::a2600_power_on(
            with_devices(Controller::SaveKey, Controller::Keypad),
            rom.as_slice().into(),
            NonZeroU64::MIN
        ),
        Err(PowerOnError::PortConfiguration)
    ));
    let mut system = boot(with_devices(Controller::Joystick, Controller::Keypad), &rom);
    for change in [
        Input::Joypad {
            port: 0,
            directions: 0x10,
            fire: false,
            extra: [false; 2],
        },
        Input::Keypad {
            port: 1,
            rows: [0, 0, 8, 0],
        },
    ] {
        assert_eq!(
            system.a2600_submit_input(Time::md(0), change),
            Err(SubmitError::Invalid)
        );
    }
}

fn attach(machine: &mut System<A2600>, at: u64, port: u8, controller: Controller) {
    input(machine, at, Input::Attach { port, controller });
}

#[test]
fn a2600_live_attach_swaps_joystick_paddles_keypad_without_rebuild() {
    let rom = program(&[0x02]);
    let mut system = boot(Config::default(), &rom);
    input(
        &mut system,
        0,
        Input::Joypad {
            port: 0,
            directions: 1,
            fire: true,
            extra: [false; 2],
        },
    );
    play(&mut system, 1);
    assert_eq!(system.a2600_controllers(), [Controller::Joystick; 2]);
    assert_eq!(system.a2600_peek(0x280), 0xef);
    assert_eq!(system.a2600_peek(0x0c) & 0x80, 0);

    // Joystick to paddles at an arbitrary tick. The queued sample follows the
    // attach in admission order.
    let to_paddles = 1_000;
    attach(&mut system, to_paddles, 0, Controller::Paddles);
    input(
        &mut system,
        to_paddles,
        Input::Paddles {
            port: 0,
            resistance: [0, u16::MAX],
            fire: [true, false],
        },
    );
    for stop in [to_paddles - 1, to_paddles] {
        play(&mut system, stop);
        assert_eq!(system.a2600_controllers(), [Controller::Joystick; 2]);
        assert_eq!(
            system.a2600_peek(0x280),
            0xef,
            "before the attach, t={stop}"
        );
        assert_eq!(system.a2600_peek(0x0c) & 0x80, 0);
    }
    play(&mut system, to_paddles + 1);
    assert_eq!(
        system.a2600_controllers(),
        [Controller::Paddles, Controller::Joystick]
    );
    assert_eq!(system.a2600_peek(0x280), 0x7f);
    assert_eq!(system.a2600_peek(0x0c) & 0x80, 0x80);
    // The paddle capacitor charges from the attach tick, not from power-on.
    play(&mut system, to_paddles + 155 * COLOUR_TICKS);
    assert_eq!(system.a2600_peek(8) & 0x80, 0);
    play(&mut system, to_paddles + 156 * COLOUR_TICKS);
    assert_eq!(system.a2600_peek(8) & 0x80, 0x80);
    assert_eq!(system.a2600_peek(9) & 0x80, 0);

    // Paddles to keypad with a key on column 3 of row 1.
    let to_keypad = to_paddles + 200 * COLOUR_TICKS;
    attach(&mut system, to_keypad, 0, Controller::Keypad);
    input(
        &mut system,
        to_keypad,
        Input::Keypad {
            port: 0,
            rows: [4, 0, 0, 0],
        },
    );
    for stop in [to_keypad - 1, to_keypad] {
        play(&mut system, stop);
        assert_eq!(system.a2600_controllers()[0], Controller::Paddles);
        assert_eq!(system.a2600_peek(0x280), 0x7f);
    }
    play(&mut system, to_keypad + 1);
    assert_eq!(system.a2600_controllers()[0], Controller::Keypad);
    assert_eq!(system.a2600_peek(0x280), 0xff);
    assert_eq!(system.a2600_peek(0x0c) & 0x80, 0x80);
    // Drive row 1 low. The key now grounds pin 6.
    let at = system.cut().edge;
    let m = &mut system.machine.sys;
    write(m, 0x280, 0, at);
    write(m, 0x281, 0x10, at);
    assert_eq!(system.a2600_peek(0x0c) & 0x80, 0);

    // The same machine keeps its swapped devices through a power cycle.
    input(&mut system, to_keypad + 2, Input::PowerOn);
    play(&mut system, to_keypad + 4 * CPU_TICKS);
    assert_eq!(
        system.a2600_controllers(),
        [Controller::Keypad, Controller::Joystick]
    );
    assert_eq!(system.a2600_config().controllers, [Controller::Joystick; 2]);
}

#[test]
fn a2600_attach_keeps_paddle_charge_and_ignores_the_same_device() {
    let rom = program(&[0x02]);
    let mut system = boot(
        with_devices(Controller::Paddles, Controller::Joystick),
        &rom,
    );
    input(
        &mut system,
        0,
        Input::Paddles {
            port: 0,
            resistance: [0; 2],
            fire: [false; 2],
        },
    );
    play(&mut system, 160 * COLOUR_TICKS);
    assert_eq!(system.a2600_peek(8) & 0x80, 0x80);
    // Re-attaching the present device changes nothing.
    attach(&mut system, 161 * COLOUR_TICKS, 0, Controller::Paddles);
    play(&mut system, 162 * COLOUR_TICKS);
    assert_eq!(system.a2600_peek(8) & 0x80, 0x80);
    // An open jack floats the node: the charge stays where it was.
    attach(&mut system, 163 * COLOUR_TICKS, 0, Controller::Disconnected);
    play(&mut system, 100_000 * COLOUR_TICKS);
    assert_eq!(system.a2600_controllers()[0], Controller::Disconnected);
    assert_eq!(system.a2600_peek(8) & 0x80, 0x80);
}

#[test]
fn a2600_attach_admission_follows_the_device_at_each_tick() {
    let rom = program(&[0x02]);
    let mut system = boot(Config::default(), &rom);
    let paddles = |port| Input::Paddles {
        port,
        resistance: [1; 2],
        fire: [false; 2],
    };
    let submit =
        |system: &mut System<A2600>, at, change| system.a2600_submit_input(Time::md(at), change);
    // The right jack cannot host an EEPROM without a slot, nor the left ever.
    for (port, controller) in [
        (1, Controller::SaveKey),
        (0, Controller::AtariVox),
        (2, Controller::Joystick),
    ] {
        assert_eq!(
            submit(&mut system, 0, Input::Attach { port, controller }),
            Err(SubmitError::Invalid)
        );
    }
    assert_eq!(
        submit(&mut system, 0, paddles(0)),
        Err(SubmitError::Invalid)
    );
    attach(&mut system, 100, 0, Controller::Paddles);
    // Samples before the attach still need the old device. Same tick, the
    // order of admission decides.
    assert_eq!(
        submit(&mut system, 99, paddles(0)),
        Err(SubmitError::Invalid)
    );
    assert_eq!(submit(&mut system, 100, paddles(0)), Ok(()));
    assert_eq!(submit(&mut system, 101, paddles(0)), Ok(()));
    // An attach may not strand a queued sample. At tick 100 it queues after the
    // paddle sample but before the one at 101. An earlier attach is harmless
    // because the later one plugs the paddles in again.
    assert_eq!(
        submit(
            &mut system,
            50,
            Input::Attach {
                port: 0,
                controller: Controller::Keypad
            }
        ),
        Ok(())
    );
    assert_eq!(
        submit(
            &mut system,
            100,
            Input::Attach {
                port: 0,
                controller: Controller::Keypad
            }
        ),
        Err(SubmitError::Invalid)
    );
    assert_eq!(
        submit(
            &mut system,
            101,
            Input::Attach {
                port: 0,
                controller: Controller::Keypad
            }
        ),
        Ok(())
    );
    play(&mut system, 200);
    assert_eq!(system.a2600_controllers()[0], Controller::Keypad);
    assert_eq!(
        submit(
            &mut system,
            100,
            Input::Attach {
                port: 0,
                controller: Controller::Joystick
            }
        ),
        Err(SubmitError::Past)
    );
}

#[test]
fn a2600_swapped_devices_survive_file_positional_and_pending_queue() {
    let rom = program(&[0x02]);
    let mut system = boot(Config::default(), &rom);
    attach(&mut system, 100, 1, Controller::Paddles);
    input(
        &mut system,
        100,
        Input::Paddles {
            port: 1,
            resistance: [2_000, 40_000],
            fire: [false, true],
        },
    );
    // The second swap is still queued when the checkpoint is taken.
    attach(&mut system, 9_000, 0, Controller::Driving);
    play(&mut system, 101);
    let saved = file(&system);
    let slot_image = positional(&system);

    let mut restored = boot(Config::default(), &rom);
    restored
        .a2600_load_file(&saved, &mut restored.a2600_file_tools().unwrap())
        .unwrap();
    assert_eq!(
        restored.a2600_controllers(),
        [Controller::Joystick, Controller::Paddles]
    );
    assert_eq!(positional(&restored), slot_image);
    let mut decoded = boot(Config::default(), &rom);
    decoded
        .a2600_decode(&slot_image, &mut decoded.state_scratch())
        .unwrap();
    assert_eq!(positional(&decoded), slot_image);

    for system in [&mut system, &mut restored, &mut decoded] {
        input(
            system,
            9_000,
            Input::Driving {
                port: 0,
                steps: 1,
                fire: true,
            },
        );
        play(system, 20_000);
        assert_eq!(
            system.a2600_controllers(),
            [Controller::Driving, Controller::Paddles]
        );
    }
    assert_eq!(positional(&system), positional(&restored));
    assert_eq!(positional(&system), positional(&decoded));
    assert_eq!(restored.a2600_peek(0x0c) & 0x80, 0);
    // Identity still records the power-on ports, so a console powered on with
    // other devices refuses the image.
    let mut other = boot(
        with_devices(Controller::Paddles, Controller::Joystick),
        &rom,
    );
    assert!(
        other
            .a2600_load_file(&saved, &mut other.a2600_file_tools().unwrap())
            .is_err()
    );
}

#[test]
fn a2600_malformed_queue_for_the_swapped_device_is_refused() {
    let rom = program(&[0x02]);
    let live = boot(Config::default(), &rom);
    let before = positional(&live);
    let mut source = boot(Config::default(), &rom);
    let mut sample = A2600InputChange::from_input(Input::Paddles {
        port: 0,
        resistance: [0; 2],
        fire: [false; 2],
    });
    sample.at = Some(5);
    source.machine.sys.board.events[0] = sample;
    let mut live = live;
    assert_eq!(
        live.a2600_decode(&positional(&source), &mut live.state_scratch()),
        Err(StateError::InvalidScalar)
    );
    assert_eq!(positional(&live), before);
}

#[test]
fn a2600_attach_hosts_and_releases_the_right_jack_eeprom() {
    let rom = program(&[0x02]);
    let config = Config {
        eeprom_slot: true,
        ..Config::default()
    };
    let mut system = boot(config, &rom);
    assert!(system.a2600_eeprom_dirty().is_none());
    attach(&mut system, 0, 1, Controller::SaveKey);
    play(&mut system, 1);
    assert_eq!(system.a2600_controllers()[1], Controller::SaveKey);
    let mut master = Master {
        system: &mut system,
        cycle: 0,
        ddr: true,
    };
    master.address(0x20);
    assert!(master.send(0x42));
    master.stop();
    assert_eq!(system.a2600_eeprom_dirty().unwrap()[0x20], 0x42);

    // Unplugging releases the lines. The device no longer answers and the
    // key's contents stay with the durable image.
    attach(&mut system, 400 * CPU_TICKS, 1, Controller::Joystick);
    play(&mut system, 400 * CPU_TICKS + 1);
    let mut master = Master {
        system: &mut system,
        cycle: 500,
        ddr: true,
    };
    master.start();
    assert!(!master.send(0xa0), "no device, no ACK");
    master.stop();
    assert_eq!(system.a2600_eeprom_dirty().unwrap()[0x20], 0x42);
    let detached = file(&system);
    let mut reloaded = boot(config, &rom);
    reloaded
        .a2600_load_file(&detached, &mut reloaded.a2600_file_tools().unwrap())
        .unwrap();
    assert_eq!(reloaded.a2600_controllers()[1], Controller::Joystick);
    assert_eq!(reloaded.a2600_eeprom_dirty().unwrap()[0x20], 0x42);

    // Plugging it back in wakes a device on idle lines. It ACKs again and
    // sees no phantom START from the level the guest already presents.
    attach(&mut system, 900 * CPU_TICKS, 1, Controller::AtariVox);
    play(&mut system, 900 * CPU_TICKS + 1);
    let mut master = Master {
        system: &mut system,
        cycle: 1_000,
        ddr: true,
    };
    master.start();
    assert!(master.send(0xa0), "re-attached device ACKs");
    master.stop();
    let attached = file(&system);
    let mut reloaded = boot(config, &rom);
    reloaded
        .a2600_load_file(&attached, &mut reloaded.a2600_file_tools().unwrap())
        .unwrap();
    assert_eq!(reloaded.a2600_controllers()[1], Controller::AtariVox);
    assert_eq!(positional(&system), positional(&reloaded));
}

#[test]
fn a2600_controller_codes_round_trip() {
    for code in 0..=9 {
        assert_eq!(Controller::from_code(code).unwrap().code(), code);
    }
    assert_eq!(Controller::from_code(10), None);
}
