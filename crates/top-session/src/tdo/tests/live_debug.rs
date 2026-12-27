// SPDX-License-Identifier: MPL-2.0
//! The debugger probe of the playing session.

use top_host_api::{
    AccessKind, AccessPhase, AccessSpace, CdlConfig, CdlFlags, CdlSummary, LastWriter,
    MemorySearchEndian, MemorySearchFormat, MemorySearchInitial, MemorySearchRefinement,
    MemorySearchRequest, MemorySearchSignedness, MemorySearchWidth, RegisterPoke, Rule, RuleAction,
    RuleId, RuleSelector, SourceId, StepUnit, StopDetail, TraceConfig, TraceCpuMask,
    TraceRegisters, WriterOrigin,
};

use super::*;

const ROM: u32 = 0x0300_0000;
const SRAM: u32 = 0x0314_0400;
/// The endless branch that ends the program of [`boot_program`].
const IDLE: u32 = ROM + 0x68;

/// Boot code that sizes the RAM, drops the reset overlay with a store to 0x100
/// and writes 0x5a and then 0x5b to SRAM. All of it runs in the first field.
fn boot_program() -> TdoSession {
    boot(&[
        (0, 0xe59f_f010), // ldr pc, =ROM + 0x40
        (0x18, ROM + 0x40),
        (0x40, 0xe59f_3024), // ldr r3, =MSYSBits
        (0x44, 0xe3a0_4029), // mov r4, #0x29
        (0x48, 0xe583_4000), // str r4, [r3]
        (0x4c, 0xe3a0_0c01), // mov r0, #0x100
        (0x50, 0xe580_4000), // str r4, [r0]
        (0x54, 0xe59f_1014), // ldr r1, =SRAM
        (0x58, 0xe3a0_205a), // mov r2, #0x5a
        (0x5c, 0xe581_2000), // str r2, [r1]
        (0x60, 0xe282_2001), // add r2, r2, #1
        (0x64, 0xe581_2000), // str r2, [r1]
        (0x68, 0xeaff_fffe), // b .
        (0x6c, 0x0330_0004),
        (0x70, SRAM),
    ])
}

/// Boot code that calls the subroutine at `CALLED` and then starts the DSPP.
fn call_program() -> TdoSession {
    boot(&[
        (0, 0xe59f_f010), // ldr pc, =ROM + 0x40
        (0x18, ROM + 0x40),
        (0x40, 0xe59f_1018), // ldr r1, =DSPPGW
        (0x44, 0xeb00_0001), // bl CALLED
        (0x48, 0xe581_0000), // str r0, [r1]
        (0x4c, 0xeaff_fffe), // b .
        (0x50, 0xe3a0_0001), // mov r0, #1
        (0x54, 0xe1a0_f00e), // mov pc, lr
        (0x60, 0x0340_17fc),
    ])
}

const CALLED: u32 = ROM + 0x50;

fn boot(program: &[(usize, u32)]) -> TdoSession {
    let mut words = [0; 0x1d];
    for &(offset, word) in program {
        words[offset / 4] = word;
    }
    TdoSession::boot(
        TdoConfig::default(),
        firmware(&words),
        None,
        NonZeroU64::MIN,
        None,
    )
    .unwrap()
}

fn field(session: &mut TdoSession, audio: &mut Output) -> RunOutcome {
    let mut out = FrameOutputs {
        video: VideoOut::None,
        audio,
        effects: &mut IgnoreEffects,
    };
    session.run_frame(
        RunControl {
            video: true,
            audio: true,
            audio_never_needed: false,
            phase: ExecutionPhase::Retained,
        },
        &mut out,
    )
}

fn stop(session: &mut TdoSession) -> StopReason {
    let mut audio = Output::default();
    match field(session, &mut audio) {
        RunOutcome::Stopped(reason) => {
            assert!(!reason.field_finalized && audio.pcm.is_empty());
            assert!(reason.cut == session.cut() && reason.cut.edge < reason.field_target.edge);
            reason
        }
        RunOutcome::FrameDone => panic!("the debugger did not stop"),
    }
}

