// SPDX-License-Identifier: MPL-2.0
//! Synthetic board fixtures drive the same RIOT/TIA bus path as the 6507.
extern crate std;

use super::{
    tests::{boot, file, play, positional, program, tamper},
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
    let mut access = system.access(&owner::KEY);
    let mut pass = access.begin_pass();
    let m = pass.machine_mut();
    let read = |m: &Machine, at| {
        [8, 9, 12].map(|reg| m.ports.tia_read(&m.tia, reg, 0xff, at, m.parameters.config))
    };
    assert_eq!(read(m, 1), [0x3f, 0x3f, 0xbf]);
    assert_eq!(read(m, 155 * COLOUR_TICKS)[0], 0x3f);
    assert_eq!(read(m, 156 * COLOUR_TICKS)[0], 0xbf);
    // Column two is also keyed high in this matrix. Use an idle row
    // configuration for the slower pull-up threshold.
    let idle = boot(with_devices(Controller::Keypad, Controller::Joystick), &rom);
    let idle = idle.machine();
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
        let mut access = system.access(&owner::KEY);
        let mut pass = access.begin_pass();
        let m = pass.machine_mut();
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
        m.ports.jacks[0].sample(
            A2600InputChange::from_input(Input::Paddles {
                port: 0,
                resistance: [65535; 2],
                fire: [false; 2],
            }),
            0xf,
        );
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
        tamper(self.system, |m| write(m, addr, value, at));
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
            tamper(&mut system, |m| write(m, 0x280, 12, 0));
            tamper(&mut system, |m| write(m, 0x281, 12, 0));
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
    tamper(&mut system, |m| write(m, 0x1ff8, 0, 0));
    tamper(&mut system, |m| write(m, 0x1000, !initial_ram, 0));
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
    tamper(&mut system, |m| write(m, 0x1400, 0x38, 0));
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
    let ram = system.machine().riot.ram.bytes();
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
    assert_eq!(&system.machine().riot.ram.bytes()[..4], &[3, 5, 6, 3]);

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
        &system.machine().riot.ram.bytes()[..5],
        &[0x30, 0x10, 0, 0x20, 0x30]
    );
    check_tier_b_roms(load);
}

fn pointer_rom(
    device: Controller,
    script: &[(u64, i16, i16, bool)],
    load: &impl Fn(&str) -> Vec<u8>,
) -> Vec<u8> {
    let rom = load("pointer.a26");
    let mut system = boot(with_devices(device, Controller::Joystick), &rom);
    for &(line, dx, dy, fire) in script {
        input(
            &mut system,
            line * LINE_TICKS + 1,
            Input::Pointer {
                port: 0,
                dx,
                dy,
                fire,
            },
        );
    }
    play(&mut system, 14 * LINE_TICKS);
    system.machine().riot.ram.bytes()[..12].to_vec()
}

