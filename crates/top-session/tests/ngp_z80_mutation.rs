// SPDX-License-Identifier: MPL-2.0
//! Register pokes and memory edits on the sound Z80 (F-NGP-DBG1f, `docs/debug-mutation.md`
//! §4.2 and §4.3): admission between instructions, edits through the Z80's own map, undo and
//! redo on the CPU that made the change, and the refusals.
#[path = "support/ngp_z80.rs"]
mod z80;

use top_core::Time;
use top_host_api::{
    DebugError, MutationChange, MutationOrigin, NgpProbeExt, Probe, StepUnit, TraceConfig,
    TraceCpuMask,
};
use top_session::{
    NGP_SHARED_RAM, NGP_SOUND_Z80, NGP_SOUND_Z80_SPACE, NgpDebugSession, TLCS900H, TLCS900H_SPACE,
};
use z80::{
    FAR, Sound, breakpoint, reached, session as fixture, starts_at, stopped, z80_byte, z80_poke,
    z80_reg,
};

const FIRST: u32 = 0x0000;
const LOAD_A: u32 = 0x0003;
const IDLE: u32 = 0x0010;
const ELSEWHERE: u32 = 0x0020;

/// The sound program: a store, a jump to the idle loop, and a second program that a poke of
/// the program counter moves the Z80 to.
const PROGRAM: Sound = &[
    (0x0000, &[0x31, 0x00, 0x10]), // LD SP,1000h
    (0x0003, &[0x3e, 0x55]),       // LD A,55h
    (0x0005, &[0x32, 0x00, 0x0f]), // LD (0F00h),A
    (0x0008, &[0xc3, 0x10, 0x00]), // JP 0010h
    (0x0010, &[0x18, 0xfe]),       // JR $
    (0x0020, &[0x3e, 0xaa]),       // LD A,0AAh
    (0x0022, &[0x32, 0x10, 0x0f]), // LD (0F10h),A
    (0x0025, &[0x18, 0xfe]),       // JR $
];

fn shared_byte(session: &NgpDebugSession, offset: u64) -> u8 {
    let mut out = [0];
    session
        .peek(TLCS900H_SPACE, 0x7000 + offset, &mut out)
        .unwrap();
    out[0]
}

/// A session whose Z80 stands between two instructions of its idle loop, the cut at which
/// a register poke is admitted. Each start of the loop is a cut at which the Z80 has retired
/// one iteration and not begun the next, and a poke that changes nothing says whether it
/// would have been admitted.
fn at_boundary() -> NgpDebugSession {
    boundary_session(false)
}

fn boundary_session(profiler: bool) -> NgpDebugSession {
    let starts = starts_at(PROGRAM, IDLE, 3000);
    assert!(starts.len() > 4, "{} idle iterations", starts.len());
    let mut session = fixture(PROGRAM);
    if profiler {
        session.set_ngp_profiler(true).unwrap();
    }
    for edge in starts {
        reached(&session.run_until(Time::ngp(edge)));
        let a = z80_reg(&session, "A");
        if session.poke_registers(&[z80_poke("A", a)]).is_ok() {
            assert_eq!(
                session.outside_writes(),
                0,
                "a poke of the same value counts nothing"
            );
            return session;
        }
    }
    panic!("the Z80 was never between two instructions at a start edge");
}

/// A session stopped on the first instruction of the sound program, which has begun.
fn at_start() -> NgpDebugSession {
    let mut session = fixture(PROGRAM);
    let id = session.set_rule(breakpoint(FIRST)).unwrap();
    stopped(session.run_until(FAR));
    session.clear_rule(id).unwrap();
    session
}

#[test]
fn the_program_runs_into_its_idle_loop() {
    let mut session = fixture(PROGRAM);
    reached(&session.run_until(FAR));
    assert_eq!(z80_byte(&session, 0xf00), 0x55);
    assert_eq!(z80_reg(&session, "PC"), u64::from(IDLE));
    // The second program has not run.
    assert_eq!(z80_byte(&session, 0xf10), 0);
}

