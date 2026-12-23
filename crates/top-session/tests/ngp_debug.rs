// SPDX-License-Identifier: MPL-2.0
//! Rules, steps and call history on the TLCS-900/H, over a project-authored program.
use core::num::NonZeroU64;
use top_core::{
    System, Time,
    ngp::{BIOS_LEN, Model, NgpExt},
};
use top_host_api::observe::StackFlow;
use top_host_api::{
    AccessKind, AccessPhase, AccessSpace, DebugError, Probe, Rule, RuleAction, RuleSelector,
    StepUnit, StopDetail, StopReason,
};
use top_session::{NgpDebugSession, NgpRun, TLCS900H, TLCS900H_SPACE};

const START: u32 = 0xff_0000;
const CALL: u32 = 0xff_0005;
const AFTER_CALL: u32 = 0xff_0009;
const SUBROUTINE: u32 = 0xff_0020;
const RETURN: u32 = 0xff_0025;
const STACK: u32 = 0x6000;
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

fn breakpoint(pc: u32) -> Rule {
    Rule {
        source: TLCS900H,
        selector: RuleSelector::Instruction { pc },
    }
}

fn watch(first: u64, last: u64, kind: AccessKind, value: Option<u64>) -> Rule {
    Rule {
        source: TLCS900H,
        selector: RuleSelector::Access {
            space: AccessSpace::Architectural(TLCS900H_SPACE),
            addresses: first..=last,
            kind,
            lanes: 0,
            phase: AccessPhase::Post,
            value,
            status: None,
            action: RuleAction::Stop,
        },
    }
}

const FAR: Time = Time::ngp(1 << 20);

#[track_caller]
fn stopped(run: NgpRun) -> StopReason {
    match run {
        NgpRun::Stopped(reason) => reason,
        other => panic!("expected a stop, got {other:?}"),
    }
}

fn byte(session: &NgpDebugSession, address: u64) -> u8 {
    let mut out = [0];
    session.peek(TLCS900H_SPACE, address, &mut out).unwrap();
    out[0]
}

fn sp(session: &NgpDebugSession) -> u64 {
    session
        .registers(TLCS900H)
        .unwrap()
        .iter()
        .find(|r| r.name == "XSP")
        .unwrap()
        .value
}

#[test]
fn the_program_decodes_as_authored() {
    let session = fixture();
    let rows = session.listing(TLCS900H, START, 4).unwrap();
    assert_eq!(rows[0].bytes, MAIN[..5]);
    assert_eq!(rows[1].pc, CALL);
    assert!(rows[1].text.starts_with("CALL"), "{}", rows[1].text);
    assert_eq!(rows[2].pc, AFTER_CALL);
    let sub = session.listing(TLCS900H, SUBROUTINE, 2).unwrap();
    assert_eq!(sub[1].pc, RETURN);
    assert_eq!(sub[1].text, "RET");
}

#[test]
fn instruction_rule_stops_before_the_instruction_and_resumes_past_it() {
    let mut session = fixture();
    let id = session.set_rule(breakpoint(SUBROUTINE)).unwrap();
    assert!(session.armed());
    let reason = stopped(session.run_until(FAR));
    assert_eq!(reason.stops.len(), 1);
    let stop = &reason.stops[0];
    assert_eq!(stop.rule_id, id);
    assert_eq!(stop.detail, StopDetail::Instruction { pc: SUBROUTINE });
    assert_eq!(stop.location.as_ref().unwrap().pc, SUBROUTINE);
    assert!(stop.pending);
    assert_eq!(session.cut(), reason.cut);
    // The call has retired and pushed its return address; the store has not run.
    assert_eq!(sp(&session), u64::from(STACK) - 4);
    assert_eq!(byte(&session, 0x4000), 0);
    assert_eq!(byte(&session, u64::from(STACK) - 4), 0x09);

    // Continuing does not report the same instruction again.
    let end = Time::ngp(reason.cut.edge + 4096);
    assert!(matches!(session.run_until(end), NgpRun::Reached(cut) if cut == end));
    assert_eq!(byte(&session, 0x4000), 0x55);
    assert_eq!(byte(&session, 0x4010), 0xaa);
}

