// SPDX-License-Identifier: MPL-2.0
//! Epoch, admission and rollback rules at the owner's access boundary.

use alloc::{vec, vec::Vec};

use top_time::{A7800Timebase, Time};

use super::{
    A7800, A7800DebugExt, A7800Ext, A7800Memory, A7800MemoryWrite, A7800MutationError,
    A7800StateExt, A7800TimingProfile, DebugRegister, Input, RunError, SRAM_LEN, System, owner,
    ports::HOST_SLOTS,
    tests::{fixture, tamper},
};
use crate::SubmitError;

/// A console in an idle loop whose Sally stands between two instructions.
fn quiescent() -> System<A7800> {
    let mut system = fixture(A7800TimingProfile::Ntsc, &[0x4c, 0, 0xf0]);
    let mut at = 1;
    while !system.a7800_debug_quiescent() {
        assert!(at < 64 * A7800Timebase::CPU_SLOW, "reset ends");
        system.a7800_run_until(Time::a7800(at)).unwrap();
        at += 1;
    }
    system
}

fn positional(system: &System<A7800>) -> Vec<u8> {
    let mut state = vec![0; system.a7800_positional_len()];
    system
        .a7800_encode(&mut state, &mut system.state_scratch())
        .unwrap();
    state
}

fn sram(offset: usize, bytes: Vec<u8>) -> A7800MemoryWrite {
    A7800MemoryWrite {
        space: A7800Memory::BaseRam,
        offset: offset as u64,
        bytes,
    }
}

const PRESS: Input = Input::Pause { pressed: true };

#[test]
fn a7800_failed_admissions_leave_the_queue_and_history_alone() {
    let mut system = quiescent();
    let now = system.cut();
    let later = Time::a7800(now.edge + A7800Timebase::MARIA_LINE);
    for n in 1..=HOST_SLOTS as u64 {
        system.a7800_submit_input(later, PRESS).unwrap();
        assert_eq!(system.history_stamp().admissions(), n);
    }
    assert_eq!(system.a7800_debug_epoch(), 0);

    let before = system.history_stamp();
    let state = positional(&system);
    for (at, input, error) in [
        (later, PRESS, SubmitError::Full),
        (Time::a7800(now.edge - 1), PRESS, SubmitError::Past),
        (Time::drive(later.edge), PRESS, SubmitError::Invalid),
        (
            later,
            Input::Pad {
                port: 2,
                buttons: 1,
            },
            SubmitError::Invalid,
        ),
    ] {
        assert_eq!(system.a7800_submit_input(at, input), Err(error));
        assert!(system.history_stamp() == before);
        assert_eq!(positional(&system), state);
    }
}

#[test]
fn a7800_provisional_machine_refuses_every_change_and_run() {
    let mut system = quiescent();
    let before = system.history_stamp();
    let state = positional(&system);
    let value = system.a7800_sram()[0];
    let _ = system.access(&owner::KEY).begin_pass();
    assert_eq!(
        system.a7800_submit_input(before.cut(), PRESS),
        Err(SubmitError::Invalid)
    );
    assert_eq!(
        system.a7800_debug_write(&[sram(0, vec![!value])]),
        Err(A7800MutationError::Provisional)
    );
    assert_eq!(
        system.a7800_debug_poke(&[(DebugRegister::A, 1)]),
        Err(A7800MutationError::Provisional)
    );
    assert!(!system.a7800_edit_sram(0, !value));
    assert!(!system.a7800_debug_quiescent());
    assert!(matches!(
        system.a7800_run_until(Time::a7800(before.cut().edge + 1)),
        Err(RunError::State(_))
    ));
    tamper(&mut system, |_| ());
    assert!(system.history_stamp() == before);
    assert_eq!(positional(&system), state);
}

#[test]
fn a7800_only_a_changing_mutation_advances_the_epoch_once() {
    let mut system = quiescent();
    let ram = system.a7800_sram().to_vec();
    let state = positional(&system);
    let a = system.a7800_debug_register(DebugRegister::A);

    // Equal bytes, an empty range and an equal register are no change.
    assert_eq!(
        system.a7800_debug_write(&[sram(0, ram.clone()), sram(3, vec![])]),
        Ok(vec![])
    );
    assert_eq!(
        system.a7800_debug_poke(&[(DebugRegister::A, u32::from(a))]),
        Ok(vec![])
    );
    // A refused batch applies none of its valid changes.
    for writes in [
        [sram(0, vec![!ram[0]]), sram(SRAM_LEN, vec![0])],
        [sram(4, vec![!ram[4], 0]), sram(5, vec![0])],
    ] {
        assert_eq!(
            system.a7800_debug_write(&writes),
            Err(A7800MutationError::InvalidTarget)
        );
    }
    assert_eq!(
        system.a7800_debug_poke(&[
            (DebugRegister::A, u32::from(!a & 0xff)),
            (DebugRegister::X, 0x100),
        ]),
        Err(A7800MutationError::InvalidTarget)
    );
    assert_eq!(system.a7800_debug_epoch(), 0);
    assert_eq!(positional(&system), state);

    // One changing batch is one epoch, whatever its size.
    let changes = system
        .a7800_debug_write(&[sram(0, vec![!ram[0]]), sram(9, vec![!ram[9]])])
        .unwrap();
    assert_eq!(changes.len(), 2);
    assert_eq!(system.a7800_debug_epoch(), 1);
    system
        .a7800_debug_poke(&[(DebugRegister::A, u32::from(!a & 0xff))])
        .unwrap();
    assert_eq!(system.a7800_debug_epoch(), 2);
    assert_eq!(system.history_stamp().admissions(), 0);
}

#[test]
fn a7800_held_sram_patches_change_one_byte_and_keep_the_history() {
    let mut system = quiescent();
    let before = system.history_stamp();
    let mut expected = system.a7800_sram().to_vec();
    for offset in [0, 0x123, SRAM_LEN - 1] {
        expected[offset] = !expected[offset];
        assert!(system.a7800_edit_sram(offset, expected[offset]));
        // Holding the same value is still an accepted patch.
        assert!(system.a7800_edit_sram(offset, expected[offset]));
        assert_eq!(system.a7800_sram(), expected);
    }
    assert!(!system.a7800_edit_sram(SRAM_LEN, 0));
    assert_eq!(system.a7800_sram(), expected);
    assert!(system.history_stamp() == before);
}

#[test]
fn a7800_failed_decoding_keeps_the_history_and_a_load_advances_it() {
    let mut system = quiescent();
    let before = system.history_stamp();
    let state = positional(&system);
    let mut tools = system.a7800_file_tools().unwrap();
    let mut saved = vec![0; tools.bound];
    let len = system.a7800_save_file(&mut saved, &mut tools).unwrap();
    saved.truncate(len);
    let mut scratch = system.state_scratch();

    for bytes in [&saved[..len - 1], &[]] {
        assert!(system.a7800_load_file(bytes, &mut tools).is_err());
        assert!(system.history_stamp() == before);
        assert_eq!(positional(&system), state);
    }
    assert!(system.a7800_decode(&state[1..], &mut scratch).is_err());
    assert!(system.history_stamp() == before);

    system.a7800_load_file(&saved, &mut tools).unwrap();
    assert_eq!(system.a7800_debug_epoch(), 1);
    system.a7800_decode(&state, &mut scratch).unwrap();
    assert_eq!(system.a7800_debug_epoch(), 2);
    assert_eq!(positional(&system), state);
}
