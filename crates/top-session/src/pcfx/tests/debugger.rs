// SPDX-License-Identifier: MPL-2.0
use alloc::{string::String, vec::Vec};
use top_host_api::{
    AccessFilter, AccessKind, AccessPhase, AccessSpace, CdlFlags, LastWriter, MemorySearchEndian,
    MemorySearchFormat, MemorySearchInitial, MemorySearchRefinement, MemorySearchRequest,
    MemorySearchSignedness, MemorySearchWidth, Probe, RegisterPoke, Rule, RuleAction, RuleOptions,
    RuleSelector, RuleTrigger, SourceId, SourceView, StepUnit, StopDetail, StopReason,
    WriterOrigin,
};
use top_probe::symbols::v810::V810Symbols;

use super::*;

const BASE: u32 = fixture::BOOT_BASE;
const RAM: u32 = 0x1000;
const PORT: u32 = 0x0c80;

fn program(assemble: impl FnOnce(&mut fixture::Asm)) -> PcfxSession {
    let mut asm = fixture::Asm::new();
    assemble(&mut asm);
    let load = PcfxBoot {
        program: None,
        bios: PcfxBios::synthetic(fixture::boot_image(&asm.finish()).into_boxed_slice()).unwrap(),
        fxbmp: false,
        discs: Vec::new(),
    };
    PcfxSession::boot(load, NonZeroU64::MIN).unwrap()
}

fn run(session: &mut PcfxSession) -> RunOutcome {
    let mut audio = Collect::default();
    let mut effects = Ignore;
    let mut out = FrameOutputs {
        video: VideoOut::None,
        audio: &mut audio,
        effects: &mut effects,
    };
    session.run_frame(
        RunControl {
            video: true,
            audio: true,
            audio_never_needed: false,
            phase: ExecutionPhase::Retained,
        },
        &mut out,
    )
}

fn stop(session: &mut PcfxSession) -> StopReason {
    let RunOutcome::Stopped(reason) = run(session) else {
        panic!("expected debugger stop")
    };
    reason
}

fn peek(session: &PcfxSession, space: AddressSpace, addr: u32) -> u8 {
    let mut byte = [0];
    session.peek(space, u64::from(addr), &mut byte).unwrap();
    byte[0]
}

fn rule(session: &mut PcfxSession, selector: RuleSelector) -> u64 {
    session
        .set_rule(Rule {
            source: PCFX_V810,
            selector,
        })
        .unwrap()
}

fn accesses() -> PcfxSession {
    program(|asm| {
        asm.op32(0x28, 0, 1, 0x1000); // MOVEA 0x1000, r0, r1
        asm.op16(0x10, 7, 2); // MOV 7, r2
        asm.op32(0x37, 1, 2, 0); // ST.W r2, 0[r1]
        asm.op32(0x33, 1, 4, 0); // LD.W 0[r1], r4
        asm.op32(0x3c, 0, 2, 0x0c80); // OUT.B r2, 0xc80[r0]
        asm.op32(0x38, 0, 5, 0x0c80); // IN.B 0xc80[r0], r5
        asm.op16(0x1a, 0, 0); // HALT
    })
}

fn ram_program(cached: bool, code: &[u8]) -> PcfxSession {
    let mut session = program(|asm| {
        if cached {
            asm.op16(0x10, 2, 3); // MOV 2,r3
            asm.op16(0x1c, 24, 3); // LDSR r3,CHCW
        }
        asm.op32(0x28, 0, 1, 0x1000); // MOVEA $1000,r0,r1
        asm.op16(0x06, 1, 0); // JMP [r1]
    });
    session
        .edit_memory(PCFX_DRAM, u64::from(RAM), code)
        .unwrap();
    session
}

#[test]
fn v810_shared_edge_patch_reaches_both_a_fetch_and_a_cache_hit() {
    let mut code = fixture::Asm::new();
    code.op16(0x10, 0, 0); // Fill the cache word containing both MOVs.
    code.op16(0x10, 1, 2);
    code.op16(0x06, 1, 0); // Jump back for a second visit.
    let bytes = code.finish();
    for cached in [false, true] {
        let mut session = ram_program(cached, &bytes);
        rule(&mut session, RuleSelector::Instruction { pc: RAM + 2 });
        let hit = stop(&mut session);
        assert_eq!(hit.cut.edge, hit.stops[0].at.edge + 1);
        assert!(!hit.stops[0].pending);
        assert_eq!(session.system.pcfx_v810().registers()[2], 0);
        assert_eq!(session.system.pcfx_v810().icache_occupancy().0 != 0, cached);
        let receipt = session.system.pcfx_bus_state();
        // Change just the low byte of MOV 1,r2 to MOV 7,r2.
        session
            .write_bytes(PCFX_MEMORY, u64::from(RAM + 2), &[0x47], hit.cut)
            .unwrap();
        assert_eq!(session.system.pcfx_bus_state(), receipt);
        assert_eq!(peek(&session, PCFX_DRAM, RAM + 2), 0x47);
        // Stop at the jump after each visit. Both the staged decode and
        // the cached copy have to agree with the new bytes.
        rule(&mut session, RuleSelector::Instruction { pc: RAM + 4 });
        for pc in [RAM + 4, RAM + 2, RAM + 4] {
            stop(&mut session);
            assert_eq!(session.location(PCFX_V810).unwrap().pc, pc);
            assert_eq!(session.system.pcfx_v810().registers()[2], 7);
        }
    }
}

