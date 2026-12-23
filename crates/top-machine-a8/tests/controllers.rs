// SPDX-License-Identifier: MPL-2.0
//! Atari XEGS joysticks and paddles, read by a project-authored program.

use core::num::NonZeroU64;

use top_core::{Play, RunOutcome, System};
use top_machine_a8::{
    A8, A8Ext, Config, ControllerChange, ControllerInput, ControllerKind, Direction, InputError,
    Joystick, Machine, Paddle, RomImages,
};
use top_state::Slot;
use top_time::Time;

/// PORTA, TRIG0 and TRIG1 as the program last read them.
const PORTA: u16 = 0x0084;
const TRIG0: u16 = 0x0085;
const TRIG1: u16 = 0x0086;
/// POT0–3 of the last finished scan.
const POTS: u16 = 0x0080;
/// POTGO strobes so far.
const SCANS: u16 = 0x0087;
/// Longer than the program's longest gap between two port reads, which is its
/// discharge delay.
const STEP: u64 = 100_000;
/// One NTSC line, which is one slow pot count.
const LINE: u64 = 114 * 90;
/// Past the end of the first scan and before the end of the second.
const FIRST_SCAN: u64 = 2_500_000;

use Direction::{Down, Left, Right, Up};

/// Set PORTA up, leave POKEY's initialization and then loop: copy the port
/// and triggers, and after each pot scan copy POT0–3 and start the next.
fn program(ddra: u8, ora: u8) -> RomImages {
    let mut code = vec![0x78]; // SEI
    for (address, value) in [
        (0xd302_u16, 0x00),
        (0xd300, ddra),
        (0xd302, 0x04),
        (0xd300, ora),
        (0xd20f, 0x03),
    ] {
        let [lo, hi] = address.to_le_bytes();
        code.extend([0xa9, value, 0x8d, lo, hi]); // LDA #value / STA address
    }
    let top = code.len();
    for (from, to) in [(0xd300_u16, 0x84), (0xd010, 0x85), (0xd011, 0x86)] {
        let [lo, hi] = from.to_le_bytes();
        code.extend([0xad, lo, hi, 0x85, to]);
    }
    code.extend([0xad, 0x08, 0xd2]); // LDA ALLPOT
    let back = u8::try_from(0x100 - (code.len() + 2 - top)).unwrap();
    code.extend([0xd0, back]); // BNE top
    for pot in 0..4 {
        code.extend([0xad, pot, 0xd2, 0x85, 0x80 + pot]);
    }
    // Wait for the discharge switch to empty the capacitors.
    code.extend([0xa2, 0x40, 0xca, 0xd0, 0xfd]); // LDX #$40 / DEX / BNE
    code.extend([0x8d, 0x0b, 0xd2]); // STA POTGO
    code.extend([0xe6, 0x87]); // INC $87
    let [lo, hi] = (0xd800 + u16::try_from(top).unwrap()).to_le_bytes();
    code.extend([0x4c, lo, hi]); // JMP top

    let mut os = vec![0xea; 0x4000];
    os[0x1800..0x1800 + code.len()].copy_from_slice(&code);
    os[0x3ffc..0x3ffe].copy_from_slice(&0xd800_u16.to_le_bytes());
    RomImages {
        os: Some(os.into()),
        ..RomImages::default()
    }
}

struct Rig {
    system: System<A8>,
    recovery: Slot<Machine>,
}

impl Rig {
    fn new(instance: u64, ddra: u8, ora: u8) -> Self {
        let mut config = Config::default();
        config.power.profile = top_state::file::FillProfile::Zeros;
        let system = A8::power_on(
            config,
            program(ddra, ora),
            NonZeroU64::new(instance).unwrap(),
        )
        .unwrap();
        let recovery = system.slot();
        Self { system, recovery }
    }

    fn send(&mut self, tick: u64, port: u8, change: ControllerChange) {
        self.system
            .a8_controller(Time::md(tick), ControllerInput { port, change })
            .unwrap();
    }

    /// Plug a device and give it its first levels on the same tick.
    fn plug(&mut self, tick: u64, port: u8, kind: ControllerKind, levels: ControllerChange) {
        self.send(tick, port, ControllerChange::attach(kind));
        self.send(tick, port, levels);
    }