fn break_at(session: &mut TdoSession, pc: u32) -> RuleId {
    session
        .set_rule(Rule {
            source: ARM60,
            selector: RuleSelector::Instruction { pc },
        })
        .unwrap()
}

fn register(session: &TdoSession, name: &str) -> u64 {
    let registers = session.registers(ARM60).unwrap();
    registers
        .iter()
        .find(|register| register.name == name)
        .unwrap()
        .value
}

#[test]
fn a_breakpoint_stops_inside_the_field_and_changes_nothing_it_shows() {
    let mut plain = boot_program();
    let mut debugged = boot_program();
    assert!(debugged.caps().probe && !debugged.armed());
    let id = break_at(&mut debugged, ROM + 0x64);
    assert!(debugged.armed());

    let reason = stop(&mut debugged);
    let [hit] = reason.stops.as_slice() else {
        panic!("expected one stop")
    };
    assert_eq!((hit.rule_id, hit.source, hit.pending), (id, ARM60, true));
    assert_eq!(hit.detail, StopDetail::Instruction { pc: ROM + 0x64 });
    let location = hit.location.as_ref().unwrap();
    assert_eq!(location.pc, ROM + 0x64);
    assert_eq!(location.bytes, [0xe5, 0x81, 0x20, 0]);
    assert_eq!(register(&debugged, "r1"), u64::from(SRAM));
    assert_eq!(register(&debugged, "r2"), 0x5b);
    assert_eq!(register(&debugged, "r15"), u64::from(ROM + 0x64));
    let rows = debugged.listing(ARM60, ROM + 0x64, 2).unwrap();
    assert_eq!(rows[1].pc, IDLE);
    assert!(rows[0].text.starts_with("str"), "{}", rows[0].text);

    // The rest of the field, and the next one.
    for _ in 0..2 {
        let (picture, sound) = run(&mut plain, ExecutionPhase::Retained);
        let (debug_picture, debug_sound) = run(&mut debugged, ExecutionPhase::Retained);
        assert!(picture.is_some());
        assert_eq!(debug_picture, picture);
        assert_eq!(debug_sound.first, sound.first);
        assert_eq!(debug_sound.pcm, sound.pcm);
        assert_eq!(debugged.cut(), plain.cut());
    }
    assert_eq!(debugged.export_nvram(), plain.export_nvram());
    assert_eq!(debugged.outside_writes(), 0);
}

#[test]
fn a_write_watch_reports_each_store_after_it() {
    let mut session = boot_program();
    let rule = Rule {
        source: ARM60,
        selector: RuleSelector::Access {
            space: AccessSpace::Architectural(ARM60_BUS),
            addresses: u64::from(SRAM)..=u64::from(SRAM) + 3,
            kind: AccessKind::Write,
            lanes: 0,
            phase: AccessPhase::Post,
            value: None,
            status: None,
            action: RuleAction::Stop,
        },
    };
    let id = session.set_rule(rule.clone()).unwrap();
    assert_eq!(session.rules(), [(id, rule)]);
    for expected in [0x5a, 0x5b] {
        let reason = stop(&mut session);
        let hit = &reason.stops[0];
        assert_eq!((hit.rule_id, hit.pending), (id, false));
        let StopDetail::Access {
            address,
            kind,
            phase,
            value,
            ..
        } = hit.detail
        else {
            panic!("expected an access")
        };
        assert_eq!(address, u64::from(SRAM));
        assert_eq!((kind, phase), (AccessKind::Write, AccessPhase::Post));
        assert_eq!(value, Some(expected));
        assert_eq!(u64::from(session.export_nvram()[SRAM_BYTE]), expected);
    }
    session.clear_rule(id).unwrap();
    assert!(session.rules().is_empty() && !session.armed());
    assert_eq!(session.clear_rule(id), Err(DebugError::UnknownRule));
    run(&mut session, ExecutionPhase::Retained);
}