#[test]
fn v810_longer_cached_replacement_fetches_its_new_extension() {
    let mut code = fixture::Asm::new();
    code.op16(0x10, 0, 0);
    code.op16(0x10, 1, 2); // MOV 1,r2 in the high half of the cache word.
    code.op16(0x1a, 0, 0); // HALT where the new extension will be.
    code.op16(0x1a, 0, 0);
    let mut session = ram_program(true, &code.finish());
    rule(&mut session, RuleSelector::Instruction { pc: RAM + 2 });
    rule(&mut session, RuleSelector::Instruction { pc: RAM + 6 });
    let hit = stop(&mut session);
    assert!(!hit.stops[0].pending);
    assert!(session.system.pcfx_bus_state().is_none());
    let mut replacement = fixture::Asm::new();
    replacement.op32(0x28, 0, 2, 0x1234); // MOVEA $1234,r0,r2
    session
        .edit_memory(PCFX_DRAM, u64::from(RAM + 2), &replacement.finish())
        .unwrap();
    // The extension transfer is prepared but has no grant yet. The cut
    // must still describe a restorable CPU with no board receipt.
    assert_eq!(session.cut(), hit.cut);
    assert!(session.system.pcfx_bus_state().is_none());
    let cpu = session.system.pcfx_v810();
    cpu.clone().restore(cpu.snapshot(), None).unwrap();
    stop(&mut session);
    assert_eq!(session.location(PCFX_V810).unwrap().pc, RAM + 6);
    assert_eq!(session.system.pcfx_v810().registers()[2], 0x1234);
}

#[test]
fn v810_rejects_an_opcode_patch_after_the_operand_read() {
    let mut code = fixture::Asm::new();
    code.op32(0x33, 1, 2, 8); // LD.W 8[r1],r2
    code.op16(0x1a, 0, 0); // HALT
    let mut session = ram_program(false, &code.finish());
    rule(&mut session, RuleSelector::Instruction { pc: RAM });
    stop(&mut session);
    // Freeze the original opcode, then change the destination to r3
    // while the first fetch is still outstanding.
    session.add_freeze(PCFX_DRAM, u64::from(RAM), 1).unwrap();
    session
        .edit_memory(PCFX_DRAM, u64::from(RAM), &[0x61])
        .unwrap();
    rule(
        &mut session,
        RuleSelector::Access {
            space: AccessSpace::Architectural(PCFX_MEMORY),
            addresses: u64::from(RAM + 8)..=u64::from(RAM + 8),
            kind: AccessKind::Read,
            lanes: 0,
            phase: AccessPhase::Post,
            value: None,
            status: None,
            action: RuleAction::Stop,
        },
    );
    let hit = stop(&mut session);
    assert_eq!(session.location(PCFX_V810).unwrap().pc, RAM);
    let hash = session.state_hash().unwrap();
    let history = session.mutation_transcript().unwrap().entries.len();
    assert_eq!(
        session.edit_memory(PCFX_DRAM, u64::from(RAM - 1), &[0xaa, 0x47, 0x40]),
        Err(DebugError::Unavailable)
    );
    // A periodic freeze must also leave this transaction alone. It can
    // retry on the next field once the load has completed.
    session.debugger_apply_freezes().unwrap();
    assert_eq!(peek(&session, PCFX_DRAM, RAM), 0x61);
    assert_eq!(session.cut(), hit.cut);
    assert_eq!(session.state_hash().unwrap(), hash);
    assert_eq!(
        session.mutation_transcript().unwrap().entries.len(),
        history
    );
    field(&mut session);
    assert_eq!(peek(&session, PCFX_DRAM, RAM), 0x41);
}

