// SPDX-License-Identifier: MPL-2.0
//! Guest-visible XEGS input through a synthetic reset program.

use core::num::NonZeroU64;

use top_core::{Play, RunOutcome, System};
use top_machine_a8::{
    A8, A8Ext, Config, ConsoleInput, ConsoleKey, KeyboardInput, KeyboardModifier, Machine,
    MatrixKey, RomImages,
};
use top_state::{Slot, StateHash, file::FillProfile};
use top_time::Time;

const SCAN: u64 = 64 * 114 * 90;

fn cold(instance: u64) -> System<A8> {
    let code = [
        0x78, // SEI
        0xa9, 0xc0, 0x8d, 0x0e, 0xd2, // Enable keyboard and Break IRQs.
        0xa9, 0x03, 0x8d, 0x0f, 0xd2, // Enable keyboard scan and debounce.
        0xa9, 0x42, 0x85, 0x80, // Leave a RAM sentinel across System Reset.
        0xad, 0x12, 0xd0, 0x85, 0x81, // Copy TRIG2 to RAM.
        0x4c, 0x0f, 0xd8, // Repeat the TRIG2 read.
    ];
    let mut os = vec![0xea; 0x4000];
    os[0x1800..0x1800 + code.len()].copy_from_slice(&code);
    os[0x3ffc..0x3ffe].copy_from_slice(&0xd800_u16.to_le_bytes());
    let mut config = Config::default();
    config.power.profile = FillProfile::Zeros;
    A8::power_on(
        config,
        RomImages {
            os: Some(os.into()),
            ..RomImages::default()
        },
        NonZeroU64::new(instance).unwrap(),
    )
    .unwrap()
}

fn run(machine: &mut System<A8>, recovery: &mut Slot<Machine>, tick: u64) {
    let target = Time::md(tick);
    assert_eq!(
        machine.run_until(&mut Play, target, recovery),
        RunOutcome::Reached(target)
    );
}

fn read(machine: &System<A8>, address: u16) -> u8 {
    machine.machine().peek(machine.cut().edge, address).value
}

fn keyboard(machine: &mut System<A8>, tick: u64, input: KeyboardInput) {
    machine.a8_keyboard(Time::md(tick), input).unwrap();
}

fn console(machine: &mut System<A8>, tick: u64, key: ConsoleKey, pressed: bool) {
    machine
        .a8_console(Time::md(tick), ConsoleInput { key, pressed })
        .unwrap();
}

#[test]
fn detached_console_contacts_and_reset_then_fresh_power_on() {
    let mut machine = cold(1);
    let mut recovery = machine.slot();
    console(&mut machine, 100, ConsoleKey::Option, false);
    for (index, key) in [ConsoleKey::Start, ConsoleKey::Select, ConsoleKey::Option]
        .into_iter()
        .enumerate()
    {
        let tick = 2_000 + (index as u64) * 100;
        console(&mut machine, tick, key, true);
        console(&mut machine, tick + 20, key, false);
        run(&mut machine, &mut recovery, tick);
        assert_eq!(read(&machine, 0xd01f), 0x0f);
        run(&mut machine, &mut recovery, tick + 1);
        assert_eq!(read(&machine, 0xd01f), 0x0f ^ (1 << index));
        run(&mut machine, &mut recovery, tick + 21);
        assert_eq!(read(&machine, 0xd01f), 0x0f);
        assert_eq!(read(&machine, 0xd012), 0);
    }

    // Let the reset sequence and the program reach the sentinel store.
    run(&mut machine, &mut recovery, 10_000);
    assert_eq!(read(&machine, 0x80), 0x42);
    console(&mut machine, 20_001, ConsoleKey::Reset, true);
    run(&mut machine, &mut recovery, 20_070);
    assert_eq!(machine.machine().beam().line, 1);
    run(&mut machine, &mut recovery, 20_071);
    assert_eq!(machine.machine().beam().line, 0);
    assert_eq!(read(&machine, 0x80), 0x42);
    assert_eq!(read(&machine, 0xd012), 0);

    // Power cycling uses the ordinary cold constructor and a fresh instance.
    machine.a8_power_cycle().unwrap();
    assert_eq!(machine.cut(), Time::md(0));
    assert_eq!(machine.state().instance(), 2);
    assert_eq!(read(&machine, 0x80), 0);
    assert_eq!(read(&machine, 0xd012), 0);
    assert_eq!(read(&machine, 0xd01f), 0x0f);
}

fn key(key: MatrixKey, pressed: bool) -> KeyboardInput {
    KeyboardInput::Key { key, pressed }
}

fn modifier(modifier: KeyboardModifier, pressed: bool) -> KeyboardInput {
    KeyboardInput::Modifier { modifier, pressed }
}

