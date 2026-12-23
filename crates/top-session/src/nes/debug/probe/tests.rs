// SPDX-License-Identifier: MPL-2.0
use alloc::vec;
use core::num::NonZeroU64;

use top_core::nes::NesConfig;
use top_host_api::{
    AccessFilter, AudioSink, CoreSession, Effect, EffectSink, ExecutionPhase, FrameOutputs,
    PcmBatch, RunControl, RunOutcome as HostOutcome, StateContext, StopReason, VideoOut,
};

use super::*;

const WRAM: AddressSpace = space_id(NesMemory::Wram);
const PRG_ROM: AddressSpace = space_id(NesMemory::PrgRom);

/// Counts sound frames.
struct Sound(usize);

impl AudioSink for Sound {
    fn push(&mut self, batch: PcmBatch<'_>) {
        self.0 += batch.frames.len();
    }
}

struct NoEffects;

impl EffectSink for NoEffects {
    fn stage(&mut self, _: Effect) {}
}

/// `$C000`: `LDA #$42`, `STA $07`, `JSR $C00A`, `JMP $C007`.
/// `$C00A`: `INC $08`, `LDA $07`, `RTS`.
fn session() -> NesSession {
    boot(&[
        0xa9, 0x42, 0x85, 0x07, 0x20, 0x0a, 0xc0, 0x4c, 0x07, 0xc0, 0xe6, 0x08, 0xa5, 0x07, 0x60,
    ])
}

fn boot(code: &[u8]) -> NesSession {
    let mut rom = vec![0xea; 16 + 0x4000 + 0x2000];
    rom[..16].fill(0);
    rom[..4].copy_from_slice(b"NES\x1a");
    rom[4] = 1;
    rom[5] = 1;
    rom[16..16 + code.len()].copy_from_slice(code);
    rom[16 + 0x3ffa..16 + 0x4000].copy_from_slice(&[0, 0xc0, 0, 0xc0, 0, 0xc0]);
    NesSession::boot(NesConfig::ntsc(), &rom, NonZeroU64::MIN).unwrap()
}

/// Run once the way the runtime does. Returns the stop and the sound length.
fn run(session: &mut NesSession) -> (Option<StopReason>, usize) {
    let mut sound = Sound(0);
    let mut outputs = FrameOutputs {
        video: VideoOut::None,
        audio: &mut sound,
        effects: &mut NoEffects,
    };
    let outcome = CoreSession::run_frame(
        session,
        RunControl {
            video: true,
            audio: true,
            audio_never_needed: false,
            phase: ExecutionPhase::Retained,
        },
        &mut outputs,
    );
    let reason = match outcome {
        HostOutcome::FrameDone => None,
        HostOutcome::Stopped(reason) => Some(reason),
    };
    (reason, sound.0)
}

fn stop(session: &mut NesSession) -> DebugStop {
    let (reason, sound) = run(session);
    let reason = reason.unwrap();
    assert!(!reason.field_finalized);
    assert_eq!(sound, 0);
    assert_eq!(reason.stops.len(), 1);
    reason.stops.into_iter().next().unwrap()
}

fn step(session: &mut NesSession, unit: StepUnit) -> u32 {
    let id = Probe::step(session, unit).unwrap();
    let stop = stop(session);
    assert_eq!(stop.rule_id, id);
    assert!(!session.step_armed());
    stop.location.unwrap().pc
}

fn breakpoint(pc: u32) -> Rule {
    Rule {
        source: CPU,
        selector: RuleSelector::Instruction { pc },
    }
}

fn watch(space: AddressSpace, address: u64, kind: AccessKind, options: RuleOptions) -> Rule {
    Rule {
        source: CPU,
        selector: RuleSelector::ConditionalAccess {
            access: AccessFilter {
                space: AccessSpace::Architectural(space),
                addresses: address..=address,
                kind,
                lanes: 1,
                phase: AccessPhase::Post,
                value: None,
                status: None,
            },
            options,
        },
    }
}

