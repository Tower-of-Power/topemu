// SPDX-License-Identifier: MPL-2.0
//! P-6 through P-9. All processor programs and translation entries are synthetic.

use super::*;
use crate::pippin::debug::translate;
use top_core::pippin::observe::{Cpu, msr};
use top_host_api::{
    AccessKind, AccessPhase, AccessSpace, AddressSpace, DebugError, PIPPIN_CPU, PIPPIN_DATA,
    PIPPIN_INSTRUCTION, PIPPIN_PHYSICAL, PippinFault, PippinPath, Rule, RuleAction, RuleSelector,
    SourceId, StepUnit, StopDetail,
};

const RESET: u32 = 0xfff0_0100;
const STEP: StepUnit = StepUnit::Instruction { master: PIPPIN_CPU };

#[path = "device_tests.rs"]
mod devices;
#[path = "mac_tests.rs"]
mod mac;
#[path = "trace_tests.rs"]
mod trace;

fn at(pc: u32) -> Rule {
    Rule {
        source: PIPPIN_CPU,
        selector: RuleSelector::Instruction { pc },
    }
}

fn physical(address: u64) -> Rule {
    Rule {
        source: PIPPIN_CPU,
        selector: RuleSelector::Access {
            space: AccessSpace::Architectural(PIPPIN_PHYSICAL),
            addresses: address..=address,
            kind: AccessKind::Execute,
            lanes: 0,
            phase: AccessPhase::Pre,
            value: None,
            status: None,
            action: RuleAction::Stop,
        },
    }
}

fn stop(session: &mut PippinSession) -> StopReason {
    let mut sound = Sound::default();
    let mut out = FrameOutputs {
        audio: &mut sound,
        video: VideoOut::None,
        effects: &mut Effects,
    };
    let RunOutcome::Stopped(reason) = session.run_frame(RETAIN, &mut out) else {
        panic!("expected a debugger stop");
    };
    assert!(matches!(out.video, VideoOut::None));
    assert_eq!(sound.count, 0);
    assert_eq!(session.cut(), reason.cut);
    assert!(!reason.field_finalized);
    assert!(session.digests().is_none());
    reason
}

fn boot(words: Vec<u32>) -> PippinSession {
    start(Launch::new(Model::Atmark, program(words), CivilTime::MIN))
}

#[test]
fn pippin_probe_lists_big_endian_words_and_all_register_banks_at_the_reset_cut() {
    let mut session = boot(vec![0x3860_0007, 0x6000_0000, 0, 0x4bff_fff4]);
    let hash = session.state_hash().unwrap();
    assert!(session.caps().probe);
    let probe = session.probe().unwrap();
    assert_eq!(probe.cpus()[0].address_mask(), u64::from(u32::MAX));
    assert_eq!(probe.sources(), &[(PIPPIN_CPU, "PowerPC 603")]);
    assert!(probe.pippin_ext_mut().is_some());
    let regs = probe.registers(PIPPIN_CPU).unwrap();
    let value = |name| {
        let reg = regs.iter().find(|r| r.name == name).unwrap();
        (reg.value, reg.bits)
    };
    assert_eq!(value("PC"), (u64::from(RESET), 32));
    assert_eq!(value("PVR"), (0x0003_0302, 32));
    assert_eq!(value("MSR"), (0x40, 32));
    assert_eq!(value("DEC"), (u64::from(u32::MAX), 32));
    for name in [
        "R31", "SHADOW3", "SPRG3", "IBAT3L", "DBAT3U", "SR15", "IABR",
    ] {
        assert_eq!(value(name), (0, 32));
    }
    for name in ["F0", "F31", "TB"] {
        assert_eq!(value(name), (0, 64));
    }
    let here = probe.location(PIPPIN_CPU).unwrap();
    assert_eq!(here.pc, RESET);
    assert_eq!(here.bytes, [0x38, 0x60, 0, 7]);
    assert!(here.complete);
    let rows = probe.listing(PIPPIN_CPU, RESET, 4).unwrap();
    assert_eq!(rows[0].text, "li r3,7");
    assert_eq!(rows[1].text, "nop");
    assert_eq!(rows[2].bytes, [0; 4]);
    assert_eq!(rows[3].text, "b 0xfff00100");
    assert_eq!(probe.disassemble(PIPPIN_CPU, RESET, &[0; 3]), None);
    assert_eq!(
        probe.disassemble(PIPPIN_CPU, RESET, &here.bytes).unwrap(),
        rows[0].text
    );
    assert_eq!(probe.listing(PIPPIN_CPU, 0xffff_fffc, 2).unwrap().len(), 1);
    assert_eq!(
        probe.listing(PIPPIN_CPU, RESET + 1, 1),
        Err(DebugError::InvalidTarget)
    );
    assert_eq!(probe.registers(SourceId(1)), Err(DebugError::InvalidTarget));
    assert_eq!(session.state_hash().unwrap(), hash);
}

