// SPDX-License-Identifier: MPL-2.0
//! Block-repeat iteration events and conditional calls and returns in the call history, over
//! project-authored programs.
use core::num::NonZeroU64;
use top_core::{
    System, Time,
    ngp::{BIOS_LEN, Model, NgpExt},
};
use top_host_api::observe::StackFlow;
use top_host_api::{
    AccessKind, AccessPhase, AccessSpace, NgpProbeExt, Probe, Rule, RuleAction, RuleSelector,
    StepUnit, StopDetail, StopReason, TraceRegisters,
};
use top_session::{NgpDebugSession, NgpRun, TLCS900H, TLCS900H_SPACE};

const START: u32 = 0xff_0000;
const FAR: Time = Time::ngp(1 << 20);

/// A byte-wise copy of four bytes of the program itself to RAM.
const COPY: &[u8] = &[
    0x47, 0x00, 0x60, 0x00, 0x00, // LD XSP,6000h
    0x43, 0x00, 0x00, 0xff, 0x00, // LD XHL,FF0000h
    0x42, 0x00, 0x51, 0x00, 0x00, // LD XDE,5100h
    0x31, 0x04, 0x00, // LD BC,4
    0x83, 0x11, // LDIR (XDE+),(XHL+)
    0x68, 0xfe, // JR T,$
];
const LDIR: u32 = 0xff_0012;
const AFTER_LDIR: u32 = 0xff_0014;
const DEST: u64 = 0x5100;

/// Conditional calls and returns, each taken once and left untaken once.
const MAIN: &[u8] = &[
    0x47, 0x00, 0x60, 0x00, 0x00, // LD XSP,6000h
    0x10, // RCF
    0xf2, 0x20, 0x00, 0xff, 0xe7, // CALL C,ff0020h   (untaken)
    0x11, // SCF
    0xf2, 0x20, 0x00, 0xff, 0xe7, // CALL C,ff0020h   (taken)
    0x68, 0xfe, // JR T,$
];
const SUB: &[u8] = &[
    0x10, // RCF
    0xb0, 0xf7, // RET C            (untaken)
    0x11, // SCF
    0xb0, 0xf7, // RET C            (taken)
];
const SUBROUTINE: u32 = 0xff_0020;
const TAKEN_CALL: u32 = 0xff_000c;
const AFTER_TAKEN_CALL: u32 = 0xff_0011;
const UNTAKEN_RET: u32 = 0xff_0021;