#[test]
fn steps_follow_a_call_over_out_and_to_an_address() {
    let mut nes = session();
    assert!(nes.caps().probe);
    assert!(nes.probe().is_some());
    let one = StepUnit::Instruction { master: CPU };
    assert_eq!(
        step(
            &mut nes,
            StepUnit::RunTo {
                master: CPU,
                pc: 0xc004
            }
        ),
        0xc004
    );
    assert_eq!(step(&mut nes, one), 0xc00a);
    assert_eq!(step(&mut nes, StepUnit::Out { master: CPU }), 0xc007);

    let mut nes = session();
    step(
        &mut nes,
        StepUnit::RunTo {
            master: CPU,
            pc: 0xc004,
        },
    );
    assert_eq!(step(&mut nes, StepUnit::Over { master: CPU }), 0xc007);
    assert_eq!(nes.system().peek_cpu(8), 1);
}

#[test]
fn a_breakpoint_stops_once_and_keeps_the_timeline() {
    let mut plain = session();
    let (reason, field_sound) = run(&mut plain);
    assert!(reason.is_none());
    assert!(field_sound > 0);

    let mut nes = session();
    let id = nes.set_rule(breakpoint(0xc00a)).unwrap();
    assert!(Probe::armed(&nes));
    let hit = stop(&mut nes);
    assert_eq!(hit.rule_id, id);
    assert_eq!(hit.detail, StopDetail::Instruction { pc: 0xc00a });
    assert_eq!(hit.location.unwrap().pc, 0xc00a);
    // The rest of the field delivers its whole sound and picture once.
    let (reason, sound) = run(&mut nes);
    assert!(reason.is_none());
    assert_eq!(sound, field_sound);
    assert_eq!(nes.state_hash().unwrap(), plain.state_hash().unwrap());
    assert_eq!(nes.rule_status(id).unwrap().actions, 1);
}

#[test]
fn watches_report_data_and_the_instruction_that_made_the_access() {
    let mut nes = session();
    let write = nes
        .set_rule(watch(BUS, 7, AccessKind::Write, RuleOptions::default()))
        .unwrap();
    let hit = stop(&mut nes);
    assert_eq!(hit.rule_id, write);
    assert!(matches!(
        hit.detail,
        StopDetail::Access {
            address: 7,
            kind: AccessKind::Write,
            value: Some(0x42),
            ..
        }
    ));
    assert_eq!(hit.location.unwrap().pc, 0xc002);
    nes.clear_rule(write).unwrap();

    let read = nes
        .set_rule(watch(WRAM, 7, AccessKind::Read, RuleOptions::default()))
        .unwrap();
    let hit = stop(&mut nes);
    assert_eq!(hit.rule_id, read);
    assert_eq!(hit.location.unwrap().pc, 0xc00c);
    // Fetching the program is not a data read.
    let fetch = watch(BUS, 0xc007, AccessKind::Read, RuleOptions::default());
    let fetch = nes.replace_rule(read, fetch).unwrap();
    assert!(run(&mut nes).0.is_none());
    assert_eq!(nes.rule_status(fetch).unwrap().matches, 0);
    assert_eq!(nes.rule_status(read), None);
}

#[test]
fn marks_count_without_a_stop_and_once_disables() {
    let mut nes = session();
    let options = RuleOptions {
        condition: Some("a == $42".into()),
        action: RuleAction::Mark,
        ..RuleOptions::default()
    };
    let mark = nes
        .set_rule(watch(BUS, 7, AccessKind::Write, options))
        .unwrap();
    let once = nes
        .set_rule(watch(
            BUS,
            8,
            AccessKind::Write,
            RuleOptions {
                action: RuleAction::Mark,
                once: true,
                ..RuleOptions::default()
            },
        ))
        .unwrap();
    assert!(run(&mut nes).0.is_none());
    assert_eq!(nes.rule_status(mark).unwrap().actions, 1);
    assert!(nes.rule_status(once).unwrap().disabled);
    assert_eq!(nes.rule_hits().len(), 2);
    assert_eq!(nes.rules().len(), 2);
}