#[test]
fn pippin_peeks_follow_aliases_and_refuse_holes_devices_and_wrap_atomically() {
    let mut session = boot(vec![]);
    let hash = session.state_hash().unwrap();
    let probe = session.probe().unwrap();
    assert!(probe.editable_spaces().is_empty());
    let mut bytes = [0; 4];
    for space in [PIPPIN_INSTRUCTION, PIPPIN_DATA, PIPPIN_PHYSICAL] {
        assert_eq!(probe.memory_len(space), Some(1 << 32));
        probe.peek(space, u64::from(RESET), &mut bytes).unwrap();
        assert_eq!(bytes, 0x4800_0000_u32.to_be_bytes());
        probe.peek(space, 0x0040_0000, &mut bytes).unwrap();
        let mut original = [0; 4];
        probe.peek(space, 0x200, &mut original).unwrap();
        assert_eq!(bytes, original);
        probe.peek(space, 0xf000_0ffe, &mut bytes).unwrap();
        for address in [0x0040_0ffe, 0xf080_0000, 0xf010_0000] {
            bytes.fill(0x5a);
            assert_eq!(
                probe.peek(space, address, &mut bytes),
                Err(DebugError::Unavailable)
            );
            assert_eq!(bytes, [0x5a; 4]);
        }
        for address in [0xffff_fffe, u64::MAX] {
            assert_eq!(
                probe.peek(space, address, &mut bytes),
                Err(DebugError::InvalidTarget)
            );
            assert_eq!(bytes, [0x5a; 4]);
        }
    }
    assert_eq!(
        probe.peek(AddressSpace(99), 0, &mut bytes),
        Err(DebugError::InvalidTarget)
    );
    assert_eq!(session.system().machine().board().memory().unanswered, 0);
    assert_eq!(session.state_hash().unwrap(), hash);
}

#[test]
fn pippin_translation_reports_refill_inputs_without_changing_lru_or_miss_registers() {
    let mut cpu = Cpu::new(0x302);
    cpu.reg.msr = msr::IR | msr::DR;
    cpu.reg.sr[1] = 7;
    let ea = 0x1000_012c;
    cpu.dtlb.load(ea, false, 0x8000_0380, 0x0030_0002);
    cpu.dtlb.load(ea, true, 0x8000_0400, 0x0040_0082);
    cpu.itlb.load(ea, false, 0x8000_0380, 0x0050_0002);
    let before = cpu.clone();
    let load = translate(&cpu, ea, AccessKind::Read);
    assert_eq!(load.path, PippinPath::Segment(7));
    assert_eq!(load.physical, Ok(0x0030_012c));
    assert_eq!(
        translate(&cpu, ea, AccessKind::Execute).physical,
        Ok(0x0050_012c)
    );
    // C is clear in the data entry. A store enters the refill handler.
    for (access, address, vector, way) in [
        (AccessKind::Write, ea, 0x1200, true),
        (AccessKind::Read, ea + 0x1000, 0x1100, false),
        (AccessKind::Execute, ea + 0x1000, 0x1000, false),
    ] {
        let hash = if address == ea { 7 } else { 6 };
        assert_eq!(
            translate(&cpu, address, access).physical,
            Err(PippinFault::Miss {
                vector,
                way,
                compare: 0x8000_0380,
                hashes: [hash << 6, (0x3ff - hash) << 6],
            })
        );
    }
    assert_eq!(cpu, before);
}

