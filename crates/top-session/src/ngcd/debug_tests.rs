// SPDX-License-Identifier: MPL-2.0
//! T-NEO-DBG1 on the Neo Geo CD: access rules, step over/out/run-to, call
//! history, last writer, mutation, freezes and memory search, all on synthetic
//! firmware. The 68000 loops over a call, a RAM write and a branch; the Z80 is
//! programmed through the debugger's own edit at the first cut.
use super::tests::{Audio, PROFILE, debug_field, register, save, stop_of};
use super::*;
use crate::debug::neo::{NEO_M68K, NEO_M68K_SPACE, NEO_Z80, NEO_Z80_SPACE};
use top_core::ngcd::{Firmware, SYSTEM_ROM_LEN, ZOOM_ROM_LEN};
use top_host_api::Ym2610ProbeExt;
use top_host_api::{
    AccessKind, AccessPhase, AccessSpace, CdlConfig, CdlFlags, DebugError, LastWriter,
    MAX_TRACE_CAPACITY, MemorySearchEndian, MemorySearchFormat, MemorySearchInitial,
    MemorySearchRefinement, MemorySearchRequest, MemorySearchSignedness, MemorySearchWidth,
    MutationChange, MutationOrigin, NeoBusSnapshot, NeoBusTotals, NeoEventKind, NeoFaultKind,
    NeoMailboxKind, NeoSpacingRule, RegisterPoke, Rule, RuleAction, RuleId, RuleSelector,
    SourceView, StepUnit, StopDetail, TraceConfig, TraceCpuMask, TraceRegisters, WriterOrigin,
};

const PROGRAM_RAM: AddressSpace = AddressSpace(2);
const SYSTEM_ROM: AddressSpace = AddressSpace(3);
const PALETTE_RAM: AddressSpace = AddressSpace(4);
const Z80_RAM: AddressSpace = AddressSpace(8);

/// 68000 loop. `c00120` is a subroutine that adds 2 to D1 and returns.
///
/// ```text
/// c00100  move.b #1,$ff0183   release the Z80
/// c00108  moveq  #0,d0
/// c0010a  bsr.s  c00120
/// c0010c  addq.l #1,d0
/// c0010e  move.w d0,$100000
/// c00114  bra.s  c0010a
/// c00120  addq.l #1,d1
/// c00122  addq.l #1,d1
/// c00124  rts
/// ```
fn firmware() -> Firmware {
    let mut system = vec![0; SYSTEM_ROM_LEN];
    system[..8].copy_from_slice(&[0x00, 0x10, 0xd0, 0x00, 0x00, 0xc0, 0x01, 0x00]);
    let main: [u16; 14] = [
        0x13fc, 1, 0x00ff, 0x0183, 0x7000, 0x6114, 0x5280, 0x33c0, 0x0010, 0x0000, 0x60f4,
        // c00120 is below, at its own offset.
        0, 0, 0,
    ];
    for (bytes, word) in system[0x100..0x11c].chunks_exact_mut(2).zip(main) {
        bytes.copy_from_slice(&word.to_be_bytes());
    }
    for (bytes, word) in system[0x120..]
        .chunks_exact_mut(2)
        .zip([0x5281_u16, 0x5281, 0x4e75])
    {
        bytes.copy_from_slice(&word.to_be_bytes());
    }
    Firmware::from_normalized(system.into(), vec![0; ZOOM_ROM_LEN].into()).unwrap()
}

/// Z80 program: `CALL 0010` then a jump back; `0010` increments A twice and returns.
const Z80_CODE: [(u64, &[u8]); 2] = [
    (0x0000, &[0xcd, 0x10, 0x00, 0x18, 0xfb]),
    (0x0010, &[0x3c, 0x3c, 0xc9]),
];

fn session() -> NgcdSession {
    let mut session = NgcdSession::from_ngcd_system(
        System::ngcd_boot_with_media(
            PROFILE,
            firmware(),
            None,
            NonZeroU64::MIN,
            Box::default(),
            None,
        )
        .unwrap(),
    );
    let probe = session.probe().unwrap();
    for (address, bytes) in Z80_CODE {
        probe.edit_memory(Z80_RAM, address, bytes).unwrap();
    }
    session
}

#[test]
fn ngcd_state_obeys_admission_and_only_reports_applied_tray_changes() {
    use top_host_api::{NgcdDriveState, NgcdProbeExt};

    let mut session = session();
    let cut = session.cut();
    session.submit_input(cut, Input::TrayOpen(true)).unwrap();
    let before = save(&mut session, StateContext::SameBinary);
    let probe = session.probe().unwrap();
    let initial = probe.ngcd_ext().unwrap().ngcd_state().unwrap();
    assert_eq!(initial.drive.state, NgcdDriveState::NoDisc);
    assert_eq!(initial.cut, cut);
    assert_eq!(probe.ngcd_ext_mut().unwrap().ngcd_state(), Ok(initial));
    assert_eq!(probe.neo_bus_tracking(), Some(false));
    assert_eq!(save(&mut session, StateContext::SameBinary), before);
    assert_eq!(session.cut(), cut);

    assert_eq!(
        debug_field(&mut session, &mut Audio::default()),
        RunOutcome::FrameDone
    );
    assert_eq!(
        session.ngcd_state().unwrap().drive.state,
        NgcdDriveState::TrayOpen
    );
    session.integrity_claim = Some(IntegrityClaim::Verify);
    assert!(session.probe().is_none());
    assert!(session.ngcd_ext().is_none());
    assert!(session.ngcd_ext_mut().is_none());
    assert_eq!(session.ngcd_state(), Err(DebugError::Refused));
}

fn access(
    source: SourceId,
    space: AddressSpace,
    addresses: core::ops::RangeInclusive<u64>,
    kind: AccessKind,
    lanes: u8,
    value: Option<u64>,
) -> Rule {
    Rule {
        source,
        selector: RuleSelector::Access {
            space: AccessSpace::Architectural(space),
            addresses,
            kind,
            lanes,
            phase: AccessPhase::Post,
            value,
            status: None,
            action: RuleAction::Stop,
        },
    }
}

fn instruction(source: SourceId, pc: u32) -> Rule {
    Rule {
        source,
        selector: RuleSelector::Instruction { pc },
    }
}

fn pc_of(session: &mut NgcdSession, source: SourceId) -> u32 {
    session.probe().unwrap().location(source).unwrap().pc
}

fn clear_all(session: &mut NgcdSession) {
    let probe = session.probe().unwrap();
    for (id, _) in probe.rules() {
        probe.clear_rule(id).unwrap();
    }
}

fn peek(session: &mut NgcdSession, space: AddressSpace, address: u64, len: usize) -> Vec<u8> {
    let mut out = vec![0; len];
    session
        .probe()
        .unwrap()
        .peek(space, address, &mut out)
        .unwrap();
    out
}

/// Finish the second field with nothing armed and compare it with a plain run.
fn assert_matches_plain(session: &mut NgcdSession, pcm: &mut Audio) {
    let mut plain = self::session();
    let mut plain_pcm = Audio::default();
    for _ in 0..2 {
        assert_eq!(
            debug_field(&mut plain, &mut plain_pcm),
            RunOutcome::FrameDone
        );
    }
    while session.cut().edge < plain.cut().edge {
        assert_eq!(debug_field(session, pcm), RunOutcome::FrameDone);
    }
    assert_eq!(session.cut(), plain.cut());
    assert_eq!(session.digests(), plain.digests());
    // The debugger's own edits leave the machine; only they differ from boot.
    assert_eq!(
        save(session, StateContext::SameBinary),
        save(&mut plain, StateContext::SameBinary)
    );
}

#[test]
#[allow(clippy::too_many_lines)] // One scenario per contract.
fn access_rules_follow_the_lane_value_and_execute_contract() {
    let mut session = session();
    let mut pcm = Audio::default();
    let probe = session.probe().unwrap();

    // What the family does not model is refused, not approximated.
    let base = access(
        NEO_M68K,
        NEO_M68K_SPACE,
        0x10_0000..=0x10_0001,
        AccessKind::Write,
        3,
        None,
    );
    let with = |edit: &dyn Fn(&mut RuleSelector)| {
        let mut rule = base.clone();
        edit(&mut rule.selector);
        rule
    };
    assert_eq!(
        probe.set_rule(with(&|s| {
            if let RuleSelector::Access { phase, .. } = s {
                *phase = AccessPhase::Pre;
            }
        })),
        Err(DebugError::Unsupported)
    );
    assert_eq!(
        probe.set_rule(with(&|s| {
            if let RuleSelector::Access { status, .. } = s {
                *status = Some(1);
            }
        })),
        Err(DebugError::Unsupported)
    );
    assert_eq!(
        probe.set_rule(with(&|s| {
            if let RuleSelector::Access { action, .. } = s {
                *action = RuleAction::Mark;
            }
        })),
        Err(DebugError::Unsupported)
    );
    assert_eq!(
        probe.set_rule(with(&|s| {
            if let RuleSelector::Access { space, .. } = s {
                *space = AccessSpace::Architectural(NEO_Z80_SPACE);
            }
        })),
        Err(DebugError::Unsupported)
    );
    assert_eq!(
        probe.set_rule(with(&|s| {
            if let RuleSelector::Access { lanes, .. } = s {
                *lanes = 4;
            }
        })),
        Err(DebugError::InvalidTarget)
    );
    assert_eq!(
        probe.set_rule(access(
            NEO_Z80,
            NEO_Z80_SPACE,
            0..=0,
            AccessKind::Read,
            3,
            None
        )),
        Err(DebugError::InvalidTarget)
    );
    assert_eq!(
        probe.set_rule(access(
            NEO_M68K,
            NEO_M68K_SPACE,
            0..=0x100_0000,
            AccessKind::Read,
            3,
            None
        )),
        Err(DebugError::InvalidTarget)
    );

    // A word write at 0x100000 stops once, with the cycle's lanes and payload.
    let write = probe.set_rule(base.clone()).unwrap();
    let stop = stop_of(debug_field(&mut session, &mut pcm));
    assert_eq!((stop.source, stop.rule_id), (NEO_M68K, write));
    assert_eq!(
        stop.detail,
        StopDetail::Access {
            space: AccessSpace::Architectural(NEO_M68K_SPACE),
            address: 0x10_0000,
            kind: AccessKind::Write,
            lanes: 3,
            phase: AccessPhase::Post,
            value: Some(1),
            status: Some(0),
        }
    );
    assert_eq!(peek(&mut session, PROGRAM_RAM, 0x10_0000, 2), [0, 1]);
    // Resuming reports the next iteration, never the stop already taken.
    let stop = stop_of(debug_field(&mut session, &mut pcm));
    assert!(matches!(
        stop.detail,
        StopDetail::Access { value: Some(2), .. }
    ));

    // The value filter selects one write.
    let probe = session.probe().unwrap();
    let write = probe
        .replace_rule(
            write,
            access(
                NEO_M68K,
                NEO_M68K_SPACE,
                0x10_0000..=0x10_0001,
                AccessKind::Write,
                3,
                Some(5),
            ),
        )
        .unwrap();
    let stop = stop_of(debug_field(&mut session, &mut pcm));
    assert_eq!(stop.rule_id, write);
    assert!(matches!(
        stop.detail,
        StopDetail::Access { value: Some(5), .. }
    ));

    // Lanes: the word cycle carries both bytes, so the upper lane of the odd
    // address is the byte that is not at that address and never matches.
    let probe = session.probe().unwrap();
    let write = probe
        .replace_rule(
            write,
            access(
                NEO_M68K,
                NEO_M68K_SPACE,
                0x10_0001..=0x10_0001,
                AccessKind::Write,
                2,
                None,
            ),
        )
        .unwrap();
    assert_eq!(debug_field(&mut session, &mut pcm), RunOutcome::FrameDone);
    let probe = session.probe().unwrap();
    let write = probe
        .replace_rule(
            write,
            access(
                NEO_M68K,
                NEO_M68K_SPACE,
                0x10_0001..=0x10_0001,
                AccessKind::Write,
                1,
                None,
            ),
        )
        .unwrap();
    let stop = stop_of(debug_field(&mut session, &mut pcm));
    assert_eq!(stop.rule_id, write);
    assert!(matches!(
        stop.detail,
        StopDetail::Access {
            address: 0x10_0000,
            lanes: 3,
            ..
        }
    ));

    // Read: the RTS pops the return address from the stack the BSR pushed.
    let probe = session.probe().unwrap();
    let read = probe
        .replace_rule(
            write,
            access(
                NEO_M68K,
                NEO_M68K_SPACE,
                0x10_cff0..=0x10_cfff,
                AccessKind::Read,
                3,
                None,
            ),
        )
        .unwrap();
    let stop = stop_of(debug_field(&mut session, &mut pcm));
    assert_eq!(stop.rule_id, read);
    assert!(matches!(
        stop.detail,
        StopDetail::Access {
            address: 0x10_cffc,
            kind: AccessKind::Read,
            ..
        }
    ));

    // Execute stops at the decode, through the bus address space too.
    let probe = session.probe().unwrap();
    probe.clear_rule(read).unwrap();
    let execute = probe
        .set_rule(Rule {
            source: NEO_M68K,
            selector: RuleSelector::Access {
                space: AccessSpace::Bus(0),
                addresses: 0xc0_0120..=0xc0_0124,
                kind: AccessKind::Execute,
                lanes: 0,
                phase: AccessPhase::Post,
                value: None,
                status: None,
                action: RuleAction::Stop,
            },
        })
        .unwrap();
    let stop = stop_of(debug_field(&mut session, &mut pcm));
    assert_eq!(stop.rule_id, execute);
    assert_eq!(
        stop.detail,
        StopDetail::Access {
            space: AccessSpace::Bus(0),
            address: 0xc0_0120,
            kind: AccessKind::Execute,
            lanes: 0,
            phase: AccessPhase::Post,
            value: None,
            status: None,
        }
    );
    assert_eq!(stop.location.unwrap().pc, 0xc0_0120);

    // The Z80 stack push is a write on its own CPU, with the single lane.
    let probe = session.probe().unwrap();
    probe.clear_rule(execute).unwrap();
    let push = probe
        .set_rule(access(
            NEO_Z80,
            NEO_Z80_SPACE,
            0xfff0..=0xffff,
            AccessKind::Write,
            1,
            None,
        ))
        .unwrap();
    let stop = stop_of(debug_field(&mut session, &mut pcm));
    assert_eq!((stop.source, stop.rule_id), (NEO_Z80, push));
    assert!(matches!(
        stop.detail,
        StopDetail::Access {
            kind: AccessKind::Write,
            lanes: 1,
            ..
        }
    ));

    // Every stop and resume left the machine on the undisturbed timeline.
    clear_all(&mut session);
    assert_matches_plain(&mut session, &mut pcm);
}

