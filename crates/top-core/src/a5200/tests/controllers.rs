// SPDX-License-Identifier: MPL-2.0
//! Controller wiring through the board: the POKEY pins, the pot drive and
//! the GTIA triggers. Expected values follow from the POKEY header's scan
//! phases and charge model, and from the board notes.

use super::*;

/// Keypad levels, in the guest input's bit order.
const KEY_5: u16 = 1 << 5;
const KEY_9: u16 = 1 << 10;

const fn pad(port: u8) -> Controller {
    Controller {
        port,
        axes: [128; 2],
        keys: 0,
        lower_fire: false,
        upper_fire: false,
    }
}

fn send(sys: &mut System<A5200>, at: u64, input: Input) {
    sys.a5200_input(Some(Time::md(at)), input).unwrap();
}

/// A register write at the current cut.
fn poke(sys: &mut System<A5200>, address: u16, value: u8) {
    sys.machine.sys.bus_write(address, value);
}

/// The edge that scans keypad `code`, with the scan enabled at power-on.
/// Codes 0 to 63 fall one per line, and later passes add 64 lines.
fn tap(code: u16) -> u64 {
    e(code, 80)
}

fn trig(sys: &System<A5200>) -> [u8; 4] {
    [0, 1, 2, 3].map(|port| sys.a5200_peek(0xc010 + port))
}

fn kbcode(sys: &System<A5200>) -> u8 {
    sys.a5200_peek(0xe809)
}

/// The Shift and key-down bits of `SKSTAT`, both active low.
fn skstat(sys: &System<A5200>) -> u8 {
    sys.a5200_peek(0xe80f) & 0x0c
}

/// The BREAK and key bits of `IRQST`, both active low.
fn irqst(sys: &System<A5200>) -> u8 {
    sys.a5200_peek(0xe80e) & 0xc0
}

fn ack_keys(sys: &mut System<A5200>) {
    poke(sys, 0xe80e, 0);
    poke(sys, 0xe80e, 0xc0);
}

#[test]
fn a5200_port_switch_with_buttons_and_key_held() {
    let mut sys = boot(Config::default());
    let held = Controller {
        keys: KEY_5,
        lower_fire: true,
        upper_fire: true,
        ..pad(0)
    };
    send(&mut sys, 0, Input::Controller(held));
    let other = Controller {
        keys: KEY_9,
        ..pad(1)
    };
    send(&mut sys, 0, Input::Controller(other));
    ack_keys(&mut sys);
    poke(&mut sys, 0xe80f, 0x02); // scan without debounce
    poke(&mut sys, 0xc01f, 0);

    // Jack 1. Key 5 is scan codes $14/$15 and $34/$35.
    run(&mut sys, tap(0x15) + 1);
    assert_eq!(trig(&sys), [0, 1, 1, 1]);
    assert_eq!(kbcode(&sys), 0xd5); // upper fire reads as Control and Shift
    assert_eq!(skstat(&sys), 0);
    assert_eq!(irqst(&sys), 0x80);
    run(&mut sys, tap(0x30) + 1);
    assert_eq!(irqst(&sys), 0); // upper fire reaches BREAK
    run(&mut sys, tap(0x35) + 1);
    assert_eq!(kbcode(&sys), 0xf5);

    // Jack 2 while everything on jack 1 stays held. Key 9 is $0A/$0B.
    run(&mut sys, g(64, 0));
    ack_keys(&mut sys);
    poke(&mut sys, 0xc01f, 1);
    run(&mut sys, tap(64 + 0x0b) + 1);
    assert_eq!(trig(&sys), [0, 1, 1, 1]); // the lower button is not selected
    assert_eq!(kbcode(&sys), 0x4b); // Shift stays latched until $10
    assert_eq!(skstat(&sys), 0);
    assert_eq!(irqst(&sys), 0x80);
    run(&mut sys, tap(64 + 0x15) + 1);
    assert_eq!(kbcode(&sys), 0x4b);
    assert_eq!(skstat(&sys), 0x0c);
    run(&mut sys, tap(64 + 0x30) + 1);
    assert_eq!(kbcode(&sys), 0x2b);
    assert_eq!(irqst(&sys) & 0x80, 0x80);

    // Back on jack 1, the held button is a new BREAK edge.
    run(&mut sys, g(128, 0));
    ack_keys(&mut sys);
    poke(&mut sys, 0xc01f, 0);
    run(&mut sys, tap(128 + 0x15) + 1);
    assert_eq!(trig(&sys), [0, 1, 1, 1]);
    assert_eq!(kbcode(&sys), 0xd5);
    assert_eq!(skstat(&sys), 0);
    assert_eq!(irqst(&sys), 0x80);
    run(&mut sys, tap(128 + 0x30) + 1);
    assert_eq!(irqst(&sys) & 0x80, 0);
}

