// SPDX-License-Identifier: MPL-2.0
//! Synthetic integration fixtures for the native SNES debugger tools.

use core::num::NonZeroU64;
use top_core::{
    System, Time,
    snes::{
        Board, DebugRequest, Snes, SnesDebugExt, SnesExt, SnesRunExt, SnesStateExt, StopOutcome,
        board::PowerOnPolicy, cart::Mapper, witness::BusSource,
    },
};
use top_host_api::{
    AppliedWrite, CdlConfig, CdlFlags, DebugError, LastWriter, MemorySearchEndian,
    MemorySearchFormat, MemorySearchInitial, MemorySearchRefinement, MemorySearchRequest,
    MemorySearchSignedness, MemorySearchWidth, MutationOrigin, Probe, RegisterPoke, Rule,
    RuleSelector, TraceConfig, WorkspaceCommand, WriterOrigin,
    snes::{
        ARAM, CGRAM, CPU, HDMA_CHANNELS, LOGICAL, MDMA_CHANNELS, OAM, PPU_PORTS, ROM, SMP, SRAM,
        VRAM, WRAM,
    },
};
use top_session::{SnesDebugSession, SnesWidthHint};

const MAPPER: Mapper = Mapper::LoRom {
    lower_rom: false,
    full_sram: false,
};
const SPACES: [top_host_api::AddressSpace; 6] = [WRAM, SRAM, ARAM, VRAM, CGRAM, OAM];

fn boot(program: &[u8], data: &[(usize, &[u8])]) -> SnesDebugSession {
    boot_on(Board::default(), program, data)
}

fn boot_on(board: Board, program: &[u8], data: &[(usize, &[u8])]) -> SnesDebugSession {
    let mut image = vec![0; 0x8000];
    image[..program.len()].copy_from_slice(program);
    image[0x7ffc..0x7ffe].copy_from_slice(&0x8000u16.to_le_bytes());
    for &(offset, bytes) in data {
        image[offset..offset + bytes.len()].copy_from_slice(bytes);
    }
    SnesDebugSession::new(
        System::<Snes>::snes_boot(
            board,
            MAPPER,
            image.into_boxed_slice(),
            0x2000,
            PowerOnPolicy::Zeroed,
            NonZeroU64::MIN,
        )
        .unwrap(),
    )
}

fn peek(session: &SnesDebugSession, space: top_host_api::AddressSpace, address: u64) -> [u8; 2] {
    let mut bytes = [0; 2];
    session.peek(space, address, &mut bytes).unwrap();
    bytes
}

fn start_spc(session: &mut SnesDebugSession, program: &[u8]) {
    session.edit_memory(ARAM, 0x0200, program).unwrap();
    session
        .poke_register(RegisterPoke {
            master: SMP,
            name: "PC",
            value: 0x0200,
        })
        .unwrap();
}

fn write_at(
    session: &SnesDebugSession,
    space: top_host_api::AddressSpace,
    offset: u64,
) -> AppliedWrite {
    let LastWriter::Covered { write, .. } = session.last_writer(space, offset).unwrap() else {
        panic!("no write at {space:?}/{offset:#x}");
    };
    write
}