fn install_access_rules(session: &mut PcfxSession) -> [u64; 5] {
    let pc = rule(
        session,
        RuleSelector::Conditional {
            trigger: RuleTrigger::Pc(BASE + 6),
            options: RuleOptions {
                condition: Some("v810.r2 == 7 && peek8(v810, $1000) == 0".into()),
                once: true,
                ..RuleOptions::default()
            },
        },
    );
    let pre = rule(
        session,
        RuleSelector::ConditionalAccess {
            access: AccessFilter {
                space: AccessSpace::Architectural(PCFX_MEMORY),
                addresses: u64::from(RAM)..=u64::from(RAM),
                kind: AccessKind::Write,
                lanes: 8,
                phase: AccessPhase::Pre,
                value: Some(7),
                status: None,
            },
            options: RuleOptions {
                condition: Some("address == v810.r1 && value == 7 && lanes == 15".into()),
                ..RuleOptions::default()
            },
        },
    );
    let read = rule(
        session,
        RuleSelector::Access {
            space: AccessSpace::Architectural(PCFX_MEMORY),
            addresses: u64::from(RAM)..=u64::from(RAM),
            kind: AccessKind::Read,
            lanes: 0,
            phase: AccessPhase::Post,
            value: Some(7),
            status: Some(0),
            action: RuleAction::Stop,
        },
    );
    let output = rule(
        session,
        RuleSelector::Access {
            space: AccessSpace::Architectural(PCFX_IO),
            addresses: u64::from(PORT)..=u64::from(PORT),
            kind: AccessKind::Write,
            lanes: 1,
            phase: AccessPhase::Post,
            value: Some(7),
            status: Some(0),
            action: RuleAction::Stop,
        },
    );
    let input = rule(
        session,
        RuleSelector::Access {
            space: AccessSpace::Architectural(PCFX_IO),
            addresses: u64::from(PORT)..=u64::from(PORT),
            kind: AccessKind::Read,
            lanes: 0,
            phase: AccessPhase::Post,
            value: Some(3),
            status: Some(0),
            action: RuleAction::Stop,
        },
    );
    [pc, pre, read, output, input]
}

#[test]
fn stops_publish_exact_addresses_values_and_owning_pc_then_resume() {
    let mut session = accesses();
    let [pc, pre, read, output, input] = install_access_rules(&mut session);
    session.set_last_writer_tracking(true).unwrap();

    let first = stop(&mut session);
    assert_eq!(first.stops[0].rule_id, pc);
    // The previous instruction retires on the same edge, so the cut follows it.
    assert_eq!(first.cut.edge, first.stops[0].at.edge + 1);
    assert_eq!(session.location(PCFX_V810).unwrap().pc, BASE + 6);
    let before_write = stop(&mut session);
    assert_eq!(before_write.stops[0].rule_id, pre);
    assert_eq!(
        before_write.stops[0].location.as_ref().unwrap().pc,
        BASE + 6
    );
    assert_eq!(peek(&session, PCFX_DRAM, RAM), 0);
    assert!(session.rule_status(pc).unwrap().disabled);

    let after_read = stop(&mut session);
    assert_eq!(after_read.stops[0].rule_id, read);
    assert_eq!(after_read.cut.edge, after_read.stops[0].at.edge + 1);
    assert_eq!(peek(&session, PCFX_MEMORY, RAM), 7);
    let LastWriter::Covered { write, .. } = session.last_writer(PCFX_DRAM, u64::from(RAM)).unwrap()
    else {
        panic!("expected retained physical write")
    };
    assert_eq!(write.origin, WriterOrigin::Instruction { pc: BASE + 6 });
    assert_eq!(write.value, 7);
    let io = stop(&mut session);
    assert_eq!(io.stops[0].rule_id, output);
    assert_eq!(io.stops[0].location.as_ref().unwrap().pc, BASE + 14);
    let hash = session.state_hash().unwrap();
    assert_eq!(peek(&session, PCFX_IO, PORT), 3);
    assert_eq!(session.state_hash().unwrap(), hash);
    assert_eq!(stop(&mut session).stops[0].rule_id, input);

    let (_, audio) = field(&mut session);
    let mut play = accesses();
    let (_, plain_audio) = field(&mut play);
    assert_eq!(audio, plain_audio);
    assert_eq!(session.digests(), play.digests());
    assert_eq!(session.state_hash().unwrap(), play.state_hash().unwrap());
}