/// ADR-0036 §3, "Key scan vs host input and CPU CONSOL write".
#[test]
fn a5200_key_scan_against_host_input_and_consol_write() {
    let held = Input::Controller(Controller {
        keys: KEY_5,
        ..pad(0)
    });
    for (at, accepted) in [
        (tap(0x14) - 1, true),
        (tap(0x14), true),
        (tap(0x14) + 1, false),
    ] {
        let mut sys = boot(Config::default());
        poke(&mut sys, 0xe80f, 0x02);
        send(&mut sys, at, held);
        run(&mut sys, tap(0x15) + 1);
        assert_eq!(kbcode(&sys), if accepted { 0x15 } else { 0 }, "host {at}");
    }
    // A CPU write moves the selector after the sample of its own slot.
    for (cycle, accepted) in [(79, false), (80, true), (81, true)] {
        let mut sys = boot(Config::default());
        poke(&mut sys, 0xe80f, 0x02);
        send(&mut sys, 0, held);
        run(&mut sys, g(0x15, cycle));
        assert!(
            sys.machine
                .sys
                .dram
                .fill(usize::from(RAM_CODE + 3), 8, 0xea)
        );
        arm_store(&mut sys, 0xc01f, 1);
        run(&mut sys, e(0x15, 81) + 1);
        assert_eq!(sys.machine.sys.board.consol, Some(1));
        assert_eq!(kbcode(&sys), if accepted { 0x15 } else { 0 }, "c{cycle}");
    }
}

/// Jack 1 powered, with a slow scan started before the first input clock.
fn scanning(axes: [u8; 2]) -> System<A5200> {
    let mut sys = boot(Config::default());
    send(
        &mut sys,
        0,
        Input::Controller(Controller { axes, ..pad(0) }),
    );
    run(&mut sys, 1);
    poke(&mut sys, 0xe80f, 0x03);
    poke(&mut sys, 0xc01f, 4);
    poke(&mut sys, 0xe80b, 0);
    sys
}

/// Charge per input clock that latches `count`.
fn rate(count: u64) -> u64 {
    (1 << 30) / (114 * count)
}

fn charge(sys: &System<A5200>, line: usize) -> u64 {
    u64::from(sys.machine.sys.pokey.pot_state()[line].charge)
}

#[test]
fn a5200_pot_drive_splits_the_input_clock_at_the_input() {
    let axes = |x| {
        Input::Controller(Controller {
            axes: [x, 128],
            ..pad(0)
        })
    };
    let (near, middle, far) = (rate(1), rate(114), rate(227));
    for after in [1, 45, 89, 90] {
        let mut sys = scanning([128; 2]);
        run(&mut sys, e(0, 10) + 1);
        assert_eq!(charge(&sys, 0), 11 * middle);
        send(&mut sys, e(0, 10) + after, axes(255));
        run(&mut sys, e(0, 11) + 1);
        // At the clock edge itself the old drive still covers the step.
        let step = (middle * after + far * (90 - after)) / 90;
        assert_eq!(charge(&sys, 0), 11 * middle + step, "+{after}");
        assert_eq!(charge(&sys, 1), 12 * middle);
        run(&mut sys, e(0, 12) + 1);
        assert_eq!(charge(&sys, 0), 11 * middle + step + far, "+{after}");
    }
    // Two changes inside one input clock.
    let mut sys = scanning([128; 2]);
    run(&mut sys, e(0, 10) + 1);
    send(&mut sys, e(0, 10) + 30, axes(255));
    send(&mut sys, e(0, 10) + 60, axes(0));
    run(&mut sys, e(0, 11) + 1);
    assert_eq!(
        charge(&sys, 0),
        11 * middle + (middle * 30 + far * 30 + near * 30) / 90
    );
}

