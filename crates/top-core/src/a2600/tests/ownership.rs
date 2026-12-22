// SPDX-License-Identifier: MPL-2.0
//! Epoch, admission and rollback rules at the owner's access boundary.
use super::*;

/// A console whose 6507 stands at a granted opcode fetch.
fn quiescent() -> System<A2600> {
    quiescent_with(Config::default())
}

fn quiescent_with(config: Config) -> System<A2600> {
    let mut system = boot(config, &program(&[]));
    let mut at = 1;
    while !system.a2600_debug_quiescent() {
        assert!(at < 32 * CPU_TICKS, "reset ends within 32 cycles");
        play(&mut system, at);
        at += CPU_TICKS;
    }
    system
}

#[test]
fn a2600_failed_admissions_leave_the_queue_and_history_alone() {
    let mut system = quiescent();
    let now = system.cut();
    let later = Time::md(now.edge + LINE_TICKS);
    let submit = |system: &mut System<A2600>, at| {
        system.a2600_submit_switch(at, ConsoleSwitch::Select, true)
    };
    for n in 1..=u64::from(HOST_SLOTS) {
        submit(&mut system, later).unwrap();
        assert_eq!(system.history_stamp().admissions(), n);
    }
    assert_eq!(system.debug_epoch(), 0);

    let before = system.history_stamp();
    let state = positional(&system);
    for (at, error) in [
        (later, SubmitError::Full),
        (Time::md(now.edge - 1), SubmitError::Past),
        (Time::md(MAX_CUT), SubmitError::Invalid),
        (Time::drive(later.edge), SubmitError::Invalid),
    ] {
        assert_eq!(submit(&mut system, at), Err(error));
        assert!(system.history_stamp() == before);
        assert_eq!(positional(&system), state);
    }
}

#[test]
fn a2600_provisional_machine_refuses_admissions_and_mutations() {
    let mut system = quiescent_with(Config {
        controllers: [Controller::Joystick, Controller::SaveKey],
        ..Config::default()
    });
    // A confirmed copy that differs from the blank EEPROM leaves it dirty.
    let saved = vec![0; EEPROM_LEN];
    system.a2600_confirm_eeprom(&saved).unwrap();
    assert!(system.a2600_eeprom_dirty().is_some());
    let before = system.history_stamp();
    let state = positional(&system);
    let _ = system.access(&owner::KEY).begin_pass();
    assert_eq!(
        system.a2600_submit_switch(before.cut(), ConsoleSwitch::Reset, true),
        Err(SubmitError::Invalid)
    );
    assert_eq!(
        system.a2600_debug_write(&[A2600MemoryWrite {
            space: A2600Memory::Ram,
            offset: 0,
            bytes: vec![0; RAM_LEN],
        }]),
        Err(A2600MutationError::Provisional)
    );
    assert_eq!(
        system.a2600_debug_poke(&[(DebugRegister::A, 1)]),
        Err(A2600MutationError::Provisional)
    );
    assert!(!system.a2600_poke_ram(0x80, 1));
    assert!(!system.a2600_debug_quiescent());
    assert!(system.a2600_eeprom_dirty().is_none());
    assert_eq!(
        system.a2600_confirm_eeprom(&saved),
        Err(StateError::Provisional)
    );
    system.access(&owner::KEY).begin_pass().commit(before.cut());
    assert!(system.a2600_eeprom_dirty().is_some());
    assert!(system.history_stamp() == before);
    assert_eq!(positional(&system), state);
}