#[test]
fn guest_sees_attachment_help_shift_and_break_then_all_switches_release() {
    let mut machine = cold(1);
    let mut recovery = machine.slot();
    let attach = 5_001;
    keyboard(&mut machine, attach, KeyboardInput::Connected(true));
    keyboard(&mut machine, attach, key(MatrixKey::Help, true));
    keyboard(
        &mut machine,
        attach,
        modifier(KeyboardModifier::Shift, true),
    );
    run(&mut machine, &mut recovery, attach);
    assert_eq!(read(&machine, 0xd012), 0);
    run(&mut machine, &mut recovery, attach + 1);
    assert_eq!(read(&machine, 0xd012), 1);

    run(&mut machine, &mut recovery, 3 * SCAN);
    assert_eq!(read(&machine, 0x81), 1);
    assert_eq!(read(&machine, 0xd209), 0x51);
    assert_eq!(read(&machine, 0xd20f) & 0x0c, 0);
    assert_eq!(read(&machine, 0xd20e) & 0x40, 0);

    keyboard(&mut machine, 3 * SCAN, key(MatrixKey::A, true));
    keyboard(
        &mut machine,
        3 * SCAN,
        modifier(KeyboardModifier::Break, true),
    );
    run(&mut machine, &mut recovery, 5 * SCAN);
    assert_eq!(read(&machine, 0xd20e) & 0x80, 0);
    assert_eq!(read(&machine, 0xd209), 0x51);

    let detach = 5 * SCAN + 1;
    keyboard(&mut machine, detach, KeyboardInput::Connected(false));
    keyboard(&mut machine, detach, key(MatrixKey::C, true));
    run(&mut machine, &mut recovery, detach);
    assert_eq!(read(&machine, 0xd012), 1);
    run(&mut machine, &mut recovery, detach + 1);
    assert_eq!(read(&machine, 0xd012), 0);
    run(&mut machine, &mut recovery, 6 * SCAN);
    assert_eq!(read(&machine, 0x81), 0);

    keyboard(&mut machine, 6 * SCAN, KeyboardInput::Connected(true));
    run(&mut machine, &mut recovery, 10 * SCAN);
    assert_eq!(read(&machine, 0x81), 1);
    assert_eq!(read(&machine, 0xd20f) & 0x0c, 0x0c);
    assert_eq!(read(&machine, 0xd209), 0x51);

    keyboard(
        &mut machine,
        10 * SCAN,
        modifier(KeyboardModifier::Control, true),
    );
    keyboard(&mut machine, 10 * SCAN, key(MatrixKey::Help, true));
    run(&mut machine, &mut recovery, 13 * SCAN);
    assert_eq!(read(&machine, 0xd209), 0x91);

    keyboard(&mut machine, 14 * SCAN, KeyboardInput::Connected(false));
    machine.a8_power_cycle().unwrap();
    let mut recovery = machine.slot();
    assert_eq!(read(&machine, 0xd012), 1);
    run(&mut machine, &mut recovery, 15 * SCAN);
    assert_eq!(read(&machine, 0xd209), 0x91);
    assert_eq!(read(&machine, 0x81), 1);
}

fn state(machine: &mut System<A8>) -> StateHash {
    let (mut scratch, mut cache) = machine.hash_tools();
    machine.state_hash(&mut scratch, &mut cache).unwrap()
}

#[test]
fn keyboard_contacts_around_an_exclusive_cut_replay_from_a_checkpoint() {
    let cut = SCAN + 45;
    let end = 5 * SCAN;
    let mut continuous = cold(1);
    let mut split = cold(2);
    for machine in [&mut continuous, &mut split] {
        for (tick, input) in [
            (0, KeyboardInput::Connected(true)),
            (cut - 1, key(MatrixKey::L, true)),
            (cut, key(MatrixKey::J, true)),
            (cut, key(MatrixKey::V, true)),
            (cut + 1, modifier(KeyboardModifier::Shift, true)),
            (3 * SCAN + 1, KeyboardInput::Connected(false)),
            (3 * SCAN + 2, KeyboardInput::Connected(true)),
        ] {
            keyboard(machine, tick, input);
        }
    }

    let mut recovery = continuous.slot();
    run(&mut continuous, &mut recovery, end);
    let expected = state(&mut continuous);
    let mut recovery = split.slot();
    let mut checkpoint = split.slot();
    run(&mut split, &mut recovery, cut);
    split.save(&mut checkpoint).unwrap();
    run(&mut split, &mut recovery, end);
    assert_eq!(state(&mut split), expected);
    split.load(&mut checkpoint).unwrap();
    assert_eq!(split.cut(), Time::md(cut));
    for tick in [cut + 1, cut + 2, end] {
        run(&mut split, &mut recovery, tick);
    }
    assert_eq!(state(&mut split), expected);
}