#[test]
#[allow(clippy::too_many_lines)] // One scenario per contract.
fn step_over_out_and_run_to_use_the_stack_journal() {
    use top_host_api::observe::StackFlow;

    let mut session = session();
    let mut pcm = Audio::default();
    let probe = session.probe().unwrap();
    let call = probe.set_rule(instruction(NEO_M68K, 0xc0_010a)).unwrap();
    stop_of(debug_field(&mut session, &mut pcm));
    assert_eq!(pc_of(&mut session, NEO_M68K), 0xc0_010a);

    // Over: the BSR runs to its return address with the subroutine done.
    let probe = session.probe().unwrap();
    probe.clear_rule(call).unwrap();
    let over = probe.step(StepUnit::Over { master: NEO_M68K }).unwrap();
    let stop = stop_of(debug_field(&mut session, &mut pcm));
    assert_eq!(stop.rule_id, over);
    assert_eq!(
        stop.detail,
        StopDetail::Step(StepUnit::Over { master: NEO_M68K })
    );
    assert_eq!(pc_of(&mut session, NEO_M68K), 0xc0_010c);
    assert_eq!(register(&mut session, NEO_M68K, "D1"), 2);

    // Over on an instruction that is not a call is one instruction.
    let probe = session.probe().unwrap();
    probe.step(StepUnit::Over { master: NEO_M68K }).unwrap();
    stop_of(debug_field(&mut session, &mut pcm));
    assert_eq!(pc_of(&mut session, NEO_M68K), 0xc0_010e);

    // Into the next call, then out of it. The call history shows the frame.
    let probe = session.probe().unwrap();
    let call = probe.set_rule(instruction(NEO_M68K, 0xc0_010a)).unwrap();
    stop_of(debug_field(&mut session, &mut pcm));
    let probe = session.probe().unwrap();
    probe.clear_rule(call).unwrap();
    probe
        .step(StepUnit::Instruction { master: NEO_M68K })
        .unwrap();
    stop_of(debug_field(&mut session, &mut pcm));
    assert_eq!(pc_of(&mut session, NEO_M68K), 0xc0_0120);
    let history = session.probe().unwrap().call_history(NEO_M68K).unwrap();
    let (boundary, _) = history.events.last().copied().unwrap();
    assert!(
        matches!(
            boundary.flow,
            StackFlow::Call {
                return_pc: 0xc0_010c,
                ..
            }
        ),
        "{boundary:?}"
    );
    let out = session
        .probe()
        .unwrap()
        .step(StepUnit::Out { master: NEO_M68K })
        .unwrap();
    let stop = stop_of(debug_field(&mut session, &mut pcm));
    assert_eq!(stop.rule_id, out);
    assert_eq!(
        stop.detail,
        StopDetail::Step(StepUnit::Out { master: NEO_M68K })
    );
    assert_eq!(pc_of(&mut session, NEO_M68K), 0xc0_010c);
    assert_eq!(register(&mut session, NEO_M68K, "D1"), 4);
    let history = session.probe().unwrap().call_history(NEO_M68K).unwrap();
    assert!(matches!(
        history.events.last().unwrap().0.flow,
        StackFlow::Return { .. }
    ));

    // Run to: a private one-shot breakpoint that reports as a step.
    let probe = session.probe().unwrap();
    assert_eq!(
        probe.step(StepUnit::RunTo {
            master: NEO_M68K,
            pc: 0x100_0000
        }),
        Err(DebugError::InvalidTarget)
    );
    let run = probe
        .step(StepUnit::RunTo {
            master: NEO_M68K,
            pc: 0xc0_0124,
        })
        .unwrap();
    let stop = stop_of(debug_field(&mut session, &mut pcm));
    assert_eq!(stop.rule_id, run);
    assert!(matches!(
        stop.detail,
        StopDetail::Step(StepUnit::RunTo { pc: 0xc0_0124, .. })
    ));
    assert_eq!(pc_of(&mut session, NEO_M68K), 0xc0_0124);
    assert!(!session.probe().unwrap().armed());

    // The Z80 steps over its CALL and out of the callee the same way.
    let probe = session.probe().unwrap();
    let entry = probe.set_rule(instruction(NEO_Z80, 0x0000)).unwrap();
    stop_of(debug_field(&mut session, &mut pcm));
    let probe = session.probe().unwrap();
    probe.clear_rule(entry).unwrap();
    probe.step(StepUnit::Over { master: NEO_Z80 }).unwrap();
    stop_of(debug_field(&mut session, &mut pcm));
    assert_eq!(pc_of(&mut session, NEO_Z80), 0x0003);
    let a = register(&mut session, NEO_Z80, "A");
    let probe = session.probe().unwrap();
    let inside = probe.set_rule(instruction(NEO_Z80, 0x0011)).unwrap();
    stop_of(debug_field(&mut session, &mut pcm));
    let probe = session.probe().unwrap();
    probe.clear_rule(inside).unwrap();
    probe.step(StepUnit::Out { master: NEO_Z80 }).unwrap();
    stop_of(debug_field(&mut session, &mut pcm));
    assert_eq!(pc_of(&mut session, NEO_Z80), 0x0003);
    assert!(register(&mut session, NEO_Z80, "A") > a);
    let history = session.probe().unwrap().call_history(NEO_Z80).unwrap();
    assert!(!history.events.is_empty());

    // A line step has no meaning here.
    assert_eq!(
        session.probe().unwrap().step(StepUnit::Line),
        Err(DebugError::Unsupported)
    );
}

#[test]
fn a_navigation_step_that_never_completes_reports_its_limit() {
    let mut session = session();
    let mut pcm = Audio::default();
    let unit = StepUnit::RunTo {
        master: NEO_M68K,
        pc: 0xc0_0200,
    };
    let id = session.probe().unwrap().step(unit).unwrap();
    for _ in 0..59 {
        assert_eq!(debug_field(&mut session, &mut pcm), RunOutcome::FrameDone);
    }
    let RunOutcome::Stopped(reason) = debug_field(&mut session, &mut pcm) else {
        panic!("expected the step limit")
    };
    assert!(reason.field_finalized && !reason.step_pending);
    let stop = &reason.stops[0];
    assert_eq!((stop.rule_id, stop.source), (id, NEO_M68K));
    assert_eq!(stop.detail, StopDetail::StepLimit { unit, fields: 60 });
    assert!(!session.probe().unwrap().armed());
}

#[test]
fn last_writer_resolves_logical_addresses_to_physical_blocks() {
    let mut session = session();
    let mut pcm = Audio::default();
    let probe = session.probe().unwrap();
    assert_eq!(probe.last_writer_tracking(), Some(false));
    assert_eq!(
        probe.last_writer(PROGRAM_RAM, 0x10_0000),
        Err(DebugError::Unavailable)
    );
    probe.set_last_writer_tracking(true).unwrap();
    assert!(probe.armed());
    assert_eq!(debug_field(&mut session, &mut pcm), RunOutcome::FrameDone);

    let probe = session.probe().unwrap();
    assert_eq!(
        probe.last_writer_storage(NEO_M68K_SPACE, 0x10_0001),
        Some((PROGRAM_RAM, 0x10_0001))
    );
    assert_eq!(
        probe.last_writer_storage(NEO_Z80_SPACE, 0x8000),
        Some((Z80_RAM, 0x8000))
    );
    // A system-ROM address is not a write target.
    assert_eq!(probe.last_writer_storage(NEO_M68K_SPACE, 0xc0_0000), None);
    let LastWriter::Covered {
        from,
        through,
        write,
    } = probe.last_writer(PROGRAM_RAM, 0x10_0001).unwrap()
    else {
        panic!("the loop writes this byte every iteration")
    };
    assert_eq!(write.origin, WriterOrigin::Instruction { pc: 0xc0_010e });
    assert_eq!((write.source, write.lanes), (NEO_M68K, 3));
    assert!(from.edge <= write.at.edge && write.at.edge <= through.edge);
    assert_eq!(through, session.cut());
    // Each byte reports its own half of the word cycle, as the Mega Drive ring does.
    let stored = peek(&mut session, PROGRAM_RAM, 0x10_0000, 2);
    assert_eq!(u64::from(stored[1]), write.value);
    let LastWriter::Covered { write: upper, .. } = session
        .probe()
        .unwrap()
        .last_writer(PROGRAM_RAM, 0x10_0000)
        .unwrap()
    else {
        panic!("the upper byte of the same cycle")
    };
    assert_eq!(u64::from(stored[0]), upper.value);
    assert_eq!((upper.at, upper.lanes), (write.at, write.lanes));

    // The BSR's push is attributed to the BSR.
    let probe = session.probe().unwrap();
    let LastWriter::Covered { write, .. } = probe.last_writer(PROGRAM_RAM, 0x10_cffd).unwrap()
    else {
        panic!("the stack push")
    };
    assert_eq!(write.origin, WriterOrigin::Instruction { pc: 0xc0_010a });
    // The Z80's own stack lives in its RAM.
    assert!(matches!(
        probe.last_writer(Z80_RAM, 0xfffe).unwrap(),
        LastWriter::Covered { write, .. } if write.source == NEO_Z80 && write.lanes == 1
    ));
    // A byte nothing wrote reports the span instead of a writer.
    assert!(matches!(
        probe.last_writer(PROGRAM_RAM, 0x18_0000).unwrap(),
        LastWriter::UnknownBeforeCoverage { through, .. } if through == session.cut()
    ));
}