#[test]
fn into_over_and_out_follow_retired_jal_and_link_return() {
    let mut session = program(|asm| {
        asm.jump_relative(8, true);
        asm.op16(0x1a, 0, 0);
        asm.op16(0x10, 0, 0);
        asm.op16(0x10, 9, 2);
        asm.op16(0x06, 31, 0);
    });
    let target = |pc| StepUnit::RunTo {
        master: PCFX_V810,
        pc,
    };
    let next = StepUnit::Instruction { master: PCFX_V810 };
    let out = StepUnit::Out { master: PCFX_V810 };
    let over = StepUnit::Over { master: PCFX_V810 };
    let id = session.step(target(BASE)).unwrap();
    assert_eq!(stop(&mut session).stops[0].rule_id, id);
    let mut checkpoint = session.checkpoint().unwrap();

    session.step(next).unwrap();
    assert_eq!(stop(&mut session).stops[0].detail, StopDetail::Step(next));
    assert_eq!(session.location(PCFX_V810).unwrap().pc, BASE + 8);
    session.step(out).unwrap();
    assert_eq!(stop(&mut session).stops[0].detail, StopDetail::Step(out));
    assert_eq!(session.location(PCFX_V810).unwrap().pc, BASE + 4);
    let cut = session.cut();
    let hash = session.state_hash().unwrap();

    session.restore_checkpoint(&mut checkpoint).unwrap();
    session.step(over).unwrap();
    assert_eq!(stop(&mut session).stops[0].detail, StopDetail::Step(over));
    assert_eq!(session.cut(), cut);
    assert_eq!(session.state_hash().unwrap(), hash);
    assert_eq!(
        session
            .evaluate_expression(PCFX_V810, "v810.r2 + v810.FOV")
            .unwrap(),
        9
    );
}

#[test]
fn physical_search_freeze_and_mutation_do_not_forge_guest_writes() {
    let mut session = accesses();
    session.set_last_writer_tracking(true).unwrap();
    let address = u64::from(RAM);
    session.edit_memory(PCFX_DRAM, address, &[0x42]).unwrap();
    assert!(matches!(
        session.last_writer(PCFX_DRAM, address).unwrap(),
        LastWriter::UnknownBeforeCoverage { .. }
    ));
    let register = |name, value| RegisterPoke {
        master: PCFX_V810,
        name,
        value,
    };
    let hash = session.state_hash().unwrap();
    assert_eq!(
        session.poke_registers(&[register("r1", 1), register("ECR", 2)]),
        Err(DebugError::Refused)
    );
    assert_eq!(session.state_hash().unwrap(), hash);
    session
        .poke_registers(&[register("r0", 9), register("PSW", 0x8000_0210)])
        .unwrap();
    assert_eq!(
        session.evaluate_expression(PCFX_V810, "v810.PSW").unwrap(),
        0x210
    );
    assert_eq!(
        session.evaluate_expression(PCFX_V810, "v810.r0").unwrap(),
        0
    );
    session.undo_mutation().unwrap();
    assert_eq!(session.state_hash().unwrap(), hash);
    session.redo_mutation().unwrap();
    assert_eq!(
        session.evaluate_expression(PCFX_V810, "v810.FRO").unwrap(),
        1
    );
    session.undo_mutation().unwrap();

    let request = MemorySearchRequest {
        space: PCFX_DRAM,
        address,
        len: 8,
        format: MemorySearchFormat {
            width: MemorySearchWidth::Byte,
            endian: MemorySearchEndian::Little,
            signedness: MemorySearchSignedness::Unsigned,
        },
        initial: MemorySearchInitial::Exact(0x42),
    };
    let previous = session.memory_search_start(request).unwrap();
    let sample = session
        .memory_search_refine(MemorySearchRefinement::Unchanged)
        .unwrap();
    assert_eq!(sample.total, 1);
    assert_eq!(
        session.freeze_memory_search_result(&previous.revision, address),
        Err(DebugError::Unavailable)
    );
    let freeze = session
        .freeze_memory_search_result(&sample.revision, address)
        .unwrap();
    field(&mut session);
    assert_eq!(peek(&session, PCFX_DRAM, RAM), 0x42);
    let LastWriter::Covered { write, .. } = session.last_writer(PCFX_DRAM, address).unwrap() else {
        panic!("expected guest store beneath freeze")
    };
    assert_eq!(write.origin, WriterOrigin::Instruction { pc: BASE + 6 });
    assert_eq!(write.value, 7);
    session.undo_mutation().unwrap();
    assert_eq!(peek(&session, PCFX_DRAM, RAM), 7);
    session.redo_mutation().unwrap();
    assert_eq!(peek(&session, PCFX_DRAM, RAM), 0x42);
    session.remove_freeze(freeze).unwrap();
}

