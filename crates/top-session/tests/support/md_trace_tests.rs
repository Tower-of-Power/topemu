// SPDX-License-Identifier: MPL-2.0
//! B8 bounded dual-CPU instruction trace logger tests for stand-alone MD.
use super::{fixture, *};
use crate::{DebugSession, EffectJournal, M68K, M68K_SPACE, Z80};
use core::num::NonZeroU8;
use top_host_api::{
    AccessKind, AccessPhase, AccessSpace, CoreSession, DebugError, ExecutionPhase,
    MAX_TRACE_CAPACITY, Probe, Rule, RuleAction, RuleOptions, RuleSelector, RuleTrigger,
    RunControl, RunOutcome, StateContext, StateSource, StepUnit, TraceConfig, TraceCpuMask,
    TraceRegisters,
};

/// Self-authored synthetic dual-CPU ROM:
/// - 68000 executes:
///   - `0x0100`: `MOVEQ #1, D0`         (`70 01`)
///   - `0x0102`: `MOVEQ #2, D1`         (`72 02`)
///   - `0x0104`: `MOVE.L #$12345678,D2` (`24 3C 12 34 56 78`)
///   - `0x010A`: `MOVE.W D0, $FF0000.L` (`33 C0 00 FF 00 00`)
///   - boots Z80 with `INC A; LD B, $52; LD HL, $1234; JR -2`
///   - loops `ADDQ.L #1, D0; BRA.S -4`
fn dual_cpu_rom() -> Vec<u8> {
    let mut rom = fixture::header();
    fixture::emit(
        &mut rom,
        &[
            0x7001, // 0x0100: MOVEQ #1, D0
            0x7202, // 0x0102: MOVEQ #2, D1
            0x243c, 0x1234, 0x5678, // 0x0104: MOVE.L #$12345678, D2
            0x33c0, 0x00ff, 0x0000, // 0x010A: MOVE.W D0, $00FF0000.L
        ],
    );
    fixture::sound_boot(
        &mut rom,
        &[
            0x3c, // 0x0000: INC A
            0x06, 0x52, // 0x0001: LD B, $52
            0x21, 0x34, 0x12, // 0x0003: LD HL, $1234
            0x18, 0xfe, // 0x0006: JR $0006
        ],
    );
    fixture::emit(
        &mut rom,
        &[
            0x5280, // ADDQ.L #1, D0
            0x60fc, // BRA.S -4
        ],
    );
    rom
}

fn new_session(rom: &[u8], id: u64) -> DebugSession {
    DebugSession::new(fixture::machine(Board::EARLY_NTSC, rom, id))
}

fn new_sink() -> Sink {
    Sink {
        first: 0,
        frames: Vec::new(),
    }
}

fn run_phase(session: &mut DebugSession, audio: &mut Sink, phase: ExecutionPhase) -> RunOutcome {
    session.run_frame(
        RunControl {
            video: true,
            audio: phase == ExecutionPhase::Retained,
            audio_never_needed: false,
            phase,
        },
        &mut FrameOutputs {
            video: VideoOut::None,
            audio,
            effects: &mut Effects,
        },
    )
}

fn run_retained_frame(session: &mut DebugSession, audio: &mut Sink) -> RunOutcome {
    run_phase(session, audio, ExecutionPhase::Retained)
}

fn save_bytes(session: &mut DebugSession, ctx: StateContext) -> Vec<u8> {
    let mut buf = crate::state::Buffer(Vec::new());
    session.save_state(ctx, &mut buf).unwrap();
    buf.0
}

