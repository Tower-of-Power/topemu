// SPDX-License-Identifier: MPL-2.0
//! Mutation contract on the TLCS-900/H facet (`docs/debug-mutation.md` §4.3): edits,
//! register pokes, undo and redo, freezes, search and last-writer tracking over a
//! project-authored program.
use core::num::NonZeroU64;
use top_core::{
    RunOutcome, System, Time,
    ngp::{BIOS_LEN, Model, NgpExt},
};
use top_host_api::{
    DebugError, LastWriter, MemorySearchComparison, MemorySearchEndian, MemorySearchFormat,
    MemorySearchInitial, MemorySearchRefinement, MemorySearchRequest, MemorySearchSignedness,
    MemorySearchWidth, MutationChange, MutationOrigin, Probe, RegisterPoke, WriterOrigin,
};
use top_session::{
    NGP_SHARED_RAM, NGP_WORK_RAM, NgpDebugSession, NgpRun, TLCS900H, TLCS900H_SPACE,
};

const START: u32 = 0xff_0000;
/// Sets the stack, stores two bytes, disables the watchdog, enters IDLE and halts.
const MAIN: &[u8] = &[
    0x47, 0x00, 0x60, 0x00, 0x00, // LD XSP,6000h
    0xf1, 0x00, 0x40, 0x00, 0x55, // LD (4000h),#55h
    0xf1, 0x10, 0x40, 0x00, 0xaa, // LD (4010h),#AAh
    0xf1, 0x6e, 0x00, 0x00, 0x04, // LD (006Eh),#04h  (WDMOD: IDLE on HALT, watchdog off)
    0xf1, 0x6f, 0x00, 0x00, 0xb1, // LD (006Fh),#B1h  (WDCR: disable code)
    0x05, // HALT
    0x68, 0xfe, // JR T,$
];
const STORE_AA: u32 = START + 10;

/// Stores a byte, then selects the reserved standby mode and halts. The board reports that as
/// unknown hardware.
const FAULTING: &[u8] = &[
    0x47, 0x00, 0x60, 0x00, 0x00, // LD XSP,6000h
    0xf1, 0x00, 0x40, 0x00, 0x55, // LD (4000h),#55h
    0xf1, 0x6e, 0x00, 0x00, 0x0c, // LD (006Eh),#0Ch  (WDMOD: reserved standby mode)
    0x05, // HALT
];

fn fixture() -> NgpDebugSession {
    session_with(MAIN)
}

fn session_with(main: &[u8]) -> NgpDebugSession {
    let mut bios = vec![0; BIOS_LEN];
    bios[..main.len()].copy_from_slice(main);
    bios[0xff00..0xff04].copy_from_slice(&START.to_le_bytes());
    let mut cart = vec![0; 0x8_0000];
    cart[..28].copy_from_slice(b" LICENSED BY SNK CORPORATION");
    cart[28..32].copy_from_slice(&0x20_0040u32.to_le_bytes());
    cart[35] = 16;
    cart[36..48].copy_from_slice(b"TOPEMU DEBUG");
    NgpDebugSession::new(
        System::ngp_testboot(Model::Ngpc, bios.into(), cart.into(), NonZeroU64::MIN).unwrap(),
    )
}

/// A session that has run the whole program and sits halted between instructions.
fn halted() -> NgpDebugSession {
    let mut session = fixture();
    run(&mut session, 40_000);
    session
}

fn run(session: &mut NgpDebugSession, end: u64) -> Time {
    let target = Time::ngp(end);
    assert!(matches!(session.run_until(target), NgpRun::Reached(cut) if cut == target));
    target
}

fn byte(session: &NgpDebugSession, address: u64) -> u8 {
    let mut out = [0];
    session.peek(TLCS900H_SPACE, address, &mut out).unwrap();
    out[0]
}

fn reg(session: &NgpDebugSession, name: &str) -> u64 {
    session
        .registers(TLCS900H)
        .unwrap()
        .iter()
        .find(|r| r.name == name)
        .unwrap()
        .value
}

