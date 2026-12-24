// SPDX-License-Identifier: MPL-2.0
use alloc::{boxed::Box, vec};

use top_core::Play;
use top_marty::clock::{CPU, FIELD};
use top_marty::memory::Battery;
use top_marty::{pad::Buttons, rtc};
use top_state::StateHash;

use super::*;
use crate::machine::tests::show_launch;
use crate::testing::{Code, launch};

fn power_on() -> System<Marty> {
    Marty::power_on(show_launch(), NonZeroU64::MIN).unwrap()
}

fn run_to(system: &mut System<Marty>, edge: u64) {
    let mut recovery = system.slot();
    let at = Time::marty(edge);
    let outcome = system.run_until(&mut Play, at, &mut recovery);
    assert_eq!(outcome, RunOutcome::Reached(at));
}

fn hash(system: &mut System<Marty>) -> StateHash {
    let (mut scratch, mut cache) = system.hash_tools();
    system.state_hash(&mut scratch, &mut cache).unwrap()
}

/// Run on to a cut inside an instruction that has made a call.
fn run_into_a_step(system: &mut System<Marty>, mut edge: u64) {
    let end = edge + FIELD;
    loop {
        run_to(system, edge);
        let steps = &system.machine().steps;
        if steps.boundary().is_none() && steps.record().bytes().iter().any(|byte| *byte != 0) {
            return;
        }
        edge += 5 * CPU + 1;
        assert!(edge < end, "no step is open");
    }
}

#[test]
fn a_run_for_a_host_is_the_same_run() {
    let (mut plain, mut shown) = (power_on(), power_on());
    let mut recovery = shown.slot();
    for edge in [1, FIELD / 2 + 11, FIELD, 2 * FIELD - 1, 2 * FIELD + 77] {
        run_to(&mut plain, edge);
        let at = Time::marty(edge);
        let outcome = shown.run_marty_with_output(&mut Play, at, &mut recovery, &mut ());
        assert_eq!(outcome, RunOutcome::Reached(at));
        assert_eq!(shown.cut(), at);
        assert_eq!(hash(&mut shown), hash(&mut plain), "{edge}");
    }
}

#[test]
fn a_state_file_opens_inside_an_instruction() {
    let mut system = power_on();
    run_into_a_step(&mut system, FIELD + FIELD / 3);
    let cut = system.cut();
    let mut scratch = system.state_scratch();
    let (bytes, entries) = system.marty_file_requirements(&mut scratch).unwrap();
    let mut file = vec![0; bytes];
    let length = system
        .marty_save_file(&mut file, &mut scratch, &[])
        .unwrap();
    run_to(&mut system, 2 * FIELD + 5);

    let mut other = power_on();
    let mut directory = Directory::new(entries);
    other
        .marty_load_file(&file[..length], &mut scratch, &mut directory)
        .unwrap();
    assert_eq!(other.cut(), cut);
    run_to(&mut other, 2 * FIELD + 5);
    assert_eq!(hash(&mut other), hash(&mut system));

    // Another program is another console.
    let mut stranger = Marty::power_on(launch(&[]), NonZeroU64::MIN).unwrap();
    let before = hash(&mut stranger);
    let refused = stranger.marty_load_file(&file[..length], &mut scratch, &mut directory);
    assert!(refused.is_err());
    assert_eq!(hash(&mut stranger), before);
}

/// A state with a record of calls that the processor does not make. No program
/// comes there.
#[test]
fn a_fault_ends_the_run_at_a_cut() {
    let mut system = power_on();
    run_into_a_step(&mut system, FIELD / 2);
    let cut = system.cut();
    let mut good = system.slot();
    system.save(&mut good).unwrap();
    system
        .access(&owner::KEY)
        .admit(|machine| {
            assert!(machine.steps.record_mut().set(0, 0xff));
            Ok::<_, StateError>(())
        })
        .unwrap();
    let before = hash(&mut system);
    let mut recovery = system.slot();
    let target = Time::marty(FIELD);
    let outcomes = [
        system.run_until(&mut Play, target, &mut recovery),
        system.run_marty_with_output(&mut Play, target, &mut recovery, &mut ()),
    ];
    for outcome in outcomes {
        let RunOutcome::UnknownHardware { cut: at, evidence } = outcome else {
            panic!("{outcome:?}");
        };
        assert_eq!(at, cut);
        assert!(evidence.contains("processor step"));
    }
    assert_eq!(system.cut(), cut);
    assert_eq!(hash(&mut system), before);
    // The system still takes a state and goes on.
    system.load(&mut good).unwrap();
    run_to(&mut system, target.edge);
}

