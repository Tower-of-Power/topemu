// SPDX-License-Identifier: MPL-2.0
//! The machine on the kernel, checked against the plain run of the board and
//! across cuts.

extern crate alloc;

use alloc::{sync::Arc, vec};
use core::num::NonZeroU64;

use top_bus::{
    Transaction,
    av::{FieldWriter, PixelCode, SourceLine, SourceSpan},
};
use top_core::{Play, RunOutcome, System};
use top_m68000::Scc68070Scalars;
use top_mcd212::regs::Channel;
use top_state::{StateHash, Stateful};
use top_time::{CdiTimebase, Time, civil::CivilTime};

use super::*;
use crate::{
    machine::{REGISTERS, processor},
    tests::{CLOCK, HZ50, HZ60, busy, run},
};

type Player = System<Cdi>;

const SECOND: u64 = CdiTimebase::TICKS_PER_SECOND;

fn launch<'a>(config: Config, rom: &Arc<[u8]>) -> Launch<'a> {
    Launch {
        config,
        system_rom: Some(rom.clone()),
        battery: None,
        now: CivilTime::Y2000,
        away: None,
        pointers: [true, false],
    }
}

fn power_on(config: Config) -> Player {
    numbered(config, 1)
}

/// Machines that share a slot need numbers of their own: the kernel skips
/// the memory pages that the slot has from the same machine.
fn numbered(config: Config, instance: u64) -> Player {
    let machine = Machine::new(launch(config, &busy().into())).unwrap();
    Cdi::power_on(machine, NonZeroU64::new(instance).unwrap()).unwrap()
}

fn run_to(player: &mut Player, tick: u64) {
    let mut recovery = player.slot();
    let cut = Time::cdi(tick);
    assert!(matches!(
        player.run_until(&mut Play, cut, &mut recovery),
        RunOutcome::Reached(at) if at == cut
    ));
    assert_eq!(player.cut(), cut);
}

fn scalars(cpu: &Processor) -> Scc68070Scalars {
    let mut scalars = Processor::scalar_seed(REGISTERS, 0).into();
    cpu.save_scalars(&mut scalars);
    scalars
}

fn hash(player: &mut Player) -> StateHash {
    let (mut scratch, mut cache) = player.hash_tools();
    player.state_hash(&mut scratch, &mut cache).unwrap()
}

#[test]
fn the_kernel_run_equals_the_plain_run() {
    for config in [HZ50, HZ60] {
        let end = SECOND / 40;
        let mut board = Board::new(config, Some(busy().into())).unwrap();
        board.connect_pointer(PointerPort::One, true);
        board.battery_mut().set_date(CivilTime::Y2000);
        board.battery_mut().start();
        let mut cpu = Processor::power_on(processor(config), REGISTERS, 0);
        run(&mut board, &mut cpu, 0, end, &mut ());

        let mut player = power_on(config);
        run_to(&mut player, end);
        let machine = player.machine();
        assert_eq!(machine.board().scalars(), board.scalars());
        assert!(scalars(machine.processor()) == scalars(&cpu));
        assert_eq!(machine.board().dram(Channel::One), board.dram(Channel::One));
        let [high, low] = board.dram(Channel::One)[0x2000..0x2002] else {
            unreachable!()
        };
        assert!(u16::from_be_bytes([high, low]) > 5, "the program ran");
    }
}

#[test]
fn a_saved_state_goes_on_as_the_run_did() {
    // The program sets the units up and goes to sleep.
    let end = SECOND / 8_000;
    let mut whole = power_on(HZ60);
    run_to(&mut whole, end);
    let expected = hash(&mut whole);

    let mut player = numbered(HZ60, 2);
    let mut other = numbered(HZ60, 3);
    let (mut inside, mut between) = (0, 0);
    let mut from = 0;
    // Steps of a prime number of ticks fall anywhere in a cycle.
    let mut length = 7_919;
    while from + length < end {
        from += length;
        length = length * 13 % 400_009;
        run_to(&mut player, from);
        let pending = player.machine().board().wires.transaction.pending_effect();
        inside += u32::from(pending.is_some());
        between += u32::from(pending.is_none());
        let mut slot = player.slot();
        player.save(&mut slot).unwrap();
        // The other machine takes over, from a state of its own.
        run_to(&mut player, from + CLOCK);
        other.load(&mut slot).unwrap();
        assert_eq!(other.cut(), Time::cdi(from));
        core::mem::swap(&mut player, &mut other);
    }
    assert!(inside > 5 && between > 5, "{inside} and {between} cuts");
    run_to(&mut player, end);
    assert_eq!(hash(&mut player), expected);
}