fn check_tier_b_roms(load: &impl Fn(&str) -> Vec<u8>) {
    // Spec §8 items 37 to 40. Each sample is the left-jack pin nibble in the
    // high half and the pin-6 level in bit 0 (1 = released).
    let trackball = [
        (2, 1, 0, false),
        (3, 1, 0, false),
        (4, -1, 0, false),
        (5, -1, 0, false),
        (6, 0, 1, false),
        (7, 0, -1, false),
        (8, 0, 0, true),
        (9, 1, 0, true),
        (10, 0, 0, false),
    ];
    assert_eq!(
        pointer_rom(Controller::Trackball, &trackball, load),
        [
            0x41, 0x61, 0x41, 0x71, 0x51, 0x91, 0x51, 0x50, 0x60, 0x61, 0x61, 0x61
        ]
    );
    let mouse = [
        (2, 1, 0, false),
        (3, 1, 0, false),
        (4, 1, 0, false),
        (5, -1, 0, false),
        (6, 0, 1, false),
        (7, 0, 1, false),
        (8, -2, 0, false),
        (9, 0, -3, false),
        (10, 0, 0, true),
        (11, 0, 0, false),
    ];
    assert_eq!(
        pointer_rom(Controller::AtariMouse, &mouse, load),
        [
            0x01, 0x11, 0x31, 0x21, 0x31, 0x71, 0xf1, 0xc1, 0x81, 0x80, 0x81, 0x81
        ]
    );
    assert_eq!(
        pointer_rom(Controller::AmigaMouse, &mouse, load),
        [
            0x01, 0x81, 0xa1, 0x21, 0xa1, 0xe1, 0xf1, 0x51, 0x11, 0x10, 0x11, 0x11
        ]
    );

    // MindLink: with the power-on word 0x2A00 the first write presents bit 0.
    let rom = load("mindlink.a26");
    let mut system = boot(
        with_devices(Controller::MindLink, Controller::Joystick),
        &rom,
    );
    play(&mut system, 6_000 * CPU_TICKS);
    let mut expected = [0u8; 20];
    expected[0] = 0xc0;
    for bit in 0..16 {
        expected[bit + 1] = u8::from(0x2a00 >> bit & 1 != 0) << 7;
    }
    assert_eq!(&system.machine().riot.ram.bytes()[..20], &expected);
    // A host reload presents bit 0 at once; the word then runs out, no wrap.
    let mut system = boot(
        with_devices(Controller::MindLink, Controller::Joystick),
        &rom,
    );
    input(
        &mut system,
        0,
        Input::MindLink {
            port: 0,
            word: 0xa5c3,
        },
    );
    play(&mut system, 6_000 * CPU_TICKS);
    for (bit, slot) in expected.iter_mut().enumerate() {
        *slot = u8::from(bit < 16 && 0xa5c3_u16 >> bit & 1 != 0) << 7;
    }
    assert_eq!(&system.machine().riot.ram.bytes()[..20], &expected);

    check_compumate_rom(load);
}