#[test]
fn temporary_steps_and_search_are_cleared_on_restore() {
    let mut session = boot(false);
    let mut checkpoint = session.checkpoint().unwrap();
    session
        .memory_search_start(MemorySearchRequest {
            space: PCFX_DRAM,
            address: 0,
            len: 8,
            format: MemorySearchFormat {
                width: MemorySearchWidth::Byte,
                endian: MemorySearchEndian::Little,
                signedness: MemorySearchSignedness::Unsigned,
            },
            initial: MemorySearchInitial::Unknown,
        })
        .unwrap();
    let id = rule(&mut session, RuleSelector::Instruction { pc: BASE });
    session.step(StepUnit::Field).unwrap();
    session.restore_checkpoint(&mut checkpoint).unwrap();
    assert_eq!(
        session.memory_search_page(0, 1),
        Err(DebugError::Unavailable)
    );
    assert_eq!(session.rules()[0].0, id);
    let stopped = stop(&mut session);
    assert_eq!(stopped.stops[0].rule_id, id);
    assert!(!stopped.step_pending);
    assert!(!stopped.field_finalized);
    assert!(
        session
            .listing(PCFX_V810, BASE, 2)
            .unwrap()
            .iter()
            .all(|row| row.bytes.len() == 4)
    );
    let hash = session.state_hash().unwrap();
    let mut last = [0];
    session
        .peek(PCFX_MEMORY, u64::from(u32::MAX), &mut last)
        .unwrap();
    assert_eq!(session.state_hash().unwrap(), hash);
}

#[test]
fn split_io_lanes_and_mark_policy_preserve_only_retained_hits() {
    let mut session = program(|asm| {
        asm.op16(0x10, 7, 2);
        asm.op32(0x3f, 0, 2, 0x0c80); // OUT.W has two halfword beats on the I/O bus.
        asm.op16(0x10, 0, 0);
        asm.op16(0x1a, 0, 0);
    });
    let selector = RuleSelector::ConditionalAccess {
        access: AccessFilter {
            space: AccessSpace::Architectural(PCFX_IO),
            addresses: 0xc80..=0xc82,
            kind: AccessKind::Write,
            lanes: 0,
            phase: AccessPhase::Post,
            value: None,
            status: None,
        },
        options: RuleOptions {
            condition: Some("lanes == 3 || (lanes == 12 && address == $c82)".into()),
            every: core::num::NonZeroU32::new(2),
            action: RuleAction::Mark,
            once: true,
        },
    };
    let mark = rule(&mut session, selector.clone());
    let owner = |selector| Rule {
        source: PCFX_V810,
        selector,
    };
    let mut invalid = selector;
    if let RuleSelector::ConditionalAccess { options, .. } = &mut invalid {
        options.condition = Some("v810.r32".into());
    }
    assert_eq!(
        session.replace_rule(mark, owner(invalid)),
        Err(DebugError::InvalidCondition { offset: 0 })
    );
    let stop_id = rule(&mut session, RuleSelector::Instruction { pc: BASE + 8 });
    assert_eq!(stop(&mut session).stops[0].rule_id, stop_id);
    let status = session.rule_status(mark).unwrap();
    assert_eq!(
        (status.matches, status.actions, status.disabled),
        (2, 1, true)
    );
    assert_eq!(
        session
            .rule_hits()
            .iter()
            .filter(|hit| hit.rule_id == mark)
            .count(),
        1
    );
    field(&mut session);
}

#[test]
fn backup_writer_resolves_low_lane_cells_and_honors_the_guest_gate() {
    let mut session = program(|asm| {
        asm.op32(0x2f, 0, 1, 0xe000); // MOVHI 0xe000, r0, r1
        asm.op16(0x10, 7, 2);
        asm.op32(0x34, 1, 2, 0); // Blocked by the initial backup gate.
        asm.op32(0x3c, 0, 2, 0x0c80); // Enable the internal backup write gate.
        asm.op32(0x34, 1, 2, 2); // Byte 1 in the compact physical image.
        asm.op16(0x1a, 0, 0);
    });
    session.set_last_writer_tracking(true).unwrap();
    field(&mut session);
    assert_eq!(
        session.last_writer_storage(PCFX_MEMORY, 0xe000_0002),
        Some((PCFX_INTERNAL_BACKUP, 1))
    );
    assert_eq!(session.last_writer_storage(PCFX_MEMORY, 0xe000_0003), None);
    assert!(matches!(
        session.last_writer(PCFX_INTERNAL_BACKUP, 0).unwrap(),
        LastWriter::UnknownBeforeCoverage { .. }
    ));
    let LastWriter::Covered { write, .. } = session.last_writer(PCFX_INTERNAL_BACKUP, 1).unwrap()
    else {
        panic!("expected low-lane backup write")
    };
    assert_eq!(write.origin, WriterOrigin::Instruction { pc: BASE + 14 });
    assert_eq!(write.value, 7);
    assert_eq!(peek(&session, PCFX_INTERNAL_BACKUP, 1), 7);
}

