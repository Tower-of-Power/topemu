// SPDX-License-Identifier: MPL-2.0
use alloc::vec;
use core::num::NonZeroU64;

use top_core::odyssey2::{CHARACTER_ROM_LEN, Cartridge, CharacterRom, FIRMWARE_LEN, Model};
use top_host_api::{
    CoreSession, FrameOutputs, PcmBatch, PixelCode, ResetKind, RunControl, RunOutcome, VideoOut,
};

use super::*;
use crate::odyssey2::Odyssey2Boot;

/// Calls a subroutine that counts in R5, and counts in R4.
fn session() -> Odyssey2Session {
    session_with(None)
}

fn session_with(cartridge: Option<Cartridge>) -> Odyssey2Session {
    let mut firmware = Box::new([0; FIRMWARE_LEN]);
    firmware[..2].copy_from_slice(&[0x04, 0x10]); // $000: JMP $010
    firmware[0x10..0x15].copy_from_slice(&[
        0x14, 0x20, // $010: CALL $020
        0x1c, // $012: INC R4
        0x04, 0x10, // $013: JMP $010
    ]);
    firmware[0x20..0x22].copy_from_slice(&[0x1d, 0x83]); // $020: INC R5; RET
    boot(firmware, cartridge, Model::Odyssey2)
}

fn boot(
    firmware: Box<[u8; FIRMWARE_LEN]>,
    cartridge: Option<Cartridge>,
    model: Model,
) -> Odyssey2Session {
    Odyssey2Session::boot(
        Odyssey2Boot {
            model,
            firmware,
            characters: CharacterRom([0; CHARACTER_ROM_LEN]),
            voice: None,
            cartridge,
        },
        NonZeroU64::MIN,
    )
    .unwrap()
}

struct Sound(usize);

impl top_host_api::AudioSink for Sound {
    fn push(&mut self, batch: PcmBatch<'_>) {
        self.0 += batch.frames.len();
    }
}

struct NoEffects;

impl top_host_api::EffectSink for NoEffects {
    fn stage(&mut self, _: top_host_api::Effect) {}
}

/// Run and return the stop, if one came, and the number of sound frames.
fn run(session: &mut Odyssey2Session) -> (Option<StopReason>, usize) {
    let mut sound = Sound(0);
    let control = RunControl {
        video: true,
        audio: true,
        audio_never_needed: false,
        phase: top_host_api::ExecutionPhase::Retained,
    };
    let mut out = FrameOutputs {
        video: VideoOut::None,
        audio: &mut sound,
        effects: &mut NoEffects,
    };
    let stop = match session.run_frame(control, &mut out) {
        RunOutcome::FrameDone => None,
        RunOutcome::Stopped(stop) => Some(stop),
    };
    (stop, sound.0)
}

fn stop(session: &mut Odyssey2Session) -> StopReason {
    run(session).0.expect("a stop")
}

fn breakpoint(pc: u32) -> Rule {
    Rule {
        source: CPU,
        selector: RuleSelector::Instruction { pc },
    }
}

fn watch(space: Space, address: u64, kind: AccessKind) -> Rule {
    Rule {
        source: CPU,
        selector: RuleSelector::Access {
            space: AccessSpace::Architectural(space_id(space)),
            addresses: address..=address,
            kind,
            lanes: 1,
            phase: AccessPhase::Post,
            value: None,
            status: None,
            action: RuleAction::Stop,
        },
    }
}

fn pc(session: &Odyssey2Session) -> u16 {
    session.machine().cpu().registers().pc
}

/// R4 and R5 of the program.
fn counts(session: &Odyssey2Session) -> [u8; 2] {
    let ram = &session.machine().cpu().registers().ram;
    [ram[4], ram[5]]
}