fn poke(name: &'static str, value: u64) -> RegisterPoke {
    RegisterPoke {
        master: TLCS900H,
        name,
        value,
    }
}

fn bytes_format() -> MemorySearchFormat {
    MemorySearchFormat {
        width: MemorySearchWidth::Byte,
        endian: MemorySearchEndian::Little,
        signedness: MemorySearchSignedness::Unsigned,
    }
}

#[test]
fn the_program_reaches_a_gated_halt_that_is_a_register_boundary() {
    let session = halted();
    assert_eq!(byte(&session, 0x4000), 0x55);
    assert_eq!(byte(&session, 0x4010), 0xaa);
    assert!(session.cut().edge >= 40_000);
}

#[test]
fn edits_resolve_logical_and_physical_addresses_and_record_one_entry() {
    let mut session = fixture();
    assert_eq!(session.outside_writes(), 0);
    session
        .edit_memory(TLCS900H_SPACE, 0x4100, &[1, 2, 3])
        .unwrap();
    assert_eq!(byte(&session, 0x4101), 2);
    session.edit_memory(NGP_WORK_RAM, 0x200, &[7]).unwrap();
    assert_eq!(byte(&session, 0x4200), 7);
    session.edit_memory(NGP_SHARED_RAM, 4, &[8]).unwrap();
    assert_eq!(byte(&session, 0x7004), 8);
    assert_eq!(session.outside_writes(), 3);
    let transcript = session.mutation_transcript().unwrap();
    assert_eq!(transcript.entries.len(), 3);
    assert_eq!(transcript.entries[0].origin, MutationOrigin::UserEdit);
    assert!(matches!(
        &transcript.entries[0].changes[..],
        [MutationChange::Memory { space, address: 0x100, before, after }]
            if *space == NGP_WORK_RAM && before == &[0, 0, 0] && after == &[1, 2, 3]
    ));
    // A range that crosses from work into shared RAM is one transaction of two changes.
    session
        .edit_memory(TLCS900H_SPACE, 0x6fff, &[5, 6])
        .unwrap();
    let last = session
        .mutation_transcript()
        .unwrap()
        .entries
        .pop()
        .unwrap();
    assert_eq!(last.changes.len(), 2);
    assert_eq!(byte(&session, 0x7000), 6);
}

#[test]
fn identical_edits_count_nothing_and_refusals_apply_nothing() {
    let mut session = fixture();
    session
        .edit_memory(TLCS900H_SPACE, 0x4100, &[1, 2])
        .unwrap();
    let writes = session.outside_writes();
    session
        .edit_memory(TLCS900H_SPACE, 0x4100, &[1, 2])
        .unwrap();
    session.edit_memory(TLCS900H_SPACE, 0x4100, &[]).unwrap();
    assert_eq!(session.outside_writes(), writes);
    assert_eq!(session.mutation_transcript().unwrap().entries.len(), 1);
    // The I/O page, the BIOS and a chip select nothing answers are never byte pokes, a range
    // never mixes RAM with video, and one bad byte refuses the whole range. The aperture and
    // the cartridge have their own contract (`ngp_video_flash_edits.rs`).
    for (address, len) in [
        (0x00_0050_u64, 1),
        (0xff_0000, 1),
        (0x20_0000, 1),
        (0x00_7ffe, 4),
    ] {
        assert_eq!(
            session.edit_memory(TLCS900H_SPACE, address, &vec![0xee; len]),
            Err(DebugError::Refused),
            "{address:#x}"
        );
    }
    assert_eq!(byte(&session, 0x7ffe), 0);
    assert_eq!(byte(&session, 0x7fff), 0);
    assert_eq!(
        session.edit_memory(TLCS900H_SPACE, 0xff_ffff, &[1, 2]),
        Err(DebugError::InvalidTarget)
    );
    assert_eq!(
        session.edit_memory(NGP_WORK_RAM, 0x2fff, &[1, 2]),
        Err(DebugError::InvalidTarget)
    );
    assert_eq!(
        session.edit_memory(NGP_WORK_RAM, 0, &vec![1; 4097]),
        Err(DebugError::InvalidTarget)
    );
    assert_eq!(
        session.edit_memory(top_host_api::AddressSpace(9), 0, &[1]),
        Err(DebugError::Unsupported)
    );
    assert_eq!(session.outside_writes(), writes);
}

