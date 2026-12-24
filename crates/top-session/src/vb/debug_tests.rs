// SPDX-License-Identifier: MPL-2.0
use core::num::NonZeroU64;

use alloc::vec;

use top_host_api::{CoreSession, FrameOutputs, ResetKind, RunOutcome, VideoOut};

use super::*;
use crate::vb::tests::{Frames, NoEffects, RETAIN, place};

const LOOP: u32 = 0x0700_0004;
const AFTER_CALL: u32 = LOOP + 4;
const SUBROUTINE: u32 = 0x0700_0020;

/// Counts in r4 and a byte of work RAM, and calls a subroutine that counts in
/// r5 and a halfword.
fn session() -> VbSession {
    let mut program = vec![0; 20];
    let main = [
        0xbc20, 0x0500, // $00: MOVHI 0x0500, r0, r1: work RAM
        0xac00, 0x001c, // $04: JAL $20
        0x4481, // $08: ADD 1, r4
        0xd081, 0x0001, // $0A: ST.B r4, 1[r1]
        0x8bf6, // $0E: BR $04
    ];
    program[..main.len()].copy_from_slice(&main);
    program[16..].copy_from_slice(&[
        0x44a1, // $20: ADD 1, r5
        0xd4a1, 0x0004, // $22: ST.H r5, 4[r1]
        0x181f, // $26: JMP [r31]
    ]);
    VbSession::boot(place(&program), None, NonZeroU64::MIN).unwrap()
}

/// Run and return the stop, if one came, and the number of sound frames.
fn run(session: &mut VbSession) -> (Option<StopReason>, usize) {
    let mut sound = Frames(0, 0);
    let mut out = FrameOutputs {
        video: VideoOut::None,
        audio: &mut sound,
        effects: &mut NoEffects,
    };
    let stop = match session.run_frame(RETAIN, &mut out) {
        RunOutcome::FrameDone => None,
        RunOutcome::Stopped(stop) => Some(stop),
    };
    (stop, sound.1)
}

fn stop(session: &mut VbSession) -> StopReason {
    run(session).0.expect("a stop")
}

fn breakpoint(pc: u32) -> Rule {
    Rule {
        source: CPU,
        selector: RuleSelector::Instruction { pc },
    }
}

fn watch(space: AddressSpace, address: u64, kind: AccessKind) -> Rule {
    Rule {
        source: CPU,
        selector: RuleSelector::Access {
            space: AccessSpace::Architectural(space),
            addresses: address..=address,
            kind,
            lanes: 0,
            phase: AccessPhase::Post,
            value: None,
            status: None,
            action: RuleAction::Stop,
        },
    }
}

fn register(session: &VbSession, name: &str) -> u64 {
    let shown = session.registers(CPU).unwrap();
    shown.iter().find(|r| r.name == name).unwrap().value
}

/// r4 and r5 of the program.
fn counts(session: &VbSession) -> [u64; 2] {
    ["r4", "r5"].map(|name| register(session, name))
}

#[test]
fn a_breakpoint_stops_before_the_instruction_each_time() {
    let mut session = session();
    // The program runs in another mirror of the map than this address.
    let id = session
        .set_rule(breakpoint(AFTER_CALL | 0xf800_0000))
        .unwrap();
    for round in 0..3 {
        let reason = stop(&mut session);
        assert!(!reason.field_finalized);
        assert_eq!(reason.stops.len(), 1);
        assert_eq!(reason.stops[0].rule_id, id);
        assert_eq!(
            reason.stops[0].detail,
            StopDetail::Instruction { pc: AFTER_CALL }
        );
        assert_eq!(reason.stops[0].location.as_ref().unwrap().pc, AFTER_CALL);
        assert_eq!(counts(&session), [round, round + 1]);
    }
    let status = session.rule_status(id).unwrap();
    assert_eq!([status.matches, status.actions], [3, 3]);
    assert_eq!(session.rule_hits().len(), 3);
}

#[test]
fn a_frame_with_stops_equals_a_frame_without() {
    let mut plain = session();
    let mut stopped = session();
    let id = stopped.set_rule(breakpoint(SUBROUTINE)).unwrap();
    for _ in 0..5 {
        assert!(!stop(&mut stopped).field_finalized);
    }
    stopped.clear_rule(id).unwrap();
    assert!(!stopped.armed());
    for _ in 0..2 {
        let (none, frames) = run(&mut plain);
        assert!(none.is_none());
        assert_eq!(run(&mut stopped), (None, frames));
        assert_eq!(plain.cut(), stopped.cut());
        assert_eq!(plain.digests(), stopped.digests());
        assert_eq!(plain.state_hash(), stopped.state_hash());
    }
    assert!(plain.digests().is_some());
}