    fn run(&mut self, tick: u64) {
        let time = Time::md(tick);
        assert!(matches!(
            self.system
                .run_a8_with_output(&mut Play, time, &mut self.recovery, &mut ()),
            RunOutcome::Reached(cut) if cut == time
        ));
    }

    fn ram(&self, address: u16) -> u8 {
        self.system
            .machine()
            .peek(self.system.cut().edge, address)
            .value
    }

    fn pins(&self) -> [u8; 3] {
        [self.ram(PORTA), self.ram(TRIG0), self.ram(TRIG1)]
    }

    fn pots(&self) -> [u8; 4] {
        [0, 1, 2, 3].map(|pot| self.ram(POTS + pot))
    }

    fn hash(&mut self) -> top_state::StateHash {
        let (mut scratch, mut cache) = self.system.hash_tools();
        self.system.state_hash(&mut scratch, &mut cache).unwrap()
    }
}

fn stick(directions: &[Direction], trigger: bool) -> ControllerChange {
    let mut stick = Joystick::default();
    for &direction in directions {
        stick.set_direction(direction, true);
    }
    stick.set_trigger(trigger);
    ControllerChange::joystick(stick)
}

fn paddles(positions: [u8; 2], buttons: [bool; 2]) -> ControllerChange {
    ControllerChange::paddles([0, 1].map(|index| Paddle {
        position: positions[index],
        pressed: buttons[index],
    }))
}

#[test]
fn directions_diagonals_and_triggers_reach_each_jack() {
    let cases: [(&[Direction], u8); 9] = [
        (&[], 0xf),
        (&[Up], 0xe),
        (&[Down], 0xd),
        (&[Left], 0xb),
        (&[Right], 0x7),
        (&[Up, Left], 0xa),
        (&[Up, Right], 0x6),
        (&[Down, Left], 0x9),
        (&[Down, Right], 0x5),
    ];
    let mut rig = Rig::new(1, 0, 0);
    let mut tick = 0;
    for port in [0, 1] {
        rig.send(
            tick,
            port,
            ControllerChange::attach(ControllerKind::Joystick),
        );
        for trigger in [false, true] {
            for (directions, nibble) in cases {
                rig.send(tick, port, stick(directions, trigger));
                tick += STEP;
                rig.run(tick);
                let levels = if port == 0 {
                    0xf0 | nibble
                } else {
                    0x0f | (nibble << 4)
                };
                let mut expected = [levels, 1, 1];
                expected[1 + usize::from(port)] = u8::from(!trigger);
                assert_eq!(rig.pins(), expected, "{port} {directions:?} {trigger}");
            }
        }
        rig.send(tick, port, ControllerChange::attach(ControllerKind::Empty));
        tick += STEP;
        rig.run(tick);
        assert_eq!(rig.pins(), [0xff, 1, 1]);
    }
}

#[test]
fn a_contact_pulls_an_output_pin_low_and_never_drives_it_high() {
    // Up and Left on the first jack, Down on the second.
    for (ddra, ora, expected) in [
        (0x00, 0x00, 0xda),
        (0xff, 0xff, 0xda),
        (0xff, 0x00, 0x00),
        (0xff, 0x5a, 0x5a),
        (0x0f, 0x00, 0xd0),
        (0x0f, 0x0f, 0xda),
        (0xf0, 0x00, 0x0a),
    ] {
        let mut rig = Rig::new(1, ddra, ora);
        rig.plug(0, 0, ControllerKind::Joystick, stick(&[Up, Left], false));
        rig.plug(0, 1, ControllerKind::Joystick, stick(&[Down], false));
        rig.run(20_000);
        assert_eq!(rig.ram(PORTA), expected, "DDRA {ddra:02x} ORA {ora:02x}");
    }
}