#[test]
fn undo_and_redo_follow_the_head_rule_and_the_value_match() {
    let mut session = fixture();
    session.edit_memory(NGP_WORK_RAM, 0x40, &[1]).unwrap();
    session.edit_memory(NGP_WORK_RAM, 0x40, &[2]).unwrap();
    let view = session.mutation_transcript().unwrap();
    assert!(view.can_undo && !view.can_redo);
    session.undo_mutation().unwrap();
    assert_eq!(byte(&session, 0x4040), 1);
    let view = session.mutation_transcript().unwrap();
    assert!(view.can_undo || view.can_redo);
    assert_eq!(view.entries.len(), 3, "undo is itself an entry");
    session.redo_mutation().unwrap();
    assert_eq!(byte(&session, 0x4040), 2);
    // A later edit of the same byte makes the stored images stale for an older head.
    session.undo_mutation().unwrap();
    session.edit_memory(NGP_WORK_RAM, 0x40, &[9]).unwrap();
    assert_eq!(session.redo_mutation(), Err(DebugError::Unavailable));
    assert_eq!(byte(&session, 0x4040), 9);
    session.undo_mutation().unwrap();
    assert_eq!(byte(&session, 0x4040), 1);
}

#[test]
fn running_makes_entries_historical() {
    let mut session = fixture();
    session.edit_memory(NGP_WORK_RAM, 0x80, &[3]).unwrap();
    run(&mut session, 100);
    let view = session.mutation_transcript().unwrap();
    assert_eq!(view.entries.len(), 1);
    assert!(!view.can_undo && !view.can_redo);
    assert_eq!(session.undo_mutation(), Err(DebugError::Unavailable));
    assert_eq!(byte(&session, 0x4080), 3);
}

#[test]
fn registers_are_poked_at_the_halt_boundary_and_refused_mid_instruction() {
    let mut running = fixture();
    run(&mut running, 20);
    let before = running.registers(TLCS900H).unwrap();
    assert_eq!(
        running.poke_register(poke("XIX", 1)),
        Err(DebugError::Unavailable)
    );
    assert_eq!(running.registers(TLCS900H).unwrap(), before);
    assert_eq!(running.outside_writes(), 0);

    let mut session = halted();
    session
        .poke_registers(&[
            poke("XWA.2", 0x1234_5678),
            poke("XSP", 0x6800),
            poke("F'", 0xff),
        ])
        .unwrap();
    assert_eq!(reg(&session, "XWA.2"), 0x1234_5678);
    assert_eq!(reg(&session, "XSP"), 0x6800);
    assert_eq!(reg(&session, "F'"), 0xd7);
    assert_eq!(session.outside_writes(), 1);
    let entry = session
        .mutation_transcript()
        .unwrap()
        .entries
        .pop()
        .unwrap();
    assert_eq!(entry.origin, MutationOrigin::RegisterPoke);
    assert_eq!(entry.changes.len(), 3);

    // Undo restores the three registers together, and redo reapplies them.
    session.undo_mutation().unwrap();
    assert_eq!(reg(&session, "XWA.2"), 0);
    assert_eq!(reg(&session, "F'"), 0);
    session.redo_mutation().unwrap();
    assert_eq!(reg(&session, "XWA.2"), 0x1234_5678);
}