/// ADR-0036 §3, "Pot crossing vs POTGO and pot-drive changes". One count
/// crosses on the 115th input clock, which is `e(1, 0)`.
#[test]
fn a5200_pot_crossing_against_potgo_and_supply_writes() {
    let store = |line, cycle, address| {
        let mut sys = scanning([0; 2]);
        run(&mut sys, g(line, cycle));
        assert!(
            sys.machine
                .sys
                .dram
                .fill(usize::from(RAM_CODE + 3), 8, 0xea)
        );
        arm_store(&mut sys, address, 0);
        run(&mut sys, e(1, 3) + 1);
        sys
    };
    for (line, cycle, clocks) in [(0, 113, 114), (1, 0, 115), (1, 1, 116)] {
        let sys = store(line, cycle, 0xc01f); // supply off
        assert_eq!(charge(&sys, 0), clocks * rate(1), "c{cycle}");
        assert_eq!(sys.a5200_peek(0xe808) & 1, u8::from(clocks < 115));
        if clocks >= 115 {
            assert_eq!(sys.a5200_peek(0xe800), 1);
        }
    }
    for (line, cycle, latched) in [(0, 113, 0), (1, 0, 1), (1, 1, 1)] {
        let sys = store(line, cycle, 0xe80b); // POTGO
        assert_eq!(sys.a5200_peek(0xe800), latched, "c{cycle}");
        assert_eq!(sys.a5200_peek(0xe808) & 1, 0);
    }
}

fn pots(sys: &System<A5200>) -> [u8; 8] {
    [0, 1, 2, 3, 4, 5, 6, 7].map(|line| sys.a5200_peek(0xe800 + line))
}

#[test]
fn a5200_pot_counts_supply_and_disconnected_timeouts() {
    let config = Config {
        jacks: [
            Device::Cx52,
            Device::Disconnected,
            Device::Cx52,
            Device::Cx52,
        ],
        ..Config::default()
    };
    let start = |skctl, consol| {
        let mut sys = boot(config);
        let stick = Controller {
            axes: [0, 255],
            ..pad(0)
        };
        send(&mut sys, 0, Input::Controller(stick));
        assert_eq!(
            sys.a5200_input(Some(Time::md(0)), Input::Controller(pad(1))),
            Err(Error::ControllerPort)
        );
        run(&mut sys, 1);
        poke(&mut sys, 0xe80f, skctl);
        poke(&mut sys, 0xc01f, consol);
        poke(&mut sys, 0xe80b, 0);
        sys
    };
    let mut sys = start(0x03, 4);
    run(&mut sys, e(100, 0) + 1);
    assert_eq!(sys.a5200_peek(0xe808) & 0x0c, 0x0c);
    run(&mut sys, e(232, 0) + 1);
    assert_eq!(pots(&sys), [1, 227, 228, 228, 114, 114, 114, 114]);
    assert_eq!(sys.a5200_peek(0xe808), 0);

    let mut off = start(0x03, 0);
    run(&mut off, e(232, 0) + 1);
    assert_eq!(pots(&off), [228; 8]);

    let mut fast = start(0x07, 4);
    run(&mut fast, e(3, 0) + 1);
    assert_eq!(pots(&fast)[2..4], [229, 229]);
    assert_eq!(fast.a5200_peek(0xe808), 0);
}

#[test]
fn a5200_trackball_motion_calibration_and_buttons() {
    let config = Config {
        jacks: [Device::Trackball, Device::Cx52, Device::Cx52, Device::Cx52],
        ..Config::default()
    };
    for (delta, consol, expected) in [
        ([10, -20], 0, [114, 114, 228, 228]),
        ([0, 0], 4, [114, 114, 114, 114]),
        ([10, -20], 4, [124, 94, 114, 114]),
        ([1000, -1000], 4, [189, 38, 114, 114]),
    ] {
        let mut sys = boot(config);
        send(&mut sys, 0, Input::Trackball { port: 0, delta });
        // Buttons and keys arrive apart from motion. Axes are ignored.
        let buttons = Controller {
            axes: [0; 2],
            keys: KEY_5,
            lower_fire: true,
            ..pad(0)
        };
        send(&mut sys, 0, Input::Controller(buttons));
        assert_eq!(
            sys.a5200_input(Some(Time::md(0)), Input::Trackball { port: 1, delta }),
            Err(Error::ControllerPort)
        );
        run(&mut sys, 1);
        poke(&mut sys, 0xe80f, 0x03);
        poke(&mut sys, 0xc01f, consol);
        poke(&mut sys, 0xe80b, 0);
        run(&mut sys, e(232, 0) + 1);
        assert_eq!(pots(&sys)[..4], expected, "{delta:?} consol {consol}");
        assert_eq!(trig(&sys), [0, 1, 1, 1]);
        assert_eq!(sys.machine.sys.board.pads[0].keys, KEY_5);
    }
}

