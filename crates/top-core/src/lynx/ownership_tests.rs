// SPDX-License-Identifier: MPL-2.0
//! Epoch, admission and rollback rules at the owner's access boundary.

use alloc::{vec, vec::Vec};

use top_time::Time;

use super::{
    Lynx, LynxDebugExt, LynxDebugRegister, LynxExt, LynxInput, LynxMemorySpace, LynxMemoryWrite,
    LynxModel, LynxMutationError, LynxStateExt,
    board::HOST_SLOTS,
    owner,
    tests::{boot, positional, until},
};
use crate::{Play, RunOutcome, SubmitError, System};

/// A console in an idle loop whose CPU stands between two instructions.
fn quiescent() -> System<Lynx> {
    let mut system = boot(LynxModel::LynxII, 1, &[0x4c, 0x00, 0xfe], &vec![0; 65536]);
    let mut at = 256;
    until(&mut system, at);
    while !system.lynx_debug_quiescent() {
        at += 1;
        assert!(at < 512, "the loop reaches an instruction boundary");
        until(&mut system, at);
    }
    system
}

fn dram(offset: u64, bytes: Vec<u8>) -> LynxMemoryWrite {
    LynxMemoryWrite {
        space: LynxMemorySpace::Dram,
        offset,
        bytes,
    }
}

const PRESS: LynxInput = LynxInput::Pad {
    buttons: 1,
    pause: false,
};

#[test]
fn lynx_failed_admissions_leave_the_queue_and_history_alone() {
    let mut system = quiescent();
    let now = system.cut();
    let later = Time::lynx(now.edge + 1_000);
    for n in 1..=HOST_SLOTS as u64 {
        system.submit_lynx(later, PRESS).unwrap();
        assert_eq!(system.history_stamp().admissions(), n);
    }
    assert_eq!(system.lynx_debug_epoch(), 0);

    let before = system.history_stamp();
    let state = positional(&system);
    for (at, error) in [
        (later, SubmitError::Full),
        (Time::lynx(now.edge - 1), SubmitError::Past),
        (Time::drive(later.edge), SubmitError::Invalid),
        (Time::lynx(u64::MAX), SubmitError::Invalid),
    ] {
        assert_eq!(system.submit_lynx(at, PRESS), Err(error));
        assert!(system.history_stamp() == before);
        assert_eq!(positional(&system), state);
    }
}

#[test]
fn lynx_provisional_machine_refuses_every_change_and_run() {
    let mut system = quiescent();
    let mut recovery = system.slot();
    let mut slot = system.slot();
    system.save(&mut recovery).unwrap();
    let before = system.history_stamp();
    let state = positional(&system);
    let value = system.lynx_ram()[0];
    let _ = system.access(&owner::KEY).begin_pass();

    assert_eq!(
        system.submit_lynx(before.cut(), PRESS),
        Err(SubmitError::Invalid)
    );
    assert_eq!(
        system.lynx_debug_write_memory(&[dram(0, vec![!value])]),
        Err(LynxMutationError::Provisional)
    );
    assert_eq!(
        system.lynx_debug_poke_registers(&[(LynxDebugRegister::A, 1)]),
        Err(LynxMutationError::Provisional)
    );
    assert!(!system.lynx_patch_rom(&[(0, 0, 0, 0xff)]));
    system.lynx_write_dram(0, !value);
    system.lynx_reset();
    assert!(!system.lynx_debug_quiescent());
    let next = Time::lynx(before.cut().edge + 1);
    assert!(matches!(
        system.run_until(&mut Play, next, &mut slot),
        RunOutcome::StateError(_)
    ));
    assert_eq!(system.lynx_ram()[0], value);
    assert!(system.history_stamp() == before);

    system
        .access(&owner::KEY)
        .restore_recovery(&mut recovery)
        .unwrap();
    assert!(system.history_stamp() == before);
    assert_eq!(positional(&system), state);
}

#[test]
fn lynx_only_a_changing_mutation_advances_the_epoch_once() {
    let mut system = quiescent();
    let ram = system.lynx_ram().to_vec();
    let state = positional(&system);
    let a = system.lynx_debug_register(LynxDebugRegister::A);

    // Equal bytes, an empty range and an equal register are no change.
    assert_eq!(
        system.lynx_debug_write_memory(&[dram(0, ram[..8].to_vec()), dram(9, vec![])]),
        Ok(vec![])
    );
    assert_eq!(
        system.lynx_debug_poke_registers(&[(LynxDebugRegister::A, u32::from(a))]),
        Ok(vec![])
    );
    // A refused batch applies none of its valid changes.
    for writes in [
        [dram(0, vec![!ram[0]]), dram(0x1_0000, vec![0])],
        [dram(4, vec![!ram[4], 0]), dram(5, vec![0])],
    ] {
        assert_eq!(
            system.lynx_debug_write_memory(&writes),
            Err(LynxMutationError::InvalidTarget)
        );
    }
    assert_eq!(system.lynx_debug_epoch(), 0);
    assert_eq!(positional(&system), state);

    // One changing batch is one epoch, whatever its size.
    let changes = system
        .lynx_debug_write_memory(&[dram(0, vec![!ram[0]]), dram(9, vec![!ram[9]])])
        .unwrap();
    assert_eq!(changes.len(), 2);
    assert_eq!(system.lynx_debug_epoch(), 1);
    system
        .lynx_debug_poke_registers(&[(LynxDebugRegister::A, u32::from(!a & 0xff))])
        .unwrap();
    assert_eq!(system.lynx_debug_epoch(), 2);
    system.lynx_reset();
    assert_eq!(system.lynx_debug_epoch(), 3);
    assert_eq!(system.history_stamp().admissions(), 0);
}

#[test]
fn lynx_failed_decoding_keeps_the_history_and_a_load_advances_it() {
    let mut system = quiescent();
    let before = system.history_stamp();
    let state = positional(&system);
    let mut tools = system.lynx_file_tools().unwrap();
    let mut saved = vec![0; tools.bound];
    let len = system.lynx_save_file(&mut saved, &mut tools).unwrap();
    saved.truncate(len);
    let mut scratch = system.state_scratch();

    for bytes in [&saved[..len - 1], &[]] {
        assert!(system.lynx_load_file(bytes, &mut tools).is_err());
        assert!(system.history_stamp() == before);
        assert_eq!(positional(&system), state);
    }
    assert!(system.lynx_decode(&state[1..], &mut scratch).is_err());
    assert!(system.history_stamp() == before);

    system.lynx_load_file(&saved, &mut tools).unwrap();
    assert_eq!(system.lynx_debug_epoch(), 1);
    system.lynx_decode(&state, &mut scratch).unwrap();
    assert_eq!(system.lynx_debug_epoch(), 2);
    assert_eq!(positional(&system), state);
}
