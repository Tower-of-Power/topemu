// SPDX-License-Identifier: MPL-2.0
//! Conditional rules, the Code/Data Logger and the profiler on the TLCS-900/H, over a
//! project-authored program.
use core::num::NonZeroU32;
use core::num::NonZeroU64;
use top_core::{
    System, Time,
    ngp::{BIOS_LEN, Model, NgpExt},
};
use top_host_api::{
    AddressSpace, CdlConfig, CdlFlags, DebugError, NgpProbeExt, Probe, Rule, RuleAction,
    RuleHitCategory, RuleOptions, RuleSelector, RuleTrigger, SourceId, StepUnit, StopDetail,
    StopReason, TraceConfig, TraceCpuMask,
};
use top_session::{NgpDebugSession, NgpRun, TLCS900H, TLCS900H_SPACE};

const START: u32 = 0xff_0000;
const CALL: u32 = 0xff_0005;
const AFTER_CALL: u32 = 0xff_0009;
const LOOP: u32 = 0xff_000e;
const SUBROUTINE: u32 = 0xff_0020;
const MAIN: &[u8] = &[
    0x47, 0x00, 0x60, 0x00, 0x00, // LD XSP,6000h
    0x1d, 0x20, 0x00, 0xff, // CALL ff0020h
    0xf1, 0x10, 0x40, 0x00, 0xaa, // LD (4010h),#AAh
    0x68, 0xfe, // JR T,$
];
const SUB: &[u8] = &[
    0xf1, 0x00, 0x40, 0x00, 0x55, // LD (4000h),#55h
    0x0e, // RET
];
const FAR: Time = Time::ngp(1 << 20);
const END: Time = Time::ngp(4096);