#[test]
fn steps_go_one_instruction_or_to_an_address() {
    let mut session = boot_program();
    break_at(&mut session, ROM + 0x5c);
    stop(&mut session);
    for (unit, pc) in [
        (StepUnit::Instruction { master: ARM60 }, ROM + 0x60),
        (StepUnit::Over { master: ARM60 }, ROM + 0x64),
        (
            StepUnit::RunTo {
                master: ARM60,
                pc: IDLE,
            },
            IDLE,
        ),
    ] {
        let id = session.step(unit).unwrap();
        let reason = stop(&mut session);
        assert!(!reason.step_pending);
        assert_eq!(reason.stops[0].rule_id, id);
        assert_eq!(reason.stops[0].detail, StopDetail::Step(unit));
        assert_eq!(session.location(ARM60).unwrap().pc, pc);
    }

    // A pause drops a step that did not finish.
    session
        .step(StepUnit::RunTo {
            master: ARM60,
            pc: ROM + 0x5c,
        })
        .unwrap();
    run(&mut session, ExecutionPhase::Retained);
    assert_eq!(session.pause(), Ok(session.cut()));
    let RunOutcome::FrameDone = field(&mut session, &mut Output::default()) else {
        panic!("no step was left")
    };
    assert_eq!(
        session.step(StepUnit::Instruction {
            master: SourceId::MEDIA
        }),
        Err(DebugError::InvalidTarget)
    );
}

#[test]
fn a_step_that_does_not_arrive_ends_at_the_field_limit() {
    let mut session = boot_program();
    // The program never goes back to its start, and never starts the DSPP.
    for unit in [
        StepUnit::RunTo {
            master: ARM60,
            pc: ROM + 0x40,
        },
        StepUnit::Instruction { master: DSPP },
    ] {
        run(&mut session, ExecutionPhase::Retained);
        let id = session.step(unit).unwrap();
        session.debug.step.as_mut().unwrap().remaining = 2;
        run(&mut session, ExecutionPhase::Retained);
        let mut audio = Output::default();
        let RunOutcome::Stopped(reason) = field(&mut session, &mut audio) else {
            panic!("the step did not end")
        };
        assert!(reason.field_finalized && !reason.step_pending);
        assert_eq!(reason.stops.len(), 1);
        assert_eq!(reason.stops[0].rule_id, id);
        assert_eq!(
            reason.stops[0].detail,
            StopDetail::StepLimit { unit, fields: 60 }
        );
        assert!(!session.armed() && !audio.pcm.is_empty());
    }
}

#[test]
fn the_trace_has_each_retained_instruction_once() {
    let config = TraceConfig {
        capture_registers: true,
        ..TraceConfig::for_cpus(TraceCpuMask::from_bits(0x30))
    };
    let mut free = boot_program();
    let mut stopped = boot_program();
    free.set_trace_logging(Some(config)).unwrap();
    stopped.set_trace_logging(Some(config)).unwrap();
    // Prediction runs the same code again and must not be recorded.
    stopped.set_run_ahead(NonZeroU8::new(1)).unwrap();
    let id = break_at(&mut stopped, IDLE);
    stop(&mut stopped);

    let log = stopped.trace_log().unwrap();
    let pcs: Vec<_> = log.entries.iter().map(|entry| entry.pc).collect();
    let mut expected = vec![0];
    expected.extend((0x40..0x68).step_by(4).map(|offset| ROM + offset));
    assert_eq!(pcs, expected);
    let last = log.entries.last().unwrap();
    assert!(matches!(
        last.registers,
        Some(TraceRegisters::GbaArm {
            args: [0x100, SRAM, 0x5b, _],
            ..
        })
    ));
    assert_eq!(
        stopped.disassemble_trace(last),
        stopped.disassemble(ARM60, ROM + 0x64, &[0xe5, 0x81, 0x20, 0])
    );

    stopped.clear_rule(id).unwrap();
    run(&mut stopped, ExecutionPhase::Retained);
    run(&mut free, ExecutionPhase::Retained);
    let total = free.trace_log().unwrap().total_recorded;
    assert_eq!(stopped.trace_log().unwrap().total_recorded, total);

    // A load is another timeline: the entries go, the configuration stays.
    let state = stopped.save_bytes(StateContext::SameBinary).unwrap();
    stopped
        .load_bytes(StateContext::SameBinary, &state)
        .unwrap();
    let after = stopped.trace_log().unwrap();
    assert!(after.entries.is_empty() && after.epoch > log.epoch);
    assert_eq!(stopped.trace_config(), Some(config));
    stopped.set_trace_logging(None).unwrap();
    assert_eq!(stopped.clear_trace_log(), Err(DebugError::Unavailable));
}