#[test]
fn a_register_poke_is_refused_inside_an_instruction_and_while_the_gate_holds_the_cpu_off() {
    // Stopped on an instruction that has begun: the CPU holds work in flight.
    let mut session = at_start();
    let before = session.registers(NGP_SOUND_Z80).unwrap();
    assert_eq!(
        session.poke_registers(&[z80_poke("BC", 0x1234)]),
        Err(DebugError::Unavailable)
    );
    assert_eq!(session.registers(NGP_SOUND_Z80).unwrap(), before);
    assert_eq!(session.outside_writes(), 0);
    assert!(session.mutation_transcript().unwrap().entries.is_empty());

    // Before the main CPU opens the sound gate the CPU is held off, and a poke would be
    // erased when the gate opens.
    let mut cold = fixture(PROGRAM);
    assert_eq!(
        cold.poke_registers(&[z80_poke("BC", 0x1234)]),
        Err(DebugError::Unavailable)
    );
    assert_eq!(cold.outside_writes(), 0);
}

#[test]
fn a_register_poke_between_instructions_is_one_transcript_entry_with_undo_and_redo() {
    let mut session = at_boundary();
    let pc = z80_reg(&session, "PC");
    let original = session.registers(NGP_SOUND_Z80).unwrap();
    session
        .poke_registers(&[
            z80_poke("A", 0x12),
            z80_poke("BC", 0x3456),
            z80_poke("IFF1", 1),
            z80_poke("IM", 2),
        ])
        .unwrap();
    assert_eq!(z80_reg(&session, "A"), 0x12);
    assert_eq!(z80_reg(&session, "BC"), 0x3456);
    assert_eq!(z80_reg(&session, "IFF1"), 1);
    assert_eq!(z80_reg(&session, "IM"), 2);
    // Nothing else moved, and the main CPU's registers are not the Z80's.
    assert_eq!(z80_reg(&session, "PC"), pc);
    assert_eq!(session.outside_writes(), 1);
    let entry = session
        .mutation_transcript()
        .unwrap()
        .entries
        .pop()
        .unwrap();
    assert_eq!(entry.origin, MutationOrigin::RegisterPoke);
    let names: Vec<&str> = entry
        .changes
        .iter()
        .map(|change| match change {
            MutationChange::Register {
                master,
                name,
                before,
                after,
            } => {
                assert_eq!(*master, NGP_SOUND_Z80);
                assert_ne!(before, after);
                *name
            }
            MutationChange::Memory { .. } => panic!("a register poke changed memory"),
        })
        .collect();
    // The accumulator and the pair certainly changed. An interrupt field that already held
    // the value is no change, so it has no row.
    assert!(names.contains(&"A") && names.contains(&"BC"), "{names:?}");

    // Undo puts every register of the entry back on the Z80, and redo reapplies them.
    session.undo_mutation().unwrap();
    assert_eq!(session.registers(NGP_SOUND_Z80).unwrap(), original);
    session.redo_mutation().unwrap();
    assert_eq!(z80_reg(&session, "A"), 0x12);
    assert_eq!(z80_reg(&session, "BC"), 0x3456);

    // A later poke of the same register makes the older head stale.
    session.undo_mutation().unwrap();
    session.poke_registers(&[z80_poke("BC", 9)]).unwrap();
    assert_eq!(session.redo_mutation(), Err(DebugError::Unavailable));
    assert_eq!(z80_reg(&session, "BC"), 9);

    // Running makes the entries historical.
    let cut = session.cut().edge;
    reached(&session.run_until(Time::ngp(cut + 200)));
    assert!(!session.mutation_transcript().unwrap().can_undo);
    assert_eq!(session.undo_mutation(), Err(DebugError::Unavailable));
    assert_eq!(z80_reg(&session, "BC"), 9);
}

#[test]
fn a_poke_that_changes_nothing_counts_nothing_and_the_main_cpus_names_stay_its_own() {
    let mut session = at_boundary();
    let a = z80_reg(&session, "A");
    session.poke_registers(&[z80_poke("A", a)]).unwrap();
    assert_eq!(session.outside_writes(), 0);
    assert!(session.mutation_transcript().unwrap().entries.is_empty());
    // A register named twice takes its last value, as a single change.
    session
        .poke_registers(&[z80_poke("BC", 1), z80_poke("BC", 2)])
        .unwrap();
    assert_eq!(z80_reg(&session, "BC"), 2);
    let entry = session
        .mutation_transcript()
        .unwrap()
        .entries
        .pop()
        .unwrap();
    assert_eq!(entry.changes.len(), 1);
    // A main-CPU register name is not a Z80 register, and the main CPU's own pokes are
    // refused here as they would be anywhere else but at its gate.
    assert_eq!(
        session.poke_registers(&[z80_poke("XWA.0", 1)]),
        Err(DebugError::InvalidTarget)
    );
    assert_eq!(
        session.poke_registers(&[top_host_api::RegisterPoke {
            master: TLCS900H,
            name: "A",
            value: 1
        }]),
        Err(DebugError::InvalidTarget)
    );
}