#[test]
fn trace_disabled_by_default_and_validates_config_bounds() {
    let rom = dual_cpu_rom();
    let mut session = new_session(&rom, 1);

    assert_eq!(session.trace_config(), None);
    assert!(!session.staging.debug.tracing());
    assert_eq!(session.clear_trace_log(), Err(DebugError::Unavailable));
    let view = session.trace_log().unwrap();
    assert_eq!(view.config, None);
    assert!(view.entries.is_empty());
    assert_eq!(view.total_recorded, 0);
    assert_eq!(view.dropped, 0);

    // Invalid configs must be rejected with InvalidTarget.
    for bad in [
        TraceConfig {
            capacity: 0,
            ..TraceConfig::default()
        },
        TraceConfig {
            capacity: MAX_TRACE_CAPACITY + 1,
            ..TraceConfig::default()
        },
        TraceConfig {
            cpus: TraceCpuMask::NONE,
            ..TraceConfig::default()
        },
        TraceConfig {
            cpus: TraceCpuMask::from_bits(0b100),
            ..TraceConfig::default()
        },
    ] {
        assert_eq!(
            session.set_trace_logging(Some(bad)),
            Err(DebugError::InvalidTarget)
        );
        assert_eq!(session.trace_config(), None);
    }

    // Hard ceiling itself is admitted cleanly.
    let max_cfg = TraceConfig {
        capacity: MAX_TRACE_CAPACITY,
        cpus: TraceCpuMask::BOTH,
        capture_registers: false,
    };
    session.set_trace_logging(Some(max_cfg)).unwrap();
    assert_eq!(session.trace_config(), Some(max_cfg));

    // A later invalid reconfiguration leaves the active config intact.
    assert_eq!(
        session.set_trace_logging(Some(TraceConfig {
            capacity: 0,
            ..max_cfg
        })),
        Err(DebugError::InvalidTarget)
    );
    assert_eq!(session.trace_config(), Some(max_cfg));
}

#[test]
fn trace_dual_cpu_chronological_order_bytes_and_formatting() {
    let rom = dual_cpu_rom();
    let mut session = new_session(&rom, 1);
    session
        .symbols()
        .add_map("dual.sym", "m68k 000100 entry\nz80 0000 sound_entry\n")
        .unwrap();
    session
        .set_trace_logging(Some(TraceConfig {
            capacity: 16_384,
            cpus: TraceCpuMask::BOTH,
            capture_registers: false,
        }))
        .unwrap();

    let mut audio = new_sink();
    assert_eq!(
        run_retained_frame(&mut session, &mut audio),
        RunOutcome::FrameDone
    );

    let log = session.trace_log().unwrap();
    assert!(!log.entries.is_empty());
    assert!(log.entries.iter().any(|e| e.source == M68K));
    assert!(log.entries.iter().any(|e| e.source == Z80));
    assert!(log.entries.iter().all(|e| e.registers.is_none()));

    // Verify strict sequence monotonicity and chronological dual-CPU ordering.
    for pair in log.entries.windows(2) {
        let [a, b] = pair else { unreachable!() };
        assert_eq!(b.seq, a.seq + 1);
        let rank = |s| u8::from(s != M68K);
        assert!(
            (a.cut.edge, rank(a.source)) <= (b.cut.edge, rank(b.source)),
            "out of chronological order: {a:?} followed by {b:?}"
        );
    }

    // Verify multi-word 68000 instruction bytes and formatting with symbols.
    let m68k_long = log
        .entries
        .iter()
        .find(|e| e.source == M68K && e.pc == 0x0104)
        .expect("68000 MOVE.L #$12345678,D2 traced");
    assert_eq!(
        m68k_long.instruction_bytes(),
        &[0x24, 0x3c, 0x12, 0x34, 0x56, 0x78]
    );
    let formatted_m68k = session.format_trace_entry(m68k_long).unwrap();
    assert!(
        formatted_m68k.contains("m68k 000104 entry+$4  24 3C 12 34 56 78  MOVE.L #$12345678,D2"),
        "unexpected m68k line: {formatted_m68k}"
    );

    // Verify Z80 multi-byte instruction bytes and formatting with symbols.
    let z80_ld_hl = log
        .entries
        .iter()
        .find(|e| e.source == Z80 && e.pc == 0x0003)
        .expect("Z80 LD HL,$1234 traced");
    assert_eq!(z80_ld_hl.instruction_bytes(), &[0x21, 0x34, 0x12]);
    let formatted_z80 = session.format_trace_entry(z80_ld_hl).unwrap();
    assert!(
        formatted_z80.contains("z80 0003 sound_entry+$3  21 34 12  LD HL,$1234"),
        "unexpected z80 line: {formatted_z80}"
    );
}