/// A record that says that the board gave the bus later than it has been, or
/// that a call waited longer for the bus than in all.
#[test]
fn a_record_from_the_future_ends_the_run_at_the_cut() {
    for late in [u32::MAX, 0] {
        let mut system = power_on();
        run_into_a_step(&mut system, FIELD / 2);
        let cut = system.cut();
        system
            .access(&owner::KEY)
            .admit(|machine| {
                // Kind, clock (4), delay (4), value (2) and wait (4).
                let record = machine.steps.record_mut();
                let last = record.bytes().iter().rposition(|byte| *byte != 0).unwrap();
                let call = last / 15 * 15;
                let wait = record.bytes()[call + 11..][..4].try_into().unwrap();
                let delay = late.max(u32::from_le_bytes(wait) + 1);
                for (index, byte) in delay.to_le_bytes().into_iter().enumerate() {
                    assert!(record.set(call + 5 + index, byte));
                }
                Ok::<_, StateError>(())
            })
            .unwrap();
        let before = hash(&mut system);
        let mut recovery = system.slot();
        let outcome = system.run_until(&mut Play, Time::marty(FIELD), &mut recovery);
        assert!(
            matches!(outcome, RunOutcome::UnknownHardware { cut: at, .. } if at == cut),
            "{outcome:?}"
        );
        assert_eq!(hash(&mut system), before);
    }
}

#[test]
fn a_run_does_not_go_back() {
    let mut system = power_on();
    run_to(&mut system, 1000);
    let mut recovery = system.slot();
    for target in [Time::marty(999), Time::md(2000)] {
        let outcome = system.run_marty_with_output(&mut Play, target, &mut recovery, &mut ());
        assert_eq!(outcome, RunOutcome::InvalidTarget);
    }
    assert_eq!(system.cut(), Time::marty(1000));
}

#[test]
fn a_player_changes_a_unit_at_a_cut() {
    let mut system = power_on();
    run_to(&mut system, FIELD);
    let before = hash(&mut system);
    for port in 0..2 {
        system
            .marty_change_unit(port, |unit| *unit = Unit::SixButton(Buttons::NONE))
            .unwrap();
        assert_ne!(hash(&mut system), before);
        assert!(matches!(
            system.machine().board.pads.units[port],
            Unit::SixButton(_)
        ));
    }
    run_to(&mut system, FIELD + 1);
}

#[test]
fn the_battery_carries_the_memories_and_the_clock_to_the_next_start() {
    let mut code = Code::default();
    // The settings memory at its port; then the tens of the year, digit 12.
    code.start().out(0x3000, 0x5a);
    // The chip is not ready at the start of a second. IN AL, DX; TEST AL, 80h;
    // JZ to IN
    code.input(0x0070).bytes(&[0xa8, 0x80, 0x74, 0xfb]);
    for (port, value) in [
        (0x80, 0x80),
        (0x70, 12),
        (0x80, 0x81),
        (0x80, 0x80),
        (0x70, 9),
        (0x80, 0x82),
        (0x80, 0x80),
    ] {
        code.out(port, value);
    }
    code.wait_for_ever();
    let mut first = Marty::power_on(launch(&[(0, &code)]), NonZeroU64::MIN).unwrap();
    run_to(&mut first, FIELD);
    let machine = first.machine();
    let [settings, backup] = machine
        .memory()
        .battery_backed()
        .map(top_state::MemBlock::bytes);
    assert_eq!(settings[0], 0x5a);
    let (registers, chip) = (machine.clock().registers(), machine.clock().kept());
    assert_eq!((registers[12], machine.clock().date_writes()), (9, 1));

    let mut kept_backup = backup.to_vec();
    kept_backup[0x5fff] = 0x77;
    let mut next = launch(&[(0, Code::default().wait_for_ever())]);
    next.battery = Battery {
        settings: settings.try_into().ok().map(Box::new),
        backup: Some(kept_backup.try_into().unwrap()),
    };
    next.clock = rtc::Start::Kept { chip, away: 2 };
    let second = Marty::power_on(next, NonZeroU64::MIN).unwrap();
    let machine = second.machine();
    assert_eq!(machine.memory().setting(0), 0x5a);
    assert_eq!(machine.memory().battery_backed()[1].bytes()[0x5fff], 0x77);
    let mut later = registers;
    later[0] += 2;
    assert_eq!(machine.clock().registers(), later);
}