#[test]
fn register_names_masks_and_ranges_follow_the_contract() {
    let mut session = halted();
    let writes = session.outside_writes();
    session.poke_register(poke("SR", 0xffff)).unwrap();
    assert_eq!(reg(&session, "SR"), 0xfbd7);
    session.poke_register(poke("RFP", 1)).unwrap();
    assert_eq!(reg(&session, "RFP"), 1);
    for bad in [
        poke("PC", 0x100_0000),
        poke("RFP", 4),
        poke("SR", 0x1_0000),
        poke("XWA", 1),
        poke("XWA.4", 1),
        poke("XIX", 0x1_0000_0000),
    ] {
        assert_eq!(
            session.poke_register(bad),
            Err(DebugError::InvalidTarget),
            "{}",
            bad.name
        );
    }
    assert_eq!(
        session.poke_registers(&[poke("SR", 0), poke("RFP", 1)]),
        Err(DebugError::InvalidTarget)
    );
    // A poke that leaves the register as it is counts nothing.
    let sr = reg(&session, "SR");
    session.poke_register(poke("SR", sr)).unwrap();
    assert_eq!(session.outside_writes(), writes + 2);
    let wrong_master = RegisterPoke {
        master: top_host_api::SourceId(9),
        name: "PC",
        value: 0,
    };
    assert_eq!(
        session.poke_register(wrong_master),
        Err(DebugError::InvalidTarget)
    );
}

#[test]
fn a_pc_poke_moves_the_program_counter_and_cancels_stale_stop_state() {
    let mut session = halted();
    session.poke_register(poke("PC", 0x4100)).unwrap();
    assert_eq!(reg(&session, "PC"), 0x4100);
    assert_eq!(session.location(TLCS900H).unwrap().pc, 0x4100);
    session.undo_mutation().unwrap();
    assert_eq!(reg(&session, "PC"), reg(&halted(), "PC"));
}

#[test]
fn freezes_reassert_after_a_run_and_count_once_per_changing_boundary() {
    let mut session = fixture();
    session
        .edit_memory(NGP_WORK_RAM, 0x10, &[0x11, 0x22])
        .unwrap();
    let id = session.add_freeze(NGP_WORK_RAM, 0x10, 2).unwrap();
    assert_eq!(session.freezes().len(), 1);
    assert_eq!(session.freezes()[0].bytes, [0x11, 0x22]);
    let writes = session.outside_writes();
    // The program stores AAh at $4010. The freeze puts $11 back at the end of the run.
    run(&mut session, 40_000);
    assert_eq!(byte(&session, 0x4010), 0x11);
    assert_eq!(session.outside_writes(), writes + 1);
    let entry = session
        .mutation_transcript()
        .unwrap()
        .entries
        .pop()
        .unwrap();
    assert_eq!(entry.origin, MutationOrigin::Freeze);
    // Nothing differs now, so another run counts nothing.
    run(&mut session, 41_000);
    assert_eq!(session.outside_writes(), writes + 1);
    session.remove_freeze(id).unwrap();
    assert_eq!(session.remove_freeze(id), Err(DebugError::InvalidTarget));
    session.add_freeze(NGP_SHARED_RAM, 0, 1).unwrap();
    session.clear_freezes().unwrap();
    assert!(session.freezes().is_empty());
}

#[test]
fn a_later_freeze_wins_an_overlap() {
    let mut session = fixture();
    session.edit_memory(NGP_WORK_RAM, 0x10, &[1, 2]).unwrap();
    session.add_freeze(NGP_WORK_RAM, 0x10, 2).unwrap();
    session.edit_memory(NGP_WORK_RAM, 0x11, &[9]).unwrap();
    session.add_freeze(NGP_WORK_RAM, 0x11, 1).unwrap();
    run(&mut session, 40_000);
    assert_eq!(byte(&session, 0x4010), 1);
    assert_eq!(byte(&session, 0x4011), 9);
}