#[test]
fn pippin_translation_obeys_guarded_pages_segment_keys_and_bat_priority() {
    let mut cpu = Cpu::new(0x302);
    let ea = 0x3000_1000;
    let view = |cpu: &Cpu, access| translate(cpu, ea, access).physical;
    cpu.reg.msr = msr::IR | msr::DR;
    cpu.itlb.load(ea, false, 0x8000_0000, 0x100a);
    assert_eq!(view(&cpu, AccessKind::Execute), Err(PippinFault::NoExecute));
    cpu.reg.sr[3] = 0x8000_0000;
    assert_eq!(view(&cpu, AccessKind::Read), Err(PippinFault::DirectStore));
    assert_eq!(view(&cpu, AccessKind::Execute), Err(PippinFault::NoExecute));
    cpu.reg.sr[3] = 0x4000_0000;
    cpu.dtlb.load(ea, false, 0x8000_0000, 0x4080);
    assert_eq!(view(&cpu, AccessKind::Read), Err(PippinFault::Protection));
    cpu.reg.dbat[0] = [0x3000_0002, 0x0002_0001];
    cpu.reg.ibat[0] = [0x3000_0002, 0x0004_000a];
    assert_eq!(view(&cpu, AccessKind::Read), Ok(0x0002_1000));
    assert_eq!(view(&cpu, AccessKind::Write), Err(PippinFault::Protection));
    assert_eq!(view(&cpu, AccessKind::Execute), Err(PippinFault::NoExecute));
    cpu.reg.msr |= msr::PR;
    assert_eq!(view(&cpu, AccessKind::Read), Ok(0x4000));
}

#[test]
fn pippin_physical_breakpoint_follows_an_instruction_bat_and_keeps_data_distinct() {
    // Map the reset page to the beginning of ROM for fetches only.
    let mut rom = program(vec![
        0x3c60_fff0,
        0x6063_0002,
        0x7c70_83a6, // IBAT0U = fff00002
        0x3c60_ffc0,
        0x6063_0002,
        0x7c71_83a6, // IBAT0L = ffc00002
        0x3860_0060,
        0x7c60_0124, // mtmsr r3 (IP | IR)
    ]);
    rom[0x120..0x124].copy_from_slice(&0x3880_0017_u32.to_be_bytes());
    let mut session = start(Launch::new(Model::Atmark, rom, CivilTime::MIN));
    let id = session.set_rule(physical(0xffc0_0120)).unwrap();
    let reason = stop(&mut session);
    let hit = &reason.stops[0];
    assert_eq!(hit.rule_id, id);
    assert!(matches!(
        hit.detail,
        StopDetail::Access {
            address: 0xffc0_0120,
            ..
        }
    ));
    let ea = RESET + 32;
    assert_eq!(hit.location.as_ref().unwrap().pc, ea);
    let probe = session.probe().unwrap();
    let ext = probe.pippin_ext().unwrap();
    let fetch = ext.pippin_translation(ea, AccessKind::Execute);
    assert_eq!(fetch.path, PippinPath::Block);
    assert_eq!(fetch.physical, Ok(0xffc0_0120));
    let load = ext.pippin_translation(ea, AccessKind::Read);
    assert_eq!(load.path, PippinPath::Real);
    assert_eq!(load.physical, Ok(ea));
    let mut data = [0; 4];
    probe.peek(PIPPIN_DATA, u64::from(ea), &mut data).unwrap();
    assert_eq!(data, 0x4800_0000_u32.to_be_bytes());
    assert_eq!(
        probe.listing(PIPPIN_CPU, ea, 1).unwrap()[0].text,
        "li r4,23"
    );
    let step = probe.step(STEP).unwrap();
    assert_eq!(stop(&mut session).stops[0].rule_id, step);
    assert_eq!(session.system().machine().cpu().reg.gpr[4], 23);
}