#[test]
fn a_resumed_stop_does_not_record_its_write_twice() {
    let mut session = session();
    let mut pcm = Audio::default();
    let start = session.cut();
    let probe = session.probe().unwrap();
    probe.set_last_writer_tracking(true).unwrap();
    probe
        .set_rule(access(
            NEO_M68K,
            NEO_M68K_SPACE,
            0x10_0000..=0x10_0001,
            AccessKind::Write,
            3,
            None,
        ))
        .unwrap();
    for value in 1..=3 {
        let stop = stop_of(debug_field(&mut session, &mut pcm));
        let cut = session.cut();
        let LastWriter::Covered {
            from,
            through,
            write,
        } = session.last_writer(PROGRAM_RAM, 0x10_0001).unwrap()
        else {
            panic!("missing program RAM write");
        };
        assert_eq!((from, through), (start, cut));
        assert_eq!(write.at, stop.at);
        assert_eq!(write.at, Time::ngcd(cut.edge - 1));
        assert_eq!(write.value, value);
        assert_eq!(session.cut(), cut);
    }
    // Three iterations, three writes to the byte.
    assert_eq!(session.debug.writer_runs_at(PROGRAM_RAM, 0x10_0000), 3);
    clear_all(&mut session);
    session.set_last_writer_tracking(false).unwrap();
    assert_matches_plain(&mut session, &mut pcm);
}

#[test]
#[allow(clippy::too_many_lines)] // One scenario per contract.
fn memory_edits_pokes_and_undo_follow_the_mutation_contract() {
    let mut session = session();
    let mut pcm = Audio::default();
    let probe = session.probe().unwrap();
    let transcript = probe.mutation_transcript().unwrap();
    // The two Z80 program edits made at boot are the first transcript entries.
    assert_eq!(transcript.entries.len(), Z80_CODE.len());

    // Refusals apply nothing and write no entry.
    assert_eq!(
        probe.edit_memory(SYSTEM_ROM, 0, &[1]),
        Err(DebugError::Refused)
    );
    assert_eq!(
        probe.edit_memory(PALETTE_RAM, 0, &[1]),
        Err(DebugError::Refused)
    );
    assert_eq!(
        probe.edit_memory(NEO_M68K_SPACE, 0xc0_0100, &[1]),
        Err(DebugError::Refused)
    );
    assert_eq!(
        probe.edit_memory(NEO_M68K_SPACE, 0x30_0000, &[1]),
        Err(DebugError::Refused)
    );
    assert_eq!(
        probe.edit_memory(NEO_M68K_SPACE, 0x100_0000, &[1]),
        Err(DebugError::InvalidTarget)
    );
    assert_eq!(
        probe.edit_memory(NEO_Z80_SPACE, 0xffff, &[1, 2]),
        Err(DebugError::InvalidTarget)
    );
    assert_eq!(
        probe.edit_memory(PROGRAM_RAM, 0x1f_ffff, &[1, 2]),
        Err(DebugError::InvalidTarget)
    );
    assert_eq!(probe.mutation_transcript().unwrap().entries.len(), 2);

    // A change is recorded with its stored before and after image, through
    // either the logical map or the physical block.
    probe
        .edit_memory(NEO_M68K_SPACE, 0x10_0100, &[1, 2, 3, 4])
        .unwrap();
    assert_eq!(peek(&mut session, PROGRAM_RAM, 0x10_0100, 4), [1, 2, 3, 4]);
    let probe = session.probe().unwrap();
    let transcript = probe.mutation_transcript().unwrap();
    let entry = transcript.entries.last().unwrap();
    assert_eq!(entry.origin, MutationOrigin::UserEdit);
    assert_eq!(
        entry.changes,
        [MutationChange::Memory {
            space: NEO_M68K_SPACE,
            address: 0x10_0100,
            before: vec![0; 4],
            after: vec![1, 2, 3, 4],
        }]
    );
    assert!(transcript.can_undo && !transcript.can_redo);
    // Writing what is already stored is an accepted no-op.
    probe
        .edit_memory(PROGRAM_RAM, 0x10_0100, &[1, 2, 3, 4])
        .unwrap();
    assert_eq!(probe.mutation_transcript().unwrap().entries.len(), 3);

    // Undo and redo are themselves recorded, after a value match.
    probe.undo_mutation().unwrap();
    assert_eq!(peek(&mut session, PROGRAM_RAM, 0x10_0100, 4), [0; 4]);
    let probe = session.probe().unwrap();
    let transcript = probe.mutation_transcript().unwrap();
    assert!(!transcript.can_undo && transcript.can_redo);
    assert_eq!(transcript.entries.len(), 4);
    probe.redo_mutation().unwrap();
    assert_eq!(peek(&mut session, PROGRAM_RAM, 0x10_0100, 4), [1, 2, 3, 4]);

    // GDB-style writes need the exact cut.
    let probe = session.probe().unwrap();
    let cut = probe.pause().unwrap();
    probe.write(PROGRAM_RAM, 0x10_0200, 3, 0xabcd, cut).unwrap();
    probe.write(PROGRAM_RAM, 0x10_0203, 1, 0x00ee, cut).unwrap();
    assert_eq!(
        probe.write(PROGRAM_RAM, 0x10_0200, 3, 0, Time::ngcd(cut.edge + 1)),
        Err(DebugError::InvalidTarget)
    );
    assert_eq!(
        probe.write(PROGRAM_RAM, 0x10_0200, 0, 0, cut),
        Err(DebugError::InvalidTarget)
    );
    assert_eq!(
        peek(&mut session, PROGRAM_RAM, 0x10_0200, 4),
        [0xab, 0xcd, 0, 0xee]
    );

    // Register pokes need an instruction boundary: the reset cut has none, a
    // step stop does. They are validated as a batch, applied atomically and undoable.
    let probe = session.probe().unwrap();
    assert_eq!(
        probe.poke_register(RegisterPoke {
            master: NEO_M68K,
            name: "D3",
            value: 1
        }),
        Err(DebugError::Unavailable)
    );
    let at = probe.set_rule(instruction(NEO_M68K, 0xc0_010c)).unwrap();
    stop_of(debug_field(&mut session, &mut pcm));
    let probe = session.probe().unwrap();
    probe.clear_rule(at).unwrap();
    probe
        .step(StepUnit::Instruction { master: NEO_M68K })
        .unwrap();
    stop_of(debug_field(&mut session, &mut pcm));
    let probe = session.probe().unwrap();
    probe
        .poke_register(RegisterPoke {
            master: NEO_M68K,
            name: "D3",
            value: 0x1234,
        })
        .unwrap();
    assert_eq!(register(&mut session, NEO_M68K, "D3"), 0x1234);
    let probe = session.probe().unwrap();
    assert_eq!(
        probe.poke_registers(&[
            RegisterPoke {
                master: NEO_M68K,
                name: "D4",
                value: 7
            },
            RegisterPoke {
                master: NEO_M68K,
                name: "IRD",
                value: 7
            },
        ]),
        Err(DebugError::Refused)
    );
    assert_eq!(register(&mut session, NEO_M68K, "D4"), 0);
    let probe = session.probe().unwrap();
    assert_eq!(
        probe.poke_register(RegisterPoke {
            master: NEO_Z80,
            name: "IM",
            value: 9
        }),
        Err(DebugError::InvalidTarget)
    );
    probe.undo_mutation().unwrap();
    assert_eq!(register(&mut session, NEO_M68K, "D3"), 0);

    // After execution the cut and epoch moved on: the head is no longer
    // undoable, and the earlier entries are history.
    assert_eq!(debug_field(&mut session, &mut pcm), RunOutcome::FrameDone);
    let probe = session.probe().unwrap();
    assert_eq!(probe.undo_mutation(), Err(DebugError::Unavailable));
    assert!(!probe.mutation_transcript().unwrap().can_undo);
    // A write that names an earlier cut is refused, not applied late.
    let cut = probe.pause().unwrap();
    assert_eq!(
        probe.write(PROGRAM_RAM, 0x10_0200, 3, 0, Time::ngcd(cut.edge - 1)),
        Err(DebugError::Refused)
    );
}

#[test]
fn an_edit_stops_a_pending_step_and_changes_what_runs() {
    let mut session = session();
    let mut pcm = Audio::default();
    let probe = session.probe().unwrap();
    let call = probe.set_rule(instruction(NEO_M68K, 0xc0_010c)).unwrap();
    stop_of(debug_field(&mut session, &mut pcm));
    let probe = session.probe().unwrap();
    probe.clear_rule(call).unwrap();
    probe
        .step(StepUnit::Instruction { master: NEO_M68K })
        .unwrap();
    stop_of(debug_field(&mut session, &mut pcm));
    // A register poke needs an instruction boundary, which the step stop is.
    // It cancels the step armed after it, which the edit invalidated.
    let probe = session.probe().unwrap();
    probe
        .step(StepUnit::Instruction { master: NEO_M68K })
        .unwrap();
    assert!(probe.armed());
    probe
        .poke_register(RegisterPoke {
            master: NEO_M68K,
            name: "D0",
            value: 0x7000,
        })
        .unwrap();
    assert!(!probe.armed());
    assert_eq!(debug_field(&mut session, &mut pcm), RunOutcome::FrameDone);
    let stored = peek(&mut session, PROGRAM_RAM, 0x10_0000, 2);
    assert!(u16::from_be_bytes([stored[0], stored[1]]) >= 0x7000);
}

#[test]
fn a_freeze_arms_the_probe_and_a_search_does_not() {
    use top_host_api::{
        MemorySearchEndian, MemorySearchFormat, MemorySearchInitial, MemorySearchRequest,
        MemorySearchSignedness, MemorySearchWidth,
    };

    let mut session = session();
    let mut pcm = Audio::default();
    assert!(!session.probe().unwrap().armed());
    let request = MemorySearchRequest {
        space: PROGRAM_RAM,
        address: 0x10_0000,
        len: 32,
        format: MemorySearchFormat {
            width: MemorySearchWidth::Byte,
            endian: MemorySearchEndian::Little,
            signedness: MemorySearchSignedness::Unsigned,
        },
        initial: MemorySearchInitial::Unknown,
    };
    session
        .probe()
        .unwrap()
        .memory_search_start(request)
        .unwrap();
    assert!(session.probe().unwrap().memory_search_page(0, 1).is_ok());
    assert!(!session.probe().unwrap().armed());

    let id = session
        .probe()
        .unwrap()
        .add_freeze(PROGRAM_RAM, 0x10_0000, 1)
        .unwrap();
    assert!(session.probe().unwrap().armed());
    debug_field(&mut session, &mut pcm);
    assert!(session.probe().unwrap().armed());
    session.probe().unwrap().remove_freeze(id).unwrap();
    assert!(!session.probe().unwrap().armed());
}