#[test]
fn stopping_and_running_straight_agree() {
    let mut stopping = fixture();
    let mut straight = fixture();
    stopping.set_rule(breakpoint(AFTER_CALL)).unwrap();
    let reason = stopped(stopping.run_until(FAR));
    let end = Time::ngp(4096);
    assert!(reason.cut.edge < end.edge);
    assert!(matches!(stopping.run_until(end), NgpRun::Reached(cut) if cut == end));
    assert!(matches!(straight.run_until(end), NgpRun::Reached(cut) if cut == end));
    assert_eq!(
        stopping.registers(TLCS900H).unwrap(),
        straight.registers(TLCS900H).unwrap()
    );
    for address in [0x4000, 0x4010, u64::from(STACK) - 4] {
        assert_eq!(byte(&stopping, address), byte(&straight, address));
    }
}

#[test]
fn write_rule_reports_after_the_store_with_its_value() {
    let mut session = fixture();
    let miss = session
        .set_rule(watch(0x4000, 0x4000, AccessKind::Write, Some(0x66)))
        .unwrap();
    let hit = session
        .set_rule(watch(0x3ff0, 0x4001, AccessKind::Write, Some(0x55)))
        .unwrap();
    let read = session
        .set_rule(watch(0x4000, 0x4000, AccessKind::Read, None))
        .unwrap();
    let reason = stopped(session.run_until(FAR));
    assert_eq!(reason.stops.len(), 1, "{:?}", reason.stops);
    let stop = &reason.stops[0];
    assert_eq!(stop.rule_id, hit);
    assert_ne!(stop.rule_id, miss);
    assert_ne!(stop.rule_id, read);
    assert_eq!(
        stop.detail,
        StopDetail::Access {
            space: AccessSpace::Architectural(TLCS900H_SPACE),
            address: 0x4000,
            kind: AccessKind::Write,
            lanes: 0,
            phase: AccessPhase::Post,
            value: Some(0x55),
            status: None,
        }
    );
    assert!(!stop.pending);
    // The cut is after the effect, before the next instruction.
    assert_eq!(byte(&session, 0x4000), 0x55);
    assert_eq!(byte(&session, 0x4010), 0);
}

#[test]
fn steps_into_over_out_and_run_to() {
    let cpu = TLCS900H;
    // Into: from the call, the next instruction is the subroutine's first.
    let mut session = fixture();
    session.set_rule(breakpoint(CALL)).unwrap();
    let reason = stopped(session.run_until(FAR));
    assert_eq!(reason.stops[0].detail, StopDetail::Instruction { pc: CALL });
    let id = session.step(StepUnit::Instruction { master: cpu }).unwrap();
    let reason = stopped(session.run_until(FAR));
    assert_eq!(reason.stops.len(), 1);
    assert_eq!(reason.stops[0].rule_id, id);
    assert_eq!(
        reason.stops[0].detail,
        StopDetail::Step(StepUnit::Instruction { master: cpu })
    );
    assert_eq!(reason.stops[0].location.as_ref().unwrap().pc, SUBROUTINE);
    assert!(!reason.step_pending);
    assert_eq!(sp(&session), u64::from(STACK) - 4);

    // Over a call from a fresh run: the whole subroutine executes.
    let mut session = fixture();
    session.set_rule(breakpoint(CALL)).unwrap();
    stopped(session.run_until(FAR));
    session.step(StepUnit::Over { master: cpu }).unwrap();
    let reason = stopped(session.run_until(FAR));
    assert_eq!(reason.stops[0].location.as_ref().unwrap().pc, AFTER_CALL);
    assert_eq!(sp(&session), u64::from(STACK));
    assert_eq!(byte(&session, 0x4000), 0x55);
    assert_eq!(byte(&session, 0x4010), 0);

    // Over a plain instruction is one instruction.
    let mut session = fixture();
    session.set_rule(breakpoint(START)).unwrap();
    stopped(session.run_until(FAR));
    session.step(StepUnit::Over { master: cpu }).unwrap();
    let reason = stopped(session.run_until(FAR));
    assert_eq!(reason.stops[0].location.as_ref().unwrap().pc, CALL);

    // Out of the subroutine: stops after its return.
    let mut session = fixture();
    session.set_rule(breakpoint(SUBROUTINE)).unwrap();
    stopped(session.run_until(FAR));
    session.step(StepUnit::Out { master: cpu }).unwrap();
    let reason = stopped(session.run_until(FAR));
    assert_eq!(reason.stops[0].location.as_ref().unwrap().pc, AFTER_CALL);
    assert_eq!(sp(&session), u64::from(STACK));

    // Run to a later address; a step cleared by hand never fires.
    let mut session = fixture();
    let id = session
        .step(StepUnit::RunTo {
            master: cpu,
            pc: RETURN,
        })
        .unwrap();
    session.clear_rule(id).unwrap();
    assert!(!session.armed());
    session
        .step(StepUnit::RunTo {
            master: cpu,
            pc: RETURN,
        })
        .unwrap();
    let reason = stopped(session.run_until(FAR));
    assert_eq!(reason.stops[0].location.as_ref().unwrap().pc, RETURN);
    assert_eq!(byte(&session, 0x4000), 0x55);
    assert_eq!(session.step(StepUnit::Line), Err(DebugError::Unsupported));
}

