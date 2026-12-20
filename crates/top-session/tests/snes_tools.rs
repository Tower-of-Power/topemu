// SPDX-License-Identifier: MPL-2.0
//! Synthetic integration fixtures for the native SNES debugger tools.

use core::num::NonZeroU64;
use top_core::{
    System, Time,
    snes::{
        Board, DebugRequest, Snes, StopOutcome, board::PowerOnPolicy, cart::Mapper,
        witness::BusSource,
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
    let mut image = vec![0; 0x8000];
    image[..program.len()].copy_from_slice(program);
    image[0x7ffc..0x7ffe].copy_from_slice(&0x8000u16.to_le_bytes());
    for &(offset, bytes) in data {
        image[offset..offset + bytes.len()].copy_from_slice(bytes);
    }
    SnesDebugSession::new(
        System::<Snes>::snes_boot(
            Board::default(),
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
        session.edit_memory(space, 0x20, &[0x34, 0x12]).unwrap();
        assert_eq!(peek(&session, space, 0x20), [0x34, 0x12]);
        session.undo_mutation().unwrap();
        assert_eq!(peek(&session, space, 0x20), [0, 0]);
        session.redo_mutation().unwrap();
        assert_eq!(peek(&session, space, 0x20), [0x34, 0x12]);

        let request = MemorySearchRequest {
            space,
            address: 0x20,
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
            0x20
        );
        assert_eq!(
            session.freeze_memory_search_result(&first.revision, 0x20),
            Err(DebugError::Unavailable)
        );
        let epoch = session.system().snes_debug_epoch();
        let _ = session
            .freeze_memory_search_result(&current.revision, 0x20)
            .unwrap();
        assert_eq!(session.system().snes_debug_epoch(), epoch);
    }
    assert_eq!(
        session.add_freeze(LOGICAL, 0x20, 2),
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
        session.edit_memory(space, 0x20, &[0x78, 0x56]).unwrap();
    }
    assert!(
        session
            .run_until(Time::snes_master(2_100))
            .unwrap()
            .is_none()
    );
    assert_eq!(peek(&session, WRAM, 0x20), [0x78, 0x56]);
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
        assert_eq!(peek(&session, space, 0x20), [0x34, 0x12]);
    }
    session.undo_mutation().unwrap();
    for space in SPACES {
        assert_eq!(peek(&session, space, 0x20), [0x78, 0x56]);
    }
    session.redo_mutation().unwrap();
    for space in SPACES {
        assert_eq!(peek(&session, space, 0x20), [0x34, 0x12]);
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