#[test]
fn edits_reach_the_machine_and_are_counted() {
    let mut session = boot_program();
    break_at(&mut session, IDLE);
    stop(&mut session);
    let mut word = [0; 4];
    session.peek(ARM60_BUS, 0x100, &mut word).unwrap();
    assert_eq!(word, [0, 0, 0, 0x29]);

    session
        .edit_memory(ARM60_BUS, 0x100, &[1, 2, 3, 4])
        .unwrap();
    session.peek(ARM60_BUS, 0x100, &mut word).unwrap();
    assert_eq!(word, [1, 2, 3, 4]);
    assert_eq!(session.outside_writes(), 1);
    // The same bytes again change nothing.
    let cut = session.cut();
    session
        .write_bytes(ARM60_BUS, 0x100, &[1, 2, 3, 4], cut)
        .unwrap();
    assert_eq!(session.outside_writes(), 1);
    assert_eq!(
        session.write_bytes(ARM60_BUS, 0x100, &[0], Time::tdo(cut.edge + 1)),
        Err(DebugError::InvalidTarget)
    );
    assert!(
        session
            .edit_memory(ARM60_BUS, u64::from(ROM), &[0])
            .is_err()
    );

    // Byte offset 4 is program word 2.
    session
        .edit_memory(DSPP_PROGRAM, 4, &[0x82, 0, 0x12, 0x34])
        .unwrap();
    let row = session.listing(DSPP, 2, 1).unwrap().remove(0);
    assert_eq!((row.pc, row.bytes.as_slice()), (2, [0x82, 0].as_slice()));
    assert_eq!(row.text, "rts");
    assert_eq!(session.outside_writes(), 2);
    assert_eq!(
        session.edit_memory(DSPP_PROGRAM, 5, &[0, 0]),
        Err(DebugError::InvalidTarget)
    );
    assert!(session.edit_memory(DSPP_DATA, 0, &[0, 0]).is_err());

    session
        .poke_registers(&[RegisterPoke {
            master: ARM60,
            name: "r2",
            value: 0x1234,
        }])
        .unwrap();
    assert_eq!(register(&session, "r2"), 0x1234);
    assert_eq!(session.outside_writes(), 3);
}

#[test]
fn a_movie_refuses_edits_but_not_the_debugger() {
    let mut session = boot_program();
    session.begin_movie().unwrap();
    assert!(matches!(
        session.edit_memory(DSPP_PROGRAM, 0, &[0x82, 0]),
        Err(DebugError::RefusedBecause(_))
    ));
    let id = break_at(&mut session, IDLE);
    stop(&mut session);
    session.clear_rule(id).unwrap();
    run(&mut session, ExecutionPhase::Retained);
    let movie = Arc::new(session.finish_movie().unwrap());

    session.play_movie(movie).unwrap();
    let id = break_at(&mut session, IDLE);
    stop(&mut session);
    assert!(!session.movie_finished());
    assert!(matches!(
        session.edit_memory(DSPP_PROGRAM, 0, &[0x82, 0]),
        Err(DebugError::RefusedBecause(_))
    ));
    session.clear_rule(id).unwrap();
    run(&mut session, ExecutionPhase::Retained);
    assert!(session.movie_finished());
}