#[test]
fn search_freeze_and_undo_across_all_storage() {
    let mut session = boot(&[0xdb], &[]);
    assert_eq!(session.editable_spaces(), SPACES);
    for space in SPACES {
        session.edit_memory(space, 0x0120, &[0x34, 0x12]).unwrap();
        assert_eq!(peek(&session, space, 0x0120), [0x34, 0x12]);
        session.undo_mutation().unwrap();
        assert_eq!(peek(&session, space, 0x0120), [0, 0]);
        session.redo_mutation().unwrap();
        assert_eq!(peek(&session, space, 0x0120), [0x34, 0x12]);

        let request = MemorySearchRequest {
            space,
            address: 0x0120,
            len: 8,
            format: MemorySearchFormat {
                width: MemorySearchWidth::Word,
                endian: MemorySearchEndian::Little,
                signedness: MemorySearchSignedness::Unsigned,
            },
            initial: MemorySearchInitial::Exact(0x1234),
        };
        let first = session.memory_search_start(request).unwrap();
        let current = session
            .memory_search_refine(MemorySearchRefinement::Unchanged)
            .unwrap();
        assert_eq!(
            session.memory_search_page(0, 1).unwrap().rows[0].address,
            0x0120
        );
        assert_eq!(
            session.freeze_memory_search_result(&first.revision, 0x0120),
            Err(DebugError::Unavailable)
        );
        let epoch = session.system().snes_debug_epoch();
        let _ = session
            .freeze_memory_search_result(&current.revision, 0x0120)
            .unwrap();
        assert_eq!(session.system().snes_debug_epoch(), epoch);
    }
    assert_eq!(
        session.add_freeze(LOGICAL, 0x0120, 2),
        Err(DebugError::Refused)
    );
    assert!(!session.is_observing());
    // Change the frozen images after the first field has begun. Locks take
    // effect at a field boundary and produce one undoable transaction.
    assert!(
        session
            .run_until(Time::snes_master(2_000))
            .unwrap()
            .is_none()
    );
    for space in SPACES {
        session.edit_memory(space, 0x0120, &[0x78, 0x56]).unwrap();
    }
    assert!(
        session
            .run_until(Time::snes_master(2_100))
            .unwrap()
            .is_none()
    );
    assert_eq!(peek(&session, WRAM, 0x0120), [0x78, 0x56]);
    let writes = session.outside_writes();
    let mut baseline = boot(&[0xdb], &[]).into_system();
    let StopOutcome::Reached(boundary) = baseline.run_snes_to_field_end(
        Time::snes_master(360_000),
        DebugRequest::default(),
        &mut (),
    ) else {
        panic!("expected the first field boundary");
    };
    assert!(baseline.snes_at_field_boundary());
    assert!(session.run_until(boundary).unwrap().is_none());
    assert_eq!(session.outside_writes(), writes + 1);
    let transcript = session.mutation_transcript().unwrap();
    assert_eq!(
        transcript.entries.last().unwrap().origin,
        MutationOrigin::Freeze
    );
    for space in SPACES {
        assert_eq!(peek(&session, space, 0x0120), [0x34, 0x12]);
    }
    session.undo_mutation().unwrap();
    for space in SPACES {
        assert_eq!(peek(&session, space, 0x0120), [0x78, 0x56]);
    }
    session.redo_mutation().unwrap();
    for space in SPACES {
        assert_eq!(peek(&session, space, 0x0120), [0x34, 0x12]);
    }
}

fn store(program: &mut Vec<u8>, register: u16, value: u8) {
    let [lo, hi] = register.to_le_bytes();
    program.extend([0xa9, value, 0x8d, lo, hi]);
}

fn dma_fixture() -> SnesDebugSession {
    let mut code = Vec::new();
    for (register, value) in [
        (0x2181, 0x20),
        (0x2182, 0),
        (0x2183, 0),
        (0x4320, 0),
        (0x4321, 0x80),
        (0x4322, 0),
        (0x4323, 0x81),
        (0x4324, 0),
        (0x4325, 2),
        (0x4326, 0),
        (0x420b, 4),
        (0x0022, 0x33),
        (0x2126, 0xab),
        (0x4350, 0),
        (0x4351, 0x26),
        (0x4352, 0x10),
        (0x4353, 0x81),
        (0x4354, 0),
        (0x420c, 0x20),
    ] {
        store(&mut code, register, value);
    }
    code.push(0xdb);
    boot(&code, &[(0x100, &[0xa1, 0xb2]), (0x110, &[1, 0xc3, 0])])
}