#[test]
fn a_condition_that_cannot_be_evaluated_disables_the_rule() {
    let mut nes = session();
    let start = nes.save_bytes(StateContext::SameBinary).unwrap();
    let failing = nes
        .set_rule(Rule {
            source: CPU,
            selector: RuleSelector::Conditional {
                trigger: RuleTrigger::Pc(0xc007),
                options: RuleOptions {
                    condition: Some("a / 0 == 0".into()),
                    ..RuleOptions::default()
                },
            },
        })
        .unwrap();
    // The loop meets the address again, but the rule fails only once.
    for _ in 0..2 {
        assert!(run(&mut nes).0.is_none());
        let status = nes.rule_status(failing).unwrap();
        assert!(status.disabled);
        assert_eq!((status.unavailable, status.matches), (1, 0));
        assert!(matches!(
            status.last.unwrap().category,
            RuleHitCategory::Unavailable {
                reason: "division by zero",
                ..
            }
        ));
        assert_eq!(nes.rule_hits().len(), 1);
        assert_eq!(nes.rules().len(), 1);
        assert!(!Probe::armed(&nes));
    }
    // A loaded state keeps the rule and starts its history again.
    nes.load_bytes(StateContext::SameBinary, &start).unwrap();
    assert!(Probe::armed(&nes));
    assert!(nes.rule_hits().is_empty());
    assert!(run(&mut nes).0.is_none());
    assert_eq!(nes.rule_status(failing).unwrap().unavailable, 1);
}

#[test]
fn invalid_rules_leave_the_session_in_plain_play() {
    let mut nes = session();
    let bad = RuleOptions {
        condition: Some("a ==".into()),
        ..RuleOptions::default()
    };
    assert!(matches!(
        nes.set_rule(watch(BUS, 7, AccessKind::Write, bad)),
        Err(DebugError::InvalidCondition { .. })
    ));
    assert_eq!(
        nes.set_rule(breakpoint(0x1_0000)),
        Err(DebugError::InvalidTarget)
    );
    assert_eq!(
        Probe::clear_rule(&mut nes, 99),
        Err(DebugError::UnknownRule)
    );
    assert!(nes.debugger.is_none());
}

#[test]
fn trace_and_coverage_name_what_ran() {
    let mut nes = session();
    let config = TraceConfig {
        capture_registers: true,
        ..TraceConfig::for_cpus(nes.trace_cpus())
    };
    nes.set_trace_logging(Some(config)).unwrap();
    nes.set_cdl_logging(Some(CdlConfig {
        cpus: nes.trace_cpus(),
    }))
    .unwrap();
    assert!(run(&mut nes).0.is_none());
    let log = nes.trace_log().unwrap();
    assert_eq!(log.config, Some(config));
    assert!(!log.entries.is_empty());
    assert!(log.entries.iter().all(|row| row.source == CPU));
    let row = &log.entries[0];
    let bytes = row.instruction_bytes();
    assert!(nes.disassemble(CPU, row.pc, bytes).is_some());

    assert_eq!(
        nes.cdl_read(PRG_ROM, 0, 3).unwrap(),
        [CdlFlags::CODE, CdlFlags::OPERAND, CdlFlags::CODE]
    );
    assert_eq!(
        nes.cdl_read(WRAM, 7, 1).unwrap(),
        [CdlFlags::DATA_WRITE | CdlFlags::DATA_READ]
    );
    // A new timeline is a new epoch, and clearing is another.
    let epoch = nes.cdl_summary().unwrap().epoch;
    nes.clear_cdl().unwrap();
    assert!(nes.cdl_summary().unwrap().epoch > epoch);
    assert_eq!(nes.cdl_read(PRG_ROM, 0, 1).unwrap(), [CdlFlags::NONE]);
}

