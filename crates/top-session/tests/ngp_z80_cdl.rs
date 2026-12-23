// SPDX-License-Identifier: MPL-2.0
//! The Code/Data Logger and the profiler on the sound Z80 (F-NGP-DBG1f), over a
//! project-authored sound program that the main CPU loads into the shared RAM.
#[path = "support/ngp_z80.rs"]
mod z80;

use top_core::Time;
use top_host_api::{
    AccessKind, AddressSpace, CdlConfig, CdlFlags, DebugError, NgpProbeExt, NgpProfileCpu, Probe,
    ProfileCost, ProfileCpu, ProfileLoss, TraceConfig, TraceCpuMask,
};
use top_session::{
    NGP_SHARED_RAM, NGP_SOUND_Z80, NGP_SOUND_Z80_SPACE, NGP_WORK_RAM, NgpDebugSession,
};
use z80::{FAR, Sound, breakpoint, reached, session as fixture, stopped, watch};

const BIOS: AddressSpace = AddressSpace(1);

const START: u32 = 0x0000;
const SUB: u32 = 0x0014;
const SUB_STORE: u32 = 0x0016;
const IDLE: u32 = 0x0010;

const SOUND: Sound = &[
    (0x0000, &[0x31, 0x00, 0x10]), // LD SP,1000h
    (0x0003, &[0x3e, 0x55]),       // LD A,55h
    (0x0005, &[0x32, 0x00, 0x0f]), // LD (0F00h),A
    (0x0008, &[0xcd, 0x14, 0x00]), // CALL 0014h
    (0x000b, &[0x3e, 0x77]),       // LD A,77h
    (0x000d, &[0x32, 0x02, 0x0f]), // LD (0F02h),A
    (0x0010, &[0x18, 0xfe]),       // JR $
    (0x0014, &[0x3e, 0x66]),       // LD A,66h
    (0x0016, &[0x32, 0x01, 0x0f]), // LD (0F01h),A
    (0x0019, &[0xc9]),             // RET
];

/// The first byte of each instruction of the program, and the bytes after it.
const FIRSTS: [u64; 10] = [0x00, 0x03, 0x05, 0x08, 0x0b, 0x0d, 0x10, 0x14, 0x16, 0x19];
const OPERANDS: [u64; 14] = [
    0x01, 0x02, 0x04, 0x06, 0x07, 0x09, 0x0a, 0x0c, 0x0e, 0x0f, 0x11, 0x15, 0x17, 0x18,
];
/// Bytes of the program, which the main CPU writes.
const PROGRAM_BYTES: u64 = 24;

fn cpus(mask: TraceCpuMask) -> CdlConfig {
    CdlConfig { cpus: mask }
}

fn both() -> CdlConfig {
    cpus(TraceCpuMask::TLCS900H.union(TraceCpuMask::Z80))
}

fn flags(session: &NgpDebugSession, offset: u64) -> CdlFlags {
    session.cdl_read(NGP_SHARED_RAM, offset, 1).unwrap()[0]
}

/// The edge at which the Z80 first starts its idle loop.
fn idle_edge() -> u64 {
    let mut session = fixture(SOUND);
    session.set_rule(breakpoint(IDLE)).unwrap();
    stopped(session.run_until(FAR)).cut.edge
}

