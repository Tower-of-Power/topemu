// SPDX-License-Identifier: MPL-2.0
//! M3-6 bounded dual-CPU Code/Data Logger (CDL) tests for stand-alone MD.
use super::{fixture, *};
use crate::{DebugSession, EffectJournal, M68K, M68K_SPACE, Z80, Z80_SPACE};
use core::num::NonZeroU8;
use top_host_api::{
    AccessKind, AccessPhase, AccessSpace, AddressSpace, CdlConfig, CdlFlags, CdlSpaceSummary,
    CoreSession, DebugError, ExecutionPhase, Probe, Rule, RuleAction, RuleOptions, RuleSelector,
    RuleTrigger, RunControl, RunOutcome, StateContext, StateSource, StepUnit, TraceConfig,
    TraceCpuMask,
};

const ROM_SP: AddressSpace = AddressSpace(2);
const WORK_RAM_SP: AddressSpace = AddressSpace(3);
const SOUND_RAM_SP: AddressSpace = AddressSpace(4);
const VRAM_SP: AddressSpace = AddressSpace(5);
const CRAM_SP: AddressSpace = AddressSpace(6);
const VSRAM_SP: AddressSpace = AddressSpace(7);
const SRAM_SP: AddressSpace = AddressSpace(8);

/// Self-authored synthetic dual-CPU ROM exercising:
/// - 68000 ROM execution (`CODE` + `OPERAND` without `DATA_READ`) and ROM data reads (`0x0300..=0x0301`);
/// - 68000 Work RAM data write/read (`0x0020..=0x0021`);
/// - 68000 copying a 4-byte subroutine into Work RAM (`0x0100..=0x0103`), executing it via `JSR`,
///   then self-modifying its first word (`0x0100..=0x0101`) to trigger `MODIFIED_CODE` and
///   `ram_code_writes == 2`;
/// - Z80 Sound RAM execution (`CODE` + `OPERAND` without `DATA_READ`), Sound RAM data write/read
///   (`0x1000`), and Z80 banked ROM read (`$8304` -> ROM `0x0304`);
/// - Untouched ROM tail (`0x0310..0x0400`) remaining unclassified (`CdlFlags::NONE`).
fn cdl_dual_cpu_rom() -> Vec<u8> {
    let mut rom = fixture::header();
    fixture::emit(
        &mut rom,
        &[
            0x7001, // 0x0100: MOVEQ #1, D0 (2 bytes)
            0x243c, 0x1234, 0x5678, // 0x0102: MOVE.L #$12345678, D2 (6 bytes)
            0x3639, 0x0000, 0x0300, // 0x0108: MOVE.W $00000300.L, D3 (6 bytes)
            0x33c3, 0x00ff, 0x0020, // 0x010E: MOVE.W D3, $00FF0020.L (6 bytes)
            0x3839, 0x00ff, 0x0020, // 0x0114: MOVE.W $00FF0020.L, D4 (6 bytes)
            // 0x011A: MOVE.L #$70424E75, $00FF0100.L (10 bytes: copy MOVEQ #$42,D0 ; RTS)
            0x23fc, 0x7042, 0x4e75, 0x00ff, 0x0100,
            // 0x0124: JSR $00FF0100.L (6 bytes: execute copied Work RAM code)
            0x4eb9, 0x00ff, 0x0100,
            // 0x012A: MOVE.W #$4E71, $00FF0100.L (8 bytes: self-modify 2 bytes of RAM code)
            0x33fc, 0x4e71, 0x00ff, 0x0100,
        ],
    );
    fixture::sound_boot(
        &mut rom,
        &[
            0x3c, // 0x0000: INC A (1 byte)
            0x06, 0x52, // 0x0001: LD B, $52 (2 bytes)
            0x21, 0x00, 0x10, // 0x0003: LD HL, $1000 (3 bytes)
            0x36, 0x77, // 0x0006: LD (HL), $77 (2 bytes; Sound RAM write at 0x1000)
            0x3a, 0x00, 0x10, // 0x0008: LD A, ($1000) (3 bytes; Sound RAM read at 0x1000)
            0x3a, 0x04, 0x83, // 0x000B: LD A, ($8304) (3 bytes; banked ROM read at 0x0304)
            0x18, 0xfe, // 0x000E: JR $000E (2 bytes)
        ],
    );
    fixture::emit(
        &mut rom,
        &[
            0x5280, // ADDQ.L #1, D0
            0x60fc, // BRA.S -4
        ],
    );
    assert!(
        rom.len() <= 0x0300,
        "test ROM code outgrew 0x0300 data area"
    );
    rom.resize(0x0400, 0);
    rom[0x0300] = 0xaa;
    rom[0x0301] = 0x55;
    rom[0x0304] = 0x99;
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

fn expected_space_summary(space: AddressSpace, flags: &[CdlFlags]) -> CdlSpaceSummary {
    let mut summary = CdlSpaceSummary {
        space,
        total_bytes: flags.len() as u64,
        code_bytes: 0,
        operand_bytes: 0,
        data_read_bytes: 0,
        data_write_bytes: 0,
        modified_code_bytes: 0,
        unclassified_bytes: 0,
    };
    for &f in flags {
        if f.is_empty() {
            summary.unclassified_bytes += 1;
            continue;
        }
        if f.contains(CdlFlags::CODE) {
            summary.code_bytes += 1;
        }
        if f.contains(CdlFlags::OPERAND) {
            summary.operand_bytes += 1;
        }
        if f.contains(CdlFlags::DATA_READ) {
            summary.data_read_bytes += 1;
        }
        if f.contains(CdlFlags::DATA_WRITE) {
            summary.data_write_bytes += 1;
        }
        if f.contains(CdlFlags::MODIFIED_CODE) {
            summary.modified_code_bytes += 1;
        }
    }
    summary
}

#[test]
fn cdl_disabled_by_default_and_validates_config_and_read_bounds() {
    let rom = cdl_dual_cpu_rom();
    let mut session = new_session(&rom, 1);

    assert_eq!(session.cdl_config(), None);
    assert!(!session.staging.debug.cdl_active());
    assert_eq!(session.clear_cdl(), Err(DebugError::Unavailable));
    assert_eq!(session.cdl_read(ROM_SP, 0, 1), Err(DebugError::Unavailable));

    let empty = session.cdl_summary().unwrap();
    assert_eq!(empty.config, None);
    assert_eq!(empty.epoch, 0);
    assert_eq!(empty.ram_code_writes, 0);
    assert!(empty.spaces.is_empty());

    // Invalid CPU masks must be rejected without enabling CDL.
    for bad in [
        CdlConfig {
            cpus: TraceCpuMask::NONE,
        },
        CdlConfig {
            cpus: TraceCpuMask::from_bits(0b100),
        },
        CdlConfig {
            cpus: TraceCpuMask::from_bits(0xff),
        },
    ] {
        assert_eq!(
            session.set_cdl_logging(Some(bad)),
            Err(DebugError::InvalidTarget)
        );
        assert_eq!(session.cdl_config(), None);
        assert!(!session.staging.debug.cdl_active());
    }

    // Enable with default config (BOTH).
    session.set_cdl_logging(Some(CdlConfig::default())).unwrap();
    assert_eq!(session.cdl_config(), Some(CdlConfig::default()));
    assert!(session.staging.debug.cdl_active());

    // Invalid reconfiguration leaves the active config intact.
    assert_eq!(
        session.set_cdl_logging(Some(CdlConfig {
            cpus: TraceCpuMask::NONE,
        })),
        Err(DebugError::InvalidTarget)
    );
    assert_eq!(session.cdl_config(), Some(CdlConfig::default()));

    // Unsupported spaces (logical, VDP, absent SRAM, unknown) fail with InvalidTarget.
    for bad_space in [
        M68K_SPACE,
        Z80_SPACE,
        VRAM_SP,
        CRAM_SP,
        VSRAM_SP,
        SRAM_SP,
        AddressSpace(99),
    ] {
        assert_eq!(
            session.cdl_read(bad_space, 0, 1),
            Err(DebugError::InvalidTarget)
        );
    }

    // Out-of-range offsets/lengths fail with InvalidTarget.
    let rom_len = rom.len() as u64;
    assert_eq!(
        session.cdl_read(ROM_SP, rom_len, 1),
        Err(DebugError::InvalidTarget)
    );
    assert_eq!(
        session.cdl_read(ROM_SP, rom_len - 1, 2),
        Err(DebugError::InvalidTarget)
    );
    assert_eq!(
        session.cdl_read(ROM_SP, u64::MAX, 1),
        Err(DebugError::InvalidTarget)
    );
    assert_eq!(
        session.cdl_read(WORK_RAM_SP, 0x1_0000, 1),
        Err(DebugError::InvalidTarget)
    );
    assert_eq!(
        session.cdl_read(SOUND_RAM_SP, 0x2000, 1),
        Err(DebugError::InvalidTarget)
    );
    assert_eq!(session.cdl_read(ROM_SP, rom_len, 0).unwrap(), Vec::new());
}

fn assert_summary_matches_tables(session: &DebugSession, rom_len: usize) {
    let summary = session.cdl_summary().unwrap();
    assert_eq!(summary.config, Some(CdlConfig::default()));
    assert_eq!(summary.ram_code_writes, 2);
    assert_eq!(summary.spaces.len(), 3);
    for (space_summary, &(space, len)) in summary.spaces.iter().zip(&[
        (ROM_SP, rom_len),
        (WORK_RAM_SP, 0x1_0000usize),
        (SOUND_RAM_SP, 0x2000usize),
    ]) {
        let all_flags = session.cdl_read(space, 0, len).unwrap();
        assert_eq!(*space_summary, expected_space_summary(space, &all_flags));
    }
}

#[test]
fn cdl_classifies_m68k_rom_work_ram_self_modifying_and_z80_sound_ram_accurately() {
    let rom = cdl_dual_cpu_rom();
    let mut session = new_session(&rom, 1);
    session.set_cdl_logging(Some(CdlConfig::default())).unwrap();

    let mut audio = new_sink();
    assert_eq!(
        run_retained_frame(&mut session, &mut audio),
        RunOutcome::FrameDone
    );

    // 1. 68000 ROM CODE + OPERAND (explicitly NO DATA_READ on opcode/operand fetches).
    let moveq = session.cdl_read(ROM_SP, 0x0100, 2).unwrap();
    assert_eq!(
        moveq,
        vec![
            CdlFlags::CODE | CdlFlags::M68K,
            CdlFlags::OPERAND | CdlFlags::M68K,
        ]
    );
    let move_long = session.cdl_read(ROM_SP, 0x0102, 6).unwrap();
    assert_eq!(move_long[0], CdlFlags::CODE | CdlFlags::M68K);
    for &byte in &move_long[1..] {
        assert_eq!(byte, CdlFlags::OPERAND | CdlFlags::M68K);
    }
    let rom_code_window = session.cdl_read(ROM_SP, 0x0100, 0x32).unwrap();
    for (idx, &flags) in rom_code_window.iter().enumerate() {
        assert!(
            !flags.contains(CdlFlags::DATA_READ),
            "68000 instruction fetch at ROM +{idx:#x} must not set DATA_READ: {flags:?}"
        );
    }

    // 2. 68000 ROM DATA_READ at 0x0300..=0x0301, Z80 banked ROM DATA_READ at 0x0304, untouched tail.
    let rom_data = session.cdl_read(ROM_SP, 0x0300, 6).unwrap();
    assert_eq!(rom_data[0], CdlFlags::DATA_READ | CdlFlags::M68K);
    assert_eq!(rom_data[1], CdlFlags::DATA_READ | CdlFlags::M68K);
    assert_eq!(rom_data[2], CdlFlags::NONE);
    assert_eq!(rom_data[3], CdlFlags::NONE);
    assert_eq!(rom_data[4], CdlFlags::DATA_READ | CdlFlags::Z80);
    assert_eq!(rom_data[5], CdlFlags::NONE);
    let rom_untouched = session.cdl_read(ROM_SP, 0x0310, 0x00f0).unwrap();
    assert!(rom_untouched.iter().all(|&f| f == CdlFlags::NONE));

    // 3. Work RAM DATA_WRITE + DATA_READ at 0x0020..=0x0021 (not code, not modified code).
    let wram_data = session.cdl_read(WORK_RAM_SP, 0x0020, 4).unwrap();
    assert_eq!(
        wram_data[0],
        CdlFlags::DATA_WRITE | CdlFlags::DATA_READ | CdlFlags::M68K
    );
    assert_eq!(
        wram_data[1],
        CdlFlags::DATA_WRITE | CdlFlags::DATA_READ | CdlFlags::M68K
    );
    assert_eq!(wram_data[2], CdlFlags::NONE);
    assert_eq!(wram_data[3], CdlFlags::NONE);

    // 4. Copied + executed + self-modified Work RAM code at 0x0100..=0x0103.
    let wram_code = session.cdl_read(WORK_RAM_SP, 0x0100, 4).unwrap();
    assert_eq!(
        wram_code[0],
        CdlFlags::CODE | CdlFlags::DATA_WRITE | CdlFlags::M68K | CdlFlags::MODIFIED_CODE
    );
    assert_eq!(
        wram_code[1],
        CdlFlags::OPERAND | CdlFlags::DATA_WRITE | CdlFlags::M68K | CdlFlags::MODIFIED_CODE
    );
    // 0x0102..=0x0103 (RTS) was written BEFORE execution and never overwritten afterwards.
    assert_eq!(
        wram_code[2],
        CdlFlags::CODE | CdlFlags::DATA_WRITE | CdlFlags::M68K
    );
    assert_eq!(
        wram_code[3],
        CdlFlags::OPERAND | CdlFlags::DATA_WRITE | CdlFlags::M68K
    );

    // 5. Z80 Sound RAM CODE + OPERAND (loaded by 68000 sound_boot -> M68K DATA_WRITE before Z80 exec,
    //    so NO MODIFIED_CODE and NO DATA_READ on opcode or operand fetches!).
    let sram_code = session.cdl_read(SOUND_RAM_SP, 0x0000, 0x0010).unwrap();
    let z80_code_offsets = [0x00usize, 0x01, 0x03, 0x06, 0x08, 0x0b, 0x0e];
    for (idx, &flags) in sram_code.iter().enumerate() {
        assert!(
            !flags.contains(CdlFlags::DATA_READ),
            "Z80 instruction/operand fetch at Sound RAM {idx:#x} must not set DATA_READ: {flags:?}"
        );
        assert!(
            !flags.contains(CdlFlags::MODIFIED_CODE),
            "68000 pre-boot load of Sound RAM {idx:#x} must not set MODIFIED_CODE: {flags:?}"
        );
        let expected = if z80_code_offsets.contains(&idx) {
            CdlFlags::CODE | CdlFlags::DATA_WRITE | CdlFlags::M68K | CdlFlags::Z80
        } else {
            CdlFlags::OPERAND | CdlFlags::DATA_WRITE | CdlFlags::M68K | CdlFlags::Z80
        };
        assert_eq!(
            flags, expected,
            "unexpected Z80 Sound RAM flags at {idx:#x}"
        );
    }
    let z80_data = session.cdl_read(SOUND_RAM_SP, 0x1000, 2).unwrap();
    assert_eq!(
        z80_data[0],
        CdlFlags::DATA_WRITE | CdlFlags::DATA_READ | CdlFlags::Z80
    );
    assert_eq!(z80_data[1], CdlFlags::NONE);

    // 6. Verify CdlSummary counts match exact full-table scans.
    assert_summary_matches_tables(&session, rom.len());
}

#[test]
fn cdl_cpu_mask_filters_m68k_z80_and_both() {
    let rom = cdl_dual_cpu_rom();
    for mask in [TraceCpuMask::M68K, TraceCpuMask::Z80, TraceCpuMask::BOTH] {
        let mut session = new_session(&rom, 1);
        session
            .set_cdl_logging(Some(CdlConfig { cpus: mask }))
            .unwrap();
        let mut audio = new_sink();
        assert_eq!(
            run_retained_frame(&mut session, &mut audio),
            RunOutcome::FrameDone
        );

        let rom_flags = session.cdl_read(ROM_SP, 0, rom.len()).unwrap();
        let wram_flags = session.cdl_read(WORK_RAM_SP, 0, 0x1_0000).unwrap();
        let sram_flags = session.cdl_read(SOUND_RAM_SP, 0, 0x2000).unwrap();

        let mut all = rom_flags
            .iter()
            .chain(&wram_flags)
            .chain(&sram_flags)
            .copied();
        let saw_m68k = all.clone().any(|f| f.contains(CdlFlags::M68K));
        let saw_z80 = all.any(|f| f.contains(CdlFlags::Z80));

        assert_eq!(saw_m68k, mask.contains(TraceCpuMask::M68K));
        assert_eq!(saw_z80, mask.contains(TraceCpuMask::Z80));

        if mask == TraceCpuMask::Z80 {
            assert_eq!(rom_flags[0x0100], CdlFlags::NONE);
            assert_eq!(rom_flags[0x0304], CdlFlags::DATA_READ | CdlFlags::Z80);
            assert_eq!(sram_flags[0x0000], CdlFlags::CODE | CdlFlags::Z80);
            assert_eq!(sram_flags[0x0002], CdlFlags::OPERAND | CdlFlags::Z80);
            assert_eq!(
                sram_flags[0x1000],
                CdlFlags::DATA_WRITE | CdlFlags::DATA_READ | CdlFlags::Z80
            );
            assert_eq!(session.cdl_summary().unwrap().ram_code_writes, 0);
        } else if mask == TraceCpuMask::M68K {
            assert_eq!(rom_flags[0x0100], CdlFlags::CODE | CdlFlags::M68K);
            assert_eq!(rom_flags[0x0304], CdlFlags::NONE);
            assert_eq!(sram_flags[0x0000], CdlFlags::DATA_WRITE | CdlFlags::M68K);
            assert_eq!(sram_flags[0x1000], CdlFlags::NONE);
            assert_eq!(session.cdl_summary().unwrap().ram_code_writes, 2);
        }
    }
}

fn install_coexistence_rules(session: &mut DebugSession) -> (u64, u64, u64, u64) {
    let bp = session
        .set_rule(Rule {
            source: M68K,
            selector: RuleSelector::Instruction { pc: 0x0102 },
        })
        .unwrap();
    let cond = session
        .set_rule(Rule {
            source: M68K,
            selector: RuleSelector::Conditional {
                trigger: RuleTrigger::Pc(0x0108),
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
                addresses: 0x00ff_0020..=0x00ff_0021,
                kind: AccessKind::Write,
                lanes: 3,
                phase: AccessPhase::Post,
                value: Some(0xaa55),
                status: None,
                action: RuleAction::Stop,
            },
        })
        .unwrap();
    let z80_bp = session
        .set_rule(Rule {
            source: Z80,
            selector: RuleSelector::Instruction { pc: 0x0001 },
        })
        .unwrap();
    (bp, cond, watchpoint, z80_bp)
}

fn run_coexistence_fields(
    combined: &mut DebugSession,
    combined_audio: &mut Sink,
) -> Vec<FrameDigests> {
    let (bp, cond, watchpoint, z80_bp) = install_coexistence_rules(combined);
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
    assert!(saw_bp && saw_cond && saw_watchpoint && saw_step && saw_z80_bp && saw_z80_step);
    combined_digests
}

#[test]
fn cdl_coexists_with_trace_rules_writers_steps_and_preserves_play_and_savestate_purity() {
    let rom = cdl_dual_cpu_rom();

    let mut play = new_session(&rom, 1);
    let mut play_audio = new_sink();

    let mut cdl_only = new_session(&rom, 2);
    cdl_only
        .set_cdl_logging(Some(CdlConfig::default()))
        .unwrap();
    let mut cdl_audio = new_sink();

    let mut combined = new_session(&rom, 3);
    combined
        .set_cdl_logging(Some(CdlConfig::default()))
        .unwrap();
    combined
        .set_trace_logging(Some(TraceConfig {
            capacity: 4_096,
            cpus: TraceCpuMask::BOTH,
            capture_registers: true,
        }))
        .unwrap();
    combined.set_last_writer_tracking(true).unwrap();
    let mut combined_audio = new_sink();

    let mut play_digests = Vec::new();
    let mut cdl_digests = Vec::new();
    for _ in 0..2 {
        assert_eq!(
            run_retained_frame(&mut play, &mut play_audio),
            RunOutcome::FrameDone
        );
        play_digests.push(play.digests().unwrap());
        assert_eq!(
            run_retained_frame(&mut cdl_only, &mut cdl_audio),
            RunOutcome::FrameDone
        );
        cdl_digests.push(cdl_only.digests().unwrap());
    }
    let combined_digests = run_coexistence_fields(&mut combined, &mut combined_audio);

    // Play erasure & savestate purity: identical vid2/aud1, audio PCM, cut, state hash,
    // and both File and SameInstance savestate bytes.
    assert_eq!(play.cut(), cdl_only.cut());
    assert_eq!(play.cut(), combined.cut());
    assert_eq!(play.state_hash().unwrap(), cdl_only.state_hash().unwrap());
    assert_eq!(play.state_hash().unwrap(), combined.state_hash().unwrap());
    assert_eq!(play_digests, cdl_digests);
    assert_eq!(play_digests, combined_digests);
    assert_eq!(play_audio.frames, cdl_audio.frames);
    assert_eq!(play_audio.frames, combined_audio.frames);
    assert_eq!(
        save_bytes(&mut play, StateContext::File),
        save_bytes(&mut cdl_only, StateContext::File)
    );
    assert_eq!(
        save_bytes(&mut play, StateContext::File),
        save_bytes(&mut combined, StateContext::File)
    );
    assert_eq!(
        save_bytes(&mut play, StateContext::SameInstance),
        save_bytes(&mut cdl_only, StateContext::SameInstance)
    );
    assert_eq!(
        save_bytes(&mut play, StateContext::SameInstance),
        save_bytes(&mut combined, StateContext::SameInstance)
    );

    // CDL tables & summary must match identically between unarmed and armed/stopped coexistence.
    assert_eq!(
        cdl_only.cdl_summary().unwrap(),
        combined.cdl_summary().unwrap()
    );
    for (space, len) in [
        (ROM_SP, rom.len()),
        (WORK_RAM_SP, 0x1_0000usize),
        (SOUND_RAM_SP, 0x2000usize),
    ] {
        assert_eq!(
            cdl_only.cdl_read(space, 0, len).unwrap(),
            combined.cdl_read(space, 0, len).unwrap()
        );
    }

    // Coexisting TraceLog and last-writer tracking also recorded cleanly.
    let trace = combined.trace_log().unwrap();
    assert!(trace.entries.iter().any(|e| e.source == M68K));
    assert!(trace.entries.iter().any(|e| e.source == Z80));
    let work_key = combined
        .last_writer_storage(M68K_SPACE, 0x00ff_0020)
        .unwrap();
    assert!(matches!(
        combined.last_writer(work_key.0, work_key.1).unwrap(),
        top_host_api::LastWriter::Covered { .. }
    ));
}

#[test]
fn cdl_ignores_provisional_speculative_replay_and_run_ahead_passes() {
    let rom = cdl_dual_cpu_rom();
    let mut session = new_session(&rom, 1);
    session.set_cdl_logging(Some(CdlConfig::default())).unwrap();

    // Direct Speculative and Replay passes before any retained run must record nothing.
    let mut scratch_audio = new_sink();
    assert_eq!(
        run_phase(
            &mut session,
            &mut scratch_audio,
            ExecutionPhase::Speculative
        ),
        RunOutcome::FrameDone
    );
    let after_spec = session.cdl_summary().unwrap();
    assert_eq!(after_spec.ram_code_writes, 0);
    assert!(
        after_spec
            .spaces
            .iter()
            .all(|s| s.unclassified_bytes == s.total_bytes)
    );

    assert_eq!(
        run_phase(&mut session, &mut scratch_audio, ExecutionPhase::Replay),
        RunOutcome::FrameDone
    );
    assert_eq!(session.cdl_summary().unwrap(), after_spec);

    // Run-ahead prediction must produce identical CDL tables and summaries as retained-only.
    let mut plain = new_session(&rom, 2);
    let mut ahead = new_session(&rom, 3);
    plain.set_cdl_logging(Some(CdlConfig::default())).unwrap();
    ahead.set_cdl_logging(Some(CdlConfig::default())).unwrap();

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
    assert_eq!(plain.cdl_summary().unwrap(), ahead.cdl_summary().unwrap());
    for (space, len) in [
        (ROM_SP, rom.len()),
        (WORK_RAM_SP, 0x1_0000usize),
        (SOUND_RAM_SP, 0x2000usize),
    ] {
        assert_eq!(
            plain.cdl_read(space, 0, len).unwrap(),
            ahead.cdl_read(space, 0, len).unwrap()
        );
    }
}

#[test]
fn cdl_integrity_mode_refuses_and_autoclears() {
    let rom = cdl_dual_cpu_rom();
    let mut session = new_session(&rom, 1);
    session.set_cdl_logging(Some(CdlConfig::default())).unwrap();
    let mut audio = new_sink();
    assert_eq!(
        run_retained_frame(&mut session, &mut audio),
        RunOutcome::FrameDone
    );
    assert_eq!(session.cdl_summary().unwrap().ram_code_writes, 2);

    // Entering integrity mode disables and drops CDL tables.
    session.set_integrity_mode(true).unwrap();
    assert!(!session.staging.debug.cdl_active());
    assert_eq!(session.cdl_config(), None);
    assert_eq!(
        session.set_cdl_logging(Some(CdlConfig::default())),
        Err(DebugError::Refused)
    );
    assert_eq!(session.set_cdl_logging(None), Err(DebugError::Refused));
    assert_eq!(session.cdl_read(ROM_SP, 0, 1), Err(DebugError::Refused));
    assert_eq!(session.cdl_summary(), Err(DebugError::Refused));
    assert_eq!(session.clear_cdl(), Err(DebugError::Refused));

    // Leaving integrity mode keeps CDL disabled and cleared with incremented epoch.
    session.set_integrity_mode(false).unwrap();
    assert_eq!(session.cdl_config(), None);
    let after = session.cdl_summary().unwrap();
    assert_eq!(after.config, None);
    assert_eq!(after.ram_code_writes, 0);
    assert!(after.spaces.is_empty());
    assert!(after.epoch >= 1);
}

#[test]
fn cdl_is_unsupported_on_pbc() {
    let mut pbc = pbc_settings()
        .load_pbc(
            top_core::PbcHost::Md1,
            false,
            top_core::PbcMedia::card(Box::new([0x76])),
            NonZeroU64::MIN,
        )
        .unwrap();
    assert!(pbc.is_pbc());
    assert_eq!(pbc.cdl_config(), None);
    assert_eq!(
        pbc.set_cdl_logging(Some(CdlConfig::default())),
        Err(DebugError::Unsupported)
    );
    assert_eq!(pbc.set_cdl_logging(None), Err(DebugError::Unsupported));
    assert_eq!(pbc.cdl_read(ROM_SP, 0, 1), Err(DebugError::Unsupported));
    assert!(pbc.physical_evidence().is_none());
    assert_eq!(
        pbc.md_ext().unwrap().md_cartridge_cdl(
            top_host_api::evidence::StoreId(2),
            None,
            0,
            &mut [CdlFlags::NONE],
        ),
        Err(DebugError::Unsupported)
    );
    assert_eq!(pbc.cdl_summary(), Err(DebugError::Unsupported));
    assert_eq!(pbc.clear_cdl(), Err(DebugError::Unsupported));
}

fn assert_cdl_cleared(session: &DebugSession, expected_epoch: u64, expected_cfg: CdlConfig) {
    let summary = session.cdl_summary().unwrap();
    assert_eq!(summary.epoch, expected_epoch);
    assert_eq!(summary.ram_code_writes, 0);
    assert_eq!(summary.config, Some(expected_cfg));
    assert!(
        summary
            .spaces
            .iter()
            .all(|s| s.unclassified_bytes == s.total_bytes)
    );
}

#[test]
fn cdl_lifecycle_clear_reconfigure_load_undo_rewind_detach_and_savestate_purity() {
    let rom = cdl_dual_cpu_rom();
    let mut session = new_session(&rom, 1);
    assert!(session.enable_rewind(16 * 1024 * 1024));
    let default_cfg = CdlConfig::default();
    session.set_cdl_logging(Some(default_cfg)).unwrap();

    let mut audio = new_sink();
    assert_eq!(
        run_retained_frame(&mut session, &mut audio),
        RunOutcome::FrameDone
    );
    session.capture_rewind().unwrap();
    let slot_f1 = session.save_slot("f1").unwrap();
    let file_f1 = save_bytes(&mut session, StateContext::File);

    let sum_f1 = session.cdl_summary().unwrap();
    assert_eq!(sum_f1.ram_code_writes, 2);
    assert!(sum_f1.spaces[0].code_bytes > 0);

    // A no-op keeps the lease on the same frozen physical history.
    let lease = session
        .physical_evidence()
        .unwrap()
        .freeze()
        .unwrap()
        .access;
    session.set_cdl_logging(Some(default_cfg)).unwrap();
    assert!(lease.upgrade().is_some());
    assert_eq!(session.cdl_summary().unwrap(), sum_f1);

    // 1. Explicit clear_cdl zeroes flags/ram_code_writes and bumps epoch while staying enabled.
    session.clear_cdl().unwrap();
    assert!(lease.upgrade().is_none());
    assert_cdl_cleared(&session, sum_f1.epoch + 1, default_cfg);

    // Run field 2 so CDL accumulates fresh loop activity.
    assert_eq!(
        run_retained_frame(&mut session, &mut audio),
        RunOutcome::FrameDone
    );
    session.capture_rewind().unwrap();
    let sum_f2 = session.cdl_summary().unwrap();
    assert!(sum_f2.spaces[0].code_bytes > 0);

    // 2. User rewind clears stale CDL tables, bumps epoch, and keeps CDL enabled.
    session.rewind(1).unwrap();
    assert_cdl_cleared(&session, sum_f2.epoch + 1, default_cfg);
    let mut rewind_audio = Sink {
        first: session.system.audio_position(),
        frames: Vec::new(),
    };
    assert_eq!(
        run_retained_frame(&mut session, &mut rewind_audio),
        RunOutcome::FrameDone
    );
    assert!(session.cdl_summary().unwrap().spaces[0].code_bytes > 0);

    // 3. Slot load clears stale CDL tables and bumps epoch.
    session.load_slot(&slot_f1).unwrap();
    assert_cdl_cleared(&session, sum_f2.epoch + 2, default_cfg);

    // 4. Undo load clears stale CDL tables and bumps epoch.
    let mut load_audio = Sink {
        first: session.system.audio_position(),
        frames: Vec::new(),
    };
    assert_eq!(
        run_retained_frame(&mut session, &mut load_audio),
        RunOutcome::FrameDone
    );
    assert!(session.cdl_summary().unwrap().spaces[0].code_bytes > 0);
    session.undo_load().unwrap();
    assert_cdl_cleared(&session, sum_f2.epoch + 3, default_cfg);

    // 5. Loading a savestate captured with CDL enabled into a fresh session keeps CDL disabled.
    let mut fresh = new_session(&rom, 2);
    fresh
        .load_state(StateContext::File, StateSource::Bytes(&file_f1))
        .unwrap();
    assert_eq!(fresh.cdl_config(), None);
    assert!(!fresh.staging.debug.cdl_active());

    // 6. Changing config clears tables and bumps epoch.
    let m68k_only = CdlConfig {
        cpus: TraceCpuMask::M68K,
    };
    session.set_cdl_logging(Some(m68k_only)).unwrap();
    assert_cdl_cleared(&session, sum_f2.epoch + 4, m68k_only);

    // 7. Detach disables and drops CDL tables, restoring zero-cost Play.
    session.staging.debug.detach();
    assert!(!session.staging.debug.cdl_active());
    assert_eq!(session.cdl_config(), None);
    let after_detach = session.cdl_summary().unwrap();
    assert_eq!(after_detach.config, None);
    assert!(after_detach.spaces.is_empty());
    assert_eq!(after_detach.epoch, sum_f2.epoch + 5);

    // 8. Re-enable and explicitly disable via set_cdl_logging(None).
    session.set_cdl_logging(Some(default_cfg)).unwrap();
    assert!(session.staging.debug.cdl_active());
    session.set_cdl_logging(None).unwrap();
    assert!(!session.staging.debug.cdl_active());
    assert_eq!(session.cdl_config(), None);
    assert_eq!(session.cdl_summary().unwrap().epoch, after_detach.epoch + 1);
}

fn sound_ram_word_and_z80_loop_rom() -> Vec<u8> {
    let mut rom = fixture::header();
    fixture::emit(
        &mut rom,
        &[
            // Request and wait for Z80 bus grant with Z80 RESET released, write
            // Sound RAM byte at $A00100, and issue a 68000 word read from $A00100.
            0x33fc, 0x0100, 0x00a1, 0x1100, // MOVE.W #$0100, $00A11100.L
            0x33fc, 0x0100, 0x00a1, 0x1200, // MOVE.W #$0100, $00A11200.L
            0x0839, 0x0000, 0x00a1, 0x1100, 0x66f6, // poll BTST #0, $00A11100.L
            0x33fc, 0x1122, 0x00a0, 0x0100, // MOVE.W #$1122, $00A00100.L
            0x3039, 0x00a0, 0x0100, // MOVE.W $00A00100.L, D0
        ],
    );
    fixture::sound_boot(
        &mut rom,
        &[
            0x21, 0x34, 0x12, // 0x0000: LD HL, $1234 (3 bytes)
            0x18, 0xfb, // 0x0003: JR $0000 (2 bytes)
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

#[test]
fn cdl_m68k_sound_ram_word_read_and_mid_instruction_z80_clear_or_enable() {
    let rom = sound_ram_word_and_z80_loop_rom();
    let loop_pc = u32::try_from(rom.len() - 4).expect("loop pc");
    let mut session = new_session(&rom, 1);
    session.set_cdl_logging(Some(CdlConfig::default())).unwrap();
    let mut audio = new_sink();
    assert_eq!(
        run_retained_frame(&mut session, &mut audio),
        RunOutcome::FrameDone
    );

    // 68000 word read from $A00100 marks only even offset 0x0100, never 0x0101.
    let sound_slice = session.cdl_read(SOUND_RAM_SP, 0x0100, 2).unwrap();
    assert!(sound_slice[0].contains(CdlFlags::DATA_READ | CdlFlags::DATA_WRITE | CdlFlags::M68K));
    assert_eq!(sound_slice[1], CdlFlags::NONE);

    // Stop at 68000 loop PC while Z80 is executing, clear CDL, resume across cuts.
    let bp = session
        .set_rule(Rule {
            source: M68K,
            selector: RuleSelector::Instruction { pc: loop_pc },
        })
        .unwrap();
    let RunOutcome::Stopped(_) = run_retained_frame(&mut session, &mut audio) else {
        panic!("expected stop at 68000 loop PC");
    };
    session.clear_cdl().unwrap();
    session.clear_rule(bp).unwrap();
    for _ in 0..4 {
        session
            .step(StepUnit::Instruction { master: M68K })
            .unwrap();
        let RunOutcome::Stopped(_) = run_retained_frame(&mut session, &mut audio) else {
            panic!("expected M68K step stop");
        };
    }
    for byte in session.cdl_read(SOUND_RAM_SP, 0, 5).unwrap() {
        assert!(!byte.contains(CdlFlags::DATA_READ));
    }

    // Enabling CDL mid-run while Z80 is active must never classify operand fetches as DATA_READ.
    let mut mid = new_session(&rom, 2);
    let mut mid_audio = new_sink();
    assert_eq!(
        run_retained_frame(&mut mid, &mut mid_audio),
        RunOutcome::FrameDone
    );
    let bp2 = mid
        .set_rule(Rule {
            source: M68K,
            selector: RuleSelector::Instruction { pc: loop_pc },
        })
        .unwrap();
    let RunOutcome::Stopped(_) = run_retained_frame(&mut mid, &mut mid_audio) else {
        panic!("expected stop before mid-run CDL enable");
    };
    mid.clear_rule(bp2).unwrap();
    mid.set_cdl_logging(Some(CdlConfig::default())).unwrap();
    for _ in 0..4 {
        mid.step(StepUnit::Instruction { master: M68K }).unwrap();
        let RunOutcome::Stopped(_) = run_retained_frame(&mut mid, &mut mid_audio) else {
            panic!("expected M68K step stop");
        };
    }
    for byte in mid.cdl_read(SOUND_RAM_SP, 0, 5).unwrap() {
        assert!(!byte.contains(CdlFlags::DATA_READ));
    }
}

fn banked_read_rom() -> Vec<u8> {
    let mut rom = fixture::header();
    fixture::sound_boot(
        &mut rom,
        &[
            0x3e, 1, 0x32, 0, 0x60, // Shift in one, then eight zeroes.
            0xaf, 0x06, 8, 0x32, 0, 0x60, 0x10, 0xfb, // DJNZ repeats the shift.
            0x3e, 0x60, 0xd3, 0, // OUT ($00),A addresses I/O $6000.
            0x3a, 0x10, 0x83, // LD A,($8310). Last operand is at $0013.
            0xaf, 0x32, 0, 0x60, // Shift to bank zero after the read.
            0x76,
        ],
    );
    fixture::emit(&mut rom, &[0x60fe]);
    rom.resize(0x8311, 0);
    rom[0x8310] = 0x42;
    rom
}

fn stop_before_banked_read(session: &mut DebugSession, audio: &mut Sink) {
    let rule = session
        .set_rule(Rule {
            source: Z80,
            selector: RuleSelector::Access {
                space: AccessSpace::Architectural(Z80_SPACE),
                addresses: 0x13..=0x13,
                kind: AccessKind::Read,
                lanes: 1,
                phase: AccessPhase::Post,
                value: Some(0x83),
                status: None,
                action: RuleAction::Stop,
            },
        })
        .unwrap();
    assert!(matches!(
        run_retained_frame(session, audio),
        RunOutcome::Stopped(_)
    ));
    session.clear_rule(rule).unwrap();
    assert_eq!(session.system.debug_md_latches().z80_bank, 1);
}

fn finish_banked_read(session: &mut DebugSession, audio: &mut Sink) {
    assert_eq!(run_retained_frame(session, audio), RunOutcome::FrameDone);
    assert_eq!(session.system.debug_md_latches().z80_bank, 0);
    assert_eq!(
        session.cdl_read(ROM_SP, 0x8310, 1).unwrap(),
        [CdlFlags::DATA_READ | CdlFlags::Z80]
    );
    assert_eq!(
        session.cdl_read(ROM_SP, 0x310, 1).unwrap(),
        [CdlFlags::NONE]
    );
}

#[test]
fn cdl_mid_instruction_attach_and_load_resume_the_live_serial_bank() {
    let mut session = new_session(&banked_read_rom(), 1);
    let mut audio = new_sink();
    stop_before_banked_read(&mut session, &mut audio);
    let saved = save_bytes(&mut session, StateContext::File);
    session.set_cdl_logging(Some(CdlConfig::default())).unwrap();
    finish_banked_read(&mut session, &mut audio);

    session
        .load_state(StateContext::File, StateSource::Bytes(&saved))
        .unwrap();
    assert_eq!(session.system.debug_md_latches().z80_bank, 1);
    assert_eq!(
        session.cdl_read(ROM_SP, 0x8310, 1).unwrap(),
        [CdlFlags::NONE]
    );
    let mut resumed = Sink {
        first: session.system.audio_position(),
        frames: Vec::new(),
    };
    finish_banked_read(&mut session, &mut resumed);
}

#[test]
fn cdl_serial_bank_matches_play_and_split_replay() {
    let rom = banked_read_rom();
    let mut play = new_session(&rom, 1);
    let mut observed = new_session(&rom, 2);
    let mut split = new_session(&rom, 3);
    let mut audio = new_sink();
    assert_eq!(
        run_retained_frame(&mut play, &mut audio),
        RunOutcome::FrameDone
    );
    for (session, stop) in [(&mut observed, false), (&mut split, true)] {
        session.set_cdl_logging(Some(CdlConfig::default())).unwrap();
        let mut pcm = new_sink();
        if stop {
            stop_before_banked_read(session, &mut pcm);
        }
        finish_banked_read(session, &mut pcm);
        assert_eq!(play.cut(), session.cut());
        assert_eq!(play.state_hash().unwrap(), session.state_hash().unwrap());
        assert_eq!(play.digests().unwrap(), session.digests().unwrap());
        assert_eq!(audio.frames, pcm.frames);
        assert_eq!(
            save_bytes(&mut play, StateContext::File),
            save_bytes(session, StateContext::File)
        );
    }
    assert_eq!(
        observed.cdl_summary().unwrap(),
        split.cdl_summary().unwrap()
    );
    for (space, len) in [
        (ROM_SP, rom.len()),
        (SOUND_RAM_SP, 0x2000),
        (WORK_RAM_SP, 0x1_0000),
    ] {
        assert_eq!(
            observed.cdl_read(space, 0, len).unwrap(),
            split.cdl_read(space, 0, len).unwrap()
        );
    }
}

#[test]
fn cdl_sram_gate_survives_attach_clear_reconfigure_rewind_and_undo() {
    let mut rom = fixture::header();
    fixture::write(&mut rom, 0xa1_30f1, 3, false); // Enable, write protected.
    fixture::write(&mut rom, 0xa1_30f0, 0, false); // Wrong lane.
    fixture::write(&mut rom, 0xa1_30f3, 0, false); // Other port.
    fixture::emit(&mut rom, &[0x1039, 0x0020, 1]); // MOVE.B $200001,D0
    fixture::write(&mut rom, 0x20_0001, 0x12, false);
    fixture::write(&mut rom, 0xa1_30f0, 1, true); // Word enables writes.
    fixture::write(&mut rom, 0x20_0003, 0x34, false);
    fixture::emit(&mut rom, &[0x1039, 0x0020, 3, 0x60f8]); // Read the second byte forever.
    rom.resize(0x400, 0);
    rom[0x1b0..0x1bc].copy_from_slice(b"RA\xf8\x20\x00\x20\x00\x01\x00\x20\x00\x03");
    let mut session = new_session(&rom, 1);
    assert!(session.enable_rewind(16 * 1024 * 1024));
    let bp = session
        .set_rule(Rule {
            source: M68K,
            selector: RuleSelector::Instruction { pc: 0x118 },
        })
        .unwrap();
    let mut audio = new_sink();
    assert!(matches!(
        run_retained_frame(&mut session, &mut audio),
        RunOutcome::Stopped(_)
    ));
    session.clear_rule(bp).unwrap();
    let latches = session.system.debug_md_latches();
    assert!(latches.sram_enabled && !latches.sram_writable);
    session.set_cdl_logging(Some(CdlConfig::default())).unwrap();
    assert_eq!(
        run_retained_frame(&mut session, &mut audio),
        RunOutcome::FrameDone
    );
    let read = CdlFlags::M68K | CdlFlags::DATA_READ;
    assert_eq!(
        session.cdl_read(SRAM_SP, 0, 2).unwrap(),
        [read, read | CdlFlags::DATA_WRITE]
    );
    assert_eq!(session.system.debug_cart_sram().unwrap()[1], 0x34);
    let enabled = session.save_slot("enabled").unwrap();
    session.capture_rewind().unwrap();
    session.clear_cdl().unwrap();
    assert_eq!(
        run_retained_frame(&mut session, &mut audio),
        RunOutcome::FrameDone
    );
    assert_eq!(session.cdl_read(SRAM_SP, 1, 1).unwrap(), [read]);
    session.capture_rewind().unwrap();
    session.rewind(1).unwrap();
    let read_loop = |session: &mut DebugSession| {
        let mut sink = Sink {
            first: session.system.audio_position(),
            frames: Vec::new(),
        };
        assert_eq!(
            run_retained_frame(session, &mut sink),
            RunOutcome::FrameDone
        );
        assert_eq!(session.cdl_read(SRAM_SP, 1, 1).unwrap(), [read]);
    };
    read_loop(&mut session);
    session.load_slot(&enabled).unwrap();
    read_loop(&mut session);
    session.undo_load().unwrap();
    read_loop(&mut session);
    session
        .set_cdl_logging(Some(CdlConfig {
            cpus: TraceCpuMask::M68K,
        }))
        .unwrap();
    read_loop(&mut session);
}

#[test]
fn cdl_filtered_main_writes_gate_banked_z80_sram() {
    let mut rom = fixture::header();
    rom[4..8].copy_from_slice(&0x200_u32.to_be_bytes());
    rom.resize(0x200, 0);
    fixture::write(&mut rom, 0xa1_30f1, 3, false);
    fixture::sound_boot(
        &mut rom,
        &[
            0x3e, 1, 0x32, 0, 0x60, // Bank $100.
            0xaf, 0x32, 0, 0x60, 0x32, 0, 0x60, // Shift twice to $40.
            0x3a, 1, 0x80, // LD A,($8001) reads SRAM.
            0x32, 3, 0x80, // LD ($8003),A is write protected.
            0x76,
        ],
    );
    fixture::emit(&mut rom, &[0x60fe]);
    rom.resize(0x400, 0);
    rom[0x1b0..0x1bc].copy_from_slice(b"RA\xf8\x20\x00\x20\x00\x01\x00\x20\x00\x03");
    let mut session = new_session(&rom, 1);
    session
        .set_cdl_logging(Some(CdlConfig {
            cpus: TraceCpuMask::Z80,
        }))
        .unwrap();
    assert_eq!(
        run_retained_frame(&mut session, &mut new_sink()),
        RunOutcome::FrameDone
    );
    assert_eq!(
        session.cdl_read(SRAM_SP, 0, 2).unwrap(),
        [CdlFlags::Z80 | CdlFlags::DATA_READ, CdlFlags::NONE]
    );
}

#[test]
fn cdl_tmss_mirrors_and_soft_reset_exclude_firmware_until_first_cart_fetch() {
    let mut firmware = fixture::header();
    firmware[4..8].copy_from_slice(&0x38_0100_u32.to_be_bytes());
    fixture::emit(&mut firmware, &[0x3039, 0x003f, 0xfffe]); // Read the last firmware mirror.
    // Run the switch from Work RAM to keep the 68000 prefetch queue out of the aperture.
    let trampoline = [0x33fc, 1, 0x00a1, 0x4100, 0x4ef9, 0, 0x0300];
    for (address, word) in (0xff_0000..).step_by(2).zip(trampoline) {
        fixture::write(&mut firmware, address, word, true);
    }
    fixture::emit(&mut firmware, &[0x4ef9, 0x00ff, 0]);
    firmware.resize(2048, 0);
    let mut rom = vec![0; 0x400];
    rom[0x300..0x304].copy_from_slice(&[0x70, 0x42, 0x60, 0xfe]);
    let mut board = Board::EARLY_NTSC;
    let boot = board.select_tmss(true, firmware.into());
    let mut session = DebugSession::new(
        top_core::System::power_on(board, rom.into(), boot, NonZeroU64::MIN).unwrap(),
    );
    session.set_cdl_logging(Some(CdlConfig::default())).unwrap();
    let mut audio = new_sink();
    for reset in [false, true] {
        if reset {
            session.clear_cdl().unwrap();
            session.reset(top_host_api::ResetKind::Soft).unwrap();
        }
        assert_eq!(
            run_retained_frame(&mut session, &mut audio),
            RunOutcome::FrameDone
        );
        let flags = session.cdl_read(ROM_SP, 0, 0x400).unwrap();
        assert!(flags[..0x300].iter().all(|&f| f == CdlFlags::NONE));
        assert_eq!(flags[0x300], CdlFlags::M68K | CdlFlags::CODE);
        assert!(flags[0x304..].iter().all(|&f| f == CdlFlags::NONE));
        assert!(!session.system.debug_md_latches().internal_boot);
    }
}

fn switching_image() -> Vec<u8> {
    let mut rom = fixture::header();
    rom[4..8].copy_from_slice(&0x200_u32.to_be_bytes());
    rom.extend_from_slice(b"SEGA SSF        ");
    rom.resize(0x200, 0);
    fixture::write(&mut rom, 0xa1_30f3, 2, false);
    fixture::emit(
        &mut rom,
        &[
            0x7003, 0x207c, 0x00a1, 0x30f3, // D0 = 3, A0 = bank register
            0x4eb9, 8, 0, // JSR $080000 in bank 2
            0x4eb9, 8, 0, // same PC in bank 3
        ],
    );
    fixture::sound_boot(
        &mut rom,
        &[
            0x3e, 1, 0x32, 0, 0x60, // Shift one, then four zeroes for bank $10.
            0xaf, 0x06, 4, 0x32, 0, 0x60, 0x10, 0xfb, 0xc3, 0,
            0x83, // JP $8300 through the bridge into SSF bank 3
        ],
    );
    fixture::emit(&mut rom, &[0x4e72, 0x2700]);
    rom.resize(0x10_0000, 0);
    // MOVE.B D0,(A0) changes the bank with the next word already in IRC.
    fixture::emit(&mut rom, &[0x1080, 0x7202, 0x4e75]);
    rom.resize(0x18_0000, 0);
    fixture::emit(&mut rom, &[0x7403, 0x4e75, 0x4e75]);
    rom.resize(0x18_0300, 0);
    rom.extend_from_slice(&[0x3a, 0x10, 0x83, 0x76]); // LD A,($8310), HALT
    rom.resize(0x20_0000, 0);
    rom[0x18_0310] = 0x5a;
    rom
}

fn assert_switching_capture(session: &DebugSession) {
    use top_host_api::evidence::{EvidenceBacking, EvidenceKind};
    let trace = session.trace_log().unwrap();
    let main: Vec<_> = trace
        .entries
        .iter()
        .filter(|e| e.source == M68K && (0x8_0000..=0x8_0002).contains(&e.pc))
        .map(|e| (e.pc, e.bank, e.instruction_bytes()))
        .collect();
    assert_eq!(
        main,
        [
            (0x8_0000, Some(2), [0x10, 0x80].as_slice()),
            (0x8_0002, Some(2), &[0x72, 0x02]),
            (0x8_0000, Some(3), &[0x74, 0x03]),
            (0x8_0002, Some(3), &[0x4e, 0x75]),
        ]
    );
    assert!(
        trace
            .entries
            .iter()
            .any(|e| e.source == Z80 && e.pc == 0x8300 && e.bank == Some(3))
    );
    let view = session.physical_evidence().unwrap().read().unwrap();
    assert_eq!(view.dropped, 0);
    let rows = view.records();
    let mut starts = Vec::new();
    for row in rows {
        if let EvidenceKind::Instruction { fetch: Some(fetch) } = row.kind {
            let origin = rows.iter().find(|r| r.part == fetch).unwrap();
            assert_eq!(origin.data, row.data);
            assert_eq!(origin.backing, row.backing);
            if row.part.byte == 0
                && let EvidenceBacking::Physical(span) = row.backing
            {
                starts.push((row.logical, span.start));
            }
        }
    }
    for pair in [
        (0x8_0000, 0x10_0000),
        (0x8_0002, 0x10_0002),
        (0x8_0000, 0x18_0000),
        (0x8_0002, 0x18_0002),
        (0x8300, 0x18_0300),
    ] {
        assert!(starts.contains(&pair), "{pair:?} missing in {starts:?}");
    }
    let mut flags = [CdlFlags::NONE; 3];
    let md = session.md_ext().unwrap();
    let sound = view.producers()[1].id;
    let store = view.stores()[0].id;
    let window = md.md_symbol_scope(M68K, 0x8_0000).unwrap();
    assert_eq!(window.at(0x8_0000).unwrap().physical_offset(), 0x18_0000);
    for entry in &trace.entries {
        if entry.source == M68K && (0x8_0000..=0x8_0002).contains(&entry.pc) {
            let offset = u32::from(entry.bank.unwrap()) * 0x8_0000 + (entry.pc & 0x7_ffff);
            assert_eq!(
                md.md_trace_byte(entry.seq)
                    .map(|byte| (byte.store, byte.offset)),
                Some((store, offset))
            );
        } else if entry.source == Z80 && entry.pc == 0x8300 {
            assert_eq!(
                md.md_trace_byte(entry.seq)
                    .map(|byte| (byte.store, byte.offset)),
                Some((store, 0x18_0300))
            );
        }
    }
    md.md_cartridge_cdl(store, Some(sound), 0x18_0300, &mut flags)
        .unwrap();
    assert_eq!(
        flags,
        [CdlFlags::CODE, CdlFlags::OPERAND, CdlFlags::OPERAND]
    );
    md.md_cartridge_cdl(store, Some(sound), 0x18_0310, &mut flags[..1])
        .unwrap();
    assert_eq!(flags[0], CdlFlags::DATA_READ);
    assert_eq!(
        session.cdl_read(ROM_SP, 0x8_0000, 2).unwrap(),
        [CdlFlags::NONE; 2]
    );
}

#[test]
fn ssf_z80_effect_cut_retains_operand_and_data_in_direct_order() {
    use top_host_api::evidence::{CycleRole, EvidenceKind};
    let rom = switching_image();
    let mut direct = new_session(&rom, 1);
    let mut split = new_session(&rom, 2);
    for session in [&mut direct, &mut split] {
        session.set_cdl_logging(Some(CdlConfig::default())).unwrap();
    }
    let mut audio = new_sink();
    assert_eq!(
        run_retained_frame(&mut direct, &mut audio),
        RunOutcome::FrameDone
    );
    let reference = direct.physical_evidence().unwrap().read().unwrap();
    let mut pcm = new_sink();
    for (addr, role) in [(0x8301, CycleRole::Operand), (0x8310, CycleRole::Data)] {
        let rule = split
            .set_rule(Rule {
                source: Z80,
                selector: RuleSelector::Access {
                    space: AccessSpace::Architectural(Z80_SPACE),
                    addresses: addr..=addr,
                    kind: AccessKind::Read,
                    lanes: 1,
                    phase: AccessPhase::Post,
                    value: None,
                    status: None,
                    action: RuleAction::Stop,
                },
            })
            .unwrap();
        let RunOutcome::Stopped(stop) = run_retained_frame(&mut split, &mut pcm) else {
            panic!("expected bridged read at {addr:#x}");
        };
        let effect = stop.stops[0].at;
        assert_eq!(stop.cut.edge, effect.edge + 1);
        let view = split.physical_evidence().unwrap().read().unwrap();
        let end = reference
            .records()
            .partition_point(|r| r.part.event.at.edge < stop.cut.edge);
        assert_eq!(view.records(), &reference.records()[..end]);
        let read = view
            .records()
            .iter()
            .find(|r| {
                r.part.event.producer == view.producers()[1].id
                    && r.logical == addr
                    && r.part.event.at == effect
                    && matches!(r.kind, EvidenceKind::Cycle { role: actual, .. } if actual == role)
            })
            .unwrap();
        let consumed = view.records().iter().any(|r| {
            r.part.event.at == effect
                && r.kind
                    == EvidenceKind::Instruction {
                        fetch: Some(read.part),
                    }
        });
        assert_eq!(consumed, role == CycleRole::Operand);
        split.clear_rule(rule).unwrap();
    }
    assert_eq!(
        run_retained_frame(&mut split, &mut pcm),
        RunOutcome::FrameDone
    );
    let view = split.physical_evidence().unwrap().read().unwrap();
    assert_eq!(view.records(), reference.records());
    assert_eq!(view.dropped, reference.dropped);
    assert_eq!(audio.frames, pcm.frames);
    assert_eq!(direct.state_hash().unwrap(), split.state_hash().unwrap());
}

#[test]
fn ssf_prefetch_and_z80_bridge_survive_exclusive_stop_and_replay() {
    let rom = switching_image();
    let mut play = new_session(&rom, 1);
    let mut observed = new_session(&rom, 2);
    let mut split = new_session(&rom, 3);
    let mut audio = new_sink();
    assert_eq!(
        run_retained_frame(&mut play, &mut audio),
        RunOutcome::FrameDone
    );
    for (session, stop) in [(&mut observed, false), (&mut split, true)] {
        session.set_cdl_logging(Some(CdlConfig::default())).unwrap();
        session
            .set_trace_logging(Some(TraceConfig::for_cpus(TraceCpuMask::BOTH)))
            .unwrap();
        let mut pcm = new_sink();
        if stop {
            let rule = session
                .set_rule(Rule {
                    source: M68K,
                    selector: RuleSelector::Instruction { pc: 0x8_0002 },
                })
                .unwrap();
            assert!(matches!(
                run_retained_frame(session, &mut pcm),
                RunOutcome::Stopped(_)
            ));
            session.clear_rule(rule).unwrap();
            let view = session.physical_evidence().unwrap().read().unwrap();
            assert!(
                view.records()
                    .iter()
                    .all(|r| r.part.event.at.edge < session.cut().edge)
            );
            assert!(
                view.records()
                    .iter()
                    .any(|r| r.logical == 0xa1_30f3 && r.data == 3)
            );
        }
        assert_eq!(run_retained_frame(session, &mut pcm), RunOutcome::FrameDone);
        assert_switching_capture(session);
        assert_eq!(play.cut(), session.cut());
        assert_eq!(play.state_hash().unwrap(), session.state_hash().unwrap());
        assert_eq!(play.digests().unwrap(), session.digests().unwrap());
        assert_eq!(audio.frames, pcm.frames);
        assert_eq!(
            save_bytes(&mut play, StateContext::File),
            save_bytes(session, StateContext::File)
        );
    }
    assert_eq!(observed.trace_log().unwrap(), split.trace_log().unwrap());
    assert_eq!(
        observed
            .physical_evidence()
            .unwrap()
            .read()
            .unwrap()
            .records(),
        split.physical_evidence().unwrap().read().unwrap().records()
    );
}

#[test]
fn ssf_high_bank_is_sparse_and_never_wraps_the_legacy_rom_table() {
    let mut rom = fixture::header();
    rom[4..8].copy_from_slice(&0x200_u32.to_be_bytes());
    rom.extend_from_slice(b"SEGA SSF        ");
    rom.resize(0x200, 0);
    fixture::write(&mut rom, 0xa1_30f3, 17, false);
    fixture::emit(&mut rom, &[0x4ef9, 8, 0]);
    rom.resize(0x88_0000, 0);
    fixture::emit(&mut rom, &[0x4e72, 0x2700, 0]);
    let mut session = new_session(&rom, 1);
    assert!(matches!(
        session.physical_evidence().unwrap().read(),
        Err(DebugError::Unavailable)
    ));
    session.set_cdl_logging(Some(CdlConfig::default())).unwrap();
    assert_eq!(
        run_retained_frame(&mut session, &mut new_sink()),
        RunOutcome::FrameDone
    );
    let view = session.physical_evidence().unwrap().read().unwrap();
    assert_eq!(view.stores()[0].byte_len, rom.len() as u64);
    let mut flags = [CdlFlags::NONE; 2];
    session
        .md_ext()
        .unwrap()
        .md_cartridge_cdl(view.stores()[0].id, None, 0x88_0000, &mut flags)
        .unwrap();
    assert_eq!(flags, [CdlFlags::CODE, CdlFlags::OPERAND]);
    assert_eq!(
        session.cdl_read(ROM_SP, 0x8_0000, 2).unwrap(),
        [CdlFlags::NONE; 2]
    );
    session.clear_cdl().unwrap();
    assert!(
        session
            .physical_evidence()
            .unwrap()
            .read()
            .unwrap()
            .records()
            .is_empty()
    );
}

fn start_edges(session: &mut DebugSession) {
    session
        .md_ext_mut()
        .unwrap()
        .md_start_edges(CdlConfig::default())
        .unwrap();
}

fn edge_cut(session: &DebugSession) -> top_host_api::MdEdgeCut<'_> {
    session.md_ext().unwrap().md_edge_cut().unwrap()
}

#[test]
fn observed_indirect_calls_jumps_traps_and_sound_returns() {
    use top_host_api::evidence::EdgeKind::{Call, Exception, Jump, Return};

    let mut rom = fixture::header();
    rom[0x80..0x84].copy_from_slice(&0x440_u32.to_be_bytes());
    let mut sound = vec![
        0x31, 0xf0, 0x1f, // LD SP,$1ff0
        0x21, 0x10, 0, 0xe9, // LD HL,$10 / JP (HL)
        0x76,
    ];
    sound.resize(0x10, 0);
    sound.extend([0xcd, 0x20, 0, 0xdd, 0x21, 0x28, 0, 0xdd, 0xe9]); // CALL / LD IX / JP (IX)
    sound.resize(0x20, 0);
    sound.extend([0xaf, 0xc0, 0xc9]); // XOR A / RET NZ (untaken) / RET
    sound.resize(0x28, 0);
    sound.extend([0xfd, 0x21, 0x30, 0, 0xfd, 0xe9]); // LD IY / JP (IY)
    sound.resize(0x30, 0);
    sound.extend([0xff, 0x76]); // RST $38 / HALT
    sound.resize(0x38, 0);
    sound.push(0xc9);
    fixture::sound_boot(&mut rom, &sound);
    fixture::emit(&mut rom, &[0x207c, 0, 0x0400, 0x4ed0]); // MOVEA.L / JMP (A0)
    rom.resize(0x400, 0);
    fixture::emit(
        &mut rom,
        &[
            0x227c, 0, 0x430, 0x4e91, // MOVEA.L / JSR (A1)
            0x4e40, // TRAP #0
            0x7000, 0x4efb, 0x0012, // MOVEQ #0,D0 / JMP ($12,PC,D0.W) -> $420
        ],
    );
    rom.resize(0x420, 0);
    fixture::emit(&mut rom, &[0x4ef1, 0x0004]); // JMP (4,A1,D0.W)
    rom.resize(0x430, 0);
    fixture::emit(&mut rom, &[0x4e75, 0x4e71, 0x4e72, 0x2700]);
    rom.resize(0x440, 0);
    fixture::emit(&mut rom, &[0x4e73, 0x4e71]);

    let mut session = new_session(&rom, 1);
    session.set_cdl_logging(Some(CdlConfig::default())).unwrap();
    assert!(matches!(
        session.md_ext().unwrap().md_edge_cut(),
        Err(DebugError::Unsupported)
    ));
    start_edges(&mut session);
    assert_eq!(
        run_retained_frame(&mut session, &mut new_sink()),
        RunOutcome::FrameDone
    );
    let cut = edge_cut(&session);
    let actual: Vec<_> = cut
        .edges
        .iter()
        .map(|edge| {
            let key = edge.key;
            (
                key.origin.scope().plane().store.0,
                key.origin.physical_offset(),
                key.destination.physical_offset(),
                key.kind,
            )
        })
        .collect();
    for expected in [
        (2, 0x406, 0x430, Call),
        (2, 0x430, 0x408, Return),
        (2, 0x408, 0x440, Exception),
        (2, 0x440, 0x40a, Return),
        (2, 0x40c, 0x420, Jump),
        (2, 0x420, 0x434, Jump),
        (4, 6, 0x10, Jump),
        (4, 0x10, 0x20, Call),
        (4, 0x22, 0x13, Return),
        (4, 0x17, 0x28, Jump),
        (4, 0x2c, 0x30, Jump),
        (4, 0x30, 0x38, Call),
        (4, 0x38, 0x31, Return),
    ] {
        assert!(
            actual.contains(&expected),
            "missing {expected:?} in {actual:?}"
        );
    }
    assert!(
        actual
            .iter()
            .any(|&(_, _, to, kind)| to == 0x400 && kind == Jump)
    );
    assert!(
        !actual
            .iter()
            .any(|&(store, from, _, _)| store == 4 && from == 0x21)
    );
}

#[test]
fn observed_ssf_targets_survive_remap_and_exclusive_replay() {
    use top_host_api::evidence::EdgeKind;
    let mut rom = switching_image();
    // Expand the two calls in the synthetic fixed-bank bootstrap into
    // MOVEA.L #$80000,A1 / JSR (A1) / JSR (A1) / NOP.
    let mut calls = Vec::new();
    fixture::emit(&mut calls, &[0x227c, 8, 0, 0x4e91, 0x4e91, 0x4e71]);
    rom[0x210..0x21c].copy_from_slice(&calls);
    // The Z80 jumps from sound RAM into SSF bank 3 through its own bank $10.
    let mut boot = Vec::new();
    fixture::sound_boot(
        &mut boot,
        &[
            0x3e, 1, 0x32, 0, 0x60, 0xaf, 0x06, 4, 0x32, 0, 0x60, 0x10, 0xfb, 0x21, 0, 0x83, 0xe9,
        ],
    );
    fixture::emit(&mut boot, &[0x4e72, 0x2700]);
    rom[0x21c..0x21c + boot.len()].copy_from_slice(&boot);
    let mut play = new_session(&rom, 1);
    let mut direct = new_session(&rom, 2);
    let mut split = new_session(&rom, 3);
    let mut audio = new_sink();
    assert_eq!(
        run_retained_frame(&mut play, &mut audio),
        RunOutcome::FrameDone
    );
    for (session, stop) in [(&mut direct, false), (&mut split, true)] {
        start_edges(session);
        let mut pcm = new_sink();
        if stop {
            let mut stop_at = |pc| {
                let rule = session
                    .set_rule(Rule {
                        source: M68K,
                        selector: RuleSelector::Instruction { pc },
                    })
                    .unwrap();
                let RunOutcome::Stopped(stop) = run_retained_frame(session, &mut pcm) else {
                    panic!("expected instruction stop at {pc:#x}");
                };
                session.clear_rule(rule).unwrap();
                let cut = edge_cut(session);
                assert_eq!(cut.cut, stop.cut);
                (stop, cut.edges)
            };
            let (_, before_target) = stop_at(0x216);
            assert!(before_target.is_empty());

            // JSR's final prefetch commits on the target's start tick T.
            // ADR-0013 §3 puts the exclusive cut at T+1, retaining that start.
            let (stop, edges) = stop_at(0x8_0000);
            let hit = &stop.stops[0];
            assert!(!hit.pending);
            assert_eq!(stop.cut.edge, hit.at.edge + 1);
            let [call] = edges.as_slice() else {
                panic!("expected only the first banked call, got {edges:?}");
            };
            assert_eq!(call.key.kind, EdgeKind::Call);
            assert_eq!(call.key.origin.physical_offset(), 0x216);
            assert_eq!(call.key.destination.physical_offset(), 0x10_0000);
            assert_eq!((call.first, call.last, call.count), (hit.at, hit.at, 1));
        }
        assert_eq!(run_retained_frame(session, &mut pcm), RunOutcome::FrameDone);
        assert_eq!(audio.frames, pcm.frames);
        assert_eq!(play.state_hash().unwrap(), session.state_hash().unwrap());
        assert_eq!(play.digests().unwrap(), session.digests().unwrap());
        assert_eq!(
            save_bytes(&mut play, StateContext::File),
            save_bytes(session, StateContext::File)
        );
    }
    let cut = edge_cut(&direct);
    let replay = edge_cut(&split);
    assert_eq!(cut.edges, replay.edges);
    assert_eq!(cut.view.records(), replay.view.records());
    assert_eq!((cut.evicted, cut.lost), (replay.evicted, replay.lost));
    for (from, to, kind) in [
        (0x216, 0x10_0000, EdgeKind::Call),
        (0x218, 0x18_0000, EdgeKind::Call),
        (0x10, 0x18_0300, EdgeKind::Jump),
    ] {
        assert!(cut.edges.iter().any(|e| e.key.kind == kind
            && e.key.origin.physical_offset() == from
            && e.key.destination.physical_offset() == to
            && e.count == 1));
    }
}

#[test]
fn observed_transfers_are_bounded_and_clear_revokes_the_frozen_view() {
    let mut rom = fixture::header();
    // Each indirect jump advances to a distinct next instruction.
    for i in 1_u16..=260 {
        fixture::emit(&mut rom, &[0x207c, 0, 0x100 + 8 * i, 0x4ed0]);
    }
    fixture::emit(&mut rom, &[0x4e72, 0x2700, 0x4e71]);
    let mut session = new_session(&rom, 1);
    start_edges(&mut session);
    assert_eq!(
        run_retained_frame(&mut session, &mut new_sink()),
        RunOutcome::FrameDone
    );
    let cut = edge_cut(&session);
    assert_eq!((cut.edges.len(), cut.evicted), (256, 4));
    assert_eq!(cut.edges[0].key.origin.logical(), 0x126);
    let access = cut.access;
    session.clear_cdl().unwrap();
    assert!(access.upgrade().is_none());
    assert!(edge_cut(&session).edges.is_empty());
}

#[test]
fn observed_irq_entries_use_the_interrupted_cpu_and_the_consumed_handler() {
    use top_host_api::evidence::EdgeKind;
    let mut sound = vec![0x31, 0xf0, 0x1f, 0xed, 0x56, 0xfb, 0x76, 0xf3, 0x76];
    sound.resize(0x38, 0);
    sound.extend([0xed, 0x4d]); // RETI
    let mut rom = fixture::header();
    rom[0x78..0x7c].copy_from_slice(&0x420_u32.to_be_bytes());
    fixture::write(&mut rom, 0xc0_0004, 0x8164, true);
    fixture::sound_boot(&mut rom, &sound);
    fixture::emit(&mut rom, &[0x4e72, 0x2000, 0x4e72, 0x2700]); // Wait for VINT, then mask it.
    rom.resize(0x420, 0);
    fixture::emit(&mut rom, &[0x4e71, 0x4e73]);
    let mut session = new_session(&rom, 1);
    start_edges(&mut session);
    let mut pcm = new_sink();
    for _ in 0..3 {
        assert_eq!(
            run_retained_frame(&mut session, &mut pcm),
            RunOutcome::FrameDone
        );
    }
    let cut = edge_cut(&session);
    for (producer, handler) in [(1, 0x420), (2, 0x38)] {
        assert!(cut.edges.iter().any(|e| e.key.kind == EdgeKind::Interrupt
            && e.key.origin.scope().plane().producer.0 == producer
            && e.key.destination.scope().plane().producer.0 == producer
            && e.key.destination.logical() == handler));
    }
}

#[test]
fn trace_exception_uses_the_retired_instruction_as_its_origin() {
    use top_host_api::evidence::EdgeKind;
    let mut rom = fixture::header();
    rom[0x24..0x28].copy_from_slice(&0x200_u32.to_be_bytes());
    // MOVE.W #$a700,SR enables tracing for the following NOP.
    fixture::emit(&mut rom, &[0x46fc, 0xa700, 0x4e71, 0x4e71]);
    rom.resize(0x200, 0);
    fixture::emit(&mut rom, &[0x4e72, 0x2700, 0x4e71]);
    let mut session = new_session(&rom, 1);
    start_edges(&mut session);
    assert_eq!(
        run_retained_frame(&mut session, &mut new_sink()),
        RunOutcome::FrameDone
    );
    let cut = edge_cut(&session);
    assert_eq!((cut.edges.len(), cut.lost), (1, 0));
    let key = cut.edges[0].key;
    assert_eq!(key.kind, EdgeKind::Exception);
    assert_eq!(
        (key.origin.logical(), key.destination.logical()),
        (0x104, 0x200)
    );
}

#[test]
fn replacing_only_the_extension_page_retires_a_work_ram_jump() {
    let mut rom = fixture::header();
    fixture::write(&mut rom, 0xff_00fe, 0x4ee8, true); // JMP (0,A0)
    fixture::write(&mut rom, 0xff_0100, 0, true);
    fixture::emit(&mut rom, &[0x207c, 0, 0x200, 0x4ef9, 0xff, 0xfe]);
    rom.resize(0x200, 0);
    fixture::write(&mut rom, 0xff_0100, 2, true);
    fixture::emit(&mut rom, &[0x4e72, 0x2700, 0x4e71]);
    let mut session = new_session(&rom, 1);
    start_edges(&mut session);
    assert_eq!(
        run_retained_frame(&mut session, &mut new_sink()),
        RunOutcome::FrameDone
    );
    let cut = edge_cut(&session);
    assert_eq!((cut.edges.len(), cut.unavailable, cut.lost), (0, 2, 0));
}

#[test]
fn sound_ram_jump_marks_both_prefix_and_opcode_pages() {
    for (page, unavailable) in [(1, 1), (2, 0)] {
        // LD IX,$10 / JP $ff. Only the E9 byte lives on page 1.
        let mut sound = vec![0xdd, 0x21, 0x10, 0, 0xc3, 0xff, 0];
        sound.resize(0x10, 0);
        sound.extend([0xaf, 0x32, 0, page, 0x76]); // XOR A / LD ($xx00),A / HALT
        sound.resize(0xff, 0);
        sound.extend([0xdd, 0xe9]); // JP (IX)
        let mut rom = fixture::header();
        fixture::sound_boot(&mut rom, &sound);
        fixture::emit(&mut rom, &[0x4e72, 0x2700, 0x4e71]);
        let mut session = new_session(&rom, 1);
        start_edges(&mut session);
        assert_eq!(
            run_retained_frame(&mut session, &mut new_sink()),
            RunOutcome::FrameDone
        );
        let cut = edge_cut(&session);
        assert_eq!((cut.unavailable, cut.lost), (unavailable, 0));
        assert_eq!(cut.edges.len(), usize::from(page == 2));
        if let Some(edge) = cut.edges.first() {
            assert_eq!(edge.key.origin.logical(), 0xff);
            assert_eq!(edge.key.destination.logical(), 0x10);
        }
    }
}

#[test]
fn replaced_work_ram_does_not_supply_bytes_to_an_old_transfer() {
    let mut session = new_session(&cdl_dual_cpu_rom(), 1);
    start_edges(&mut session);
    assert_eq!(
        run_retained_frame(&mut session, &mut new_sink()),
        RunOutcome::FrameDone
    );
    let cut = edge_cut(&session);
    assert_eq!(cut.unavailable, 2);
    assert!(
        cut.edges
            .iter()
            .all(|edge| edge.key.origin.scope().plane().store.0 != 3
                && edge.key.destination.scope().plane().store.0 != 3)
    );
}