#[test]
fn last_writer_uses_coverage_and_real_engine_after_mid_dma_attachment() {
    let mut witness = dma_fixture();
    let mut physical = Vec::new();
    let end = Time::snes_master(400_000);
    let _ = witness
        .run_until_observed(end, &mut |beat| {
            if beat.source == BusSource::Mdma(2) {
                physical.push(beat);
            }
        })
        .unwrap();
    let mut writes = physical.iter().filter(|beat| beat.write);
    let first = writes.next().unwrap();
    let second = writes.next().unwrap();
    let second_read = physical.iter().rfind(|beat| !beat.write).unwrap();
    assert!(first.at.edge < second_read.at.edge && second_read.at.edge < second.at.edge);
    assert!(second.dma_channel.unwrap().mdma_active);

    let mut session = dma_fixture();
    let attach = Time::snes_master(second_read.at.edge + 1);
    assert!(session.run_until(attach).unwrap().is_none());
    assert!(session.dma_channel(2).unwrap().mdma_active);
    session.set_last_writer_tracking(true).unwrap();
    assert_eq!(
        session.last_writer(WRAM, 0x20),
        Ok(LastWriter::UnknownBeforeCoverage {
            from: attach,
            through: attach,
        })
    );
    assert!(
        session
            .run_until(Time::snes_master(3_000))
            .unwrap()
            .is_none()
    );
    let dma = write_at(&session, WRAM, 0x21);
    assert_eq!(
        (dma.source, dma.value, dma.at),
        (MDMA_CHANNELS[2], 0xb2, second.at)
    );
    assert_eq!(
        dma.origin,
        WriterOrigin::Dma {
            beat: second.at.edge
        }
    );
    let cpu = write_at(&session, WRAM, 0x22);
    assert_eq!((cpu.source, cpu.value), (CPU, 0x33));
    assert!(matches!(cpu.origin, WriterOrigin::Instruction { .. }));
    let port = session.last_writer_storage(LOGICAL, 0x2126).unwrap();
    assert_eq!(port, (PPU_PORTS, 0x26));
    assert_eq!(write_at(&session, port.0, port.1).source, CPU);
    assert!(session.run_until(end).unwrap().is_none());
    let hdma = write_at(&session, port.0, port.1);
    assert_eq!((hdma.source, hdma.value), (HDMA_CHANNELS[5], 0xc3));
    assert!(matches!(hdma.origin, WriterOrigin::Dma { .. }));
    assert!(matches!(
        session.last_writer(WRAM, 0x20),
        Ok(LastWriter::UnknownBeforeCoverage { .. })
    ));
}

// End-to-end verification across trace, CDL, and profiler agreement on retained execution.
#[allow(clippy::too_many_lines)]
#[test]
fn trace_cdl_and_function_profile_agree_on_retained_execution() {
    let mut session = boot(
        &[0x5c, 0x10, 0x80, 0x80],
        &[
            (
                0x10,
                &[
                    0x18, 0xfb, // CLC/XCE -> native
                    0xc2, 0x30, // REP #$30
                    0xa9, 0x34, 0x12, // LDA #$1234
                    0x8d, 0x30, 0x00, // STA $0030
                    0x8f, 0x30, 0x00, 0x70, // STA $70:0030 (SRAM)
                    0x20, 0x25, 0x80, // JSR $8025
                    0xe2, 0x30, // SEP #$30 so live widths differ from LDA at $80:8014
                    0xdb, // STP
                ],
            ),
            (0x25, &[0x20, 0x2a, 0x80, 0xea, 0x60, 0xea, 0x60]),
        ],
    );
    start_spc(
        &mut session,
        &[
            0x3f, 0x08, 0x02, 0xff, 0, 0, 0, 0, 0xe8, 0x55, 0xc4, 0x40, 0x6f,
        ],
    );
    let cpus = session.trace_cpus();
    WorkspaceCommand::Profiler(true)
        .apply(&mut session)
        .unwrap();
    WorkspaceCommand::Trace(Some(TraceConfig {
        capture_registers: true,
        ..TraceConfig::for_cpus(cpus)
    }))
    .apply(&mut session)
    .unwrap();
    session.set_cdl_logging(Some(CdlConfig { cpus })).unwrap();
    session.set_last_writer_tracking(true).unwrap();
    let target = Time::snes_master(10_000);
    assert!(session.run_until(target).unwrap().is_none());

    let log = session.trace_log().unwrap();
    let lda = log
        .entries
        .iter()
        .find(|row| row.source == CPU && row.pc == 0x80_8014)
        .unwrap();
    assert_eq!(lda.bank, Some(0x80));
    assert_eq!(lda.instruction_bytes(), [0xa9, 0x34, 0x12]);
    let detail = lda.snes.unwrap();
    assert_eq!(detail.emx, Some([false, false, false]));
    assert!(detail.ticks.unwrap() > 0);
    assert!(session.disassemble_trace(lda).unwrap().contains("1234"));
    assert!(log.entries.iter().any(|row| {
        row.source == SMP
            && row.pc == 0x0208
            && row
                .snes
                .is_some_and(|detail| detail.emx.is_none() && detail.ticks.is_some())
    }));
    let smp = write_at(&session, ARAM, 0x40);
    assert_eq!(smp.source, SMP);
    assert_eq!(smp.origin, WriterOrigin::Instruction { pc: 0x020a });

    assert_eq!(
        session.cdl_access_width_hint(ROM, 0x15),
        Some(SnesWidthHint::NATIVE_M16_X16)
    );
    assert_eq!(
        session.cdl_access_width_hint(WRAM, 0x31),
        Some(SnesWidthHint::NATIVE_M16_X16)
    );
    assert!(
        session
            .cdl_read(ROM, 0x15, 2)
            .unwrap()
            .iter()
            .all(|flags| flags.contains(CdlFlags::OPERAND))
    );
    assert!(session.cdl_read(ARAM, 0x0208, 1).unwrap()[0].contains(CdlFlags::CODE));
    assert_eq!(
        session.cdl_access_width_hint(SRAM, 0x31),
        Some(SnesWidthHint::NATIVE_M16_X16)
    );
    assert_eq!(session.cdl_access_width_hint(ARAM, 0x0208), None);

    let profile = session.profiler_view().unwrap();
    assert_eq!(profile.through, Some(target));
    for (source, pc, count) in [(CPU, 0x80_802a, 2), (SMP, 0x0208, 3)] {
        let cpu = profile.cpu(source).unwrap();
        let row = cpu.functions.iter().find(|row| row.entry.pc == pc).unwrap();
        assert_eq!(row.entries, 1);
        assert_eq!(row.self_cost.executions, count);
        assert_eq!(row.self_cost, row.inclusive_cost);
        assert!(row.self_cost.ticks > 0);
        let all_ticks: u64 = log
            .entries
            .iter()
            .filter(|row| row.source == source)
            .filter_map(|row| row.snes?.ticks)
            .sum();
        assert_eq!(cpu.total.ticks, all_ticks);
    }
    let caller = profile
        .cpu(CPU)
        .unwrap()
        .functions
        .iter()
        .find(|row| row.entry.pc == 0x80_8025)
        .unwrap();
    assert_eq!(caller.entries, 1);
    assert_eq!(caller.self_cost.executions, 3);
    assert_eq!(caller.inclusive_cost.executions, 5);
    assert!(caller.inclusive_cost.ticks > caller.self_cost.ticks);
}