#[test]
fn trace_cpu_filter_mask_m68k_z80_and_both() {
    let rom = dual_cpu_rom();
    for mask in [TraceCpuMask::M68K, TraceCpuMask::Z80, TraceCpuMask::BOTH] {
        let mut session = new_session(&rom, 1);
        session
            .set_trace_logging(Some(TraceConfig {
                capacity: 4_096,
                cpus: mask,
                capture_registers: false,
            }))
            .unwrap();
        let mut audio = new_sink();
        assert_eq!(
            run_retained_frame(&mut session, &mut audio),
            RunOutcome::FrameDone
        );
        let log = session.trace_log().unwrap();
        assert!(!log.entries.is_empty());
        let has_m68k = log.entries.iter().any(|e| e.source == M68K);
        let has_z80 = log.entries.iter().any(|e| e.source == Z80);
        assert_eq!(has_m68k, mask.contains(TraceCpuMask::M68K));
        assert_eq!(has_z80, mask.contains(TraceCpuMask::Z80));
    }
}

#[test]
fn trace_register_capture_on_and_off() {
    let rom = dual_cpu_rom();
    let mut session = new_session(&rom, 1);
    session
        .set_trace_logging(Some(TraceConfig {
            capacity: 16_384,
            cpus: TraceCpuMask::BOTH,
            capture_registers: true,
        }))
        .unwrap();
    let mut audio = new_sink();
    assert_eq!(
        run_retained_frame(&mut session, &mut audio),
        RunOutcome::FrameDone
    );
    let log = session.trace_log().unwrap();
    assert!(log.entries.iter().all(|e| e.registers.is_some()));

    // At 0x0104 (after MOVEQ #1,D0 and MOVEQ #2,D1), D0 == 1 and D1 == 2.
    let at_104 = log
        .entries
        .iter()
        .find(|e| e.source == M68K && e.pc == 0x0104)
        .expect("m68k 0x0104");
    match at_104.registers {
        Some(TraceRegisters::M68k { d, .. }) => {
            assert_eq!(d[0], 1);
            assert_eq!(d[1], 2);
        }
        other => panic!("expected M68k registers, got {other:?}"),
    }
    let formatted = session.format_trace_entry(at_104).unwrap();
    assert!(
        formatted.contains(" | SR="),
        "missing register section: {formatted}"
    );
    assert!(formatted.contains("D0=00000001 D1=00000002"));

    // At Z80 0x0003 (after LD B,$52 at 0x0001), B == 0x52.
    let z80_at_3 = log
        .entries
        .iter()
        .find(|e| e.source == Z80 && e.pc == 0x0003)
        .expect("z80 0x0003");
    match z80_at_3.registers {
        Some(TraceRegisters::Z80 { bc, .. }) => {
            assert_eq!(bc >> 8, 0x52);
        }
        other => panic!("expected Z80 registers, got {other:?}"),
    }
}

#[test]
fn trace_bounded_ring_eviction_and_dropped_accounting() {
    let rom = dual_cpu_rom();
    let mut session = new_session(&rom, 1);
    let capacity = 32;
    session
        .set_trace_logging(Some(TraceConfig {
            capacity,
            cpus: TraceCpuMask::BOTH,
            capture_registers: false,
        }))
        .unwrap();
    let mut audio = new_sink();
    assert_eq!(
        run_retained_frame(&mut session, &mut audio),
        RunOutcome::FrameDone
    );
    let log = session.trace_log().unwrap();
    assert_eq!(log.entries.len(), capacity);
    assert!(log.dropped > 0);
    assert_eq!(log.total_recorded, log.dropped + capacity as u64);
    assert_eq!(log.entries[0].seq, log.dropped);
    assert_eq!(log.entries.last().unwrap().seq + 1, log.total_recorded);
}