#[test]
fn a_claim_refuses_the_debugger_and_still_pauses() {
    let mut session = boot_program();
    session.gate.enter(IntegrityClaim::Hardcore);
    let rule = Rule {
        source: ARM60,
        selector: RuleSelector::Instruction { pc: IDLE },
    };
    assert_eq!(session.set_rule(rule), Err(DebugError::Refused));
    assert_eq!(
        session.step(StepUnit::Instruction { master: ARM60 }),
        Err(DebugError::Refused)
    );
    assert_eq!(
        session.peek(ARM60_BUS, 0, &mut [0]),
        Err(DebugError::Refused)
    );
    assert_eq!(session.registers(ARM60), Err(DebugError::Refused));
    assert_eq!(session.set_trace_logging(None), Err(DebugError::Refused));
    assert_eq!(
        session.edit_memory(DSPP_PROGRAM, 0, &[0, 0]),
        Err(DebugError::Refused)
    );
    assert_eq!(session.pause(), Ok(session.cut()));
}

#[test]
fn the_play_profile_refuses_the_debugger_and_runs_on() {
    let mut session = TdoSession::boot(
        TdoConfig::default().with_execution(TdoExecutionProfile::Play),
        fixture_firmware(0),
        None,
        NonZeroU64::MIN,
        None,
    )
    .unwrap();
    let refused = Some(DebugError::RefusedBecause(TDO_PLAY_PROFILE_DEBUG_REFUSAL));
    let rule = Rule {
        source: ARM60,
        selector: RuleSelector::Instruction { pc: ROM },
    };
    let into = StepUnit::Instruction { master: ARM60 };
    assert_eq!(session.set_rule(rule).err(), refused);
    assert_eq!(session.step(into).err(), refused);
    assert_eq!(session.registers(ARM60).err(), refused);
    assert!(session.tdo_ext().is_none());
    assert!(session.tdo_ext_mut().is_none());
    assert!(session.cpus().is_empty());
    assert!(session.sources().is_empty());
    assert!(session.address_spaces().is_empty());
    assert!(session.editable_spaces().is_empty());
    assert!(session.memory_len(ARM60_BUS).is_none());
    assert!(session.last_writer_tracking().is_none());
    assert_eq!(session.trace_cpus(), TraceCpuMask::NONE);
    assert_eq!(session.set_tdo_faults(true).err(), refused);
    assert_eq!(
        top_host_api::TdoProbeExt::set_tdo_faults(&mut session, true).err(),
        refused
    );
    assert_eq!(session.tdo_faults_view().err(), refused);
    assert_eq!(session.clear_tdo_faults().err(), refused);
    assert!(!session.tdo_faults_enabled());
    assert_eq!(session.record_portfolio_swi(true).err(), refused);
    assert_eq!(session.portfolio_view().err(), refused);
    assert_eq!(session.portfolio_trace().err(), refused);
    assert!(!session.armed());
    assert_eq!(session.pause().unwrap(), session.cut());
    assert_eq!(
        field(&mut session, &mut Output::default()),
        RunOutcome::FrameDone
    );
}

#[test]
fn prediction_does_not_stop_and_rules_outlive_a_reset() {
    // This program stores to SRAM in the odd field, so the field predicted
    // after the first one reaches the store before the retained timeline does.
    let mut session = super::boot(0, None, None, 1);
    session.set_run_ahead(NonZeroU8::new(1)).unwrap();
    let id = break_at(&mut session, 0x18);
    run(&mut session, ExecutionPhase::Retained);
    assert_eq!(stop(&mut session).stops[0].rule_id, id);

    session.reset(ResetKind::PowerOn).unwrap();
    assert_eq!(session.rules().len(), 1);
    run(&mut session, ExecutionPhase::Retained);
    assert_eq!(stop(&mut session).stops[0].rule_id, id);
}