fn positional(session: &SnesDebugSession) -> Vec<u8> {
    let system = session.system();
    let mut image = vec![0; system.snes_positional_len()];
    system
        .save_snes_positional(&mut image, &mut system.state_scratch())
        .unwrap();
    image
}

#[test]
fn expressions_and_console_are_pure_and_tools_leave_the_machine_unchanged() {
    let code = [0xa9, 0x7b, 0x8d, 0x10, 0, 0x80, 0xf9];
    let mut observed = boot(&code, &[]);
    let mut plain = boot(&code, &[]);
    let at = Time::snes_master(3_000);
    let rule = observed
        .set_rule(Rule {
            source: CPU,
            selector: RuleSelector::Instruction { pc: 0x8005 },
        })
        .unwrap();
    let stop = observed.run_until(at).unwrap().unwrap();
    let _ = plain.run_until(stop.cut).unwrap();
    assert_eq!(
        observed.evaluate_address(LOGICAL, "scpu.PC + 1"),
        Ok(0x8006)
    );
    assert_eq!(
        observed.evaluate_console(CPU, "eval peek8(wram, $10) + A"),
        Ok(0xf6)
    );
    assert_eq!(
        observed.evaluate_console(CPU, "eval 0 && peek8(wram, -1)"),
        Ok(0)
    );
    assert_eq!(positional(&observed), positional(&plain));
    observed.clear_rule(rule).unwrap();
    observed.set_last_writer_tracking(true).unwrap();
    observed.set_profiler(true).unwrap();
    observed
        .set_trace_logging(Some(TraceConfig::for_cpus(observed.trace_cpus())))
        .unwrap();
    observed
        .set_cdl_logging(Some(CdlConfig {
            cpus: observed.trace_cpus(),
        }))
        .unwrap();
    assert!(observed.is_observing());
    assert!(observed.run_until(at).unwrap().is_none());
    assert!(plain.run_until(at).unwrap().is_none());
    assert_eq!(positional(&observed), positional(&plain));

    observed.set_last_writer_tracking(false).unwrap();
    observed.set_profiler(false).unwrap();
    observed.set_trace_logging(None).unwrap();
    observed.set_cdl_logging(None).unwrap();
    assert!(!observed.is_observing());
    let next = Time::snes_master(5_000);
    assert!(observed.run_until(next).unwrap().is_none());
    assert!(plain.run_until(next).unwrap().is_none());
    assert_eq!(positional(&observed), positional(&plain));
}