#[test]
fn pcfx_event_capture_keeps_one_committed_write_across_stops() {
    use top_host_api::{PcfxChip, PcfxEventKind};

    let mut session = accesses();
    let mut play = accesses();
    assert_eq!(session.pcfx_events_tracking(), Some(false));
    session.set_pcfx_events(true).unwrap();
    let rules = install_access_rules(&mut session);
    for expected in [rules[0], rules[1], rules[2], rules[3]] {
        assert_eq!(stop(&mut session).stops[0].rule_id, expected);
    }
    let view = session.pcfx_events_view().unwrap();
    let writes: Vec<_> = view
        .fields
        .iter()
        .flat_map(|field| field.events.iter())
        .filter(|event| {
            matches!(
                event.kind,
                PcfxEventKind::Write {
                    chip: PcfxChip::System,
                    port: 0xc80,
                    value: 7,
                    pc: Some(_),
                    ..
                }
            )
        })
        .collect();
    assert_eq!(writes.len(), 1);
    assert_eq!(writes[0].at.edge + 1, view.cut.edge);
    assert!(u32::from(writes[0].beam.dot) <= view.last_dot);
    assert_eq!(stop(&mut session).stops[0].rule_id, rules[4]);
    field(&mut session);
    field(&mut play);
    assert_eq!(session.state_hash().unwrap(), play.state_hash().unwrap());
    assert_eq!(session.digests(), play.digests());

    session.clear_pcfx_events().unwrap();
    assert!(session.pcfx_events_view().unwrap().fields.is_empty());
    session.set_pcfx_events(false).unwrap();
    assert_eq!(session.pcfx_events_tracking(), Some(false));
}

#[test]
fn pcfx_video_pages_leave_the_machine_unchanged() {
    use top_host_api::{Huc6270Request, PcfxVideoRequest, PcfxVideoView};

    let mut session = accesses();
    let before = session.state_hash().unwrap();
    for request in [
        PcfxVideoRequest::VdcA(Huc6270Request::default()),
        PcfxVideoRequest::VdcB(Huc6270Request::default()),
        PcfxVideoRequest::King { layer: 0 },
        PcfxVideoRequest::Kram { start: u32::MAX },
        PcfxVideoRequest::Rainbow,
        PcfxVideoRequest::Encoder,
    ] {
        match session.pcfx_video_view(request).unwrap() {
            PcfxVideoView::VdcA(view) | PcfxVideoView::VdcB(view) => {
                assert_eq!(view.image.pixels.len(), 128 * 128);
                assert_eq!(view.tile_pages, 16);
            }
            PcfxVideoView::King(view) => assert_eq!(view.image.pixels.len(), 256 * 240),
            PcfxVideoView::Kram(view) => {
                assert_eq!(view.start, view.end - 128);
                assert_eq!(view.words, [0xffff; 128]);
            }
            PcfxVideoView::Rainbow(view) => assert!(view.image.is_none()),
            PcfxVideoView::Encoder(view) => assert_eq!(view.planes.len(), 7),
        }
    }
    assert_eq!(session.state_hash().unwrap(), before);
}

#[test]
fn pcfx_replay_preserves_trace_evictions_cdl_and_timing() {
    fn enable(session: &mut PcfxSession) {
        let config = top_host_api::TraceConfig {
            capacity: 2,
            cpus: session.trace_cpus(),
            capture_registers: true,
        };
        session.set_trace_logging(Some(config)).unwrap();
        session
            .set_cdl_logging(Some(top_host_api::CdlConfig { cpus: config.cpus }))
            .unwrap();
        session.set_profiler(true).unwrap();
        session.set_pcfx_timing(true).unwrap();
        session.set_pcfx_faults(true).unwrap();
    }

    let mut plain = accesses();
    let mut passive = accesses();
    let mut stepped = accesses();
    enable(&mut passive);
    enable(&mut stepped);
    let at = rule(&mut stepped, RuleSelector::Instruction { pc: BASE + 6 });
    assert_eq!(stop(&mut stepped).stops[0].rule_id, at);
    let writes = stepped.cdl_read(PCFX_DRAM, u64::from(RAM), 4).unwrap();
    assert!(writes.iter().all(|flags| flags.is_empty()));
    assert_eq!(stepped.trace_log().unwrap().total_recorded, 5);
    stepped.clear_rule(at).unwrap();
    let _ = field(&mut stepped);
    let _ = field(&mut passive);
    let _ = field(&mut plain);

    let trace = stepped.trace_log().unwrap();
    assert_eq!(trace, passive.trace_log().unwrap());
    assert_eq!(trace.total_recorded, 10);
    assert_eq!(trace.dropped, 8);
    assert_eq!(trace.entries[0].pc, BASE + 18);
    assert!(matches!(
        trace.entries[0].registers,
        Some(top_host_api::TraceRegisters::V810 { .. })
    ));
    assert_eq!(
        stepped.cdl_summary().unwrap(),
        passive.cdl_summary().unwrap()
    );
    let data = stepped.cdl_read(PCFX_DRAM, u64::from(RAM), 4).unwrap();
    assert!(
        data.iter()
            .all(|flags| *flags == CdlFlags::DATA_READ | CdlFlags::DATA_WRITE)
    );
    let code = stepped
        .cdl_read(crate::pcfx::PCFX_BIOS, u64::from(BASE & 0xf_ffff), 4)
        .unwrap();
    assert_eq!(
        code,
        [
            CdlFlags::CODE,
            CdlFlags::OPERAND,
            CdlFlags::OPERAND,
            CdlFlags::OPERAND
        ]
    );
    assert_eq!(
        stepped.pcfx_timing_view().unwrap(),
        passive.pcfx_timing_view().unwrap()
    );
    assert_eq!(
        stepped.profiler_view().unwrap(),
        passive.profiler_view().unwrap()
    );
    assert!(stepped.pcfx_faults_view().unwrap().found.is_empty());
    assert_eq!(stepped.state_hash().unwrap(), plain.state_hash().unwrap());
}

