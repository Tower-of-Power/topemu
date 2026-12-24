// SPDX-License-Identifier: MPL-2.0
//! The console on the kernel: line steps, cuts and restores.

extern crate alloc;

use alloc::{vec, vec::Vec};
use core::num::NonZeroU64;

use top_core::{Inspect, Play, RunOutcome, System, TableKind};
use top_odyssey::{
    card::{Card, LinkSet},
    profile::BoardRun,
    timing::{LINE_TICKS, LOCKED_FIELD_TICKS, VerticalLock},
    video::Level,
};
use top_state::{StateHash, file::Directory};
use top_time::Time;

use crate::{Config, Control, LaunchError, Odyssey, OdysseyExt, Player, PowerOnError};

const LOCKS: [VerticalLock; 2] = [VerticalLock::Locked, VerticalLock::Free];

fn config(card: Card) -> Config {
    Config {
        links: card.links(),
        ..Config::default()
    }
}

fn power_on(config: Config) -> System<Odyssey> {
    Odyssey::power_on(config, NonZeroU64::MIN).unwrap()
}

fn run_to(system: &mut System<Odyssey>, tick: u64) {
    let at = Time::md(tick);
    let mut recovery = system.slot();
    let outcome = system.run_until(&mut Play, at, &mut recovery);
    assert!(matches!(outcome, RunOutcome::Reached(reached) if reached == at));
}

fn hash(system: &mut System<Odyssey>) -> StateHash {
    let (mut scratch, mut cache) = system.hash_tools();
    system.state_hash(&mut scratch, &mut cache).unwrap()
}

/// The host turns a knob, holds a button and fires the rifle on the way.
fn play(system: &mut System<Odyssey>, cuts: &[u64], end: u64) {
    const EVENT: u64 = 40 * LINE_TICKS + 5;
    let mut stops: Vec<u64> = cuts.to_vec();
    stops.extend([EVENT, end]);
    stops.sort_unstable();
    for stop in stops {
        run_to(system, stop);
        if stop == EVENT {
            system
                .odyssey_set_knob(Player::One, Control::Vertical, 9_000)
                .unwrap();
            system.odyssey_set_reset(Player::Two, true).unwrap();
            system.odyssey_set_speed(0).unwrap();
        }
    }
}

#[test]
fn a_run_without_parameters_is_refused() {
    let refused = Odyssey::power_on(
        Config {
            run: BoardRun::Export50Hz,
            ..Config::default()
        },
        NonZeroU64::MIN,
    );
    assert_eq!(
        refused.err(),
        Some(PowerOnError::Launch(LaunchError::RunNotCharacterised(
            BoardRun::Export50Hz
        )))
    );
}

#[test]
fn a_step_is_a_line_and_the_target_is_exclusive() {
    let mut system = power_on(config(Card::Card1));
    let mut trace = Inspect::trace(top_core::Silent, TableKind::Exact);
    for (target, steps) in [
        (0, 0),
        (1, 1),
        (LINE_TICKS, 1),
        (LINE_TICKS + 1, 2),
        (LOCKED_FIELD_TICKS, 262),
    ] {
        let at = Time::md(target);
        let mut recovery = system.slot();
        assert_eq!(
            system.run_until(&mut trace, at, &mut recovery),
            RunOutcome::Reached(at)
        );
        assert_eq!(trace.counters.masters[0].steps, steps, "{target}");
        assert_eq!(system.machine().board().beam.line_start, steps * LINE_TICKS);
    }
    assert!(trace.counters.masters[1..].iter().all(|m| m.steps == 0));
}

#[test]
fn the_card_is_the_power_switch() {
    let mut off = power_on(Config::default());
    run_to(&mut off, 3 * LINE_TICKS);
    assert!(off.machine().line().edges().is_empty());
    let mut on = power_on(config(Card::Card2));
    run_to(&mut on, 30 * LINE_TICKS);
    let levels: Vec<Level> = on
        .machine()
        .line()
        .edges()
        .iter()
        .map(|e| e.level)
        .collect();
    assert_eq!(levels, [Level::Sync, Level::Background]);
}

#[test]
fn a_knob_turned_at_a_line_start_acts_on_that_line() {
    // One tick later it acts on the next line. The wall has no lag.
    let wall_after = |event: u64, end: u64| {
        let mut system = power_on(config(Card::Card1));
        run_to(&mut system, event);
        system.odyssey_set_center(0).unwrap();
        run_to(&mut system, end);
        system.machine().board().spots[3].h_control_mv
    };
    let start = 10 * LINE_TICKS;
    assert_eq!(wall_after(start, start + 1), 3_600);
    assert_ne!(wall_after(start + 1, start + LINE_TICKS), 3_600);
    assert_eq!(wall_after(start + 1, start + LINE_TICKS + 1), 3_600);
}

#[test]
fn stops_leave_no_trace_and_every_cut_restores() {
    for lock in LOCKS {
        let config = Config {
            lock,
            ..config(Card::Card1)
        };
        let field = top_odyssey::timing::SyncTiming::nominal(lock).field_ticks;
        let end = field + 90 * LINE_TICKS + 77;
        let mut whole = power_on(config);
        play(&mut whole, &[], end);
        let expected = hash(&mut whole);
        // At a line start, inside a line, around the field edge and inside
        // the vertical sync pulse.
        let cuts = vec![
            LINE_TICKS,
            20 * LINE_TICKS + 1,
            21 * LINE_TICKS - 1,
            field - 1,
            field,
            field + 1,
            field + 2 * LINE_TICKS + 300,
        ];
        let mut split = power_on(config);
        play(&mut split, &cuts, end);
        assert_eq!(hash(&mut split), expected, "{lock:?}");

        for cut in cuts {
            let mut system = power_on(config);
            play(&mut system, &[], cut.max(41 * LINE_TICKS));
            let mut slot = system.slot();
            system.save(&mut slot).unwrap();
            let mut scratch = system.state_scratch();
            let (length, entries) = system.odyssey_file_requirements(&mut scratch).unwrap();
            let mut file = vec![0; length];
            let written = system
                .odyssey_save_file(&mut file, &mut scratch, &[])
                .unwrap();
            run_to(&mut system, end);
            assert_eq!(hash(&mut system), expected);
            system.load(&mut slot).unwrap();
            run_to(&mut system, end);
            assert_eq!(hash(&mut system), expected, "slot at {cut}");

            let mut other = power_on(config);
            let mut scratch = other.state_scratch();
            let mut directory = Directory::new(entries);
            other
                .odyssey_load_file(&file[..written], &mut scratch, &mut directory)
                .unwrap();
            run_to(&mut other, end);
            assert_eq!(hash(&mut other), expected, "file at {cut}");
        }
    }
}

#[test]
fn the_rifle_acts_through_the_host() {
    let mut system = power_on(Config {
        rifle: true,
        ..config(Card::Card9)
    });
    run_to(&mut system, LINE_TICKS);
    assert!(!system.odyssey_rifle_trigger(0).unwrap());
    assert!(system.odyssey_rifle_trigger(u16::MAX).unwrap());
    assert!(system.machine().board().crowbar.latched);
    system.odyssey_rifle_pump().unwrap();
    assert!(!system.machine().board().crowbar.latched);
}

#[test]
fn link_order_does_not_make_another_card() {
    let mut nets = *Card::Card1.links().nets();
    nets.reverse();
    let reversed = Config {
        links: LinkSet::from_nets(nets).unwrap(),
        ..Config::default()
    };
    let print = |config| crate::Machine::new(config).unwrap().identity().fingerprint;
    assert_eq!(print(reversed), print(config(Card::Card1)));
}