#[test]
fn mixed_cpu_register_transaction_increments_the_epoch_once() {
    let mut session = boot(&[0xdb], &[]);
    start_spc(&mut session, &[0xff]);
    let _ = session
        .set_rule(Rule {
            source: CPU,
            selector: RuleSelector::Instruction { pc: 0x8000 },
        })
        .unwrap();
    let _ = session
        .run_until(Time::snes_master(2_000))
        .unwrap()
        .unwrap();
    assert!(session.system().snes_spc_halted().is_some());
    let epoch = session.system().snes_debug_epoch();
    let outside = session.outside_writes();
    let old_cpu = session.system().snes_registers();
    let old_smp = session.system().snes_spc_registers();
    let cpu = RegisterPoke {
        master: CPU,
        name: "A",
        value: 0x1234,
    };
    assert_eq!(
        session.poke_registers(&[
            cpu,
            RegisterPoke {
                master: SMP,
                name: "PC",
                value: 0x400
            }
        ]),
        Err(DebugError::Unavailable)
    );
    assert_eq!(session.system().snes_debug_epoch(), epoch);
    assert_eq!(session.system().snes_registers(), old_cpu);
    session
        .poke_registers(&[
            cpu,
            RegisterPoke {
                master: SMP,
                name: "A",
                value: 0x56,
            },
        ])
        .unwrap();
    assert_eq!(session.system().snes_debug_epoch(), epoch + 1);
    assert_eq!(session.outside_writes(), outside + 1);
    session.undo_mutation().unwrap();
    assert_eq!(session.system().snes_debug_epoch(), epoch + 2);
    assert_eq!(session.system().snes_registers(), old_cpu);
    assert_eq!(session.system().snes_spc_registers(), old_smp);
}

fn raster_event_fixture() -> SnesDebugSession {
    let mut code = Vec::new();
    for (register, value) in [(0x2100, 0x0f), (0x4016, 1), (0x4201, 0x80), (0x2140, 0x5a)] {
        store(&mut code, register, value);
    }
    code.extend([0xad, 0x37, 0x21, 0xad, 0x41, 0x21]); // SLHV and APU reads
    store(&mut code, 0x4201, 0);
    for channel in 0..8 {
        for (reg, value) in [0, 0x26, 0, 0x82, 0, 1, 0].into_iter().enumerate() {
            store(
                &mut code,
                0x4300 + channel * 16 + u16::try_from(reg).unwrap(),
                value,
            );
        }
    }
    store(&mut code, 0x420b, 0xff);
    // Let MDMA finish before changing the A1T address for HDMA.
    for channel in 0..8 {
        store(&mut code, 0x4302 + channel * 16, 0x10);
    }
    store(&mut code, 0x420c, 0xff);
    store(&mut code, 0x4209, 2);
    store(&mut code, 0x420a, 0);
    store(&mut code, 0x4200, 0xa0); // NMI and vertical timer IRQ
    code.extend([0xad, 0x11, 0x42, 0x80, 0xfb]); // Poll and acknowledge IRQ.
    let mut session = boot(
        &code,
        &[
            (0x200, &[0x39]),
            (0x210, &[1, 0x76, 0]),
            (0x300, &[0xad, 0x10, 0x42, 0x40]), // Acknowledge NMI and RTI.
            (0x7ffa, &[0, 0x83]),
        ],
    );
    start_spc(&mut session, &[0xe8, 0xa5, 0xc4, 0xf4, 0xe4, 0xf5, 0xff]);
    session
}