#[test]
fn the_logger_classifies_the_z80s_code_operands_and_data_in_the_shared_ram() {
    let mut session = fixture(SOUND);
    session.set_cdl_logging(Some(both())).unwrap();
    assert_eq!(session.cdl_config(), Some(both()));
    reached(&session.run_until(FAR));

    let (tlcs, z80) = (CdlFlags::TLCS900H, CdlFlags::Z80);
    for offset in FIRSTS {
        let f = flags(&session, offset);
        assert!(f.contains(CdlFlags::CODE | z80), "{offset:04X}: {f:?}");
        // The main CPU loaded the byte before the Z80 ran it, so it is not modified code.
        assert!(
            f.contains(CdlFlags::DATA_WRITE | tlcs),
            "{offset:04X}: {f:?}"
        );
        assert!(!f.contains(CdlFlags::MODIFIED_CODE), "{offset:04X}: {f:?}");
    }
    for offset in OPERANDS {
        let f = flags(&session, offset);
        assert!(f.contains(CdlFlags::OPERAND | z80), "{offset:04X}: {f:?}");
        assert!(!f.contains(CdlFlags::CODE), "{offset:04X}: {f:?}");
    }
    // An opcode or operand fetched by the Z80 is code. It is not a data read.
    for offset in FIRSTS.into_iter().chain(OPERANDS) {
        let f = flags(&session, offset);
        assert!(
            !f.contains(CdlFlags::DATA_READ),
            "{offset:04X} is code, not data: {f:?}"
        );
    }
    // The three stores, then the call's frame, which the return pops.
    for offset in [0xf00, 0xf01, 0xf02] {
        assert_eq!(
            flags(&session, offset),
            CdlFlags::DATA_WRITE | z80,
            "{offset:04X}"
        );
    }
    for offset in [0xffe, 0xfff] {
        assert_eq!(
            flags(&session, offset),
            CdlFlags::DATA_WRITE | CdlFlags::DATA_READ | z80,
            "{offset:04X}"
        );
    }
    // Nothing else of the shared RAM was touched.
    assert_eq!(flags(&session, 0x20), CdlFlags::NONE);
    assert_eq!(flags(&session, 0x800), CdlFlags::NONE);

    let summary = session.cdl_summary().unwrap();
    assert_eq!(summary.config, Some(both()));
    assert_eq!(summary.ram_code_writes, 0);
    let shared = summary
        .spaces
        .iter()
        .find(|s| s.space == NGP_SHARED_RAM)
        .unwrap();
    assert_eq!(shared.total_bytes, 0x1000);
    assert_eq!(shared.code_bytes, FIRSTS.len() as u64);
    assert_eq!(shared.operand_bytes, OPERANDS.len() as u64);
    assert_eq!(shared.data_read_bytes, 2);
    assert_eq!(shared.data_write_bytes, PROGRAM_BYTES + 3 + 2);
    assert_eq!(shared.modified_code_bytes, 0);
    // The region is the one the main CPU reads at `$7000`, and a peek reads it too.
    assert_eq!(session.memory_len(NGP_SHARED_RAM), Some(0x1000));
    let mut out = [0];
    session.peek(NGP_SHARED_RAM, 0, &mut out).unwrap();
    assert_eq!(out[0], 0x31);
}

#[test]
fn a_logger_records_the_cpus_it_names_and_a_new_selection_starts_over() {
    // The Z80 alone leaves the main CPU's loads and its own code in separate worlds.
    let mut session = fixture(SOUND);
    let z80_only = cpus(TraceCpuMask::Z80);
    session.set_cdl_logging(Some(z80_only)).unwrap();
    reached(&session.run_until(FAR));
    assert_eq!(flags(&session, 0), CdlFlags::CODE | CdlFlags::Z80);
    assert_eq!(
        session.cdl_read(BIOS, 0, 1).unwrap()[0],
        CdlFlags::NONE,
        "the main CPU's code is not recorded"
    );
    assert_eq!(
        session.cdl_read(NGP_WORK_RAM, 0, 1).unwrap()[0],
        CdlFlags::NONE
    );

    // The main CPU alone sees the shared RAM it loaded and nothing the Z80 did.
    let mut session = fixture(SOUND);
    session
        .set_cdl_logging(Some(cpus(TraceCpuMask::TLCS900H)))
        .unwrap();
    reached(&session.run_until(FAR));
    assert_eq!(
        flags(&session, 0),
        CdlFlags::DATA_WRITE | CdlFlags::TLCS900H
    );
    assert_eq!(flags(&session, 0xf00), CdlFlags::NONE);

    // The same selection changes nothing. Another one drops the flags and the epoch moves.
    let epoch = session.cdl_summary().unwrap().epoch;
    session
        .set_cdl_logging(Some(cpus(TraceCpuMask::TLCS900H)))
        .unwrap();
    assert_eq!(session.cdl_summary().unwrap().epoch, epoch);
    assert_ne!(flags(&session, 0), CdlFlags::NONE);
    session.set_cdl_logging(Some(both())).unwrap();
    assert_eq!(session.cdl_summary().unwrap().epoch, epoch + 1);
    assert_eq!(flags(&session, 0), CdlFlags::NONE);
    assert_eq!(session.cdl_config(), Some(both()));

    // Only the Pocket's CPUs can be logged.
    for bad in [
        CdlConfig::default(),
        cpus(TraceCpuMask::NONE),
        cpus(TraceCpuMask::M68K),
        cpus(TraceCpuMask::Z80.union(TraceCpuMask::M68K)),
    ] {
        assert_eq!(
            session.set_cdl_logging(Some(bad)),
            Err(DebugError::InvalidTarget),
            "{bad:?}"
        );
    }
    assert_eq!(session.cdl_config(), Some(both()));
}