#[test]
fn a5200_four_and_two_port_wiring() {
    let mut four = boot(Config::default());
    for port in 0..4 {
        let lower = Controller {
            lower_fire: true,
            ..pad(port)
        };
        send(&mut four, 0, Input::Controller(lower));
    }
    run(&mut four, 1);
    assert_eq!(trig(&four), [0; 4]);

    let config = Config {
        model: Model::UniversalTwoPort,
        ..Config::default()
    };
    // CONSOL bit 1 is unused with two jacks.
    for (consol, expected) in [(0, 0x15), (1, 0x0b), (2, 0x15), (3, 0x0b)] {
        let mut sys = boot(config);
        for port in [2, 3] {
            assert_eq!(
                sys.a5200_input(Some(Time::md(0)), Input::Controller(pad(port))),
                Err(Error::ControllerPort)
            );
        }
        let first = Controller {
            keys: KEY_5,
            lower_fire: true,
            ..pad(0)
        };
        send(&mut sys, 0, Input::Controller(first));
        let second = Controller {
            keys: KEY_9,
            ..pad(1)
        };
        send(&mut sys, 0, Input::Controller(second));
        poke(&mut sys, 0xe80f, 0x02);
        poke(&mut sys, 0xc01f, consol);
        run(&mut sys, tap(0x15) + 1);
        assert_eq!(kbcode(&sys), expected, "consol {consol}");
        assert_eq!(trig(&sys), [0, 1, 1, 1]);
    }
}

#[test]
fn a5200_pot_and_key_transitions_survive_split_and_restore() {
    let config = Config {
        jacks: [Device::Cx52, Device::Trackball, Device::Cx52, Device::Cx52],
        ..Config::default()
    };
    let setup = || {
        let mut sys = boot(config);
        ack_keys(&mut sys);
        poke(&mut sys, 0xe80f, 0x02);
        poke(&mut sys, 0xc01f, 4);
        poke(&mut sys, 0xe80b, 0);
        let pressed = Controller {
            axes: [40, 200],
            keys: KEY_5,
            upper_fire: true,
            ..pad(0)
        };
        send(&mut sys, e(3, 7) + 30, Input::Controller(pressed));
        let motion = Input::Trackball {
            port: 1,
            delta: [25, -25],
        };
        send(&mut sys, e(3, 7) + 60, motion);
        let moved = Controller {
            axes: [0, 255],
            ..pad(0)
        };
        send(&mut sys, e(90, 3) + 17, Input::Controller(moved));
        sys
    };
    let end = e(240, 0);
    let mut continuous = setup();
    run(&mut continuous, end);
    let expected = hash(&mut continuous);
    for cut in [
        e(3, 7) + 31,
        e(3, 7) + 61,
        e(3, 8),
        e(3, 8) + 1,
        tap(0x15),
        tap(0x15) + 1,
        e(90, 3) + 18,
        e(115, 0) + 1,
    ] {
        let mut split = setup();
        run(&mut split, cut);
        let mut saved = split.slot();
        split.save(&mut saved).unwrap();
        let mut scratch = split.state_scratch();
        let mut portable = vec![0; split.a5200_positional_len()];
        split.a5200_encode(&mut portable, &mut scratch).unwrap();
        let mut tools = split.a5200_file_tools().unwrap();
        let mut file = vec![0; tools.bound];
        let len = split.a5200_save_file(&mut file, &mut tools).unwrap();
        run(&mut split, end);
        assert_eq!(hash(&mut split), expected, "split at {cut}");
        split.load(&mut saved).unwrap();
        run(&mut split, end);
        assert_eq!(hash(&mut split), expected, "slot at {cut}");
        let mut restored = boot(config);
        restored.a5200_decode(&portable, &mut scratch).unwrap();
        run(&mut restored, end);
        assert_eq!(hash(&mut restored), expected, "positional at {cut}");
        restored.a5200_load_file(&file[..len], &mut tools).unwrap();
        run(&mut restored, end);
        assert_eq!(hash(&mut restored), expected, "file at {cut}");
        // The devices are part of the identity.
        let mut wrong = boot(Config::default());
        assert_eq!(
            wrong.a5200_decode(&portable, &mut scratch),
            Err(StateError::Identity)
        );
    }
}