#[test]
fn paddle_scans_reach_both_extremes_and_report_their_buttons() {
    for port in [0, 1] {
        for (buttons, nibble) in [
            ([false, false], 0xf),
            ([true, false], 0xb),
            ([false, true], 0x7),
            ([true, true], 0x3),
        ] {
            let mut rig = Rig::new(1, 0, 0);
            rig.plug(0, port, ControllerKind::Paddles, paddles([0, 255], buttons));
            rig.run(FIRST_SCAN);
            assert_eq!(rig.ram(SCANS), 2);
            let levels = if port == 0 {
                0xf0 | nibble
            } else {
                0x0f | (nibble << 4)
            };
            assert_eq!(rig.pins(), [levels, 1, 1]);

            let pots = rig.pots();
            let first = usize::from(port) * 2;
            // Positions 0 and 255 are 1 and 228 counts. The tap phase at
            // POTGO can move a reading by one.
            assert!(pots[first] <= 2, "{pots:?}");
            assert!((227..=228).contains(&pots[first + 1]), "{pots:?}");
            // The empty jack's lines are open and end at the terminal count.
            assert_eq!(pots[2 - first..4 - first], [228; 2], "{pots:?}");
        }
    }
}

#[test]
fn a_knob_turned_during_a_scan_keeps_its_charge() {
    let mut rig = Rig::new(1, 0, 0);
    rig.plug(
        0,
        0,
        ControllerKind::Paddles,
        paddles([128, 255], [false; 2]),
    );
    // The first POTGO is within 5 lines of power-on.
    rig.send(50 * LINE, 0, paddles([255, 255], [false; 2]));
    rig.send(100 * LINE, 0, paddles([255, 0], [false; 2]));
    rig.run(FIRST_SCAN);
    let [slowed, sped, ..] = rig.pots();
    // 50 of 115 counts charged, then the rest of 228 at the slower rate.
    assert!((170..=188).contains(&slowed), "{slowed}");
    // Nearly half charged, then the fastest rate.
    assert!((94..=106).contains(&sped), "{sped}");

    // The next scan measures the new positions from empty.
    rig.run(2 * FIRST_SCAN);
    let [slowed, sped, ..] = rig.pots();
    assert!((227..=228).contains(&slowed), "{slowed}");
    assert!(sped <= 2, "{sped}");
}

#[test]
fn a_device_swap_releases_contacts_and_pot_lines() {
    let mut rig = Rig::new(1, 0, 0);
    let all = [Up, Down, Left, Right];
    rig.plug(0, 0, ControllerKind::Joystick, stick(&all, true));
    rig.run(STEP);
    assert_eq!(rig.pins(), [0xf0, 0, 1]);

    // Levels for a device that is not fitted have nowhere to go.
    rig.send(STEP, 0, paddles([0, 0], [false; 2]));
    rig.send(STEP, 1, stick(&all, true));
    rig.run(2 * STEP);
    assert_eq!(rig.pins(), [0xf0, 0, 1]);

    // A new joystick starts released.
    rig.send(
        2 * STEP,
        0,
        ControllerChange::attach(ControllerKind::Joystick),
    );
    rig.run(3 * STEP);
    assert_eq!(rig.pins(), [0xff, 1, 1]);

    rig.send(3 * STEP, 0, stick(&all, true));
    rig.send(4 * STEP, 0, ControllerChange::attach(ControllerKind::Empty));
    rig.run(5 * STEP);
    assert_eq!(rig.pins(), [0xff, 1, 1]);

    // Unplug paddles during the first scan: the buttons open and the lines
    // stop charging.
    let mut rig = Rig::new(2, 0, 0);
    rig.plug(
        0,
        0,
        ControllerKind::Paddles,
        paddles([128, 128], [true; 2]),
    );
    rig.run(STEP);
    assert_eq!(rig.ram(PORTA), 0xf3);
    rig.send(
        50 * LINE,
        0,
        ControllerChange::attach(ControllerKind::Empty),
    );
    rig.run(FIRST_SCAN);
    assert_eq!(rig.ram(PORTA), 0xff);
    assert_eq!(rig.pots(), [228; 4]);
}