#[test]
fn freezes_hold_bytes_at_field_ends_and_memory_search_feeds_them() {
    let mut session = session();
    let mut pcm = Audio::default();
    let probe = session.probe().unwrap();
    assert_eq!(
        probe.add_freeze(NEO_M68K_SPACE, 0x10_0000, 2),
        Err(DebugError::Refused)
    );
    assert_eq!(
        probe.add_freeze(SYSTEM_ROM, 0, 2),
        Err(DebugError::Unsupported)
    );
    assert_eq!(
        probe.add_freeze(PROGRAM_RAM, 0x1f_ffff, 2),
        Err(DebugError::InvalidTarget)
    );

    // Search: sample the loop counter, let it change, refine, freeze the hit.
    let format = MemorySearchFormat {
        width: MemorySearchWidth::Word,
        endian: MemorySearchEndian::Big,
        signedness: MemorySearchSignedness::Unsigned,
    };
    let summary = probe
        .memory_search_start(MemorySearchRequest {
            space: PROGRAM_RAM,
            address: 0x10_0000,
            len: 4,
            format,
            initial: MemorySearchInitial::Unknown,
        })
        .unwrap();
    assert_eq!(summary.total, 3);
    assert_eq!(
        probe.memory_search_start(MemorySearchRequest {
            space: SYSTEM_ROM,
            address: 0,
            len: 4,
            format,
            initial: MemorySearchInitial::Unknown,
        }),
        Err(DebugError::InvalidTarget)
    );
    assert_eq!(debug_field(&mut session, &mut pcm), RunOutcome::FrameDone);
    let probe = session.probe().unwrap();
    let summary = probe
        .memory_search_refine(MemorySearchRefinement::Changed)
        .unwrap();
    // The words at offsets 0 and 1 both cover the changing low byte.
    assert_eq!(summary.total, 2);
    let page = probe.memory_search_page(0, 8).unwrap();
    assert_eq!(page.rows.len(), 2);
    let row = page.rows[0];
    assert_eq!(row.address, 0x10_0000);
    let id = probe
        .freeze_memory_search_result(&summary.revision, row.address)
        .unwrap();
    let frozen = probe.freezes();
    assert_eq!((frozen.len(), frozen[0].id), (1, id));
    assert_eq!(frozen[0].bytes.len(), 2);
    probe.memory_search_clear().unwrap();
    assert_eq!(probe.memory_search_page(0, 1), Err(DebugError::Unavailable));

    // The loop rewrites the word all field long. At the field end the frozen
    // bytes are back, and the transcript says a freeze did it.
    assert_eq!(debug_field(&mut session, &mut pcm), RunOutcome::FrameDone);
    assert_eq!(
        peek(&mut session, PROGRAM_RAM, 0x10_0000, 2),
        frozen[0].bytes
    );
    let probe = session.probe().unwrap();
    assert_eq!(
        probe
            .mutation_transcript()
            .unwrap()
            .entries
            .last()
            .unwrap()
            .origin,
        MutationOrigin::Freeze
    );
    probe.remove_freeze(id).unwrap();
    assert_eq!(probe.remove_freeze(id), Err(DebugError::InvalidTarget));
    assert!(probe.add_freeze(PROGRAM_RAM, 0x10_0000, 2).is_ok());
    probe.clear_freezes().unwrap();
    assert!(probe.freezes().is_empty());
}

#[test]
fn a_savestate_load_clears_freezes_searches_and_history() {
    let mut session = session();
    let mut pcm = Audio::default();
    assert_eq!(debug_field(&mut session, &mut pcm), RunOutcome::FrameDone);
    let probe = session.probe().unwrap();
    probe.add_freeze(PROGRAM_RAM, 0x10_0000, 2).unwrap();
    session.debug.set_writer_tracking(true);
    session.restored_timeline();
    let probe = session.probe().unwrap();
    assert!(probe.freezes().is_empty());
    assert!(!probe.mutation_transcript().unwrap().can_undo);
    assert_eq!(
        probe.last_writer(PROGRAM_RAM, 0x10_0000),
        Err(DebugError::Unavailable)
    );
}

#[test]
fn a_field_rule_runs_to_that_field_without_arming_the_stoppable_path() {
    use crate::debug::neo::NEO_VIDEO;

    let mut session = session();
    let mut pcm = Audio::default();
    let probe = session.probe().unwrap();
    let field = probe
        .set_rule(Rule {
            source: NEO_VIDEO,
            selector: RuleSelector::Field { index: 1 },
        })
        .unwrap();
    assert!(!probe.armed());
    assert_eq!(debug_field(&mut session, &mut pcm), RunOutcome::FrameDone);
    let RunOutcome::Stopped(reason) = debug_field(&mut session, &mut pcm) else {
        panic!("expected the field rule to stop at the end of field 1")
    };
    assert!(reason.field_finalized);
    assert_eq!(reason.cut, Time::ngcd(2 * Grid::FIELD));
    assert_eq!(
        (reason.stops[0].rule_id, &reason.stops[0].detail),
        (field, &StopDetail::FieldEnd)
    );
    assert_eq!(
        session.probe().unwrap().set_rule(Rule {
            source: NEO_M68K,
            selector: RuleSelector::Field { index: 1 },
        }),
        Err(DebugError::InvalidTarget)
    );
}

#[test]
fn an_edit_inside_the_instruction_window_refills_the_prefetch() {
    let mut session = session();
    let mut pcm = Audio::default();
    let probe = session.probe().unwrap();
    let at = probe.set_rule(instruction(NEO_M68K, 0xc0_010c)).unwrap();
    stop_of(debug_field(&mut session, &mut pcm));
    let probe = session.probe().unwrap();
    probe.clear_rule(at).unwrap();
    probe
        .step(StepUnit::Instruction { master: NEO_M68K })
        .unwrap();
    stop_of(debug_field(&mut session, &mut pcm));

    // Park the 68000 on RAM code: `addq.l #1,d2` and a branch back to it.
    let probe = session.probe().unwrap();
    probe
        .edit_memory(PROGRAM_RAM, 0x10_0400, &[0x52, 0x82, 0x60, 0xfc])
        .unwrap();
    probe
        .poke_register(RegisterPoke {
            master: NEO_M68K,
            name: "PC",
            value: 0x10_0400,
        })
        .unwrap();
    // Rewrite the instruction the CPU already holds: the prefetched word must
    // follow the edit, or `addq.l #1` would run in place of `addq.l #2`.
    probe
        .edit_memory(PROGRAM_RAM, 0x10_0400, &[0x54, 0x82])
        .unwrap();
    probe
        .step(StepUnit::Instruction { master: NEO_M68K })
        .unwrap();
    stop_of(debug_field(&mut session, &mut pcm));
    assert_eq!(register(&mut session, NEO_M68K, "D2"), 2);
    assert_eq!(pc_of(&mut session, NEO_M68K), 0x10_0402);
}

/// 68000 loop that writes the Z80 command latch and reads the reply latch.
///
/// ```text
/// c00100  move.b #1,$ff0183   release the Z80
/// c00108  moveq  #0,d0
/// c0010a  addq.l #1,d0
/// c0010c  move.b d0,$320000   post a command
/// c00112  move.b $320000,d1   read the reply
/// c00118  bra.s  c0010a
/// ```
fn mailbox_firmware() -> Firmware {
    let mut system = vec![0; SYSTEM_ROM_LEN];
    system[..8].copy_from_slice(&[0x00, 0x10, 0xd0, 0x00, 0x00, 0xc0, 0x01, 0x00]);
    let main: [u16; 13] = [
        0x13fc, 1, 0x00ff, 0x0183, 0x7000, 0x5280, 0x13c0, 0x0032, 0x0000, 0x1239, 0x0032, 0x0000,
        0x60f0,
    ];
    for (bytes, word) in system[0x100..0x11a].chunks_exact_mut(2).zip(main) {
        bytes.copy_from_slice(&word.to_be_bytes());
    }
    Firmware::from_normalized(system.into(), vec![0; ZOOM_ROM_LEN].into()).unwrap()
}

/// Z80 loop: `LD A,5`, `OUT ($0C),A` (reply), `IN A,($00)` (command), `JR` back.
const MAILBOX_Z80: [u8; 8] = [0x3e, 0x05, 0xd3, 0x0c, 0xdb, 0x00, 0x18, 0xf8];

fn mailbox_session() -> NgcdSession {
    let mut session = NgcdSession::from_ngcd_system(
        System::ngcd_boot_with_media(
            PROFILE,
            mailbox_firmware(),
            None,
            NonZeroU64::MIN,
            Box::default(),
            None,
        )
        .unwrap(),
    );
    session
        .probe()
        .unwrap()
        .edit_memory(Z80_RAM, 0, &MAILBOX_Z80)
        .unwrap();
    session
}

/// T-NEO-DBG2: the panel pairs the 68000's writes and reads of the mailbox with the
/// Z80's, and observing changes nothing: the machine, its digests and its PCM equal
/// those of the same two fields with the panel off.
#[test]
fn bus_telemetry_pairs_the_mailbox_and_leaves_the_run_alone() {
    let mut session = mailbox_session();
    let probe = session.probe().unwrap();
    assert_eq!(probe.neo_bus_tracking(), Some(false));
    assert_eq!(probe.neo_bus_view(), Err(DebugError::Unavailable));
    assert_eq!(probe.clear_neo_bus(), Err(DebugError::Unavailable));
    probe.set_neo_bus(true).unwrap();
    assert_eq!(probe.neo_bus_tracking(), Some(true));
    assert!(probe.armed(), "the panel needs the observed path");

    let mut pcm = Audio::default();
    for _ in 0..2 {
        assert_eq!(debug_field(&mut session, &mut pcm), RunOutcome::FrameDone);
    }

    let view = session.probe().unwrap().neo_bus_view().unwrap();
    let t = view.totals;
    assert!(view.enabled);
    assert_eq!(view.profile.map(|p| p.board), Some("Neo Geo CD"));
    assert!(t.commands_posted > 0 && t.commands_read > 0, "{t:?}");
    assert!(t.replies_posted > 0 && t.replies_read > 0, "{t:?}");
    // The 68000's loop is about 2.4 times shorter than the Z80's, so it overwrites
    // commands the Z80 has not read and polls a reply that is not new.
    assert!(t.commands_dropped > 0, "{t:?}");
    assert!(t.reply_polls > 0, "{t:?}");
    // The Z80 never enables the command NMI.
    assert_eq!(t.nmis_raised, 0);
    // Two consecutive observed fields are one continuous observation.
    assert_eq!(view.gaps, 0);
    assert_eq!(view.totals.m68k.waits + view.totals.z80.waits, 0);
    // Every read pairs with a write on the board's grid. The tie policy orders the
    // 68000's effect before the Z80's at one tick (ADR-0021, "What happens at one tick"):
    // a Z80 port-00 read at the tick of the command write sees it, so a command's delay
    // can be zero ticks. A reply written by the Z80 at the tick of the 68000's read is
    // not seen by that read, so a reply's delay is at least one tick.
    for record in &view.mailbox {
        match record.kind {
            NeoMailboxKind::CommandRead { delay_ticks, .. } => {
                assert!(delay_ticks.is_some(), "{record:?}");
            }
            NeoMailboxKind::ReplyRead { delay_ticks, .. } => {
                assert!(delay_ticks.is_some_and(|ticks| ticks > 0), "{record:?}");
            }
            _ => {}
        }
    }
    assert!(
        view.mailbox.iter().any(|record| matches!(
            record.kind,
            NeoMailboxKind::CommandRead {
                delay_ticks: Some(0),
                ..
            }
        )),
        "the Z80 and 68000 loops meet on a tick in two fields"
    );

    let mut plain = mailbox_session();
    let mut plain_pcm = Audio::default();
    for _ in 0..2 {
        assert_eq!(
            debug_field(&mut plain, &mut plain_pcm),
            RunOutcome::FrameDone
        );
    }
    assert_eq!(session.cut(), plain.cut());
    assert_eq!(session.digests(), plain.digests());
    assert_eq!(pcm, plain_pcm);
    assert_eq!(
        save(&mut session, StateContext::SameBinary),
        save(&mut plain, StateContext::SameBinary)
    );

    // Clearing starts a new epoch and empties the records; switching off releases them.
    let probe = session.probe().unwrap();
    let epoch = view.epoch;
    probe.clear_neo_bus().unwrap();
    let cleared = probe.neo_bus_view().unwrap();
    assert!(cleared.epoch > epoch);
    assert_eq!(cleared.totals, NeoBusTotals::default());
    assert!(cleared.mailbox.is_empty());
    probe.set_neo_bus(false).unwrap();
    assert_eq!(probe.neo_bus_tracking(), Some(false));
    assert!(!probe.armed());
    assert_eq!(probe.neo_bus_view(), Err(DebugError::Unavailable));
}