#[test]
fn a_breakpoint_stops_before_the_instruction_each_time() {
    let mut session = session();
    let id = session.set_rule(breakpoint(0x012)).unwrap();
    for round in 0..3 {
        let reason = stop(&mut session);
        assert!(!reason.field_finalized);
        assert_eq!(reason.stops.len(), 1);
        assert_eq!(reason.stops[0].rule_id, id);
        assert_eq!(
            reason.stops[0].detail,
            StopDetail::Instruction { pc: 0x012 }
        );
        assert_eq!(reason.stops[0].location.as_ref().unwrap().pc, 0x012);
        assert_eq!(counts(&session), [round, round + 1]);
    }
    let status = session.rule_status(id).unwrap();
    assert_eq!([status.matches, status.actions], [3, 3]);
    assert_eq!(session.rule_hits().len(), 3);
}

#[test]
fn a_field_with_stops_equals_a_field_without() {
    let mut plain = session();
    let mut stopped = session();
    let id = stopped.set_rule(breakpoint(0x020)).unwrap();
    for _ in 0..5 {
        assert!(!stop(&mut stopped).field_finalized);
        assert!(Probe::field(&stopped).is_none());
    }
    stopped.clear_rule(id).unwrap();
    assert!(!stopped.armed());
    for _ in 0..2 {
        let (none, frames) = run(&mut plain);
        assert!(none.is_none());
        assert_eq!(run(&mut stopped), (None, frames));
        assert_eq!(plain.cut(), stopped.cut());
        assert_eq!(counts(&plain), counts(&stopped));
        assert_eq!(plain.digests, stopped.digests);
        let field = Probe::field(&stopped).unwrap();
        assert_eq!(field.codes, Probe::field(&plain).unwrap().codes);
    }
    assert!(plain.digests.is_some());
}

#[test]
fn a_watchpoint_reports_the_access_after_it() {
    let mut session = session();
    let rule = watch(Space::Internal, 4, AccessKind::Write);
    session.set_rule(rule).unwrap();
    for value in 1..4 {
        let reason = stop(&mut session);
        assert!(matches!(
            reason.stops[0].detail,
            StopDetail::Access { address: 4, kind: AccessKind::Write, value: Some(seen), .. }
                if seen == u64::from(value)
        ));
        assert_eq!(counts(&session)[0], value);
    }
}