#[test]
fn freeze_admission_is_physical_bounded_and_changes_no_storage() {
    let mut session = fixture();
    let writes = session.outside_writes();
    assert_eq!(
        session.add_freeze(TLCS900H_SPACE, 0x4000, 1),
        Err(DebugError::Refused)
    );
    assert_eq!(
        session.add_freeze(NGP_WORK_RAM, 0x2fff, 2),
        Err(DebugError::InvalidTarget)
    );
    assert_eq!(
        session.add_freeze(NGP_WORK_RAM, 0, 0),
        Err(DebugError::InvalidTarget)
    );
    for n in 0..256 {
        session.add_freeze(NGP_WORK_RAM, n, 1).unwrap();
    }
    assert_eq!(
        session.add_freeze(NGP_WORK_RAM, 300, 1),
        Err(DebugError::QueueFull)
    );
    assert_eq!(session.outside_writes(), writes);
}

#[test]
fn a_freeze_arms_the_probe_and_a_search_does_not() {
    use top_host_api::{
        MemorySearchEndian, MemorySearchFormat, MemorySearchInitial, MemorySearchRequest,
        MemorySearchSignedness, MemorySearchWidth, Probe as _,
    };

    let mut session = fixture();
    assert!(!session.armed());
    let request = MemorySearchRequest {
        space: NGP_WORK_RAM,
        address: 0x10,
        len: 32,
        format: MemorySearchFormat {
            width: MemorySearchWidth::Byte,
            endian: MemorySearchEndian::Little,
            signedness: MemorySearchSignedness::Unsigned,
        },
        initial: MemorySearchInitial::Unknown,
    };
    session.memory_search_start(request).unwrap();
    assert!(session.memory_search_page(0, 1).is_ok());
    assert!(!session.armed());

    let id = session.add_freeze(NGP_WORK_RAM, 0x10, 1).unwrap();
    assert!(session.armed());
    run(&mut session, 40_000);
    assert!(session.armed());
    session.remove_freeze(id).unwrap();
    assert!(!session.armed());
}

#[test]
fn search_refines_over_samples_and_freezes_a_result() {
    let mut session = fixture();
    let request = MemorySearchRequest {
        space: NGP_WORK_RAM,
        address: 0,
        len: 0x100,
        format: bytes_format(),
        initial: MemorySearchInitial::Exact(0),
    };
    let first = session.memory_search_start(request).unwrap();
    assert_eq!(first.total, 0x100);
    assert_eq!(session.memory_len(NGP_WORK_RAM), Some(0x3000));
    assert_eq!(session.memory_len(TLCS900H_SPACE), None);
    // The guest stores 55h at $4000 and AAh at $4010 while the search is open.
    run(&mut session, 40_000);
    let changed = session
        .memory_search_refine(MemorySearchRefinement::Changed)
        .unwrap();
    assert_eq!(changed.total, 2);
    let page = session.memory_search_page(0, 8).unwrap();
    let rows: Vec<_> = page.rows.iter().map(|r| (r.address, r.value)).collect();
    assert_eq!(rows, [(0, 0x55), (0x10, 0xaa)]);
    let exact = session
        .memory_search_refine(MemorySearchRefinement::Value(
            MemorySearchComparison::Equal,
            0x55,
        ))
        .unwrap();
    assert_eq!(exact.total, 1);
    let id = session
        .freeze_memory_search_result(&exact.revision, 0)
        .unwrap();
    assert_eq!(session.freezes()[0].id, id);
    assert_eq!(session.freezes()[0].bytes, [0x55]);
    // A stale revision, a missing address and a different space are refused.
    assert_eq!(
        session.freeze_memory_search_result(&first.revision, 0),
        Err(DebugError::Unavailable)
    );
    assert_eq!(
        session.freeze_memory_search_result(&exact.revision, 5),
        Err(DebugError::InvalidTarget)
    );
    session.memory_search_clear().unwrap();
    assert_eq!(
        session.memory_search_page(0, 1),
        Err(DebugError::Unavailable)
    );
    let bad = MemorySearchRequest {
        space: TLCS900H_SPACE,
        ..request
    };
    assert_eq!(
        session.memory_search_start(bad),
        Err(DebugError::InvalidTarget)
    );
}