fn install_coexistence_rules(session: &mut DebugSession) -> (u64, u64, u64) {
    let bp = session
        .set_rule(Rule {
            source: M68K,
            selector: RuleSelector::Instruction { pc: 0x0104 },
        })
        .unwrap();
    let cond = session
        .set_rule(Rule {
            source: M68K,
            selector: RuleSelector::Conditional {
                trigger: RuleTrigger::Pc(0x010a),
                options: RuleOptions {
                    condition: Some("m68k.D2 == $12345678".into()),
                    action: RuleAction::Stop,
                    every: None,
                    once: true,
                },
            },
        })
        .unwrap();
    let watchpoint = session
        .set_rule(Rule {
            source: M68K,
            selector: RuleSelector::Access {
                space: AccessSpace::Architectural(M68K_SPACE),
                addresses: 0x00ff_0000..=0x00ff_0001,
                kind: AccessKind::Write,
                lanes: 3,
                phase: AccessPhase::Post,
                value: Some(1),
                status: None,
                action: RuleAction::Stop,
            },
        })
        .unwrap();
    (bp, cond, watchpoint)
}

fn run_coexistence_fields(
    combined: &mut DebugSession,
    combined_audio: &mut Sink,
) -> Vec<FrameDigests> {
    let (bp, cond, watchpoint) = install_coexistence_rules(combined);
    let z80_bp = combined
        .set_rule(Rule {
            source: Z80,
            selector: RuleSelector::Instruction { pc: 0x0001 },
        })
        .unwrap();
    let (
        mut saw_bp,
        mut saw_cond,
        mut saw_watchpoint,
        mut saw_step,
        mut saw_z80_bp,
        mut saw_z80_step,
    ) = (false, false, false, false, false, false);
    let mut combined_digests = Vec::new();
    while combined_digests.len() < 2 {
        match run_retained_frame(combined, combined_audio) {
            RunOutcome::FrameDone => combined_digests.push(combined.digests().unwrap()),
            RunOutcome::Stopped(stop) => {
                for s in &stop.stops {
                    if s.rule_id == bp {
                        saw_bp = true;
                        combined.clear_rule(bp).unwrap();
                        combined
                            .step(StepUnit::Instruction { master: M68K })
                            .unwrap();
                    } else if s.rule_id == cond {
                        saw_cond = true;
                    } else if s.rule_id == watchpoint {
                        saw_watchpoint = true;
                        combined.clear_rule(watchpoint).unwrap();
                    } else if s.rule_id == z80_bp {
                        saw_z80_bp = true;
                        combined.clear_rule(z80_bp).unwrap();
                        combined
                            .step(StepUnit::Instruction { master: Z80 })
                            .unwrap();
                    } else if matches!(
                        s.detail,
                        top_host_api::StopDetail::Step(StepUnit::Instruction { master })
                            if master == M68K
                    ) {
                        saw_step = true;
                    } else if matches!(
                        s.detail,
                        top_host_api::StopDetail::Step(StepUnit::Instruction { master })
                            if master == Z80
                    ) {
                        saw_z80_step = true;
                    }
                }
                if stop.field_finalized {
                    combined_digests.push(combined.digests().unwrap());
                }
            }
        }
    }
    assert!(saw_bp && saw_step && saw_cond && saw_watchpoint && saw_z80_bp && saw_z80_step);
    combined_digests
}