#[test]
fn stopping_and_resuming_log_what_a_straight_run_logs() {
    let mut straight = fixture(SOUND);
    let mut stopping = fixture(SOUND);
    straight.set_cdl_logging(Some(both())).unwrap();
    stopping.set_cdl_logging(Some(both())).unwrap();
    stopping.set_rule(breakpoint(SUB)).unwrap();
    stopping
        .set_rule(watch(
            NGP_SOUND_Z80_SPACE,
            0xf01,
            0xf01,
            AccessKind::Write,
            None,
        ))
        .unwrap();
    reached(&straight.run_until(FAR));
    // The breakpoint stops first, then the store inside the routine, then the run ends.
    assert_eq!(
        stopped(stopping.run_until(FAR)).stops[0]
            .location
            .as_ref()
            .unwrap()
            .pc,
        SUB
    );
    assert_eq!(
        stopped(stopping.run_until(FAR)).stops[0]
            .location
            .as_ref()
            .unwrap()
            .pc,
        SUB_STORE
    );
    reached(&stopping.run_until(FAR));
    for space in [NGP_SHARED_RAM, NGP_WORK_RAM] {
        let len = usize::try_from(stopping.memory_len(space).unwrap()).unwrap();
        assert_eq!(
            stopping.cdl_read(space, 0, len).unwrap(),
            straight.cdl_read(space, 0, len).unwrap()
        );
    }
    assert_eq!(
        stopping.cdl_summary().unwrap(),
        straight.cdl_summary().unwrap()
    );
}

#[test]
fn the_z80_profile_costs_each_instruction_from_its_start_to_the_next_start() {
    let end = Time::ngp(idle_edge() + 3000);
    let mut session = fixture(SOUND);
    session
        .set_trace_logging(Some(TraceConfig::for_cpus(TraceCpuMask::Z80)))
        .unwrap();
    session.set_ngp_profiler(true).unwrap();
    reached(&session.run_until(end));

    let trace = session.trace_log().unwrap().entries;
    assert!(trace.iter().all(|e| e.source == NGP_SOUND_Z80));
    assert!(trace.len() > 12, "{} entries", trace.len());
    let view = session.ngp_profiler_view().unwrap();
    let cpu = view.cpu(NgpProfileCpu::Z80);
    assert_eq!(cpu, &view.z80);

    // The trace stamps each instruction with the edge it starts at, so the cost of an
    // instruction is the distance to the next stamp. The loop runs many times and is
    // checked in total below.
    for pair in trace.windows(2) {
        if pair[0].pc == IDLE {
            continue;
        }
        let row = cpu
            .pcs
            .iter()
            .find(|row| row.address.pc == pair[0].pc)
            .unwrap_or_else(|| panic!("no row for {:04X}", pair[0].pc));
        assert_eq!(
            row.cost,
            ProfileCost {
                executions: 1,
                ticks: pair[1].cut.edge - pair[0].cut.edge
            },
            "{:04X}",
            pair[0].pc
        );
    }
    // Every instruction but the one in flight at the end of the run is counted.
    let completed = trace.len() as u64 - 1;
    assert_eq!(cpu.total.executions, completed);
    assert_eq!(
        cpu.pcs.iter().map(|row| row.cost.executions).sum::<u64>(),
        completed
    );
    let looped: Vec<_> = trace.windows(2).filter(|p| p[0].pc == IDLE).collect();
    let row = cpu.pcs.iter().find(|row| row.address.pc == IDLE).unwrap();
    assert_eq!(row.cost.executions, looped.len() as u64);
    assert_eq!(
        row.cost.ticks,
        looped
            .iter()
            .map(|p| p[1].cut.edge - p[0].cut.edge)
            .sum::<u64>()
    );

    // The call opens a frame for the routine, and its return closes it. What runs outside
    // belongs to the root, which no call entered, so it is approximate.
    let routine = cpu
        .functions
        .iter()
        .find(|f| f.entry.pc == SUB)
        .expect("the routine");
    assert_eq!(routine.entries, 1);
    assert_eq!(routine.self_cost.executions, 3);
    assert_eq!(routine.inclusive_cost, routine.self_cost);
    assert_eq!(routine.approximate_self, ProfileCost::default());
    let root = cpu
        .functions
        .iter()
        .find(|f| f.entry.pc == START)
        .expect("the root");
    assert_eq!(root.entries, 0);
    assert_eq!(root.inclusive_cost, cpu.total);
    assert_eq!(root.approximate_self, root.self_cost);
    assert_eq!(
        root.self_cost.executions + routine.self_cost.executions,
        cpu.total.executions
    );
    assert_eq!(
        root.self_cost.ticks + routine.self_cost.ticks,
        cpu.total.ticks
    );
    assert_eq!(cpu.loss, ProfileLoss::default());
    assert_eq!(view.gaps, 0);

    // The main CPU is profiled beside it, with its own totals.
    assert!(view.tlcs900h.total.executions > 0);
    assert_eq!(view.cpu(NgpProfileCpu::Tlcs900h), &view.tlcs900h);
}

