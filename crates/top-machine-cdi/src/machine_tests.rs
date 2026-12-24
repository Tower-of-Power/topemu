// SPDX-License-Identifier: MPL-2.0
//! The machine on the kernel with a plain 68000, checked against the plain
//! run of the board and across cuts.

extern crate alloc;

use alloc::{sync::Arc, vec};
use core::num::NonZeroU64;

use top_bus::{
    Transaction,
    av::{FieldWriter, PixelCode, SourceLine, SourceSpan},
};
use top_core::{Play, RunOutcome, System};
use top_m68000::{M68000, Mc68000};
use top_mcd212::regs::Channel;
use top_state::{StateHash, Stateful};
use top_time::{CdiTimebase, Time};

use super::*;
use crate::tests::{CLOCK, HZ50, HZ60, busy, processor, run};

type Player = System<Cdi<Mc68000>>;

const SECOND: u64 = CdiTimebase::TICKS_PER_SECOND;

fn launch<'a>(config: Config, rom: &Arc<[u8]>) -> Launch<'a> {
    Launch {
        config,
        system_rom: Some(rom.clone()),
        battery: None,
        date: None,
        pointers: [true, false],
    }
}

fn power_on(config: Config) -> Player {
    let machine = Machine::new(launch(config, &busy().into())).unwrap();
    Cdi::power_on(machine, NonZeroU64::MIN).unwrap()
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

fn scalars(cpu: &M68000) -> top_m68000::Scalars {
    let mut scalars = M68000::scalar_seed(cpu.registers(), 0);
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
        let mut cpu = processor(config);
        run(&mut board, &mut cpu, 0, end, &mut ());

        let mut player = power_on(config);
        run_to(&mut player, end);
        let machine = player.machine();
        assert!(machine.board().scalars() == board.scalars());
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

    let mut player = power_on(HZ60);
    let mut other = power_on(HZ60);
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
    assert!(hash(&mut player) == expected);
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
        assert!(board.finish_field(shown.cut(), field, writer).is_some());
        run_to(&mut silent, field.target.edge);
        assert!(hash(&mut silent) == hash(&mut shown));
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
    for (config, rom, same) in [
        (HZ50, &rom, true),
        (HZ60, &rom, false),
        (HZ50, &patched.into(), false),
    ] {
        let machine = Machine::<Mc68000>::new(launch(config, rom)).unwrap();
        let mut other = Cdi::power_on(machine, NonZeroU64::MIN).unwrap();
        assert_eq!(other.load(&mut slot).is_ok(), same);
    }
}

#[test]
fn a_processor_that_disagrees_with_the_board_is_refused() {
    let mut player = power_on(HZ50);
    run_to(&mut player, CLOCK);
    let cut = player.cut();
    let machine = player.machine();
    let good = machine.scalars();
    let check = |scalars: &Scalars| Machine::<Mc68000>::validate_cut(scalars, &machine.params, cut);
    assert_eq!(check(&good), Ok(()));

    // A processor that has not asked for the cycle on the bus.
    let mut other = good;
    other.processor = scalars(&processor(HZ50));
    assert!(check(&other).is_err());
    // A lock that nobody holds.
    let mut other = good;
    other.processor = scalars(&processor(HZ50));
    other.board.wires.transaction = Transaction::default();
    assert_eq!(check(&other), Ok(()));
    other.board.wires.locked = true;
    assert!(check(&other).is_err());
}

#[test]
fn a_launch_gives_the_battery_ram_and_the_date() {
    let rom: Arc<[u8]> = busy().into();
    let mut contents = [0; top_m48t08::SIZE];
    contents[5] = 0x5a;
    let date = top_m48t08::Time {
        month: 0x12,
        year: 0x91,
        ..top_m48t08::Time::MIDNIGHT
    };
    let machine = Machine::<Mc68000>::new(Launch {
        battery: Some(&contents),
        date: Some(date),
        ..launch(HZ50, &rom)
    })
    .unwrap();
    assert_eq!(machine.board().battery().read(5), 0x5a);
    assert_eq!(machine.board().battery().counters(), date);
    let missing = Launch {
        system_rom: None,
        ..launch(HZ50, &rom)
    };
    assert!(matches!(
        Machine::<Mc68000>::new(missing),
        Err(LaunchError::NoSystemRom)
    ));
}