#[test]
fn a_power_cycle_keeps_the_jacks_and_drops_pending_changes() {
    let plugged = |instance| {
        let mut rig = Rig::new(instance, 0, 0);
        rig.plug(0, 0, ControllerKind::Joystick, stick(&[Up], true));
        rig.plug(
            0,
            1,
            ControllerKind::Paddles,
            paddles([40, 180], [true, false]),
        );
        rig
    };
    let mut rig = plugged(1);
    rig.run(STEP);
    // Both are still pending when the power goes.
    rig.send(FIRST_SCAN / 2, 0, stick(&[Down], false));
    rig.send(
        FIRST_SCAN / 2,
        1,
        ControllerChange::attach(ControllerKind::Empty),
    );

    rig.system.a8_power_cycle().unwrap();
    rig.recovery = rig.system.slot();
    assert_eq!(rig.system.cut(), Time::md(0));
    assert_eq!([rig.ram(0xd010), rig.ram(0xd011)], [0, 1]);
    // The restored jacks and chips agree with each other.
    let mut checkpoint = rig.system.slot();
    rig.system.save(&mut checkpoint).unwrap();
    rig.system.load(&mut checkpoint).unwrap();

    rig.run(FIRST_SCAN);
    assert_eq!(rig.pins(), [0xbe, 0, 1]);
    let mut fresh = plugged(3);
    fresh.run(FIRST_SCAN);
    assert_eq!(rig.pots(), fresh.pots());
    assert_eq!(rig.pots()[..2], [228; 2]);
}

/// Changes at, one tick from and between the clock edges, several of them
/// during a pot scan.
fn script() -> [(u64, u8, ControllerChange); 10] {
    [
        (0, 0, ControllerChange::attach(ControllerKind::Paddles)),
        (0, 1, ControllerChange::attach(ControllerKind::Joystick)),
        (500_001, 0, paddles([200, 40], [true, false])),
        (1_000_000, 1, stick(&[Up], true)),
        (1_000_044, 0, paddles([10, 40], [false, true])),
        (1_000_045, 1, stick(&[Down, Right], false)),
        (1_000_090, 0, paddles([10, 250], [false, true])),
        (
            2_600_000,
            1,
            ControllerChange::attach(ControllerKind::Paddles),
        ),
        (2_600_000, 1, paddles([90, 180], [true, true])),
        (
            3_000_000,
            0,
            ControllerChange::attach(ControllerKind::Empty),
        ),
    ]
}

#[test]
fn continuous_split_and_restored_runs_agree_around_controller_changes() {
    const END: u64 = 5_000_000;
    let mut straight = Rig::new(1, 0, 0);
    let mut split = Rig::new(2, 0, 0);
    for (tick, port, change) in script() {
        straight.send(tick, port, change);
    }
    straight.run(END);
    let expected = straight.hash();

    // The split run takes each change live, at the cut where it is due.
    for (tick, port, change) in script() {
        if tick > split.system.cut().edge {
            split.run(tick);
        }
        split.send(tick, port, change);
    }
    split.run(END);
    assert_eq!(split.hash(), expected);

    let mut split = Rig::new(3, 0, 0);
    for (tick, port, change) in script() {
        split.send(tick, port, change);
    }
    let mut checkpoint = split.system.slot();
    for cut in [999_999, 1_000_000, 1_000_045, 1_000_046, 2_600_000] {
        split.run(cut);
        split.system.save(&mut checkpoint).unwrap();
        split.run(END);
        assert_eq!(split.hash(), expected, "from {cut}");
        split.system.load(&mut checkpoint).unwrap();
        assert_eq!(split.system.cut(), Time::md(cut));
    }
    split.run(END);
    assert_eq!(split.hash(), expected);
    assert_eq!(split.pots(), straight.pots());
    assert_eq!(split.pins(), straight.pins());
}

#[test]
fn changes_need_a_fitted_jack_a_future_tick_and_queue_room() {
    let mut rig = Rig::new(1, 0, 0);
    rig.run(1_000);
    let change = ControllerChange::attach(ControllerKind::Joystick);
    let mut send = |tick, port| {
        rig.system
            .a8_controller(Time::md(tick), ControllerInput { port, change })
    };
    assert_eq!(send(999, 0), Err(InputError::Time));
    assert_eq!(send(1_000, 2), Err(InputError::Port));
    for _ in 0..64 {
        send(1_000, 1).unwrap();
    }
    assert_eq!(send(1_000, 1), Err(InputError::QueueFull));
}