#[test]
fn a_run_with_output_is_the_same_run() {
    let mut silent = power_on(HZ50);
    let mut shown = power_on(HZ50);
    let mut lines = vec![SourceLine::default(); FIELD_ROWS];
    let mut spans = vec![SourceSpan::default(); FIELD_ROWS];
    let mut codes = vec![PixelCode(0); FIELD_CODES];
    let mut recovery = shown.slot();
    for _ in 0..2 {
        let cut = shown.cut();
        let field = shown.machine().board().field_target(cut).unwrap();
        let mut writer = FieldWriter::new(&mut lines, &mut spans, &mut codes);
        let mut output = Output {
            frame: &mut writer,
            fault: |_, _| panic!("this processor has no MMU"),
        };
        assert!(matches!(
            shown.run_cdi_with_output(&mut Play, field.target, &mut recovery, &mut output),
            RunOutcome::Reached(at) if at == field.target
        ));
        let board = shown.machine().board();
        let picture = board.finish_field(shown.cut(), field, writer).unwrap();
        assert!(!picture.lines.is_empty(), "no line arrived");
        run_to(&mut silent, field.target.edge);
        assert_eq!(hash(&mut silent), hash(&mut shown));
    }
}

#[test]
fn a_target_off_the_grid_is_refused() {
    let mut player = power_on(HZ50);
    let mut recovery = player.slot();
    for target in [Time::md(CLOCK), Time::cdi(u64::MAX)] {
        assert!(matches!(
            player.run_until(&mut Play, target, &mut recovery),
            RunOutcome::InvalidTarget
        ));
    }
}

#[test]
fn a_state_of_another_launch_is_refused() {
    let rom: Arc<[u8]> = busy().into();
    let mut patched = busy();
    *patched.last_mut().unwrap() ^= 1;
    let mut player = power_on(HZ50);
    run_to(&mut player, CLOCK);
    let mut slot = player.slot();
    player.save(&mut slot).unwrap();
    for (instance, config, rom, same) in [
        (2, HZ50, &rom, true),
        (3, HZ60, &rom, false),
        (4, HZ50, &patched.into(), false),
    ] {
        let machine = Machine::new(launch(config, rom)).unwrap();
        let mut other = Cdi::power_on(machine, NonZeroU64::new(instance).unwrap()).unwrap();
        assert_eq!(other.load(&mut slot).is_ok(), same);
    }
}

#[test]
fn a_processor_that_disagrees_with_the_board_is_refused() {
    let check = |player: &Player, scalars: &Scalars| {
        Machine::validate_cut(scalars, &player.machine().params, player.cut())
    };
    // The reset of the processor starts with clocks that make no bus cycle.
    let mut player = power_on(HZ50);
    run_to(&mut player, CLOCK);
    let idle = player.machine().scalars();
    assert_eq!(idle.board.wires.transaction, Transaction::default());
    assert_eq!(check(&player, &idle), Ok(()));
    // A lock that nobody holds.
    let mut other = idle;
    other.board.wires.locked = true;
    assert!(check(&player, &other).is_err());

    let pending = |player: &Player| {
        let wires = &player.machine().board().wires;
        wires.transaction.pending_effect().is_some()
    };
    let mut clocks = 1;
    while !pending(&player) {
        clocks += 1;
        assert!(clocks < 100, "the processor fetches nothing");
        run_to(&mut player, clocks * CLOCK);
    }
    let good = player.machine().scalars();
    assert_eq!(check(&player, &good), Ok(()));
    // A processor that has not asked for the cycle on the bus.
    let mut other = good;
    other.processor = idle.processor;
    assert!(check(&player, &other).is_err());
    // One that runs and is late for its next step.
    other.board.wires.transaction = Transaction::default();
    assert!(check(&player, &other).is_err());
}

#[test]
fn a_launch_gives_the_battery_ram_and_the_date() {
    let rom: Arc<[u8]> = busy().into();
    let machine = |battery, now, away| {
        let launch = Launch {
            battery,
            now,
            away,
            ..launch(HZ50, &rom)
        };
        Machine::new(launch).unwrap()
    };
    let later = CivilTime::new(CivilTime::Y2000.seconds() + 86_399).unwrap();
    // A new clock runs from the date of the session.
    let new = machine(None, later, Some(7));
    let clock = new.board().battery();
    assert_eq!(clock.counters(), top_m48t08::Time::at(later));
    assert!(!clock.stopped());

    let mut contents = clock.image();
    contents[5] = 0x5a;
    // A kept one goes on by the seconds it was away, or takes the date.
    let kept = machine(Some(&contents), CivilTime::MIN, Some(2));
    let clock = kept.board().battery();
    assert_eq!(clock.read(5), 0x5a);
    let expected = CivilTime::new(later.seconds() + 2).unwrap();
    assert_eq!(clock.counters(), top_m48t08::Time::at(expected));
    let set = machine(Some(&contents), CivilTime::MIN, None);
    let clock = set.board().battery();
    assert_eq!(clock.read(5), 0x5a);
    assert_eq!(clock.counters(), top_m48t08::Time::at(CivilTime::MIN));

    // The date of the host leaves no trace in a player whose clock goes on.
    let hashes = [CivilTime::Y2000, later].map(|now| {
        let machine = machine(Some(&contents), now, Some(2));
        let mut player = Cdi::power_on(machine, NonZeroU64::MIN).unwrap();
        run_to(&mut player, 100 * CLOCK);
        hash(&mut player)
    });
    assert_eq!(hashes[0], hashes[1]);

    let missing = Launch {
        system_rom: None,
        ..launch(HZ50, &rom)
    };
    assert!(matches!(
        Machine::new(missing),
        Err(LaunchError::NoSystemRom)
    ));
}