#[test]
fn a2600_only_a_changing_mutation_advances_the_epoch_once() {
    let mut system = quiescent();
    let ram = system.a2600_memory(A2600Memory::Ram).to_vec();
    let write = |offset: usize, bytes: Vec<u8>| A2600MemoryWrite {
        space: A2600Memory::Ram,
        offset: offset as u64,
        bytes,
    };
    let state = positional(&system);
    let a = system.a2600_debug_register(DebugRegister::A);

    // No-ops: equal bytes, an empty range, an equal register, an equal poke.
    assert_eq!(system.a2600_debug_write(&[]), Ok(vec![]));
    assert_eq!(
        system.a2600_debug_write(&[write(0, ram.clone()), write(3, vec![])]),
        Ok(vec![])
    );
    assert_eq!(
        system.a2600_debug_poke(&[(DebugRegister::A, u32::from(a))]),
        Ok(vec![])
    );
    assert!(!system.a2600_poke_ram(0x80, ram[0]));
    // Refusals: a valid change in the same batch is not applied either.
    for writes in [
        vec![write(0, vec![!ram[0]]), write(RAM_LEN, vec![0])],
        vec![write(4, vec![!ram[4], 0]), write(5, vec![0])],
    ] {
        assert_eq!(
            system.a2600_debug_write(&writes),
            Err(A2600MutationError::InvalidTarget)
        );
    }
    assert_eq!(
        system.a2600_debug_poke(&[
            (DebugRegister::A, u32::from(!a & 0xff)),
            (DebugRegister::X, 0x100)
        ]),
        Err(A2600MutationError::InvalidTarget)
    );
    assert_eq!(system.a2600_debug_epoch(), 0);
    assert_eq!(positional(&system), state);

    // One changing batch is one epoch, whatever its size.
    let changes = system
        .a2600_debug_write(&[write(0, vec![!ram[0]]), write(9, vec![!ram[9]])])
        .unwrap();
    assert_eq!(changes.len(), 2);
    assert_eq!(system.a2600_debug_epoch(), 1);
    assert!(system.a2600_poke_ram(0x80, ram[0]));
    assert_eq!(system.a2600_debug_epoch(), 2);
    system
        .a2600_debug_poke(&[(DebugRegister::A, u32::from(!a & 0xff))])
        .unwrap();
    assert_eq!(system.a2600_debug_epoch(), 3);
    assert_eq!(system.history_stamp().admissions(), 0);
}

#[test]
fn a2600_failed_decoding_keeps_the_history_and_a_load_advances_it() {
    let mut system = quiescent();
    system
        .a2600_submit_switch(system.cut(), ConsoleSwitch::Reset, true)
        .unwrap();
    let before = system.history_stamp();
    let state = positional(&system);
    let saved = file(&system);
    let mut tools = system.a2600_file_tools().unwrap();
    let mut scratch = system.state_scratch();

    let mut damaged = saved.clone();
    *damaged.last_mut().unwrap() ^= 1;
    for bytes in [&damaged[..], &saved[..saved.len() - 1], &[]] {
        assert!(system.a2600_load_file(bytes, &mut tools).is_err());
        assert!(system.history_stamp() == before);
        assert_eq!(positional(&system), state);
    }
    assert_eq!(
        system.a2600_decode(&state[1..], &mut scratch),
        Err(StateError::Layout)
    );
    assert!(system.history_stamp() == before);

    system.a2600_load_file(&saved, &mut tools).unwrap();
    assert_eq!(system.debug_epoch(), 1);
    system.a2600_decode(&state, &mut scratch).unwrap();
    assert_eq!(system.debug_epoch(), 2);
    assert_eq!(system.history_stamp().admissions(), 1);
    assert_eq!(positional(&system), state);
}

#[test]
fn a2600_repeated_zero_cut_stops_stay_at_the_same_instant() {
    let rom = program(&[0xa9, 0, 0x85, 2, 0xa5, 0x80, 0x02]);
    let mut system = boot(Config::default(), &rom);
    let mut trace = Inspect::trace(
        Trace {
            watch: Some(LINE_TICKS),
            ..Trace::default()
        },
        TableKind::Exact,
    );
    trace.stopping = true;
    let mut workspace = FrameWorkspace {
        recovery: &mut system.slot(),
        equality: &mut system.slot(),
    };
    let target = Time::md(LINE_TICKS + 1);
    let first = system.run_frame_stoppable(&mut trace, target, &mut workspace, None);
    let RunOutcome::Stopped { cut, ref stops } = first.outcome else {
        panic!("{first:?}")
    };
    assert_eq!(cut, Time::md(LINE_TICKS));
    let stamp = system.history_stamp();
    let state = positional(&system);
    let grants = trace.obs.grants.len();
    let cycles = trace.obs.cycles.len();
    // Without a waiver the armed rule stops each new run before any work.
    for _ in 0..3 {
        let again = system.run_frame_stoppable(&mut trace, target, &mut workspace, None);
        assert_eq!(again, first);
        assert!(system.history_stamp() == stamp);
        assert_eq!(positional(&system), state);
        assert_eq!(trace.obs.grants.len(), grants);
        assert_eq!(trace.obs.cycles.len(), cycles);
    }
    trace.resume.replace(stops);
    assert_eq!(
        system
            .run_frame_stoppable(&mut trace, target, &mut workspace, None)
            .outcome,
        RunOutcome::Reached(target)
    );
    assert_eq!(trace.obs.grants.len(), grants + 1);
}