#[test]
fn a_watchpoint_reports_the_access_after_it() {
    // The high byte of the halfword, by the processor's address and by the
    // memory's own.
    for (space, address) in [(BUS, 0x0500_0005), (WORK_RAM, 5)] {
        let mut session = session();
        session
            .set_rule(watch(space, address, AccessKind::Write))
            .unwrap();
        for value in 1..4 {
            let reason = stop(&mut session);
            assert_eq!(
                reason.stops[0].detail,
                StopDetail::Access {
                    space: AccessSpace::Architectural(space),
                    address: address - 1,
                    kind: AccessKind::Write,
                    lanes: 3,
                    phase: AccessPhase::Post,
                    value: Some(value),
                    status: None,
                }
            );
            let mut stored = [0; 2];
            session.peek(space, address - 1, &mut stored).unwrap();
            assert_eq!(u64::from(u16::from_le_bytes(stored)), value);
        }
    }
}

#[test]
fn a_rule_can_act_once() {
    let mut session = session();
    let once = RuleOptions {
        once: true,
        ..RuleOptions::default()
    };
    let id = session
        .set_rule(Rule {
            source: CPU,
            selector: RuleSelector::Conditional {
                trigger: RuleTrigger::Pc(AFTER_CALL),
                options: once,
            },
        })
        .unwrap();
    stop(&mut session);
    assert!(session.rule_status(id).unwrap().disabled);
    assert!(run(&mut session).0.is_none());
}

#[test]
fn steps_go_over_into_and_out_of_a_call() {
    let mut session = session();
    let step = |session: &mut VbSession, unit| {
        let id = session.step(unit).unwrap();
        let reason = stop(session);
        assert!(!reason.step_pending);
        assert_eq!(reason.stops.len(), 1);
        assert_eq!(reason.stops[0].rule_id, id);
        assert_eq!(reason.stops[0].detail, StopDetail::Step(unit));
        assert!(!session.armed());
        session.location(CPU).unwrap().pc
    };
    let to = |pc| StepUnit::RunTo { master: CPU, pc };
    let into = StepUnit::Instruction { master: CPU };
    let over = StepUnit::Over { master: CPU };
    let out = StepUnit::Out { master: CPU };
    assert_eq!(step(&mut session, to(LOOP)), LOOP);
    assert_eq!(step(&mut session, over), AFTER_CALL);
    assert_eq!(counts(&session), [0, 1]);
    assert_eq!(step(&mut session, over), AFTER_CALL + 2);
    assert_eq!(step(&mut session, into), AFTER_CALL + 6);
    assert_eq!(step(&mut session, into), LOOP);
    assert_eq!(step(&mut session, into), SUBROUTINE);
    assert_eq!(step(&mut session, out), AFTER_CALL);
    assert_eq!(counts(&session), [1, 2]);
    // The same place again, one turn later.
    assert_eq!(step(&mut session, to(AFTER_CALL)), AFTER_CALL);
    assert_eq!(counts(&session), [2, 3]);
}

#[test]
fn a_frame_step_ends_with_the_frame() {
    let mut session = session();
    session.set_rule(breakpoint(LOOP)).unwrap();
    stop(&mut session);
    let rule = session.rules()[0].0;
    session.clear_rule(rule).unwrap();
    session.step(StepUnit::Field).unwrap();
    let reason = stop(&mut session);
    assert!(reason.field_finalized);
    assert!(!reason.step_pending);
    assert_eq!(reason.stops[0].detail, StopDetail::Step(StepUnit::Field));
    assert!(session.digests().is_some());
    assert!(run(&mut session).0.is_none());
}

#[test]
fn a_step_without_a_goal_ends() {
    let mut session = session();
    let unit = StepUnit::RunTo {
        master: CPU,
        pc: 0x0700_0100,
    };
    session.step(unit).unwrap();
    for _ in 1..STEP_FIELDS {
        assert!(run(&mut session).0.is_none());
    }
    let reason = stop(&mut session);
    assert!(reason.field_finalized);
    assert_eq!(
        reason.stops[0].detail,
        StopDetail::StepLimit {
            unit,
            fields: STEP_FIELDS,
        }
    );
    assert!(!session.armed());
}