#[test]
fn writes_need_an_instruction_boundary_and_leave_nothing_attached() {
    let mut nes = session();
    step(&mut nes, StepUnit::Instruction { master: CPU });
    let at = nes.cut();
    assert_eq!(
        Probe::write(&mut nes, BUS, 9, 0, 0x55, at),
        Err(DebugError::InvalidTarget)
    );
    Probe::write(&mut nes, BUS, 0x0809, 1, 0x55, at).unwrap();
    assert!(nes.debugger.is_none());
    let mut byte = [0];
    Probe::peek(&nes, WRAM, 9, &mut byte).unwrap();
    assert_eq!(byte, [0x55]);
    assert_eq!(nes.edit_memory(PRG_ROM, 0, &[0]), Err(DebugError::Refused));
    // INC writes twice, so a watch on the first write stops inside it.
    let id = nes
        .set_rule(watch(BUS, 8, AccessKind::Write, RuleOptions::default()))
        .unwrap();
    assert_eq!(stop(&mut nes).location.unwrap().pc, 0xc00a);
    assert!(matches!(
        nes.edit_memory(WRAM, 9, &[1]),
        Err(DebugError::RefusedBecause(_))
    ));
    nes.clear_rule(id).unwrap();
    assert!(nes.debugger.is_none());
    assert!(run(&mut nes).0.is_none());
    assert!(!Probe::armed(&nes));
}

#[test]
fn letting_go_restores_prediction_and_never_reuses_an_id() {
    let mut nes = session();
    nes.set_run_ahead(1).unwrap();
    let first = nes.set_rule(breakpoint(0xc00a)).unwrap();
    assert_eq!(nes.run_ahead, None);
    nes.clear_rule(first).unwrap();
    assert!(nes.debugger.is_none());
    assert_eq!(nes.run_ahead.map(core::num::NonZeroU8::get), Some(1));
    let second = nes.set_rule(breakpoint(0xc00a)).unwrap();
    assert!(second > first);
}

#[test]
fn views_read_the_live_machine() {
    let mut nes = session();
    step(
        &mut nes,
        StepUnit::RunTo {
            master: CPU,
            pc: 0xc004,
        },
    );
    let registers = Probe::registers(&nes, CPU).unwrap();
    assert_eq!((registers[0].name, registers[0].value), ("PC", 0xc004));
    assert_eq!((registers[1].name, registers[1].value), ("A", 0x42));
    let rows = nes.listing(CPU, 0xc004, 2).unwrap();
    assert_eq!(rows[0].bytes, [0x20, 0x0a, 0xc0]);
    assert_eq!(rows[1].pc, 0xc007);
    assert_eq!(nes.evaluate_address(BUS, "pc + 3"), Ok(0xc007));
    assert_eq!(
        Probe::registers(&nes, SourceId(1)),
        Err(DebugError::InvalidTarget)
    );
}

#[test]
fn refused_writes_keep_prediction() {
    let mut nes = session();
    step(&mut nes, StepUnit::Instruction { master: CPU });
    nes.release_idle();
    nes.set_run_ahead(1).unwrap();
    for bytes in [&[0][..], &[]] {
        assert_eq!(nes.edit_memory(PRG_ROM, 0, bytes), Err(DebugError::Refused));
    }
    assert_eq!(nes.edit_memory(BUS, 0x2000, &[0]), Err(DebugError::Refused));
    assert!(nes.debugger.is_none());
    assert_eq!(nes.run_ahead.map(core::num::NonZeroU8::get), Some(1));
}

#[test]
fn a_rule_that_acts_once_ignores_later_matches_at_the_same_cut() {
    let mut point = Point {
        rule: breakpoint(0xc000),
        action: RuleAction::Stop,
        every: None,
        once: true,
        status: RuleStatus::default(),
    };
    let at = Time::nes(5);
    assert!(point.act(1, at).is_some());
    assert!(point.act(1, at).is_none());
    assert_eq!((point.status.matches, point.status.actions), (1, 1));
}

#[test]
fn step_out_follows_a_stack_pointer_that_wraps() {
    // LDX #$00; TXS; JSR $C009; JMP $C006; RTS.
    let mut nes = boot(&[0xa2, 0x00, 0x9a, 0x20, 0x09, 0xc0, 0x4c, 0x06, 0xc0, 0x60]);
    step(
        &mut nes,
        StepUnit::RunTo {
            master: CPU,
            pc: 0xc009,
        },
    );
    assert_eq!(step(&mut nes, StepUnit::Out { master: CPU }), 0xc006);
}