fn fixture() -> NgpDebugSession {
    let mut bios = vec![0; BIOS_LEN];
    bios[..MAIN.len()].copy_from_slice(MAIN);
    bios[0x20..0x20 + SUB.len()].copy_from_slice(SUB);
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

fn conditional(
    pc: u32,
    condition: Option<&str>,
    action: RuleAction,
    every: Option<u32>,
    once: bool,
) -> Rule {
    Rule {
        source: TLCS900H,
        selector: RuleSelector::Conditional {
            trigger: RuleTrigger::Pc(pc),
            options: RuleOptions {
                condition: condition.map(String::from),
                action,
                every: every.and_then(NonZeroU32::new),
                once,
            },
        },
    }
}

fn stop_on(pc: u32, condition: &str) -> Rule {
    conditional(pc, Some(condition), RuleAction::Stop, None, false)
}

#[track_caller]
fn stopped(run: NgpRun) -> StopReason {
    match run {
        NgpRun::Stopped(reason) => reason,
        other => panic!("expected a stop, got {other:?}"),
    }
}

#[track_caller]
fn reached(run: &NgpRun, target: Time) {
    assert!(
        matches!(run, NgpRun::Reached(cut) if *cut == target),
        "expected to reach {target:?}, got {run:?}"
    );
}

fn byte(session: &NgpDebugSession, address: u64) -> u8 {
    let mut out = [0];
    session.peek(TLCS900H_SPACE, address, &mut out).unwrap();
    out[0]
}

#[test]
fn a_true_register_condition_stops_and_counts() {
    let mut session = fixture();
    let id = session
        .set_rule(stop_on(CALL, "tlcs.XSP == $6000 && pc == $ff0005"))
        .unwrap();
    assert!(session.armed());
    assert_eq!(session.rules().len(), 1);
    let reason = stopped(session.run_until(FAR));
    assert_eq!(reason.stops.len(), 1);
    let stop = &reason.stops[0];
    assert_eq!(stop.rule_id, id);
    assert_eq!(stop.detail, StopDetail::Instruction { pc: CALL });
    assert_eq!(stop.location.as_ref().unwrap().pc, CALL);
    let status = session.rule_status(id).unwrap();
    assert_eq!((status.matches, status.actions), (1, 1));
    assert!(!status.disabled);
    let hits = session.rule_hits();
    assert_eq!(hits.len(), 1);
    assert_eq!(hits[0].category, RuleHitCategory::Stop);
    assert_eq!(hits[0].at, reason.cut);
    assert_eq!(status.last, Some(hits[0]));
    // Continuing does not report the same instruction again.
    reached(&session.run_until(END), END);
    assert_eq!(session.rule_status(id).unwrap().matches, 1);
}

#[test]
fn a_false_condition_does_not_end_the_command() {
    let mut session = fixture();
    let register = session.set_rule(stop_on(CALL, "tlcs.XSP == 1")).unwrap();
    // A condition that reads memory is settled at the stop and resumes there.
    let memory = session
        .set_rule(stop_on(AFTER_CALL, "peek8(tlcs, $4000) == $56"))
        .unwrap();
    reached(&session.run_until(END), END);
    for id in [register, memory] {
        let status = session.rule_status(id).unwrap();
        assert_eq!((status.matches, status.actions), (0, 0));
    }
    assert!(session.rule_hits().is_empty());
    assert_eq!(byte(&session, 0x4010), 0xaa);
}

#[test]
fn a_condition_reads_memory_at_the_cut() {
    let mut session = fixture();
    let id = session
        .set_rule(stop_on(AFTER_CALL, "peek8(tlcs, $4000) == $55"))
        .unwrap();
    let reason = stopped(session.run_until(FAR));
    assert_eq!(reason.stops[0].rule_id, id);
    assert_eq!(
        reason.stops[0].detail,
        StopDetail::Instruction { pc: AFTER_CALL }
    );
    // The subroutine has stored its byte, the instruction at the stop has not run.
    assert_eq!(byte(&session, 0x4000), 0x55);
    assert_eq!(byte(&session, 0x4010), 0);
}

#[test]
fn a_hit_that_resumes_is_invisible_beside_a_plain_stop() {
    let mut session = fixture();
    session
        .set_rule(stop_on(CALL, "peek8(tlcs, $4000) == 1"))
        .unwrap();
    let plain = session
        .set_rule(Rule {
            source: TLCS900H,
            selector: RuleSelector::Instruction { pc: SUBROUTINE },
        })
        .unwrap();
    let reason = stopped(session.run_until(FAR));
    assert_eq!(reason.stops.len(), 1);
    assert_eq!(reason.stops[0].rule_id, plain);
}

#[test]
fn mark_every_and_once_apply_to_true_matches() {
    let target = Time::ngp(16384);
    let mut session = fixture();
    let every = session
        .set_rule(conditional(LOOP, None, RuleAction::Mark, Some(3), false))
        .unwrap();
    let once = session
        .set_rule(conditional(
            LOOP,
            Some("tlcs.XSP == $6000"),
            RuleAction::Mark,
            None,
            true,
        ))
        .unwrap();
    // Mark never ends the command.
    reached(&session.run_until(target), target);
    let status = session.rule_status(every).unwrap();
    assert!(status.matches >= 9, "{status:?}");
    assert_eq!(status.actions, status.matches / 3);
    let once_status = session.rule_status(once).unwrap();
    assert_eq!((once_status.matches, once_status.actions), (1, 1));
    assert!(once_status.disabled);
    let hits = session.rule_hits();
    assert!(hits.iter().all(|h| h.category == RuleHitCategory::Mark));
    assert!(hits.iter().any(|h| h.rule_id == once && h.occurrence == 1));
    assert!(hits.len() <= 128);
    assert_eq!(
        hits.iter().filter(|h| h.rule_id == every).count(),
        usize::try_from(status.actions).unwrap().min(127)
    );
    // The disabled rule stays listed, with its status.
    assert_eq!(session.rules().len(), 2);
    assert_eq!(session.rule_status(once), Some(once_status));
}

#[test]
fn an_unavailable_operand_disables_the_rule_and_lets_the_run_continue() {
    let mut session = fixture();
    let id = session
        .set_rule(stop_on(AFTER_CALL, "1 / tlcs.XWA0"))
        .unwrap();
    reached(&session.run_until(END), END);
    let status = session.rule_status(id).unwrap();
    assert!(status.disabled);
    assert_eq!(
        (status.unavailable, status.matches, status.actions),
        (1, 0, 0)
    );
    let hits = session.rule_hits();
    assert_eq!(hits.len(), 1);
    assert_eq!(
        hits[0].category,
        RuleHitCategory::Unavailable {
            offset: 2,
            reason: "division by zero"
        }
    );
    assert!(!session.armed());
    // A fresh rule gets a fresh id and history.
    let again = session
        .replace_rule(id, stop_on(AFTER_CALL, "1 / tlcs.XWA0"))
        .unwrap();
    assert_ne!(again, id);
    assert_eq!(session.rule_status(id), None);
    assert_eq!(session.rule_status(again).unwrap().unavailable, 0);
}

#[test]
fn rules_are_validated_replaced_and_cleared() {
    let mut session = fixture();
    assert_eq!(
        session.set_rule(stop_on(CALL, "tlcs.XWA0 ==")),
        Err(DebugError::InvalidCondition { offset: 12 })
    );
    assert_eq!(
        session.set_rule(stop_on(CALL, "m68k.D0")),
        Err(DebugError::InvalidCondition { offset: 0 })
    );
    let event = Rule {
        source: TLCS900H,
        selector: RuleSelector::Conditional {
            trigger: RuleTrigger::Event {
                kind: 1,
                claim: None,
            },
            options: RuleOptions::default(),
        },
    };
    assert_eq!(session.set_rule(event), Err(DebugError::Unsupported));
    let mut elsewhere = stop_on(CALL, "1");
    elsewhere.source = SourceId(2);
    assert_eq!(session.set_rule(elsewhere), Err(DebugError::InvalidTarget));
    assert_eq!(
        session.set_rule(stop_on(0x100_0000, "1")),
        Err(DebugError::InvalidTarget)
    );
    assert_eq!(
        session.replace_rule(99, stop_on(CALL, "1")),
        Err(DebugError::UnknownRule)
    );
    assert_eq!(session.clear_rule(99), Err(DebugError::UnknownRule));
    assert!(!session.armed());

    let id = session.set_rule(stop_on(CALL, "1")).unwrap();
    let replaced = session
        .replace_rule(
            id,
            Rule {
                source: TLCS900H,
                selector: RuleSelector::Instruction { pc: SUBROUTINE },
            },
        )
        .unwrap();
    assert_eq!(session.rules().len(), 1);
    assert_eq!(session.rules()[0].0, replaced);
    // A condition without text is a plain counted breakpoint.
    let bare = session
        .set_rule(conditional(AFTER_CALL, None, RuleAction::Stop, None, false))
        .unwrap();
    assert_eq!(session.rules().len(), 2);
    session.clear_rule(replaced).unwrap();
    session.clear_rule(bare).unwrap();
    assert!(session.rules().is_empty());
    assert!(!session.armed());
    reached(&session.run_until(END), END);
}

#[test]
fn resuming_internally_keeps_the_trace_whole() {
    let config = fixture().default_trace_config().unwrap();
    let mut plain = fixture();
    let mut resumed = fixture();
    plain.set_trace_logging(Some(config)).unwrap();
    resumed.set_trace_logging(Some(config)).unwrap();
    resumed
        .set_rule(stop_on(AFTER_CALL, "peek8(tlcs, $4000) == $56"))
        .unwrap();
    resumed
        .set_rule(conditional(SUBROUTINE, None, RuleAction::Mark, None, false))
        .unwrap();
    reached(&plain.run_until(END), END);
    reached(&resumed.run_until(END), END);
    let view = plain.trace_log().unwrap();
    assert!(view.entries.len() >= 4);
    assert_eq!(view, resumed.trace_log().unwrap());
    assert_eq!(
        plain.registers(TLCS900H).unwrap(),
        resumed.registers(TLCS900H).unwrap()
    );
}

fn logger() -> CdlConfig {
    CdlConfig {
        cpus: TraceCpuMask::TLCS900H,
    }
}

const BIOS: AddressSpace = AddressSpace(1);
const WORK_RAM: AddressSpace = AddressSpace(4);

fn flags(session: &NgpDebugSession, space: AddressSpace, offset: u64, len: usize) -> Vec<CdlFlags> {
    session.cdl_read(space, offset, len).unwrap()
}

#[test]
fn the_logger_classifies_code_operands_and_data() {
    let mut session = fixture();
    assert_eq!(session.cdl_config(), None);
    assert_eq!(session.cdl_read(BIOS, 0, 1), Err(DebugError::Unavailable));
    assert_eq!(session.clear_cdl(), Err(DebugError::Unavailable));
    assert_eq!(
        session.set_cdl_logging(Some(CdlConfig::default())),
        Err(DebugError::InvalidTarget)
    );
    session.set_cdl_logging(Some(logger())).unwrap();
    assert_eq!(session.cdl_config(), Some(logger()));
    reached(&session.run_until(END), END);

    let tlcs = CdlFlags::TLCS900H;
    let code = flags(&session, BIOS, 0, 5);
    assert_eq!(code[0], CdlFlags::CODE | tlcs);
    assert!(code[1..].iter().all(|f| *f == CdlFlags::OPERAND | tlcs));
    let call = flags(&session, BIOS, 5, 4);
    assert_eq!(call[0], CdlFlags::CODE | tlcs);
    assert_eq!(flags(&session, BIOS, 0x20, 1)[0], CdlFlags::CODE | tlcs);
    // The subroutine's store, the program's store and the call's stack frame.
    assert_eq!(
        flags(&session, WORK_RAM, 0, 1)[0],
        CdlFlags::DATA_WRITE | tlcs
    );
    assert_eq!(
        flags(&session, WORK_RAM, 0x10, 1)[0],
        CdlFlags::DATA_WRITE | tlcs
    );
    let frame = flags(&session, WORK_RAM, 0x1ffc, 4);
    assert!(
        frame
            .iter()
            .all(|f| f.contains(CdlFlags::DATA_WRITE | tlcs))
    );
    // The return pops the frame.
    assert!(frame.iter().all(|f| f.contains(CdlFlags::DATA_READ)));
    // Data is not code, and nothing else was touched.
    assert!(!flags(&session, WORK_RAM, 0, 1)[0].contains(CdlFlags::CODE));
    assert_eq!(flags(&session, BIOS, 0x100, 1)[0], CdlFlags::NONE);

    let summary = session.cdl_summary().unwrap();
    assert_eq!(summary.config, Some(logger()));
    assert_eq!(summary.ram_code_writes, 0);
    let bios = summary.spaces.iter().find(|s| s.space == BIOS).unwrap();
    assert_eq!(bios.total_bytes, BIOS_LEN as u64);
    assert!(bios.code_bytes >= 4 && bios.operand_bytes >= 10);
    // The cartridge is 512 KiB, so there is one flash region, beside the BIOS and the work
    // and shared RAMs.
    assert_eq!(summary.spaces.len(), 4);
    assert_eq!(session.memory_len(AddressSpace(2)), Some(0x8_0000));
    assert_eq!(session.memory_len(AddressSpace(3)), Some(0));
    assert_eq!(session.memory_len(WORK_RAM), Some(0x3000));
    let mut view = [0; 2];
    session.peek(WORK_RAM, 0, &mut view).unwrap();
    assert_eq!(view, [0x55, 0]);
    assert_eq!(
        session.peek(WORK_RAM, 0x2fff, &mut view),
        Err(DebugError::InvalidTarget)
    );

    session.clear_cdl().unwrap();
    assert_eq!(flags(&session, BIOS, 0, 1)[0], CdlFlags::NONE);
    let cleared = session.cdl_summary().unwrap();
    assert_eq!(cleared.epoch, summary.epoch + 1);
    session.set_cdl_logging(None).unwrap();
    assert_eq!(session.cdl_config(), None);
    assert_eq!(session.cdl_summary().unwrap().config, None);
    assert_eq!(session.cdl_summary().unwrap().epoch, cleared.epoch + 1);
}

#[test]
fn stopping_and_resuming_log_what_a_straight_run_logs() {
    let mut straight = fixture();
    let mut stopping = fixture();
    straight.set_cdl_logging(Some(logger())).unwrap();
    stopping.set_cdl_logging(Some(logger())).unwrap();
    stopping
        .set_rule(Rule {
            source: TLCS900H,
            selector: RuleSelector::Instruction { pc: SUBROUTINE },
        })
        .unwrap();
    stopping
        .set_rule(conditional(AFTER_CALL, None, RuleAction::Mark, None, false))
        .unwrap();
    reached(&straight.run_until(END), END);
    let reason = stopped(stopping.run_until(END));
    assert_eq!(
        reason.stops[0].detail,
        StopDetail::Instruction { pc: SUBROUTINE }
    );
    reached(&stopping.run_until(END), END);
    for (space, len) in [(BIOS, 0x40), (WORK_RAM, 0x3000)] {
        assert_eq!(
            flags(&stopping, space, 0, len),
            flags(&straight, space, 0, len)
        );
    }
    assert_eq!(
        stopping.cdl_summary().unwrap(),
        straight.cdl_summary().unwrap()
    );
}

#[test]
fn the_profiler_attributes_cost_to_routines() {
    let mut session = fixture();
    assert_eq!(session.ngp_profiler_enabled(), Some(false));
    assert_eq!(session.ngp_profiler_view(), Err(DebugError::Unavailable));
    assert_eq!(session.clear_ngp_profiler(), Err(DebugError::Unavailable));
    session.set_ngp_profiler(true).unwrap();
    assert_eq!(session.ngp_profiler_enabled(), Some(true));
    reached(&session.run_until(END), END);

    let view = session.ngp_profiler_view().unwrap();
    assert_eq!(view.gaps, 0);
    assert_eq!(view.through, Some(END));
    let cpu = &view.tlcs900h;
    assert!(cpu.total.executions >= 6, "{:?}", cpu.total);
    assert!(cpu.total.ticks > 0);
    assert_eq!(
        cpu.pcs.iter().map(|p| p.cost.ticks).sum::<u64>(),
        cpu.total.ticks
    );
    let routine = cpu
        .functions
        .iter()
        .find(|f| f.entry.pc == SUBROUTINE)
        .expect("the called routine");
    assert_eq!(routine.entries, 1);
    assert_eq!(routine.self_cost.executions, 2);
    assert_eq!(routine.inclusive_cost, routine.self_cost);
    assert_eq!(routine.approximate_self.ticks, 0);
    let root = cpu.functions.iter().find(|f| f.entry.pc == START).unwrap();
    assert_eq!(root.entries, 0);
    assert_eq!(root.approximate_self, root.self_cost);
    assert!(root.inclusive_cost.ticks > root.self_cost.ticks);
    assert_eq!(cpu.loss.stack_discontinuities, 0);
    assert!(cpu.pcs.iter().any(|p| p.address.pc == LOOP));

    session.clear_ngp_profiler().unwrap();
    let cleared = session.ngp_profiler_view().unwrap();
    assert_eq!(cleared.epoch, view.epoch + 1);
    assert_eq!(cleared.tlcs900h.total.executions, 0);
    session.set_ngp_profiler(false).unwrap();
    assert_eq!(session.ngp_profiler_view(), Err(DebugError::Unavailable));
}

#[test]
fn profiling_is_the_same_across_cuts_and_stops() {
    let mut straight = fixture();
    let mut split = fixture();
    let mut stopping = fixture();
    for session in [&mut straight, &mut split, &mut stopping] {
        session.set_ngp_profiler(true).unwrap();
    }
    stopping
        .set_rule(Rule {
            source: TLCS900H,
            selector: RuleSelector::Instruction { pc: SUBROUTINE },
        })
        .unwrap();
    reached(&straight.run_until(END), END);
    for cut in [Time::ngp(1000), Time::ngp(2345), END] {
        reached(&split.run_until(cut), cut);
    }
    stopped(stopping.run_until(END));
    reached(&stopping.run_until(END), END);
    let expected = straight.ngp_profiler_view().unwrap();
    assert_eq!(split.ngp_profiler_view().unwrap(), expected);
    assert_eq!(stopping.ngp_profiler_view().unwrap(), expected);
}

#[test]
fn a_step_from_a_reported_once_stop_moves_on() {
    let mut session = fixture();
    session
        .set_rule(conditional(CALL, None, RuleAction::Stop, None, true))
        .unwrap();
    let reason = stopped(session.run_until(FAR));
    assert_eq!(reason.stops[0].detail, StopDetail::Instruction { pc: CALL });
    session
        .step(StepUnit::Instruction { master: TLCS900H })
        .unwrap();
    let reason = stopped(session.run_until(FAR));
    assert_eq!(reason.stops.len(), 1);
    assert_eq!(reason.stops[0].location.as_ref().unwrap().pc, SUBROUTINE);
}

/// The call frames the history holds, in order, as program counter and flow.
fn frames(session: &NgpDebugSession) -> Vec<(u32, String)> {
    session
        .call_history(TLCS900H)
        .unwrap()
        .events
        .iter()
        .map(|(boundary, _)| (boundary.pc, format!("{:?}", boundary.flow)))
        .collect()
}

#[test]
fn enabling_the_profiler_mid_instruction_keeps_the_call_history_boundary() {
    let observed = || {
        let mut session = fixture();
        session
            .set_trace_logging(Some(TraceConfig::for_cpus(TraceCpuMask::TLCS900H)))
            .unwrap();
        session
    };
    let mut straight = observed();
    reached(&straight.run_until(END), END);
    let expected = frames(&straight);
    assert!(
        expected
            .iter()
            .any(|(pc, flow)| *pc == CALL && flow.starts_with("Call")),
        "{expected:?}"
    );
    // Whatever instruction the cut falls in, switching the profiler on there loses no frame.
    for edge in (1..600).step_by(3) {
        let cut = Time::ngp(edge);
        let mut session = observed();
        reached(&session.run_until(cut), cut);
        session.set_ngp_profiler(true).unwrap();
        reached(&session.run_until(END), END);
        assert_eq!(frames(&session), expected, "enabled at {edge}");
        let view = session.ngp_profiler_view().unwrap();
        assert!(view.tlcs900h.total.executions > 0);
    }
}