#[test]
fn trace_coexists_with_breakpoints_conditionals_watchpoints_steps_and_matches_play() {
    let rom = dual_cpu_rom();
    let trace_cfg = TraceConfig {
        capacity: 4_096,
        cpus: TraceCpuMask::BOTH,
        capture_registers: true,
    };

    let mut play = new_session(&rom, 1);
    let mut play_audio = new_sink();

    let mut traced = new_session(&rom, 2);
    traced.set_trace_logging(Some(trace_cfg)).unwrap();
    let mut traced_audio = new_sink();

    let mut combined = new_session(&rom, 3);
    combined.set_trace_logging(Some(trace_cfg)).unwrap();
    let mut combined_audio = new_sink();

    let mut play_digests = Vec::new();
    let mut traced_digests = Vec::new();
    for _ in 0..2 {
        assert_eq!(
            run_retained_frame(&mut play, &mut play_audio),
            RunOutcome::FrameDone
        );
        play_digests.push(play.digests().unwrap());
        assert_eq!(
            run_retained_frame(&mut traced, &mut traced_audio),
            RunOutcome::FrameDone
        );
        traced_digests.push(traced.digests().unwrap());
    }
    let combined_digests = run_coexistence_fields(&mut combined, &mut combined_audio);

    assert_eq!(play.cut(), traced.cut());
    assert_eq!(play.cut(), combined.cut());
    assert_eq!(play.state_hash().unwrap(), traced.state_hash().unwrap());
    assert_eq!(play.state_hash().unwrap(), combined.state_hash().unwrap());
    assert_eq!(play_digests, traced_digests);
    assert_eq!(play_digests, combined_digests);
    assert_eq!(play_audio.frames, traced_audio.frames);
    assert_eq!(play_audio.frames, combined_audio.frames);
    assert_eq!(
        save_bytes(&mut play, StateContext::File),
        save_bytes(&mut traced, StateContext::File)
    );
    assert_eq!(
        save_bytes(&mut play, StateContext::File),
        save_bytes(&mut combined, StateContext::File)
    );
    assert_eq!(
        save_bytes(&mut play, StateContext::SameInstance),
        save_bytes(&mut traced, StateContext::SameInstance)
    );

    let traced_log = traced.trace_log().unwrap();
    let combined_log = combined.trace_log().unwrap();
    for entry in traced_log.entries.iter().chain(&combined_log.entries) {
        assert!(
            entry.bytes[usize::from(entry.len)..]
                .iter()
                .all(|&b| b == 0)
        );
    }
    assert_eq!(traced_log.total_recorded, combined_log.total_recorded);
    assert_eq!(traced_log.dropped, combined_log.dropped);
    assert_eq!(traced_log.entries, combined_log.entries);
}

#[test]
fn trace_ignores_provisional_speculative_replay_and_run_ahead_passes() {
    let rom = dual_cpu_rom();
    let mut session = new_session(&rom, 1);
    session
        .set_trace_logging(Some(TraceConfig {
            capacity: 4_096,
            cpus: TraceCpuMask::BOTH,
            capture_registers: false,
        }))
        .unwrap();
    let mut audio = new_sink();
    assert_eq!(
        run_retained_frame(&mut session, &mut audio),
        RunOutcome::FrameDone
    );
    let baseline = session.trace_log().unwrap();
    assert!(!baseline.entries.is_empty());

    // Direct Speculative and Replay passes must not record anything.
    let mut scratch_audio = new_sink();
    assert_eq!(
        run_phase(
            &mut session,
            &mut scratch_audio,
            ExecutionPhase::Speculative
        ),
        RunOutcome::FrameDone
    );
    assert_eq!(session.trace_log().unwrap(), baseline);

    assert_eq!(
        run_phase(&mut session, &mut scratch_audio, ExecutionPhase::Replay),
        RunOutcome::FrameDone
    );
    assert_eq!(session.trace_log().unwrap(), baseline);

    // Run-ahead prediction must produce the exact same trace as retained-only execution.
    let mut plain = new_session(&rom, 2);
    let mut ahead = new_session(&rom, 3);
    let cfg = TraceConfig {
        capacity: 4_096,
        cpus: TraceCpuMask::BOTH,
        capture_registers: false,
    };
    plain.set_trace_logging(Some(cfg)).unwrap();
    ahead.set_trace_logging(Some(cfg)).unwrap();

    let mut plain_audio = new_sink();
    let mut ahead_audio = new_sink();
    let mut plain_journal = EffectJournal::default();
    let mut ahead_journal = EffectJournal::default();
    for field in 0..2 {
        assert_eq!(
            plain.run_native_field(
                None,
                &mut plain_journal,
                field,
                RUN,
                &mut FrameOutputs {
                    video: VideoOut::None,
                    audio: &mut plain_audio,
                    effects: &mut Effects,
                },
            ),
            RunOutcome::FrameDone
        );
        assert_eq!(
            ahead.run_native_field(
                NonZeroU8::new(2),
                &mut ahead_journal,
                field,
                RUN,
                &mut FrameOutputs {
                    video: VideoOut::None,
                    audio: &mut ahead_audio,
                    effects: &mut Effects,
                },
            ),
            RunOutcome::FrameDone
        );
    }
    assert_eq!(plain.trace_log().unwrap(), ahead.trace_log().unwrap());
}