#[test]
fn stopping_and_resuming_profile_what_a_straight_run_profiles() {
    let end = Time::ngp(idle_edge() + 3000);
    let mut straight = fixture(SOUND);
    let mut stopping = fixture(SOUND);
    straight.set_ngp_profiler(true).unwrap();
    stopping.set_ngp_profiler(true).unwrap();
    stopping.set_rule(breakpoint(SUB)).unwrap();
    stopping
        .set_rule(watch(
            NGP_SOUND_Z80_SPACE,
            0xf01,
            0xf01,
            AccessKind::Write,
            None,
        ))
        .unwrap();
    reached(&straight.run_until(end));
    stopped(stopping.run_until(end));
    stopped(stopping.run_until(end));
    reached(&stopping.run_until(end));
    assert_eq!(
        stopping.ngp_profiler_view().unwrap(),
        straight.ngp_profiler_view().unwrap()
    );
    assert!(straight.ngp_profiler_view().unwrap().z80.total.executions > 10);
}

#[test]
fn the_profiler_clears_and_switches_off_for_both_cpus() {
    let mut session = fixture(SOUND);
    assert_eq!(session.ngp_profiler_enabled(), Some(false));
    assert_eq!(
        session.ngp_profiler_view().map(|_| ()),
        Err(DebugError::Unavailable)
    );
    assert_eq!(session.clear_ngp_profiler(), Err(DebugError::Unavailable));
    session.set_ngp_profiler(true).unwrap();
    reached(&session.run_until(Time::ngp(idle_edge() + 500)));
    let view = session.ngp_profiler_view().unwrap();
    assert!(view.z80.total.executions > 0 && view.tlcs900h.total.executions > 0);

    session.clear_ngp_profiler().unwrap();
    let cleared = session.ngp_profiler_view().unwrap();
    assert_eq!(cleared.epoch, view.epoch + 1);
    assert_eq!(cleared.z80, ProfileCpu::default());
    assert_eq!(cleared.tlcs900h, ProfileCpu::default());
    // The Z80 is mid-instruction, so what follows is measured from its next start.
    reached(&session.run_until(Time::ngp(idle_edge() + 1500)));
    assert!(session.ngp_profiler_view().unwrap().z80.total.executions > 0);

    session.set_ngp_profiler(false).unwrap();
    assert_eq!(session.ngp_profiler_enabled(), Some(false));
    assert_eq!(
        session.ngp_profiler_view().map(|_| ()),
        Err(DebugError::Unavailable)
    );
}