// End-to-end event-viewer verification across both CPUs and all 8 DMA/HDMA channels.
#[allow(clippy::too_many_lines)]
#[test]
fn snes_event_capture_projects_both_cpus_and_all_dma_channels() {
    use top_host_api::{
        AccessKind, AccessPhase, AccessSpace, RuleAction, SnesEventKind as Kind, SnesEventLatch,
        SnesEventTarget,
    };

    let mut session = raster_event_fixture();
    WorkspaceCommand::SnesEvents(true)
        .apply(&mut session)
        .unwrap();
    let rule = session
        .set_rule(Rule {
            source: CPU,
            selector: RuleSelector::Access {
                space: AccessSpace::Architectural(LOGICAL),
                addresses: 0x2126..=0x2126,
                kind: AccessKind::Write,
                lanes: 1,
                phase: AccessPhase::Post,
                value: None,
                status: None,
                action: RuleAction::Stop,
            },
        })
        .unwrap();
    let mut dma_beats = Vec::new();
    let stop = session
        .run_until_observed(Time::snes_master(380_000), &mut |beat| {
            if beat.dma {
                dma_beats.push(beat);
            }
        })
        .unwrap();
    assert!(stop.is_none(), "physical DMA must not trip the CPU watch");
    session.clear_rule(rule).unwrap();
    let view = session.snes_events_view().unwrap();
    assert_eq!(view.fields.len(), 2);
    let first = &view.fields[0];
    assert!(first.complete);
    assert_eq!((first.dots, first.lines), (340, 262));
    let events: Vec<_> = view.fields.iter().flat_map(|field| &field.events).collect();
    for kind in [
        Kind::PpuWrite,
        Kind::CpuIoWrite,
        Kind::ApuPort,
        Kind::Dma,
        Kind::Hdma,
        Kind::NmiAssert,
        Kind::NmiAck,
        Kind::IrqAssert,
        Kind::IrqAck,
        Kind::CounterLatch(SnesEventLatch::Slhv),
        Kind::CounterLatch(SnesEventLatch::Wrio),
    ] {
        assert!(events.iter().any(|event| event.kind == kind), "{kind:?}");
    }
    assert!(events.iter().any(|event| {
        event.kind == Kind::ApuPort
            && event.target.instruction() == Some((SMP, 0x0202))
            && event.access.is_some_and(|access| {
                access.write && access.address == 0xf4 && access.value == 0xa5
            })
    }));
    assert!(events.iter().any(|event| {
        event.kind == Kind::ApuPort
            && event.target.instruction() == Some((CPU, 0x8011))
            && event.access.is_some_and(|access| {
                access.write && access.address == 0x2140 && access.value == 0x5a
            })
    }));
    for (hdma, kind) in [(false, Kind::Dma), (true, Kind::Hdma)] {
        for channel in 0..8 {
            assert!(
                events.iter().any(|event| {
                    event.kind == kind
                        && event
                            .access
                            .is_some_and(|access| access.write && access.address == 0x2126)
                        && event.target
                            == SnesEventTarget::Dma {
                                hdma,
                                channel,
                                registers: dma_beats
                                    .iter()
                                    .find(|beat| {
                                        beat.at == event.at && beat.write && beat.address == 0x2126
                                    })
                                    .and_then(|beat| beat.dma_channel)
                                    .map(|snapshot| snapshot.registers),
                            }
                        && matches!(
                            event.target,
                            SnesEventTarget::Dma {
                                registers: Some(_),
                                ..
                            }
                        )
                        && event.target.instruction().is_none()
                }),
                "{kind:?} channel {channel}"
            );
        }
    }
    assert!(
        dma_beats
            .iter()
            .all(|beat| top_core::snes::logical_access(*beat).is_none())
    );

    WorkspaceCommand::ClearSnesEvents
        .apply(&mut session)
        .unwrap();
    let cleared = session.snes_events_view().unwrap();
    assert!(cleared.fields.is_empty());
    assert_ne!(cleared.epoch, view.epoch);
    assert_eq!(cleared.cut, view.cut);
    assert_eq!(session.snes_events_tracking(), Some(true));
    WorkspaceCommand::SnesEvents(false)
        .apply(&mut session)
        .unwrap();
    assert!(!session.is_observing());
    assert_eq!(session.snes_events_view(), Err(DebugError::Unavailable));
}

#[test]
fn snes_event_capture_preserves_machine_state_and_instruction_trace() {
    let mut plain = raster_event_fixture();
    let mut captured = raster_event_fixture();
    let target = Time::snes_master(380_000);
    assert!(!plain.is_observing());
    captured.set_snes_events(true).unwrap();
    for session in [&mut plain, &mut captured] {
        assert!(session.run_until(target).unwrap().is_none());
    }
    assert_eq!(positional(&plain), positional(&captured));

    for session in [&mut plain, &mut captured] {
        session
            .set_trace_logging(Some(TraceConfig::for_cpus(session.trace_cpus())))
            .unwrap();
        assert!(
            session
                .run_until(Time::snes_master(385_000))
                .unwrap()
                .is_none()
        );
    }
    let trace = plain.trace_log().unwrap();
    assert!(!trace.entries.is_empty());
    assert_eq!(trace.entries, captured.trace_log().unwrap().entries);
    assert_eq!(positional(&plain), positional(&captured));
}

