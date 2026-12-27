// SPDX-License-Identifier: MPL-2.0
//! The machine on the kernel, checked against the plain run of the board and
//! across cuts.

extern crate alloc;

use alloc::{sync::Arc, vec, vec::Vec};
use core::num::NonZeroU64;

use top_bus::{
    RecordPhase, Timing, Transaction,
    av::{FieldWriter, PixelCode, SourceLine, SourceSpan},
};
use top_core::{Play, RunOutcome, System};
use top_disc::DiscSet;
use top_m68000::Scc68070Scalars;
use top_mcd212::regs::Channel;
use top_state::{
    Pod, StateHash, Stateful,
    file::{self, Directory, FileMachine, Schema, Visitor},
};
use top_time::{CdiTimebase, Time, civil::CivilTime};

use super::*;
use crate::{
    board::Target,
    machine::{REGISTERS, processor},
    tests::{CLOCK, HZ50, HZ60, busy, run},
};

pub(crate) type Player = System<Cdi>;

const SECOND: u64 = CdiTimebase::TICKS_PER_SECOND;

pub(crate) fn launch<'a>(config: Config, rom: &Arc<[u8]>) -> Launch<'a> {
    Launch {
        config,
        system_rom: Some(rom.clone()),
        cartridge_rom: None,
        battery: None,
        now: CivilTime::Y2000,
        away: None,
        discs: DiscSet::default(),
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

pub(crate) fn run_to(player: &mut Player, tick: u64) {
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

pub(crate) fn hash(player: &mut Player) -> StateHash {
    let (mut scratch, mut cache) = player.hash_tools();
    player.state_hash(&mut scratch, &mut cache).unwrap()
}

pub(crate) fn save_file(player: &Player) -> Vec<u8> {
    let mut scratch = player.state_scratch();
    let (bytes, _) = player.cdi_file_requirements(&mut scratch).unwrap();
    let mut file = vec![0; bytes];
    let length = player.cdi_save_file(&mut file, &mut scratch).unwrap();
    file.truncate(length);
    file
}

pub(crate) fn load_file(player: &mut Player, file: &[u8]) -> bool {
    let mut scratch = player.state_scratch();
    let (_, entries) = player.cdi_file_requirements(&mut scratch).unwrap();
    let mut directory = Directory::new(entries);
    player
        .cdi_load_file(file, &mut scratch, &mut directory)
        .is_ok()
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
    let (mut inside, mut between, mut turns) = (0, 0, 0);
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
        let file = save_file(&player);
        // The other machine takes over, from a state of its own: by turns
        // from the slot and from the file.
        run_to(&mut player, from + CLOCK);
        turns += 1;
        if turns % 2 == 0 {
            other.load(&mut slot).unwrap();
        } else {
            assert!(load_file(&mut other, &file), "the file at {from}");
        }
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

#[test]
fn every_instance_is_registered_in_path_order() {
    struct Witness(Vec<([u8; 4], [u8; 4])>);

    impl Visitor for Witness {
        fn instance<T: Pod>(
            &mut self,
            path: [u8; 4],
            schema: &Schema<T>,
            _: &mut T,
        ) -> Result<(), file::Error> {
            file::assert_locked_layout(schema.tag, schema.version, file::layout::<T>());
            self.0.push((path, schema.tag));
            Ok(())
        }

        fn reading(&self) -> bool {
            false
        }

        fn migrated(&mut self) {
            panic!("writing the registered layout should not migrate")
        }
    }

    let player = power_on(HZ50);
    let machine = player.machine();
    let mut seen = Witness(Vec::new());
    Machine::visit(&mut machine.scalars(), &mut seen).unwrap();
    assert_eq!(
        seen.0,
        [
            ([0, 0, 0, 0], *b"CIBD"),
            ([1, 0, 0, 0], *b"SC70"),
            ([1, 1, 0, 0], *b"CICH"),
            ([2, 0, 0, 0], *b"M212"),
            ([3, 0, 0, 0], *b"CDIC"),
            ([3, 1, 0, 0], *b"CIDR"),
            ([4, 0, 0, 0], *b"CISL"),
            ([4, 1, 0, 0], *b"CIPT"),
            ([4, 2, 0, 0], *b"CIPT"),
            ([5, 0, 0, 0], *b"M48T"),
            ([6, 1, 0, 0], *b"CIDV"),
            ([7, 0, 0, 0], *b"CIAU"),
        ]
    );
    let mut blocks = Vec::new();
    machine.blocks(|block| blocks.push(block.id()));
    assert!(blocks.is_sorted_by_key(|id| (id.path, id.key)));
}

#[test]
fn a_file_of_another_launch_or_a_damaged_one_is_refused() {
    let mut player = power_on(HZ50);
    run_to(&mut player, SECOND / 9_000);
    let file = save_file(&player);
    let before = hash(&mut player);
    let mut patched = busy();
    *patched.last_mut().unwrap() ^= 1;
    let load = |config, rom: Arc<[u8]>, file: &[u8]| {
        let machine = Machine::new(launch(config, &rom)).unwrap();
        let mut other = Cdi::power_on(machine, NonZeroU64::new(2).unwrap()).unwrap();
        let fresh = hash(&mut other);
        let loaded = load_file(&mut other, file);
        let after = hash(&mut other);
        assert_eq!(after, if loaded { before } else { fresh });
        loaded
    };
    assert!(load(HZ50, busy().into(), &file));
    assert!(!load(HZ60, busy().into(), &file));
    assert!(!load(HZ50, patched.into(), &file));
    assert!(!load(HZ50, busy().into(), &file[..file.len() - 1]));
    let mut damaged = file.clone();
    damaged[file.len() / 2] ^= 1;
    assert!(!load(HZ50, busy().into(), &damaged));
}

#[test]
fn a_bus_cycle_the_board_does_not_grant_is_refused() {
    let mut player = power_on(HZ50);
    let mut clocks = 0;
    while player.machine().board().wires.transaction.phase() != RecordPhase::Granted {
        clocks += 1;
        assert!(clocks < 100, "the processor fetches nothing");
        run_to(&mut player, clocks * CLOCK);
    }
    let good = player.machine().scalars();
    let params = &player.machine().params;
    let record = good.board.wires.transaction;
    let timing = record.timing();
    let check = |target, timing, charged, physical| {
        let mut other = good;
        let mut record = Transaction::posted(*record.req());
        assert!(record.grant(target, timing, charged));
        other.board.wires.transaction = record;
        other.board.wires.physical = physical;
        Machine::validate_cut(&other, params, player.cut()).is_ok()
    };
    let (target, charged) = (record.target(), record.charged());
    let physical = good.board.wires.physical;
    assert!(check(target, timing, charged, physical));
    // An answer from another device, or from another address.
    assert!(!check(Target::Dram as u16, timing, charged, physical));
    assert!(!check(
        Target::Acknowledge as u16,
        timing,
        charged,
        physical
    ));
    assert!(!check(target, timing, charged, 0));
    // A length that was not charged, and a cycle without an end.
    assert!(!check(target, timing, charged + 1, physical));
    let endless = Timing {
        effect: None,
        end: None,
        ..timing
    };
    assert!(!check(target, endless, 1, physical));
}

#[test]
fn a_power_cycle_keeps_the_battery_and_the_sockets() {
    let mut contents = [0x5a; top_m48t08::SIZE];
    // Half past three of a day in 1995, as the clock cells have it.
    contents[top_m48t08::SIZE - 8..].copy_from_slice(&[0, 0, 0x30, 0x03, 1, 1, 1, 0x95]);
    let machine = Machine::new(Launch {
        battery: Some(&contents),
        away: Some(0),
        ..launch(HZ50, &busy().into())
    })
    .unwrap();
    let battery = machine.board().battery().image();
    let mut player = Cdi::power_on(machine, NonZeroU64::MIN).unwrap();
    let start = hash(&mut player);
    run_to(&mut player, SECOND / 100);
    assert_ne!(hash(&mut player), start);
    let again = player.machine().power_cycled().unwrap();
    assert!(again.board().battery().image() == battery, "battery RAM");
    assert!(again.board().pointer(PointerPort::One).connected);
    assert!(!again.board().pointer(PointerPort::Two).connected);
    let mut again = Cdi::power_on(again, NonZeroU64::MIN).unwrap();
    assert_eq!(hash(&mut again), start);
}