fn check_compumate_rom(load: &impl Fn(&str) -> Vec<u8>) {
    // The column counter walks the matrix, row lines are active low,
    // Function reads high while pressed and Shift stays low.
    let rom = load("compumate.a26");
    let mut system = boot(
        with_devices(Controller::CompuMate, Controller::CompuMate),
        &rom,
    );
    for (column, row) in [(0, 0), (3, 1), (3, 3), (5, 2), (9, 3)] {
        input(
            &mut system,
            0,
            Input::CompuMateKey {
                column,
                row,
                down: true,
            },
        );
    }
    input(
        &mut system,
        0,
        Input::CompuMateModifiers {
            function: true,
            shift: false,
        },
    );
    play(&mut system, 6_000 * CPU_TICKS);
    let ram = system.machine().riot.ram.bytes();
    let mut swcha = [0x0c; 10];
    swcha[3] = 0x00;
    swcha[9] = 0x04;
    let mut triggers = [0xc0; 10];
    triggers[0] = 0x40;
    triggers[5] = 0x80;
    assert_eq!(&ram[0x00..0x0a], &swcha);
    assert_eq!(&ram[0x10..0x1a], &triggers);
    assert_eq!(&ram[0x20..0x24], &[0x80, 0x80, 0x80, 0x00]);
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
                system.machine().riot.ram.bytes()[0] & mask != 0,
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
            let ram = system.machine().riot.ram.bytes();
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
        let cold = system.machine().riot.ram.bytes()[0];
        input(&mut system, at, Input::PowerOn);
        play(&mut system, edge + 2);
        let expected = if at <= edge { cold } else { 0x42 };
        assert_eq!(system.machine().riot.ram.bytes()[0], expected);
        play(&mut system, edge + CPU_TICKS + 1);
        assert_eq!(system.machine().riot.ram.bytes()[0], cold);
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
    let ram = system.machine().riot.ram.bytes();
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
fn a2600_refuses_a_standard_without_a_console_profile() {
    let config = Config {
        standard: VideoStandard::PalM,
        ..Config::default()
    };
    assert!(matches!(
        System::a2600_power_on(config, program(&[0x02]).as_slice().into(), NonZeroU64::MIN),
        Err(PowerOnError::Standard(VideoStandard::PalM))
    ));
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
    tamper(&mut system, |m| {
        write(m, 0x280, 0, at);
        write(m, 0x281, 0x10, at);
    });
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
    tamper(&mut source, |m| m.board.events[0] = sample);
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
    for code in 0..=15 {
        assert_eq!(Controller::from_code(code).unwrap().code(), code);
    }
    assert_eq!(Controller::from_code(16), None);
}

fn left_pins(system: &System<A2600>) -> u8 {
    system.a2600_peek(0x280) >> 4
}

fn pointer(system: &mut System<A2600>, at: u64, dx: i16, dy: i16, fire: bool) {
    input(
        system,
        at,
        Input::Pointer {
            port: 0,
            dx,
            dy,
            fire,
        },
    );
    play(system, at + 1);
}

#[test]
fn a2600_trackball_latches_direction_and_toggles_phase_per_count() {
    let rom = program(&[0x02]);
    let mut system = boot(
        with_devices(Controller::Trackball, Controller::Joystick),
        &rom,
    );
    // Spec §8 item 37: (pin2, pin1) = (0, 0), (pin4, pin3) = (0, 1) at power-on.
    assert_eq!(left_pins(&system), 0b0100);
    let steps = [
        (1, 0, 0b0110),  // right: phase 1, direction right
        (1, 0, 0b0100),  // right: phase 0
        (-1, 0, 0b0111), // reversal: direction flips, the phase walks back
        (0, 1, 0b1011),  // down: pin 3 low, Y phase 1
        (0, -1, 0b0111), // up: pin 3 high again, Y phase 0
        (3, 0, 0b0100),  // three counts right from count 1: direction right, phase 0
        (0, 0, 0b0100),  // no motion keeps every line
    ];
    for (index, (dx, dy, pins)) in (1..).zip(steps) {
        pointer(&mut system, index * 10, dx, dy, false);
        assert_eq!(left_pins(&system), pins, "step {index}");
    }
    // Pin 6 is the only button, and the right jack is untouched.
    assert_ne!(system.a2600_peek(0x0c) & 0x80, 0);
    pointer(&mut system, 100, 0, 0, true);
    assert_eq!(system.a2600_peek(0x0c) & 0x80, 0);
    assert_eq!(system.a2600_peek(0x280) & 15, 15);
}

#[test]
fn a2600_mouse_encoders_walk_their_gray_sequences_in_both_directions() {
    let rom = program(&[0x02]);
    // (pin2, pin1) then (pin4, pin3) for the Atari mouse.
    let atari = [0b0000, 0b0001, 0b0011, 0b0010];
    // (pin4, pin2) then (pin3, pin1) for the Amiga mouse.
    let amiga = [0b0000, 0b1000, 0b1010, 0b0010];
    for (device, x_walk, y_pins) in [
        (Controller::AtariMouse, atari, [0, 0b01, 0b11, 0b10]),
        (Controller::AmigaMouse, amiga, [0, 0b10, 0b11, 0b01]),
    ] {
        let mut system = boot(with_devices(device, Controller::Joystick), &rom);
        assert_eq!(left_pins(&system), 0, "{device:?} powers on at count 0");
        let mut at = 0;
        for step in [1, 1, 1, 1, -1, -1, -1, -1, 5, -6] {
            at += 10;
            pointer(&mut system, at, step, 0, false);
        }
        // Net count: 0 forward-back, then +5 - 6 = -1 = 3.
        assert_eq!(left_pins(&system), x_walk[3], "{device:?} X");
        let mut system = boot(with_devices(device, Controller::Joystick), &rom);
        for (index, expected) in (1..).zip(y_pins) {
            let want = if device == Controller::AtariMouse {
                expected << 2
            } else {
                // Y rides pins 3 (high) and 1 (low).
                ((expected >> 1) << 2) | (expected & 1)
            };
            if index > 1 {
                pointer(&mut system, index * 10, 0, 1, false);
            }
            assert_eq!(left_pins(&system), want, "{device:?} Y count {}", index - 1);
        }
    }
}

#[test]
fn a2600_pointer_samples_need_a_pointer_in_the_jack() {
    let rom = program(&[0x02]);
    let mut system = boot(Config::default(), &rom);
    let sample = Input::Pointer {
        port: 0,
        dx: 1,
        dy: 0,
        fire: false,
    };
    assert_eq!(
        system.a2600_submit_input(Time::md(5), sample),
        Err(SubmitError::Invalid)
    );
    attach(&mut system, 5, 0, Controller::Trackball);
    input(&mut system, 6, sample);
    play(&mut system, 7);
    assert_eq!(left_pins(&system), 0b0110);
}

fn aim(port: u8, x: u16, y: u16, trigger: bool) -> Input {
    Input::Gun {
        port,
        x,
        y,
        offscreen: false,
        trigger,
    }
}

#[test]
fn a2600_light_gun_pulls_pin_6_28_clocks_after_its_aim_is_lit() {
    // VBLANK off, COLUBK $2E, jam. The second half turns the latch on first.
    for latch in [false, true] {
        let rom = program(&[
            0xa9,
            0,
            0x85,
            1,
            0xa9,
            if latch { 0x40 } else { 0 },
            0x85,
            1,
            0xa9,
            0x2e,
            0x85,
            9,
            0x02,
        ]);
        for port in [0, 1] {
            let mut system = boot(Config::default(), &rom);
            attach(&mut system, 5, port, Controller::LightGun);
            let mut plugged = [Controller::Joystick; 2];
            plugged[usize::from(port)] = Controller::LightGun;
            let line = 10 * LINE_TICKS;
            play(&mut system, line);
            assert_eq!(system.a2600_controllers(), plugged);
            let pin = |system: &System<A2600>| {
                let other = system.a2600_peek(0x0d - u16::from(port)) & 0x80;
                assert_eq!(other, 0x80, "the other jack keeps its level");
                system.a2600_peek(0x0c + u16::from(port)) & 0x80 != 0
            };
            assert!(pin(&system), "an aim off screen sees no light");
            let raster = system.machine().tia.timing.raster();
            input(&mut system, line, aim(port, 80, raster + 1, false));
            // The disc spans columns 73 to 87 of the aim line, clocks 141 to
            // 155, and the sensor answers 28 clocks later.
            let line = line + LINE_TICKS;
            play(&mut system, line + 169 * COLOUR_TICKS);
            assert_eq!(pin(&system), !latch, "the lines above lit a latched pin");
            play(&mut system, line + 169 * COLOUR_TICKS + 1);
            assert!(!pin(&system));
            play(&mut system, line + 184 * COLOUR_TICKS);
            assert!(!pin(&system));
            play(&mut system, line + 184 * COLOUR_TICKS + 1);
            assert_eq!(pin(&system), !latch);
        }
    }
}

#[test]
fn a2600_latch_closed_on_the_clock_a_light_pulse_ends_reads_high() {
    let config = with_devices(Controller::LightGun, Controller::Joystick);
    let lit = PixelCode(0x2e >> 1);
    // The pulse of an aim at column 80 is low in clocks 169 to 183.
    for (closes, high) in [(183, 0), (184, 1)] {
        let mut ports = Ports::new(config, None);
        // The latches are low at power-on until a write opens them.
        ports.vblank(config, 0xff, 0, 0);
        ports.guns[0].as_mut().unwrap().input(80, 100, false, false);
        for x in 0..=closes {
            let seen = ports.guns[0].as_mut().unwrap().colour_clock(x, 100, lit);
            let blank = if x == closes { 0x40 } else { 0 };
            if x == closes {
                ports.vblank(config, 0xff, u64::from(x) * COLOUR_TICKS, blank);
            }
            ports.publish_guns(3 & !u8::from(seen), blank);
        }
        assert_eq!(ports.pins.triggers.levels(0x40), 2 | high, "{closes}");
    }
}

#[test]
fn a2600_light_gun_trigger_drives_pin_1_high() {
    let rom = program(&[0x02]);
    let mut system = boot(
        with_devices(Controller::LightGun, Controller::Joystick),
        &rom,
    );
    let sample = aim(0, 80, 90, true);
    assert_eq!(left_pins(&system), 0b1110);
    input(&mut system, 10, sample);
    play(&mut system, 11);
    assert_eq!(left_pins(&system), 0b1111);
    assert_eq!(system.a2600_peek(0x280) & 15, 15);
    // Turning the console off and on keeps what the hand holds.
    input(&mut system, 20, Input::PowerOn);
    play(&mut system, 20 + CPU_TICKS);
    assert_eq!(left_pins(&system), 0b1111);
    // A swap takes the gun away, and its samples are refused after that.
    attach(&mut system, 3_000, 0, Controller::Joystick);
    assert_eq!(
        system.a2600_submit_input(Time::md(3_001), sample),
        Err(SubmitError::Invalid)
    );
    play(&mut system, 3_001);
    assert_eq!(system.a2600_controllers(), [Controller::Joystick; 2]);
    assert_eq!(left_pins(&system), 0b1111);
    // An off-screen sample carries no place.
    attach(&mut system, 3_010, 0, Controller::LightGun);
    let nowhere = Input::Gun {
        port: 0,
        x: 1,
        y: 0,
        offscreen: true,
        trigger: false,
    };
    assert_eq!(
        system.a2600_submit_input(Time::md(3_011), nowhere),
        Err(SubmitError::Invalid)
    );
}

#[test]
fn a2600_refuses_a_state_with_a_gun_and_a_stick_in_one_jack() {
    let rom = program(&[0x02]);
    let config = with_devices(Controller::LightGun, Controller::Joystick);
    let mut source = boot(config, &rom);
    tamper(&mut source, |m| {
        m.ports.jacks[0] = Jack::cold(Controller::Joystick);
    });
    let mut live = boot(config, &rom);
    assert_eq!(
        live.a2600_decode(&positional(&source), &mut live.state_scratch()),
        Err(StateError::InvalidScalar)
    );
}

#[test]
fn a2600_mindlink_presents_one_word_bit_per_swcha_write() {
    let rom = program(&[0x02]);
    let mut system = boot(
        with_devices(Controller::MindLink, Controller::Joystick),
        &rom,
    );
    // Before any word is presented every pin rests high.
    assert_eq!(left_pins(&system), 0b1111);
    // The host reloads 0x8001: bit 0 is presented immediately.
    input(
        &mut system,
        10,
        Input::MindLink {
            port: 0,
            word: 0x8001,
        },
    );
    play(&mut system, 11);
    assert_eq!(left_pins(&system), 0b1011, "pin 3 low, pin 4 = bit 0");
    let cut = system.cut();
    let mut access = system.access(&owner::KEY);
    let mut pass = access.begin_pass();
    let machine = pass.machine_mut();
    // Pin 1 as an input is effectively high, so writes step the word.
    let mut seen = alloc::vec::Vec::new();
    for at in 0..17 {
        write(machine, 0x280, 0x00, 20 + at);
        seen.push(machine.ports.digital() >> 7);
    }
    // Bits 1..14 are zero, bit 15 is one, bit 16 and beyond read zero.
    assert_eq!(seen, [0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 1, 0, 0]);
    // Driving pin 1 low blocks the step; a reload restarts the word.
    write(machine, 0x281, 0x10, 40);
    write(machine, 0x280, 0x00, 41);
    for at in 0..20 {
        write(machine, 0x280, 0x00, 50 + at);
    }
    assert_eq!(machine.ports.digital() >> 7, 0, "blocked by pin 1 low");
    write(machine, 0x280, 0x10, 80);
    assert_eq!(machine.ports.digital() >> 7, 0, "position stays exhausted");
    pass.commit(cut);
    input(
        &mut system,
        100,
        Input::MindLink {
            port: 0,
            word: 0x0001,
        },
    );
    play(&mut system, 101);
    assert_eq!(left_pins(&system), 0b1011);
}

#[test]
fn a2600_compumate_counter_resets_with_d5_and_advances_on_d6_edges() {
    let rom = program(&[0x02]);
    let mut system = boot(
        with_devices(Controller::CompuMate, Controller::CompuMate),
        &rom,
    );
    assert_eq!(
        system.a2600_controllers(),
        [Controller::CompuMate; 2],
        "the keyboard fills both jacks"
    );
    // Column 2 and column 9 each carry row 1.
    for column in [2, 9] {
        input(
            &mut system,
            0,
            Input::CompuMateKey {
                column,
                row: 1,
                down: true,
            },
        );
    }
    play(&mut system, 1);
    let row1 = |system: &System<A2600>| system.a2600_peek(0x280) & 4 == 0;
    let cut = system.cut();
    let mut access = system.access(&owner::KEY);
    let mut pass = access.begin_pass();
    let machine = pass.machine_mut();
    let mut at = 10;
    let mut pulse = |machine: &mut Machine, value: u8| {
        at += 1;
        write(machine, 0x280, value, at);
    };
    write(machine, 0x281, 0x70, 5);
    pulse(machine, 0x20); // reset
    pulse(machine, 0x00);
    let mut columns = alloc::vec::Vec::new();
    for _ in 0..12 {
        columns.push(machine.ports.digital() & 4 == 0);
        pulse(machine, 0x40);
        pulse(machine, 0x00);
    }
    // Columns 2 and 9 show the key; the counter wraps after column 9.
    assert_eq!(
        columns,
        [
            false, false, true, false, false, false, false, false, false, true, false, false
        ]
    );
    // Reset wins over a simultaneous clock, and D6 held high does not repeat.
    pulse(machine, 0x60);
    assert!(machine.ports.digital() & 4 != 0, "reset left column 0");
    pulse(machine, 0x20);
    pulse(machine, 0x40);
    pulse(machine, 0x40);
    pulse(machine, 0x40);
    pulse(machine, 0x00);
    pulse(machine, 0x40);
    // 0x40 once from 0x00 -> column 1, then one more rising edge -> column 2.
    pass.commit(cut);
    assert!(row1(&system));
}

#[test]
fn a2600_compumate_fills_both_jacks_and_leaves_with_either() {
    let rom = program(&[0x02]);
    let mut system = boot(Config::default(), &rom);
    attach(&mut system, 1, 1, Controller::CompuMate);
    play(&mut system, 2);
    assert_eq!(system.a2600_controllers(), [Controller::CompuMate; 2]);
    // Key and modifier events are admitted only while the keyboard is in.
    let key = Input::CompuMateKey {
        column: 9,
        row: 3,
        down: true,
    };
    assert_eq!(system.a2600_submit_input(Time::md(3), key), Ok(()));
    let bad = Input::CompuMateKey {
        column: 10,
        row: 0,
        down: true,
    };
    assert_eq!(
        system.a2600_submit_input(Time::md(3), bad),
        Err(SubmitError::Invalid)
    );
    // A joystick replacing it on one port frees the other port too, and the
    // queued key is then refused.
    assert_eq!(
        system.a2600_submit_input(
            Time::md(2),
            Input::Attach {
                port: 0,
                controller: Controller::Joystick
            }
        ),
        Err(SubmitError::Invalid),
        "the queued key at tick 3 would lose its keyboard"
    );
    attach(&mut system, 4, 0, Controller::Joystick);
    play(&mut system, 5);
    assert_eq!(
        system.a2600_controllers(),
        [Controller::Joystick, Controller::Disconnected]
    );
    // One keyboard jack alone is not a console configuration.
    for controllers in [
        [Controller::CompuMate, Controller::Joystick],
        [Controller::Joystick, Controller::CompuMate],
    ] {
        assert!(matches!(
            System::a2600_power_on(
                with_devices(controllers[0], controllers[1]),
                rom.clone().into(),
                core::num::NonZeroU64::MIN
            ),
            Err(PowerOnError::PortConfiguration)
        ));
    }
}

#[test]
fn a2600_compumate_analog_lines_follow_function_and_shift() {
    let rom = program(&[0x02]);
    let mut system = boot(
        with_devices(Controller::CompuMate, Controller::CompuMate),
        &rom,
    );
    input(
        &mut system,
        0,
        Input::CompuMateModifiers {
            function: true,
            shift: true,
        },
    );
    // 400 line times charge every RC node through its pull.
    play(&mut system, 400 * LINE_TICKS);
    let high = |system: &System<A2600>, input| system.a2600_peek(input) & 0x80 != 0;
    assert!([8, 9, 10, 11].iter().all(|&input| high(&system, input)));
    input(
        &mut system,
        400 * LINE_TICKS + 1,
        Input::CompuMateModifiers {
            function: false,
            shift: false,
        },
    );
    play(&mut system, 800 * LINE_TICKS);
    assert!(!high(&system, 8) && high(&system, 9) && high(&system, 10) && !high(&system, 11));
}

#[test]
fn a2600_tier_b_state_round_trips_through_file_and_positional() {
    let rom = program(&[0x02]);
    for (config, setup) in [
        (
            with_devices(Controller::Trackball, Controller::AmigaMouse),
            alloc::vec![
                Input::Pointer {
                    port: 0,
                    dx: -3,
                    dy: 2,
                    fire: true
                },
                Input::Pointer {
                    port: 1,
                    dx: 2,
                    dy: 1,
                    fire: false
                },
            ],
        ),
        (
            with_devices(Controller::LightGun, Controller::LightGun),
            alloc::vec![aim(0, 12, 34, true), aim(1, 159, 200, false)],
        ),
        (
            with_devices(Controller::MindLink, Controller::AtariMouse),
            alloc::vec![
                Input::MindLink {
                    port: 0,
                    word: 0x1234
                },
                Input::Pointer {
                    port: 1,
                    dx: 1,
                    dy: 1,
                    fire: true
                },
            ],
        ),
        (
            with_devices(Controller::CompuMate, Controller::CompuMate),
            alloc::vec![
                Input::CompuMateKey {
                    column: 7,
                    row: 2,
                    down: true
                },
                Input::CompuMateKey {
                    column: 8,
                    row: 0,
                    down: true
                },
                Input::CompuMateModifiers {
                    function: false,
                    shift: true
                },
            ],
        ),
    ] {
        let mut system = boot(config, &rom);
        for event in setup {
            input(&mut system, 20, event);
        }
        play(&mut system, 21);
        tamper(&mut system, |m| write(m, 0x281, 0x70, 22));
        tamper(&mut system, |m| write(m, 0x280, 0x00, 23));
        tamper(&mut system, |m| write(m, 0x280, 0x40, 24));
        let saved = file(&system);
        let image = positional(&system);
        let mut restored = boot(config, &rom);
        restored
            .a2600_load_file(&saved, &mut restored.a2600_file_tools().unwrap())
            .unwrap();
        assert_eq!(positional(&restored), image);
        let mut decoded = boot(config, &rom);
        decoded
            .a2600_decode(&image, &mut decoded.state_scratch())
            .unwrap();
        assert_eq!(positional(&decoded), image);
        assert_eq!(restored.a2600_peek(0x280), system.a2600_peek(0x280));
    }
}