#[test]
fn refusals_apply_nothing_on_either_cpu() {
    let mut session = at_boundary();
    let before = session.registers(NGP_SOUND_Z80).unwrap();
    let main = session.registers(TLCS900H).unwrap();
    let writes = session.outside_writes();
    // The internal latches are never named, whatever else the batch holds.
    for latch in ["WZ", "Q", "EI", "P"] {
        assert_eq!(
            session.poke_registers(&[z80_poke("A", 1), z80_poke(latch, 0)]),
            Err(DebugError::Refused),
            "{latch}"
        );
    }
    // Values wider than their register, an interrupt mode above 2 and an unknown name.
    for bad in [
        z80_poke("A", 0x100),
        z80_poke("BC", 0x1_0000),
        z80_poke("PC", 0x1_0000),
        z80_poke("IFF1", 2),
        z80_poke("IM", 3),
        z80_poke("XYZ", 0),
    ] {
        assert_eq!(
            session.poke_registers(&[z80_poke("A", 1), bad]),
            Err(DebugError::InvalidTarget),
            "{}",
            bad.name
        );
    }
    // A batch names one CPU.
    assert_eq!(
        session.poke_registers(&[
            z80_poke("A", 1),
            top_host_api::RegisterPoke {
                master: TLCS900H,
                name: "XWA.0",
                value: 1
            }
        ]),
        Err(DebugError::InvalidTarget)
    );
    let unknown = top_host_api::RegisterPoke {
        master: top_host_api::SourceId(9),
        name: "A",
        value: 0,
    };
    assert_eq!(
        session.poke_registers(&[unknown]),
        Err(DebugError::InvalidTarget)
    );
    assert_eq!(session.registers(NGP_SOUND_Z80).unwrap(), before);
    assert_eq!(session.registers(TLCS900H).unwrap(), main);
    assert_eq!(session.outside_writes(), writes);
}

#[test]
fn a_pc_poke_runs_the_new_address_and_cancels_stale_stop_state() {
    let mut session = at_boundary();
    let armed = session.step(StepUnit::Instruction {
        master: NGP_SOUND_Z80,
    });
    assert!(armed.is_ok() && session.armed());
    session
        .poke_registers(&[z80_poke("PC", u64::from(ELSEWHERE))])
        .unwrap();
    // The armed step is gone, and the location names the new address, not a stale stop.
    assert!(!session.armed());
    assert_eq!(z80_reg(&session, "PC"), u64::from(ELSEWHERE));
    assert_eq!(session.location(NGP_SOUND_Z80).unwrap().pc, ELSEWHERE);
    assert_eq!(z80_byte(&session, 0xf10), 0);

    reached(&session.run_until(FAR));
    assert_eq!(z80_byte(&session, 0xf10), 0xaa);
    assert_eq!(z80_reg(&session, "PC"), 0x25);
}

#[test]
fn a_pc_poke_is_a_break_in_the_profile_that_keeps_the_cost_and_drops_the_stack() {
    let mut session = boundary_session(true);
    session
        .poke_registers(&[z80_poke("PC", u64::from(ELSEWHERE))])
        .unwrap();
    reached(&session.run_until(FAR));
    let view = session.ngp_profiler_view().unwrap();
    // One break, where the instruction before the poke did not lead to the one after.
    assert_eq!(view.z80.loss.stack_discontinuities, 1);
    assert_eq!(view.z80.loss.abandoned_starts, 0);
    assert!(view.z80.pcs.iter().any(|row| row.address.pc == ELSEWHERE));
    assert!(view.z80.pcs.iter().any(|row| row.address.pc == IDLE));
}

