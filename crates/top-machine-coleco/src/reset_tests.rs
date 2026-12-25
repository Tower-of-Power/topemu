// SPDX-License-Identifier: MPL-2.0
//! The reset button on a running console.

use top_coleco::cart::MegaCart;
use top_state::Stateful;

use super::*;

/// Ticks between a clock edge and the button, so that both are visible.
const OFF_GRID: u64 = 7;
const PRESS: u64 = 1000 * CLOCK + OFF_GRID;
const RELEASE: u64 = 3000 * CLOCK + OFF_GRID;

/// Counts its starts at `$7010`, sets both chips and a cartridge bank, and
/// halts with interrupts off.
fn starting_firmware() -> Firmware {
    image(&[(
        0,
        &[
            0x21, 0x10, 0x70, // LD HL,$7010
            0x34, // INC (HL)
            0x3e, 0x9a, 0xd3, 0xff, // attenuation of channel 1 = $A
            0x3e, 0xc0, 0xd3, 0xbf, // register 1 = $C0
            0x3e, 0x81, 0xd3, 0xbf, //
            0x3a, 0xc3, 0xff, // LD A,($FFC3): bank 3
            0x76, // HALT
        ],
    )])
}

fn banked() -> System<Coleco> {
    let cartridge = MegaCart::new(vec![0; 8 * 0x4000].into()).unwrap();
    Coleco::power_on(
        Config::default(),
        Some(starting_firmware()),
        Cartridge::MegaCart(cartridge),
        NonZeroU64::MIN,
    )
    .unwrap()
}

fn button(system: &mut System<Coleco>, changes: &[(u64, bool)]) {
    let changes: Vec<_> = changes
        .iter()
        .map(|&(tick, held)| (Time::md(tick), held))
        .collect();
    system.coleco_push_reset(&changes).unwrap();
}

/// First clock edge that sees a change made at a tick.
const fn seen(tick: u64) -> u64 {
    (tick / CLOCK + 1) * CLOCK
}

/// Hashes of every unit but the processor, the bus wires and the reset line.
fn units(system: &System<Coleco>) -> Vec<([u8; 4], u64)> {
    let mut units = Vec::new();
    Machine::scalar_instances(&system.machine().scalars(), |path, _, hash| {
        if !matches!(path[0], 0 | 1 | 9) {
            units.push((path, hash));
        }
    });
    units
}

#[test]
fn the_button_stops_only_the_processor() {
    let mut system = banked();
    let mut other = banked();
    button(&mut system, &[(PRESS, true), (RELEASE, false)]);
    let started = {
        run_to(&mut system, PRESS);
        run_to(&mut other, PRESS);
        ram(&system, 0x10)
    };
    let held = run_to(&mut system, RELEASE);
    run_to(&mut other, RELEASE);
    // At most the fetch that was under way.
    assert!(held.iter().all(|cycle| cycle.grant <= seen(PRESS)));
    assert_eq!(units(&system), units(&other));
    for offset in 0..0x400 {
        assert_eq!(ram(&system, offset), ram(&other, offset));
    }
    let Cartridge::MegaCart(cartridge) = system.machine().board().cartridge() else {
        unreachable!()
    };
    assert_eq!(cartridge.state().bank(), 3);

    let after = run_to(&mut system, 4000 * CLOCK);
    assert_eq!((after[0].kind, after[0].addr), (CycleKind::Fetch, 0));
    assert_eq!(after[0].grant, seen(RELEASE + RESET_RELEASE_TICKS));
    assert_eq!(ram(&system, 0x10), started.wrapping_add(1));
}

#[test]
fn a_pulse_between_two_clock_edges_is_not_seen() {
    let mut system = banked();
    button(&mut system, &[(PRESS, true), (PRESS + 1, false)]);
    let cycles = run_to(&mut system, RELEASE);
    assert_eq!(cycles.iter().filter(|cycle| cycle.addr == 0).count(), 1);
}

