// SPDX-License-Identifier: MPL-2.0
//! Integration tests for the Game Boy / Game Boy Color SM83 debugger (`#819`,
//! ADR-0013, ADR-0025).

use core::num::{NonZeroU32, NonZeroU64};

use top_core::gb::{
    GbCollectorFlags, GbConfig, GbDebugExt, GbExt, GbMemoryRegion, GbObservedEvent,
};
use top_host_api::{
    AccessKind, AccessPhase, AccessSpace, BeamTarget, CoreSession, DebugError, ExecutionPhase,
    FrameOutputs, Probe, RegisterPoke, Rule, RuleAction, RuleHitCategory, RuleOptions,
    RuleSelector, RuleTrigger, RunControl, RunOutcome, StepUnit, StopDetail, Time, VideoOut,
};
use top_session::{
    FrameDigests, GbSession,
    gb::{
        GB_BUS, GB_HRAM, GB_IE, GB_IO, GB_PPU, GB_ROM, GB_SM83, GB_WRAM, GbBankedRule,
        format_gb_banked_address,
    },
};

const INSTANCE: NonZeroU64 = NonZeroU64::MIN;
const FIELD_TICKS: u64 = 280_896;

struct Sink;

impl top_host_api::AudioSink for Sink {
    fn push(&mut self, _: top_host_api::PcmBatch<'_>) {}
}

impl top_host_api::EffectSink for Sink {
    fn stage(&mut self, _: top_host_api::Effect) {}
}

fn finalize_header(rom: &mut [u8], cart_type: u8, rom_size_code: u8, ram_code: u8) {
    rom[0x0147] = cart_type;
    rom[0x0148] = rom_size_code;
    rom[0x0149] = ram_code;
    rom[0x014d] = rom[0x0134..0x014d]
        .iter()
        .fold(0u8, |sum, &byte| sum.wrapping_sub(byte).wrapping_sub(1));
}

fn make_dmg_rom(code_at_0150: &[u8]) -> Box<[u8]> {
    let mut rom = vec![0u8; 0x8000];
    rom[0x0100..0x0103].copy_from_slice(&[0xc3, 0x50, 0x01]); // JP $0150
    rom[0x0150..0x0150 + code_at_0150.len()].copy_from_slice(code_at_0150);
    finalize_header(&mut rom, 0x00, 0x00, 0x00);
    rom.into_boxed_slice()
}

fn boot_dmg(code_at_0150: &[u8]) -> GbSession {
    GbSession::boot(
        GbConfig::dmg_handover(),
        make_dmg_rom(code_at_0150),
        INSTANCE,
    )
    .unwrap()
}

fn run_play_frame(session: &mut GbSession) {
    let mut out = FrameOutputs {
        video: VideoOut::None,
        audio: &mut Sink,
        effects: &mut Sink,
    };
    assert_eq!(
        session.run_frame(
            RunControl {
                video: true,
                audio: true,
                audio_never_needed: false,
                phase: ExecutionPhase::Retained,
            },
            &mut out,
        ),
        RunOutcome::FrameDone
    );
}

fn run_debug_frame(session: &mut GbSession) -> RunOutcome {
    let mut out = FrameOutputs {
        video: VideoOut::None,
        audio: &mut Sink,
        effects: &mut Sink,
    };
    session.run_frame_debug(
        RunControl {
            video: true,
            audio: true,
            audio_never_needed: false,
            phase: ExecutionPhase::Retained,
        },
        &mut out,
    )
}

fn evidence(session: &mut GbSession) -> (Time, u64, Option<FrameDigests>) {
    (
        session.cut(),
        session.state_hash().unwrap(),
        session.digests(),
    )
}

#[test]
fn collectors_produce_bit_identical_digests_to_play() {
    let code: &[u8] = &[
        0x3e, 0x00, // $0150: LD A, $00
        0x3c, // $0152: INC A
        0xea, 0x00, 0xc0, // $0153: LD ($C000), A
        0xe0, 0x80, // $0156: LDH ($FF80), A
        0x18, 0xf8, // $0158: JR $0152
    ];

    let mut baseline = boot_dmg(code);
    let mut baseline_evidence = Vec::new();
    for _ in 0..3 {
        run_play_frame(&mut baseline);
        baseline_evidence.push(evidence(&mut baseline));
        assert!(baseline.observed_events().is_empty());
    }

    let mut collected = boot_dmg(code);
    collected.attach_debugger().unwrap();
    let all_collectors = GbCollectorFlags::INSTRUCTIONS
        .union(GbCollectorFlags::BUS_ACCESSES)
        .union(GbCollectorFlags::INTERRUPTS)
        .union(GbCollectorFlags::PPU_LINES);
    collected.set_collector_flags(all_collectors).unwrap();
    for expected in &baseline_evidence {
        assert_eq!(run_debug_frame(&mut collected), RunOutcome::FrameDone);
        assert_eq!(evidence(&mut collected), *expected);
    }
    assert!(
        collected
            .observed_events()
            .iter()
            .any(|ev| matches!(ev, GbObservedEvent::Insn { .. }))
    );
    assert!(
        collected
            .observed_events()
            .iter()
            .any(|ev| matches!(ev, GbObservedEvent::BusAccess { .. }))
    );
    assert!(
        collected
            .observed_events()
            .iter()
            .any(|ev| matches!(ev, GbObservedEvent::PpuLine { .. }))
    );
}

#[test]
fn mid_frame_stops_and_mark_rules_produce_bit_identical_digests() {
    let code: &[u8] = &[
        0x3e, 0x00, // $0150: LD A, $00
        0x3c, // $0152: INC A
        0xea, 0x00, 0xc0, // $0153: LD ($C000), A
        0xe0, 0x80, // $0156: LDH ($FF80), A
        0x18, 0xf8, // $0158: JR $0152
    ];
    let mut baseline = boot_dmg(code);
    let mut baseline_evidence = Vec::new();
    for _ in 0..3 {
        run_play_frame(&mut baseline);
        baseline_evidence.push(evidence(&mut baseline));
    }

    let mut stopped = boot_dmg(code);
    stopped.attach_debugger().unwrap();
    let _never = stopped
        .set_rule(Rule {
            source: GB_SM83,
            selector: RuleSelector::Conditional {
                trigger: RuleTrigger::Pc(0x0152),
                options: RuleOptions {
                    condition: Some("A == 255 && B == 99".into()),
                    action: RuleAction::Stop,
                    every: None,
                    once: false,
                },
            },
        })
        .unwrap();
    let mark_id = stopped
        .set_rule(Rule {
            source: GB_SM83,
            selector: RuleSelector::Conditional {
                trigger: RuleTrigger::Pc(0x0153),
                options: RuleOptions {
                    condition: Some("A == 5".into()),
                    action: RuleAction::Mark,
                    every: None,
                    once: true,
                },
            },
        })
        .unwrap();
    let once_bp = stopped
        .set_rule(Rule {
            source: GB_SM83,
            selector: RuleSelector::Conditional {
                trigger: RuleTrigger::Pc(0x0156),
                options: RuleOptions {
                    condition: Some("A == 10".into()),
                    action: RuleAction::Stop,
                    every: None,
                    once: true,
                },
            },
        })
        .unwrap();

    let mut saw_mid_frame_stop = false;
    for expected in &baseline_evidence {
        loop {
            match run_debug_frame(&mut stopped) {
                RunOutcome::FrameDone => break,
                RunOutcome::Stopped(reason) => {
                    if !reason.field_finalized {
                        saw_mid_frame_stop = true;
                        assert!(reason.stops.iter().any(|s| s.rule_id == once_bp));
                    }
                }
            }
        }
        assert_eq!(evidence(&mut stopped), *expected);
    }
    assert!(saw_mid_frame_stop);
    assert_eq!(stopped.rule_status(mark_id).unwrap().actions, 1);
    assert!(
        stopped
            .rule_hits()
            .iter()
            .any(|hit| hit.rule_id == mark_id && hit.category == RuleHitCategory::Mark)
    );
}

#[test]
fn bank_aware_sm83_disassembly_and_bank_qualified_breakpoints() {
    let mut rom = vec![0u8; 0x1_0000];
    rom[0x0100..0x0103].copy_from_slice(&[0xc3, 0x50, 0x01]); // JP $0150
    let bank0_code: &[u8] = &[
        0xcd, 0x00, 0x40, // $0150: CALL $4000 (bank 1 active)
        0x3e, 0x02, // $0153: LD A, $02
        0xea, 0x00, 0x20, // $0155: LD ($2000), A (MBC1 select ROM bank 2)
        0xcd, 0x00, 0x40, // $0158: CALL $4000 (bank 2 active)
        0x18, 0xfe, // $015B: JR $015B
    ];
    rom[0x0150..0x0150 + bank0_code.len()].copy_from_slice(bank0_code);
    rom[0x4000..0x4003].copy_from_slice(&[0x3e, 0x11, 0xc9]); // Bank 1
    rom[0x8000..0x8005].copy_from_slice(&[0x3e, 0x22, 0xcb, 0x7f, 0xc9]); // Bank 2
    rom[0xc000..0xc004].copy_from_slice(&[0x01, 0x34, 0x12, 0xc9]); // Bank 3
    finalize_header(&mut rom, 0x01, 0x01, 0x00);

    let mut session =
        GbSession::boot(GbConfig::dmg_handover(), rom.into_boxed_slice(), INSTANCE).unwrap();
    session.attach_debugger().unwrap();

    let rows0 = session.disassemble_at(0x0150, 2).unwrap();
    assert_eq!(rows0[0].formatted_address, "00:0150");
    assert_eq!(rows0[0].text, "CALL $4000");
    assert_eq!(rows0[1].formatted_address, "00:0153");
    assert_eq!(rows0[1].text, "LD A, $02");

    let rows1 = session.disassemble_at(0x4000, 2).unwrap();
    assert_eq!(rows1[0].formatted_address, "01:4000");
    assert_eq!(rows1[0].text, "LD A, $11");

    let rows3 = session
        .disassemble_bank(GbMemoryRegion::RomX, 3, 0x4000, 2)
        .unwrap();
    assert_eq!(rows3[0].formatted_address, "03:4000");
    assert_eq!(rows3[0].text, "LD BC, $1234");
    assert_eq!(
        format_gb_banked_address(session.system().gb_banked_address(0x4000)),
        "01:4000"
    );

    let bp_bank2 = session
        .set_banked_rule(GbBankedRule::exec_banked(2, 0x4000))
        .unwrap();
    let stop = session
        .debug_run_until(Time::gb(FIELD_TICKS))
        .unwrap()
        .expect("must stop at 02:4000");
    assert_eq!(stop.stops.len(), 1);
    assert_eq!(stop.stops[0].rule_id, bp_bank2);
    assert_eq!(
        stop.stops[0]
            .location
            .as_ref()
            .and_then(|loc| loc.label.as_ref())
            .map(|(text, off)| (text.as_str(), *off)),
        Some(("02:4000", 0))
    );
    let rows2 = session.disassemble_at(0x4000, 3).unwrap();
    assert_eq!(rows2[0].formatted_address, "02:4000");
    assert_eq!(rows2[0].text, "LD A, $22");
    assert_eq!(rows2[1].formatted_address, "02:4002");
    assert_eq!(rows2[1].text, "BIT 7, A");
    assert_eq!(rows2[2].text, "RET");

    let hram_listing = session.listing(GB_SM83, 0xff80, 1).unwrap();
    assert_eq!(
        hram_listing[0]
            .label
            .as_ref()
            .map(|(text, off)| (text.as_str(), *off)),
        Some(("00:FF80", 0))
    );
    let ie_listing = session.listing(GB_SM83, 0xffff, 1).unwrap();
    assert_eq!(
        ie_listing[0]
            .label
            .as_ref()
            .map(|(text, off)| (text.as_str(), *off)),
        Some(("00:FFFF", 0))
    );
}

#[test]
fn cgb_bank_aware_vram_and_wram_disassembly() {
    let mut rom = vec![0u8; 0x8000];
    rom[0x0143] = 0x80; // CGB compatible
    rom[0x0100..0x0103].copy_from_slice(&[0xc3, 0x50, 0x01]);
    let code: &[u8] = &[
        0x3e, 0x03, // $0150: LD A, $03
        0xe0, 0x70, // $0152: LDH ($FF70), A (SVBK = 3)
        0x3e, 0x01, // $0154: LD A, $01
        0xe0, 0x4f, // $0156: LDH ($FF4F), A (VBK = 1)
        0x18, 0xfe, // $0158: JR $0158
    ];
    rom[0x0150..0x0150 + code.len()].copy_from_slice(code);
    finalize_header(&mut rom, 0x00, 0x00, 0x00);

    let mut session =
        GbSession::boot(GbConfig::cgb_handover(), rom.into_boxed_slice(), INSTANCE).unwrap();
    session.attach_debugger().unwrap();
    let bp = session
        .set_rule(Rule {
            source: GB_SM83,
            selector: RuleSelector::Instruction { pc: 0x0158 },
        })
        .unwrap();
    let stop = session
        .debug_run_until(Time::gb(FIELD_TICKS))
        .unwrap()
        .expect("must stop at $0158");
    assert_eq!(stop.stops[0].rule_id, bp);

    let wram_rows = session.disassemble_at(0xd000, 1).unwrap();
    assert_eq!(wram_rows[0].formatted_address, "03:D000");
    let vram_rows = session.disassemble_at(0x8000, 1).unwrap();
    assert_eq!(vram_rows[0].formatted_address, "01:8000");
    assert_eq!(
        session
            .evaluate_gb_expression("wram_bank == 3 && vram_bank == 1")
            .unwrap(),
        1
    );
    assert_eq!(
        session
            .evaluate_gb_expression("(SVBK & 7) == 3 && (VBK & 1) == 1")
            .unwrap(),
        1
    );
}

#[test]
fn read_write_watchpoints_filter_by_value_and_condition() {
    let code: &[u8] = &[
        0x06, 0x00, // $0150: LD B, $00
        0x04, // $0152: INC B
        0x3e, 0x41, // $0153: LD A, $41
        0xea, 0x10, 0xc0, // $0155: LD ($C010), A
        0x3e, 0x42, // $0158: LD A, $42
        0xea, 0x10, 0xc0, // $015A: LD ($C010), A
        0xfa, 0x10, 0xc0, // $015D: LD A, ($C010)
        0x18, 0xf0, // $0160: JR $0152
    ];
    let mut session = boot_dmg(code);
    session.attach_debugger().unwrap();

    let wr_rule = session
        .set_banked_rule(
            GbBankedRule::write_range(0xc010..=0xc010)
                .with_value(0x42)
                .with_condition("B == 2 && LCDC & $80 != 0 && val == $42 && addr == $C010"),
        )
        .unwrap();
    let stop = session
        .debug_run_until(Time::gb(FIELD_TICKS))
        .unwrap()
        .expect("conditional write watchpoint must hit");
    assert_eq!(stop.stops[0].rule_id, wr_rule);
    assert!(matches!(
        stop.stops[0].detail,
        StopDetail::Access {
            address: 0xc010,
            kind: AccessKind::Write,
            value: Some(0x42),
            ..
        }
    ));
    assert_eq!(session.system().gb_registers().b, 2);
    assert_eq!(
        session.evaluate_gb_expression("peek8(gb, $C010)").unwrap(),
        0x42
    );
    assert_eq!(
        session
            .evaluate_gb_expression("B == 2 && LCDC == $91")
            .unwrap(),
        1
    );
    session.clear_rule(wr_rule).unwrap();

    let rd_rule = session
        .set_rule(Rule {
            source: GB_SM83,
            selector: RuleSelector::Access {
                space: AccessSpace::Architectural(GB_BUS),
                addresses: 0xc010..=0xc010,
                kind: AccessKind::Read,
                lanes: 1,
                phase: AccessPhase::Post,
                value: Some(0x42),
                status: None,
                action: RuleAction::Stop,
            },
        })
        .unwrap();
    let rd_stop = session
        .debug_run_until(Time::gb(FIELD_TICKS))
        .unwrap()
        .expect("read watchpoint must hit");
    assert_eq!(rd_stop.stops[0].rule_id, rd_rule);
    assert!(matches!(
        rd_stop.stops[0].detail,
        StopDetail::Access {
            address: 0xc010,
            kind: AccessKind::Read,
            value: Some(0x42),
            ..
        }
    ));
}

#[test]
fn conditional_beam_io_expression_and_unavailable_disable() {
    let code: &[u8] = &[
        0x06, 0x00, // $0150: LD B, $00
        0x04, // $0152: INC B
        0x18, 0xfd, // $0153: JR $0152
    ];
    let mut session = boot_dmg(code);
    session.attach_debugger().unwrap();

    let beam_bp = session
        .set_rule(Rule {
            source: GB_SM83,
            selector: RuleSelector::Conditional {
                trigger: RuleTrigger::Pc(0x0152),
                options: RuleOptions {
                    condition: Some("LY == 5 && line == 5 && frame == 0".into()),
                    action: RuleAction::Stop,
                    every: NonZeroU32::new(1),
                    once: true,
                },
            },
        })
        .unwrap();
    let beam_stop = session
        .debug_run_until(Time::gb(FIELD_TICKS))
        .unwrap()
        .expect("beam conditional bp must hit");
    assert_eq!(beam_stop.stops[0].rule_id, beam_bp);
    assert_eq!(session.system().gb_beam().line, 5);
    assert_eq!(session.evaluate_gb_expression("LY").unwrap(), 5);

    let div0_bp = session
        .set_rule(Rule {
            source: GB_SM83,
            selector: RuleSelector::Conditional {
                trigger: RuleTrigger::Pc(0x0152),
                options: RuleOptions {
                    condition: Some("1 / 0".into()),
                    action: RuleAction::Stop,
                    every: None,
                    once: false,
                },
            },
        })
        .unwrap();
    let reached = session
        .debug_run_until(Time::gb(session.cut().edge + 4_000))
        .unwrap();
    assert!(reached.is_none());
    let status = session.rule_status(div0_bp).unwrap();
    assert!(status.disabled);
    assert_eq!(status.unavailable, 1);
}

fn make_nested_call_irq_rom() -> Vec<u8> {
    let mut rom = vec![0u8; 0x8000];
    rom[0x0040..0x0043].copy_from_slice(&[0x0e, 0x99, 0xd9]); // LD C, $99; RETI
    rom[0x0100..0x0103].copy_from_slice(&[0xc3, 0x50, 0x01]); // JP $0150
    rom[0x0150..0x015b].copy_from_slice(&[
        0xcd, 0x60, 0x01, // $0150: CALL $0160
        0x3e, 0x01, // $0153: LD A, $01
        0xe0, 0xff, // $0155: LDH ($FFFF), A
        0xfb, // $0157: EI
        0x00, // $0158: NOP
        0x18, 0xfe, // $0159: JR $0159
    ]);
    rom[0x0160..0x0165].copy_from_slice(&[
        0xcd, 0x70, 0x01, // $0160: CALL $0170
        0x3c, // $0163: INC A
        0xc9, // $0164: RET
    ]);
    rom[0x0170..0x0172].copy_from_slice(&[0x00, 0xc9]); // $0170: NOP; RET
    finalize_header(&mut rom, 0x00, 0x00, 0x00);
    rom
}

#[test]
fn step_instruction_over_out_and_next_interrupt() {
    let rom = make_nested_call_irq_rom();
    let mut s1 = GbSession::boot(
        GbConfig::dmg_handover(),
        rom.clone().into_boxed_slice(),
        INSTANCE,
    )
    .unwrap();
    s1.attach_debugger().unwrap();
    assert_eq!(s1.system().gb_registers().pc, 0x0100);

    let entry_id = s1.step(StepUnit::Instruction { master: GB_SM83 }).unwrap();
    let stop1 = s1
        .debug_run_until(Time::gb(FIELD_TICKS))
        .unwrap()
        .expect("step instruction must stop");
    assert_eq!(stop1.stops[0].rule_id, entry_id);
    assert_eq!(s1.system().gb_registers().pc, 0x0150);

    let caller_sp = s1.system().gb_registers().sp;
    let over_id = s1.step(StepUnit::Over { master: GB_SM83 }).unwrap();
    let over_stop = s1
        .debug_run_until(Time::gb(FIELD_TICKS))
        .unwrap()
        .expect("step over must stop at return address");
    assert_eq!(over_stop.stops[0].rule_id, over_id);
    assert_eq!(s1.system().gb_registers().pc, 0x0153);
    assert_eq!(s1.system().gb_registers().sp, caller_sp);

    let irq_id = s1.step_next_interrupt().unwrap();
    let irq_stop = s1
        .debug_run_until(Time::gb(FIELD_TICKS * 2))
        .unwrap()
        .expect("next interrupt must stop at VBlank vector");
    assert_eq!(irq_stop.stops[0].rule_id, irq_id);
    assert!(matches!(
        irq_stop.stops[0].detail,
        StopDetail::HandlerEntry { pc: 0x0040, .. }
    ));
    let activity = irq_stop.stops[0].activity.as_ref().unwrap();
    assert!(activity.interrupt_accepted);
    assert_eq!(activity.exception_vector, Some(0));
    assert_eq!(s1.system().gb_registers().pc, 0x0040);

    let mut s2 =
        GbSession::boot(GbConfig::dmg_handover(), rom.into_boxed_slice(), INSTANCE).unwrap();
    s2.attach_debugger().unwrap();
    let _ = s2
        .step(StepUnit::RunTo {
            master: GB_SM83,
            pc: 0x0160,
        })
        .unwrap();
    let _ = s2
        .debug_run_until(Time::gb(FIELD_TICKS))
        .unwrap()
        .expect("run_to $0160");
    assert_eq!(s2.system().gb_registers().pc, 0x0160);

    let out_id = s2.step(StepUnit::Out { master: GB_SM83 }).unwrap();
    let out_stop = s2
        .debug_run_until(Time::gb(FIELD_TICKS))
        .unwrap()
        .expect("step out must stop at caller $0153");
    assert_eq!(out_stop.stops[0].rule_id, out_id);
    assert_eq!(s2.system().gb_registers().pc, 0x0153);
}

#[test]
fn step_line_run_to_beam_and_step_field() {
    let rom = make_nested_call_irq_rom();
    let mut s3 =
        GbSession::boot(GbConfig::dmg_handover(), rom.into_boxed_slice(), INSTANCE).unwrap();
    s3.attach_debugger().unwrap();
    let line_id = s3.step(StepUnit::Line).unwrap();
    let line_stop = s3
        .debug_run_until(Time::gb(FIELD_TICKS))
        .unwrap()
        .expect("step line must stop at dot 0 of next line");
    assert_eq!(line_stop.stops[0].rule_id, line_id);
    let beam = s3.beam().unwrap();
    assert_eq!(beam.line, 0);
    assert_eq!(beam.clock, 0);

    let beam_id = s3.run_to_beam(12, 84).unwrap();
    let beam_stop = s3
        .debug_run_until(Time::gb(FIELD_TICKS))
        .unwrap()
        .expect("run_to_beam must stop at exact (12, 84)");
    assert_eq!(beam_stop.stops[0].rule_id, beam_id);
    assert_eq!(s3.system().gb_beam().line, 12);
    assert_eq!(s3.system().gb_beam().dot, 84);

    let position_id = s3
        .step(StepUnit::Beam(BeamTarget::Position {
            line: 20,
            clock: 120,
        }))
        .unwrap();
    let position_stop = s3
        .debug_run_until(Time::gb(FIELD_TICKS))
        .unwrap()
        .expect("StepUnit::Beam must stop at (20, 120)");
    assert_eq!(position_stop.stops[0].rule_id, position_id);
    assert_eq!(s3.system().gb_beam().line, 20);
    assert_eq!(s3.system().gb_beam().dot, 120);

    let field_id = s3.step(StepUnit::Field).unwrap();
    let field_stop = s3
        .debug_run_until(Time::gb(FIELD_TICKS * 2))
        .unwrap()
        .expect("step field must stop at frame end");
    assert!(field_stop.field_finalized);
    assert!(field_stop.stops.iter().any(|s| s.rule_id == field_id));
}

#[test]
fn claim_exit_gate_refuses_attach_and_passive_inspection_is_side_effect_free() {
    let code: &[u8] = &[0x18, 0xfe];
    let mut session = boot_dmg(code);

    let mut buf = [0u8; 1];
    assert_eq!(session.peek(GB_WRAM, 0, &mut buf), Err(DebugError::Refused));
    assert_eq!(
        session.set_rule(Rule {
            source: GB_SM83,
            selector: RuleSelector::Instruction { pc: 0x0150 },
        }),
        Err(DebugError::Refused)
    );

    session.set_integrity_mode(true);
    let hash_before = session.state_hash().unwrap();
    assert!(session.integrity_mode());
    assert_eq!(session.attach_debugger(), Err(DebugError::Refused));
    assert!(session.integrity_mode());
    assert!(!session.debugger_attached());
    assert_eq!(session.state_hash().unwrap(), hash_before);

    let _ = session.exit_integrity_claim();
    assert!(!session.integrity_mode());
    session.attach_debugger().unwrap();
    assert!(session.debugger_attached());

    session.peek(GB_WRAM, 0, &mut buf).unwrap();
    let _ = session.registers(GB_SM83).unwrap();
    let _ = session.location(GB_SM83).unwrap();
    assert_eq!(session.state_hash().unwrap(), hash_before);
    assert_eq!(session.debug_outside_writes(), 0);

    assert_eq!(
        session.edit_memory(GB_WRAM, 0, &[0xaa]),
        Err(DebugError::Refused)
    );
    assert_eq!(
        session.poke_register(RegisterPoke {
            master: GB_SM83,
            name: "A",
            value: 0x55,
        }),
        Err(DebugError::Refused)
    );
    assert_eq!(session.add_freeze(GB_WRAM, 0, 1), Err(DebugError::Refused));
}

#[test]
fn mutation_and_freeze_are_separately_gated_and_reasserted() {
    let code: &[u8] = &[
        0x3e, 0x77, // $0150: LD A, $77
        0xea, 0x00, 0xc0, // $0152: LD ($C000), A
        0x18, 0xf9, // $0155: JR $0150
    ];
    let mut session = boot_dmg(code);
    session.attach_debugger().unwrap();

    // Opening mutation gate leaves freeze gate closed.
    session.set_mutation_allowed(true).unwrap();
    assert_eq!(session.add_freeze(GB_WRAM, 0, 1), Err(DebugError::Refused));
    assert_eq!(
        session.edit_memory(GB_ROM, 0, &[0x00]),
        Err(DebugError::Refused)
    );
    assert_eq!(
        session.edit_memory(GB_BUS, 0xc000, &[0x00]),
        Err(DebugError::Refused)
    );
    assert_eq!(
        session.edit_memory(GB_IO, 0x40, &[0x00]),
        Err(DebugError::Refused)
    );

    let orig_wram = session.system().gb_wram()[0];
    let edited = orig_wram ^ 0xff;
    session.edit_memory(GB_WRAM, 0, &[edited]).unwrap();
    assert_eq!(session.system().gb_wram()[0], edited);
    assert_eq!(session.debug_outside_writes(), 1);
    assert!(session.mutation_transcript().unwrap().can_undo);
    session.undo_mutation().unwrap();
    assert_eq!(session.system().gb_wram()[0], orig_wram);
    assert!(session.mutation_transcript().unwrap().can_redo);
    session.redo_mutation().unwrap();
    assert_eq!(session.system().gb_wram()[0], edited);

    let orig_a = session.system().gb_registers().a;
    session
        .poke_register(RegisterPoke {
            master: GB_SM83,
            name: "A",
            value: 0x99,
        })
        .unwrap();
    assert_eq!(session.system().gb_registers().a, 0x99);
    session.undo_mutation().unwrap();
    assert_eq!(session.system().gb_registers().a, orig_a);

    session.edit_memory(GB_HRAM, 0, &[0x33]).unwrap();
    assert_eq!(session.system().gb_hram()[0], 0x33);
    session.edit_memory(GB_IE, 0, &[0x01]).unwrap();
    assert_eq!(session.system().gb_board().ie_reg, 0x01);

    session.set_freeze_allowed(true).unwrap();
    session.edit_memory(GB_WRAM, 1, &[0x5a]).unwrap();
    let freeze_id = session.add_freeze(GB_WRAM, 1, 1).unwrap();
    assert_eq!(session.freezes().len(), 1);
    session.edit_memory(GB_WRAM, 1, &[0x00]).unwrap();
    assert_eq!(session.system().gb_wram()[1], 0x00);
    assert_eq!(run_debug_frame(&mut session), RunOutcome::FrameDone);
    assert_eq!(session.system().gb_wram()[1], 0x5a);
    session.remove_freeze(freeze_id).unwrap();
    assert!(session.freezes().is_empty());

    let _field_rule = session
        .set_rule(Rule {
            source: GB_PPU,
            selector: RuleSelector::Field { index: 2 },
        })
        .unwrap();
    assert!(matches!(
        run_debug_frame(&mut session),
        RunOutcome::Stopped(_)
    ));

    session.detach_debugger();
    assert!(!session.debugger_attached());
    assert!(!session.armed());
}

#[test]
fn enter_integrity_claim_checks_boot_class_for_hardcore_ranked_and_verify() {
    for claim in [
        top_session::IntegrityClaim::Hardcore,
        top_session::IntegrityClaim::Ranked,
        top_session::IntegrityClaim::Verify,
    ] {
        let mut session = boot_dmg(&[0x18, 0xfe]);
        assert!(matches!(
            session.enter_integrity_claim(claim),
            Err(DebugError::IntegrityOption(
                "Game Boy integrity claims require an official boot ROM."
            ))
        ));
        assert!(!session.integrity_mode());
        assert_eq!(session.active_integrity_claim(), None);
    }
}