/// Jack 1 powered and scanned once, after one controller report.
fn scanned(config: Config, input: Controller) -> System<A5200> {
    let mut sys = boot(config);
    send(&mut sys, 0, Input::Controller(input));
    run(&mut sys, 1);
    poke(&mut sys, 0xe80f, 0x03);
    poke(&mut sys, 0xc01f, 4);
    poke(&mut sys, 0xe80b, 0);
    run(&mut sys, e(232, 0) + 1);
    sys
}

fn plugged(device: Device) -> Config {
    let mut config = Config::default();
    config.jacks[0] = device;
    config
}

#[test]
fn a5200_adapter_profiles_present_the_stick_signals() {
    for device in [Device::Cx52, Device::Wico, Device::Masterplay] {
        for (axes, counts) in [([0, 255], [1, 227]), ([255, 128], [227, 114])] {
            let input = Controller {
                axes,
                lower_fire: true,
                ..pad(0)
            };
            let sys = scanned(plugged(device), input);
            assert_eq!(pots(&sys)[..2], counts, "{device:?} {axes:?}");
            assert_eq!(trig(&sys), [0, 1, 1, 1]);
        }
    }
    // Only the analog devices have positions between the ends and the centre.
    let between = Controller {
        axes: [128, 64],
        ..pad(0)
    };
    let mut wico = boot(plugged(Device::Wico));
    send(&mut wico, 0, Input::Controller(between));
    let mut masterplay = boot(plugged(Device::Masterplay));
    for axes in [[128, 64], [1, 128], [254, 128]] {
        assert_eq!(
            masterplay.a5200_input(
                Some(Time::md(0)),
                Input::Controller(Controller { axes, ..pad(0) })
            ),
            Err(Error::ControllerPort)
        );
    }
    assert_eq!(
        masterplay.a5200_input(
            Some(Time::md(0)),
            Input::Trackball {
                port: 0,
                delta: [1, 1]
            }
        ),
        Err(Error::ControllerPort)
    );
}

#[test]
fn a5200_adapter_profile_is_part_of_the_identity() {
    let devices = [Device::Cx52, Device::Wico, Device::Masterplay];
    let fingerprints = devices.map(|device| boot(plugged(device)).a5200_fingerprint());
    assert_ne!(fingerprints[0], fingerprints[1]);
    assert_ne!(fingerprints[0], fingerprints[2]);
    assert_ne!(fingerprints[1], fingerprints[2]);

    let mut wico = boot(plugged(Device::Wico));
    let mut tools = wico.a5200_file_tools().unwrap();
    let mut file = vec![0; tools.bound];
    let len = wico.a5200_save_file(&mut file, &mut tools).unwrap();
    wico.a5200_load_file(&file[..len], &mut tools).unwrap();
    for other in [Device::Cx52, Device::Masterplay] {
        let mut sys = boot(plugged(other));
        assert!(sys.a5200_load_file(&file[..len], &mut tools).is_err());
    }
}

/// The dual-controller holder: two stock controllers in jacks 1 and 2.
#[test]
fn a5200_two_sticks_drive_jacks_one_and_two() {
    for model in [Model::UniversalFourPort, Model::UniversalTwoPort] {
        let mut sys = boot(Config {
            model,
            ..Config::default()
        });
        for (port, axes) in [(0, [0, 128]), (1, [128, 255])] {
            send(
                &mut sys,
                0,
                Input::Controller(Controller { axes, ..pad(port) }),
            );
        }
        run(&mut sys, 1);
        poke(&mut sys, 0xe80f, 0x03);
        poke(&mut sys, 0xc01f, 4);
        poke(&mut sys, 0xe80b, 0);
        run(&mut sys, e(232, 0) + 1);
        assert_eq!(pots(&sys)[..4], [1, 114, 114, 227], "{model:?}");
    }
}