#[test]
fn edits_through_the_z80_map_land_in_the_shared_ram_the_main_cpu_sees() {
    let mut session = fixture(PROGRAM);
    session
        .edit_memory(NGP_SOUND_Z80_SPACE, 0x0f80, &[1, 2, 3])
        .unwrap();
    assert_eq!(z80_byte(&session, 0xf81), 2);
    assert_eq!(shared_byte(&session, 0xf82), 3);
    assert_eq!(session.outside_writes(), 1);
    let entry = session
        .mutation_transcript()
        .unwrap()
        .entries
        .pop()
        .unwrap();
    assert_eq!(entry.origin, MutationOrigin::UserEdit);
    // The change is the physical one, so the entry reads the same from either CPU.
    assert!(matches!(
        &entry.changes[..],
        [MutationChange::Memory { space, address: 0xf80, before, after }]
            if *space == NGP_SHARED_RAM && before == &[0, 0, 0] && after == &[1, 2, 3]
    ));

    // The same bytes are no change. The top of the shared RAM and a range of one are edits.
    session
        .edit_memory(NGP_SOUND_Z80_SPACE, 0x0f80, &[1, 2, 3])
        .unwrap();
    session
        .edit_memory(NGP_SOUND_Z80_SPACE, 0x0fff, &[7])
        .unwrap();
    assert_eq!(shared_byte(&session, 0xfff), 7);
    assert_eq!(session.outside_writes(), 2);

    // Undo and redo go through the physical view, whichever map made the edit.
    session.undo_mutation().unwrap();
    assert_eq!(z80_byte(&session, 0xfff), 0);
    session.redo_mutation().unwrap();
    assert_eq!(z80_byte(&session, 0xfff), 7);
}

#[test]
fn edits_outside_the_shared_ram_refuse_the_whole_range_and_change_nothing() {
    let mut session = fixture(PROGRAM);
    let writes = session.outside_writes();
    for (address, bytes) in [
        // The mailbox latch, the sound chips and the open addresses are never byte pokes.
        (0x8000_u64, &[1_u8][..]),
        (0x4000, &[1]),
        (0x4001, &[1]),
        (0xc000, &[1]),
        (0x1000, &[1]),
        // One byte past the shared RAM refuses the bytes inside it too.
        (0x0fff, &[1, 2]),
    ] {
        assert_eq!(
            session.edit_memory(NGP_SOUND_Z80_SPACE, address, bytes),
            Err(DebugError::Refused),
            "{address:04X}"
        );
    }
    assert_eq!(z80_byte(&session, 0xfff), 0);
    // The map ends at 64 KiB.
    assert_eq!(
        session.edit_memory(NGP_SOUND_Z80_SPACE, 0xffff, &[1, 2]),
        Err(DebugError::InvalidTarget)
    );
    session
        .edit_memory(NGP_SOUND_Z80_SPACE, 0x4000, &[])
        .unwrap();
    assert_eq!(session.outside_writes(), writes);
    assert!(session.mutation_transcript().unwrap().entries.is_empty());
    // A frozen range of a logical map would follow its mapping, and the Z80's is refused
    // like the main CPU's.
    assert_eq!(
        session.add_freeze(NGP_SOUND_Z80_SPACE, 0, 4),
        Err(DebugError::Refused)
    );
    assert_eq!(
        session.add_freeze(TLCS900H_SPACE, 0x7000, 4),
        Err(DebugError::Refused)
    );
    assert!(session.add_freeze(NGP_SHARED_RAM, 0, 4).is_ok());
}

#[test]
fn an_edit_of_the_next_instruction_is_what_the_z80_runs() {
    // Stopped on the first instruction, which has begun. The next one has not, so the byte
    // it loads can change. The Z80 reads an opcode or an operand from storage in the bus
    // cycle that fetches it.
    let mut session = at_start();
    assert_eq!(shared_byte(&session, u64::from(LOAD_A) + 1), 0x55);
    session
        .edit_memory(NGP_SOUND_Z80_SPACE, u64::from(LOAD_A) + 1, &[0x99])
        .unwrap();
    reached(&session.run_until(FAR));
    assert_eq!(z80_byte(&session, 0xf00), 0x99);
    // The edit is in the transcript as the user's, and it was made before the run.
    let view = session.mutation_transcript().unwrap();
    assert_eq!(view.entries.len(), 1);
    assert!(!view.can_undo);
}

#[test]
fn a_z80_write_is_never_recorded_as_an_edit() {
    let mut session = fixture(PROGRAM);
    session
        .set_trace_logging(Some(TraceConfig::for_cpus(TraceCpuMask::Z80)))
        .unwrap();
    reached(&session.run_until(FAR));
    assert_eq!(z80_byte(&session, 0xf00), 0x55);
    assert_eq!(session.outside_writes(), 0);
    assert!(session.mutation_transcript().unwrap().entries.is_empty());
}
