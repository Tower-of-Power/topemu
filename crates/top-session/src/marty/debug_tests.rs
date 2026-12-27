// SPDX-License-Identifier: MPL-2.0
//! Deterministic media-free tests for FM Towns Marty DBG1–DBG4. Processor view,
//! segments, modes, side-effect-free peeks, disassembly, single-step,
//! breakpoints, watchpoints, system tables, video and sound.

use top_core::marty::{
    Battery, Buttons, FillProfile, Part, PowerOn, Roms, Start, Unit, blank_serial_rom,
    cpu_regs::CR0_ET,
};
use top_host_api::{
    AccessKind, AccessPhase, AccessSpace, AddressSpace, DebugError, FamilyCommand,
    MARTY_BACKUP_RAM, MARTY_BUS, MARTY_CPU, MARTY_LINEAR, MARTY_MAIN_RAM, MARTY_PORTS,
    MARTY_SETTINGS_RAM, MARTY_SPRITE_RAM, MARTY_VRAM, MARTY_WAVE_RAM, MartyAddress,
    MartyBreakpointKind, MartyCommand, MartyCpuMode, MartyProbeExt, MartyWatchTarget, Probe, Rule,
    RuleSelector, SourceId, StepUnit, StopDetail, WorkspaceCommand,
};
use top_time::civil::CivilTime;

use super::*;

mod sound;
mod tables;
mod video;

fn out(code: &mut Vec<u8>, port: u16, value: u8) {
    let [low, high] = port.to_le_bytes();
    code.extend([0xba, low, high, 0xb0, value, 0xee]); // MOV DX, port / MOV AL, value / OUT DX, AL
}

#[derive(Default)]
struct SilentAudio;