#[test]
fn pippin_pc_rules_resume_once_per_cut_and_steps_finish_whole_instructions() {
    // li r3,7 / stw r3,0(r0) / b .
    let mut session = boot(vec![0x3860_0007, 0x9060_0000]);
    let initial = session.state_hash().unwrap();
    let first = session.set_rule(at(RESET)).unwrap();
    assert_eq!(stop(&mut session).cut, Time::pippin(0));
    assert_eq!(session.state_hash().unwrap(), initial);
    let store = session.replace_rule(first, at(RESET + 4)).unwrap();
    let goal = session
        .step(StepUnit::RunTo {
            master: PIPPIN_CPU,
            pc: RESET + 8,
        })
        .unwrap();
    let reason = stop(&mut session);
    assert!(reason.step_pending);
    assert_eq!(reason.stops[0].rule_id, store);
    assert!(reason.stops[0].pending);
    assert_eq!(session.system().machine().cpu().reg.gpr[3], 7);
    let loop_pc = session.set_rule(at(RESET + 8)).unwrap();
    let reached = stop(&mut session);
    assert!(!reached.step_pending);
    assert_eq!(reached.stops.len(), 2);
    assert_eq!(reached.stops[0].rule_id, goal);
    assert_eq!(reached.stops[1].rule_id, loop_pc);
    let mut bytes = [0; 4];
    session.peek(PIPPIN_PHYSICAL, 0, &mut bytes).unwrap();
    assert_eq!(bytes, 7_u32.to_be_bytes());
    assert_eq!(session.rule_status(store).unwrap().matches, 1);
    let again = stop(&mut session);
    assert!(again.cut.edge > reached.cut.edge);
    assert_eq!(again.stops[0].occurrence, 2);
    session.clear_rule(loop_pc).unwrap();
    session.clear_rule(store).unwrap();
    assert!(!session.armed());
    session.reset(ResetKind::Soft).unwrap();
    for pc in [RESET + 4, RESET + 8] {
        let id = session.step(STEP).unwrap();
        let reason = stop(&mut session);
        assert_eq!(reason.stops[0].rule_id, id);
        assert_eq!(reason.stops[0].detail, StopDetail::Step(STEP));
        assert_eq!(session.location(PIPPIN_CPU).unwrap().pc, pc);
        assert!(session.system().machine().cpu().at_boundary());
        assert!(!session.armed());
    }
}

#[test]
fn pippin_restoring_a_cut_rearms_rules_and_discards_transient_steps() {
    let mut session = boot(vec![0x6000_0000]);
    let id = session.set_rule(at(RESET)).unwrap();
    let initial = session.save_bytes(StateContext::File).unwrap();
    stop(&mut session);
    let step = session.step(STEP).unwrap();
    assert_eq!(session.save_bytes(StateContext::File).unwrap(), initial);
    session.load_bytes(StateContext::File, &initial).unwrap();
    assert_eq!(session.clear_rule(step), Err(DebugError::UnknownRule));
    let restored = stop(&mut session);
    assert_eq!(restored.stops[0].rule_id, id);
    assert_eq!(restored.stops[0].occurrence, 1);
    session.reset(ResetKind::PowerOn).unwrap();
    assert_eq!(stop(&mut session).cut, Time::pippin(0));
    session.clear_rule(id).unwrap();
    session.step(STEP).unwrap();
    assert_eq!(session.pause().unwrap(), Time::pippin(0));
    assert!(!session.armed());
}

#[test]
fn pippin_probe_refuses_invalid_rules_without_disarming_existing_ones() {
    let mut session = boot(vec![]);
    let id = session.set_rule(at(RESET)).unwrap();
    let before = session.rules();
    for bad in [at(1), physical(1 << 32), physical(2)] {
        assert_eq!(
            session.replace_rule(id, bad),
            Err(DebugError::InvalidTarget)
        );
    }
    let mut wrong = at(0);
    wrong.source = SourceId(8);
    assert_eq!(session.set_rule(wrong), Err(DebugError::InvalidTarget));
    assert_eq!(session.step(StepUnit::Line), Err(DebugError::Unsupported));
    assert_eq!(session.replace_rule(0, at(0)), Err(DebugError::UnknownRule));
    assert_eq!(session.rules(), before);
    assert_eq!(stop(&mut session).stops[0].rule_id, id);
}