#[test]
fn pcfx_profiler_charges_the_callee_and_returns_to_the_caller() {
    let mut session = program(|asm| {
        asm.jump_relative(8, true);
        asm.op16(0x1a, 0, 0); // HALT (return address)
        asm.op16(0x10, 0, 0);
        asm.op16(0x10, 9, 2); // MOV 9, r2 (callee entry)
        asm.op16(0x06, 31, 0); // JMP [lp]
    });
    session
        .step(StepUnit::RunTo {
            master: PCFX_V810,
            pc: BASE,
        })
        .unwrap();
    let _ = stop(&mut session);
    session.set_profiler(true).unwrap();
    let _ = field(&mut session);
    let view = session.profiler_view().unwrap();
    let cpu = view.cpu(PCFX_V810).unwrap();
    let function = |entry| {
        cpu.functions
            .iter()
            .find(|row| row.entry.pc == entry)
            .unwrap()
    };
    let caller = function(BASE);
    let subroutine = function(BASE + 8);
    assert_eq!(caller.self_cost.executions, 2);
    assert_eq!(caller.inclusive_cost.executions, 4);
    assert_eq!(subroutine.entries, 1);
    assert_eq!(subroutine.self_cost.executions, 2);
    assert_eq!(subroutine.self_cost, subroutine.inclusive_cost);
}

#[test]
fn pcfx_guest_detector_requires_fatal_exception_entry() {
    use top_host_api::guest::{GuestDetail, GuestDiagnosticKind};

    let mut session = program(|asm| asm.op16(0x16, 0, 0)); // Illegal V810 opcode.
    session.set_pcfx_faults(true).unwrap();
    session
        .step(StepUnit::RunTo {
            master: PCFX_V810,
            pc: BASE,
        })
        .unwrap();
    let _ = stop(&mut session);
    session
        .poke_registers(&[RegisterPoke {
            master: PCFX_V810,
            name: "PSW",
            value: 0x8000, // NP
        }])
        .unwrap();
    let _ = field(&mut session);
    let view = session.pcfx_faults_view().unwrap();
    assert_eq!(view.found.len(), 1);
    assert_eq!(view.found[0].kind, GuestDiagnosticKind::PcfxFatalException);
    assert_eq!(view.found[0].address, BASE);
    assert_eq!(
        view.found[0].detail,
        GuestDetail::PcfxFatal { code: 0xff90 }
    );
    assert_eq!(session.take_guest_diagnostics(), view.found);
    assert!(session.take_guest_diagnostics().is_empty());
    session.clear_pcfx_faults().unwrap();
    assert!(session.pcfx_faults_view().unwrap().found.is_empty());
}

#[test]
fn pcfx_guest_detector_reports_an_access_no_device_answers() {
    use top_host_api::guest::{GuestAccess, GuestDetail, GuestDiagnosticKind};

    let mut session = program(|asm| {
        asm.op32(0x2f, 0, 3, 0x0078); // MOVHI 0x78, r0, r3: the SCSI adapter's ports.
        asm.op32(0x38, 3, 5, 0); // IN.B 0[r3], r5: a probe for optional hardware.
        asm.op32(0x2f, 0, 1, 0x0020); // MOVHI 0x20, r0, r1: the end of main DRAM.
        asm.op16(0x10, 7, 2); // MOV 7, r2
        asm.op32(0x37, 1, 2, 0); // ST.W r2, 0[r1]
        asm.op16(0x1a, 0, 0); // HALT
    });
    session.set_pcfx_faults(true).unwrap();
    let _ = field(&mut session);
    let found = session.pcfx_faults_view().unwrap().found;
    assert_eq!(found.len(), 1, "{found:?}");
    assert_eq!(found[0].kind, GuestDiagnosticKind::PcfxUnansweredAccess);
    assert_eq!(
        (found[0].access, found[0].address),
        (GuestAccess::Write, 0x20_0000)
    );
    assert_eq!(
        found[0].detail,
        GuestDetail::PcfxUnanswered {
            pc: Some(BASE + 14),
            io: false
        }
    );
    assert_eq!(session.take_guest_diagnostics(), found);
    assert!(session.take_guest_diagnostics().is_empty());
}

