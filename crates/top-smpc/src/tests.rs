// SPDX-License-Identifier: MPL-2.0
//! Values pinned against the SMPC User's Manual (ST-169-R1-072694).

use super::port::Unplugged;
use super::*;

/// A register write with nothing on the ports.
pub(super) fn write(chip: &mut Smpc, offset: u32, value: u8) {
    chip.write(offset, value, &mut (&mut Unplugged, &mut Unplugged));
}

pub(super) fn advance(chip: &mut Smpc, periods: u32, inputs: Inputs) -> Effect {
    chip.advance(periods, inputs, &mut (&mut Unplugged, &mut Unplugged))
}

pub(super) fn smpc() -> Smpc {
    Smpc::new(Config {
        area: Area::Japan,
        durations: [100; 16],
    })
}

/// Run one command to its end and return its effect.
fn run(chip: &mut Smpc, code: u8) -> Effect {
    write(chip, reg::SF, 1);
    write(chip, reg::COMREG, code);
    assert_eq!(chip.read(reg::SF), Some(1));
    let effect = advance(chip, 100, Inputs::default());
    assert_eq!(chip.read(reg::SF), Some(0));
    assert_eq!(chip.read(reg::OREG0 + 62), Some(code));
    effect
}

#[test]
fn every_command_has_the_manual_code_and_effect() {
    let table = [
        (0x00, Effect::Master(true)),
        (0x02, Effect::Slave(true)),
        (0x03, Effect::Slave(false)),
        (0x06, Effect::Sound(true)),
        (0x07, Effect::Sound(false)),
        (0x08, Effect::CdBlock(true)),
        (0x09, Effect::CdBlock(false)),
        (0x0D, Effect::SystemReset),
        (0x0E, Effect::ClockChange(true)),
        (0x0F, Effect::ClockChange(false)),
        (0x16, Effect::None),
        (0x17, Effect::None),
        (0x18, Effect::Nmi),
        (0x19, Effect::None),
        (0x1A, Effect::None),
    ];
    let commands = Command::ALL
        .into_iter()
        .filter(|command| *command != Command::Intback);
    for ((code, effect), command) in table.into_iter().zip(commands) {
        assert_eq!(command as u8, code);
        assert_eq!(Command::from_code(code), Some(command));
        assert_eq!(run(&mut smpc(), code), effect);
    }
    assert_eq!(Command::from_code(0x10), Some(Command::Intback));
    assert_eq!(Command::from_code(0x01), None);
}

#[test]
fn the_longest_times_follow_table_2_1() {
    let limit = |command: Command| MAXIMUM_MICROSECONDS[command.index()];
    assert_eq!(limit(Command::Sshon), 30);
    assert_eq!(limit(Command::Cdoff), 40);
    assert_eq!(limit(Command::Settime), 70);
    assert_eq!(limit(Command::Setsmem), 40);
    assert_eq!(limit(Command::Intback), 320_000);
    assert_eq!(limit(Command::Sysres), 100_000);
}

#[test]
fn a_command_ends_only_when_its_duration_has_passed() {
    let mut chip = smpc();
    write(&mut chip, reg::SF, 1);
    write(&mut chip, reg::COMREG, Command::Nmireq as u8);
    assert_eq!(advance(&mut chip, 99, Inputs::default()), Effect::None);
    assert!(chip.state().busy);
    assert_eq!(advance(&mut chip, 1, Inputs::default()), Effect::Nmi);
    assert!(!chip.state().busy);
    assert_eq!(advance(&mut chip, 1000, Inputs::default()), Effect::None);
}

#[test]
fn setsmem_stores_the_first_four_parameters() {
    let mut chip = smpc();
    for (offset, value) in [(0x01, 0x11), (0x03, 0x22), (0x05, 0x33), (0x07, 0x44)] {
        write(&mut chip, offset, value);
    }
    run(&mut chip, 0x17);
    assert_eq!(chip.state().memory, [0x11, 0x22, 0x33, 0x44]);
}

#[test]
fn the_reset_button_is_disabled_at_power_on() {
    let mut chip = smpc();
    assert!(!chip.state().reset_enabled);
    run(&mut chip, 0x19);
    assert!(chip.state().reset_enabled);
    run(&mut chip, 0x1A);
    assert!(!chip.state().reset_enabled);
}