#[test]
fn voice_reset_release_and_request_are_visible_at_guest_instruction_boundaries() {
    use top_core::odyssey2::VoiceModule;

    assert!(session().odyssey2_processor().unwrap().voice.is_none());
    let program = [
        0x23, 0xaf, 0x39, // select RAM, copy off
        0xb8, 0x85, 0x27, 0x90, // reset via MOVX
        0x23, 0x20, 0x90, // $07: release without sending a command
        0x90, // $0A: send phrase 5
        0x36, 0x0b, // $0B: wait for the speech processor
        0x04, 0x0d, // $0D: stop
    ];
    let mut firmware = Box::new([0; FIRMWARE_LEN]);
    firmware[..program.len()].copy_from_slice(&program);
    let mut fitted = Odyssey2Session::boot(
        Odyssey2Boot {
            model: Model::OdysseyBrazil,
            firmware,
            characters: CharacterRom([0; CHARACTER_ROM_LEN]),
            voice: Some(VoiceModule {
                internal: Box::new([0; 0x800]),
                rom: Box::new([0; 0x4000]),
            }),
            cartridge: None,
        },
        NonZeroU64::MIN,
    )
    .unwrap();
    // The first sample consumes the halt at $100A. Reading the panel
    // before then must leave both the stream and the pending command alone.
    for (at, reset, t0, address) in [
        (7, true, false, 0),
        (10, false, false, 0),
        (11, false, true, 0),
        (13, false, false, 0x100b),
    ] {
        let id = fitted.set_rule(breakpoint(at)).unwrap();
        assert_eq!(stop(&mut fitted).stops[0].rule_id, id);
        let before = fitted.state_hash().unwrap();
        let voice = fitted.odyssey2_processor().unwrap().voice.unwrap();
        assert_eq!((voice.reset, voice.t0), (reset, t0));
        assert_eq!((voice.address, voice.bit), (address, 0));
        assert_eq!(fitted.state_hash().unwrap(), before);
        fitted.clear_rule(id).unwrap();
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
                trigger: RuleTrigger::Pc(0x012),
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
    let step = |session: &mut Odyssey2Session, unit| {
        let id = session.step(unit).unwrap();
        let reason = stop(session);
        assert!(!reason.step_pending);
        assert_eq!(reason.stops.len(), 1);
        assert_eq!(reason.stops[0].rule_id, id);
        assert_eq!(reason.stops[0].detail, StopDetail::Step(unit));
        assert!(!session.armed());
        pc(session)
    };
    let into = StepUnit::Instruction { master: CPU };
    let over = StepUnit::Over { master: CPU };
    let out = StepUnit::Out { master: CPU };
    assert_eq!(step(&mut session, into), 0x010);
    assert_eq!(step(&mut session, over), 0x012);
    assert_eq!(counts(&session), [0, 1]);
    assert_eq!(step(&mut session, over), 0x013);
    assert_eq!(step(&mut session, into), 0x010);
    assert_eq!(step(&mut session, into), 0x020);
    assert_eq!(step(&mut session, out), 0x012);
    let to = StepUnit::RunTo {
        master: CPU,
        pc: 0x021,
    };
    assert_eq!(step(&mut session, to), 0x021);
    assert_eq!(counts(&session), [2, 3]);
}

#[test]
fn line_and_field_steps_end_on_the_raster() {
    let mut session = session();
    let mut line = session.beam().unwrap().line;
    for _ in 0..4 {
        session.step(StepUnit::Line).unwrap();
        assert!(!stop(&mut session).field_finalized);
        let beam = session.beam().unwrap();
        assert_eq!(beam.line, line + 1);
        line = beam.line;
    }
    let end = session.field_target().unwrap().target;
    session.step(StepUnit::Field).unwrap();
    let reason = stop(&mut session);
    assert!(reason.field_finalized);
    assert_eq!([reason.cut, session.cut()], [end; 2]);
    assert!(Probe::field(&session).is_some());
}

#[test]
fn a_step_without_a_goal_ends() {
    let mut session = session();
    let unit = StepUnit::RunTo {
        master: CPU,
        pc: 0x3ff,
    };
    session.step(unit).unwrap();
    for _ in 1..STEP_FIELDS {
        assert!(run(&mut session).0.is_none());
    }
    let reason = stop(&mut session);
    assert!(reason.field_finalized);
    assert!(matches!(
        reason.stops[0].detail,
        StopDetail::StepLimit {
            fields: STEP_FIELDS,
            ..
        }
    ));
    assert!(!session.armed());
}

#[test]
fn a_reset_keeps_the_rules_and_drops_the_open_field() {
    let mut session = session();
    let id = session.set_rule(breakpoint(0x012)).unwrap();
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
    assert_eq!(refuse(breakpoint(0x1000)), DebugError::InvalidTarget);
    let reads = watch(Space::Internal, 4, AccessKind::Read);
    assert_eq!(refuse(reads), DebugError::Unsupported);
    let outside = watch(Space::External, 0x80, AccessKind::Write);
    assert_eq!(refuse(outside), DebugError::InvalidTarget);
    let hidden = watch(Space::Stack, 0, AccessKind::Write);
    assert_eq!(refuse(hidden), DebugError::InvalidTarget);
    let mut before = watch(Space::Video, 0, AccessKind::Write);
    let RuleSelector::Access { phase, .. } = &mut before.selector else {
        unreachable!();
    };
    *phase = AccessPhase::Pre;
    assert_eq!(refuse(before), DebugError::Unsupported);
    assert_eq!(session.clear_rule(99), Err(DebugError::UnknownRule));
    assert!(!session.armed());
}

#[test]
fn both_memories_can_be_edited_and_read() {
    let mut session = session();
    for space in session.editable_spaces() {
        let end = session.memory_len(space).unwrap();
        session.edit_memory(space, end - 2, &[0xa5, 0x5a]).unwrap();
        let mut seen = [0; 2];
        session.peek(space, end - 2, &mut seen).unwrap();
        assert_eq!(seen, [0xa5, 0x5a]);
        assert_eq!(
            session.edit_memory(space, end - 1, &[0, 0]),
            Err(DebugError::InvalidTarget)
        );
        assert!(session.peek(space, end - 1, &mut seen).is_err());
    }
    let program = space_id(Space::Program);
    assert_eq!(
        session.edit_memory(program, 0, &[0]),
        Err(DebugError::Refused)
    );
}

#[test]
fn registers_change_between_two_instructions() {
    let mut session = session();
    session.set_rule(breakpoint(0x012)).unwrap();
    stop(&mut session);
    let poke = |name, value| RegisterPoke {
        master: CPU,
        name,
        value,
    };
    session
        .poke_registers(&[poke("A", 0x42), poke("R4", 7), poke("PC", 0x013)])
        .unwrap();
    let shown = session.registers(CPU).unwrap();
    let value = |name| shown.iter().find(|r| r.name == name).unwrap().value;
    assert_eq!(["A", "R4", "PC"].map(value), [0x42, 7, 0x013]);
    assert_eq!(
        session.poke_registers(&[poke("A", 0x100)]),
        Err(DebugError::InvalidTarget)
    );
    // The increment was skipped.
    stop(&mut session);
    assert_eq!(counts(&session)[0], 7);
}

#[test]
fn a_listing_follows_the_code() {
    let session = session();
    let rows = session.listing(CPU, 0x010, 3).unwrap();
    let addresses: Vec<_> = rows.iter().map(|row| row.pc).collect();
    assert_eq!(addresses, [0x010, 0x012, 0x013]);
    assert_eq!(rows[0].bytes, [0x14, 0x20]);
    for row in rows {
        let text = session.disassemble(CPU, row.pc, &row.bytes);
        assert_eq!(text.as_deref(), Some(row.text.as_str()));
    }
}

/// 4 KiB: bank 0 goes to bank 1 and bank 1 to bank 0, at the same addresses.
fn two_banks() -> Odyssey2Session {
    let mut dump = vec![0; 0x1000];
    for (bank, select) in dump.chunks_exact_mut(0x800).zip([0xfd, 0xfc]) {
        // $400: MOV A,#select; OUTL P1,A; JMP $400
        bank[..5].copy_from_slice(&[0x23, select, 0x39, 0x84, 0x00]);
    }
    let mut session = session_with(Some(Cartridge::from_dump(dump).unwrap()));
    let entry = RegisterPoke {
        master: CPU,
        name: "PC",
        value: 0x400,
    };
    session.poke_registers(&[entry]).unwrap();
    session
}

fn execute(space: AddressSpace, address: u64) -> Rule {
    Rule {
        source: CPU,
        selector: RuleSelector::Access {
            space: AccessSpace::Architectural(space),
            addresses: address..=address,
            kind: AccessKind::Execute,
            lanes: 0,
            phase: AccessPhase::Post,
            value: None,
            status: None,
            action: RuleAction::Stop,
        },
    }
}

#[test]
fn a_breakpoint_in_the_image_stops_in_its_bank_only() {
    let mut session = two_banks();
    let id = session.set_rule(execute(CARTRIDGE, 0x803)).unwrap();
    for _ in 0..3 {
        let reason = stop(&mut session);
        assert_eq!(reason.stops[0].rule_id, id);
        assert!(matches!(
            reason.stops[0].detail,
            StopDetail::Access {
                space: AccessSpace::Architectural(CARTRIDGE),
                address: 0x803,
                kind: AccessKind::Execute,
                ..
            }
        ));
        assert_eq!(pc(&session), 0x403);
        assert_eq!(session.machine().cartridge_bank(), 1);
        let shown = session.odyssey2_processor().unwrap().cartridge.unwrap();
        assert_eq!((shown.bank, shown.banks, shown.next), (1, 2, Some(0x803)));
        assert_eq!(
            session.odyssey2_bank_rule().unwrap(),
            execute(CARTRIDGE, 0x803)
        );
    }
    // The other bank uses the same address.
    session.clear_rule(id).unwrap();
    let program = execute(space_id(Space::Program), 0x403);
    session.set_rule(program).unwrap();
    let mut banks = [0; 4].map(|_: u8| {
        stop(&mut session);
        session.machine().cartridge_bank()
    });
    banks.sort_unstable();
    assert_eq!(banks, [0, 0, 1, 1]);
}

#[test]
fn a_bank_change_is_an_access() {
    let mut session = two_banks();
    let rule = watch(Space::Port, 0, AccessKind::Write);
    session.set_rule(rule).unwrap();
    for _ in 0..4 {
        let reason = stop(&mut session);
        let StopDetail::Access { value, .. } = reason.stops[0].detail else {
            panic!("{:?}", reason.stops[0].detail);
        };
        assert_eq!(value, Some(session.machine().cartridge_bank().into()));
    }
}

#[test]
fn the_image_is_a_space_of_a_cartridge_only() {
    let empty = session();
    assert_eq!(empty.memory_len(CARTRIDGE), None);
    assert!(empty.odyssey2_bank_rule().is_err());
    let mut session = session();
    assert!(session.set_rule(execute(CARTRIDGE, 0)).is_err());

    let mut session = two_banks();
    assert_eq!(session.memory_len(CARTRIDGE), Some(0x1000));
    let mut seen = [0; 2];
    session.peek(CARTRIDGE, 0x800, &mut seen).unwrap();
    assert_eq!(seen, [0x23, 0xfc]);
    assert!(session.peek(CARTRIDGE, 0xfff, &mut seen).is_err());
    assert_eq!(
        session.edit_memory(CARTRIDGE, 0, &[0]),
        Err(DebugError::Refused)
    );
    let outside = execute(CARTRIDGE, 0x1000);
    assert_eq!(session.set_rule(outside), Err(DebugError::InvalidTarget));
    let mut read = execute(CARTRIDGE, 0);
    let RuleSelector::Access { kind, .. } = &mut read.selector else {
        unreachable!();
    };
    *kind = AccessKind::Read;
    assert_eq!(session.set_rule(read), Err(DebugError::Unsupported));
}

/// Shows a sprite and the grid, and then writes a counter to the colour
/// register and to a sprite that is locked.
fn painter(model: Model) -> Odyssey2Session {
    let mut firmware = Box::new([0; FIRMWARE_LEN]);
    let mut code = vec![0x23, 0xb7, 0x39]; // MOV A,#$B7; OUTL P1,A
    for (register, value) in [
        (0x00, 100), // sprite 0: line, column, colour, first row
        (0x01, 60),
        (0x02, 0x08),
        (0x80, 0xff),
        (0xc2, 0x18), // two horizontal bars
        (0xe3, 0x3c), // four vertical bars
        (0xa0, 0x28), // objects and grid on
    ] {
        code.extend([0xb8, register, 0x23, value, 0x90]); // MOVX @R0,A
    }
    let [again, _] = u16::try_from(code.len()).unwrap().to_le_bytes();
    code.extend([
        0x1d, 0xfd, // INC R5; MOV A,R5
        0xb8, 0xa3, 0x90, // MOV R0,#$A3; MOVX @R0,A
        0xb8, 0x01, 0x90, // MOV R0,#$01; MOVX @R0,A
        0x04, again, // JMP
    ]);
    firmware[..code.len()].copy_from_slice(&code);
    boot(firmware, None, model)
}

#[test]
fn the_video_log_draws_the_same_picture() {
    for model in [Model::Odyssey2, Model::VideopacG7000] {
        draws_the_same_picture(model);
    }
}

fn draws_the_same_picture(model: Model) {
    let mut session = painter(model);
    assert!(session.odyssey2_video_log().is_none());
    session.set_odyssey2_video_log(true).unwrap();
    for _ in 0..3 {
        assert!(run(&mut session).0.is_none());
    }
    let log = session.debugger.log().unwrap();
    let replayed = log.colours(session.machine(), session.cut());
    // The replay starts and ends where the field does.
    let codes = Probe::field(&session).unwrap().codes;
    assert_eq!(replayed.len(), codes.len());
    assert!(replayed.len() > 100_000);
    let blank = PixelCode::SOURCE_BLANK;
    for (&(line, half_dot, colour), code) in replayed.iter().zip(codes) {
        // Port 1 leaves the luminance line off.
        let shown = Some(code.0)
            .filter(|&code| code & blank == 0)
            .map(|code| code & 0xf);
        assert_eq!(
            colour.map(u32::from),
            shown,
            "line {line}, half dot {half_dot}"
        );
    }

    let view = session.odyssey2_video_log().unwrap();
    let cells = usize::from(view.columns) * usize::from(view.lines);
    assert_eq!(view.classes.len(), cells);
    for class in [0x01, 0x10, 0x20] {
        assert!(view.classes.iter().any(|bits| bits & class != 0), "{class}");
    }
    assert!(view.classes.iter().all(|bits| bits & 0xce == 0));
    assert!(!view.writes.is_empty());
    assert!(view.writes.iter().all(|write| match write.register {
        0xa3 => !write.ignored,
        register => register == 0x01 && write.ignored,
    }));
    // The background changes exactly where a write is said to show first.
    let class = |line: u16, half_dot: u16| {
        let index = usize::from(line) * usize::from(view.columns) + usize::from(half_dot);
        view.classes[index]
    };
    let mut changes = 0;
    for pair in replayed.windows(2) {
        let [(line, before, Some(old)), (next, half_dot, Some(new))] = *pair else {
            continue;
        };
        if line == next && old != new && class(line, before) | class(line, half_dot) == 0 {
            changes += 1;
            assert!(
                view.writes.iter().any(|write| {
                    (write.register, write.line, write.half_dot) == (0xa3, line, half_dot)
                }),
                "line {line}, half dot {half_dot}"
            );
        }
    }
    assert!(changes > 10, "{changes}");
    session.set_odyssey2_video_log(false).unwrap();
    assert!(session.odyssey2_video_log().is_none());
}

#[test]
fn the_video_log_does_not_depend_on_stops_and_changes_nothing() {
    let mut plain = painter(Model::Odyssey2);
    let mut logged = painter(Model::Odyssey2);
    let mut stopped = painter(Model::Odyssey2);
    logged.set_odyssey2_video_log(true).unwrap();
    stopped.set_odyssey2_video_log(true).unwrap();
    let rule = watch(Space::Video, 0xa3, AccessKind::Write);
    let id = stopped.set_rule(rule).unwrap();
    for _ in 0..4 {
        assert!(!stop(&mut stopped).field_finalized);
    }
    stopped.clear_rule(id).unwrap();
    for _ in 0..2 {
        for session in [&mut plain, &mut logged, &mut stopped] {
            assert!(run(session).0.is_none());
        }
        assert_eq!(plain.digests, logged.digests);
        assert_eq!(plain.digests, stopped.digests);
        assert_eq!(logged.odyssey2_video_log(), stopped.odyssey2_video_log());
    }
    // The log goes on after the last rule is gone, and a reset empties it.
    stopped.reset(ResetKind::PowerOn).unwrap();
    assert!(stopped.odyssey2_video_log().unwrap().writes.is_empty());
    run(&mut stopped);
    assert!(!stopped.odyssey2_video_log().unwrap().writes.is_empty());
}