#[test]
fn a_cycle_under_way_still_ends() {
    // OUT ($FF),A holds the processor for 32 clocks after the byte.
    let firmware = image(&[(0, &[0x3e, 0x9a, 0xd3, 0xff, 0x76])]);
    let mut system = power_on(Config::default(), &firmware);
    let write = *run_to(&mut system, 200 * CLOCK)
        .iter()
        .find(|cycle| cycle.kind == CycleKind::IoWrite)
        .unwrap();
    for (press, free) in [
        (write.grant + OFF_GRID, write.end),
        // The processor samples its inputs in the last clock of the hold,
        // with the write already retired, and stops there.
        (write.effect + OFF_GRID, write.end - CLOCK),
    ] {
        let mut system = power_on(Config::default(), &firmware);
        button(&mut system, &[(press, true), (press + 2 * CLOCK, false)]);
        let cycles = run_to(&mut system, 200 * CLOCK);
        let restart = cycles
            .iter()
            .filter(|cycle| cycle.kind == CycleKind::Fetch && cycle.addr == 0)
            .nth(1)
            .unwrap();
        assert_eq!(restart.grant, free);
        let attenuation = system.machine().board().sound().tone_registers().1[0];
        assert_eq!(attenuation, 0x0a);
    }
}

#[test]
fn cuts_around_the_button_restore_identically() {
    let config = Config::default();
    let firmware = busy_firmware();
    let end = 1200 * CLOCK;
    for phase in 0..24 {
        let press = (600 + phase) * CLOCK + OFF_GRID;
        let changes = [
            (press, true),
            (press + 9 * CLOCK, false),
            // A second press while the processor is still held or restarts.
            (press + (10 + phase % 4) * CLOCK, true),
            (press + 60 * CLOCK, false),
        ];
        let ready = || {
            let mut system = power_on(config, &firmware);
            button(&mut system, &changes);
            system
        };
        let mut whole = ready();
        run_to(&mut whole, end);
        let expected = hash(&mut whole);
        for cut in [0, 1, 2, 5, 9, 10, 11, 14, 40, 60, 61] {
            for offset in [0, CLOCK - OFF_GRID, CLOCK - OFF_GRID + 1] {
                let at = press + cut * CLOCK + offset;
                check_cut_of(ready(), config, &firmware, at, end, expected);
            }
        }
    }
}

#[test]
fn the_module_returns_to_its_power_on_mapping() {
    let firmware = image(&[(
        0,
        &[
            0x3e, 0x01, 0xd3, 0x53, // upper RAM on
            0x3e, 0x5a, 0x32, 0x00, 0x20, // LD ($2000),A
            0x3e, 0x07, 0xd3, 0x50, // sound chip register 7
            0x76,
        ],
    )]);
    let config = Config {
        expansion: Expansion::SuperGameModule,
        ..Config::default()
    };
    let mut system = power_on(config, &firmware);
    button(&mut system, &[(PRESS, true), (RELEASE, false)]);
    let state = |system: &System<Coleco>| {
        let board = system.machine().board();
        let module = board.module().unwrap();
        (
            module.state().upper_ram(),
            board.module_chip().unwrap().selector(),
            module.read_ram(0x2000),
        )
    };
    run_to(&mut system, PRESS);
    assert_eq!(state(&system), (true, 7, 0x5a));
    run_to(&mut system, RELEASE);
    assert_eq!(state(&system), (false, 0, 0x5a));
}

#[test]
fn a_refused_press_changes_nothing() {
    let mut system = banked();
    run_to(&mut system, PRESS);
    let before = hash(&mut system);
    let past = system.coleco_push_reset(&[(Time::md(RELEASE), true), (Time::md(0), true)]);
    assert_eq!(past, Err(InputError::Time));
    let full = [(Time::md(RELEASE), true); RESET_CAPACITY + 1];
    assert_eq!(system.coleco_push_reset(&full), Err(InputError::QueueFull));
    assert_eq!(hash(&mut system), before);
}