#[test]
fn trace_integrity_mode_refuses_and_autoclears() {
    let rom = dual_cpu_rom();
    let mut session = new_session(&rom, 1);
    session
        .set_trace_logging(Some(TraceConfig::default()))
        .unwrap();
    let mut audio = new_sink();
    assert_eq!(
        run_retained_frame(&mut session, &mut audio),
        RunOutcome::FrameDone
    );
    assert!(!session.trace_log().unwrap().entries.is_empty());

    // Entering integrity mode disables and clears trace logging.
    session.set_integrity_mode(true).unwrap();
    assert!(!session.staging.debug.tracing());
    assert_eq!(session.trace_config(), None);
    assert_eq!(
        session.set_trace_logging(Some(TraceConfig::default())),
        Err(DebugError::Refused)
    );
    assert_eq!(session.set_trace_logging(None), Err(DebugError::Refused));
    assert_eq!(session.trace_log(), Err(DebugError::Refused));
    assert_eq!(session.clear_trace_log(), Err(DebugError::Refused));

    // Leaving integrity mode keeps trace disabled and cleared.
    session.set_integrity_mode(false).unwrap();
    assert_eq!(session.trace_config(), None);
    let after = session.trace_log().unwrap();
    assert_eq!(after.config, None);
    assert!(after.entries.is_empty());
    assert!(after.epoch >= 1);
}

#[test]
fn trace_is_unsupported_on_pbc() {
    let mut pbc = pbc_settings()
        .load_pbc(
            top_core::PbcHost::Md1,
            false,
            top_core::PbcMedia::card(Box::new([0x76])),
            NonZeroU64::MIN,
        )
        .unwrap();
    assert!(pbc.is_pbc());
    assert_eq!(pbc.trace_config(), None);
    assert_eq!(
        pbc.set_trace_logging(Some(TraceConfig::default())),
        Err(DebugError::Unsupported)
    );
    assert_eq!(pbc.set_trace_logging(None), Err(DebugError::Unsupported));
    assert_eq!(pbc.trace_log(), Err(DebugError::Unsupported));
    assert_eq!(pbc.clear_trace_log(), Err(DebugError::Unsupported));
}

#[test]
fn trace_lifecycle_clear_load_undo_rewind_detach_and_savestate_purity() {
    let rom = dual_cpu_rom();
    let mut session = new_session(&rom, 1);
    assert!(session.enable_rewind(16 * 1024 * 1024));
    session
        .set_trace_logging(Some(TraceConfig {
            capacity: 2_048,
            cpus: TraceCpuMask::BOTH,
            capture_registers: false,
        }))
        .unwrap();

    let mut audio = new_sink();
    assert_eq!(
        run_retained_frame(&mut session, &mut audio),
        RunOutcome::FrameDone
    );
    session.capture_rewind().unwrap();
    let slot_f1 = session.save_slot("f1").unwrap();
    let file_f1 = save_bytes(&mut session, StateContext::File);

    let log_f1 = session.trace_log().unwrap();
    assert!(!log_f1.entries.is_empty());
    let last_seq_f1 = log_f1.entries.last().unwrap().seq;

    // 1. Explicit clear_trace_log bumps epoch and clears entries while keeping tracing active.
    session.clear_trace_log().unwrap();
    let after_clear = session.trace_log().unwrap();
    assert!(after_clear.entries.is_empty());
    assert_eq!(after_clear.total_recorded, 0);
    assert_eq!(after_clear.dropped, 0);
    assert_eq!(after_clear.epoch, log_f1.epoch + 1);
    assert!(after_clear.config.is_some());

    // Run field 2; sequence numbers continue monotonically.
    assert_eq!(
        run_retained_frame(&mut session, &mut audio),
        RunOutcome::FrameDone
    );
    session.capture_rewind().unwrap();
    let log_f2 = session.trace_log().unwrap();
    assert!(!log_f2.entries.is_empty());
    assert!(log_f2.entries[0].seq > last_seq_f1);

    // 2. User rewind clears stale entries, bumps epoch, and keeps tracing enabled.
    session.rewind(1).unwrap();
    let rewind_cut = session.cut();
    let after_rewind = session.trace_log().unwrap();
    assert!(after_rewind.entries.is_empty());
    assert_eq!(after_rewind.epoch, log_f2.epoch + 1);
    assert!(after_rewind.config.is_some());
    let mut rewind_audio = Sink {
        first: session.system.audio_position(),
        frames: Vec::new(),
    };
    assert_eq!(
        run_retained_frame(&mut session, &mut rewind_audio),
        RunOutcome::FrameDone
    );
    let post_rewind_log = session.trace_log().unwrap();
    assert!(!post_rewind_log.entries.is_empty());
    assert!(post_rewind_log.entries[0].cut.edge >= rewind_cut.edge);

    // 3. Slot load clears stale entries and bumps epoch.
    session.load_slot(&slot_f1).unwrap();
    let after_load = session.trace_log().unwrap();
    assert!(after_load.entries.is_empty());
    assert_eq!(after_load.epoch, post_rewind_log.epoch + 1);
    assert!(after_load.config.is_some());

    // 4. Undo load clears stale entries and bumps epoch.
    let mut load_audio = Sink {
        first: session.system.audio_position(),
        frames: Vec::new(),
    };
    assert_eq!(
        run_retained_frame(&mut session, &mut load_audio),
        RunOutcome::FrameDone
    );
    assert!(!session.trace_log().unwrap().entries.is_empty());
    session.undo_load().unwrap();
    let after_undo = session.trace_log().unwrap();
    assert!(after_undo.entries.is_empty());
    assert_eq!(after_undo.epoch, after_load.epoch + 1);
    assert!(after_undo.config.is_some());

    // 5. Loading a savestate captured while trace was enabled into a fresh session keeps trace off.
    let mut fresh = new_session(&rom, 2);
    fresh
        .load_state(StateContext::File, StateSource::Bytes(&file_f1))
        .unwrap();
    assert_eq!(fresh.trace_config(), None);
    assert!(!fresh.staging.debug.tracing());

    // 6. Detach disables and clears trace, restoring zero-cost Play.
    session.staging.debug.detach();
    assert!(!session.staging.debug.tracing());
    assert_eq!(session.trace_config(), None);
    let after_detach = session.trace_log().unwrap();
    assert_eq!(after_detach.config, None);
    assert!(after_detach.entries.is_empty());
    assert_eq!(after_detach.epoch, after_undo.epoch + 1);
}