#[test]
fn even_addresses_and_write_only_registers_have_no_value() {
    let chip = smpc();
    for offset in [0x20, 0x22, 0x60, 0x01, 0x1F, 0x79, 0x7D, 0x7F] {
        assert_eq!(chip.read(offset), None);
    }
}

#[test]
fn area_codes_and_video_standards_follow_the_manual() {
    let table = [
        (Area::Japan, 0x1, false),
        (Area::AsiaNtsc, 0x2, false),
        (Area::NorthAmerica, 0x4, false),
        (Area::CentralSouthAmericaNtsc, 0x5, false),
        (Area::Korea, 0x6, false),
        (Area::AsiaPal, 0xA, true),
        (Area::EuropePal, 0xC, true),
        (Area::CentralSouthAmericaPal, 0xD, true),
    ];
    for (area, code, pal) in table {
        assert_eq!(area as u8, code);
        assert_eq!(area.is_pal(), pal);
    }
}

#[test]
fn state_survives_a_save_and_rejects_values_outside_the_registers() {
    let mut chip = smpc();
    write(&mut chip, reg::DDR2, 0x55);
    run(&mut chip, 0x19);
    let mut saved = SmpcState::power_on();
    chip.save_scalars(&mut saved);
    assert!(Smpc::validate(&saved, chip.config()).is_ok());
    let mut other = smpc();
    other.load_scalars(&saved);
    assert_eq!(other.state(), chip.state());
    saved.iosel = 4;
    assert!(Smpc::validate(&saved, chip.config()).is_err());
}

/// Issue INTBACK with the two parameters and run it to its status block.
fn intback(chip: &mut Smpc, ireg0: u8, ireg1: u8, inputs: Inputs) -> Effect {
    write(chip, reg::IREG0, ireg0);
    write(chip, reg::IREG0 + 2, ireg1);
    write(chip, reg::IREG0 + 4, 0xF0);
    write(chip, reg::SF, 1);
    write(chip, reg::COMREG, Command::Intback as u8);
    advance(chip, 100, inputs)
}

#[test]
fn intback_reports_the_status_block_of_pages_39_to_41() {
    let mut chip = smpc();
    for (offset, value) in [(0x01, 0x11), (0x03, 0x22), (0x05, 0x33), (0x07, 0x44)] {
        write(&mut chip, offset, value);
    }
    run(&mut chip, 0x17);
    let inputs = Inputs {
        dots_352: true,
        sound_reset: true,
        cd_reset: true,
        cartridge: 2,
    };
    let effect = intback(&mut chip, 1, 0, inputs);
    assert_eq!(effect, Effect::SystemManagerInterrupt);
    let state = chip.state();
    // The clock was never set and the reset button is disabled.
    assert_eq!(state.oreg[0], 0x40);
    assert_eq!(state.oreg[1..8], state.clock);
    assert_eq!(state.oreg[8..12], [2, 1, 0x7E, 0]);
    assert_eq!(state.oreg[12..16], [0x11, 0x22, 0x33, 0x44]);
    assert_eq!(state.oreg[31], 0x10);
    assert_eq!(state.sr, 0x4F);
    assert!(!state.busy);
}

#[test]
fn each_command_takes_its_configured_time_and_then_gives_its_effect() {
    let durations: [u32; 16] = core::array::from_fn(|at| 10 + u32::try_from(at).unwrap_or(0));
    for (command, duration) in Command::ALL.into_iter().zip(durations) {
        let mut chip = Smpc::new(Config {
            area: Area::Japan,
            durations,
        });
        write(&mut chip, reg::IREG0, 1);
        write(&mut chip, reg::SF, 1);
        write(&mut chip, reg::COMREG, command as u8);
        let before = *chip.state();
        assert_eq!(
            advance(&mut chip, duration - 1, Inputs::default()),
            Effect::None,
            "{command:?}"
        );
        // Nothing but the time changes before the end.
        let waiting = SmpcState {
            remaining: before.remaining,
            frame_time: before.frame_time,
            ..*chip.state()
        };
        assert_eq!(waiting, before, "{command:?}");
        advance(&mut chip, 1, Inputs::default());
        assert!(!chip.state().busy, "{command:?}");
        assert_eq!(chip.state().oreg[31], command as u8);
    }
}