impl top_host_api::AudioSink for SilentAudio {
    fn push(&mut self, _: PcmBatch<'_>) {}
}

struct NoEffects;

impl top_host_api::EffectSink for NoEffects {
    fn stage(&mut self, _: top_host_api::Effect) {}
}

fn boot_program(program: &[u8]) -> MartySession {
    let mut system = vec![0; Part::System.size()];
    // Reset vector at F000:FFF0 (physical FFFFF0) -> far jump to F800:0000 (physical F8000).
    system[0x3_fff0..][..5].copy_from_slice(&[0xea, 0x00, 0x00, 0x00, 0xf8]);
    let code = &mut system[0x3_8000..];
    code[..program.len()].copy_from_slice(program);
    // CLI; HLT; JMP $-3
    code[program.len()..][..4].copy_from_slice(&[0xfa, 0xf4, 0xeb, 0xfd]);
    let zeros = vec![0; Part::Os.size()];
    let roms = Roms::new(|part| match part {
        Part::System => Some(&system[..]),
        part => Some(&zeros[..part.size()]),
    })
    .unwrap();
    let launch = Launch {
        roms,
        serial_rom: blank_serial_rom(),
        battery: Battery::default(),
        clock: Start::Date(CivilTime::Y2000),
        floppy: None,
        units: [Unit::Console(Buttons::NONE), Unit::Empty],
        power: PowerOn {
            seed: 0,
            profile: FillProfile::Zeros,
        },
    };
    MartySession::boot(launch, ClockSource::Host, NonZeroU64::MIN, SaveSet::new()).unwrap()
}

fn run_once(session: &mut MartySession) -> RunOutcome {
    let mut audio = SilentAudio;
    let mut effects = NoEffects;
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

#[test]
fn marty_dbg1_reset_cpu_view_segments_and_modes() {
    let mut session = boot_program(&[0x90, 0x90]); // NOP; NOP
    assert!(session.caps().probe);
    let probe: &dyn Probe = &session;
    assert_eq!(probe.cpus().len(), 1);
    assert_eq!(probe.cpus()[0].source, MARTY_CPU);
    assert_eq!(probe.cpus()[0].name, "i386SX");
    assert_eq!(probe.cpus()[0].space, MARTY_BUS);
    assert_eq!(probe.io_space(MARTY_CPU), Some(MARTY_PORTS));
    assert_eq!(probe.io_address_mask(MARTY_CPU), 0xFFFF);

    let view = probe.marty_ext().unwrap().marty_cpu().unwrap();
    assert_eq!(view.mode, MartyCpuMode::Real);
    assert_eq!(view.cpl, 0);
    assert!(!view.paging);
    assert_eq!(view.edx, 0x2308);
    assert_eq!(view.cs.selector, 0xF000);
    assert_eq!(view.cs.base, 0xFFFF_0000);
    assert_eq!(view.cs.limit, 0xFFFF);
    assert!(!view.cs.big);
    assert_eq!(view.eip, 0xFFF0);
    assert_eq!(view.cs_eip(), (0xF000, 0xFFF0));
    assert_eq!(view.linear_pc, 0xFFFF_FFF0);
    assert_eq!(view.physical_pc, Some(0x00FF_FFF0));
    assert_eq!(view.cr0, CR0_ET);
    assert_eq!(view.idtr.base, 0);
    assert_eq!(view.idtr.limit, 0x03FF);
    assert!(!view.halted);
    assert!(!view.shutdown);
    assert!(!view.open_step);
    assert_eq!(view.tick, 0);

    let regs = probe.registers(MARTY_CPU).unwrap();
    assert!(regs.iter().any(|r| r.name == "CS" && r.value == 0xF000));
    assert!(regs.iter().any(|r| r.name == "EIP" && r.value == 0xFFF0));
    assert!(
        regs.iter()
            .any(|r| r.name == "PHYS_PC" && r.value == 0x00FF_FFF0)
    );
    assert!(
        regs.iter()
            .any(|r| r.name == "CR0" && r.value == u64::from(CR0_ET))
    );
    assert!(probe.registers(SourceId(9)).is_err());

    let flags = probe.register_flags(MARTY_CPU, "EFLAGS");
    assert!(flags.iter().any(|f| f.name == "VM" && f.bit == 17));
    assert!(flags.iter().any(|f| f.name == "CF" && f.bit == 0));
    assert!(probe.register_flags(MARTY_CPU, "EAX").is_empty());

    let loc = probe.location(MARTY_CPU).unwrap();
    assert_eq!(loc.pc, 0x00FF_FFF0);
    assert_eq!(loc.bytes, [0xEA, 0x00, 0x00, 0x00, 0xF8]);
    assert!(loc.complete);

    let listing = probe.listing(MARTY_CPU, 0x000F_8000, 3).unwrap();
    assert_eq!(listing.len(), 3);
    assert_eq!(listing[0].pc, 0x000F_8000);
    assert_eq!(listing[0].text, "nop");
    assert_eq!(listing[1].pc, 0x000F_8001);
    assert_eq!(listing[1].text, "nop");
    assert_eq!(listing[2].pc, 0x000F_8002);
    assert_eq!(listing[2].text, "cli");
    assert_eq!(
        probe.disassemble(MARTY_CPU, 0, &[0x90]).as_deref(),
        Some("nop")
    );
    assert!(probe.listing(MARTY_CPU, 0x0100_0000, 1).is_err());
    assert!(session.probe().is_some());
}

#[test]
fn marty_dbg1_peek_all_spaces_and_bounds_are_side_effect_free() {
    let mut session = boot_program(&[0x90]);
    let before_hash = session.state_hash().unwrap();

    for (space, expected_len) in [
        (MARTY_BUS, 0x0100_0000),
        (MARTY_MAIN_RAM, 0x0020_0000),
        (MARTY_VRAM, 0x0008_0000),
        (MARTY_SPRITE_RAM, 0x0002_0000),
        (MARTY_SETTINGS_RAM, 0x2000),
        (MARTY_BACKUP_RAM, 0x6000),
        (MARTY_WAVE_RAM, 0x0001_0000),
        (MARTY_PORTS, 0x0001_0000),
        (MARTY_LINEAR, 0x0001_0000_0000),
    ] {
        assert_eq!(session.memory_len(space), Some(expected_len));
    }
    assert_eq!(session.memory_len(AddressSpace(99)), None);

    // Reset vector at physical FFFFF0 and linear FFFFF0 (paging off).
    let mut bus_bytes = [0u8; 5];
    session
        .peek(MARTY_BUS, 0x00FF_FFF0, &mut bus_bytes)
        .unwrap();
    assert_eq!(bus_bytes, [0xEA, 0x00, 0x00, 0x00, 0xF8]);
    let mut lin_bytes = [0u8; 5];
    session
        .peek(MARTY_LINEAR, 0xFFFF_FFF0, &mut lin_bytes)
        .unwrap();
    assert_eq!(lin_bytes, bus_bytes);

    let translation = session.marty_translate(0xFFFF_FFF0).unwrap();
    assert_eq!(translation.physical, Some(0x00FF_FFF0));
    assert!(!translation.paging_enabled);
    assert!(!translation.from_tlb);

    // Resolution port 0400h reads FEh without side effects.
    let mut port_byte = [0u8; 1];
    session.peek(MARTY_PORTS, 0x0400, &mut port_byte).unwrap();
    assert_eq!(port_byte, [0xFE]);

    let mut one = [0u8; 1];
    for space in [
        MARTY_MAIN_RAM,
        MARTY_VRAM,
        MARTY_SPRITE_RAM,
        MARTY_SETTINGS_RAM,
        MARTY_BACKUP_RAM,
        MARTY_WAVE_RAM,
    ] {
        session.peek(space, 0, &mut one).unwrap();
    }

    assert_eq!(
        session.peek(MARTY_MAIN_RAM, 0x0020_0000, &mut one),
        Err(DebugError::InvalidTarget)
    );
    assert_eq!(
        session.peek(MARTY_PORTS, 0x0001_0000, &mut one),
        Err(DebugError::InvalidTarget)
    );
    assert_eq!(
        session.peek(AddressSpace(77), 0, &mut one),
        Err(DebugError::InvalidTarget)
    );

    // Peeks must leave canonical machine hash untouched.
    assert_eq!(session.state_hash().unwrap(), before_hash);
}

#[test]
fn marty_dbg1_single_step_and_run_to() {
    // NOP; NOP; NOP; CLI; HLT; JMP $-3
    let mut session = boot_program(&[0x90, 0x90, 0x90]);

    // Step 1: JMP F800:0000
    let step_id = session
        .step(StepUnit::Instruction { master: MARTY_CPU })
        .unwrap();
    let RunOutcome::Stopped(stop) = run_once(&mut session) else {
        panic!("expected single-step stop");
    };
    assert_eq!(stop.stops[0].rule_id, step_id);
    assert_eq!(
        stop.stops[0].detail,
        StopDetail::Step(StepUnit::Instruction { master: MARTY_CPU })
    );
    assert!(!stop.field_finalized);
    assert_eq!(session.marty_cpu().unwrap().cs_eip(), (0xF800, 0x0000));

    // Step 2: NOP at F800:0000
    session
        .step(StepUnit::Instruction { master: MARTY_CPU })
        .unwrap();
    assert!(matches!(run_once(&mut session), RunOutcome::Stopped(_)));
    assert_eq!(session.marty_cpu().unwrap().cs_eip(), (0xF800, 0x0001));

    // RunTo F800:0003 (physical F8003, the CLI instruction)
    let run_to_id = session
        .step(StepUnit::RunTo {
            master: MARTY_CPU,
            pc: 0x000F_8003,
        })
        .unwrap();
    let RunOutcome::Stopped(stop) = run_once(&mut session) else {
        panic!("expected run-to stop");
    };
    assert_eq!(stop.stops[0].rule_id, run_to_id);
    assert_eq!(
        stop.stops[0].detail,
        StopDetail::Step(StepUnit::RunTo {
            master: MARTY_CPU,
            pc: 0x000F_8003,
        })
    );
    assert_eq!(session.marty_cpu().unwrap().cs_eip(), (0xF800, 0x0003));
}

#[test]
fn marty_dbg1_breakpoints_segmented_linear_physical_and_continue() {
    // NOP; NOP; NOP; NOP
    let mut session = boot_program(&[0x90, 0x90, 0x90, 0x90]);

    let bp_seg = session
        .marty_add_breakpoint(
            MartyAddress::Segmented {
                selector: 0xF800,
                offset: 0x0001,
            },
            MartyBreakpointKind::Execute,
            1,
        )
        .unwrap();
    let bp_lin = session
        .marty_add_breakpoint(
            MartyAddress::Linear(0x000F_8002),
            MartyBreakpointKind::Execute,
            0,
        )
        .unwrap();
    let bp_phys = session
        .marty_add_breakpoint(
            MartyAddress::Physical(0x000F_8003),
            MartyBreakpointKind::Execute,
            1,
        )
        .unwrap();
    assert_eq!(session.marty_breakpoints().unwrap().len(), 3);

    // Hits segmented breakpoint at F800:0001.
    let RunOutcome::Stopped(stop) = run_once(&mut session) else {
        panic!("expected segmented breakpoint");
    };
    assert_eq!(stop.stops[0].rule_id, bp_seg);
    assert_eq!(session.marty_cpu().unwrap().cs_eip(), (0xF800, 0x0001));
    assert_eq!(
        session.marty_last_hit().unwrap().target,
        MartyWatchTarget::Segmented {
            selector: 0xF800,
            offset: 0x0001,
        }
    );

    // Continuing advances past F800:0001 and hits linear breakpoint at F8002.
    let RunOutcome::Stopped(stop) = run_once(&mut session) else {
        panic!("expected linear breakpoint");
    };
    assert_eq!(stop.stops[0].rule_id, bp_lin);
    assert_eq!(session.marty_cpu().unwrap().cs_eip(), (0xF800, 0x0002));

    // Continuing advances past F8002 and hits physical breakpoint at F8003.
    let RunOutcome::Stopped(stop) = run_once(&mut session) else {
        panic!("expected physical breakpoint");
    };
    assert_eq!(stop.stops[0].rule_id, bp_phys);
    assert_eq!(session.marty_cpu().unwrap().cs_eip(), (0xF800, 0x0003));

    assert_eq!(session.marty_remove_breakpoint(bp_lin), Ok(()));
    assert_eq!(
        session.marty_remove_breakpoint(bp_lin),
        Err(DebugError::UnknownRule)
    );
    assert_eq!(session.marty_breakpoints().unwrap().len(), 2);

    session.marty_clear_breakpoints().unwrap();
    assert!(session.marty_breakpoints().unwrap().is_empty());
    assert_eq!(run_once(&mut session), RunOutcome::FrameDone);
}

#[test]
fn marty_dbg1_memory_and_port_watchpoints() {
    // XOR AX, AX; MOV DS, AX; MOV BYTE PTR [0100h], 42h; MOV AL, [0100h];
    // MOV DX, 3000h; MOV AL, 5Ah; OUT DX, AL; IN AL, DX
    let program = [
        0x31, 0xC0, // xor ax, ax
        0x8E, 0xD8, // mov ds, ax
        0xC6, 0x06, 0x00, 0x01, 0x42, // mov byte ptr [0100h], 42h
        0xA0, 0x00, 0x01, // mov al, [0100h]
        0xBA, 0x00, 0x30, // mov dx, 3000h
        0xB0, 0x5A, // mov al, 5Ah
        0xEE, // out dx, al
        0xEC, // in al, dx
    ];
    let mut session = boot_program(&program);

    // Put a read watchpoint on instruction fetch address F8000 to verify
    // instruction prefetches never fire data read watchpoints.
    session
        .marty_add_breakpoint(
            MartyAddress::Physical(0x000F_8000),
            MartyBreakpointKind::Read,
            1,
        )
        .unwrap();
    let wp_write = session
        .marty_add_breakpoint(
            MartyAddress::Physical(0x0000_0100),
            MartyBreakpointKind::Write,
            1,
        )
        .unwrap();
    let wp_read = session
        .marty_add_breakpoint(
            MartyAddress::Physical(0x0000_0100),
            MartyBreakpointKind::Read,
            1,
        )
        .unwrap();
    let wp_port_out = session
        .marty_add_port_watch(0x3000, MartyBreakpointKind::Write)
        .unwrap();
    let wp_port_in = session
        .marty_add_port_watch(0x3000, MartyBreakpointKind::Read)
        .unwrap();

    // 1. RAM write [0100h] = 42h (instruction fetch at F8000 must NOT trip).
    let RunOutcome::Stopped(stop) = run_once(&mut session) else {
        panic!("expected write watchpoint");
    };
    assert_eq!(stop.stops[0].rule_id, wp_write);
    assert!(!stop.stops[0].pending);
    assert_eq!(stop.cut.edge, stop.stops[0].at.edge + 1);
    assert!(session.marty_cpu().unwrap().open_step);
    let _saved_mid_step = session.save_bytes(StateContext::File).unwrap();
    assert_eq!(
        stop.stops[0].detail,
        StopDetail::Access {
            space: AccessSpace::Architectural(MARTY_BUS),
            address: 0x0100,
            kind: AccessKind::Write,
            lanes: 0b01,
            phase: AccessPhase::Post,
            value: Some(0x42),
            status: None,
        }
    );
    let hit = session.marty_last_hit().unwrap();
    assert_eq!(hit.id, wp_write);
    assert_eq!(hit.physical_address, Some(0x0100));
    assert_eq!(hit.value, Some(0x42));

    // 2. RAM read [0100h] == 42h.
    let RunOutcome::Stopped(stop) = run_once(&mut session) else {
        panic!("expected read watchpoint");
    };
    assert_eq!(stop.stops[0].rule_id, wp_read);
    assert_eq!(session.marty_last_hit().unwrap().value, Some(0x42));

    // 3. Port write 3000h = 5Ah.
    let RunOutcome::Stopped(stop) = run_once(&mut session) else {
        panic!("expected port write watchpoint");
    };
    assert_eq!(stop.stops[0].rule_id, wp_port_out);
    assert!(!stop.stops[0].pending);
    assert_eq!(stop.cut.edge, stop.stops[0].at.edge + 1);
    assert_eq!(session.marty_last_hit().unwrap().physical_address, None);
    assert_eq!(
        stop.stops[0].detail,
        StopDetail::Access {
            space: AccessSpace::Architectural(MARTY_PORTS),
            address: 0x3000,
            kind: AccessKind::Write,
            lanes: 0b01,
            phase: AccessPhase::Post,
            value: Some(0x5A),
            status: None,
        }
    );

    // 4. Port read 3000h == 5Ah.
    let RunOutcome::Stopped(stop) = run_once(&mut session) else {
        panic!("expected port read watchpoint");
    };
    assert_eq!(stop.stops[0].rule_id, wp_port_in);
    assert_eq!(session.marty_last_hit().unwrap().value, Some(0x5A));

    // Remaining instructions complete the field cleanly.
    assert_eq!(run_once(&mut session), RunOutcome::FrameDone);
    assert_eq!(session.system().machine().memory().setting(0), 0x5A);
}

#[test]
fn marty_dbg1_family_commands_and_non_interference() {
    let program = [0xBA, 0x00, 0x30, 0xB0, 0x53, 0xEE];
    let mut plain = boot_program(&program);
    let mut observed = boot_program(&program);

    // Route family commands through WorkspaceCommand and dyn Probe.
    let probe: &mut dyn Probe = &mut observed;
    assert_eq!(
        WorkspaceCommand::Family(FamilyCommand::Marty(MartyCommand::AddBreakpoint {
            address: MartyAddress::Physical(0x000F_8000),
            kind: MartyBreakpointKind::Execute,
            len: 1,
        }))
        .apply(probe),
        Ok(())
    );
    assert_eq!(
        WorkspaceCommand::Family(FamilyCommand::Marty(MartyCommand::AddPortWatch {
            port: 0x3000,
            kind: MartyBreakpointKind::Execute,
        }))
        .apply(probe),
        Err(DebugError::InvalidTarget)
    );
    assert_eq!(
        probe.set_rule(Rule {
            source: MARTY_CPU,
            selector: RuleSelector::Access {
                space: AccessSpace::Architectural(MARTY_BUS),
                addresses: 0x0100..=0x0102, // length 3 invalid
                kind: AccessKind::Write,
                lanes: 0,
                phase: AccessPhase::Post,
                value: None,
                status: None,
                action: top_host_api::RuleAction::Stop,
            },
        }),
        Err(DebugError::InvalidTarget)
    );
    assert_eq!(
        WorkspaceCommand::Family(FamilyCommand::Marty(MartyCommand::ClearBreakpoints)).apply(probe),
        Ok(())
    );
    assert!(
        probe
            .marty_ext()
            .unwrap()
            .marty_breakpoints()
            .unwrap()
            .is_empty()
    );

    // Add a non-matching breakpoint so run_observed executes the entire field.
    observed
        .marty_add_breakpoint(
            MartyAddress::Physical(0x000E_0000),
            MartyBreakpointKind::Execute,
            1,
        )
        .unwrap();
    assert_eq!(run_once(&mut plain), RunOutcome::FrameDone);
    assert_eq!(run_once(&mut observed), RunOutcome::FrameDone);
    assert_eq!(observed.state_hash().unwrap(), plain.state_hash().unwrap());
    assert_eq!(observed.digests(), plain.digests());
}

#[test]
fn marty_dbg1_load_and_reset_clear_transient_hit_state_and_keep_rules() {
    let mut session = boot_program(&[0x90, 0x90]);
    let saved = session.save_bytes(StateContext::File).unwrap();
    let bp = session
        .marty_add_breakpoint(
            MartyAddress::Physical(0x000F_8000),
            MartyBreakpointKind::Execute,
            1,
        )
        .unwrap();
    assert!(matches!(run_once(&mut session), RunOutcome::Stopped(_)));
    assert_eq!(session.marty_last_hit().unwrap().id, bp);

    session.load_bytes(StateContext::File, &saved).unwrap();
    assert!(session.marty_last_hit().is_none());
    assert_eq!(session.marty_breakpoints().unwrap().len(), 1);
    assert!(matches!(run_once(&mut session), RunOutcome::Stopped(_)));
    assert_eq!(session.marty_last_hit().unwrap().id, bp);

    session.reset(ResetKind::PowerOn).unwrap();
    assert!(session.marty_last_hit().is_none());
    assert_eq!(session.marty_breakpoints().unwrap().len(), 1);
    assert!(matches!(run_once(&mut session), RunOutcome::Stopped(_)));
    assert_eq!(session.marty_last_hit().unwrap().id, bp);
}

#[test]
fn marty_dbg1_real_mode_segmented_breakpoint_matches_aliased_linear_address() {
    // Jump from F800:0000 to F800:0010 (physical F8010), then NOP.
    let mut program = vec![0xEA, 0x10, 0x00, 0x00, 0xF8]; // jmp far F800:0010
    program.resize(0x10, 0x90);
    program.push(0x90);
    let mut session = boot_program(&program);

    // Install segmented breakpoint using alias F801:0000 (also linear F8010).
    let bp = session
        .marty_add_breakpoint(
            MartyAddress::Segmented {
                selector: 0xF801,
                offset: 0x0000,
            },
            MartyBreakpointKind::Execute,
            1,
        )
        .unwrap();

    let RunOutcome::Stopped(stop) = run_once(&mut session) else {
        panic!("expected aliased real-mode segmented breakpoint");
    };
    assert_eq!(stop.stops[0].rule_id, bp);
    assert_eq!(session.marty_cpu().unwrap().cs_eip(), (0xF800, 0x0010));
    assert_eq!(
        session.marty_last_hit().unwrap().physical_address,
        Some(0x000F_8010)
    );
}

#[test]
fn marty_dbg1_wrapping_watch_ranges_and_paged_linear_alias_isolation() {
    use super::debug::{
        DecodedAccess, MartyDebugger, RunObserver, linear_ranges_overlap, physical_ranges_overlap,
        port_ranges_overlap,
    };

    // 24-bit physical, 32-bit linear, and 16-bit port wrap-around.
    assert!(physical_ranges_overlap(0x00FF_FFFF, 2, 0x0000_0000, 1));
    assert!(physical_ranges_overlap(0x0000_0000, 1, 0x00FF_FFFF, 2));
    assert!(!physical_ranges_overlap(0x00FF_FFFE, 2, 0x0000_0000, 1));
    assert!(linear_ranges_overlap(0xFFFF_FFFF, 2, 0x0000_0000, 1));
    assert!(port_ranges_overlap(0xFFFF, 2, 0x0000, 1));
    assert!(!port_ranges_overlap(0xFFFE, 2, 0x0000, 1));

    // Paged linear watchpoint on 0x0040_1000 must NOT match aliased linear
    // 0x0050_1000 even when both translate to physical 0x0020_1000, and must
    // NOT match physical-only cycles with `linear: None`.
    let session = boot_program(&[0x90]);
    let mut dbg = MartyDebugger::new();
    let rule = top_host_api::MartyBreakpointView {
        id: 1,
        target: MartyWatchTarget::Linear(0x0040_1000),
        kind: MartyBreakpointKind::Write,
        len: 1,
    };
    let mut observer = RunObserver::new(&mut dbg, session.system().machine());
    observer.set_paging_for_test(true);
    let make = |linear| DecodedAccess {
        is_port: false,
        is_write: true,
        address: 0x0020_1000,
        linear,
        word: false,
        value: 0x77,
        at: 10,
    };
    assert!(observer.rule_matches_access(&rule, make(Some(0x0040_1000))));
    assert!(!observer.rule_matches_access(&rule, make(Some(0x0050_1000))));
    assert!(!observer.rule_matches_access(&rule, make(None)));

    // Unpaged linear and real-mode segmented data watches must also preserve
    // all 32 linear bits (0x0100_0100 must NOT match 0x0000_0100).
    observer.set_paging_for_test(false);
    let high_linear_rule = top_host_api::MartyBreakpointView {
        id: 2,
        target: MartyWatchTarget::Linear(0x0100_0100),
        kind: MartyBreakpointKind::Write,
        len: 1,
    };
    assert!(!observer.rule_matches_access(&high_linear_rule, make(Some(0x0000_0100))));
    assert!(observer.rule_matches_access(&high_linear_rule, make(Some(0x0100_0100))));

    let seg_rule = top_host_api::MartyBreakpointView {
        id: 3,
        target: MartyWatchTarget::Segmented {
            selector: 0x0010,
            offset: 0x0000,
        },
        kind: MartyBreakpointKind::Write,
        len: 1,
    };
    assert!(observer.rule_matches_access(&seg_rule, make(Some(0x0000_0100))));
    assert!(!observer.rule_matches_access(&seg_rule, make(Some(0x0100_0100))));
}

#[test]
fn marty_dbg1_halted_step_and_breakpoint_do_not_report_phantom_execution() {
    // Program immediately executes CLI; HLT (the trailing bytes appended by boot_program).
    let mut session = boot_program(&[]);
    // Step 1: JMP far F800:0000
    session
        .step(StepUnit::Instruction { master: MARTY_CPU })
        .unwrap();
    assert!(matches!(run_once(&mut session), RunOutcome::Stopped(_)));
    // Step 2: CLI
    session
        .step(StepUnit::Instruction { master: MARTY_CPU })
        .unwrap();
    assert!(matches!(run_once(&mut session), RunOutcome::Stopped(_)));
    // Step 3: HLT (retires HLT and enters halted state).
    session
        .step(StepUnit::Instruction { master: MARTY_CPU })
        .unwrap();
    assert!(matches!(run_once(&mut session), RunOutcome::Stopped(_)));
    assert!(session.marty_cpu().unwrap().halted);

    // Arm a breakpoint on the byte after HLT and a single step while halted.
    session
        .marty_add_breakpoint(
            MartyAddress::Physical(0x000F_8002),
            MartyBreakpointKind::Execute,
            1,
        )
        .unwrap();
    session
        .step(StepUnit::Instruction { master: MARTY_CPU })
        .unwrap();
    // No interrupt arrives, so no instruction retires and no phantom stop fires.
    assert_eq!(run_once(&mut session), RunOutcome::FrameDone);
    assert!(session.marty_cpu().unwrap().halted);
}

#[test]
fn marty_dbg1_run_to_reports_step_pending_when_interrupted_by_breakpoint() {
    // NOP; NOP; NOP; NOP
    let mut session = boot_program(&[0x90, 0x90, 0x90, 0x90]);
    let bp = session
        .marty_add_breakpoint(
            MartyAddress::Physical(0x000F_8001),
            MartyBreakpointKind::Execute,
            1,
        )
        .unwrap();
    let run_to = session
        .step(StepUnit::RunTo {
            master: MARTY_CPU,
            pc: 0x000F_8003,
        })
        .unwrap();

    // First stop hits the regular breakpoint while RunTo is still pending.
    let RunOutcome::Stopped(stop) = run_once(&mut session) else {
        panic!("expected breakpoint stop");
    };
    assert_eq!(stop.stops[0].rule_id, bp);
    assert!(stop.step_pending);

    // Continuing completes RunTo and clears step_pending.
    let RunOutcome::Stopped(stop) = run_once(&mut session) else {
        panic!("expected RunTo stop");
    };
    assert_eq!(stop.stops[0].rule_id, run_to);
    assert!(!stop.step_pending);
    assert_eq!(session.marty_cpu().unwrap().cs_eip(), (0xF800, 0x0003));
}

#[test]
fn marty_dbg1_rejects_unsupported_generic_access_rule_fields() {
    let mut session = boot_program(&[0x90]);
    let base = |lanes, phase, value, status, action| Rule {
        source: MARTY_CPU,
        selector: RuleSelector::Access {
            space: AccessSpace::Architectural(MARTY_BUS),
            addresses: 0x0100..=0x0100,
            kind: AccessKind::Write,
            lanes,
            phase,
            value,
            status,
            action,
        },
    };
    for rule in [
        base(
            1,
            AccessPhase::Post,
            None,
            None,
            top_host_api::RuleAction::Stop,
        ),
        base(
            0,
            AccessPhase::Pre,
            None,
            None,
            top_host_api::RuleAction::Stop,
        ),
        base(
            0,
            AccessPhase::Post,
            Some(0x42),
            None,
            top_host_api::RuleAction::Stop,
        ),
        base(
            0,
            AccessPhase::Post,
            None,
            Some(1),
            top_host_api::RuleAction::Stop,
        ),
        base(
            0,
            AccessPhase::Post,
            None,
            None,
            top_host_api::RuleAction::Mark,
        ),
    ] {
        assert_eq!(session.set_rule(rule), Err(DebugError::Unsupported));
    }
}

#[test]
fn marty_dbg1_failed_linear_peek_leaves_caller_buffer_untouched() {
    // Enable paging with page 0 (0x0000_0000) and code page (0x000F_8000)
    // mapped present, and page 1 (0x0000_1000) absent.
    let program = [
        0xB8, 0x00, 0x10, // mov ax, 1000h
        0x8E, 0xD8, // mov ds, ax
        0x66, 0xC7, 0x06, 0x00, 0x00, 0x07, 0x10, 0x01, 0x00, // PDE[0] = 0x0001_1007
        0x66, 0xC7, 0x06, 0x00, 0x10, 0x07, 0x00, 0x00, 0x00, // PTE[0] = 0x0000_0007
        0x66, 0xC7, 0x06, 0xE0, 0x13, 0x07, 0x80, 0x0F, 0x00, // PTE[0xF8] = 0x000F_8007
        0x66, 0xB8, 0x00, 0x00, 0x01, 0x00, // mov eax, 0001_0000h
        0x0F, 0x22, 0xD8, // mov cr3, eax
        0x0F, 0x20, 0xC0, // mov eax, cr0
        0x66, 0x0D, 0x01, 0x00, 0x00, 0x80, // or eax, 8000_0001h
        0x0F, 0x22, 0xC0, // mov cr0, eax
        0xEB, 0x00, // jmp $+2
    ];
    let mut session = boot_program(&program);
    assert_eq!(run_once(&mut session), RunOutcome::FrameDone);
    assert!(session.marty_cpu().unwrap().paging);
    assert_eq!(
        session.marty_translate(0x0000_0FFF).unwrap().physical,
        Some(0x0000_0FFF)
    );
    assert_eq!(session.marty_translate(0x0000_1000).unwrap().physical, None);

    // Cross-page peek from present byte 0x0FFF into absent byte 0x1000 must
    // return Unavailable without overwriting the caller's buffer.
    let mut buf = [0xAAu8, 0xBBu8];
    assert_eq!(
        session.peek(MARTY_LINEAR, 0x0000_0FFF, &mut buf),
        Err(DebugError::Unavailable)
    );
    assert_eq!(buf, [0xAA, 0xBB]);
}

#[test]
fn marty_dbg1_aligned_dword_store_stops_cleanly_at_following_nop() {
    // XOR AX, AX; MOV DS, AX; MOV EAX, 12345678h; MOV [0100h], EAX; NOP; NOP
    let program = [
        0x31, 0xC0, // xor ax, ax
        0x8E, 0xD8, // mov ds, ax
        0x66, 0xB8, 0x78, 0x56, 0x34, 0x12, // mov eax, 12345678h
        0x66, 0xA3, 0x00, 0x01, // mov [0100h], eax (split dword write releasing hold)
        0x90, // nop (offset 0x0E, physical 0xF800E)
        0x90, // nop (offset 0x0F, physical 0xF800F)
    ];
    let mut session = boot_program(&program);

    // 1. Breakpoint on the NOP immediately after MOV [0100h], EAX.
    // The aligned dword store releases bus hold at tick B while the prefetched
    // first NOP retires at <= B; park_stop reports the breakpoint at 0xF800E
    // and lands at the earliest valid exclusive cut B + 1 (preserving
    // State::fits, Bus::validate, and Machine::run parity), where the PC is
    // the second NOP (0xF800:000F).
    let bp_nop = session
        .marty_add_breakpoint(
            MartyAddress::Physical(0x000F_800E),
            MartyBreakpointKind::Execute,
            1,
        )
        .unwrap();
    let RunOutcome::Stopped(stop) = run_once(&mut session) else {
        panic!("expected breakpoint on NOP after aligned dword store");
    };
    assert_eq!(stop.stops[0].rule_id, bp_nop);
    assert_eq!(
        stop.stops[0].detail,
        StopDetail::Instruction { pc: 0x000F_800E }
    );
    assert_eq!(session.marty_cpu().unwrap().cs_eip(), (0xF800, 0x000F));
    // Savestate taken at this parked stop must serialize and reload cleanly.
    let saved = session.save_bytes(StateContext::File).unwrap();
    session.load_bytes(StateContext::File, &saved).unwrap();
    // Continuing advances cleanly to the trailing CLI (0xF800:0010) with zero defects.
    let bp_cli = session
        .marty_add_breakpoint(
            MartyAddress::Physical(0x000F_8010),
            MartyBreakpointKind::Execute,
            1,
        )
        .unwrap();
    let RunOutcome::Stopped(stop) = run_once(&mut session) else {
        panic!("expected breakpoint on CLI after NOPs");
    };
    assert_eq!(stop.stops[0].rule_id, bp_cli);
    assert_eq!(session.marty_cpu().unwrap().cs_eip(), (0xF800, 0x0010));

    // 2. Single-step from MOV [0100h], EAX delivers the step event for 0xF800E
    // and parks cleanly at valid exclusive cut B + 1 (savestate round-trips).
    let mut step_session = boot_program(&program);
    step_session
        .step(StepUnit::RunTo {
            master: MARTY_CPU,
            pc: 0x000F_800A,
        })
        .unwrap();
    assert!(matches!(
        run_once(&mut step_session),
        RunOutcome::Stopped(_)
    ));
    assert_eq!(step_session.marty_cpu().unwrap().cs_eip(), (0xF800, 0x000A));
    let step_id = step_session
        .step(StepUnit::Instruction { master: MARTY_CPU })
        .unwrap();
    let RunOutcome::Stopped(stop) = run_once(&mut step_session) else {
        panic!("expected single-step stop after MOV [0100h], EAX");
    };
    assert_eq!(stop.stops[0].rule_id, step_id);
    assert_eq!(
        stop.stops[0].detail,
        StopDetail::Step(StepUnit::Instruction { master: MARTY_CPU })
    );
    assert_eq!(step_session.marty_last_hit().unwrap().address, 0x000F_800E);
    assert_eq!(step_session.marty_cpu().unwrap().cs_eip(), (0xF800, 0x000F));
    let saved_step = step_session.save_bytes(StateContext::File).unwrap();
    step_session
        .load_bytes(StateContext::File, &saved_step)
        .unwrap();
    assert_eq!(run_once(&mut step_session), RunOutcome::FrameDone);
}