#[test]
fn snes_event_capture_uses_pal_field_parity_and_geometry() {
    let mut progressive = boot_on(Board::Pal3Chip213, &[0xdb], &[]);
    progressive.set_snes_events(true).unwrap();
    assert!(
        progressive
            .run_until(Time::snes_master(3_000))
            .unwrap()
            .is_none()
    );
    let view = progressive.snes_events_view().unwrap();
    let field = &view.fields[0];
    assert_eq!(
        (field.interlace, field.lines, field.dots),
        (false, 312, 340)
    );

    // Enable SETINI.0 before the end of line 0, then halt.
    let mut interlace = boot_on(Board::Pal3Chip213, &[0xa9, 1, 0x8d, 0x33, 0x21, 0xdb], &[]);
    interlace.set_snes_events(true).unwrap();
    assert!(
        interlace
            .run_until(Time::snes_master(900_000))
            .unwrap()
            .is_none()
    );
    let view = interlace.snes_events_view().unwrap();
    let [even, odd, open] = view.fields.as_slice() else {
        panic!("expected two complete fields and an open field");
    };
    assert!(even.complete && even.interlace && !even.odd);
    assert_eq!((even.lines, even.dots), (313, 340));
    assert!(odd.complete && odd.interlace && odd.odd);
    assert_eq!((odd.lines, odd.dots), (312, 341));
    assert!(!open.complete);
}

#[test]
#[allow(clippy::too_many_lines)] // Exercise each register block and both ends of the APU ports.
fn snes_register_and_port_views_read_live_state_without_a_strobe() {
    use top_host_api::{AccessKind, AccessPhase, AccessSpace, RuleAction};

    let mut code = Vec::new();
    for (register, value) in [
        (0x2100, 0x80),
        (0x210d, 0x34),
        (0x210d, 0x02),
        (0x211b, 0x78),
        (0x211b, 0x56),
        (0x2121, 0xf0),
        (0x2122, 0x45),
        (0x2102, 2),
        (0x2103, 0),
        (0x2104, 0x3c),
        (0x2115, 0x80),
        (0x2116, 0x12),
        (0x2117, 0x34),
        (0x2118, 0x77),
        (0x4202, 3),
        (0x4203, 7),
        (0x4204, 31),
        (0x4205, 0),
        (0x4206, 6),
        (0x4207, 0x2c),
        (0x4208, 1),
        (0x4209, 0x45),
        (0x420a, 1),
        (0x4200, 0x30),
        (0x2140, 0x5a),
        (0x2143, 0x66),
    ] {
        store(&mut code, register, value);
    }
    for channel in 0u16..8 {
        for (reg, value) in (0u16..11).zip([
            0x41,
            0x18,
            u8::try_from(channel).unwrap(),
            0x82,
            0,
            0x56,
            0x34,
            0x7e,
            0x78,
            0x56,
            0x83,
        ]) {
            store(&mut code, 0x4300 + channel * 16 + reg, value);
        }
    }
    store(&mut code, 0x420c, 0xff);
    code.push(0xdb);
    let mut session = boot(&code, &[]);
    start_spc(&mut session, &[0x8f, 0xa5, 0xf4, 0xe4, 0xf4, 0x2f, 0xfc]);
    session.set_snes_events(true).unwrap();
    let watch = |address| Rule {
        source: CPU,
        selector: RuleSelector::Access {
            space: AccessSpace::Architectural(LOGICAL),
            addresses: address..=address,
            kind: AccessKind::Write,
            lanes: 1,
            phase: AccessPhase::Post,
            value: None,
            status: None,
            action: RuleAction::Stop,
        },
    };
    let divide = session.set_rule(watch(0x4206)).unwrap();
    assert!(
        session
            .run_until(Time::snes_master(18_000))
            .unwrap()
            .is_some()
    );
    let busy = session.snes_register_view().unwrap().io;
    assert!(busy.dividing);
    assert_eq!(busy.busy_cycles, 16);
    session.clear_rule(divide).unwrap();
    session.set_rule(watch(0x420c)).unwrap();
    assert!(
        session
            .run_until(Time::snes_master(18_000))
            .unwrap()
            .is_some()
    );

    let before = positional(&session);
    let regs = session.snes_register_view().unwrap();
    assert_eq!(regs.ppu.bg_hofs[0], 0x234);
    assert_eq!(regs.ppu.bg_shared, 2);
    assert_eq!(regs.ppu.mode7[0], 0x5678);
    assert_eq!(regs.ppu.mode7_shared, 0x56);
    assert_eq!(regs.ppu.cgram_address, 0xf0);
    assert!(regs.ppu.cgram_high_next);
    assert_eq!(regs.ppu.cgram_latch, 0x45);
    assert_eq!(regs.ppu.oam_address, 5);
    assert_eq!(regs.ppu.oam_latch, 0x3c);
    assert_eq!(regs.ppu.vram_address, 0x3412);
    assert_eq!(regs.ppu.vram_control, 0x80);
    assert_eq!(regs.ppu.last_writes[0x18], Some(0x77));
    assert_eq!((regs.io.wrmpya, regs.io.wrmpyb), (3, Some(7)));
    assert_eq!((regs.io.wrdiv, regs.io.wrdivb), (31, Some(6)));
    assert_eq!(
        (regs.io.rddiv, regs.io.rdmpy, regs.io.busy_cycles),
        (5, 1, 0)
    );
    assert_eq!(
        (regs.io.nmitimen, regs.io.htime, regs.io.vtime),
        (0x30, 0x12c, 0x145)
    );
    for (index, channel) in (0u8..8).zip(regs.dma) {
        assert_eq!(
            &channel.registers[..11],
            &[
                0x41, 0x18, index, 0x82, 0, 0x56, 0x34, 0x7e, 0x78, 0x56, 0x83
            ]
        );
        assert!(channel.hdma_enabled);
        assert!(!channel.mdma_active);
    }

    let audio = session.snes_audio_view().unwrap();
    assert_eq!(audio.cpu_to_smp, [0x5a, 0, 0, 0x66]);
    assert_eq!(audio.smp_to_cpu, [0xa5, 0, 0, 0]);
    assert!(audio.port_events.iter().any(|event| {
        event
            .access
            .is_some_and(|access| access.address == 0x2143 && access.write)
    }));
    assert!(audio.port_events.iter().any(|event| {
        event
            .access
            .is_some_and(|access| access.address == 0xf4 && !access.write)
    }));
    assert_eq!(before, positional(&session));
    session.set_snes_events(false).unwrap();
    assert!(session.snes_audio_view().unwrap().port_events.is_empty());
    assert_eq!(session.snes_register_view().unwrap().io.wrdivb, None);
}