#[test]
fn call_history_records_the_frame_and_its_return() {
    let mut session = fixture();
    session.set_rule(breakpoint(AFTER_CALL)).unwrap();
    stopped(session.run_until(FAR));
    let history = session.call_history(TLCS900H).unwrap();
    let flows: Vec<_> = history.events.iter().map(|(b, _)| b.flow).collect();
    assert!(
        matches!(
            flows.as_slice(),
            [
                StackFlow::Call {
                    return_pc: AFTER_CALL,
                    ..
                },
                StackFlow::Return { .. }
            ]
        ),
        "{flows:?}"
    );
    assert_eq!(history.events[0].0.pc, CALL);
    assert_eq!(history.events[0].0.level.sp, STACK);
    // Unobserved execution leaves a gap rather than stale frames.
    session.clear_rule(1).unwrap();
    let end = Time::ngp(session.cut().edge + 512);
    assert!(matches!(session.run_until(end), NgpRun::Reached(_)));
    assert!(session.call_history(TLCS900H).unwrap().events.is_empty());
    assert!(session.call_history(top_host_api::SourceId(99)).is_none());
}

#[test]
fn rules_are_validated_replaced_and_cleared() {
    let mut session = fixture();
    assert_eq!(
        session.set_rule(breakpoint(0x100_0000)),
        Err(DebugError::InvalidTarget)
    );
    assert_eq!(
        session.set_rule(Rule {
            source: top_host_api::SourceId(2),
            selector: RuleSelector::Instruction { pc: START },
        }),
        Err(DebugError::InvalidTarget)
    );
    assert_eq!(
        session.set_rule(watch(0, 0xff, AccessKind::Execute, None)),
        Err(DebugError::InvalidTarget)
    );
    assert_eq!(
        session.set_rule(Rule {
            source: TLCS900H,
            selector: RuleSelector::Field { index: 0 },
        }),
        Err(DebugError::Unsupported)
    );
    assert_eq!(session.clear_rule(7), Err(DebugError::UnknownRule));
    let first = session.set_rule(breakpoint(SUBROUTINE)).unwrap();
    let second = session.replace_rule(first, breakpoint(RETURN)).unwrap();
    assert_ne!(first, second);
    assert_eq!(session.rules().len(), 1);
    assert_eq!(
        session.replace_rule(first, breakpoint(RETURN)),
        Err(DebugError::UnknownRule)
    );
    let reason = stopped(session.run_until(FAR));
    assert_eq!(
        reason.stops[0].detail,
        StopDetail::Instruction { pc: RETURN }
    );
    assert_eq!(reason.stops[0].rule_id, second);
    session.clear_rule(second).unwrap();
    assert!(!session.armed());
}

#[test]
fn trace_is_the_same_across_a_stop_and_a_bounded_ring_still_fits() {
    let end = Time::ngp(8192);
    for capacity in [4_096, 3] {
        let mut straight = fixture();
        let mut stopping = fixture();
        let mut config = straight.default_trace_config().unwrap();
        config.capacity = capacity;
        config.capture_registers = true;
        straight.set_trace_logging(Some(config)).unwrap();
        stopping.set_trace_logging(Some(config)).unwrap();
        stopping.set_rule(breakpoint(SUBROUTINE)).unwrap();
        stopping
            .set_rule(watch(0x4010, 0x4010, AccessKind::Write, None))
            .unwrap();
        assert!(matches!(straight.run_until(end), NgpRun::Reached(cut) if cut == end));
        let mut stops = 0;
        loop {
            match stopping.run_until(end) {
                NgpRun::Stopped(reason) => {
                    stops += 1;
                    // Nothing recorded runs past the cut.
                    let view = stopping.trace_log().unwrap();
                    assert!(view.entries.iter().all(|e| e.cut.edge <= reason.cut.edge));
                }
                NgpRun::Reached(cut) => {
                    assert_eq!(cut, end);
                    break;
                }
                NgpRun::Failed(outcome) => panic!("{outcome:?}"),
            }
        }
        assert_eq!(stops, 2);
        assert_eq!(stopping.trace_log().unwrap(), straight.trace_log().unwrap());
    }
}