#[test]
fn a_power_cycle_keeps_the_rules_and_drops_the_open_frame() {
    let mut session = session();
    let id = session.set_rule(breakpoint(AFTER_CALL)).unwrap();
    stop(&mut session);
    assert!(session.partial.is_some());
    session.step(StepUnit::Field).unwrap();
    session.reset(ResetKind::PowerOn).unwrap();
    assert!(session.partial.is_none());
    assert!(session.rule_hits().is_empty());
    assert_eq!(session.rules().len(), 1);
    let reason = stop(&mut session);
    assert!(!reason.step_pending);
    assert_eq!(reason.stops[0].rule_id, id);
    assert_eq!(counts(&session), [0, 1]);
}

#[test]
fn what_the_machine_cannot_report_is_refused() {
    let mut session = session();
    let mut refuse = |rule| session.set_rule(rule).unwrap_err();
    assert_eq!(refuse(breakpoint(LOOP + 1)), DebugError::InvalidTarget);
    let outside = watch(WORK_RAM, 0x1_0000, AccessKind::Write);
    assert_eq!(refuse(outside), DebugError::InvalidTarget);
    let fetches = watch(BUS, LOOP.into(), AccessKind::Execute);
    assert_eq!(refuse(fetches), DebugError::Unsupported);
    let mut before = watch(VIDEO, 0, AccessKind::Write);
    let RuleSelector::Access { phase, .. } = &mut before.selector else {
        unreachable!();
    };
    *phase = AccessPhase::Pre;
    assert_eq!(refuse(before), DebugError::Unsupported);
    assert_eq!(session.clear_rule(99), Err(DebugError::UnknownRule));
    assert_eq!(session.step(StepUnit::Line), Err(DebugError::Unsupported));
    assert!(!session.armed());
}

#[test]
fn the_memories_can_be_edited_and_read_to_their_end() {
    let mut session = session();
    for space in [VIDEO, WORK_RAM, PAK_RAM] {
        assert!(session.editable_spaces().contains(&space));
        let end = session.memory_len(space).unwrap();
        session.edit_memory(space, end - 2, &[0xa5, 0x5a]).unwrap();
        let mut seen = [0; 2];
        session.peek(space, end - 2, &mut seen).unwrap();
        assert_eq!(seen, [0xa5, 0x5a]);
        let past = session.edit_memory(space, end - 1, &[0, 0]);
        assert_eq!(past, Err(DebugError::InvalidTarget));
        assert!(session.peek(space, end - 1, &mut seen).is_err());
    }
    // The reset vector, in the last mirror of the ROM.
    let mut reset = [0; 2];
    session.peek(BUS, 0xffff_fff0, &mut reset).unwrap();
    assert_eq!(reset, [0xe0, 0xbf]);
    let rom = session.edit_memory(PAK_ROM, 0, &[0]);
    assert_eq!(rom, Err(DebugError::Refused));
}

#[test]
fn registers_change_between_two_instructions() {
    let mut session = session();
    session.set_rule(breakpoint(AFTER_CALL)).unwrap();
    stop(&mut session);
    let poke = |name, value| RegisterPoke {
        master: CPU,
        name,
        value,
    };
    session
        .poke_registers(&[
            poke("r4", 7),
            poke("SR29", 0x1234_5678),
            poke("CY", 1),
            poke("PC", (AFTER_CALL + 2).into()),
        ])
        .unwrap();
    let shown = ["r4", "SR29", "CY", "PC"].map(|name| register(&session, name));
    assert_eq!(shown, [7, 0x1234_5678, 1, (AFTER_CALL + 2).into()]);
    assert_eq!(register(&session, "PSW") & 8, 8);
    let wide = session.poke_registers(&[poke("CY", 2)]);
    assert_eq!(wide, Err(DebugError::InvalidTarget));
    // One refused value leaves all of them alone.
    let odd = session.poke_registers(&[poke("r4", 9), poke("PC", 1)]);
    assert_eq!(odd, Err(DebugError::Refused));
    assert_eq!(counts(&session)[0], 7);
    // The increment was skipped.
    stop(&mut session);
    assert_eq!(counts(&session)[0], 7);
}

#[test]
fn a_listing_follows_the_code() {
    let session = session();
    let rows = session.listing(CPU, LOOP, 4).unwrap();
    let text: Vec<_> = rows.iter().map(|row| (row.pc, row.text.as_str())).collect();
    assert_eq!(
        text,
        [
            (LOOP, "JAL 0x07000020"),
            (AFTER_CALL, "ADD 1, r4"),
            (AFTER_CALL + 2, "ST.B r4, 1[r1]"),
            (AFTER_CALL + 6, "BR 0x07000004"),
        ]
    );
    for row in rows {
        let text = session.disassemble(CPU, row.pc, &row.bytes);
        assert_eq!(text.as_deref(), Some(row.text.as_str()));
    }
}