/// A load replaces the timeline: the records and everything open go with it.
#[test]
fn a_savestate_load_discontinues_the_bus_telemetry() {
    let mut session = mailbox_session();
    session.probe().unwrap().set_neo_bus(true).unwrap();
    let mut pcm = Audio::default();
    assert_eq!(debug_field(&mut session, &mut pcm), RunOutcome::FrameDone);
    let before = session.probe().unwrap().neo_bus_view().unwrap();
    assert!(before.totals.commands_posted > 0);
    session.restored_timeline();
    let after = session.probe().unwrap().neo_bus_view().unwrap();
    assert!(after.epoch > before.epoch);
    assert_eq!(after.totals, NeoBusTotals::default());
    assert!(after.mailbox.is_empty());
    assert_eq!(after.snapshot, NeoBusSnapshot::default());
    // The run after a load starts a new observation, not a gap in the old one.
    assert_eq!(debug_field(&mut session, &mut pcm), RunOutcome::FrameDone);
    let resumed = session.probe().unwrap().neo_bus_view().unwrap();
    assert_eq!(resumed.gaps, 0);
    assert!(resumed.totals.commands_posted > 0);
}

// ---- T-NEO-DBG8: names, source lines and `file:line` breakpoints ----------

/// The 68000 listing of `firmware()` in vasm's old format, as an author's build
/// would write it.
const FIRMWARE_LISTING: &str = "\
F00:0001               org     $c00100
F00:0002       Reset:
F00:0003               move.b  #1,$ff0183
               S01:00C00100:  13 FC 00 01 00 FF 01 83
F00:0004               moveq   #0,d0
               S01:00C00108:  70 00
F00:0005       Loop:   bsr.s   Sub
               S01:00C0010A:  61 14
F00:0006               addq.l  #1,d0
               S01:00C0010C:  52 80
F00:0007               move.w  d0,$100000
               S01:00C0010E:  33 C0 00 10 00 00
F00:0008               bra.s   Loop
               S01:00C00114:  60 F4
F00:0009               org     $c00120
F00:0010       Sub:    addq.l  #1,d1
               S02:00C00120:  52 81
F00:0011               addq.l  #1,d1
               S02:00C00122:  52 81
F00:0012               rts
               S02:00C00124:  4E 75
F00:0013


Sections:
S01  org0001:c00100
S02  org0002:c00120


Sources:
F00  firmware.s


Symbols:
Sub EXPR(12583200=0xc00120) ABS
Loop EXPR(12583178=0xc0010a) ABS
Reset EXPR(12583168=0xc00100) ABS

There have been no errors.
";

const FIRMWARE_SOURCE: &str = "\
        org     $c00100
Reset:
        move.b  #1,$ff0183
        moveq   #0,d0
Loop:   bsr.s   Sub
        addq.l  #1,d0
        move.w  d0,$100000
        bra.s   Loop
        org     $c00120
Sub:    addq.l  #1,d1
        addq.l  #1,d1
        rts
";

/// The assembly lines of `Z80_CODE` in an SDCC SDCDB file.
const SOUND_CDB: &str =
    "L:A$sound$1:0\nL:A$sound$2:3\nL:A$sound$9:10\nL:A$sound$10:11\nL:A$sound$11:12\n";

const SOUND_SOURCE: &str = "\
        call    bump
again:  jr      again
;
;
;
;
;
;
bump:   inc     a
        inc     a
        ret
";

fn source_rule(source: SourceId, file: &str, line: u32) -> Rule {
    Rule {
        source,
        selector: RuleSelector::SourceLine {
            file: file.into(),
            line,
            bound_line: None,
        },
    }
}

fn with_source(session: &mut NgcdSession) {
    let symbols = session.symbols();
    assert!(
        symbols
            .add_listing("firmware.lst", FIRMWARE_LISTING)
            .unwrap()
            .is_empty()
    );
    assert!(
        symbols
            .add_sdcc_cdb("sound.cdb", SOUND_CDB)
            .unwrap()
            .is_empty()
    );
    symbols.load_sources(|path, _, _| match path {
        "firmware.s" => Ok(FIRMWARE_SOURCE.into()),
        "sound.s" => Ok(SOUND_SOURCE.into()),
        _ => Err("unexpected source".into()),
    });
}

#[test]
fn names_label_the_location_listing_and_stops_of_both_cpus() {
    let mut session = session();
    session
        .symbols()
        .add_map(
            "fw.sym",
            "m68k c00100 reset\nm68k c00120 add_two\nm68k 100000 mailbox\n\
             z80 0000 sound_entry\nz80 0010 bump\n",
        )
        .unwrap();
    let mut pcm = Audio::default();
    let probe = session.probe().unwrap();
    assert_eq!(
        probe.symbol_at(NEO_M68K, 0xc0_0124, None),
        Some(("add_two".into(), 4))
    );
    assert_eq!(
        probe.symbol_at(NEO_Z80, 0x11, None),
        Some(("bump".into(), 1))
    );
    assert_eq!(probe.symbol_at(SourceId(99), 0x11, None), None);
    // A storage block is named through the CPU map that reaches it.
    for (space, offset, name, distance) in [
        (PROGRAM_RAM, 0x10_0004, "mailbox", 4),
        (SYSTEM_ROM, 0x120, "add_two", 0),
        (Z80_RAM, 0x11, "bump", 1),
        (NEO_M68K_SPACE, 0xc0_0102, "reset", 2),
        (NEO_Z80_SPACE, 0x10, "bump", 0),
    ] {
        assert_eq!(
            probe.space_symbol(space, offset),
            Some((name.into(), distance)),
            "{space:?} {offset:#x}"
        );
    }
    assert_eq!(probe.space_symbol(PALETTE_RAM, 0), None);

    // Listing rows carry their own name and the name of a branch target.
    let rows = probe.listing(NEO_M68K, 0xc0_0120, 2).unwrap();
    assert_eq!(rows[0].label, Some(("add_two".into(), 0)));
    assert_eq!(rows[1].label, Some(("add_two".into(), 2)));
    let call = probe.listing(NEO_M68K, 0xc0_010a, 1).unwrap();
    assert_eq!(call[0].target, Some(("add_two".into(), 0)));

    // A label breakpoint stops there, and the stop and the location name it.
    assert_eq!(probe.break_at_label("nope"), Err(DebugError::InvalidTarget));
    let id = probe.break_at_label("add_two").unwrap();
    let stop = stop_of(debug_field(&mut session, &mut pcm));
    assert_eq!(stop.rule_id, id);
    assert_eq!(stop.detail, StopDetail::Instruction { pc: 0xc0_0120 });
    assert_eq!(
        stop.location.unwrap().label,
        Some(("add_two".into(), 0)),
        "the stop names its instruction"
    );
    let here = session.probe().unwrap().location(NEO_M68K).unwrap();
    assert_eq!(here.label, Some(("add_two".into(), 0)));
    let probe = session.probe().unwrap();
    probe.clear_rule(id).unwrap();
    let z80 = probe.break_at_label("z80:bump").unwrap();
    let stop = stop_of(debug_field(&mut session, &mut pcm));
    assert_eq!((stop.source, stop.rule_id), (NEO_Z80, z80));
}

/// Run the first field with only `rule` armed and return its one stop.
fn stop_at(rule: Rule) -> (RuleId, top_host_api::DebugStop) {
    let mut session = session();
    with_source(&mut session);
    let id = session.probe().unwrap().set_rule(rule).unwrap();
    let stop = stop_of(debug_field(&mut session, &mut Audio::default()));
    (id, stop)
}

#[test]
fn a_source_line_rule_stops_at_the_line_on_its_own_cpu() {
    // The 68000 stops at the first `addq.l #1,d0`; the Z80 at `bump`.
    let (id, stop) = stop_at(source_rule(NEO_M68K, "firmware.s", 6));
    assert_eq!((stop.source, stop.rule_id), (NEO_M68K, id));
    assert_eq!(stop.detail, StopDetail::Instruction { pc: 0xc0_010c });
    let (id, stop) = stop_at(source_rule(NEO_Z80, "sound.s", 9));
    assert_eq!((stop.source, stop.rule_id), (NEO_Z80, id));
    assert_eq!(stop.detail, StopDetail::Instruction { pc: 0x10 });
}

#[test]
fn a_source_line_rule_binds_dedups_and_clears() {
    let mut session = session();
    with_source(&mut session);
    let mut pcm = Audio::default();
    let probe = session.probe().unwrap();
    let selector = |probe: &dyn Probe, id| {
        probe
            .rules()
            .into_iter()
            .find(|(rule, _)| *rule == id)
            .map(|(_, rule)| rule.selector)
            .unwrap()
    };

    let exact = probe
        .set_rule(source_rule(NEO_M68K, "firmware.s", 6))
        .unwrap();
    assert_eq!(
        selector(probe, exact),
        RuleSelector::SourceLine {
            file: "firmware.s".into(),
            line: 6,
            bound_line: Some(6)
        }
    );
    // A line without code binds to the next line that has some.
    let bound = probe.set_rule(source_rule(NEO_Z80, "sound.s", 4)).unwrap();
    assert_eq!(
        selector(probe, bound),
        RuleSelector::SourceLine {
            file: "sound.s".into(),
            line: 4,
            bound_line: Some(9)
        }
    );
    // The same addresses are the same rule. Another CPU has no such file.
    assert_eq!(
        probe.set_rule(source_rule(NEO_Z80, "sound.s", 9)),
        Ok(bound)
    );
    assert_eq!(probe.rules().len(), 2);
    for (source, file, line) in [
        (NEO_M68K, "sound.s", 9),
        (NEO_M68K, "firmware.s", 0),
        (NEO_M68K, "firmware.s", 99),
        (NEO_M68K, "missing.s", 6),
    ] {
        assert_eq!(
            probe.set_rule(source_rule(source, file, line)),
            Err(DebugError::InvalidTarget),
            "{file}:{line}"
        );
    }
    assert!(probe.armed());

    // Replacing a rule drops its addresses: only the new line stops.
    probe.clear_rule(bound).unwrap();
    let moved = probe
        .replace_rule(exact, source_rule(NEO_M68K, "firmware.s", 11))
        .unwrap();
    assert_ne!(moved, exact);
    assert_eq!(probe.rules().len(), 1);
    let stop = stop_of(debug_field(&mut session, &mut pcm));
    assert_eq!(stop.rule_id, moved);
    assert_eq!(stop.detail, StopDetail::Instruction { pc: 0xc0_0122 });

    // Clearing the last rule disarms the run.
    let probe = session.probe().unwrap();
    probe.clear_rule(moved).unwrap();
    assert!(!probe.armed());
    assert_eq!(probe.clear_rule(moved), Err(DebugError::UnknownRule));
}

#[test]
fn the_source_view_shows_the_line_of_the_current_instruction() {
    let mut session = session();
    with_source(&mut session);
    let probe = session.probe().unwrap();

    let SourceView::Excerpt {
        file,
        current_line,
        lines,
        diagnostic,
    } = probe.source_view(NEO_Z80, Some(0x11), false).unwrap()
    else {
        panic!("expected an excerpt")
    };
    assert_eq!(
        (file.as_str(), current_line, diagnostic),
        ("sound.s", 10, None)
    );
    let row = |line| lines.iter().find(|row| row.line == line).unwrap();
    assert_eq!(row(10).text, "        inc     a");
    assert!(row(9).can_break && row(10).can_break);
    assert!(row(10).listing.is_empty());

    // With the disassembly interleaved, the line shows its own instruction.
    let SourceView::Excerpt { lines, .. } = probe.source_view(NEO_Z80, Some(0x11), true).unwrap()
    else {
        panic!("expected an excerpt")
    };
    let listing = &lines.iter().find(|row| row.line == 10).unwrap().listing;
    assert_eq!(listing.len(), 1);
    assert_eq!(listing[0].pc, 0x11);

    let SourceView::Excerpt {
        file, current_line, ..
    } = probe.source_view(NEO_M68K, Some(0xc0_0122), false).unwrap()
    else {
        panic!("expected an excerpt")
    };
    assert_eq!((file.as_str(), current_line), ("firmware.s", 11));

    // An address with no line says so; a CPU without a table shows nothing.
    assert!(matches!(
        probe.source_view(NEO_Z80, Some(0x4000), false),
        Some(SourceView::Unavailable(_))
    ));
    assert_eq!(probe.source_view(SourceId(99), Some(0), false), None);
}