#[test]
fn a_stop_does_not_repeat_guest_faults_or_system_calls() {
    let mut session = boot_swi_and_fault_session();
    session.set_tdo_faults(true).unwrap();
    session.record_portfolio_swi(true).unwrap();
    break_at(&mut session, ROM + 0x44);
    stop(&mut session);
    assert_eq!(session.portfolio_trace().unwrap().entries.len(), 1);
    assert!(session.take_guest_diagnostics().is_empty());
    run(&mut session, ExecutionPhase::Retained);
    assert_eq!(session.portfolio_trace().unwrap().entries.len(), 1);
    assert_eq!(session.take_guest_diagnostics().len(), 1);
}

#[test]
fn a_plain_pause_has_a_location() {
    let mut session = boot_program();
    // The program idles on one instruction, so any cut stands on it.
    run(&mut session, ExecutionPhase::Retained);
    assert_eq!(session.location(ARM60).unwrap().pc, IDLE);
    assert_eq!(register(&session, "r15"), u64::from(IDLE));
}

#[test]
fn a_freeze_arms_the_probe_and_a_search_does_not() {
    use top_host_api::{
        MemorySearchEndian, MemorySearchFormat, MemorySearchInitial, MemorySearchRequest,
        MemorySearchSignedness, MemorySearchWidth, Probe as _,
    };

    let mut session = boot_program();
    run(&mut session, ExecutionPhase::Retained);
    assert!(!session.armed());
    let request = MemorySearchRequest {
        space: DRAM,
        address: 0x100,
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

    let id = session.add_freeze(DRAM, 0x100, 1).unwrap();
    assert!(session.armed());
    run(&mut session, ExecutionPhase::Retained);
    assert!(session.armed());
    session.remove_freeze(id).unwrap();
    assert!(!session.armed());
}

#[test]
fn a_search_result_can_be_frozen() {
    let mut session = boot_program();
    run(&mut session, ExecutionPhase::Retained);
    let found = session
        .memory_search_start(MemorySearchRequest {
            space: DRAM,
            address: 0x100,
            len: 0x40,
            format: MemorySearchFormat {
                width: MemorySearchWidth::Long,
                endian: MemorySearchEndian::Big,
                signedness: MemorySearchSignedness::Unsigned,
            },
            initial: MemorySearchInitial::Exact(0x29),
        })
        .unwrap();
    assert_eq!(found.total, 1);
    let found = session
        .memory_search_refine(MemorySearchRefinement::Unchanged)
        .unwrap();
    let page = session.memory_search_page(0, 8).unwrap();
    assert_eq!((page.rows[0].address, page.rows[0].value), (0x100, 0x29));

    let id = session
        .freeze_memory_search_result(&found.revision, 0x100)
        .unwrap();
    assert_eq!(session.freezes()[0].bytes, [0, 0, 0, 0x29]);
    assert_eq!(session.outside_writes(), 0);
    let mut word = [0; 4];
    for (frozen, expected) in [(true, 0x29), (false, 7)] {
        if !frozen {
            session.remove_freeze(id).unwrap();
        }
        session.edit_memory(DRAM, 0x100, &[0, 0, 0, 7]).unwrap();
        run(&mut session, ExecutionPhase::Retained);
        session.peek(DRAM, 0x100, &mut word).unwrap();
        assert_eq!(word, [0, 0, 0, expected]);
    }
    // Two edits, and one field that put the frozen value back.
    assert_eq!(session.outside_writes(), 3);

    assert!(matches!(
        session.add_freeze(ARM60_BUS, 0x100, 4),
        Err(DebugError::RefusedBecause(_))
    ));
    assert_eq!(
        session.add_freeze(VRAM, VRAM_LEN as u64, 1),
        Err(DebugError::InvalidTarget)
    );
    session.reset(ResetKind::PowerOn).unwrap();
    assert_eq!(
        session.memory_search_page(0, 8),
        Err(DebugError::Unavailable)
    );
}

#[test]
fn the_code_and_data_log_is_by_storage_and_outlives_a_load() {
    let mut session = boot_program();
    assert_eq!(session.cdl_summary(), Ok(CdlSummary::default()));
    session.set_cdl_logging(Some(CdlConfig::default())).unwrap();
    run(&mut session, ExecutionPhase::Retained);
    let code = CdlFlags::CODE;
    let operand = CdlFlags::OPERAND;
    assert_eq!(
        session.cdl_read(ROM_WINDOW, 0x68, 4).unwrap(),
        [code, operand, operand, operand]
    );
    // The literal pool is data, and nothing reads the word after it.
    assert_eq!(
        session.cdl_read(ROM_WINDOW, 0x70, 1).unwrap(),
        [CdlFlags::DATA_READ]
    );
    assert_eq!(
        session.cdl_read(ROM_WINDOW, 0x74, 1).unwrap(),
        [CdlFlags::NONE]
    );
    let epoch = session.cdl_summary().unwrap().epoch;

    let state = session.save_bytes(StateContext::SameBinary).unwrap();
    session
        .load_bytes(StateContext::SameBinary, &state)
        .unwrap();
    assert!(session.cdl_summary().unwrap().epoch > epoch);
    assert_eq!(session.cdl_read(ROM_WINDOW, 0x68, 1).unwrap(), [code]);

    session.clear_cdl().unwrap();
    assert_eq!(
        session.cdl_read(ROM_WINDOW, 0x68, 1).unwrap(),
        [CdlFlags::NONE]
    );
    session.set_cdl_logging(None).unwrap();
    assert_eq!(session.clear_cdl(), Err(DebugError::Unavailable));
    assert_eq!(
        session.cdl_read(ROM_WINDOW, 0, 1),
        Err(DebugError::Unavailable)
    );
}

#[test]
fn the_last_writer_is_kept_until_the_timeline_breaks() {
    let mut session = boot_program();
    assert_eq!(session.last_writer_tracking(), Some(false));
    assert_eq!(
        session.last_writer(DRAM, 0x103),
        Err(DebugError::Unavailable)
    );
    session.set_last_writer_tracking(true).unwrap();
    let start = session.cut();
    run(&mut session, ExecutionPhase::Retained);

    let LastWriter::Covered {
        from,
        through,
        write,
    } = session.last_writer(DRAM, 0x103).unwrap()
    else {
        panic!("the store to 0x100 was not seen")
    };
    assert_eq!((from, through), (start, session.cut()));
    assert_eq!(write.origin, WriterOrigin::Instruction { pc: ROM + 0x50 });
    assert_eq!((write.source, write.value), (ARM60, 0x29));
    // The ARM60 bus names the same byte.
    assert_eq!(
        session.last_writer_storage(ARM60_BUS, 0x103),
        Some((DRAM, 0x103))
    );
    assert_eq!(
        session.last_writer(ARM60_BUS, 0x103),
        session.last_writer(DRAM, 0x103)
    );
    assert_eq!(session.last_writer_storage(ROM_WINDOW, 0), None);
    assert_eq!(
        session.last_writer(DRAM, DRAM_LEN as u64),
        Err(DebugError::InvalidTarget)
    );
    assert!(matches!(
        session.last_writer(DRAM, 0x200),
        Ok(LastWriter::UnknownBeforeCoverage { .. })
    ));

    session.edit_memory(VRAM, 0x40, &[9]).unwrap();
    assert!(matches!(
        session.last_writer(VRAM, 0x40),
        Ok(LastWriter::Covered { write, .. })
            if write.origin == WriterOrigin::DebugMutation && write.value == 9
    ));

    let state = session.save_bytes(StateContext::SameBinary).unwrap();
    session
        .load_bytes(StateContext::SameBinary, &state)
        .unwrap();
    let cut = session.cut();
    assert_eq!(
        session.last_writer(DRAM, 0x103),
        Ok(LastWriter::UnknownBeforeCoverage {
            from: cut,
            through: cut
        })
    );
    session.set_last_writer_tracking(false).unwrap();
    assert_eq!(session.last_writer_tracking(), Some(false));
}

/// Step from the current stop and return where the step ends.
fn step_to(session: &mut TdoSession, unit: StepUnit, master: SourceId) -> u32 {
    let id = session.step(unit).unwrap();
    let reason = stop(session);
    assert!(reason.stops.iter().any(|stop| stop.rule_id == id));
    session.location(master).unwrap().pc
}

#[test]
fn arm_steps_go_over_a_call_and_out_of_it() {
    let mut session = call_program();
    let id = break_at(&mut session, ROM + 0x44);
    stop(&mut session);
    let over = StepUnit::Over { master: ARM60 };
    assert_eq!(step_to(&mut session, over, ARM60), ROM + 0x48);
    session.clear_rule(id).unwrap();

    let mut session = call_program();
    break_at(&mut session, CALLED);
    stop(&mut session);
    let out = StepUnit::Out { master: ARM60 };
    assert_eq!(step_to(&mut session, out, ARM60), ROM + 0x48);
    assert_eq!(register(&session, "r0"), 1);
}

/// The DSPP program: jsr 4; nop; sleep; (3 is not used); rts; nop. The JSR
/// returns to the word after it, which is also its delay slot.
fn load_dspp(session: &mut TdoSession) {
    let program = [0x88, 0x04, 0x80, 0, 0x83, 0x80, 0x80, 0, 0x82, 0, 0x80, 0];
    session.edit_memory(DSPP_PROGRAM, 0, &program).unwrap();
}

fn break_dspp(session: &mut TdoSession, pc: u32) {
    let rule = Rule {
        source: DSPP,
        selector: RuleSelector::Instruction { pc },
    };
    session.set_rule(rule).unwrap();
}

#[test]
fn dspp_stops_and_steps_use_word_addresses() {
    let mut session = call_program();
    load_dspp(&mut session);
    break_dspp(&mut session, 0);
    let reason = stop(&mut session);
    assert_eq!(reason.stops[0].source, DSPP);
    let location = session.location(DSPP).unwrap();
    assert_eq!(
        (location.pc, location.bytes.as_slice()),
        (0, &[0x88, 4][..])
    );
    let over = StepUnit::Over { master: DSPP };
    assert_eq!(step_to(&mut session, over, DSPP), 1);

    let mut session = call_program();
    load_dspp(&mut session);
    break_dspp(&mut session, 4);
    stop(&mut session);
    assert_eq!(session.location(DSPP).unwrap().pc, 4);
    let out = StepUnit::Out { master: DSPP };
    assert_eq!(step_to(&mut session, out, DSPP), 1);
}

#[test]
fn the_trace_can_have_the_dspp_only() {
    let mut session = call_program();
    load_dspp(&mut session);
    let dspp = TraceCpuMask::from_bits(0x20);
    session
        .set_trace_logging(Some(TraceConfig::for_cpus(dspp)))
        .unwrap();
    run(&mut session, ExecutionPhase::Retained);
    let log = session.trace_log().unwrap();
    assert!(log.entries.iter().all(|entry| entry.source == DSPP));
    let call = log.entries.iter().find(|entry| entry.pc == 0).unwrap();
    assert_eq!(call.bytes[..usize::from(call.len)], [0x88, 4]);
    assert_eq!(
        session.disassemble_trace(call),
        session.disassemble(DSPP, 0, &[0x88, 4])
    );
    assert!(log.entries.iter().any(|entry| entry.pc == 4));
}
