// SPDX-License-Identifier: MPL-2.0
//! The debugger of an Atari System 2 session, with the diagnostic programs of
//! the board and with two short programs in RAM.
use super::{
    tests::{NoEffects, Pcm, RETAINED, boot, paperboy},
    *,
};
use crate::debug::STEP_FIELDS;
use top_host_api::{
    AccessKind, AccessPhase, AccessSpace, AddressSpace, DebugError, Diagnostic, RegisterPoke, Rule,
    RuleAction, RuleOptions, RuleSelector, RuleStatus, RuleTrigger, SourceId, StepUnit, StopDetail,
};

const MAIN: SourceId = SourceId(0);
const SOUND: SourceId = SourceId(1);
const MAIN_BUS: AddressSpace = AddressSpace(1);
const WORK: AddressSpace = AddressSpace(3);
const PALETTE: AddressSpace = AddressSpace(4);
const SOUND_WORK: AddressSpace = AddressSpace(8);
/// `MOV R0,@#0200` of the diagnostic. R0 has the X axis.
const STORE: u32 = 0x81a6;
/// The instruction at which the 6502 waits.
const WAIT: u32 = 0xf014;

/// Run and return the stop, if one came. The sound goes on behind `pcm`.
fn run(session: &mut ArcadeSession, pcm: &mut Pcm) -> Option<StopReason> {
    let mut out = FrameOutputs {
        video: VideoOut::None,
        audio: pcm,
        effects: &mut NoEffects,
    };
    let outcome = session.run_frame(RETAINED, &mut out);
    let shown = matches!(out.video, VideoOut::Software(_));
    let RunOutcome::Stopped(stop) = outcome else {
        assert!(shown);
        return None;
    };
    assert_eq!(shown, stop.field_finalized);
    assert_eq!(stop.cut, session.cut());
    Some(stop)
}

/// The next stop, a few frames from here at most.
fn stop(session: &mut ArcadeSession) -> StopReason {
    (0..4)
        .find_map(|_| run(session, &mut Pcm::default()))
        .expect("a stop")
}

fn breakpoint(source: SourceId, pc: u32) -> Rule {
    Rule {
        source,
        selector: RuleSelector::Instruction { pc },
    }
}

fn watch(space: AddressSpace, address: u64, kind: AccessKind, value: Option<u64>) -> Rule {
    Rule {
        source: MAIN,
        selector: RuleSelector::Access {
            space: AccessSpace::Architectural(space),
            addresses: address..=address,
            kind,
            lanes: 0,
            phase: AccessPhase::Post,
            value,
            status: None,
            action: RuleAction::Stop,
        },
    }
}

fn register(session: &ArcadeSession, source: SourceId, name: &str) -> u64 {
    let registers = session.registers(source).unwrap();
    registers.iter().find(|row| row.name == name).unwrap().value
}

fn word(session: &ArcadeSession, space: AddressSpace, address: u64) -> u64 {
    let mut bytes = [0; 2];
    session.peek(space, address, &mut bytes).unwrap();
    u16::from_le_bytes(bytes).into()
}