#[test]
fn a_session_without_symbols_shows_no_source_and_runs_the_same() {
    let mut session = session();
    let probe = session.probe().unwrap();
    assert_eq!(probe.source_view(NEO_M68K, Some(0xc0_0100), false), None);
    assert_eq!(probe.symbol_at(NEO_M68K, 0xc0_0100, None), None);
    assert_eq!(
        probe.break_at_label("anything"),
        Err(DebugError::InvalidTarget)
    );
    assert_eq!(
        probe.set_rule(source_rule(NEO_M68K, "firmware.s", 6)),
        Err(DebugError::InvalidTarget)
    );
    let rows = probe.listing(NEO_M68K, 0xc0_0100, 1).unwrap();
    assert_eq!(rows[0].label, None);
    assert!(!probe.armed());
}

/// T-NEO-DBG4: the mailbox accesses reach the event view on the beam their tick falls on,
/// in order, and observing changes nothing: the machine, its digests and its PCM equal
/// those of the same two fields with the capture off.
#[test]
fn event_capture_places_the_mailbox_on_the_beam_and_leaves_the_run_alone() {
    let mut session = mailbox_session();
    let probe = session.probe().unwrap();
    assert_eq!(probe.neo_events_tracking(), Some(false));
    assert_eq!(probe.neo_events_view(), Err(DebugError::Unavailable));
    assert_eq!(probe.clear_neo_events(), Err(DebugError::Unavailable));
    probe.set_neo_events(true).unwrap();
    assert_eq!(probe.neo_events_tracking(), Some(true));
    assert!(probe.armed(), "the capture needs the observed path");

    let mut pcm = Audio::default();
    for _ in 0..2 {
        assert_eq!(debug_field(&mut session, &mut pcm), RunOutcome::FrameDone);
    }

    let view = session.probe().unwrap().neo_events_view().unwrap();
    let profile = view.profile.expect("a board profile");
    assert!(view.enabled);
    assert_eq!(profile.board, "Neo Geo CD");
    assert!(profile.cd);
    // Two consecutive observed fields are one continuous observation.
    assert_eq!(view.gaps, 0);
    let has = |wanted: fn(&NeoEventKind) -> bool| view.events.iter().any(|e| wanted(&e.kind));
    assert!(has(|k| matches!(k, NeoEventKind::CommandPosted { .. })));
    assert!(has(|k| matches!(k, NeoEventKind::CommandRead { .. })));
    assert!(has(|k| matches!(k, NeoEventKind::ReplyPosted { .. })));
    assert!(has(|k| matches!(k, NeoEventKind::ReplyRead { .. })));
    for event in &view.events {
        assert_eq!(event.beam, profile.grid.beam(event.at.edge), "{event:?}");
    }
    for pair in view.events.windows(2) {
        assert_eq!(pair[0].seq + 1, pair[1].seq);
        assert!(pair[0].at.edge <= pair[1].at.edge);
    }

    let mut plain = mailbox_session();
    let mut plain_pcm = Audio::default();
    for _ in 0..2 {
        assert_eq!(
            debug_field(&mut plain, &mut plain_pcm),
            RunOutcome::FrameDone
        );
    }
    assert_eq!(session.cut(), plain.cut());
    assert_eq!(session.digests(), plain.digests());
    assert_eq!(pcm, plain_pcm);
    assert_eq!(
        save(&mut session, StateContext::SameBinary),
        save(&mut plain, StateContext::SameBinary)
    );

    // Clearing starts a new epoch and empties the events; switching off releases them.
    let probe = session.probe().unwrap();
    let epoch = view.epoch;
    probe.clear_neo_events().unwrap();
    let cleared = probe.neo_events_view().unwrap();
    assert!(cleared.epoch > epoch);
    assert!(cleared.events.is_empty());
    probe.set_neo_events(false).unwrap();
    assert_eq!(probe.neo_events_tracking(), Some(false));
    assert!(!probe.armed());
    assert_eq!(probe.neo_events_view(), Err(DebugError::Unavailable));
}

/// The bus panel and the event viewer read one observer: either can be on alone, both
/// see the mailbox, and switching one off leaves the other running.
#[test]
fn the_event_and_bus_panels_share_one_observer() {
    let mut session = mailbox_session();
    let probe = session.probe().unwrap();
    probe.set_neo_bus(true).unwrap();
    probe.set_neo_events(true).unwrap();
    let mut pcm = Audio::default();
    assert_eq!(debug_field(&mut session, &mut pcm), RunOutcome::FrameDone);
    let probe = session.probe().unwrap();
    assert!(probe.neo_bus_view().unwrap().totals.commands_posted > 0);
    assert!(
        probe
            .neo_events_view()
            .unwrap()
            .events
            .iter()
            .any(|e| matches!(e.kind, NeoEventKind::CommandPosted { .. }))
    );
    probe.set_neo_bus(false).unwrap();
    assert_eq!(probe.neo_events_tracking(), Some(true));
    assert!(probe.armed());
    probe.set_neo_events(false).unwrap();
    assert!(!probe.armed());
}

fn session_with(firmware: Firmware, z80: &[u8]) -> NgcdSession {
    let mut session = NgcdSession::from_ngcd_system(
        System::ngcd_boot_with_media(
            PROFILE,
            firmware,
            None,
            NonZeroU64::MIN,
            Box::default(),
            None,
        )
        .unwrap(),
    );
    if !z80.is_empty() {
        session
            .probe()
            .unwrap()
            .edit_memory(Z80_RAM, 0, z80)
            .unwrap();
    }
    session
}

/// Run `fields` fields on `session` and on a fresh `plain` session built the same way, and
/// check that observing left the machine, its digests, its PCM and its savestate alone.
fn assert_observation_left_the_run_alone(
    mut session: NgcdSession,
    pcm: &Audio,
    mut plain: NgcdSession,
    fields: usize,
) {
    let mut plain_pcm = Audio::default();
    for _ in 0..fields {
        assert_eq!(
            debug_field(&mut plain, &mut plain_pcm),
            RunOutcome::FrameDone
        );
    }
    assert_eq!(session.cut(), plain.cut());
    assert_eq!(session.digests(), plain.digests());
    assert_eq!(pcm, &plain_pcm);
    assert_eq!(
        save(&mut session, StateContext::SameBinary),
        save(&mut plain, StateContext::SameBinary)
    );
}

/// T-NEO-DBG7: the trace, the code/data logger and the profiler follow both CPUs by the
/// physical block and offset, and the observed run equals the plain one.
#[test]
#[allow(clippy::too_many_lines)] // One scenario per tool.
fn trace_logger_and_profiler_follow_both_cpus_and_leave_the_run_alone() {
    let mut session = session();
    let probe = session.probe().unwrap();
    assert_eq!(probe.trace_cpus(), TraceCpuMask::BOTH);
    assert_eq!(probe.trace_config(), None);
    assert_eq!(probe.cdl_config(), None);
    assert_eq!(probe.md_profiler_enabled(), Some(false));
    assert_eq!(probe.clear_trace_log(), Err(DebugError::Unavailable));
    assert_eq!(
        probe.cdl_read(PROGRAM_RAM, 0, 1),
        Err(DebugError::Unavailable)
    );
    assert_eq!(probe.md_profiler_view(), Err(DebugError::Unavailable));
    // A capacity beyond the ceiling is refused; register capture is supported for both CPUs.
    let mut config = TraceConfig::for_cpus(TraceCpuMask::BOTH);
    config.capacity = MAX_TRACE_CAPACITY + 1;
    assert_eq!(
        probe.set_trace_logging(Some(config)),
        Err(DebugError::InvalidTarget)
    );
    config.capacity = MAX_TRACE_CAPACITY;
    config.capture_registers = true;
    probe.set_trace_logging(Some(config)).unwrap();
    probe.set_cdl_logging(Some(CdlConfig::default())).unwrap();
    probe.set_md_profiler(true).unwrap();
    assert!(probe.armed(), "the tools need the observed path");

    let mut pcm = Audio::default();
    assert_eq!(debug_field(&mut session, &mut pcm), RunOutcome::FrameDone);

    let probe = session.probe().unwrap();
    // Trace: the 68000's `bsr.s` and the Z80's `inc a` with their own bytes and registers.
    let log = probe.trace_log().unwrap();
    assert_eq!(log.total_recorded, log.entries.len() as u64 + log.dropped);
    assert!(log.entries.windows(2).all(|pair| pair[0].seq < pair[1].seq));
    let bsr = log
        .entries
        .iter()
        .find(|entry| entry.source == NEO_M68K && entry.pc == 0xc0_010a)
        .expect("the 68000 ran the call");
    assert_eq!(bsr.instruction_bytes(), [0x61, 0x14]);
    assert!(
        matches!(bsr.registers, Some(TraceRegisters::M68k { .. })),
        "68000 trace entry carries architectural registers: {:?}",
        bsr.registers
    );
    let call = log
        .entries
        .iter()
        .find(|entry| entry.source == NEO_Z80 && entry.pc == 0)
        .expect("the Z80 ran its program");
    assert_eq!(call.instruction_bytes(), [0xcd, 0x10, 0x00]);
    assert!(
        matches!(call.registers, Some(TraceRegisters::Z80 { .. })),
        "Z80 trace entry carries architectural registers: {:?}",
        call.registers
    );
    assert!(
        log.entries
            .iter()
            .any(|entry| entry.source == NEO_Z80 && entry.pc == 0x10 && entry.len == 1)
    );

    // Code/data logger: physical offsets in the system ROM, program RAM and Z80 RAM.
    let rom = probe.cdl_read(SYSTEM_ROM, 0x10a, 2).unwrap();
    assert!(rom[0].contains(CdlFlags::CODE | CdlFlags::M68K), "{rom:?}");
    assert!(
        rom[1].contains(CdlFlags::OPERAND | CdlFlags::M68K),
        "{rom:?}"
    );
    assert!(!rom[0].intersects(CdlFlags::DATA_READ), "{rom:?}");
    let ram = probe.cdl_read(PROGRAM_RAM, 0x10_0000, 2).unwrap();
    assert!(
        ram.iter()
            .all(|flags| flags.contains(CdlFlags::DATA_WRITE | CdlFlags::M68K))
    );
    let z80 = probe.cdl_read(Z80_RAM, 0, 3).unwrap();
    assert!(z80[0].contains(CdlFlags::CODE | CdlFlags::Z80), "{z80:?}");
    assert!(
        z80[1].contains(CdlFlags::OPERAND | CdlFlags::Z80),
        "{z80:?}"
    );
    assert!(
        z80[2].contains(CdlFlags::OPERAND | CdlFlags::Z80),
        "{z80:?}"
    );
    assert!(!z80[1].intersects(CdlFlags::DATA_READ), "{z80:?}");
    assert_eq!(
        probe.cdl_read(PROGRAM_RAM, 0x20_0000, 1),
        Err(DebugError::InvalidTarget)
    );
    let summary = probe.cdl_summary().unwrap();
    assert_eq!(summary.spaces.len(), 3);
    assert!(
        summary
            .spaces
            .iter()
            .all(|space| space.code_bytes > 0 || space.space == PROGRAM_RAM)
    );
    let export = probe.cdl_export_source().unwrap();
    assert!(export.contains("; block 3 System ROM"), "{export}");

    // Profiler: the subroutine and the Z80's call are functions of their own.
    let profile = probe.md_profiler_view().unwrap();
    assert!(profile.m68k.total.executions > 0 && profile.z80.total.executions > 0);
    assert!(
        profile.m68k.functions.iter().any(|row| {
            row.entry.pc == 0xc0_0120 && row.entry.bank.is_none() && row.entries > 0
        })
    );
    assert!(
        profile
            .z80
            .functions
            .iter()
            .any(|row| row.entry.pc == 0x10 && row.entries > 0)
    );
    assert_eq!(profile.gaps, 0);

    assert_observation_left_the_run_alone(session, &pcm, self::session(), 1);

    // Clearing starts a new epoch and keeps the tool on; a load discontinues the trace.
    let mut session = self::session();
    let probe = session.probe().unwrap();
    probe.set_trace_logging(Some(config)).unwrap();
    let mut pcm = Audio::default();
    assert_eq!(debug_field(&mut session, &mut pcm), RunOutcome::FrameDone);
    let before = session.probe().unwrap().trace_log().unwrap();
    assert!(!before.entries.is_empty());
    session.restored_timeline();
    let after = session.probe().unwrap().trace_log().unwrap();
    assert!(after.entries.is_empty() && after.epoch > before.epoch);
    let probe = session.probe().unwrap();
    probe.set_trace_logging(None).unwrap();
    assert_eq!(probe.trace_config(), None);
    assert!(!probe.armed());
}