#[test]
fn pippin_debugger_resumes_the_same_raster_pcm_and_state_as_uninterrupted_execution() {
    // Let several lines finish between enabling the raster and the stop.
    let mut rom = raster(vec![]);
    let loop_start = 0x30_0100 + 12 * 5 * 4;
    for (out, word) in rom[loop_start..].chunks_exact_mut(4).zip([
        0x3860_0800_u32, // li r3,2048
        0x7c69_03a6,     // mtctr r3
        0x4200_0000,     // bdnz .
        0x4800_0000,     // b .
    ]) {
        out.copy_from_slice(&word.to_be_bytes());
    }
    let make = || start(Launch::new(Model::Atmark, rom.clone(), CivilTime::MIN));
    let mut straight = make();
    let mut resumed = make();
    let whole = run(&mut straight, RETAIN);
    let id = resumed.set_rule(at(RESET + 12 * 5 * 4 + 12)).unwrap();
    let reason = stop(&mut resumed);
    assert_eq!(reason.stops[0].rule_id, id);
    assert!(resumed.system().machine().board().beam().line() > 0);
    assert!(!resumed.pcm.frames.is_empty());
    assert!(resumed.retained_picture().is_none());
    resumed.clear_rule(id).unwrap();
    let finished = run(&mut resumed, RETAIN);
    assert_eq!((finished.first, finished.count), (whole.first, whole.count));
    assert_eq!(resumed.cut(), straight.cut());
    assert!(straight.digests().is_some());
    assert_eq!(resumed.digests(), straight.digests());
    assert_eq!(
        resumed.retained_picture().unwrap().pixels,
        straight.retained_picture().unwrap().pixels
    );
    assert_eq!(
        resumed.state_hash().unwrap(),
        straight.state_hash().unwrap()
    );
}

#[test]
fn pippin_debugger_preserves_device_refusals_and_cancels_the_failed_step() {
    let mut session = boot(vec![0x3c20_f200, 0x8061_0004]);
    let id = session.set_rule(at(RESET + 4)).unwrap();
    stop(&mut session);
    session.step(STEP).unwrap();
    let refused = stop(&mut session);
    assert!(refused.stops.is_empty());
    assert!(!refused.device_errors.is_empty());
    assert!(!refused.step_pending);
    session.clear_rule(id).unwrap();
    assert!(!session.armed());
}

#[test]
fn pippin_speculation_and_replay_do_not_consume_host_breakpoints() {
    let mut session = start(launch());
    let id = session.set_rule(at(RESET)).unwrap();
    for phase in [ExecutionPhase::Speculative, ExecutionPhase::Replay] {
        session.reset(ResetKind::Soft).unwrap();
        run(&mut session, RunControl { phase, ..RETAIN });
        assert_eq!(session.rule_status(id).unwrap().matches, 0);
    }
}

#[test]
fn pippin_instruction_step_stops_on_exception_entry_before_the_handler_runs() {
    let mut session = boot(vec![0x4400_0002]); // sc
    let step = session.step(STEP).unwrap();
    let reason = stop(&mut session);
    assert_eq!(reason.stops[0].rule_id, step);
    let regs = &session.system().machine().cpu().reg;
    assert_eq!(regs.pc, 0xfff0_0c00);
    assert_eq!(regs.srr0, RESET + 4);
    assert_eq!(reason.stops[0].location.as_ref().unwrap().pc, regs.pc);
}

#[test]
fn pippin_continue_keeps_the_no_signal_deadline_and_audio_origin() {
    let mut session = boot(vec![0x6000_0000]);
    let id = session.set_rule(at(RESET + 4)).unwrap();
    let reason = stop(&mut session);
    assert_eq!(reason.field_target, Time::pippin(INTERVAL));
    session.clear_rule(id).unwrap();
    let sound = run(&mut session, RETAIN);
    assert_eq!(session.cut(), reason.field_target);
    assert_eq!((sound.first, sound.count), (0, 800));
}