#[test]
fn trace_coexists_with_access_rules_and_last_writer_tracking() {
    let rom = dual_cpu_rom();
    let mut session = new_session(&rom, 1);
    session.set_last_writer_tracking(true).unwrap();
    session
        .set_trace_logging(Some(TraceConfig {
            capacity: 4_096,
            cpus: TraceCpuMask::BOTH,
            capture_registers: false,
        }))
        .unwrap();
    let exec_rule = session
        .set_rule(Rule {
            source: M68K,
            selector: RuleSelector::Access {
                space: AccessSpace::Architectural(M68K_SPACE),
                addresses: 0x010a..=0x010a,
                kind: AccessKind::Execute,
                lanes: 0,
                phase: AccessPhase::Post,
                value: None,
                status: None,
                action: RuleAction::Stop,
            },
        })
        .unwrap();

    let mut audio = new_sink();
    let RunOutcome::Stopped(stop) = run_retained_frame(&mut session, &mut audio) else {
        panic!("expected Execute access rule stop while tracing");
    };
    assert!(stop.stops.iter().any(|s| s.rule_id == exec_rule));
    let at_stop = session.trace_log().unwrap();
    assert!(
        at_stop
            .entries
            .iter()
            .any(|e| e.source == M68K && e.pc == 0x010a)
    );
    session.clear_rule(exec_rule).unwrap();

    // Finish the field unarmed with both last-writer tracking and trace enabled.
    assert_eq!(
        run_retained_frame(&mut session, &mut audio),
        RunOutcome::FrameDone
    );
    let log = session.trace_log().unwrap();
    assert!(log.total_recorded > at_stop.total_recorded);
    assert!(log.entries.iter().any(|e| e.source == M68K));
    assert!(log.entries.iter().any(|e| e.source == Z80));
    let work_ram = session
        .last_writer_storage(M68K_SPACE, 0x00ff_0000)
        .unwrap();
    assert!(matches!(
        session.last_writer(work_ram.0, work_ram.1).unwrap(),
        top_host_api::LastWriter::Covered { .. }
    ));
}