#[test]
fn intback_gives_the_area_and_the_system_flags_of_the_board() {
    for area in [
        Area::Japan,
        Area::AsiaNtsc,
        Area::NorthAmerica,
        Area::CentralSouthAmericaNtsc,
        Area::Korea,
        Area::AsiaPal,
        Area::EuropePal,
        Area::CentralSouthAmericaPal,
    ] {
        let mut chip = Smpc::new(Config {
            area,
            durations: [100; 16],
        });
        intback(&mut chip, 1, 0, Inputs::default());
        assert_eq!(chip.state().oreg[9], area as u8);
        // DOTSEL is 0; no part is in reset; the fixed bits read 1.
        assert_eq!(chip.state().oreg[10..12], [0x3F, 0x40]);
        let sound_reset = Inputs {
            sound_reset: true,
            ..Inputs::default()
        };
        intback(&mut chip, 1, 0, sound_reset);
        assert_eq!(chip.state().oreg[10..12], [0x3E, 0x40]);
        let cd_reset = Inputs {
            cd_reset: true,
            ..Inputs::default()
        };
        intback(&mut chip, 1, 0, cd_reset);
        assert_eq!(chip.state().oreg[10..12], [0x3F, 0]);
    }
}

#[test]
fn a_command_written_during_another_waits_for_its_end() {
    let mut chip = smpc();
    write(&mut chip, reg::SF, 1);
    write(&mut chip, reg::COMREG, Command::Sysres as u8);
    advance(&mut chip, 60, Inputs::default());
    write(&mut chip, reg::COMREG, Command::Nmireq as u8);
    let effect = advance(&mut chip, 40, Inputs::default());
    assert_eq!(effect, Effect::SystemReset);
    assert_eq!(advance(&mut chip, 99, Inputs::default()), Effect::None);
    assert_eq!(advance(&mut chip, 1, Inputs::default()), Effect::Nmi);
    assert_eq!(chip.next_event(), None);
}

#[test]
fn an_undefined_code_only_ends() {
    for (code, echo) in [(0x01, 0x01), (0x1F, 0x1F), (0x20, 0x19)] {
        let mut chip = smpc();
        run(&mut chip, 0x19);
        write(&mut chip, reg::SF, 1);
        write(&mut chip, reg::COMREG, code);
        assert_eq!(advance(&mut chip, 100, Inputs::default()), Effect::None);
        assert!(!chip.state().busy);
        assert_eq!(chip.state().oreg[31], echo);
    }
}

#[test]
fn the_reset_button_gives_one_nmi_per_press() {
    let mut chip = smpc();
    let hold = |chip: &mut Smpc, frames: usize| -> usize {
        (0..frames)
            .filter(|_| {
                chip.set_blank(false, true);
                chip.set_blank(true, true) == Effect::Nmi
            })
            .count()
    };
    assert_eq!(hold(&mut chip, 10), 0);
    assert_eq!(chip.read(reg::SR), Some(0x10));
    chip.set_blank(false, false);
    // Between two blanks the status does not change.
    assert_eq!(chip.read(reg::SR), Some(0x10));
    chip.set_blank(true, false);
    assert_eq!(chip.read(reg::SR), Some(0));
    run(&mut chip, 0x19);
    assert_eq!(hold(&mut chip, 2), 0);
    assert_eq!(hold(&mut chip, 20), 1);
}

#[test]
fn a_power_cycle_keeps_only_what_the_battery_keeps() {
    let mut chip = smpc();
    write(&mut chip, 0x01, 0x5A);
    run(&mut chip, 0x17);
    run(&mut chip, 0x19);
    write(&mut chip, reg::EXLE, 3);
    chip.power_cycle();
    let expected = SmpcState {
        memory: [0x5A, 0, 0, 0],
        ..SmpcState::power_on()
    };
    assert_eq!(*chip.state(), expected);
}
