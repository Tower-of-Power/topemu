// SPDX-License-Identifier: MPL-2.0
//! Epoch, admission and refusal rules at the owner's access boundary.

use super::*;

/// A console idling in the hello cartridge, between two instructions.
fn idle(config: Config) -> System<A5200> {
    let mut sys = boot(config);
    let mut at = 60 * SLOT_TICKS;
    run(&mut sys, at);
    while !sys.a5200_between_instructions() {
        at += 1;
        assert!(at < 80 * SLOT_TICKS, "the idle loop reaches a boundary");
        run(&mut sys, at);
    }
    sys
}

fn positional(sys: &System<A5200>) -> Vec<u8> {
    let mut state = vec![0; sys.a5200_positional_len()];
    sys.a5200_encode(&mut state, &mut sys.state_scratch())
        .unwrap();
    state
}

fn trackball() -> Config {
    Config {
        jacks: [
            Device::Trackball,
            Device::Cx52,
            Device::Disconnected,
            Device::Disconnected,
        ],
        ..Config::default()
    }
}

#[test]
fn a5200_admissions_count_each_queued_input_and_refusals_none() {
    let mut sys = idle(trackball());
    let later = Time::md(sys.cut().edge + LINE_TICKS);
    sys.a5200_input(Some(later), Input::WarmReset).unwrap();
    assert_eq!(sys.history_stamp().admissions(), 1);
    // A report queues its buttons and its motion.
    sys.a5200_trackball_report(later, 0, [3, -2], [true, false])
        .unwrap();
    assert_eq!(sys.history_stamp().admissions(), 3);
    assert_eq!(sys.a5200_debug_epoch(), 0);

    while sys.a5200_input(Some(later), Input::WarmReset).is_ok() {}
    let before = sys.history_stamp();
    let state = positional(&sys);
    let past = Time::md(sys.cut().edge - 1);
    for (at, input, error) in [
        (later, Input::WarmReset, Error::QueueFull),
        (past, Input::WarmReset, Error::InputTime),
        (Time::drive(later.edge), Input::WarmReset, Error::InputTime),
        (
            later,
            Input::Trackball {
                port: 1,
                delta: [0; 2],
            },
            Error::ControllerPort,
        ),
    ] {
        assert_eq!(sys.a5200_input(Some(at), input), Err(error));
    }
    for (at, port, error) in [
        (later, 0, Error::QueueFull),
        (past, 0, Error::InputTime),
        (later, 1, Error::ControllerPort),
    ] {
        assert_eq!(
            sys.a5200_trackball_report(at, port, [1; 2], [false; 2]),
            Err(error)
        );
    }
    assert!(sys.history_stamp() == before);
    assert_eq!(positional(&sys), state);
}

#[test]
fn a5200_provisional_machine_refuses_every_change() {
    let mut sys = idle(trackball());
    let before = sys.history_stamp();
    let state = positional(&sys);
    let value = sys.a5200_dram()[0];
    let refused = Error::State(StateError::Provisional);
    let _ = sys.access(&owner::KEY).begin_pass();
    assert_eq!(sys.a5200_input(None, Input::WarmReset), Err(refused));
    assert_eq!(
        sys.a5200_trackball_report(before.cut(), 0, [1; 2], [true; 2]),
        Err(refused)
    );
    assert_eq!(
        sys.a5200_debug_write(&[(0, vec![!value])]),
        Err(MutationError::Provisional)
    );
    assert_eq!(
        sys.a5200_debug_poke(&[(DebugRegister::A, 1)]),
        Err(MutationError::Provisional)
    );
    assert!(!sys.a5200_write_dram(0, !value));
    assert!(!sys.a5200_debug_canonical());
    sys.access(&owner::KEY).begin_pass().commit(before.cut());
    assert!(sys.history_stamp() == before);
    assert_eq!(positional(&sys), state);
}

#[test]
fn a5200_only_a_changing_edit_advances_the_epoch_once() {
    let mut sys = idle(Config::default());
    let ram = sys.a5200_dram().to_vec();
    let state = positional(&sys);
    let a = sys.a5200_debug_register(DebugRegister::A);

    assert_eq!(sys.a5200_debug_write(&[(0, ram.clone())]), Ok(false));
    assert_eq!(
        sys.a5200_debug_poke(&[(DebugRegister::A, u32::from(a))]),
        Ok(vec![])
    );
    // A refused batch applies none of its valid changes.
    for writes in [
        [(0, vec![!ram[0]]), (ram.len(), vec![0])],
        [(4, vec![!ram[4], 0]), (5, vec![0])],
    ] {
        assert_eq!(
            sys.a5200_debug_write(&writes),
            Err(MutationError::InvalidTarget)
        );
    }
    assert_eq!(
        sys.a5200_debug_poke(&[
            (DebugRegister::A, u32::from(!a & 0xff)),
            (DebugRegister::X, 0x100),
        ]),
        Err(MutationError::InvalidTarget)
    );
    assert_eq!(sys.a5200_debug_epoch(), 0);
    assert_eq!(positional(&sys), state);

    assert_eq!(
        sys.a5200_debug_write(&[(0, vec![!ram[0]]), (9, vec![!ram[9]])]),
        Ok(true)
    );
    assert_eq!(sys.a5200_debug_epoch(), 1);
    sys.a5200_debug_poke(&[(DebugRegister::A, u32::from(!a & 0xff))])
        .unwrap();
    assert_eq!(sys.a5200_debug_epoch(), 2);
    assert_eq!(sys.history_stamp().admissions(), 0);
}

#[test]
fn a5200_held_dram_patches_change_one_byte_and_keep_the_history() {
    let mut sys = idle(Config::default());
    let before = sys.history_stamp();
    let mut expected = sys.a5200_dram().to_vec();
    for address in [0_u16, 0x0fff, 0x1000, 0x3fff] {
        let byte = &mut expected[usize::from(address)];
        *byte = !*byte;
        assert!(sys.a5200_write_dram(address, *byte));
        // Holding the same value is still an accepted patch.
        assert!(sys.a5200_write_dram(address, *byte));
        assert_eq!(sys.a5200_dram(), expected);
    }
    assert!(!sys.a5200_write_dram(0x4000, 0));
    assert_eq!(sys.a5200_dram(), expected);
    assert!(sys.history_stamp() == before);
}

#[test]
fn a5200_failed_decoding_keeps_the_history_and_a_load_advances_it() {
    let mut sys = idle(Config::default());
    let before = sys.history_stamp();
    let state = positional(&sys);
    let mut tools = sys.a5200_file_tools().unwrap();
    let mut saved = vec![0; tools.bound];
    let len = sys.a5200_save_file(&mut saved, &mut tools).unwrap();
    let mut scratch = sys.state_scratch();

    assert!(sys.a5200_load_file(&saved[..len - 1], &mut tools).is_err());
    assert!(sys.a5200_decode(&state[1..], &mut scratch).is_err());
    assert!(sys.history_stamp() == before);
    assert_eq!(positional(&sys), state);

    sys.a5200_load_file(&saved[..len], &mut tools).unwrap();
    assert_eq!(sys.a5200_debug_epoch(), 1);
    sys.a5200_decode(&state, &mut scratch).unwrap();
    assert_eq!(sys.a5200_debug_epoch(), 2);
    assert_eq!(positional(&sys), state);
}