/// 68000 loop: `lea $3c0002,a1`, then two `move.w d0,(a1)` eight clocks apart.
fn spacing_firmware() -> Firmware {
    let mut system = vec![0; SYSTEM_ROM_LEN];
    system[..8].copy_from_slice(&[0x00, 0x10, 0xd0, 0x00, 0x00, 0xc0, 0x01, 0x00]);
    let main: [u16; 6] = [0x43f9, 0x003c, 0x0002, 0x3280, 0x3280, 0x60fa];
    for (bytes, word) in system[0x100..0x10c].chunks_exact_mut(2).zip(main) {
        bytes.copy_from_slice(&word.to_be_bytes());
    }
    Firmware::from_normalized(system.into(), vec![0; ZOOM_ROM_LEN].into()).unwrap()
}

/// T-NEO-DBG7: two data writes to the VRAM port closer than SNK's twelve clocks are found
/// with the rule they broke, and finding them changes nothing.
#[test]
fn vram_writes_closer_than_the_snk_minimum_are_found() {
    let mut session = session_with(spacing_firmware(), &[]);
    let probe = session.probe().unwrap();
    assert_eq!(probe.neo_faults_tracking(), Some(false));
    assert_eq!(probe.neo_faults_view(), Err(DebugError::Unavailable));
    assert_eq!(probe.clear_neo_faults(), Err(DebugError::Unavailable));
    probe.set_neo_faults(true).unwrap();
    assert!(probe.armed());
    let mut pcm = Audio::default();
    assert_eq!(debug_field(&mut session, &mut pcm), RunOutcome::FrameDone);

    let view = session.probe().unwrap().neo_faults_view().unwrap();
    let found = view
        .found
        .iter()
        .find(|found| found.kind == NeoFaultKind::VramSpacing)
        .expect("the loop breaks the interval");
    assert_eq!(found.rule, Some(NeoSpacingRule::DataToNext));
    assert_eq!(found.bound, 12);
    assert!(
        found.measured < 12 && found.worst <= found.measured,
        "{found:?}"
    );
    assert!(found.count > 1, "{found:?}");
    assert!(found.pc.is_some());
    assert_eq!(view.gaps, 0);
    assert_observation_left_the_run_alone(session, &pcm, session_with(spacing_firmware(), &[]), 1);

    // Clearing forgets the findings and keeps the detectors on.
    let mut session = session_with(spacing_firmware(), &[]);
    let probe = session.probe().unwrap();
    probe.set_neo_faults(true).unwrap();
    let mut pcm = Audio::default();
    assert_eq!(debug_field(&mut session, &mut pcm), RunOutcome::FrameDone);
    let probe = session.probe().unwrap();
    let epoch = probe.neo_faults_view().unwrap().epoch;
    probe.clear_neo_faults().unwrap();
    let cleared = probe.neo_faults_view().unwrap();
    assert!(cleared.found.is_empty() && cleared.epoch > epoch);
    probe.set_neo_faults(false).unwrap();
    assert!(!probe.armed());
}

/// T-NEO-DBG7: a command posted while the Z80 is known to have its NMI disabled.
#[test]
fn a_command_posted_with_the_nmi_gate_closed_is_found() {
    // `OUT ($18),A` closes the gate, then the Z80 spins.
    let mut session = session_with(mailbox_firmware(), &[0xd3, 0x18, 0x18, 0xfe]);
    session.probe().unwrap().set_neo_faults(true).unwrap();
    let mut pcm = Audio::default();
    for _ in 0..2 {
        assert_eq!(debug_field(&mut session, &mut pcm), RunOutcome::FrameDone);
    }
    let view = session.probe().unwrap().neo_faults_view().unwrap();
    let found = view
        .found
        .iter()
        .find(|found| found.kind == NeoFaultKind::CommandNmiDisabled)
        .expect("the 68000 posts commands to a Z80 that closed its NMI");
    assert!(found.count > 0);
    assert!(found.kind.evidence().contains("quirk 10"));
}

/// Z80 program for T-NEO-DBG5 tests: enables NMI (`OUT ($08), A`), starts SSG tone A
/// and ADPCM-A voice 0 (block 0..0), and in the NMI handler at `$0066` reads port `$00`,
/// writes `cmd ^ 0x55` to reply port `$0C`, and updates SSG tone A volume to `$0F`.
fn ym2610_test_z80() -> Vec<u8> {
    let mut code = vec![0u8; 0x90];
    let init: &[u8] = &[
        0x31, 0xfe, 0xff, // LD SP, $FFFE
        0xd3, 0x08, // OUT ($08), A (enable NMI)
        // SSG channel A: period = 4, mixer = $3E (tone A on), vol = 15.
        0x3e, 0x00, 0xd3, 0x04, 0x3e, 0x04, 0xd3, 0x05, // A:$00 = 4
        0x3e, 0x07, 0xd3, 0x04, 0x3e, 0x3e, 0xd3, 0x05, // A:$07 = $3E
        0x3e, 0x08, 0xd3, 0x04, 0x3e, 0x0f, 0xd3, 0x05, // A:$08 = $0F
        // ADPCM-A master = $3F, voice 0 pan/level = $DF, start = 0, end = 0, key on.
        0x3e, 0x01, 0xd3, 0x06, 0x3e, 0x3f, 0xd3, 0x07, // B:$01 = $3F
        0x3e, 0x08, 0xd3, 0x06, 0x3e, 0xdf, 0xd3, 0x07, // B:$08 = $DF
        0x3e, 0x10, 0xd3, 0x06, 0x3e, 0x00, 0xd3, 0x07, // B:$10 = 0
        0x3e, 0x18, 0xd3, 0x06, 0x3e, 0x00, 0xd3, 0x07, // B:$18 = 0
        0x3e, 0x20, 0xd3, 0x06, 0x3e, 0x00, 0xd3, 0x07, // B:$20 = 0
        0x3e, 0x28, 0xd3, 0x06, 0x3e, 0x00, 0xd3, 0x07, // B:$28 = 0
        0x3e, 0x00, 0xd3, 0x06, 0x3e, 0x01, 0xd3, 0x07, // B:$00 = $01
        0x18, 0xfe, // JR -2
    ];
    code[..init.len()].copy_from_slice(init);
    let nmi: &[u8] = &[
        0xdb, 0x00, // IN A, ($00)
        0xee, 0x55, // XOR $55
        0xd3, 0x0c, // OUT ($0C), A
        0xed, 0x45, // RETN
    ];
    code[0x66..0x66 + nmi.len()].copy_from_slice(nmi);
    code
}

#[test]
fn ym2610_panel_mute_and_solo_leave_canonical_pcm_and_digests_unchanged() {
    use top_host_api::{Ym2610MixControl, Ym2610MixSource};

    const PCM_RAM: AddressSpace = AddressSpace(6);
    let make = || {
        let mut s = session_with(firmware(), &ym2610_test_z80());
        let pcm_bytes = [0x35u8; 256];
        s.probe()
            .unwrap()
            .edit_memory(PCM_RAM, 0, &pcm_bytes)
            .unwrap();
        s
    };

    let mut plain = make();
    let mut muted = make();
    let mut soloed = make();

    // Mute both active stems (SSG A + ADPCM-A voice 0) in `muted`, solo SSG A in `soloed`.
    muted
        .set_ym2610_mix(
            Ym2610MixControl::default()
                .with_muted(Ym2610MixSource::Ssg(0), true)
                .with_muted(Ym2610MixSource::AdpcmA(0), true),
        )
        .unwrap();
    soloed
        .set_ym2610_mix(Ym2610MixControl::default().with_solo(Ym2610MixSource::Ssg(0), true))
        .unwrap();

    let (mut plain_pcm, mut muted_pcm, mut solo_pcm) =
        (Audio::default(), Audio::default(), Audio::default());
    for _ in 0..3 {
        assert_eq!(
            debug_field(&mut plain, &mut plain_pcm),
            RunOutcome::FrameDone
        );
        assert_eq!(
            debug_field(&mut muted, &mut muted_pcm),
            RunOutcome::FrameDone
        );
        assert_eq!(
            debug_field(&mut soloed, &mut solo_pcm),
            RunOutcome::FrameDone
        );
    }

    // Canonical digests and savestates are bit-identical across all three runs.
    assert_eq!(plain.digests(), muted.digests());
    assert_eq!(plain.digests(), soloed.digests());
    assert_eq!(
        save(&mut plain, StateContext::SameBinary),
        save(&mut muted, StateContext::SameBinary)
    );
    assert_eq!(
        save(&mut plain, StateContext::SameBinary),
        save(&mut soloed, StateContext::SameBinary)
    );

    // Host speakers hear audio in plain/soloed and silence when both active stems are muted.
    assert!(plain_pcm.frames().iter().any(|&f| f != [0; 2]));
    assert!(muted_pcm.frames().iter().all(|&f| f == [0; 2]));
    assert!(solo_pcm.frames().iter().any(|&f| f != [0; 2]));
    assert_ne!(solo_pcm.frames(), plain_pcm.frames());

    // YM2610 view projects live SSG and ADPCM-A state and omits ADPCM-B on NGCD.
    let view = plain.ym2610_view().unwrap();
    assert!(view.adpcm_b.is_none());
    assert_eq!(view.ssg.channels[0].period, 4);
    assert_eq!(view.ssg.channels[0].volume, 15);
    assert_eq!(view.adpcm_a.master_level, 0x3f);
    assert_eq!(view.adpcm_a.voices[0].start_addr, 0);
    assert_eq!(view.adpcm_a.voices[0].end_addr, 0xff);
}

#[test]
fn a_held_68000_arms_the_probe_until_it_is_released() {
    let mut session = session();
    let mut pcm = Audio::default();
    assert!(!session.probe().unwrap().armed());
    let probe = session.probe().unwrap();
    probe
        .ym2610_ext_mut()
        .unwrap()
        .ym2610_set_hold_68000(true)
        .unwrap();
    assert!(probe.armed());
    debug_field(&mut session, &mut pcm);
    let probe = session.probe().unwrap();
    assert!(probe.armed());
    probe
        .ym2610_ext_mut()
        .unwrap()
        .ym2610_set_hold_68000(false)
        .unwrap();
    assert!(!probe.armed());
}