fn session(program: &[u8], sub: &[u8]) -> NgpDebugSession {
    let mut bios = vec![0; BIOS_LEN];
    bios[..program.len()].copy_from_slice(program);
    bios[0x20..0x20 + sub.len()].copy_from_slice(sub);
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

fn copier() -> NgpDebugSession {
    session(COPY, &[])
}

fn breakpoint(pc: u32) -> Rule {
    Rule {
        source: TLCS900H,
        selector: RuleSelector::Instruction { pc },
    }
}

fn write_watch(first: u64, last: u64) -> Rule {
    Rule {
        source: TLCS900H,
        selector: RuleSelector::Access {
            space: AccessSpace::Architectural(TLCS900H_SPACE),
            addresses: first..=last,
            kind: AccessKind::Write,
            lanes: 0,
            phase: AccessPhase::Post,
            value: None,
            status: None,
            action: RuleAction::Stop,
        },
    }
}

#[track_caller]
fn stopped(run: NgpRun) -> StopReason {
    match run {
        NgpRun::Stopped(reason) => reason,
        other => panic!("expected a stop, got {other:?}"),
    }
}

fn register(session: &NgpDebugSession, name: &str) -> u64 {
    session
        .registers(TLCS900H)
        .unwrap()
        .iter()
        .find(|r| r.name == name)
        .unwrap_or_else(|| panic!("no register {name}"))
        .value
}

/// BC of the current register bank.
fn bc(session: &NgpDebugSession) -> u64 {
    let bank = register(session, "RFP");
    register(session, &format!("XBC.{bank}")) & 0xffff
}

fn copied(session: &NgpDebugSession) -> Vec<u8> {
    let mut out = vec![0; 4];
    session.peek(TLCS900H_SPACE, DEST, &mut out).unwrap();
    out
}

fn location(reason: &StopReason) -> u32 {
    reason.stops[0].location.as_ref().unwrap().pc
}

#[test]
fn the_programs_decode_as_authored() {
    let session = copier();
    let rows = session.listing(TLCS900H, START, 6).unwrap();
    assert_eq!(rows[4].pc, LDIR);
    assert_eq!(rows[4].text, "LDIR (XDE+),(XHL+)");
    assert_eq!(rows[5].pc, AFTER_LDIR);

    let session = session_with_calls();
    let rows = session.listing(TLCS900H, START, 6).unwrap();
    assert_eq!(rows[2].text, "CALL C,FF0020h");
    assert_eq!(rows[4].pc, TAKEN_CALL);
    let sub = session.listing(TLCS900H, SUBROUTINE, 5).unwrap();
    assert_eq!(sub[1].pc, UNTAKEN_RET);
    assert_eq!(sub[1].text, "RET C");
}

fn session_with_calls() -> NgpDebugSession {
    session(MAIN, SUB)
}

#[test]
fn a_repeat_stops_once_per_element_with_the_count_left() {
    let mut session = copier();
    assert!(!session.iterations());
    session.set_iterations(true);
    assert!(session.iterations());
    session.set_rule(breakpoint(LDIR)).unwrap();

    // Four elements: the start, then the three boundaries between elements. The final
    // element retires like any instruction.
    let mut counts = Vec::new();
    let mut done = Vec::new();
    for _ in 0..4 {
        let reason = stopped(session.run_until(FAR));
        assert_eq!(reason.stops.len(), 1);
        assert_eq!(reason.stops[0].detail, StopDetail::Instruction { pc: LDIR });
        assert_eq!(location(&reason), LDIR);
        counts.push(bc(&session));
        done.push(copied(&session));
    }
    assert_eq!(counts, [4, 3, 2, 1]);
    assert_eq!(done[0], [0; 4]);
    // The completed elements are in memory at each boundary, copied from the program bytes.
    for (count, bytes) in counts.iter().zip(&done) {
        let n = 4 - usize::try_from(*count).unwrap();
        assert_eq!(bytes[..n], COPY[..n]);
        assert_eq!(bytes[n..], vec![0; 4 - n]);
    }
    let end = Time::ngp(session.cut().edge + 4096);
    assert!(matches!(session.run_until(end), NgpRun::Reached(cut) if cut == end));
    assert_eq!(copied(&session), COPY[..4]);
    assert_eq!(bc(&session), 0);
    // The repeat is still one instruction to the call history.
    assert!(session.call_history(TLCS900H).unwrap().events.is_empty());
}

#[test]
fn without_the_opt_in_a_repeat_stops_once() {
    let mut session = copier();
    session.set_rule(breakpoint(LDIR)).unwrap();
    let reason = stopped(session.run_until(FAR));
    assert_eq!(location(&reason), LDIR);
    assert_eq!(bc(&session), 4);
    let end = Time::ngp(session.cut().edge + 4096);
    assert!(matches!(session.run_until(end), NgpRun::Reached(cut) if cut == end));
    assert_eq!(copied(&session), COPY[..4]);

    // Turning the option on and off again leaves the next run as it was.
    let mut session = copier();
    session.set_iterations(true);
    session.set_iterations(false);
    session.set_rule(breakpoint(LDIR)).unwrap();
    stopped(session.run_until(FAR));
    let end = Time::ngp(session.cut().edge + 4096);
    assert!(matches!(session.run_until(end), NgpRun::Reached(cut) if cut == end));
}

#[test]
fn observing_iterations_does_not_move_a_single_edge() {
    // The same four data writes, stopped by a watch, land on the same edges and leave the
    // same machine whether or not the iterations are observed.
    let run = |iterations: bool| {
        let mut session = copier();
        session.set_iterations(iterations);
        session.set_rule(write_watch(DEST, DEST + 3)).unwrap();
        // An armed breakpoint on the repeat makes the observer see every event.
        session.set_rule(breakpoint(LDIR)).unwrap();
        let mut edges = Vec::new();
        loop {
            match session.run_until(FAR) {
                NgpRun::Stopped(reason) => {
                    if reason
                        .stops
                        .iter()
                        .any(|stop| matches!(stop.detail, StopDetail::Access { .. }))
                    {
                        edges.push(reason.cut.edge);
                    }
                }
                NgpRun::Reached(_) => break,
                NgpRun::Failed(outcome) => panic!("{outcome:?}"),
            }
        }
        (
            edges,
            session.registers(TLCS900H).unwrap(),
            copied(&session),
        )
    };
    let off = run(false);
    let on = run(true);
    assert_eq!(off.0.len(), 4);
    assert_eq!(off, on);
}

#[test]
fn step_into_a_repeat_moves_one_element_when_observed() {
    let cpu = TLCS900H;
    let mut off = copier();
    let id = off.set_rule(breakpoint(LDIR)).unwrap();
    stopped(off.run_until(FAR));
    off.clear_rule(id).unwrap();
    off.step(StepUnit::Instruction { master: cpu }).unwrap();
    let reason = stopped(off.run_until(FAR));
    assert_eq!(location(&reason), AFTER_LDIR);
    assert_eq!(bc(&off), 0);

    let mut on = copier();
    on.set_iterations(true);
    let id = on.set_rule(breakpoint(LDIR)).unwrap();
    stopped(on.run_until(FAR));
    on.clear_rule(id).unwrap();
    for left in [3, 2, 1] {
        on.step(StepUnit::Instruction { master: cpu }).unwrap();
        let reason = stopped(on.run_until(FAR));
        assert_eq!(
            reason.stops[0].detail,
            StopDetail::Step(StepUnit::Instruction { master: cpu })
        );
        assert_eq!(location(&reason), LDIR);
        assert_eq!(bc(&on), left);
    }
    // The last element retires into the instruction after the repeat.
    on.step(StepUnit::Instruction { master: cpu }).unwrap();
    let reason = stopped(on.run_until(FAR));
    assert_eq!(location(&reason), AFTER_LDIR);
    assert_eq!(bc(&on), 0);
}

#[test]
fn step_over_a_repeat_runs_through_every_element() {
    let cpu = TLCS900H;
    let mut session = copier();
    session.set_iterations(true);
    let id = session.set_rule(breakpoint(LDIR)).unwrap();
    stopped(session.run_until(FAR));
    session.clear_rule(id).unwrap();
    session.step(StepUnit::Over { master: cpu }).unwrap();
    let reason = stopped(session.run_until(FAR));
    assert_eq!(location(&reason), AFTER_LDIR);
    assert_eq!(copied(&session), COPY[..4]);
}

fn counts_in_trace(session: &NgpDebugSession, pc: u32) -> Vec<u16> {
    session
        .trace_log()
        .unwrap()
        .entries
        .iter()
        .filter(|entry| entry.pc == pc)
        .map(|entry| {
            let Some(TraceRegisters::Tlcs900h { banks, sr, .. }) = entry.registers else {
                panic!("registers not captured");
            };
            let bank = usize::from((sr >> 8) & 3);
            u16::try_from(banks[bank][1] & 0xffff).unwrap()
        })
        .collect()
}

#[test]
fn the_trace_has_an_entry_per_element_only_when_observed() {
    let end = Time::ngp(8192);
    for (iterations, expected) in [(false, vec![4]), (true, vec![4, 3, 2, 1])] {
        let mut session = copier();
        session.set_iterations(iterations);
        let mut config = session.default_trace_config().unwrap();
        config.capture_registers = true;
        session.set_trace_logging(Some(config)).unwrap();
        assert!(matches!(session.run_until(end), NgpRun::Reached(cut) if cut == end));
        assert_eq!(counts_in_trace(&session, LDIR), expected, "{iterations}");
        let view = session.trace_log().unwrap();
        for entry in view.entries.iter().filter(|e| e.pc == LDIR) {
            assert_eq!(entry.instruction_bytes(), [0x83, 0x11]);
        }
        // Whatever the repeat does, the instruction after it follows its last entry.
        let last = view.entries.iter().rposition(|e| e.pc == LDIR).unwrap();
        assert_eq!(view.entries[last + 1].pc, AFTER_LDIR);
    }
}

#[test]
fn a_rule_condition_reads_the_registers_of_each_element() {
    use top_host_api::{RuleOptions, RuleTrigger};
    let mut session = copier();
    session.set_iterations(true);
    session
        .set_rule(Rule {
            source: TLCS900H,
            selector: RuleSelector::Conditional {
                trigger: RuleTrigger::Pc(LDIR),
                options: RuleOptions {
                    condition: Some(String::from("tlcs.XBC == 2")),
                    action: RuleAction::Stop,
                    every: None,
                    once: false,
                },
            },
        })
        .unwrap();
    let reason = stopped(session.run_until(FAR));
    assert_eq!(location(&reason), LDIR);
    assert_eq!(bc(&session), 2);
}

#[test]
fn a_conditional_call_and_return_that_fall_through_leave_the_history_alone() {
    let mut session = session_with_calls();
    session.set_rule(breakpoint(AFTER_TAKEN_CALL)).unwrap();
    stopped(session.run_until(FAR));
    let history = session.call_history(TLCS900H).unwrap();
    let flows: Vec<_> = history.events.iter().map(|(b, _)| b.flow).collect();
    // One frame for the taken call and one return for the taken return. The untaken
    // `CALL C` and `RET C` are not frames.
    assert!(
        matches!(
            flows.as_slice(),
            [
                StackFlow::Call {
                    return_pc: AFTER_TAKEN_CALL,
                    ..
                },
                StackFlow::Return { .. }
            ]
        ),
        "{flows:?}"
    );
    assert_eq!(history.events[0].0.pc, TAKEN_CALL);
    assert_eq!(history.events[0].0.level.sp, 0x6000);
}

#[test]
fn each_conditional_form_is_recorded_when_taken() {
    // An untaken call alone, then a taken one with an untaken return inside it.
    let mut session = session_with_calls();
    session.set_rule(breakpoint(TAKEN_CALL)).unwrap();
    stopped(session.run_until(FAR));
    assert!(session.call_history(TLCS900H).unwrap().events.is_empty());

    let mut session = session_with_calls();
    session.set_rule(breakpoint(0xff_0023)).unwrap();
    stopped(session.run_until(FAR));
    let flows: Vec<_> = session
        .call_history(TLCS900H)
        .unwrap()
        .events
        .iter()
        .map(|(b, _)| b.flow)
        .collect();
    // Inside the subroutine, past the untaken return: one open frame, no return.
    assert!(
        matches!(
            flows.as_slice(),
            [StackFlow::Call {
                return_pc: AFTER_TAKEN_CALL,
                ..
            }]
        ),
        "{flows:?}"
    );
}

#[test]
fn step_out_ignores_an_untaken_conditional_return() {
    let mut session = session_with_calls();
    session.set_rule(breakpoint(SUBROUTINE)).unwrap();
    stopped(session.run_until(FAR));
    session.step(StepUnit::Out { master: TLCS900H }).unwrap();
    let reason = stopped(session.run_until(FAR));
    assert_eq!(location(&reason), AFTER_TAKEN_CALL);
    assert_eq!(register(&session, "XSP"), 0x6000);
}

#[test]
fn the_profiler_counts_only_the_taken_conditional_call() {
    let mut session = session_with_calls();
    session.set_ngp_profiler(true).unwrap();
    let end = Time::ngp(4096);
    assert!(matches!(session.run_until(end), NgpRun::Reached(cut) if cut == end));
    let view = session.ngp_profiler_view().unwrap();
    let cpu = &view.tlcs900h;
    let routine = cpu
        .functions
        .iter()
        .find(|f| f.entry.pc == SUBROUTINE)
        .expect("the called routine");
    // The untaken `CALL C` did not enter it, and the untaken `RET C` did not leave it.
    assert_eq!(routine.entries, 1);
    // `RCF`, the untaken `RET C` and `SCF` stay inside it. Had the untaken return closed the
    // frame, only `RCF` and that return would be.
    assert_eq!(routine.self_cost.executions, 3);
    assert_eq!(cpu.loss.stack_discontinuities, 0);
}
