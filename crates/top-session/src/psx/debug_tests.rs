// SPDX-License-Identifier: MPL-2.0
//! Deterministic, media-free tests for the `PlayStation` debugger session and
//! `PsxProbeExt` register, memory and sector views and rewindable traces.

use alloc::{boxed::Box, vec, vec::Vec};
use core::num::NonZeroU64;

use top_core::psx::{ConsoleProfile, ConsoleRegion, DiscSet, MainBoard};
use top_host_api::{
    CoreSession, ExecutionPhase, FrameOutputs, PcmBatch, ResetKind, RunControl, RunOutcome,
    StateContext, VideoOut,
};

use super::*;

#[path = "cheat_tests.rs"]
mod cheats;
#[path = "homebrew_tests.rs"]
mod homebrew;

const FIRMWARE_LEN: usize = 0x8_0000;
const NTSC: ConsoleProfile = ConsoleProfile::new(MainBoard::Pu18, ConsoleRegion::NorthAmerica);

/// Addresses inside our synthetic firmware program (`0xbfc0_0000` base).
const BASE: u32 = 0xbfc0_0000;
/// Main loop entry: `JAL routine` (with delay slot incrementing `t2`).
const CALL: u32 = BASE + 0x1c;
/// Byte store after routine return: `SB t2, 1(t0)`.
const BYTE_STORE: u32 = BASE + 0x24;
/// Partial word store: `SWL t2, 1(t0)`.
const PARTIAL_STORE: u32 = BASE + 0x28;
/// Word load: `LW t3, 0(t0)`.
const WORD_LOAD: u32 = BASE + 0x2c;
/// `SYSCALL` trap instruction.
const SYSCALL: u32 = BASE + 0x30;
/// Loop-back branch: `B CALL`.
const BRANCH: u32 = BASE + 0x34;
/// Called subroutine: `SW t2, 4(t0); JR ra; NOP`.
const ROUTINE: u32 = BASE + 0x40;
/// ROM general exception vector (`BEV = 1`).
const HANDLER: u32 = BASE + 0x180;

/// Retail RAM-size initialization (`0x1f80_1060 = 0x0b88`, 5 words).
const INIT_RAM: [u32; 5] = [
    0x3c08_1f80, // $00: LUI t0, 0x1f80
    0x3508_1060, // $04: ORI t0, t0, 0x1060
    0x3c09_0000, // $08: LUI t1, 0x0000
    0x3529_0b88, // $0C: ORI t1, t1, 0x0b88
    0xad09_0000, // $10: SW t1, 0(t0)
];

const LOOP_WORDS: [u32; 14] = [
    0x3c08_8000, // $14: LUI t0, 0x8000
    0x3508_1000, // $18: ORI t0, t0, 0x1000
    0x0ff0_0010, // $1C: JAL 0xbfc0_0040
    0x254a_0001, // $20: ADDIU t2, t2, 1 (delay slot)
    0xa10a_0001, // $24: SB t2, 1(t0)
    0xa90a_0001, // $28: SWL t2, 1(t0)
    0x8d0b_0000, // $2C: LW t3, 0(t0)
    0x0000_000c, // $30: SYSCALL
    0x1000_fff9, // $34: BEQ zero, zero, -7 (to $1C)
    0x0000_0000, // $38: NOP
    0x0000_0000, // $3C: NOP
    0xad0a_0004, // $40: SW t2, 4(t0)
    0x03e0_0008, // $44: JR ra
    0x0000_0000, // $48: NOP
];

const RETURN_WORDS: [u32; 5] = [
    0x401a_7000, // $180: MFC0 k0, epc
    0x0000_0000, // $184: NOP
    0x275a_0004, // $188: ADDIU k0, k0, 4
    0x0340_0008, // $18C: JR k0
    0x4200_0010, // $190: RFE
];

fn encode_firmware(words: &[u32], handler_words: &[u32]) -> Box<[u8]> {
    let mut image = vec![0u8; FIRMWARE_LEN];
    for (chunk, &word) in image.chunks_exact_mut(4).zip(words) {
        chunk.copy_from_slice(&word.to_le_bytes());
    }
    let handler_offset = 0x180usize;
    for (chunk, &word) in image[handler_offset..]
        .chunks_exact_mut(4)
        .zip(handler_words)
    {
        chunk.copy_from_slice(&word.to_le_bytes());
    }
    image.into()
}

/// Standard loop program: initializes RAM size, then runs `LOOP_WORDS` with
/// `RETURN_WORDS` at the ROM exception vector.
fn loop_firmware() -> Box<[u8]> {
    let mut words = INIT_RAM.to_vec();
    words.extend(LOOP_WORDS);
    encode_firmware(&words, &RETURN_WORDS)
}

fn boot(firmware: Box<[u8]>) -> PsxSession {
    PsxSession::boot(
        NTSC,
        firmware,
        DiscSet::default(),
        [None; 2],
        NonZeroU64::MIN,
    )
    .unwrap()
}