#[test]
fn ym2610_sound_command_player_runs_z80_without_68000_and_respects_session_gate() {
    let mut s = session_with(firmware(), &ym2610_test_z80());
    let mut pcm = Audio::default();
    // Run 1 field so the 68000 leaves reset and enters its normal loop.
    assert_eq!(debug_field(&mut s, &mut pcm), RunOutcome::FrameDone);
    {
        let probe = s.probe().unwrap();
        let ym = probe.ym2610_ext_mut().unwrap();
        ym.ym2610_set_hold_68000(true).unwrap();
        ym.ym2610_reset_sound().unwrap();
    }
    // Run 1 field with 68000 parked: Z80 restarts and enables NMIs while 68000 parks.
    assert_eq!(debug_field(&mut s, &mut pcm), RunOutcome::FrameDone);
    let pc_parked = pc_of(&mut s, NEO_M68K);
    let d0_parked = register(&mut s, NEO_M68K, "D0");
    let view = s.ym2610_view().unwrap();
    assert!(view.player.hold_68000);
    assert!(view.player.z80_released);
    assert!(view.player.nmi_enabled);

    // Send a sound command directly through the session gate and run another field.
    s.ym2610_send_sound_command(0x2a).unwrap();
    assert_eq!(debug_field(&mut s, &mut pcm), RunOutcome::FrameDone);
    assert_eq!(pc_of(&mut s, NEO_M68K), pc_parked);
    assert_eq!(register(&mut s, NEO_M68K, "D0"), d0_parked);
    let view = s.ym2610_view().unwrap();
    assert_eq!(view.player.command, 0x2a);
    assert_eq!(view.player.reply, 0x2a ^ 0x55);
    assert_eq!(view.player.recent_commands.len(), 1);
    assert_eq!(view.player.recent_commands[0].command, 0x2a);
    assert!(pcm.frames().iter().any(|&f| f != [0; 2]));
    // Using the sound-command player taints cold boot against integrity claims.
    assert!(s.cold_boot_invalidated);

    // Resetting the sound side clears the command/reply latches and NMI gate while
    // leaving the Z80 released to restart cleanly from $0000.
    s.ym2610_reset_sound().unwrap();
    let reset_view = s.ym2610_view().unwrap();
    assert_eq!(reset_view.player.command, 0);
    assert_eq!(reset_view.player.reply, 0);
    assert!(!reset_view.player.nmi_enabled);
    assert!(reset_view.player.z80_released);

    // Under an active integrity claim the session gate refuses every sound-command control.
    let mut claimed = session();
    claimed.integrity_claim = Some(IntegrityClaim::Verify);
    assert!(claimed.probe().is_none());
    assert_eq!(
        claimed.ym2610_send_sound_command(0x02),
        Err(DebugError::Refused)
    );
    assert_eq!(
        claimed.ym2610_set_hold_68000(true),
        Err(DebugError::Refused)
    );
    assert_eq!(claimed.ym2610_reset_sound(), Err(DebugError::Refused));
    assert_eq!(claimed.ym2610_vgm_page(0, 1), Err(DebugError::Refused));
    assert_eq!(
        claimed.set_ym2610_vgm_capture(true),
        Err(DebugError::Refused)
    );
}

#[test]
fn ym2610_vgm_capture_records_writes_and_adpcm_a_block() {
    const PCM_RAM: AddressSpace = AddressSpace(6);
    let mut s = session_with(firmware(), &ym2610_test_z80());
    {
        let probe = s.probe().unwrap().ym2610_ext_mut().unwrap();
        probe.edit_memory(PCM_RAM, 0, &[0x42u8; 64]).unwrap();
        assert_eq!(
            probe.ym2610_vgm_capture_take(),
            Err(DebugError::Unavailable)
        );
        probe.set_ym2610_vgm_capture(true).unwrap();
        assert!(probe.armed());
    }
    let mut pcm = Audio::default();
    assert_eq!(debug_field(&mut s, &mut pcm), RunOutcome::FrameDone);

    let capture = {
        let probe = s.probe().unwrap().ym2610_ext_mut().unwrap();
        probe.set_ym2610_vgm_capture(false).unwrap();
        assert!(!probe.armed());
        probe.ym2610_vgm_capture_take().unwrap()
    };
    let page = s.ym2610_vgm_page(0, 128).unwrap();
    assert_eq!(page.status, s.ym2610_view().unwrap().vgm);
    assert_eq!(page.status.duration_ticks, capture.duration_ticks);
    assert_eq!(page.status.dropped, capture.dropped);
    assert_eq!(page.writes, capture.writes.as_slice());
    assert_eq!(capture.chip_hz, 8_056_000);
    assert!(capture.duration_ticks > 0);
    assert!(capture.adpcm_b.is_empty());
    // Trimmed to one 256-byte ADPCM block covering the 64 non-zero bytes.
    assert_eq!(capture.adpcm_a.len(), 256);
    assert_eq!(&capture.adpcm_a[..64], &[0x42u8; 64]);
    // Contains both Bank A SSG writes and Bank B ADPCM-A writes.
    assert!(
        capture
            .writes
            .iter()
            .any(|w| w.bank == 0 && w.reg == 0x08 && w.value == 0x0f)
    );
    assert!(
        capture
            .writes
            .iter()
            .any(|w| w.bank == 1 && w.reg == 0x00 && w.value == 0x01)
    );

    s.clear_ym2610_vgm_capture().unwrap();
    assert_eq!(s.ym2610_vgm_capture_take(), Err(DebugError::Unavailable));
}

#[path = "capture_tests.rs"]
mod capture_tests;

#[test]
fn cd_read_watch_uses_the_returned_byte_and_current_reply() {
    use crate::debug::neo::test_rules::{conditional_access, conditional_pc};
    let mut session = mailbox_session();
    let probe = session.probe().unwrap();
    let read = |text| conditional_access(NEO_M68K, 0x32_0000, AccessKind::Read, text);
    let id = probe.set_rule(read("sound_reply == 5 && value == sound_reply && width == 1 && lanes == 2 && !cd.dma_active")).unwrap();
    assert_eq!(
        probe.replace_rule(id, read("1 || p_bank")),
        Err(DebugError::InvalidCondition { offset: 5 })
    );
    assert_eq!(
        probe.set_rule(conditional_pc(NEO_Z80, 2, "value")),
        Err(DebugError::InvalidCondition { offset: 0 })
    );
    let mut pcm = Audio::default();
    let stop = stop_of(debug_field(&mut session, &mut pcm));
    assert_eq!(stop.rule_id, id);
    assert!(matches!(
        stop.detail,
        StopDetail::Access {
            address: 0x32_0000,
            kind: AccessKind::Read,
            value: Some(5),
            ..
        }
    ));
}

#[test]
fn cd_sound_rules_sample_both_cpus_and_the_shared_ym_latch() {
    use crate::debug::neo::test_rules::{conditional_access, conditional_pc};
    let code = [
        0x3e, 0x28, 0xd3, 0x06, // select B:$28
        0x32, 0x00, 0x80, // LD ($8000),A
        0x3a, 0x00, 0x80, // LD A,($8000)
        0x18, 0xfe, // JR *
    ];
    let mut session = session_with(firmware(), &code);
    let probe = session.probe().unwrap();
    let pc = probe
        .set_rule(conditional_pc(
            NEO_Z80,
            4,
            "z80.pc == 4 && ym.bank == 1 && ym.reg1 == $28 && !cd.upload_area && m68k.sr != 0",
        ))
        .unwrap();
    let write = probe
        .set_rule(conditional_access(
            NEO_Z80,
            0x8000,
            AccessKind::Write,
            "address == $8000 && value == ym.reg && width == 1 && lanes == 1 && z80.a == $28",
        ))
        .unwrap();
    let read = probe
        .set_rule(conditional_access(
            NEO_Z80,
            0x8000,
            AccessKind::Read,
            "value == $28 && cd.sprite_bank == 0 && !cd.pcm_bank && lspc.line == lspc.scanline",
        ))
        .unwrap();
    let mut pcm = Audio::default();
    for id in [pc, write, read] {
        let stop = stop_of(debug_field(&mut session, &mut pcm));
        assert_eq!(stop.rule_id, id);
        assert_eq!(stop.source, NEO_Z80);
    }
    clear_all(&mut session);
    assert!(!session.probe().unwrap().armed());
}

#[test]
fn false_cd_conditions_preserve_state_video_audio_and_pcm() {
    use crate::debug::neo::test_rules::{conditional_access, conditional_pc};
    let make = || session_with(firmware(), &ym2610_test_z80());
    let mut plain = make();
    let mut armed = make();
    let probe = armed.probe().unwrap();
    for rule in [
        conditional_pc(
            NEO_M68K,
            0xc0_010a,
            "cd.upload_area || lspc.line > 311 || pal_bank > 1",
        ),
        conditional_pc(NEO_Z80, 85, "ym.reg > 255 || cd.dma_active"),
        conditional_access(
            NEO_M68K,
            0x10_0000,
            AccessKind::Write,
            "value == m68k.d0 && width == 2 && cd.pcm_bank != 0",
        ),
    ] {
        probe.set_rule(rule).unwrap();
    }
    let mut expected = Audio::default();
    let mut actual = Audio::default();
    assert_eq!(
        debug_field(&mut plain, &mut expected),
        RunOutcome::FrameDone
    );
    assert_eq!(debug_field(&mut armed, &mut actual), RunOutcome::FrameDone);
    assert!(expected.frames().iter().any(|&frame| frame != [0; 2]));
    assert_eq!(actual.frames(), expected.frames());
    assert_eq!(armed.cut(), plain.cut());
    assert_eq!(armed.state_hash().unwrap(), plain.state_hash().unwrap());
    assert!(plain.digests().is_some());
    assert_eq!(armed.digests(), plain.digests());
}

#[test]
fn cd_watches_see_vram_increment_and_dma_hold_on_the_triggering_write() {
    use crate::debug::neo::test_rules::conditional_access;
    let mut system = vec![0; SYSTEM_ROM_LEN];
    system[..8].copy_from_slice(&[0x00, 0x10, 0xd0, 0x00, 0x00, 0xc0, 0x01, 0x00]);
    let code = [
        0x33fc_u16, 0x0378, 0x003c, 0x0006, // mode: speed 3, timer bits $70
        0x33fc, 2, 0x003c, 0x0004, // modulo
        0x33fc, 0x8001, 0x003c, 0x0000, // VRAM address
        0x33fc, 0x1234, 0x003c, 0x0002, // data, advance to $8003
        0x33fc, 0x0550, 0x00ff, 0x0002, // CD mask
        0x33fc, 0x0800, 0x00ff, 0x0066, // destination in program RAM
        0x33fc, 8, 0x00ff, 0x0072, // count
        0x33fc, 0xffcd, 0x00ff, 0x007e, // fill
        0x13fc, 0x40, 0x00ff, 0x0061, // start
        0x60fe,
    ];
    for (bytes, word) in system[0x100..].chunks_exact_mut(2).zip(code) {
        bytes.copy_from_slice(&word.to_be_bytes());
    }
    let firmware = Firmware::from_normalized(system.into(), vec![0; ZOOM_ROM_LEN].into()).unwrap();
    let mut session = session_with(firmware, &[]);
    let mut pcm = Audio::default();
    for (address, condition) in [
        (
            0x3c_0002,
            "value == $1234 && lspc.vram_addr == $8003 && lspc.vram_mod == 2 && lspc.irq_control == $70 && lspc.auto_anim_speed == 3",
        ),
        (
            0xff_0061,
            "value == $40 && cd.irq_mask == $550 && cd.dma_mode == $ffcd && cd.dma_active && !cd.dma_status",
        ),
    ] {
        let rule = conditional_access(NEO_M68K, address, AccessKind::Write, condition);
        let id = session.probe().unwrap().set_rule(rule).unwrap();
        assert_eq!(stop_of(debug_field(&mut session, &mut pcm)).rule_id, id);
        session.probe().unwrap().clear_rule(id).unwrap();
    }
}