#[test]
fn last_writer_names_the_instruction_and_edits_never_forge_one() {
    let mut session = fixture();
    assert_eq!(session.last_writer_tracking(), Some(false));
    assert_eq!(
        session.last_writer(NGP_WORK_RAM, 0),
        Err(DebugError::Unavailable)
    );
    session.set_last_writer_tracking(true).unwrap();
    let from = session.cut();
    run(&mut session, 40_000);
    let (space, offset) = session.last_writer_storage(TLCS900H_SPACE, 0x4010).unwrap();
    assert_eq!((space, offset), (NGP_WORK_RAM, 0x10));
    let LastWriter::Covered {
        write,
        from: start,
        through,
    } = session.last_writer(space, offset).unwrap()
    else {
        panic!("the store is covered");
    };
    assert_eq!(write.origin, WriterOrigin::Instruction { pc: STORE_AA });
    assert_eq!(write.source, TLCS900H);
    assert_eq!(write.value, 0xaa);
    assert_eq!(start, from);
    assert_eq!(through, session.cut());
    // The stack push of nothing: a byte no one wrote has no writer.
    assert!(matches!(
        session.last_writer(NGP_WORK_RAM, 0x200),
        Ok(LastWriter::UnknownBeforeCoverage { .. })
    ));
    assert_eq!(session.last_writer_storage(TLCS900H_SPACE, 0x8000), None);
    // A debug edit is in the transcript, never in the writer table.
    session.edit_memory(NGP_WORK_RAM, 0x10, &[0x77]).unwrap();
    let LastWriter::Covered { write, .. } = session.last_writer(space, offset).unwrap() else {
        panic!("still covered");
    };
    assert_eq!(write.value, 0xaa);
    session.set_last_writer_tracking(false).unwrap();
    assert_eq!(session.last_writer_tracking(), Some(false));
}

#[test]
fn tracking_does_not_change_what_the_machine_does() {
    let mut plain = fixture();
    let mut tracked = fixture();
    tracked.set_last_writer_tracking(true).unwrap();
    for end in [3_000, 9_000, 40_000] {
        run(&mut plain, end);
        run(&mut tracked, end);
        assert_eq!(
            plain.registers(TLCS900H).unwrap(),
            tracked.registers(TLCS900H).unwrap()
        );
        for address in [0x4000, 0x4010, 0x5ffc, 0x5fff] {
            assert_eq!(byte(&plain, address), byte(&tracked, address));
        }
    }
}

#[test]
fn a_mutation_cancels_an_armed_step() {
    let mut session = halted();
    session
        .step(top_host_api::StepUnit::Instruction { master: TLCS900H })
        .unwrap();
    assert!(session.armed());
    session.poke_register(poke("XIX", 5)).unwrap();
    assert!(!session.armed());
}

#[test]
fn last_writer_coverage_follows_a_run_that_ended_on_unknown_hardware() {
    let mut session = session_with(FAULTING);
    session.set_last_writer_tracking(true).unwrap();
    let run = session.run_until(Time::ngp(40_000));
    assert!(
        matches!(run, NgpRun::Failed(RunOutcome::UnknownHardware { .. })),
        "{run:?}"
    );
    let (space, offset) = session.last_writer_storage(TLCS900H_SPACE, 0x4000).unwrap();
    let LastWriter::Covered {
        from,
        through,
        write,
    } = session.last_writer(space, offset).unwrap()
    else {
        panic!("the retained run's write is covered");
    };
    assert!(through.edge > from.edge);
    assert_eq!(through, session.cut());
    assert_eq!(write.value, 0x55);
    assert_eq!(write.origin, WriterOrigin::Instruction { pc: START + 5 });
}