fn loop_session() -> PsxSession {
    boot(loop_firmware())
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

fn run_with_phase(session: &mut PsxSession, phase: ExecutionPhase) -> (Option<StopReason>, usize) {
    let mut sound = Sound(0);
    let control = RunControl {
        video: true,
        audio: true,
        audio_never_needed: false,
        phase,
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

fn run(session: &mut PsxSession) -> (Option<StopReason>, usize) {
    run_with_phase(session, ExecutionPhase::Retained)
}

fn stop(session: &mut PsxSession) -> StopReason {
    run(session).0.expect("expected debugger stop")
}

fn do_step(session: &mut PsxSession, unit: StepUnit) -> StopReason {
    let id = session.step(unit).unwrap();
    let reason = stop(session);
    assert!(!reason.step_pending);
    assert_eq!(reason.stops.len(), 1);
    assert_eq!(reason.stops[0].rule_id, id);
    assert_eq!(reason.stops[0].detail, StopDetail::Step(unit));
    assert!(!session.armed());
    reason
}

fn breakpoint(pc: u32) -> Rule {
    Rule {
        source: CPU,
        selector: RuleSelector::Instruction { pc },
    }
}

fn bus_filter(addresses: RangeInclusive<u64>, kind: AccessKind) -> AccessFilter {
    AccessFilter {
        space: AccessSpace::Architectural(BUS),
        addresses,
        kind,
        lanes: 0,
        phase: AccessPhase::Post,
        value: None,
        status: None,
    }
}

fn watch(access: AccessFilter) -> Rule {
    Rule {
        source: CPU,
        selector: RuleSelector::ConditionalAccess {
            access,
            options: RuleOptions::default(),
        },
    }
}

fn t2(session: &PsxSession) -> u32 {
    session.machine().cpu().registers()[10]
}

fn pc(session: &PsxSession) -> u32 {
    session.machine().cpu().pc()
}

#[test]
fn probe_is_advertised_and_reaches_psx_extension() {
    let mut session = loop_session();
    assert!(session.caps().probe);
    let probe = session.probe().expect("PSX session exposes Probe");
    assert_eq!(probe.cpus().len(), 1);
    assert_eq!(probe.cpus()[0].name, "R3000A");
    assert_eq!(probe.cpus()[0].address_digits, 8);
    assert!(probe.supports_navigation(CPU));
    assert!(!probe.supports_navigation(SourceId(1)));
    assert!(probe.steps_fields());
    assert!(probe.psx_ext().is_some());
    assert!(probe.psx_ext_mut().is_some());
    assert_eq!(probe.trace_cpus(), R3000_TRACE);
    assert_eq!(probe.trace_cpu_choices(), vec![(R3000_TRACE, "R3000A")]);
}

#[test]
fn breakpoints_match_across_segments_and_stop_before_execution() {
    let mut session = loop_session();
    // Install breakpoint using KUSEG firmware alias `0x1fc0_0040`; CPU executes
    // through KSEG1 `0xbfc0_0040`.
    let id = session.set_rule(breakpoint(0x1fc0_0040)).unwrap();
    assert!(session.armed());
    for round in 1..=3u32 {
        let reason = stop(&mut session);
        assert!(!reason.field_finalized);
        assert_eq!(reason.stops.len(), 1);
        assert_eq!(reason.stops[0].rule_id, id);
        assert_eq!(
            reason.stops[0].detail,
            StopDetail::Instruction { pc: ROUTINE }
        );
        let location = reason.stops[0].location.as_ref().unwrap();
        assert_eq!(location.pc, ROUTINE);
        assert!(location.complete);
        assert_eq!(location.bytes, LOOP_WORDS[11].to_le_bytes());
        assert_eq!(pc(&session), ROUTINE);
        assert_eq!(t2(&session), round);
    }
    let status = session.rule_status(id).unwrap();
    assert_eq!(
        (status.matches, status.actions, status.disabled),
        (3, 3, false)
    );
    assert_eq!(session.rule_hits().len(), 3);

    // Replace with a one-shot breakpoint at `BYTE_STORE` via KSEG0 alias.
    let once_rule = Rule {
        source: CPU,
        selector: RuleSelector::Conditional {
            trigger: RuleTrigger::Pc(0x9fc0_0024),
            options: RuleOptions {
                once: true,
                ..RuleOptions::default()
            },
        },
    };
    let once_id = session.replace_rule(id, once_rule).unwrap();
    assert_eq!(session.rules().len(), 1);
    let reason = stop(&mut session);
    assert_eq!(reason.stops[0].rule_id, once_id);
    assert_eq!(pc(&session), BYTE_STORE);
    assert!(session.rule_status(once_id).unwrap().disabled);
    assert!(!session.armed());

    // Continuing finishes the field without triggering the disabled rule again.
    let (none, frames) = run(&mut session);
    assert!(none.is_none());
    assert!(frames > 0);
}

#[test]
fn a_field_with_mid_field_stops_matches_an_uninterrupted_field() {
    // Program draws a visible red line in VRAM, enables display, then loops.
    const GP0: u32 = 0x1f80_1810;
    const GP1: u32 = 0x1f80_1814;
    let stores: &[(u32, u32)] = &[
        (0x1f80_1060, 0x0b88),
        (GP0, 0x0200_00f8),
        (GP0, 0x0000_0000),
        (GP0, 0x0001_0140),
        (GP1, 0x06c6_0260),
        (GP1, 0x0704_0010),
        (GP1, 0x0800_0001),
        (GP1, 0x0300_0000),
    ];
    let mut code = Vec::new();
    for &(addr, val) in stores {
        code.push(0x3c08_0000 | (addr >> 16));
        code.push(0x3508_0000 | (addr & 0xffff));
        code.push(0x3c09_0000 | (val >> 16));
        code.push(0x3529_0000 | (val & 0xffff));
        code.push(0xad09_0000);
    }
    let loop_pc = BASE + u32::try_from(code.len()).unwrap() * 4;
    code.extend([
        0x254a_0001, // ADDIU t2, t2, 1
        0x1000_fffe, // B loop_pc
        0x0000_0000, // NOP
    ]);
    let fw = encode_firmware(&code, &[]);
    let mut plain = boot(fw.clone());
    let mut debugged = boot(fw);

    // Run field 0 cleanly on both so display setup settles, then interrupt field 1.
    assert!(run(&mut plain).0.is_none());
    assert!(run(&mut debugged).0.is_none());

    let bp = debugged.set_rule(breakpoint(loop_pc)).unwrap();
    for _ in 0..4 {
        let reason = stop(&mut debugged);
        assert!(!reason.field_finalized);
        assert!(debugged.partial.is_some());
    }
    debugged.clear_rule(bp).unwrap();
    debugged.step(StepUnit::Line).unwrap();
    let line_stop = stop(&mut debugged);
    assert!(!line_stop.field_finalized);
    assert!(!debugged.armed());

    for _ in 0..2 {
        let (plain_stop, plain_frames) = run(&mut plain);
        let (debugged_stop, debugged_frames) = run(&mut debugged);
        assert!(plain_stop.is_none());
        assert!(debugged_stop.is_none());
        assert_eq!(plain_frames, debugged_frames);
        assert_eq!(plain.cut(), debugged.cut());
        assert_eq!(t2(&plain), t2(&debugged));
        assert_eq!(plain.digests(), debugged.digests());
        assert!(plain.digests().is_some());
        let plain_pic = plain.retained_picture().unwrap();
        let debugged_pic = debugged.retained_picture().unwrap();
        assert_eq!(plain_pic.width, debugged_pic.width);
        assert_eq!(plain_pic.height, debugged_pic.height);
        assert_eq!(plain_pic.field, debugged_pic.field);
        assert_eq!(plain_pic.pixels, debugged_pic.pixels);
    }
}

#[test]
fn watchpoints_match_across_segments_ram_mirrors_widths_and_storage_spaces() {
    let mut session = loop_session();

    // Routine executes `SW t2, 4(t0)` at `0x8000_1004` (KSEG0).
    // Watch via KSEG1 mirror `0xa040_1004` with value filter `2`.
    let mut mirror_write = bus_filter(0xa040_1004..=0xa040_1004, AccessKind::Write);
    mirror_write.value = Some(2);
    let id = session.set_rule(watch(mirror_write)).unwrap();
    let reason = stop(&mut session);
    assert_eq!(reason.stops[0].rule_id, id);
    assert!(matches!(
        reason.stops[0].detail,
        StopDetail::Access {
            space: AccessSpace::Architectural(BUS),
            address: 0x8000_1004,
            kind: AccessKind::Write,
            lanes: 0x0f,
            phase: AccessPhase::Post,
            value: Some(2),
            status: None,
        }
    ));
    assert_eq!(pc(&session), ROUTINE + 4);
    session.clear_rule(id).unwrap();

    // Watch `SB t2, 1(t0)` via the physical `RAM` space and lane bit 1 (`0x02`).
    let ram_write = AccessFilter {
        space: AccessSpace::Architectural(RAM),
        addresses: 0x1001..=0x1001,
        kind: AccessKind::Write,
        lanes: 0x02,
        phase: AccessPhase::Post,
        value: None,
        status: None,
    };
    let byte_id = session.set_rule(watch(ram_write)).unwrap();
    let reason = stop(&mut session);
    assert_eq!(reason.stops[0].rule_id, byte_id);
    assert!(matches!(
        reason.stops[0].detail,
        StopDetail::Access {
            space: AccessSpace::Architectural(RAM),
            address: 0x1001,
            kind: AccessKind::Write,
            lanes: 0x02,
            ..
        }
    ));
    assert_eq!(pc(&session), PARTIAL_STORE);
    session.clear_rule(byte_id).unwrap();

    // Watch `SWL t2, 1(t0)` byte 0 write at `0x8000_1000` (lane 0).
    let mut swl_filter = bus_filter(0x8000_1000..=0x8000_1000, AccessKind::Write);
    swl_filter.lanes = 0x01;
    let swl_id = session.set_rule(watch(swl_filter)).unwrap();
    let reason = stop(&mut session);
    assert_eq!(reason.stops[0].rule_id, swl_id);
    assert_eq!(pc(&session), WORD_LOAD);
    session.clear_rule(swl_id).unwrap();

    // Watch `LW t3, 0(t0)` read via KUSEG alias `0x0000_1000..=0x0000_1003`.
    let word_read = bus_filter(0x0000_1000..=0x0000_1003, AccessKind::Read);
    let read_id = session.set_rule(watch(word_read)).unwrap();
    let reason = stop(&mut session);
    assert_eq!(reason.stops[0].rule_id, read_id);
    assert!(matches!(
        reason.stops[0].detail,
        StopDetail::Access {
            kind: AccessKind::Read,
            address: 0x8000_1000,
            lanes: 0x0f,
            ..
        }
    ));
    assert_eq!(pc(&session), SYSCALL);
    session.clear_rule(read_id).unwrap();

    // Mirror-wrapping range `0x801f_fffe..=0x8020_0001` covers RAM offset 0 and 0x1f_ffff.
    assert!(bus_range_covers(0x801f_fffe, 0x8020_0001, 0x0000_0000));
    assert!(bus_range_covers(0x801f_fffe, 0x8020_0001, 0x0000_0001));
    assert!(bus_range_covers(0x801f_fffe, 0x8020_0001, 0x001f_fffe));
    assert!(bus_range_covers(0x801f_fffe, 0x8020_0001, 0x001f_ffff));
    assert!(!bus_range_covers(0x801f_fffe, 0x8020_0001, 0x0000_0002));
}

#[test]
fn steps_cover_instruction_over_out_and_run_to() {
    let mut session = loop_session();
    let into = StepUnit::Instruction { master: CPU };
    let over = StepUnit::Over { master: CPU };
    let out = StepUnit::Out { master: CPU };

    // Run to `CALL` using its KUSEG alias to confirm `RunTo` folds segments.
    do_step(
        &mut session,
        StepUnit::RunTo {
            master: CPU,
            pc: 0x1fc0_001c,
        },
    );
    assert_eq!(pc(&session), CALL);
    assert_eq!(t2(&session), 0);

    // Step Over `JAL`: skips delay slot and routine, lands at `BYTE_STORE` (`CALL + 8`).
    do_step(&mut session, over);
    assert_eq!(pc(&session), BYTE_STORE);
    assert_eq!(t2(&session), 1);

    // Step Over non-call `SB`: advances by one instruction to `PARTIAL_STORE`.
    do_step(&mut session, over);
    assert_eq!(pc(&session), PARTIAL_STORE);

    // Step Instruction twice to reach `SYSCALL`.
    do_step(&mut session, into);
    assert_eq!(pc(&session), WORD_LOAD);
    do_step(&mut session, into);
    assert_eq!(pc(&session), SYSCALL);

    // Step Over `SYSCALL`: executes trap + handler + RFE, lands at `BRANCH`.
    do_step(&mut session, over);
    assert_eq!(pc(&session), BRANCH);

    // Step Instruction into `ROUTINE`, then Step Out back to `BYTE_STORE`.
    do_step(&mut session, into); // B CALL -> delay slot BRANCH + 4
    assert_eq!(pc(&session), BRANCH + 4);
    do_step(&mut session, into); // NOP -> CALL
    assert_eq!(pc(&session), CALL);
    do_step(&mut session, into); // JAL ROUTINE -> delay slot CALL + 4
    assert_eq!(pc(&session), CALL + 4);
    do_step(&mut session, into); // ADDIU t2, t2, 1 -> ROUTINE
    assert_eq!(pc(&session), ROUTINE);
    do_step(&mut session, out);
    assert_eq!(pc(&session), BYTE_STORE);
    assert_eq!(t2(&session), 2);
}

#[test]
fn steps_cover_watchpoint_resume_line_and_field() {
    let mut session = loop_session();
    let into = StepUnit::Instruction { master: CPU };

    // Step Instruction right after a watchpoint stop advances past the next instruction.
    let wp = session
        .set_rule(watch(bus_filter(
            0x8000_1001..=0x8000_1001,
            AccessKind::Write,
        )))
        .unwrap();
    stop(&mut session);
    assert_eq!(pc(&session), PARTIAL_STORE);
    session.clear_rule(wp).unwrap();
    do_step(&mut session, into);
    assert_eq!(pc(&session), WORD_LOAD);

    // Line step advances the raster line.
    let before_beam = session.beam().unwrap();
    let line_reason = do_step(&mut session, StepUnit::Line);
    assert!(!line_reason.field_finalized);
    let after_beam = session.beam().unwrap();
    assert_eq!(after_beam.line, before_beam.line + 1);

    // Field step completes and finalizes the field.
    let field_reason = do_step(&mut session, StepUnit::Field);
    assert!(field_reason.field_finalized);
    assert_eq!(session.beam().unwrap().frame, 1);
    assert_eq!(session.beam().unwrap().line, 0);
}

#[test]
fn step_over_a_faulting_load_stops_in_the_exception_handler() {
    let code = [
        0x3c08_8000, // $00: LUI t0, 0x8000
        0x8d09_0001, // $04: LW t1, 1(t0) -> AdEL!
        0x0000_0000, // $08: NOP
        0x1000_ffff, // $0C: B $0C
        0x0000_0000, // $10: NOP
    ];
    let mut session = boot(encode_firmware(&code, &RETURN_WORDS));
    do_step(&mut session, StepUnit::Instruction { master: CPU });
    assert_eq!(pc(&session), BASE + 4);

    // `is_call` is false for `LW`, so Step Over stops inside the exception handler.
    do_step(&mut session, StepUnit::Over { master: CPU });
    assert_eq!(pc(&session), HANDLER);
    let cpu_view = session.psx_cpu().unwrap();
    assert_eq!(cpu_view.cop0.exception_code(), 4);
    assert_eq!(cpu_view.cop0.badvaddr, 0x8000_0001);
    assert_eq!(cpu_view.cop0.epc, BASE + 4);
}

#[test]
fn step_over_pending_interrupt_enters_handler_and_unreached_step_expires() {
    let mut session = loop_session();
    do_step(
        &mut session,
        StepUnit::RunTo {
            master: CPU,
            pc: CALL,
        },
    );
    assert_eq!(pc(&session), CALL);

    // Enable SW0 interrupt in SR (BEV=1, IM0=1, IEc=1) and assert IP0 in CAUSE.
    session
        .poke_registers(&[
            RegisterPoke {
                master: CPU,
                name: "sr",
                value: 0x0040_0101,
            },
            RegisterPoke {
                master: CPU,
                name: "cause",
                value: 0x0100,
            },
        ])
        .unwrap();
    do_step(&mut session, StepUnit::Over { master: CPU });
    assert_eq!(pc(&session), HANDLER);
    let cpu_view = session.psx_cpu().unwrap();
    assert_eq!(cpu_view.cop0.exception_code(), 0);
    assert_eq!(cpu_view.cop0.epc, CALL);

    // Unreached `RunTo` expires after `STEP_FIELDS` fields; `pause()` cancels a step.
    let mut fresh = loop_session();
    let cancel_id = fresh
        .step(StepUnit::RunTo {
            master: CPU,
            pc: 0x8000_5000,
        })
        .unwrap();
    assert!(fresh.armed());
    fresh.pause().unwrap();
    assert!(!fresh.armed());
    assert_eq!(fresh.clear_rule(cancel_id), Err(DebugError::UnknownRule));

    fresh
        .step(StepUnit::RunTo {
            master: CPU,
            pc: 0x8000_5000,
        })
        .unwrap();
    for _ in 1..STEP_FIELDS {
        assert!(run(&mut fresh).0.is_none());
    }
    let expired = stop(&mut fresh);
    assert!(expired.field_finalized);
    assert!(matches!(
        expired.stops[0].detail,
        StopDetail::StepLimit {
            fields: STEP_FIELDS,
            ..
        }
    ));
    assert!(!fresh.armed());
}

#[test]
fn bounded_trace_records_executed_instructions_without_rewind_or_speculative_leaks() {
    let mut session = loop_session();
    assert_eq!(session.trace_config(), None);
    assert_eq!(session.clear_trace_log(), Err(DebugError::Unavailable));

    assert_eq!(
        session.set_trace_logging(Some(TraceConfig {
            capacity: 16,
            cpus: R3000_TRACE,
            capture_registers: true,
        })),
        Err(DebugError::Unsupported)
    );
    assert_eq!(
        session.set_trace_logging(Some(TraceConfig {
            capacity: 0,
            cpus: R3000_TRACE,
            capture_registers: false,
        })),
        Err(DebugError::InvalidTarget)
    );
    assert_eq!(
        session.set_trace_logging(Some(TraceConfig::for_cpus(TraceCpuMask::M68K))),
        Err(DebugError::InvalidTarget)
    );

    let cfg = TraceConfig {
        capacity: 8,
        cpus: R3000_TRACE,
        capture_registers: false,
    };
    session.set_trace_logging(Some(cfg)).unwrap();
    let epoch1 = session.trace_log().unwrap().epoch;
    assert_eq!(session.trace_config(), Some(cfg));

    let bp = session.set_rule(breakpoint(ROUTINE)).unwrap();
    stop(&mut session);
    let view = session.trace_log().unwrap();
    // 5 init words + LUI + ORI + JAL + ADDIU delay slot = 9 executed instructions;
    // capacity 8 keeps the last 8, drops 1, and excludes `ROUTINE` itself.
    assert_eq!(view.total_recorded, 9);
    assert_eq!(view.dropped, 1);
    assert_eq!(view.entries.len(), 8);
    assert_eq!(view.entries[0].seq, 1);
    assert_eq!(view.entries.last().unwrap().seq, 8);
    assert_eq!(view.entries.last().unwrap().pc, CALL + 4);
    assert_eq!(
        session
            .disassemble_trace(view.entries.last().unwrap())
            .as_deref(),
        Some("addiu t2, t2, 0x1")
    );
    assert!(view.entries.iter().all(|entry| entry.pc != ROUTINE));

    session.clear_trace_log().unwrap();
    let cleared = session.trace_log().unwrap();
    assert!(cleared.entries.is_empty());
    assert_eq!(cleared.total_recorded, 0);
    assert!(cleared.epoch > epoch1);

    // Speculative execution neither triggers breakpoints nor records trace entries.
    let saved_cut = session.cut();
    session.clear_rule(bp).unwrap();
    let _ = run_with_phase(&mut session, ExecutionPhase::Speculative);
    assert_ne!(session.cut(), saved_cut);
    assert_eq!(session.trace_log().unwrap().total_recorded, 0);

    session.set_trace_logging(None).unwrap();
    assert_eq!(session.trace_config(), None);
    assert!(!session.armed());
}

#[test]
fn memory_views_peek_and_edit_across_mirrors_and_spaces() {
    let mut session = loop_session();
    assert_eq!(session.memory_len(BUS), Some(1 << 32));
    assert_eq!(session.memory_len(RAM), Some(0x0020_0000));
    assert_eq!(session.memory_len(SCRATCHPAD), Some(0x400));
    assert_eq!(session.memory_len(FIRMWARE), Some(0x8_0000));
    assert_eq!(session.memory_len(VIDEO), Some(0x10_0000));
    assert_eq!(session.memory_len(SOUND), Some(0x8_0000));
    assert_eq!(session.memory_len(AddressSpace(99)), None);

    let mut bus_bytes = [0u8; 4];
    let mut firmware_bytes = [0u8; 4];
    session.peek(BUS, u64::from(CALL), &mut bus_bytes).unwrap();
    session.peek(FIRMWARE, 0x1c, &mut firmware_bytes).unwrap();
    assert_eq!(bus_bytes, LOOP_WORDS[2].to_le_bytes());
    assert_eq!(firmware_bytes, bus_bytes);

    let mut unmapped = [0xffu8; 4];
    session.peek(BUS, 0x1f80_1070, &mut unmapped).unwrap();
    assert_eq!(unmapped, [0; 4]);

    session
        .edit_memory(RAM, 0x1000, &[0x11, 0x22, 0x33, 0x44])
        .unwrap();
    for addr in [0x0000_1000u64, 0x8000_1000, 0xa000_1000, 0x8060_1000] {
        let mut seen = [0u8; 4];
        session.peek(BUS, addr, &mut seen).unwrap();
        assert_eq!(seen, [0x11, 0x22, 0x33, 0x44], "{addr:#x}");
    }

    // Write via `BUS` crossing a 2 MiB mirror wrap (`0x801f_fffe..=0x8020_0001`).
    session
        .edit_memory(BUS, 0x801f_fffe, &[0xaa, 0xbb, 0xcc, 0xdd])
        .unwrap();
    let mut tail = [0u8; 2];
    let mut head = [0u8; 2];
    session.peek(RAM, 0x001f_fffe, &mut tail).unwrap();
    session.peek(RAM, 0, &mut head).unwrap();
    assert_eq!(tail, [0xaa, 0xbb]);
    assert_eq!(head, [0xcc, 0xdd]);

    let cut = session.cut();
    session.write(SCRATCHPAD, 0x10, 0x01, 0x5a, cut).unwrap();
    session.write(VIDEO, 0x20, 0x03, 0x1234, cut).unwrap();
    session.write(SOUND, 0x30, 0x0f, 0xdead_beef, cut).unwrap();
    let mut sp_b = [0u8; 1];
    let mut vr_h = [0u8; 2];
    let mut sr_w = [0u8; 4];
    session.peek(SCRATCHPAD, 0x10, &mut sp_b).unwrap();
    session.peek(VIDEO, 0x20, &mut vr_h).unwrap();
    session.peek(SOUND, 0x30, &mut sr_w).unwrap();
    assert_eq!(sp_b, [0x5a]);
    assert_eq!(vr_h, 0x1234u16.to_le_bytes());
    assert_eq!(sr_w, 0xdead_beefu32.to_le_bytes());
}

#[test]
fn memory_refusals_leave_storage_and_buffers_untouched() {
    let mut session = loop_session();
    let cut = session.cut();
    assert_eq!(
        session.write_bytes(RAM, 0, &[1], Time::psx(cut.edge + 1)),
        Err(DebugError::Refused)
    );
    assert_eq!(
        session.write(RAM, 0, 0x05, 0, cut),
        Err(DebugError::InvalidTarget)
    );
    assert_eq!(
        session.edit_memory(FIRMWARE, 0, &[1]),
        Err(DebugError::Refused)
    );
    assert_eq!(
        session.edit_memory(BUS, u64::from(BASE), &[1]),
        Err(DebugError::Refused)
    );

    // Atomic refusal: a `BUS` write starting in Scratchpad and spilling into
    // unmapped space leaves Scratchpad untouched.
    session.edit_memory(SCRATCHPAD, 0x3ff, &[0x77]).unwrap();
    assert_eq!(
        session.edit_memory(BUS, 0x1f80_03ff, &[0x88, 0x99]),
        Err(DebugError::Refused)
    );
    let mut kept = [0u8; 1];
    session.peek(SCRATCHPAD, 0x3ff, &mut kept).unwrap();
    assert_eq!(kept, [0x77]);

    let mut untouched = [0xeeu8; 2];
    assert_eq!(
        session.peek(RAM, 0x001f_ffff, &mut untouched),
        Err(DebugError::InvalidTarget)
    );
    assert_eq!(untouched, [0xee; 2]);
}

#[test]
fn registers_flags_and_atomic_pokes() {
    let mut session = loop_session();
    let regs = session.registers(CPU).unwrap();
    let find = |regs: &[Register], name: &str| regs.iter().find(|r| r.name == name).unwrap().value;
    assert_eq!(find(&regs, "pc"), u64::from(BASE));
    assert_eq!(find(&regs, "zero"), 0);
    assert_eq!(find(&regs, "sr"), 1 << 22);
    assert_eq!(find(&regs, "prid"), 0x0000_0002);
    assert_eq!(session.register_flags(CPU, "sr").len(), 13);
    assert_eq!(session.register_flags(CPU, "cause").len(), 5);
    assert!(session.register_flags(CPU, "t0").is_empty());

    session
        .poke_registers(&[
            RegisterPoke {
                master: CPU,
                name: "t2",
                value: 0x1234_5678,
            },
            RegisterPoke {
                master: CPU,
                name: "hi",
                value: 0xaaaa_bbbb,
            },
            RegisterPoke {
                master: CPU,
                name: "lo",
                value: 0xcccc_dddd,
            },
            RegisterPoke {
                master: CPU,
                name: "pc",
                value: u64::from(CALL),
            },
        ])
        .unwrap();
    let after = session.registers(CPU).unwrap();
    assert_eq!(find(&after, "t2"), 0x1234_5678);
    assert_eq!(find(&after, "hi"), 0xaaaa_bbbb);
    assert_eq!(find(&after, "lo"), 0xcccc_dddd);
    assert_eq!(find(&after, "pc"), u64::from(CALL));

    // Refused and invalid pokes are all-or-nothing.
    assert_eq!(
        session.poke_registers(&[
            RegisterPoke {
                master: CPU,
                name: "t2",
                value: 99,
            },
            RegisterPoke {
                master: CPU,
                name: "zero",
                value: 1,
            },
        ]),
        Err(DebugError::Refused)
    );
    assert_eq!(
        session.poke_registers(&[RegisterPoke {
            master: CPU,
            name: "prid",
            value: 5,
        }]),
        Err(DebugError::Refused)
    );
    assert_eq!(
        session.poke_registers(&[RegisterPoke {
            master: CPU,
            name: "nope",
            value: 0,
        }]),
        Err(DebugError::InvalidTarget)
    );
    assert_eq!(
        session.poke_registers(&[RegisterPoke {
            master: CPU,
            name: "t2",
            value: 1 << 32,
        }]),
        Err(DebugError::InvalidTarget)
    );
    assert_eq!(t2(&session), 0x1234_5678);
}

#[test]
fn listing_and_disassembly_follow_instruction_words() {
    let session = loop_session();
    let rows = session.listing(CPU, CALL, 4).unwrap();
    assert_eq!(rows.len(), 4);
    assert_eq!(rows[0].pc, CALL);
    assert_eq!(rows[0].text, "jal 0xbfc00040");
    assert_eq!(rows[1].text, "addiu t2, t2, 0x1");
    assert_eq!(rows[2].text, "sb t2, 0x1(t0)");
    assert_eq!(rows[3].text, "swl t2, 0x1(t0)");
    for row in &rows {
        assert_eq!(
            session.disassemble(CPU, row.pc, &row.bytes).as_deref(),
            Some(row.text.as_str())
        );
    }
    assert_eq!(session.disassemble(CPU, CALL, &[0; 3]), None);
    assert_eq!(
        session.listing(CPU, CALL + 1, 1),
        Err(DebugError::InvalidTarget)
    );
    assert!(session.listing(CPU, 0x1f80_0000, 4).unwrap().is_empty());
}

fn gte_and_pipeline_firmware() -> (Box<[u8]>, u32, u32) {
    let mut code = INIT_RAM.to_vec();
    code.extend([
        // Enable COP2 + BEV: SR = 0x4040_0000.
        0x3c08_4040, // LUI t0, 0x4040
        0x4088_6000, // MTC0 t0, sr
        // GTE: V0 = (10, -20, 30), RGBC = 0x80_30_20_10.
        0x3c08_ffec, // LUI t0, 0xffec (-20)
        0x3508_000a, // ORI t0, t0, 0x000a (10)
        0x4888_0000, // MTC2 t0, $0 (VXY0)
        0x2408_001e, // ADDIU t0, zero, 30
        0x4888_0800, // MTC2 t0, $1 (VZ0)
        0x3c08_8030, // LUI t0, 0x8030
        0x3508_2010, // ORI t0, t0, 0x2010
        0x4888_3000, // MTC2 t0, $6 (RGBC)
        // GTE: RT = identity (0x1000 on diagonal), TRX=5, TRY=-7, TRZ=100.
        0x2408_1000, // ADDIU t0, zero, 0x1000
        0x48c8_0000, // CTC2 t0, $0 (RT11=0x1000, RT12=0)
        0x48c8_1000, // CTC2 t0, $2 (RT22=0x1000, RT23=0)
        0x48c8_2000, // CTC2 t0, $4 (RT33=0x1000)
        0x2408_0005, // ADDIU t0, zero, 5
        0x48c8_2800, // CTC2 t0, $5 (TRX)
        0x2408_fff9, // ADDIU t0, zero, -7
        0x48c8_3000, // CTC2 t0, $6 (TRY)
        0x2408_0064, // ADDIU t0, zero, 100
        0x48c8_3800, // CTC2 t0, $7 (TRZ)
        // GTE: H=200, OFX=160.0, OFY=120.0, LZCS=0x0000_00ff, then RTPS (sf=1, lm=0).
        0x2408_00c8, // ADDIU t0, zero, 200
        0x48c8_d000, // CTC2 t0, $26 (H)
        0x3c08_00a0, // LUI t0, 0x00a0
        0x48c8_c000, // CTC2 t0, $24 (OFX)
        0x3c08_0078, // LUI t0, 0x0078
        0x48c8_c800, // CTC2 t0, $25 (OFY)
        0x2408_00ff, // ADDIU t0, zero, 0x00ff
        0x4888_f000, // MTC2 t0, $30 (LZCS)
        0x4a18_0001, // COP2 0x0180001 (RTPS)
        // Store 0x55aa to RAM[0x100], load into t4, then branch-to-self.
        0x3c08_8000, // LUI t0, 0x8000
        0x3508_0100, // ORI t0, t0, 0x0100
        0x3409_55aa, // ORI t1, zero, 0x55aa
        0xad09_0000, // SW t1, 0(t0)
        0x8d0c_0000, // LW t4, 0(t0) -> load_delay pending at `beq_pc`
    ]);
    let beq_pc = BASE + u32::try_from(code.len()).unwrap() * 4;
    let slot_pc = beq_pc + 4;
    code.extend([
        0x1000_ffff, // BEQ zero, zero, -1 -> delay_slot = Taken at `slot_pc`
        0x0000_0000, // NOP
    ]);
    (encode_firmware(&code, &[]), beq_pc, slot_pc)
}

#[test]
fn psx_cpu_and_gte_views_reflect_live_pipeline_and_cop2_math() {
    let (fw, beq_pc, slot_pc) = gte_and_pipeline_firmware();
    let mut session = boot(fw);

    do_step(
        &mut session,
        StepUnit::RunTo {
            master: CPU,
            pc: beq_pc,
        },
    );

    let cpu = session.psx_cpu().unwrap();
    assert_eq!(cpu.pc, beq_pc);
    assert!(cpu.cop0.cop2_usable());
    assert!(cpu.cop0.boot_vectors());
    assert_eq!(cpu.delay_slot, PsxDelaySlot::None);
    assert_eq!(
        cpu.load_delay,
        Some(PsxLoadDelayView {
            register: 12,
            value: 0x55aa,
        })
    );
    assert_eq!(cpu.gpr[12], 0);

    let gte = session.psx_gte().unwrap();
    assert_eq!(gte.vectors[0], [10, -20, 30]);
    assert_eq!(gte.rgbc, [0x10, 0x20, 0x30, 0x80]);
    assert_eq!(
        gte.rotation,
        [[0x1000, 0, 0], [0, 0x1000, 0], [0, 0, 0x1000]]
    );
    assert_eq!(gte.translation, [5, -7, 100]);
    assert_eq!(gte.projection_distance, 200);
    assert_eq!(gte.screen_offset, [0x00a0_0000, 0x0078_0000]);
    assert_eq!(gte.lzcs, 0x0000_00ff);
    assert_eq!(gte.lzcr, 24);
    assert_eq!(gte.mac[1..4], [15, -27, 130]);
    assert_eq!(gte.ir[1..4], [15, -27, 130]);
    assert_eq!(gte.sz[3], 130);
    assert!(!gte.error());
    assert_eq!(gte.data[6], 0x8030_2010);
    assert_eq!(gte.control[26], 200);
    assert_eq!(gte.control[31], gte.flag);

    // Stepping `BEQ` retires `load_delay` into `t4` and sets `delay_slot = Taken`.
    do_step(&mut session, StepUnit::Instruction { master: CPU });
    let after_beq = session.psx_cpu().unwrap();
    assert_eq!(after_beq.pc, slot_pc);
    assert_eq!(after_beq.gpr[12], 0x55aa);
    assert_eq!(after_beq.load_delay, None);
    assert_eq!(after_beq.delay_slot, PsxDelaySlot::Taken);
    assert_eq!(session.psx_cpu().unwrap(), after_beq);
    assert_eq!(session.psx_gte().unwrap(), gte);
}

#[test]
fn invalid_rules_are_refused() {
    let mut session = loop_session();
    let mut refuse = |rule| session.set_rule(rule).unwrap_err();
    assert_eq!(refuse(breakpoint(CALL + 2)), DebugError::InvalidTarget);
    assert_eq!(refuse(breakpoint(0xe000_0000)), DebugError::InvalidTarget);
    assert_eq!(
        refuse(Rule {
            source: SourceId(1),
            selector: RuleSelector::Instruction { pc: CALL },
        }),
        DebugError::InvalidTarget
    );
    for space in [VIDEO, SOUND] {
        let filter = AccessFilter {
            space: AccessSpace::Architectural(space),
            addresses: 0..=3,
            kind: AccessKind::Write,
            lanes: 0,
            phase: AccessPhase::Post,
            value: None,
            status: None,
        };
        assert_eq!(refuse(watch(filter)), DebugError::Unsupported);
    }
    let mut pre = bus_filter(0x8000_1000..=0x8000_1000, AccessKind::Write);
    pre.phase = AccessPhase::Pre;
    assert_eq!(refuse(watch(pre)), DebugError::Unsupported);
    let exec = bus_filter(u64::from(CALL)..=u64::from(CALL), AccessKind::Execute);
    assert_eq!(refuse(watch(exec)), DebugError::Unsupported);
    let mut bad_lanes = bus_filter(0x8000_1000..=0x8000_1000, AccessKind::Write);
    bad_lanes.lanes = 0x10;
    assert_eq!(refuse(watch(bad_lanes)), DebugError::InvalidTarget);
    let mut bad_val = bus_filter(0x8000_1000..=0x8000_1000, AccessKind::Write);
    bad_val.value = Some(1 << 32);
    assert_eq!(refuse(watch(bad_val)), DebugError::InvalidTarget);
    let unmapped_bus = bus_filter(0xc000_0000..=0xc000_000f, AccessKind::Write);
    assert_eq!(refuse(watch(unmapped_bus)), DebugError::InvalidTarget);
    let kseg1_sp = bus_filter(0xbf80_0000..=0xbf80_03ff, AccessKind::Write);
    assert_eq!(refuse(watch(kseg1_sp)), DebugError::InvalidTarget);
    assert_eq!(session.clear_rule(42), Err(DebugError::UnknownRule));
    assert!(!session.armed());
}

#[test]
fn resets_and_savestate_load_keep_rules_and_update_timeline_state() {
    let mut session = loop_session();
    let saved = session.save_bytes(StateContext::File).unwrap();
    session
        .set_trace_logging(Some(TraceConfig::for_cpus(R3000_TRACE)))
        .unwrap();
    let initial_epoch = session.trace_log().unwrap().epoch;
    let id = session.set_rule(breakpoint(ROUTINE)).unwrap();

    stop(&mut session);
    assert!(session.partial.is_some());
    assert!(!session.rule_hits().is_empty());
    assert!(session.trace_log().unwrap().total_recorded > 0);

    // Soft reset aborts the partial field, cancels any pending step, restarts
    // CPU at reset vector, and keeps rules.
    let pending_step = session
        .step(StepUnit::RunTo {
            master: CPU,
            pc: 0x8000_5000,
        })
        .unwrap();
    session.reset(ResetKind::Soft).unwrap();
    assert!(session.partial.is_none());
    assert_eq!(
        session.clear_rule(pending_step),
        Err(DebugError::UnknownRule)
    );
    assert_eq!(pc(&session), BASE);
    assert_eq!(session.rules().len(), 1);
    let soft_hit = stop(&mut session);
    assert_eq!(soft_hit.stops[0].rule_id, id);

    // Power-on reset clears partial field, hits and trace while keeping rules & bumping epoch.
    session.reset(ResetKind::PowerOn).unwrap();
    assert!(session.partial.is_none());
    assert!(session.rule_hits().is_empty());
    assert_eq!(session.rules().len(), 1);
    let after_power = session.trace_log().unwrap();
    assert!(after_power.entries.is_empty());
    assert!(after_power.epoch > initial_epoch);
    let power_hit = stop(&mut session);
    assert_eq!(power_hit.stops[0].rule_id, id);

    // Loading a savestate also resets partial field, hits, and bumps trace epoch.
    let before_load_epoch = session.trace_log().unwrap().epoch;
    session.load_bytes(StateContext::File, &saved).unwrap();
    assert!(session.partial.is_none());
    assert!(session.rule_hits().is_empty());
    assert_eq!(session.rules().len(), 1);
    let after_load = session.trace_log().unwrap();
    assert!(after_load.entries.is_empty());
    assert!(after_load.epoch > before_load_epoch);
}

/// Call each vector through a different segment. The JALR delay slot sets
/// `t1`, the vector immediately overwrites it, and its return slot increments `a0`.
fn kernel_session() -> PsxSession {
    let mut code = INIT_RAM.to_vec();
    code.extend([0x2404_0010, 0x2405_0020, 0x2406_0030, 0x2407_0040]);
    for (segment, vector, selector) in [(0, 0xa0, 0x3f), (0x8000, 0xb0, 8), (0xa000, 0xc0, 2)] {
        code.extend([
            0x3c08_0000u32 | segment,
            0x3508_0000u32 | vector,
            0x0100_f809, // JALR ra, t0
            0x2409_0000u32 | selector,
        ]);
    }
    code.extend([0x1000_fff3, 0]); // repeat all three
    let mut session = boot(encode_firmware(&code, &[]));
    for vector in [0xa0, 0xb0, 0xc0] {
        let routine = [0x2409_007fu32, 0x03e0_0008, 0x2484_0001];
        for (addr, word) in (vector..).step_by(4).zip(routine) {
            session.edit_memory(RAM, addr, &word.to_le_bytes()).unwrap();
        }
    }
    session
}

#[test]
fn kernel_calls_capture_entry_registers_once_across_stops_and_resume() {
    let mut session = kernel_session();
    session.set_psx_kernel_trace(Some(3)).unwrap();
    session
        .set_trace_logging(Some(TraceConfig::for_cpus(R3000_TRACE)))
        .unwrap();
    let bp = session.set_rule(breakpoint(0x8000_00a0)).unwrap();
    stop(&mut session);
    assert_eq!(pc(&session), 0xa0);
    assert_eq!(session.psx_kernel_trace().unwrap().total_recorded, 0);
    stop(&mut session);
    let trace = session.psx_kernel_trace().unwrap();
    assert_eq!((trace.total_recorded, trace.dropped), (3, 0));
    let instructions = session.trace_log().unwrap();
    let expected = [
        (0xa0, PsxKernelTable::A0, 0x3f, "printf", 0x34, 0x10),
        (0x8000_00b0, PsxKernelTable::B0, 8, "OpenEvent", 0x44, 0x11),
        (
            0xa000_00c0,
            PsxKernelTable::C0,
            2,
            "SysEnqIntRP",
            0x54,
            0x12,
        ),
    ];
    assert_eq!(trace.entries.len(), expected.len());
    for (call, (vector, table, selector, name, offset, arg)) in trace.entries.iter().zip(expected) {
        assert_eq!(
            (call.pc, call.table, call.selector),
            (vector, table, selector)
        );
        assert_eq!(call.name(), Some(name));
        assert_eq!(call.return_pc, BASE + offset);
        assert_eq!(call.arguments, [arg, 0x20, 0x30, 0x40]);
        let entry = instructions
            .entries
            .iter()
            .find(|row| row.pc == vector)
            .unwrap();
        assert_eq!(call.at, entry.cut);
    }
    session.clear_rule(bp).unwrap();
    session.set_trace_logging(None).unwrap();
    assert!(session.armed());
    session.step(StepUnit::Instruction { master: CPU }).unwrap();
    stop(&mut session);
    assert_eq!(session.psx_cpu().unwrap().gpr[9], 0x7f);
    let trace = session.psx_kernel_trace().unwrap();
    assert_eq!((trace.total_recorded, trace.dropped), (4, 1));
    assert_eq!(trace.entries[2].selector, 0x3f);
    assert!(session.armed());
}

#[test]
fn kernel_trace_rewinds_a_full_pass_ring_including_evictions() {
    let mut observer = PsxObserver::default();
    observer.kernel.reset(1);
    let record = |observer: &mut PsxObserver, at, selector| {
        for (addr, data) in ENTRY_REGISTERS.into_iter().zip([1, 2, 3, 4, 5, selector]) {
            let flow = observer.probe(
                &ProbeEvent::After {
                    master: MASTER,
                    addr,
                    pc: Some(0x8060_00a0),
                    at,
                    data,
                    kind: CycleKind::Fetch,
                    size: Size::Long,
                },
                false,
            );
            assert!(matches!(flow, Flow::Continue));
        }
    };
    let start = observer.mark();
    record(&mut observer, 1, 0x13f);
    let full = observer.mark();
    for at in 2..100 {
        record(&mut observer, at, 0x3f);
    }
    observer.rewind(&full);
    let restored = observer.kernel.view(0).unwrap();
    assert_eq!((restored.total_recorded, restored.dropped), (1, 0));
    assert_eq!(restored.entries[0].selector, 0x13f);
    assert_eq!(restored.entries[0].name(), None);
    assert_eq!(restored.entries[0].at, Time::psx(1));
    observer.rewind(&start);
    assert!(observer.kernel.entries.is_empty());
    assert_eq!(observer.kernel.total, 0);
}

#[test]
fn kernel_trace_ignores_interrupt_entry_at_a_vector() {
    let mut session = tty_session(&[(0xa0, 0x3c, [65, 0, 0])]);
    session.set_psx_kernel_trace(Some(1)).unwrap();
    session.set_psx_tty_trace(Some(1)).unwrap();
    let bp = session.set_rule(breakpoint(0xa0)).unwrap();
    stop(&mut session);
    session.clear_rule(bp).unwrap();
    session
        .poke_registers(&[
            RegisterPoke {
                master: CPU,
                name: "sr",
                value: 0x0040_0101,
            },
            RegisterPoke {
                master: CPU,
                name: "cause",
                value: 0x0100,
            },
        ])
        .unwrap();
    session.step(StepUnit::Instruction { master: CPU }).unwrap();
    stop(&mut session);
    assert_eq!(pc(&session), HANDLER);
    assert_eq!(session.psx_cpu().unwrap().cop0.epc, 0xa0);
    assert_eq!(session.psx_kernel_trace().unwrap().total_recorded, 0);
    assert_eq!(session.psx_tty_trace().unwrap().total_recorded, 0);
}

#[test]
fn kernel_trace_distinguishes_a_failed_fetch_from_a_faulting_vector_load() {
    for (vector, bad_address, calls) in [(0x8000_00a0u32, 0x8000_00a0, 0), (0xa0, 1, 1)] {
        let mut session = tty_session(&[(0xa0, 0x3c, [65, 0, 0])]);
        do_step(
            &mut session,
            StepUnit::RunTo {
                master: CPU,
                pc: 0xa0,
            },
        );
        // In user mode the high alias faults on fetch. The low alias
        // executes LW t1, 1(zero) and faults on the unaligned data address.
        session
            .edit_memory(RAM, 0xa0, &0x8c09_0001u32.to_le_bytes())
            .unwrap();
        session
            .poke_registers(&[
                RegisterPoke {
                    master: CPU,
                    name: "pc",
                    value: u64::from(vector),
                },
                RegisterPoke {
                    master: CPU,
                    name: "sr",
                    value: 0x0040_0002,
                },
            ])
            .unwrap();
        session.set_psx_kernel_trace(Some(1)).unwrap();
        session.set_psx_tty_trace(Some(1)).unwrap();
        session.step(StepUnit::Instruction { master: CPU }).unwrap();
        stop(&mut session);
        let cop0 = session.psx_cpu().unwrap().cop0;
        assert_eq!(cop0.exception_code(), 4);
        assert_eq!(cop0.epc, vector);
        assert_eq!(cop0.badvaddr, bad_address);
        assert_eq!(session.psx_kernel_trace().unwrap().total_recorded, calls);
        assert_eq!(session.psx_tty_trace().unwrap().total_recorded, calls);
    }
}

#[test]
fn kernel_trace_is_opt_in_bounded_and_follows_the_retained_timeline() {
    use top_host_api::{FamilyCommand, PsxCommand};

    let mut session = kernel_session();
    let saved = session.save_bytes(StateContext::File).unwrap();
    assert_eq!(session.psx_kernel_trace(), None);
    assert_eq!(
        session.clear_psx_kernel_trace(),
        Err(DebugError::Unavailable)
    );
    let enable = FamilyCommand::Psx(PsxCommand::KernelTrace(Some(2)));
    assert!(!enable.requires_pause());
    enable.clone().apply(&mut session).unwrap();
    assert!(run(&mut session).0.is_none());
    let full = session.psx_kernel_trace().unwrap();
    assert!(full.total_recorded > 100);
    assert_eq!(full.dropped, full.total_recorded - 2);
    assert_eq!(full.entries.len(), 2);
    assert!(full.entries[0].at.edge < full.entries[1].at.edge);
    for invalid in [0, MAX_TRACE_CAPACITY + 1] {
        assert_eq!(
            session.set_psx_kernel_trace(Some(invalid)),
            Err(DebugError::InvalidTarget)
        );
    }
    enable.apply(&mut session).unwrap();
    assert_eq!(session.psx_kernel_trace().unwrap(), full);
    FamilyCommand::Psx(PsxCommand::ClearKernelTrace)
        .apply(&mut session)
        .unwrap();
    let clear = session.psx_kernel_trace().unwrap();
    assert!(clear.epoch > full.epoch);
    assert_eq!((clear.total_recorded, clear.dropped), (0, 0));
    let before = session.cut();
    let _ = run_with_phase(&mut session, ExecutionPhase::Speculative);
    assert_ne!(before, session.cut());
    assert_eq!(session.psx_kernel_trace().unwrap(), clear);
    session.load_bytes(StateContext::File, &saved).unwrap();
    let loaded = session.psx_kernel_trace().unwrap();
    assert_eq!(loaded.capacity, 2);
    assert!(loaded.epoch > clear.epoch);
    assert!(run(&mut session).0.is_none());
    assert_eq!(session.psx_kernel_trace().unwrap().entries, full.entries);
    session.reset(ResetKind::PowerOn).unwrap();
    let power = session.psx_kernel_trace().unwrap();
    assert!(power.epoch > loaded.epoch);
    assert!(power.entries.is_empty());
    session.set_psx_kernel_trace(None).unwrap();
    assert_eq!(session.psx_kernel_trace(), None);
    assert!(!session.armed());
}

#[test]
fn kernel_trace_and_vram_inspection_preserve_execution_and_canonical_state() {
    let mut plain = kernel_session();
    let mut watched = kernel_session();
    watched.set_psx_kernel_trace(Some(1)).unwrap();
    for _ in 0..2 {
        let (stop_plain, frames_plain) = run(&mut plain);
        let (stop_watched, frames_watched) = run(&mut watched);
        assert!(stop_plain.is_none() && stop_watched.is_none());
        assert_eq!(frames_plain, frames_watched);
        assert!(watched.psx_kernel_trace().unwrap().dropped > 0);
        let vram = watched.psx_vram();
        assert!(vram.texel(vram.page, 0, 0, 0).is_some());
        assert_eq!(plain.cut(), watched.cut());
        assert_eq!(plain.psx_cpu(), watched.psx_cpu());
        assert_eq!(plain.digests().unwrap(), watched.digests().unwrap());
        assert_eq!(plain.state_hash().unwrap(), watched.state_hash().unwrap());
        // Report the first differing offset without dumping both savestates.
        let expected = plain.save_bytes(StateContext::File).unwrap();
        let actual = watched.save_bytes(StateContext::File).unwrap();
        assert_eq!(expected.len(), actual.len());
        assert_eq!(expected.iter().zip(&actual).position(|(a, b)| a != b), None);
    }
}

#[test]
fn vram_view_tracks_draw_mode_and_resolves_wrapped_pages_and_cluts() {
    let mut code = INIT_RAM.to_vec();
    code.extend([
        0x3c08_1f80, // LUI t0, 0x1f80
        0x3c09_e100, // draw mode
        0x3529_009f, // 8 bpp, x=960, y=256
        0xad09_1810, // SW t1, GP0
        0x1000_ffff,
        0,
    ]);
    let mut session = boot(encode_firmware(&code, &[]));
    assert!(run(&mut session).0.is_none());
    let mut put = |x: u64, y: u64, word: u16| {
        session
            .edit_memory(VIDEO, (y * 1024 + x) * 2, &word.to_le_bytes())
            .unwrap();
    };
    put(0, 0, 0x3210);
    put(1, 0, 0xfedc);
    put(0, 256, 0xff10);
    put(0, 511, 0x8000);
    put(239, 511, 0x1234);
    put(1008, 511, 0);
    put(1009, 511, 0x801f);
    put(1011, 511, 0x03e0);
    put(1023, 511, 0xfc00);
    let before = session.state_hash().unwrap();
    let view = session.psx_ext().unwrap().psx_vram();
    assert_eq!(view.bytes.len(), 1024 * 512 * 2);
    assert_eq!(view.word(0, 0), Some(0x3210));
    assert_eq!(view.word(1023, 511), Some(0xfc00));
    assert_eq!(view.word(1024, 0), None);
    assert_eq!(view.word(0, 512), None);
    let clut = 0x7fff;
    assert_eq!(view.page, PsxTexturePage(0x9f));
    assert_eq!(view.texel(view.page, clut, 128, 0), Some(0x8000));
    assert_eq!(view.texel(view.page, clut, 129, 0), Some(0x1234));
    let four = PsxTexturePage(0);
    assert_eq!(view.texel(four, clut, 0, 0), Some(0));
    assert_eq!(view.texel(four, clut, 1, 0), Some(0x801f));
    assert_eq!(view.texel(four, clut, 3, 0), Some(0x03e0));
    assert_eq!(view.texel(four, clut, 7, 0), Some(0xfc00));
    assert_eq!(view.texel(PsxTexturePage(0x11f), 0, 64, 255), Some(0x8000));
    assert_eq!(
        view.texel(PsxTexturePage(0x19f), clut, 63, 255),
        Some(0xfc00)
    );
    assert_eq!(session.state_hash().unwrap(), before);
}

#[test]
fn kernel_entry_store_keeps_the_same_watchpoint_and_committed_cut() {
    let mut plain = kernel_session();
    let mut traced = kernel_session();
    traced.set_psx_kernel_trace(Some(1)).unwrap();
    for session in [&mut plain, &mut traced] {
        // Replace the first vector instruction with SW a0, 0x1000(zero).
        session
            .edit_memory(RAM, 0xa0, &0xac04_1000u32.to_le_bytes())
            .unwrap();
        session
            .set_rule(watch(bus_filter(0x1000..=0x1003, AccessKind::Write)))
            .unwrap();
    }
    let plain_stop = stop(&mut plain);
    let traced_stop = stop(&mut traced);
    assert_eq!(plain_stop.stops, traced_stop.stops);
    assert_eq!(plain.cut(), traced.cut());
    assert_eq!(plain.state_hash().unwrap(), traced.state_hash().unwrap());
    let trace = traced.psx_kernel_trace().unwrap();
    assert_eq!(trace.total_recorded, 1);
    assert_eq!(trace.entries[0].name(), Some("printf"));
    assert_eq!(trace.entries[0].at.edge + 1, traced.cut().edge);
}

/// Dispatch through RAM aliases and idle after the last return. The delay
/// slot supplies the full selector. Each vector immediately clobbers t1.
fn tty_session(calls: &[(u32, u32, [u32; 3])]) -> PsxSession {
    let mut code = INIT_RAM.to_vec();
    for &(vector, selector, args) in calls {
        let registers = [4u32, 5, 6, 8];
        for (reg, value) in registers.into_iter().zip(args.into_iter().chain([vector])) {
            code.extend([
                0x3c00_0000 | (reg << 16) | (value >> 16),
                0x3400_0000 | (reg << 21) | (reg << 16) | (value & 0xffff),
            ]);
        }
        code.extend([
            0x3c09_0000 | (selector >> 16),
            0x0100_f809, // JALR ra, t0
            0x3529_0000 | (selector & 0xffff),
        ]);
    }
    code.extend([0x1000_ffff, 0]);
    let mut session = boot(encode_firmware(&code, &[]));
    for vector in [0xa0, 0xb0, 0xc0] {
        let routine = [0x2409_007fu32, 0x03e0_0008, 0];
        for (addr, word) in (vector..).step_by(4).zip(routine) {
            session.edit_memory(RAM, addr, &word.to_le_bytes()).unwrap();
        }
    }
    session
}

#[test]
fn tty_captures_raw_console_arguments_and_filters_other_dispatches() {
    let calls = [
        (0x8060_00a0, 0x3e, [0xa000_1000, 0, 0]),
        (0xa000_00b0, 0x35, [1, 0x8020_1000, 4]),
        (0xc0, 0xbd, [0xffff_ff81, 0, 0]),
        (0xa0, 9, [10, 1, 0]),
        (0xb0, 0x3f, [0, 0, 0]),
        (0xa0, 3, [2, 0x1000, 4]),
        (0xb0, 0x3b, [65, 0, 0]),
        (0xb0, 0x1_003d, [65, 1, 0]),
        (0xa0, 0x3f, [0x1000, 0, 0]), // printf format
    ];
    let mut session = tty_session(&calls);
    session.edit_memory(RAM, 0x1000, b"%s\0!").unwrap();
    session.set_psx_kernel_trace(Some(calls.len())).unwrap();
    session.set_psx_tty_trace(Some(8)).unwrap();
    assert!(run(&mut session).0.is_none());
    let trace = session.psx_tty_trace().unwrap();
    let kernel = session.psx_kernel_trace().unwrap();
    assert_eq!(kernel.entries.len(), calls.len());
    assert_eq!((trace.total_recorded, trace.dropped), (5, 0));
    let expected: [&[u8]; 5] = [b"%s", b"%s\0!", b"\x81", b"\n", b"<NULL>"];
    for ((write, call), bytes) in trace.entries.iter().zip(kernel.entries).zip(expected) {
        assert_eq!(
            (write.at, write.pc, write.selector),
            (call.at, call.pc, call.selector)
        );
        assert_eq!(write.bytes, bytes);
        assert!(!write.truncated);
    }
}

#[test]
fn tty_samples_before_vector_store_and_publishes_once_at_watchpoint() {
    let calls = [(0xa0, 0x3e, [0x1000, 0, 0])];
    let mut plain = tty_session(&calls);
    let mut traced = tty_session(&calls);
    traced.set_psx_tty_trace(Some(1)).unwrap();
    for session in [&mut plain, &mut traced] {
        session.edit_memory(RAM, 0x1000, b"Hi\0").unwrap();
        // SB zero, 0x1000(zero) on entry.
        session
            .edit_memory(RAM, 0xa0, &0xa000_1000u32.to_le_bytes())
            .unwrap();
        session.set_rule(breakpoint(0xa0)).unwrap();
        session
            .set_rule(watch(bus_filter(0x1000..=0x1000, AccessKind::Write)))
            .unwrap();
    }
    assert_eq!(stop(&mut plain).stops, stop(&mut traced).stops);
    assert_eq!(traced.psx_tty_trace().unwrap().total_recorded, 0);
    assert_eq!(stop(&mut plain).stops, stop(&mut traced).stops);
    assert_eq!(plain.cut(), traced.cut());
    let trace = traced.psx_tty_trace().unwrap();
    assert_eq!(trace.total_recorded, 1);
    assert_eq!(trace.entries[0].bytes, b"Hi");
    assert_eq!(trace.entries[0].at.edge + 1, traced.cut().edge);
    assert_eq!(traced.machine().board().peek(0x1000), Some(0));
    assert_eq!(plain.state_hash().unwrap(), traced.state_hash().unwrap());
    assert!(run(&mut traced).0.is_none());
    assert!(run(&mut plain).0.is_none());
    assert_eq!(traced.psx_tty_trace().unwrap(), trace);
    assert_eq!(plain.state_hash().unwrap(), traced.state_hash().unwrap());
}

#[test]
fn tty_bounds_long_or_unreadable_sources_without_accessing_ports() {
    let calls = [
        (0xb0, 0x3f, [0x1000, 0, 0]),
        (0xa0, 0x3e, [0x1001, 0, 0]),
        (0xa0, 3, [1, 0x1000, u32::MAX]),
        (0xa0, 3, [1, 0x1f80_03fe, 4]),
        (0xa0, 3, [1, 0x1f80_1801, 1]),
        (0xa0, 3, [1, 0x1f80_1801, 0]),
    ];
    let mut session = tty_session(&calls);
    session.edit_memory(RAM, 0x1000, &[b'A'; 4097]).unwrap();
    session.edit_memory(RAM, 0x2001, &[0]).unwrap();
    session.edit_memory(BUS, 0x1f80_03fe, b"XY").unwrap();
    session.set_psx_tty_trace(Some(6)).unwrap();
    session
        .set_rule(watch(bus_filter(
            0x1f80_1801..=0x1f80_1801,
            AccessKind::Read,
        )))
        .unwrap();
    assert!(run(&mut session).0.is_none());
    let writes = session.psx_tty_trace().unwrap().entries;
    assert_eq!(writes.len(), calls.len());
    for (write, clipped) in writes.iter().zip([true, false, true, true, true, false]) {
        assert_eq!(write.truncated, clipped);
    }
    for write in &writes[..3] {
        assert_eq!(write.bytes, [b'A'; 4096]);
    }
    assert_eq!(writes[3].bytes, b"XY");
    assert!(writes[4].bytes.is_empty() && writes[5].bytes.is_empty());
}

#[test]
fn tty_history_is_independent_bounded_and_follows_the_retained_timeline() {
    use top_host_api::{FamilyCommand, PsxCommand};

    let mut session = tty_session(&[(0xa0, 0x3c, [65, 0, 0]), (0xb0, 0x3b, [66, 1, 0])]);
    let saved = session.save_bytes(StateContext::File).unwrap();
    assert_eq!(session.psx_tty_trace(), None);
    assert_eq!(session.clear_psx_tty_trace(), Err(DebugError::Unavailable));
    let enable = FamilyCommand::Psx(PsxCommand::TtyTrace(Some(1)));
    assert!(!enable.requires_pause());
    enable.clone().apply(&mut session).unwrap();
    assert!(session.armed());
    assert!(run(&mut session).0.is_none());
    let full = session.psx_tty_trace().unwrap();
    assert_eq!((full.total_recorded, full.dropped), (2, 1));
    assert_eq!(full.entries[0].bytes, b"B");
    assert!(session.psx_kernel_trace().is_none());
    for invalid in [0, PSX_MAX_TTY_CALLS + 1] {
        assert_eq!(
            session.set_psx_tty_trace(Some(invalid)),
            Err(DebugError::InvalidTarget)
        );
    }
    enable.apply(&mut session).unwrap();
    assert_eq!(session.psx_tty_trace().unwrap(), full);
    FamilyCommand::Psx(PsxCommand::ClearTtyTrace)
        .apply(&mut session)
        .unwrap();
    let clear = session.psx_tty_trace().unwrap();
    assert!(clear.epoch > full.epoch && clear.entries.is_empty());
    session.load_bytes(StateContext::File, &saved).unwrap();
    let loaded = session.psx_tty_trace().unwrap();
    assert!(loaded.epoch > clear.epoch);
    let _ = run_with_phase(&mut session, ExecutionPhase::Speculative);
    assert_eq!(session.psx_tty_trace().unwrap(), loaded);
    session.load_bytes(StateContext::File, &saved).unwrap();
    assert!(run(&mut session).0.is_none());
    assert_eq!(session.psx_tty_trace().unwrap().entries, full.entries);
    session.reset(ResetKind::PowerOn).unwrap();
    assert!(session.psx_tty_trace().unwrap().entries.is_empty());
    session.set_psx_tty_trace(None).unwrap();
    assert!(!session.armed());
}

fn sound_session() -> PsxSession {
    let mut code = INIT_RAM.to_vec();
    code.push(0x3c08_1f80); // LUI t0, 0x1f80
    let mut store = |offset: u32, value: u32| {
        code.extend([
            0x3c09_0000 | (value >> 16),
            0x3529_0000 | (value & 0xffff),
            0xad09_0000 | offset,
        ]);
    };
    store(0x1014, 0x2009_31e1);
    for voice in 0..24 {
        store(0x1c04 + 16 * voice, 0x0400_1000 + voice);
    }
    store(0x1d70, 0x7fff_2000); // voice 23
    store(0x1d74, 0x0400_0000); // fixed cursor after decoder fills
    store(0x1d78, 0x1fc0_000f); // sustain after the first decay step
    store(0x1d7c, 0xffff_0000);
    store(0x1c08, 0x0000_7f00); // frozen attack on voice 0
    store(0x1c18, 0x0000_00f0); // slow decay on voice 1
    store(0x1d80, 0x4000_1000);
    store(0x1d84, 0xfffe_0123);
    store(0x1d90, 0x0080_0003);
    store(0x1d94, 0x0001_0001);
    store(0x1d98, 0x0080_8000);
    store(0x1da0, 0xe000_0000);
    store(0x1da8, 0xc081_0000);
    store(0x1d88, 0x0080_0003);
    code.extend([0x1000_ffff, 0]);
    boot(encode_firmware(&code, &[]))
}

#[test]
fn spu_snapshot_reports_live_envelopes_mixer_and_all_voice_masks() {
    let mut session = sound_session();
    let reset = session.psx_spu();
    assert!(reset.muted() && !reset.enabled() && !reset.reverb_writes());
    assert!(
        reset
            .voices
            .iter()
            .all(|voice| voice.phase == PsxAdsrPhase::Release)
    );
    assert!(run(&mut session).0.is_none());
    let before = session.state_hash().unwrap();
    let spu = session.psx_ext().unwrap().psx_spu();
    assert!(spu.enabled() && !spu.muted() && spu.reverb_writes());
    assert_eq!(spu.status & 0x3f, 1);
    assert_eq!(spu.master_volume, [0x1000, 0x4000]);
    assert_eq!(spu.current_master_volume, [0x2000, i16::MIN]);
    assert_eq!(spu.reverb_volume, [0x123, -2]);
    assert_eq!(spu.reverb_base, 0x70000);
    assert!((0x70000..0x80000).contains(&spu.reverb_current));
    for (n, voice) in spu.voices.iter().enumerate() {
        assert_eq!(voice.start, 0x2000);
        assert_eq!(voice.noise, matches!(n, 0 | 16));
        assert_eq!(voice.reverb, matches!(n, 15 | 23));
        assert_eq!(voice.pitch_modulated, matches!(n, 1 | 23));
        if n != 23 {
            assert_eq!(usize::from(voice.pitch), 0x1000 + n);
        }
    }
    assert_eq!(spu.voices[0].phase, PsxAdsrPhase::Attack);
    assert_eq!(spu.voices[1].phase, PsxAdsrPhase::Decay);
    assert_eq!(spu.voices[2].phase, PsxAdsrPhase::Release);
    let voice = spu.voices[23];
    assert_eq!(voice.volume, [0x2000, 0x7fff]);
    assert_eq!(voice.current_volume, [0x4000, -2]);
    assert_eq!(voice.adsr, [0xf, 0x1fc0]);
    assert_eq!(voice.phase, PsxAdsrPhase::Sustain);
    assert!(voice.level > 0);
    assert_eq!(
        (voice.pitch, voice.current, voice.repeat),
        (0, 0x2008, 0x7fff8)
    );
    assert_eq!(session.psx_spu(), spu);
    assert_eq!(session.state_hash().unwrap(), before);
}

#[test]
fn sound_ram_view_agrees_with_peek_and_never_wraps() {
    let mut session = sound_session();
    session.edit_memory(SOUND, 0, &[1, 2, 3]).unwrap();
    session.edit_memory(SOUND, 0x7fffe, &[0x34, 0xfe]).unwrap();
    let before = session.state_hash().unwrap();
    let mut end = [0; 2];
    session.peek(SOUND, 0x7fffe, &mut end).unwrap();
    let ram = session.psx_sound_ram();
    assert_eq!(ram.bytes.len(), 512 * 1024);
    assert_eq!(ram.word(0), Some(0x0201));
    assert_eq!(ram.word(1), Some(0x0302));
    assert_eq!(ram.word(0x7fffe), Some(0xfe34));
    assert_eq!(ram.word(0x7fffe), Some(u16::from_le_bytes(end)));
    for at in [0x7ffff, 0x80000, usize::MAX] {
        assert_eq!(ram.word(at), None);
    }
    assert_eq!(session.state_hash().unwrap(), before);
}

/// Queue `Getparam` while `Setfilter` is still running. Neither response is
/// enabled in the interrupt mask. Acknowledge only the first one.
fn cd_session() -> PsxSession {
    let mut code = INIT_RAM.to_vec();
    code.extend([
        0x3c08_1f80,
        0x3c09_0002,
        0x3529_0843,
        0xad09_1018,
        0x3409_0003,
        0xa109_1800,
        0xa109_1801, // bank 3 volume
        0xa100_1800,
        0x3409_0012,
        0xa109_1802,
        0x3409_0034,
        0xa109_1802,
        0x3409_000d,
        0xa109_1801, // Setfilter
        0x3409_000f,
        0xa109_1801, // Getparam
        0x9109_1800,
        0,
        0x3129_0020,
        0x1120_fffc,
        0, // wait for result
        0x3409_0001,
        0xa109_1800,
        0x3409_001f,
        0xa109_1803, // ACK
        0x1000_ffff,
        0,
    ]);
    boot(encode_firmware(&code, &[]))
}

#[test]
fn cd_trace_records_controller_acceptance_and_masked_replies_at_device_edges() {
    let mut plain = cd_session();
    let mut session = cd_session();
    session.set_psx_cd_trace(Some(4)).unwrap();
    assert_eq!(run(&mut session), run(&mut plain));
    let trace = session.psx_cd_trace().unwrap();
    assert_eq!((trace.total_recorded, trace.dropped), (4, 0));
    let tick = session.machine().board().timebase().system_clock();
    for (pair, number, params, result) in [
        (&trace.entries[..2], 0x0d, &[0x12, 0x34][..], &[0][..]),
        (
            &trace.entries[2..],
            0x0f,
            &[][..],
            &[0, 0x20, 0, 0x12, 0x34][..],
        ),
    ] {
        let [
            PsxCdEvent::Command {
                at,
                number: command,
                parameters,
            },
            PsxCdEvent::Interrupt {
                at: reply,
                kind,
                response,
            },
        ] = pair
        else {
            panic!("expected command followed by response");
        };
        assert_eq!((*command, parameters.as_slice()), (number, params));
        assert_eq!((*kind, response.as_slice()), (3, result));
        assert_eq!(reply.edge - at.edge, 0x5cf4 * tick);
    }
    assert_eq!(session.psx_cd_trace().unwrap(), trace);
    assert_eq!(session.psx_cd_sector(0), None);
    assert_eq!(session.psx_cd_sector(usize::MAX), None);
    assert_eq!(plain.cut(), session.cut());
    assert_eq!(plain.digests().unwrap(), session.digests().unwrap());
    assert_eq!(plain.state_hash().unwrap(), session.state_hash().unwrap());
    let expected = plain.save_bytes(StateContext::File).unwrap();
    let actual = session.save_bytes(StateContext::File).unwrap();
    assert_eq!(expected.len(), actual.len());
    assert_eq!(expected.iter().zip(&actual).position(|(a, b)| a != b), None);
}

#[test]
fn cd_trace_rewinds_evicted_entries_and_counts() {
    let mut observer = PsxObserver::default();
    observer.cd.reset(1);
    let start = observer.mark();
    let entry = |edge| PsxCdEvent::Interrupt {
        at: Time::psx(edge),
        kind: 1,
        response: vec![0x22],
    };
    observer.cd.record(entry(1));
    let full = observer.mark();
    for edge in 2..100 {
        observer.cd.record(entry(edge));
    }
    observer.rewind(&full);
    let restored = observer.cd.view(0).unwrap();
    assert_eq!(restored.entries, [entry(1)]);
    assert_eq!((restored.total_recorded, restored.dropped), (1, 0));
    observer.rewind(&start);
    assert!(observer.cd.entries.is_empty());
    assert_eq!(observer.cd.total, 0);
}

#[test]
fn cd_trace_excludes_the_breakpoint_instruction_until_resume() {
    let mut session = cd_session();
    session.set_psx_cd_trace(Some(1)).unwrap();
    // The store of Setfilter is instruction 18, counting from zero.
    let id = session.set_rule(breakpoint(BASE + 18 * 4)).unwrap();
    assert_eq!(stop(&mut session).stops[0].rule_id, id);
    assert_eq!(session.psx_cd_trace().unwrap().total_recorded, 0);
    assert!(run(&mut session).0.is_none());
    let trace = session.psx_cd_trace().unwrap();
    assert_eq!((trace.total_recorded, trace.dropped), (4, 3));
    let mut plain = cd_session();
    plain.set_psx_cd_trace(Some(1)).unwrap();
    assert!(run(&mut plain).0.is_none());
    assert_eq!(plain.psx_cd_trace().unwrap(), trace);
    assert_eq!(session.state_hash().unwrap(), plain.state_hash().unwrap());
}

#[test]
fn cd_trace_across_watch_stops_matches_uninterrupted_execution() {
    let mut plain = cd_session();
    let mut stopped = cd_session();
    for session in [&mut plain, &mut stopped] {
        session.set_psx_cd_trace(Some(4)).unwrap();
    }
    let id = stopped
        .set_rule(watch(bus_filter(
            0x1f80_1801..=0x1f80_1801,
            AccessKind::Write,
        )))
        .unwrap();
    for expected in [0, 1, 1] {
        assert_eq!(stop(&mut stopped).stops[0].rule_id, id);
        assert_eq!(stopped.psx_cd_trace().unwrap().total_recorded, expected);
    }
    stopped.clear_rule(id).unwrap();
    assert!(run(&mut stopped).0.is_none());
    assert!(run(&mut plain).0.is_none());
    assert_eq!(stopped.psx_cd_trace(), plain.psx_cd_trace());
    assert_eq!(stopped.state_hash().unwrap(), plain.state_hash().unwrap());
}

#[test]
fn cd_trace_is_bounded_opt_in_and_tracks_the_retained_timeline() {
    use top_host_api::{FamilyCommand, PsxCommand};

    let mut session = cd_session();
    let saved = session.save_bytes(StateContext::File).unwrap();
    assert_eq!(session.psx_cd_trace(), None);
    assert_eq!(session.clear_psx_cd_trace(), Err(DebugError::Unavailable));
    let enable = FamilyCommand::Psx(PsxCommand::CdTrace(Some(1)));
    assert!(!enable.requires_pause());
    enable.clone().apply(&mut session).unwrap();
    assert!(session.armed());
    assert!(run(&mut session).0.is_none());
    let full = session.psx_cd_trace().unwrap();
    assert_eq!(
        (full.entries.len(), full.dropped, full.total_recorded),
        (1, 3, 4)
    );
    for invalid in [0, MAX_TRACE_CAPACITY + 1] {
        assert_eq!(
            session.set_psx_cd_trace(Some(invalid)),
            Err(DebugError::InvalidTarget)
        );
    }
    enable.apply(&mut session).unwrap();
    assert_eq!(session.psx_cd_trace().unwrap(), full);
    FamilyCommand::Psx(PsxCommand::ClearCdTrace)
        .apply(&mut session)
        .unwrap();
    let clear = session.psx_cd_trace().unwrap();
    assert!(clear.epoch > full.epoch);
    assert_eq!((clear.total_recorded, clear.dropped), (0, 0));
    session.load_bytes(StateContext::File, &saved).unwrap();
    let loaded = session.psx_cd_trace().unwrap();
    assert!(loaded.epoch > clear.epoch);
    assert!(
        run_with_phase(&mut session, ExecutionPhase::Speculative)
            .0
            .is_none()
    );
    assert_eq!(session.psx_cd_trace().unwrap(), loaded);
    session.load_bytes(StateContext::File, &saved).unwrap();
    assert!(run(&mut session).0.is_none());
    assert_eq!(session.psx_cd_trace().unwrap().entries, full.entries);
    session.reset(ResetKind::PowerOn).unwrap();
    let power = session.psx_cd_trace().unwrap();
    assert!(power.epoch > loaded.epoch && power.entries.is_empty());
    session.set_psx_kernel_trace(Some(1)).unwrap();
    session.set_psx_cd_trace(None).unwrap();
    assert!(session.armed());
    assert_eq!(session.psx_cd_trace(), None);
    session.set_psx_kernel_trace(None).unwrap();
    assert!(!session.armed());
}

#[test]
fn cd_trace_includes_an_immediate_lid_irq_only_once() {
    let mut session = cd_session();
    session.set_psx_cd_trace(Some(2)).unwrap();
    session.media().unwrap().set_ejected(true).unwrap();
    session.media().unwrap().set_ejected(false).unwrap();
    assert!(matches!(session.psx_cd_trace().unwrap().entries.as_slice(),
        [PsxCdEvent::Interrupt { at, kind: 5, response }] if *at == Time::psx(0) && response.len() == 2));
}

#[test]
fn cd_trace_records_a_fresh_open_lid_irq_on_each_reset_press() {
    use top_host_api::{DeviceInput, DevicePath};

    let mut session = cd_session();
    session.set_psx_cd_trace(Some(4)).unwrap();
    session.media().unwrap().set_ejected(true).unwrap();
    session.reset(ResetKind::Soft).unwrap();
    for actions in [1, 1, 0, 1] {
        let input = DeviceInput {
            actions,
            ..DeviceInput::default()
        };
        session
            .device_event(None, DevicePath::CONSOLE, &input)
            .unwrap();
    }
    let trace = session.psx_cd_trace().unwrap();
    assert_eq!((trace.total_recorded, trace.dropped), (4, 0));
    for entry in trace.entries {
        assert_eq!(
            entry,
            PsxCdEvent::Interrupt {
                at: Time::psx(0),
                kind: 5,
                response: vec![0x11, 0x08],
            }
        );
    }
}

#[test]
fn cd_trace_records_the_power_on_lid_response_but_never_replays_a_saved_one() {
    let mut session = cd_session();
    session.set_psx_cd_trace(Some(2)).unwrap();
    session.media().unwrap().set_ejected(true).unwrap();
    let opened = session.psx_cd_trace().unwrap();
    session.reset(ResetKind::PowerOn).unwrap();
    let power = session.psx_cd_trace().unwrap();
    assert!(power.epoch > opened.epoch);
    assert_eq!((power.total_recorded, power.dropped), (1, 0));
    assert_eq!(power.entries, opened.entries);
    let saved = session.save_bytes(StateContext::File).unwrap();
    session.load_bytes(StateContext::File, &saved).unwrap();
    let loaded = session.psx_cd_trace().unwrap();
    assert!(loaded.epoch > power.epoch);
    assert!(loaded.entries.is_empty());
    assert_eq!((loaded.total_recorded, loaded.dropped), (0, 0));
}

#[test]
fn cd_sector_view_distinguishes_mode1_xa_forms_and_damaged_copies() {
    let mut raw = [0; mode2::SECTOR_BYTES];
    raw[..12].copy_from_slice(&mode2::SYNC);
    raw[12..16].copy_from_slice(&[0x01, 0x23, 0x45, 1]);
    raw[16..24].copy_from_slice(&[3, 4, 8, 0x11, 3, 4, 8, 0x11]);
    let first = sector_view(&raw);
    assert_eq!(first.subheaders, None);
    assert_eq!(first.payload, Some(&raw[16..2064]));
    raw[15] = 2;
    for (submode, end) in [(8, 2072), (0x64, 2348)] {
        raw[18] = submode;
        raw[22] = submode;
        raw[end - 1] = 0xfe;
        raw[end] = 0xff;
        let view = sector_view(&raw);
        assert_eq!(view.header, [0x01, 0x23, 0x45, 2]);
        assert_eq!(
            view.xa(),
            Some(PsxXaSubheader {
                file: 3,
                channel: 4,
                submode,
                coding: 0x11
            })
        );
        assert_eq!(view.payload, Some(&raw[24..end]));
    }
    raw[21] ^= 1;
    let damaged = sector_view(&raw);
    assert_eq!(damaged.xa(), None);
    assert_eq!(damaged.subheaders.unwrap()[1].channel, 5);
    assert_eq!(damaged.payload, Some(&raw[16..]));
    raw[1] = 0;
    let invalid = sector_view(&raw);
    assert_eq!((invalid.subheaders, invalid.payload), (None, None));
}