#[test]
fn quiet_spc_capture_is_deterministic_and_busy_cuts_refuse() {
    use top_host_api::{SnesSpcStatus, SnesSpcTags};

    let mut session = boot(&[0xdb], &[]);
    start_spc(
        &mut session,
        &[
            0x8f, 0x30, 0xf1, // IPL/timers off, clear input ports
            0x8f, 0x6c, 0xf2, 0x8f, 0x20, 0xf3, // Echo writes disabled
            0xe4, 0x10, 0x2f, 0xfc, // Self-contained loop
        ],
    );
    session
        .edit_memory(ARAM, 0xffc0, &[0x53, 0x50, 0x43])
        .unwrap();
    let tags = SnesSpcTags {
        song: "Quiet fixture".into(),
        ..SnesSpcTags::default()
    };
    assert!(matches!(
        session.snes_capture_spc(&tags),
        Err(DebugError::RefusedBecause(_))
    ));

    session.set_snes_spc_capture(Some(tags.clone())).unwrap();
    session.run_until(Time::snes_master(30_000)).unwrap();
    assert_eq!(
        session.snes_audio_view().unwrap().spc_status,
        SnesSpcStatus::Captured
    );
    let spc = session.snes_spc_download().unwrap();
    assert_eq!(spc, session.snes_spc_download().unwrap());
    assert_eq!(spc.len(), 66_048);
    assert_eq!(
        &spc[..37],
        b"SNES-SPC700 Sound File Data v0.30\x1a\x1a\x1a\x1e"
    );
    assert_eq!(&spc[0x2e..0x3b], b"Quiet fixture");
    assert_eq!(spc[0x1016c], 0x20);
    assert_eq!(spc[0x1f1], 0);
    assert_eq!(&spc[0x101c0..0x101c3], b"SPC");
    assert_eq!(&spc[0x100 + 0xffc0..0x100 + 0xffc3], b"SPC");

    // A standalone capture is refused when the guest is using APU I/O.
    let mut active = boot(&[0xa9, 5, 0x8d, 0x40, 0x21, 0xdb], &[]);
    active.run_until(Time::snes_master(1000)).unwrap();
    assert!(matches!(
        active.snes_capture_spc(&tags),
        Err(DebugError::RefusedBecause(_))
    ));
}