#[path = "../../../../top-probe/tests/v810_elf/mod.rs"]
mod v810_elf;

/// Names and lines of the mailbox layout, with a line of source text each.
fn symbols() -> V810Symbols {
    let mut symbols = V810Symbols::default();
    let elf = v810_elf::Fixture::default().build();
    assert_eq!(
        symbols.import([
            ("game.elf", elf.as_slice()),
            ("game.map", b"v810 fff00000 entry\n".as_slice()),
        ]),
        Vec::<String>::new()
    );
    symbols.load_sources(|_, _, _| Ok("; source\n".repeat(32)));
    symbols
}

fn named() -> PcfxSession {
    let mut session = program(|asm| {
        asm.op32(0x28, 0, 1, 0x1000); // MOVEA 0x1000, r0, r1
        asm.op16(0x10, 7, 2); // MOV 7, r2
        asm.op16(0x10, 1, 3); // MOV 1, r3
        asm.op32(0x37, 1, 2, 0); // ST.W r2, 0[r1]
        asm.op16(0x1a, 0, 0); // HALT
    });
    session.set_symbols(symbols());
    session
}

fn source_line(line: u32) -> RuleSelector {
    RuleSelector::SourceLine {
        file: "mailbox.s".into(),
        line,
        bound_line: None,
    }
}

#[test]
fn a_source_line_binds_to_code_and_stops_there() {
    let mut session = named();
    let id = rule(&mut session, source_line(12));
    assert_eq!(rule(&mut session, source_line(14)), id);
    assert_eq!(
        session.set_rule(Rule {
            source: SourceId(PCFX_V810.0 + 1),
            selector: source_line(12),
        }),
        Err(DebugError::InvalidTarget)
    );
    let rules = session.rules();
    let [(_, installed)] = rules.as_slice() else {
        panic!("one rule")
    };
    assert_eq!(
        installed.selector,
        RuleSelector::SourceLine {
            file: "testroms/pcfx/mailbox.s".into(),
            line: 12,
            bound_line: Some(14),
        }
    );
    let reason = stop(&mut session);
    let location = reason.stops[0].location.as_ref().unwrap();
    assert_eq!(location.pc, BASE + 8);
    let Some(SourceView::Excerpt { current_line, .. }) =
        session.source_view(PCFX_V810, Some(BASE + 8), true)
    else {
        panic!("excerpt")
    };
    assert_eq!(current_line, 14);
    // New names end the breakpoints bound to the old table.
    session.set_symbols(V810Symbols::default());
    assert!(session.rules().is_empty());
}

#[test]
fn names_reach_the_listing_the_lookup_and_label_breakpoints() {
    let mut session = named();
    let rows = session.listing(PCFX_V810, BASE, 2).unwrap();
    assert_eq!(rows[0].label, Some(("entry".into(), 0)));
    assert_eq!(rows[1].label, Some(("entry".into(), 4)));
    assert_eq!(
        session.symbol_at(PCFX_V810, BASE + 10, None),
        Some(("fixture_done".into(), 2))
    );
    assert_eq!(
        session.space_symbol(PCFX_BIOS, 8),
        Some(("fixture_done".into(), 0))
    );
    assert_eq!(
        session.break_at_label("nowhere"),
        Err(DebugError::InvalidTarget)
    );
    session.break_at_label("v810:fixture_done").unwrap();
    assert_eq!(
        stop(&mut session).stops[0].location.as_ref().unwrap().pc,
        BASE + 8
    );
}

#[test]
fn without_line_data_there_is_no_source_and_no_line_breakpoint() {
    let mut session = accesses();
    assert_eq!(session.source_view(PCFX_V810, Some(BASE), false), None);
    assert_eq!(
        session.set_rule(Rule {
            source: PCFX_V810,
            selector: source_line(1),
        }),
        Err(DebugError::InvalidTarget)
    );
    assert_eq!(session.symbol_at(PCFX_V810, BASE, None), None);
}