fn poke(session: &mut ArcadeSession, master: SourceId, values: &[(&'static str, u64)]) {
    let pokes: Vec<_> = values
        .iter()
        .map(|&(name, value)| RegisterPoke {
            master,
            name,
            value,
        })
        .collect();
    session.poke_registers(&pokes).unwrap();
}

/// Arms a step, runs to its end and returns the program counter.
fn step(session: &mut ArcadeSession, unit: StepUnit) -> u32 {
    let id = session.step(unit).unwrap();
    let reason = stop(session);
    assert!(!reason.step_pending);
    assert_eq!(reason.stops.len(), 1);
    assert_eq!(reason.stops[0].rule_id, id);
    assert_eq!(reason.stops[0].detail, StopDetail::Step(unit));
    assert!(!session.armed());
    reason.stops[0].location.as_ref().unwrap().pc
}

#[test]
fn a_breakpoint_on_either_processor_stops_before_the_instruction() {
    let mut session = paperboy();
    let names: Vec<_> = session.cpus().iter().map(|cpu| cpu.name).collect();
    assert_eq!(names, ["T-11", "6502"]);
    for (source, pc, bytes) in [
        (MAIN, STORE, &[0x1f, 0x10, 0x00, 0x02][..]),
        (SOUND, WAIT, &[0x4c, 0x14, 0xf0]),
    ] {
        let id = session.set_rule(breakpoint(source, pc)).unwrap();
        assert!(session.armed());
        let mut last = session.cut();
        for round in 1..=3 {
            let reason = stop(&mut session);
            assert_eq!(reason.stops.len(), 1);
            let hit = &reason.stops[0];
            assert_eq!((hit.source, hit.rule_id), (source, id));
            assert_eq!(hit.detail, StopDetail::Instruction { pc });
            assert!(hit.pending);
            assert_eq!(hit.at, session.cut());
            assert!(hit.at.edge > last.edge);
            last = hit.at;
            let location = hit.location.as_ref().unwrap();
            assert_eq!((location.pc, &location.bytes[..]), (pc, bytes));
            assert_eq!(register(&session, source, "PC"), u64::from(pc));
            assert_eq!(session.rule_status(id).unwrap().matches, round);
        }
        session.clear_rule(id).unwrap();
        assert!(!session.armed());
    }
    assert_eq!(session.rule_hits().len(), 6);
}

#[test]
fn a_watchpoint_sees_an_access_by_memory_and_by_bus() {
    let mut session = paperboy();
    // The second byte of the word, in the memory and on the bus.
    for space in [WORK, MAIN_BUS] {
        let id = session
            .set_rule(watch(space, 0x201, AccessKind::Write, None))
            .unwrap();
        let reason = stop(&mut session);
        let StopDetail::Access {
            space: AccessSpace::Architectural(seen),
            address: 0x200,
            kind: AccessKind::Write,
            lanes: 3,
            value: Some(value),
            ..
        } = reason.stops[0].detail
        else {
            panic!("{:?}", reason.stops[0].detail);
        };
        assert_eq!(seen, space);
        assert_eq!(reason.cut.edge, reason.stops[0].at.edge + 1);
        // The instruction has ended.
        assert_eq!(value, word(&session, WORK, 0x200));
        assert_eq!(value, register(&session, MAIN, "R0"));
        assert_eq!(value & 0xff, 0x80);
        assert_eq!(register(&session, MAIN, "PC"), u64::from(STORE) + 4);
        session.clear_rule(id).unwrap();
        // A value filter takes this value and no other.
        for (want, comes) in [(value, true), (value ^ 1, false)] {
            let rule = watch(space, 0x200, AccessKind::Write, Some(want));
            let id = session.set_rule(rule).unwrap();
            let found = (0..2).any(|_| run(&mut session, &mut Pcm::default()).is_some());
            assert_eq!(found, comes);
            session.clear_rule(id).unwrap();
        }
    }
    // The converter has no memory of its own.
    session
        .set_rule(watch(MAIN_BUS, 0x1400, AccessKind::Read, None))
        .unwrap();
    assert!(matches!(
        stop(&mut session).stops[0].detail,
        StopDetail::Access {
            address: 0x1400,
            kind: AccessKind::Read,
            ..
        }
    ));
}

#[test]
fn steps_enter_pass_and_leave_a_subroutine_of_either_processor() {
    // Calls a subroutine that counts in one register, then counts in another.
    let main: Vec<u8> = [
        0o004_737, 0x0110,    // 0100: JSR PC,@#0110
        0o005_204, // 0104: INC R4
        0o000_137, 0x0100, // 0106: JMP @#0100
        0, 0, 0,         //
        0o005_205, // 0110: INC R5
        0o000_207, // 0112: RTS PC
    ]
    .into_iter()
    .flat_map(u16::to_le_bytes)
    .collect();
    let sound = [
        0x20, 0x10, 0x02, // 0200: JSR 0210
        0xe8, // 0203: INX
        0x4c, 0x00, 0x02, // 0204: JMP 0200
        0, 0, 0, 0, 0, 0, 0, 0, 0,    //
        0xc8, // 0210: INY
        0x60, // 0211: RTS
    ];
    let t11 = [0x0110, 0x0104, 0x0106, 0x0100, 0x0104, 0x0112];
    let mos = [0x0210, 0x0203, 0x0204, 0x0200, 0x0203, 0x0211];
    for (master, space, code, want, after, inside) in [
        (MAIN, WORK, &main[..], t11, "R4", "R5"),
        (SOUND, SOUND_WORK, &sound, mos, "X", "Y"),
    ] {
        let mut session = paperboy();
        // The diagnostic starts the 6502.
        assert_eq!(run(&mut session, &mut Pcm::default()), None);
        step(&mut session, StepUnit::Instruction { master });
        let start = want[3];
        session.edit_memory(space, start.into(), code).unwrap();
        let stack = if master == MAIN {
            ("SP", 0x0400)
        } else {
            ("S", 0xf0)
        };
        let values = [stack, (after, 0), (inside, 0), ("PC", start.into())];
        poke(&mut session, master, &values);
        let counts =
            |session: &ArcadeSession| [after, inside].map(|name| register(session, master, name));
        let into = StepUnit::Instruction { master };
        let over = StepUnit::Over { master };
        let out = StepUnit::Out { master };
        assert_eq!(step(&mut session, into), want[0]);
        assert_eq!(step(&mut session, out), want[1]);
        assert_eq!(counts(&session), [0, 1]);
        // Over an instruction that is no call is one instruction.
        assert_eq!(step(&mut session, over), want[2]);
        assert_eq!(step(&mut session, into), want[3]);
        assert_eq!(step(&mut session, over), want[4]);
        assert_eq!(counts(&session), [1, 2]);
        let to = StepUnit::RunTo {
            master,
            pc: want[5],
        };
        assert_eq!(step(&mut session, to), want[5]);
        assert_eq!(counts(&session), [2, 3]);
        assert_eq!(register(&session, master, stack.0), stack.1 - 2);
    }
}

#[test]
fn line_and_field_steps_end_on_the_raster() {
    let mut session = paperboy();
    for line in 1..5 {
        session.step(StepUnit::Line).unwrap();
        // It needs no observed run.
        assert!(!session.armed());
        let reason = stop(&mut session);
        assert!(!reason.field_finalized);
        assert_eq!(reason.stops[0].detail, StopDetail::Step(StepUnit::Line));
        let beam = session.beam().unwrap();
        assert_eq!((beam.frame, beam.line, beam.clock), (0, line, 0));
    }
    let end = session.frame_end().unwrap();
    session.step(StepUnit::Field).unwrap();
    let reason = stop(&mut session);
    assert!(reason.field_finalized);
    assert_eq!(session.cut(), end);
    assert_eq!(reason.stops.len(), 1);
}

#[test]
fn a_step_without_a_goal_ends_after_a_bounded_number_of_frames() {
    let mut session = paperboy();
    let unit = StepUnit::RunTo {
        master: MAIN,
        pc: 0x9000,
    };
    session.step(unit).unwrap();
    for _ in 1..STEP_FIELDS {
        assert_eq!(run(&mut session, &mut Pcm::default()), None);
    }
    let reason = run(&mut session, &mut Pcm::default()).unwrap();
    assert!(reason.field_finalized && !reason.step_pending);
    let fields = STEP_FIELDS;
    assert_eq!(
        reason.stops[0].detail,
        StopDetail::StepLimit { unit, fields }
    );
    assert!(!session.armed());
}

#[test]
fn a_frame_with_stops_equals_a_frame_without() {
    let mut plain = paperboy();
    let mut stopped = paperboy();
    stopped.set_rule(breakpoint(MAIN, STORE)).unwrap();
    stopped
        .set_rule(watch(PALETTE, 0x100, AccessKind::Write, None))
        .unwrap();
    for _ in 0..3 {
        let (mut want, mut pcm) = (Pcm::default(), Pcm::default());
        assert_eq!(run(&mut plain, &mut want), None);
        let mut stops = 0;
        while run(&mut stopped, &mut pcm).is_some() {
            stops += 1;
        }
        assert!(stops > 1);
        assert_eq!(stopped.cut(), plain.cut());
        assert_eq!(pcm.frames, want.frames);
        assert_eq!(pcm.first[0], want.first[0]);
        assert!(pcm.first.is_sorted());
        assert_eq!(
            stopped.retained_picture().pixels,
            plain.retained_picture().pixels
        );
        assert_eq!(
            stopped.save_named_slot("one").unwrap(),
            plain.save_named_slot("one").unwrap()
        );
    }
}

#[test]
fn a_restore_keeps_the_rules_and_forgets_their_hits() {
    let mut session = paperboy();
    run(&mut session, &mut Pcm::default());
    let id = session.set_rule(breakpoint(MAIN, STORE)).unwrap();
    let at = stop(&mut session).cut;
    let slot = session.save_named_slot("one").unwrap();
    let next = stop(&mut session).cut;
    session.step(StepUnit::Field).unwrap();
    session
        .load_state(StateContext::File, StateSource::Bytes(&slot))
        .unwrap();
    assert_eq!(session.cut(), at);
    assert!(session.rule_hits().is_empty());
    assert_eq!(session.rule_status(id), Some(RuleStatus::default()));
    assert_eq!(session.rules(), [(id, breakpoint(MAIN, STORE))]);
    // The restored instruction has not run, so it stops again.
    let again = stop(&mut session);
    assert_eq!((again.cut, again.stops.len()), (at, 1));
    assert_eq!(stop(&mut session).cut, next);
}

#[test]
fn a_refused_edit_changes_nothing() {
    let mut session = paperboy();
    run(&mut session, &mut Pcm::default());
    let cut = session.cut();
    // 13FE is the last word that leads to the palette, and 1400 a register.
    let before = word(&session, MAIN_BUS, 0x13fe);
    assert_eq!(
        session.edit_memory(MAIN_BUS, 0x13fe, &[0x12, 0x34, 0x56]),
        Err(DebugError::Refused)
    );
    assert_eq!(word(&session, MAIN_BUS, 0x13fe), before);
    assert_eq!(
        session.edit_memory(WORK, 0xfff, &[1, 2]),
        Err(DebugError::InvalidTarget)
    );
    session.write(WORK, 0x300, 3, 0x1234, cut).unwrap();
    assert_eq!(word(&session, MAIN_BUS, 0x300), 0x1234);
    assert!(!session.editable_spaces().contains(&MAIN_BUS));

    poke(&mut session, MAIN, &[("R0", 0x1111), ("PS", 0xe0)]);
    let bad = [("R0", 0x2222), ("PC", 0x8181)].map(|(name, value)| RegisterPoke {
        master: MAIN,
        name,
        value,
    });
    assert_eq!(session.poke_registers(&bad), Err(DebugError::InvalidTarget));
    assert_eq!(register(&session, MAIN, "R0"), 0x1111);
    assert_eq!(register(&session, MAIN, "PS"), 0xe0);
    assert_eq!(session.cut(), cut);
}

#[test]
fn rules_that_the_board_cannot_keep_are_refused() {
    let mut session = paperboy();
    for (rule, error) in [
        (breakpoint(MAIN, 0x8181), DebugError::InvalidTarget),
        (breakpoint(MAIN, 0x1_0000), DebugError::InvalidTarget),
        (breakpoint(SourceId(2), STORE), DebugError::InvalidTarget),
        (
            watch(WORK, 0x1000, AccessKind::Write, None),
            DebugError::InvalidTarget,
        ),
        (
            watch(WORK, 0x200, AccessKind::Execute, None),
            DebugError::Unsupported,
        ),
    ] {
        assert_eq!(session.set_rule(rule), Err(error));
    }
    let conditional = |options| Rule {
        source: MAIN,
        selector: RuleSelector::Conditional {
            trigger: RuleTrigger::Pc(STORE),
            options,
        },
    };
    let condition = RuleOptions {
        condition: Some("R0 == 1".into()),
        ..RuleOptions::default()
    };
    assert_eq!(
        session.set_rule(conditional(condition)),
        Err(DebugError::Unsupported)
    );
    let once = RuleOptions {
        once: true,
        ..RuleOptions::default()
    };
    let id = session.set_rule(conditional(once)).unwrap();
    stop(&mut session);
    assert!(session.rule_status(id).unwrap().disabled);
    assert_eq!(run(&mut session, &mut Pcm::default()), None);
}

#[test]
fn a_listing_follows_the_code_of_each_processor() {
    let session = paperboy();
    let text = |source, pc| {
        let rows = session.listing(source, pc, 2).unwrap();
        rows.into_iter().map(|row| row.text).collect::<Vec<_>>()
    };
    assert_eq!(text(MAIN, STORE), ["MOV R0,@#$0200", "MOV R1,@#$0202"]);
    assert_eq!(text(SOUND, 0xf000), ["LDA #$01", "STA $187E"]);
    assert!(session.listing(MAIN, STORE + 1, 1).is_err());
}

#[test]
fn a_board_without_a_debugger_has_no_processor() {
    let mut session = boot(&[0]).unwrap();
    assert!(session.cpus().is_empty());
    assert!(!session.armed());
    assert_eq!(
        session.set_rule(breakpoint(MAIN, 0)),
        Err(DebugError::Unsupported)
    );
    assert_eq!(session.step(StepUnit::Field), Err(DebugError::Unsupported));
}

#[test]
fn a_disc_that_cannot_be_read_is_not_a_plain_stop() {
    let [cut, target] = [7, 9].map(|edge| Time {
        edge,
        ..Time::default()
    });
    let fault = top_core::MediaFault {
        frame: 166,
        container: "disc".into(),
        path: "track 1".into(),
        code: 5,
        reason: "unreadable".into(),
    };
    let lost = top_core::RunOutcome::<StopDetail>::MediaFault { cut, fault };
    let stop = debug::stops_of(lost, cut, target).unwrap_err();
    assert_eq!((stop.cut, stop.field_target), (cut, target));
    assert!(stop.stops.is_empty());
    let [fault] = &stop.device_errors[..] else {
        panic!("one fault: {stop:?}");
    };
    assert_eq!((fault.source, fault.code), (SourceId::MEDIA, 5));
    assert_eq!(
        fault.diagnostics,
        [Diagnostic::Media {
            frame: 166,
            container: "disc".into(),
            path: "track 1".into(),
            reason: "unreadable".into(),
        }]
    );
    let end = top_core::RunOutcome::<StopDetail>::Reached(target);
    assert_eq!(debug::stops_of(end, target, target), Ok(Vec::new()));
}
