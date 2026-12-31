// SPDX-License-Identifier: MPL-2.0
//! Exercise the same SH-2 rules on a cartridge and the Exact 32X CD driver.
use std::num::NonZeroU64;
use top_core::{CD_BIOS_LEN, CdBios, CdBiosStatus, CdModel, CdRegion, S32xCdFirmware};
use top_host_api::{
    AccessKind, AccessPhase, AccessSpace, AddressSpace, AudioSink, CoreSession, DebugError, Effect,
    EffectSink, ExecutionPhase, FrameOutputs, PcmBatch, Rule, RuleAction, RuleSelector, RunControl,
    RunOutcome, SourceId, StepUnit, StopDetail, StopReason, Time, TraceConfig, TraceCpuMask,
    TraceLogView, VideoOut,
};
use top_session::{
    Format, M68K, M68K_SPACE, MdSettings, S32xFirmware, SH_MASTER, SH_MASTER_SPACE, SH_SLAVE,
    SH_SLAVE_SPACE, SUB_68K, X32CD_PROFILE_KEY, Z80, Z80_SPACE,
};

#[path = "support/mars_cartridge.rs"]
mod fixture;
#[path = "support/mars_stops.rs"]
mod stops;

struct Discard;
impl AudioSink for Discard {
    fn push(&mut self, _: PcmBatch<'_>) {}
}
impl EffectSink for Discard {
    fn stage(&mut self, _: Effect) {}
}

fn run(session: &mut dyn CoreSession) -> RunOutcome {
    run_phase(session, ExecutionPhase::Retained)
}

fn run_phase(session: &mut dyn CoreSession, phase: ExecutionPhase) -> RunOutcome {
    session.run_frame(
        RunControl {
            video: true,
            audio: false,
            audio_never_needed: false,
            phase,
        },
        &mut FrameOutputs {
            video: VideoOut::None,
            audio: &mut Discard,
            effects: &mut Discard,
        },
    )
}

const VALUE: u32 = 0x1234_005a;

// Each CPU has its own two longs. Warm the cached line before entering the
// loop. A byte read on that line must report just the byte, even on 32X CD
// where a line fill would instead report longword bus transfers.
fn firmware() -> S32xFirmware {
    let mut adapter = fixture::firmware();
    for (rom, offset) in [
        (&mut adapter.master[..], 0x1000_u32),
        (&mut adapter.slave[..], 0x2000),
    ] {
        rom[..4].copy_from_slice(&16_u32.to_be_bytes());
        rom[8..16].copy_from_slice(&[0, 0, 0, 16, 6, 3, 0xff, 0]);
        let code = [
            0x910e_u16, 0xe011, 0x2100, // $10 enable and purge the cache via CCR
            0xd107, 0xd307, // $16 load R1 and R3 from $34 and $38
            0x6212, 0xd407, // $1a warm @R1 and load R4 from $3c
            0x2142, 0x8413, // $1e MOV.L R4,@R1; MOV.B @(3,R1),R0
            0x2342, 0x6232, // $22 MOV.L R4,@R3; MOV.L @R3,R2
            0xaffa, 0x0009, // $26 BRA $1e; NOP
        ];
        for (pair, word) in rom[16..].chunks_exact_mut(2).zip(code) {
            pair.copy_from_slice(&word.to_be_bytes());
        }
        rom[0x30..0x32].copy_from_slice(&0xfe92_u16.to_be_bytes());
        rom[0x34..0x38].copy_from_slice(&(0x0600_0000 + offset).to_be_bytes());
        rom[0x38..0x3c].copy_from_slice(&(0x2600_0010 + offset).to_be_bytes());
        rom[0x3c..0x40].copy_from_slice(&VALUE.to_be_bytes());
    }
    adapter
}

fn check_listing(session: &mut dyn CoreSession) {
    let probe = session.probe().unwrap();
    for (source, pool) in [
        (SH_MASTER, "0x00000034 = 0x06001000"),
        (SH_SLAVE, "0x00000034 = 0x06002000"),
    ] {
        let lines = probe.listing(source, 0x10, 4).unwrap();
        assert_eq!(lines[0].text, "mov.w @(28,pc),r1");
        assert_eq!(lines[0].target, Some(("0x00000030 = 0xfffffe92".into(), 0)));
        assert_eq!(lines[3].text, "mov.l @(28,pc),r1");
        assert_eq!(lines[3].target, Some((pool.into(), 0)));
        assert_eq!(
            probe.disassemble(source, 0x16, &lines[3].bytes).as_ref(),
            Some(&lines[3].text)
        );
        assert_eq!(
            probe.peek(AddressSpace(source.0), 0x2000_4012, &mut [0; 2]),
            Err(DebugError::Unavailable)
        );
    }
}

/// The selection bits of the named sources, found through the CPU list.
fn trace_mask(probe: &dyn top_host_api::Probe, sources: &[SourceId]) -> TraceCpuMask {
    let choices = probe.trace_cpu_choices();
    sources.iter().fold(TraceCpuMask::NONE, |mask, &source| {
        let cpu = probe.cpus().iter().find(|cpu| cpu.source == source);
        let name = cpu.unwrap().name;
        mask | choices.iter().find(|choice| choice.1 == name).unwrap().0
    })
}

/// Trace every source of a board, then parts of them, and step through the
/// same fields. Each run must leave the machine where the untraced one does.
fn check_sources<S: CoreSession, D: PartialEq + std::fmt::Debug>(
    load: impl Fn() -> S,
    state: impl Fn(&mut S) -> D,
    all: &[SourceId],
    parts: &[&[SourceId]],
) -> TraceLogView {
    let start = |sources: &[SourceId]| {
        let mut session = load();
        let probe = session.probe().unwrap();
        assert_eq!(probe.trace_cpus(), trace_mask(probe, all));
        assert_eq!(probe.trace_cpu_choices().len(), all.len());
        if !sources.is_empty() {
            let config = TraceConfig {
                capacity: top_host_api::MAX_TRACE_CAPACITY,
                ..TraceConfig::for_cpus(trace_mask(probe, sources))
            };
            probe.set_trace_logging(Some(config)).unwrap();
        }
        assert_eq!(run(&mut session), RunOutcome::FrameDone);
        session
    };
    let mut plain = start(&[]);
    assert_eq!(run(&mut plain), RunOutcome::FrameDone);
    let plain = state(&mut plain);

    let mut traced = start(all);
    assert_eq!(run(&mut traced), RunOutcome::FrameDone);
    assert_eq!(state(&mut traced), plain);
    let probe = traced.probe().unwrap();
    let full = probe.trace_log().unwrap();
    for pair in full.entries.windows(2) {
        assert!(pair[0].cut.edge <= pair[1].cut.edge, "{pair:?}");
        assert_eq!(pair[0].seq + 1, pair[1].seq);
    }
    // Every CPU is in its final loop by now, so storage still has the code.
    let mut sites = std::collections::BTreeMap::new();
    for entry in &full.entries {
        let bytes = entry.instruction_bytes().to_vec();
        let first = sites.entry((entry.source.0, entry.pc)).or_insert_with(|| {
            let lines = probe.listing(entry.source, entry.pc, 1).unwrap();
            let line = lines.first().unwrap_or_else(|| panic!("{entry:?}"));
            assert_eq!(probe.disassemble_trace(entry).as_ref(), Some(&line.text));
            line.bytes.clone()
        });
        assert_eq!(bytes, *first, "{entry:?}");
    }
    for source in all {
        assert!(sites.keys().any(|site| site.0 == source.0), "{source:?}");
    }

    let rows = |log: &TraceLogView, sources: &[SourceId]| {
        log.entries
            .iter()
            .filter(|entry| sources.contains(&entry.source))
            .map(|entry| (entry.cut, entry.source, entry.pc, entry.bytes, entry.len))
            .collect::<Vec<_>>()
    };
    for &sources in parts {
        let mut session = start(sources);
        assert_eq!(run(&mut session), RunOutcome::FrameDone);
        assert_eq!(state(&mut session), plain, "{sources:?}");
        let probe = session.probe().unwrap();
        let log = probe.trace_log().unwrap();
        let kept = rows(&log, sources);
        assert_eq!(kept.len(), log.entries.len(), "{sources:?}");
        // The smaller selection reaches further back in the same history.
        let same = rows(&full, sources);
        assert!(!same.is_empty() && kept.ends_with(&same), "{sources:?}");
        let sh2 = sources.contains(&SH_MASTER) || sources.contains(&SH_SLAVE);
        assert_eq!(probe.md_ext().unwrap().md_sh2_trace().is_ok(), sh2);
    }

    // Each stop discards a discovery pass and a tie pass, then resumes.
    let mut stepped = start(all);
    for &source in all {
        let unit = StepUnit::Instruction { master: source };
        stepped.probe().unwrap().step(unit).unwrap();
        let RunOutcome::Stopped(reason) = run(&mut stepped) else {
            panic!("{source:?} did not step");
        };
        assert_eq!(reason.stops[0].source, source);
        let log = stepped.probe().unwrap().trace_log().unwrap();
        assert!(log.entries.last().unwrap().cut.edge <= reason.cut.edge);
    }
    assert_eq!(run(&mut stepped), RunOutcome::FrameDone);
    assert_eq!(state(&mut stepped), plain);
    let log = stepped.probe().unwrap().trace_log().unwrap();
    assert_eq!(log.total_recorded, full.total_recorded);
    assert!(log.entries == full.entries, "the stops changed the trace");
    full
}

fn check_four_sources<const PEER: bool>(load: impl Fn() -> Cartridge<PEER>) {
    let log = check_sources(
        load,
        |session| {
            (
                session.cut(),
                session.state_hash().unwrap(),
                session.digests(),
            )
        },
        &[SH_MASTER, SH_SLAVE, M68K, Z80],
        &[&[M68K], &[Z80, SH_SLAVE], &[M68K, Z80]],
    );
    // At one tick, rows follow the master numbers.
    for pair in log.entries.windows(2) {
        let [a, b] = [&pair[0], &pair[1]].map(|entry| (entry.cut.edge, entry.source.0));
        assert!(a < b, "{pair:?}");
    }
}

#[test]
fn serial_cartridge_traces_four_sources_in_time_order() {
    let cart = stops::cartridge();
    check_four_sources(|| stops::serial(&cart, stops::firmware()));
}

#[test]
fn peer_cartridge_traces_four_sources_in_time_order() {
    let cart = stops::cartridge();
    check_four_sources(|| {
        MdSettings::default()
            .load_s32x_profile::<true>(
                &cart,
                Format::Raw,
                Box::default(),
                stops::firmware(),
                NonZeroU64::MIN,
                None,
            )
            .unwrap()
    });
}

#[test]
fn exact_cd_traces_five_sources_in_time_order() {
    let main = [
        0x33fc_u16, 1, 0xa1, 0x5100, // Enable MARS.
        0x33fc, 3, 0xa1, 0x5100, // Release both SH-2s.
        0x33fc, 0x100, 0xa1, 0x1100, // Request the Z80 bus.
        0x33fc, 0x100, 0xa1, 0x1200, // Release the Z80 reset.
        0x13fc, 0x18, 0xa0, 0, 0x13fc, 0xfe, 0xa0, 1, // Z80: JR back.
        0x33fc, 0, 0xa1, 0x1100, // Release the Z80 bus.
        0x13fc, 2, 0xa1, 0x2001, // Request the Sub bus.
        0x23fc, 7, 0xfff0, 2, 0, // Sub reset stack.
        0x23fc, 0, 8, 2, 4, // Sub reset PC.
        0x23fc, 0x0640, 1, 2, 8, // ADDI.W #1,D0
        0x33fc, 0x60fa, 2, 12, // BRA back.
        0x13fc, 1, 0xa1, 0x2001, // Release the Sub CPU.
        0x5280, 0x60fc, // ADDQ.L #1,D0; BRA back.
    ];
    check_sources(
        || exact_cd(&main),
        |session| {
            (
                session.cut(),
                session.x32cd_state_hash().unwrap(),
                session.digests(),
            )
        },
        &[M68K, Z80, SH_MASTER, SH_SLAVE, SUB_68K],
        &[&[SUB_68K], &[M68K, Z80, SUB_68K], &[SH_MASTER, SUB_68K]],
    );
}

fn check_trace(session: &mut dyn CoreSession) {
    use top_host_api::observe::{CycleKind, Sh2TraceKind};
    let probe = session.probe().unwrap();
    let cpus = trace_mask(probe, &[SH_MASTER, SH_SLAVE]);
    probe
        .set_trace_logging(Some(TraceConfig {
            capacity: 32,
            ..TraceConfig::for_cpus(cpus)
        }))
        .unwrap();
    assert_eq!(run(session), RunOutcome::FrameDone);
    let probe = session.probe().unwrap();
    let log = probe.trace_log().unwrap();
    assert_eq!(log.entries.len(), 32);
    assert!(log.dropped > 0);
    assert_eq!(log.total_recorded, log.dropped + 32);
    for source in [SH_MASTER, SH_SLAVE] {
        assert!(log.entries.iter().any(|entry| entry.source == source));
    }
    for pair in log.entries.windows(2) {
        assert!(pair[0].cut.edge <= pair[1].cut.edge);
        assert_eq!(pair[0].seq + 1, pair[1].seq);
    }
    for entry in &log.entries {
        assert!(matches!(entry.source, SH_MASTER | SH_SLAVE));
        assert!((0x1e..=0x28).contains(&entry.pc));
        assert_eq!(entry.instruction_bytes().len(), 2);
    }
    let journal = probe.md_ext().unwrap().md_sh2_trace().unwrap();
    assert_eq!(journal.events.len(), 32);
    assert!(journal.dropped > 0);
    assert!(journal.events.iter().any(|e| e.pc == 0x20
        && matches!(
            e.kind,
            Sh2TraceKind::Operand {
                address: 0x0600_1003 | 0x0600_2003,
                kind: CycleKind::Read,
                data: 0x5a,
                ..
            }
        )));
    probe.set_trace_logging(None).unwrap();
    assert!(matches!(
        probe.md_ext().unwrap().md_sh2_trace(),
        Err(DebugError::Unavailable)
    ));
}

fn check_watches(session: &mut dyn CoreSession) -> Time {
    for (source, space, offset) in [
        (SH_MASTER, SH_MASTER_SPACE, 0x1000_u64),
        (SH_SLAVE, SH_SLAVE_SPACE, 0x2000),
    ] {
        for base in [0x0600_0000 + offset, 0x2600_0010 + offset] {
            for kind in [AccessKind::Write, AccessKind::Read] {
                check_access(session, source, space, base, kind);
            }
        }
    }
    let probe = session.probe().unwrap();
    assert!(!probe.armed());
    probe.pause().unwrap()
}

fn check_access(
    session: &mut dyn CoreSession,
    source: SourceId,
    space: AddressSpace,
    base: u64,
    kind: AccessKind,
) {
    let space = AccessSpace::Architectural(space);
    let watch = |addresses, lanes, value| Rule {
        source,
        selector: RuleSelector::Access {
            space,
            addresses,
            kind,
            lanes,
            phase: AccessPhase::Post,
            value: Some(value),
            status: None,
            action: RuleAction::Stop,
        },
    };
    // Only the last lane is selected. Longword filters compare all four bytes.
    let byte = kind == AccessKind::Read && base < 0x2000_0000;
    let value = if byte { 0x5a } else { u64::from(VALUE) };
    let probe = session.probe().unwrap();
    let range = base + 2..=base + 3;
    let hit = probe.set_rule(watch(range.clone(), 1, value)).unwrap();
    let wrong_value = probe.set_rule(watch(range.clone(), 1, value ^ 1)).unwrap();
    let wrong_lane = probe.set_rule(watch(range, 8, value)).unwrap();
    let outside = probe
        .set_rule(watch(base + 4..=base + 7, 0xf, value))
        .unwrap();
    let RunOutcome::Stopped(reason) = run(session) else {
        panic!("no {kind:?} stop for {source:?} at {base:#x}");
    };
    assert_eq!(reason.stops.len(), 1, "{reason:?}");
    let stop = &reason.stops[0];
    assert_eq!((stop.source, stop.rule_id), (source, hit));
    assert_eq!(
        stop.detail,
        StopDetail::Access {
            space,
            address: if byte { base + 3 } else { base },
            kind,
            lanes: if byte { 1 } else { 0xf },
            phase: AccessPhase::Post,
            value: Some(value),
            status: None,
        }
    );
    for id in [hit, wrong_value, wrong_lane, outside] {
        session.probe().unwrap().clear_rule(id).unwrap();
    }
}

fn check_cartridge_cpus(probe: &mut dyn top_host_api::Probe) {
    let cpus = probe
        .cpus()
        .iter()
        .map(|cpu| (cpu.source, cpu.space, cpu.name))
        .collect::<Vec<_>>();
    assert_eq!(
        cpus,
        [
            (SourceId(3), AddressSpace(3), "SH-2 master"),
            (SourceId(4), AddressSpace(4), "SH-2 slave"),
            (SourceId(1), AddressSpace(0), "Main 68000"),
            (SourceId(2), AddressSpace(1), "Z80"),
        ]
    );
    let sources = [SH_MASTER, SH_SLAVE, M68K, Z80];
    let before = sources.map(|cpu| probe.registers(cpu).unwrap());
    for (i, (source, space, _)) in cpus.into_iter().enumerate() {
        let regs = &before[i];
        assert_eq!(regs[0].name, ["R0", "R0", "D0", "A"][i]);
        let loc = probe.location(source).unwrap();
        assert!(loc.complete);
        let line = &probe.listing(source, loc.pc, 1).unwrap()[0];
        assert_eq!(line.bytes, loc.bytes);
        assert_eq!(
            probe.disassemble(source, loc.pc, &line.bytes).as_ref(),
            Some(&line.text)
        );
        let mut bytes = vec![0; line.bytes.len()];
        probe.peek(space, u64::from(loc.pc), &mut bytes).unwrap();
        assert_eq!(bytes, line.bytes);
    }
    // The master SH-2 stays the first choice, as it is the default CPU.
    assert_eq!(
        probe
            .trace_cpu_choices()
            .iter()
            .map(|choice| choice.1)
            .collect::<Vec<_>>(),
        ["SH-2 master", "SH-2 slave", "Main 68000", "Z80"]
    );
    assert_eq!(probe.ram_write_watch(M68K), Some((0..=0xff_ffff, 3)));
    assert_eq!(probe.ram_write_watch(Z80), Some((0..=0xffff, 1)));
    for source in [SourceId(0), SourceId(5), top_session::SUB_68K] {
        assert_eq!(probe.ram_write_watch(source), None);
        assert_eq!(
            probe.step(StepUnit::Instruction { master: source }),
            Err(DebugError::Unsupported)
        );
        assert_eq!(
            probe.set_rule(pc_rule(source, 0)),
            Err(DebugError::Unsupported)
        );
        assert_eq!(probe.registers(source), Err(DebugError::Unsupported));
        assert_eq!(probe.location(source), Err(DebugError::Unsupported));
        assert_eq!(probe.listing(source, 0, 1), Err(DebugError::Unsupported));
        assert_eq!(probe.disassemble(source, 0, &[0; 4]), None);
    }
    assert_eq!(
        probe.peek(AddressSpace(2), 0, &mut [0]),
        Err(DebugError::Unsupported)
    );
    assert_eq!(sources.map(|cpu| probe.registers(cpu).unwrap()), before);
}

fn check_cartridge_mapping(probe: &dyn top_host_api::Probe) {
    let read = |space, address| {
        let mut bytes = [0; 2];
        probe.peek(space, address, &mut bytes).unwrap();
        bytes
    };
    // ADEN has moved the cartridge away from zero and exposed the overlay.
    assert_eq!(read(M68K_SPACE, 0x72), [0, 0]);
    assert_eq!(read(M68K_SPACE, 0x70), [0, 0xff]);
    assert_eq!(read(M68K_SPACE, 0x88_0200), [0x33, 0xfc]);
    assert_eq!(read(M68K_SPACE, 0x88_0202), [0x33, 0xfc]);
    assert_eq!(read(M68K_SPACE, 0xff_0000), [0x33, 0xfc]);
    assert_eq!(read(M68K_SPACE, 0xff_0002), [0, 1]);
    assert_eq!(read(Z80_SPACE, 0), [0; 2]);
    assert_eq!(read(SH_MASTER_SPACE, 8), [0xe0, 0x11]);
    assert_eq!(read(SH_SLAVE_SPACE, 8), [0xe0, 0x22]);
    assert_eq!(probe.listing(M68K, 0xff_0000, 2).unwrap()[1].pc, 0xff_0008);
    assert_eq!(probe.listing(Z80, 0, 2).unwrap()[1].pc, 1);
    for (space, addr) in [
        (M68K_SPACE, 0xff), // overlay into floating cartridge
        (M68K_SPACE, 0xa1_5100),
        (M68K_SPACE, 0xc0_0000),
        (M68K_SPACE, 0xff_ffff),
        (Z80_SPACE, 0x3fff), // RAM into YM port
        (Z80_SPACE, 0xffff),
    ] {
        let mut out = [0xaa; 2];
        assert_eq!(
            probe.peek(space, addr, &mut out),
            Err(DebugError::Unavailable)
        );
        assert_eq!(out, [0xaa; 2]);
    }
}

type Cartridge<const PEER: bool> =
    top_session::NativeSession<top_core::S32xProfile<false, true, PEER>>;

fn check_cartridge_replay<const PEER: bool>(
    mut session: Cartridge<PEER>,
    mut plain: Cartridge<PEER>,
) {
    let probe = session.probe().unwrap();
    assert_eq!(
        probe.listing(M68K, 0x200, 1).unwrap()[0].bytes[..2],
        [0x33, 0xfc]
    );
    let rule = probe
        .set_rule(Rule {
            source: SH_MASTER,
            selector: RuleSelector::Instruction { pc: 10 },
        })
        .unwrap();
    let RunOutcome::Stopped(reason) = run(&mut session) else {
        panic!("master SH-2 missed the breakpoint, PEER={PEER}");
    };
    assert_eq!(reason.stops.len(), 1, "PEER={PEER}, {reason:?}");
    assert_eq!(reason.stops[0].source, SH_MASTER);
    assert_eq!(reason.stops[0].rule_id, rule);
    assert_eq!(reason.stops[0].detail, StopDetail::Instruction { pc: 10 });
    let hash = session.state_hash().unwrap();
    let probe = session.probe().unwrap();
    assert_eq!(probe.registers(SH_MASTER).unwrap()[0].value, 0x11);
    check_cartridge_cpus(probe);
    check_cartridge_mapping(probe);
    assert_eq!(probe.pause().unwrap(), reason.cut);
    assert_eq!(probe.rules().len(), 1);
    probe.clear_rule(rule).unwrap();
    assert!(!probe.armed());
    assert_eq!(session.cut(), reason.cut);
    assert_eq!(session.state_hash().unwrap(), hash);

    for _ in 0..2 {
        assert_eq!(run(&mut session), RunOutcome::FrameDone);
        assert_eq!(run(&mut plain), RunOutcome::FrameDone);
        assert_eq!(session.cut(), plain.cut());
        assert_eq!(session.state_hash().unwrap(), plain.state_hash().unwrap());
        assert_eq!(session.digests(), plain.digests());
        assert_eq!(
            session.picture().unwrap().pixels,
            plain.picture().unwrap().pixels
        );
    }
    assert!(session.digests().is_some());
}

#[test]
fn cartridge_four_cpu_inspection_preserves_serial_and_peer_replay() {
    // Stay in work RAM across ADEN, release both SH-2s and spin. Leave the
    // display mode alone so both profiles have a complete field to compare.
    let cart =
        fixture::cartridge_with_writer(&[0x33fc, 1, 0xa1, 0x5100, 0x33fc, 3, 0xa1, 0x5100, 0x60fe]);
    let serial = || stops::serial(&cart, stops::firmware());
    let peer = || {
        MdSettings::default()
            .load_s32x_profile::<true>(
                &cart,
                Format::Raw,
                Box::default(),
                stops::firmware(),
                NonZeroU64::MIN,
                None,
            )
            .unwrap()
    };
    check_cartridge_replay(serial(), serial());
    check_cartridge_replay(peer(), peer());
}

#[test]
fn cartridge_traces_and_watches_both_sh2s_and_writes_at_the_stop() {
    let mut session = MdSettings::default()
        .load_s32x_profile::<true>(
            &fixture::cartridge(),
            Format::Raw,
            Box::default(),
            firmware(),
            NonZeroU64::MIN,
            None,
        )
        .unwrap();
    check_listing(&mut session);
    check_trace(&mut session);
    let cut = check_watches(&mut session);
    let probe = session.probe().unwrap();
    for address in [0x2600_3000, 0x2400_0010] {
        let write = |probe: &mut dyn top_host_api::Probe, at| {
            probe.write_bytes(SH_SLAVE_SPACE, address, &[0xab, 0xcd], at)
        };
        assert_eq!(
            write(probe, Time::md(cut.edge - 1)),
            Err(DebugError::Refused)
        );
        assert_eq!(
            write(probe, Time::md(cut.edge + 1)),
            Err(DebugError::InvalidTarget)
        );
        write(probe, cut).unwrap();
        let mut bytes = [0; 2];
        probe.peek(SH_MASTER_SPACE, address, &mut bytes).unwrap();
        assert_eq!(bytes, [0xab, 0xcd]);
    }
}

fn exact_cd(main: &[u16]) -> top_session::NativeSession<top_core::S32xCd> {
    exact_cd_with(main, firmware())
}

fn exact_cd_with(
    main: &[u16],
    adapter: S32xFirmware,
) -> top_session::NativeSession<top_core::S32xCd> {
    let mut bios = vec![0; CD_BIOS_LEN];
    bios[..8].copy_from_slice(&0xff_ff00_0000_0200_u64.to_be_bytes());
    for (pair, word) in bios[0x200..].chunks_exact_mut(2).zip(main) {
        pair.copy_from_slice(&word.to_be_bytes());
    }
    let cd = CdBios::new(
        bios.into(),
        CdRegion::Usa,
        CdModel::Model1,
        CdBiosStatus::Candidate,
    )
    .unwrap();
    let mut settings = MdSettings::default();
    settings.add_x32cd_options();
    settings.select(X32CD_PROFILE_KEY, "exact").unwrap();
    settings
        .load_x32cd_disc(
            S32xCdFirmware { cd, adapter },
            Vec::new(),
            None,
            NonZeroU64::MIN,
        )
        .unwrap()
}

#[test]
fn exact_cd_traces_and_watches_both_sh2s() {
    // Enable MARS, release both processors, then spin.
    let mut session = exact_cd(&[0x33fc, 1, 0xa1, 0x5100, 0x33fc, 3, 0xa1, 0x5100, 0x60fe]);
    check_listing(&mut session);
    check_trace(&mut session);
    check_watches(&mut session);
}

#[test]
fn x32cd_mode1_probe_reads_named_storage_without_changing_the_cut() {
    use top_core::{CdToc, CdTrack};
    use top_session::X32CdMode1Content;

    let cart = fixture::cartridge();
    let disc = CdToc::try_new(
        Box::new([CdTrack {
            start: 0,
            index_one: 150,
            data: true,
        }]),
        151,
    )
    .unwrap()
    .with_fingerprint([7; 32]);
    let cd = CdBios::new(
        vec![0; CD_BIOS_LEN].into(),
        CdRegion::Usa,
        CdModel::Model1,
        CdBiosStatus::Candidate,
    )
    .unwrap();
    let mut session = MdSettings::default()
        .load_x32cd_mode1(X32CdMode1Content {
            bytes: &cart,
            tmss: Box::default(),
            firmware: S32xCdFirmware {
                cd,
                adapter: firmware(),
            },
            discs: vec![disc],
            inserted: Some(0),
            instance: NonZeroU64::MIN,
            save: None,
        })
        .unwrap();
    assert!(session.caps().probe);
    // The cartridge switches from H32 to H40 during startup. Allow the
    // predicted field boundary to settle, then require a complete capture.
    let digests = (0..3)
        .find_map(|_| {
            assert_eq!(run(&mut session), RunOutcome::FrameDone);
            session.digests()
        })
        .expect("complete Mode 1 field after the H40 switch");
    let hash = session.x32cd_state_hash().unwrap();
    let cut = session.cut();
    let probe = session.probe().expect("paired debugger");
    let names = probe.cpus().iter().map(|cpu| cpu.name).collect::<Vec<_>>();
    assert_eq!(
        names,
        [
            "Main 68000",
            "Z80",
            "SH-2 master",
            "SH-2 slave",
            "Sub 68000"
        ]
    );
    let read = |name: &str, len, address, count| {
        let &(space, _) = probe
            .address_spaces()
            .iter()
            .find(|&&(_, n)| n == name)
            .unwrap();
        assert_eq!(probe.memory_len(space), Some(len));
        let mut bytes = vec![0xcd; count];
        probe.peek(space, address, &mut bytes).unwrap();
        let mut overrun = [0xaa; 2];
        assert_eq!(
            probe.peek(space, len - 1, &mut overrun),
            Err(DebugError::InvalidTarget)
        );
        assert_eq!(overrun, [0xaa; 2]);
        bytes
    };
    // Both CPUs write a known value through the uncached SDRAM alias.
    let sdram = read("SH-2 SDRAM", 0x4_0000, 0, 65536);
    for offset in [0x1010, 0x2010] {
        assert_eq!(sdram[offset..offset + 4], VALUE.to_be_bytes());
    }
    let main = read("68000 work RAM", 0x1_0000, 0, 65536);
    assert_eq!(main[..2], [0x13, 0xfc]);
    assert_eq!(read("Sub 68000 PRG RAM", 0x8_0000, 0, 2), [0; 2]);
    assert_eq!(read("Word RAM (physical)", 0x4_0000, 0, 2), [0; 2]);
    assert_eq!(read("32X framebuffer 0", 0x2_0000, 0x200, 2), [0; 2]);
    assert_eq!(read("32X framebuffer 1", 0x2_0000, 0x200, 2), [1; 2]);
    assert_eq!(read("32X palette", 512, 2, 2), [0x83, 0xe0]);
    assert_eq!(
        read("Cartridge ROM", cart.len() as u64, 0, cart.len()),
        cart
    );
    for (space, address) in [
        (probe.cpus()[0].space, 0xa1_5202),
        (SH_MASTER_SPACE, 0x2000_4202),
    ] {
        let mut word = [0; 2];
        probe.peek(space, address, &mut word).unwrap();
        assert_eq!(word, [0x83, 0xe0]);
    }
    assert!(!probe.armed());
    assert_eq!(session.cut(), cut);
    assert_eq!(session.digests(), Some(digests));
    assert_eq!(session.x32cd_state_hash().unwrap(), hash);
}

fn pc_rule(source: SourceId, pc: u32) -> Rule {
    Rule {
        source,
        selector: RuleSelector::Instruction { pc },
    }
}

fn access_rule(
    source: SourceId,
    space: AddressSpace,
    kind: AccessKind,
    address: u64,
    lanes: u8,
    value: Option<u64>,
) -> Rule {
    Rule {
        source,
        selector: RuleSelector::Access {
            space: AccessSpace::Architectural(space),
            addresses: address..=address,
            kind,
            lanes,
            phase: AccessPhase::Post,
            value,
            status: None,
            action: RuleAction::Stop,
        },
    }
}

fn next_stop(session: &mut dyn CoreSession) -> StopReason {
    let RunOutcome::Stopped(reason) = run(session) else {
        panic!("no stop in the current field");
    };
    assert!(reason.device_errors.is_empty(), "{reason:?}");
    assert!(!reason.stops.is_empty(), "{reason:?}");
    reason
}

fn check_md_watches(session: &mut dyn CoreSession) -> Time {
    let probe = session.probe().unwrap();
    // Reject invalid replacements without losing the live breakpoint.
    let pc = probe.set_rule(pc_rule(M68K, 0xff_0000)).unwrap();
    for invalid in [
        pc_rule(M68K, 0x100_0000),
        pc_rule(Z80, 0x1_0000),
        access_rule(Z80, Z80_SPACE, AccessKind::Write, 0x1001, 2, None),
    ] {
        assert_eq!(
            probe.replace_rule(pc, invalid),
            Err(DebugError::InvalidTarget)
        );
    }
    let step = probe.step(StepUnit::Instruction { master: Z80 }).unwrap();
    let first = next_stop(session);
    assert_eq!(first.stops[0].rule_id, pc);
    assert!(first.step_pending);
    let probe = session.probe().unwrap();
    let watch = |kind, lanes| access_rule(M68K, M68K_SPACE, kind, 0xff_0101, lanes, Some(0x5a67));
    let write = probe.replace_rule(pc, watch(AccessKind::Write, 1)).unwrap();
    let wrong = probe.set_rule(watch(AccessKind::Write, 2)).unwrap();
    let read = probe.set_rule(watch(AccessKind::Read, 1)).unwrap();
    for (id, kind) in [(write, AccessKind::Write), (read, AccessKind::Read)] {
        let reason = next_stop(session);
        assert!(reason.step_pending);
        assert_eq!(reason.stops.len(), 1);
        let hit = &reason.stops[0];
        assert_eq!((hit.source, hit.rule_id), (M68K, id));
        assert_eq!(reason.cut.edge, hit.at.edge + 1);
        assert!(!hit.pending);
        assert_eq!(
            hit.detail,
            StopDetail::Access {
                space: AccessSpace::Architectural(M68K_SPACE),
                address: 0xff_0100,
                lanes: 3,
                kind,
                phase: AccessPhase::Post,
                value: Some(0x5a67),
                status: Some(0),
            }
        );
    }
    let reason = next_stop(session);
    assert_eq!(
        (reason.stops[0].source, reason.stops[0].rule_id),
        (Z80, step)
    );
    assert!(!reason.step_pending);
    let probe = session.probe().unwrap();
    for id in [write, wrong, read] {
        probe.clear_rule(id).unwrap();
    }
    let store = probe
        .set_rule(access_rule(
            Z80,
            Z80_SPACE,
            AccessKind::Write,
            0x1001,
            1,
            Some(0x5a),
        ))
        .unwrap();
    let reason = next_stop(session);
    let hit = &reason.stops[0];
    assert_eq!((hit.source, hit.rule_id), (Z80, store));
    assert_eq!(reason.cut.edge, hit.at.edge + 1);
    assert!(!hit.pending);
    assert!(matches!(
        hit.detail,
        StopDetail::Access {
            address: 0x1001,
            lanes: 1,
            status: Some(0),
            value: Some(0x5a),
            ..
        }
    ));
    let probe = session.probe().unwrap();
    let mut stored = [0];
    probe.peek(Z80_SPACE, 0x1001, &mut stored).unwrap();
    assert_eq!(stored, [0x5a]);
    probe.clear_rule(store).unwrap();

    first.field_target
}

fn check_md_stops<const PEER: bool>(mut session: Cartridge<PEER>, mut play: Cartridge<PEER>) {
    let target = check_md_watches(&mut session);
    for master in [M68K, SH_MASTER, SH_SLAVE, Z80] {
        let unit = StepUnit::Instruction { master };
        let id = session.probe().unwrap().step(unit).unwrap();
        let reason = next_stop(&mut session);
        assert_eq!(reason.field_target, target);
        assert_eq!(reason.stops.len(), 1);
        assert_eq!(
            (reason.stops[0].source, reason.stops[0].rule_id),
            (master, id)
        );
        assert_eq!(reason.stops[0].detail, StopDetail::Step(unit));
        assert!(!reason.step_pending && !reason.field_finalized);
    }
    assert!(!session.probe().unwrap().armed());
    for _ in 0..2 {
        assert_eq!(run(&mut session), RunOutcome::FrameDone);
        assert_eq!(run(&mut play), RunOutcome::FrameDone);
        assert_eq!(session.cut(), play.cut());
        assert_eq!(session.state_hash().unwrap(), play.state_hash().unwrap());
        assert!(session.digests().is_some());
        assert_eq!(session.digests(), play.digests());
        assert_eq!(
            session.picture().unwrap().pixels,
            play.picture().unwrap().pixels
        );
    }
}

#[test]
fn cartridge_md_watches_and_four_cpu_steps_preserve_serial_and_peer_fields() {
    let cart = stops::cartridge();
    let serial = || stops::serial(&cart, stops::firmware());
    let peer = || {
        MdSettings::default()
            .load_s32x_profile::<true>(
                &cart,
                Format::Raw,
                Box::default(),
                stops::firmware(),
                NonZeroU64::MIN,
                None,
            )
            .unwrap()
    };
    check_md_stops(serial(), serial());
    check_md_stops(peer(), peer());
}

#[test]
fn cartridge_pending_resume_waives_only_the_reported_rule() {
    let mut session = stops::serial(&stops::cartridge(), stops::firmware());
    let rule = pc_rule(SH_MASTER, 10);
    let id = session.probe().unwrap().set_rule(rule.clone()).unwrap();
    let first = next_stop(&mut session);
    assert!(first.stops[0].pending);
    let hash = session.state_hash().unwrap();
    let second = session.probe().unwrap().set_rule(rule).unwrap();
    let added = next_stop(&mut session);
    assert_eq!(added.cut, first.cut);
    assert_eq!(session.state_hash().unwrap(), hash);
    assert_eq!(added.stops.len(), 1);
    assert_eq!(added.stops[0].rule_id, second);
    let later = next_stop(&mut session);
    assert!(later.cut.edge > first.cut.edge);
    assert_eq!(
        later
            .stops
            .iter()
            .map(|hit| hit.rule_id)
            .collect::<Vec<_>>(),
        [id, second]
    );
}

#[test]
fn cartridge_z80_in_reset_neither_executes_nor_completes_a_step() {
    let mut session = stops::serial(
        &fixture::cartridge_with_writer(&[0x60fe]),
        fixture::firmware(),
    );
    let probe = session.probe().unwrap();
    let step = probe.step(StepUnit::Instruction { master: Z80 }).unwrap();
    let pc = probe.set_rule(pc_rule(Z80, 0)).unwrap();
    assert_eq!(run(&mut session), RunOutcome::FrameDone);
    let probe = session.probe().unwrap();
    probe.clear_rule(pc).unwrap();
    assert!(probe.armed());
    probe.clear_rule(step).unwrap();
    assert!(!probe.armed());
}

fn arm_cdl(session: &mut dyn CoreSession) {
    let probe = session.probe().unwrap();
    let cpus = probe.trace_cpus();
    probe
        .set_cdl_logging(Some(top_host_api::CdlConfig { cpus }))
        .unwrap();
}

fn flags(
    probe: &dyn top_host_api::Probe,
    cpu: u16,
    store: top_host_api::evidence::StoreId,
    offset: u64,
) -> top_host_api::CdlFlags {
    let mut result = [top_host_api::CdlFlags::NONE];
    probe
        .md_ext()
        .unwrap()
        .md_cartridge_cdl(
            store,
            Some(top_host_api::evidence::ProducerId(cpu)),
            offset,
            &mut result,
        )
        .unwrap();
    result[0]
}

#[test]
fn cartridge_cdl_keeps_z80_operands_past_redundant_prefixes() {
    use top_core::observe::mars::SOUND;
    use top_host_api::CdlFlags as F;

    // LD IX,$1234 with a redundant DD prefix, then NOP.
    let cart = stops::cartridge_with_z80(&[0xdd, 0xdd, 0x21, 0x34, 0x12, 0x00]);
    let mut session = stops::serial(&cart, stops::firmware());
    arm_cdl(&mut session);
    session.probe().unwrap().set_rule(pc_rule(Z80, 6)).unwrap();
    next_stop(&mut session);
    let probe = session.probe().unwrap();
    assert!(flags(probe, 2, SOUND, 0).contains(F::CODE));
    for offset in 1..=4 {
        assert!(
            flags(probe, 2, SOUND, offset).contains(F::OPERAND),
            "missing Z80 operand at offset {offset}"
        );
    }
    assert!(flags(probe, 2, SOUND, 5).contains(F::CODE));
}

#[test]
fn cartridge_cdl_observes_four_producers_and_both_private_caches() {
    use top_core::observe::mars::{ARRAY, BOOT, PROGRAM, SDRAM, SOUND, WORK};
    use top_host_api::{
        CdlFlags as F,
        evidence::{EvidenceBacking, EvidenceKind},
    };

    let cart = stops::cartridge();
    let mut session = stops::serial(&cart, firmware());
    let mut plain = stops::serial(&cart, firmware());
    arm_cdl(&mut session);
    assert_eq!(run(&mut session), RunOutcome::FrameDone);
    assert_eq!(run(&mut plain), RunOutcome::FrameDone);
    assert_eq!(session.state_hash().unwrap(), plain.state_hash().unwrap());
    assert_eq!(session.digests(), plain.digests());
    let probe = session.probe().unwrap();
    assert!(flags(probe, 1, PROGRAM, 0x200).contains(F::CODE));
    assert!(flags(probe, 1, WORK, 0).contains(F::CODE | F::DATA_WRITE));
    assert!(flags(probe, 1, WORK, 0x100).contains(F::DATA_READ | F::DATA_WRITE));
    assert!(flags(probe, 1, SOUND, 0).contains(F::DATA_WRITE));
    assert!(flags(probe, 2, SOUND, 0).contains(F::CODE));
    assert!(flags(probe, 2, SOUND, 0x1001).contains(F::DATA_WRITE));
    let cut = probe.physical_evidence().unwrap().freeze().unwrap();
    assert_eq!(cut.view.producers().len(), 4);
    assert_eq!(cut.origins.len(), cut.view.records().len());
    assert_eq!(cut.images.len(), cut.view.stores().len());
    for (i, cpu, offset) in [(0, 3, 0x1000), (1, 4, 0x2000)] {
        assert!(flags(probe, cpu, BOOT[i], 0x10).contains(F::CODE));
        assert!(flags(probe, cpu, SDRAM, offset + 0x10).contains(F::DATA_READ | F::DATA_WRITE));
        assert!(
            cut.view
                .records()
                .iter()
                .any(|r| r.part.event.producer.0 == cpu
                    && matches!(r.backing, EvidenceBacking::Physical(s) if s.store == ARRAY[i])
                    && matches!(r.kind, EvidenceKind::Instruction { fetch: Some(_) }))
        );
    }
    let lease = cut.access;
    probe.set_cdl_logging(None).unwrap();
    assert_eq!(lease.strong_count(), 1);
    assert!(matches!(
        probe.physical_evidence().unwrap().read(),
        Err(DebugError::Unavailable)
    ));
    probe
        .set_cdl_logging(Some(top_host_api::CdlConfig {
            cpus: TraceCpuMask::Z80,
        }))
        .unwrap();
    assert_eq!(lease.strong_count(), 0);
    assert_eq!(run(&mut session), RunOutcome::FrameDone);
    let probe = session.probe().unwrap();
    let view = probe.physical_evidence().unwrap().read().unwrap();
    assert!(!view.records().is_empty());
    assert!(view.records().iter().all(|r| r.part.event.producer.0 == 2));
    probe.clear_cdl().unwrap();
    assert!(
        probe
            .physical_evidence()
            .unwrap()
            .read()
            .unwrap()
            .records()
            .is_empty()
    );
}

#[test]
fn cartridge_cdl_keeps_bank_rv_overlay_and_masked_draw_page_lanes() {
    use top_core::observe::mars::{PAGE, PALETTE, PROGRAM, SRAM, VECTOR};
    use top_host_api::CdlFlags as F;

    let mut cart = fixture::cartridge_with_writer(&[
        0x13fc, 1, 0xa1, 0x30f1, // Enable SRAM before the adapter takes over.
        0x33fc, 0xcafe, 0x20, 0, 0x33fc, 1, 0xa1, 0x5100, // ADEN, both SH-2s held.
        0x3039, 0, 0x20, // Read the vector overlay.
        0x33fc, 1, 0xa1, 0x5104, // BK=1.
        0x3039, 0x90, 0x200, 0x33fc, 1, 0xa1, 0x5106, // RV exposes the low window.
        0x3039, 0, 0x200, 0x33fc, 0x1234, 0x84, 0x200, // Draw on page 1.
        0x33fc, 0x001f, 0xa1, 0x5202, 0x33fc, 1, 0xa1, 0x518a, // Display page 1 while blank.
        0x33fc, 0x005a, 0x86, 0x200, // Page 0 overwrite, high lane suppressed.
        0x60fe,
    ]);
    cart.resize(0x18_0000, 0);
    cart[0x10_0200..0x10_0202].copy_from_slice(&[0x55, 0xaa]);
    let mut session = stops::serial(&cart, fixture::firmware());
    arm_cdl(&mut session);
    assert_eq!(run(&mut session), RunOutcome::FrameDone);
    let probe = session.probe().unwrap();
    assert!(flags(probe, 1, SRAM, 0).contains(F::DATA_WRITE));
    assert!(flags(probe, 1, VECTOR, 0x20).contains(F::DATA_READ));
    assert!(flags(probe, 1, PROGRAM, 0x10_0200).contains(F::DATA_READ));
    assert!(flags(probe, 1, PROGRAM, 0x200).contains(F::DATA_READ | F::CODE));
    assert!(flags(probe, 1, PALETTE, 2).contains(F::DATA_WRITE));
    assert!(flags(probe, 1, PAGE[1], 0x200).contains(F::DATA_WRITE));
    assert_eq!(flags(probe, 1, PAGE[0], 0x200), F::NONE);
    assert!(flags(probe, 1, PAGE[0], 0x201).contains(F::DATA_WRITE));
}

fn check_cdl_replay<const PEER: bool>(load: impl Fn() -> Cartridge<PEER>) {
    let capture = |split| {
        let mut session = load();
        arm_cdl(&mut session);
        if split {
            let rule = session
                .probe()
                .unwrap()
                .set_rule(pc_rule(M68K, 0xff_0000))
                .unwrap();
            let cut = next_stop(&mut session).cut;
            let probe = session.probe().unwrap();
            let view = probe.physical_evidence().unwrap().read().unwrap();
            assert!(
                view.records()
                    .iter()
                    .all(|row| row.part.event.at.edge < cut.edge)
            );
            probe.clear_rule(rule).unwrap();
        }
        session
            .probe()
            .unwrap()
            .set_rule(pc_rule(SH_MASTER, 10))
            .unwrap();
        let cut = next_stop(&mut session).cut;
        let hash = session.state_hash().unwrap();
        let view = session
            .probe()
            .unwrap()
            .physical_evidence()
            .unwrap()
            .read()
            .unwrap();
        assert_eq!(view.dropped, 0);
        assert!(
            view.records()
                .iter()
                .all(|row| row.part.event.at.edge < cut.edge)
        );
        (cut, hash, view.records().to_vec())
    };
    assert_eq!(capture(false), capture(true));
}

#[test]
fn cartridge_cdl_rewinds_discovery_replay_and_equality_checks() {
    let cart = stops::cartridge();
    check_cdl_replay(|| stops::serial(&cart, stops::firmware()));
    check_cdl_replay(|| {
        MdSettings::default()
            .load_s32x_profile::<true>(
                &cart,
                Format::Raw,
                Box::default(),
                stops::firmware(),
                NonZeroU64::MIN,
                None,
            )
            .unwrap()
    });
}

#[test]
fn peer_cdl_follows_sh_cart_reads_through_private_ram_to_sdram_code() {
    use top_core::observe::mars::{ARRAY, PROGRAM, SDRAM};
    use top_host_api::CdlFlags as F;

    let mut bios = fixture::firmware();
    for (rom, offset) in [
        (&mut bios.master[..], 0x100_u32),
        (&mut bios.slave[..], 0x200),
    ] {
        let code = [
            0xd105_u16, 0xd206, // R1 = private array, R2 = cartridge (cache through).
            0x6322, 0x2132, 0x6412, // Copy a cartridge long to the array and read it back.
            0xd505, 0xd605, 0x2532,
            0x2562, // Install the cartridge long, then replace it with the loop.
            0x452b, 0x0009, // JMP @R5 / NOP.
        ];
        for (pair, word) in rom[8..].chunks_exact_mut(2).zip(code) {
            pair.copy_from_slice(&word.to_be_bytes());
        }
        rom[0x20..0x24].copy_from_slice(&0xc000_0040_u32.to_be_bytes());
        rom[0x24..0x28].copy_from_slice(&0x2200_0200_u32.to_be_bytes());
        rom[0x28..0x2c].copy_from_slice(&(0x2600_0000 + offset).to_be_bytes());
        rom[0x2c..0x30].copy_from_slice(&0xaffe_0009_u32.to_be_bytes());
    }
    // Halt the sound CPU so its store loop cannot evict the earlier SDRAM image.
    let cartridge = stops::cartridge_with_z80(&[0x76]);
    let mut session = MdSettings::default()
        .load_s32x_profile::<true>(
            &cartridge,
            Format::Raw,
            Box::default(),
            bios,
            NonZeroU64::MIN,
            None,
        )
        .unwrap();
    let probe = session.probe().unwrap();
    let cpus = probe.trace_cpus();
    probe
        .md_ext_mut()
        .unwrap()
        .md_start_edges(top_host_api::CdlConfig { cpus })
        .unwrap();
    assert_eq!(run(&mut session), RunOutcome::FrameDone);
    let probe = session.probe().unwrap();
    let cut = probe.md_ext().unwrap().md_edge_cut().unwrap();
    let history = probe.md_ext().unwrap().md_overlays().unwrap();
    for (i, cpu, offset) in [(0, 3, 0x100), (1, 4, 0x200)] {
        let installs: Vec<_> = history
            .images
            .iter()
            .filter(|im| im.span.store == SDRAM && im.span.start == offset)
            .collect();
        assert_eq!(installs.len(), 2, "{installs:?}");
        assert_ne!(installs[0].generation, installs[1].generation);
        assert_eq!(installs[0].bytes, cartridge[0x200..0x204]);
        assert_eq!(installs[1].bytes, [0xaf, 0xfe, 0, 9]);
        assert!(
            cut.edges
                .iter()
                .any(|e| e.key.origin.scope().plane().producer.0 == cpu
                    && e.key.origin.logical() == 0x1a
                    && e.delay_slot.is_some_and(|slot| slot.logical() == 0x1c)
                    && e.key.destination.scope().plane().store == SDRAM
                    && e.key.destination.physical_offset() == offset)
        );
        assert!(flags(probe, cpu, PROGRAM, 0x203).contains(F::DATA_READ));
        assert!(flags(probe, cpu, ARRAY[i], 0x43).contains(F::DATA_WRITE | F::DATA_READ));
        assert!(flags(probe, cpu, SDRAM, offset).contains(F::CODE | F::DATA_WRITE));
        assert!(flags(probe, cpu, SDRAM, offset + 1).contains(F::OPERAND));
    }
}

#[path = "support/mars_dma.rs"]
mod dma_fixture;

fn arm_transfers(session: &mut dyn CoreSession, capacity: usize) {
    let probe = session.probe().unwrap();
    assert_eq!(
        probe.md_ext().unwrap().md_mars_provenance(),
        Err(DebugError::Unavailable)
    );
    probe
        .transfer_provenance_mut()
        .unwrap()
        .set_config(Some(top_host_api::provenance::ProvenanceConfig {
            capacity,
        }))
        .unwrap();
}

fn history(session: &mut dyn CoreSession) -> top_host_api::MdMarsProvenance {
    session
        .probe()
        .unwrap()
        .md_ext()
        .unwrap()
        .md_mars_provenance()
        .unwrap()
}

#[test]
fn dreq_and_auto_request_follow_physical_video_and_sdram_sources() {
    use top_core::observe::mars::{FIFO, PAGE, PALETTE, SDRAM};
    use top_host_api::evidence::{PhysicalSpan, ProducerId};

    for (slave, first, second, src, dst, control) in [
        (false, 0x2600_0100, 0x2400_0100, SDRAM, PAGE[1], 0x5a01),
        (true, 0x2400_0100, 0x0600_0100, PAGE[1], SDRAM, 0x5a01),
        (true, 0x2000_4300, 0x2600_0100, PALETTE, SDRAM, 0x5601),
        (false, 0x0600_0100, 0x2000_4300, SDRAM, PALETTE, 0x5601),
        (false, 0x2600_0100, 0x0600_0200, SDRAM, SDRAM, 0x5201),
        (true, 0x0600_0100, 0x2600_0200, SDRAM, SDRAM, 0x6601),
        (false, 0x0600_0100, 0x2600_0200, SDRAM, SDRAM, 0x5e01),
    ] {
        let mut session = stops::serial(
            &dma_fixture::cartridge(),
            dma_fixture::receiver(slave, first, second, control),
        );
        arm_transfers(&mut session, 64);
        assert_eq!(run(&mut session), RunOutcome::FrameDone);
        let log = history(&mut session);
        assert_eq!(history(&mut session), log);
        assert!(!log.counters.has_loss(), "{log:?}");
        let dma = ProducerId(if slave { 6 } else { 5 });
        assert_eq!(log.drains.len(), 4, "{log:?}");
        for (i, word) in [0x1101, 0x2202, 0x3303, 0x4404].into_iter().enumerate() {
            let push = &log.records[i];
            assert_eq!(push.transfer.producer, ProducerId(1));
            assert_eq!(push.transfer.destination.span.store, FIFO);
            assert_eq!(push.data, word);
            let drain = log.drains[i];
            assert_eq!(drain.producer, dma);
            assert_eq!(drain.channel, Some(0));
            assert_eq!(u32::from(drain.word), word);
            assert_eq!(usize::from(drain.offset), i * 2);
            let copy = &log.records[4 + i];
            assert_eq!(copy.control, Some(0x44e1));
            assert_eq!(copy.sampled_at, Some(Time::md(drain.edge)));
            assert_eq!(
                copy.transfer.source.unwrap().span,
                push.transfer.destination.span
            );
            assert_eq!(copy.transfer.destination.span.store, src);
            assert_eq!(copy.data, word);
        }
        let start = u64::from(second & if dst == PALETTE { 0x1ff } else { 0x3ff });
        if control == 0x6601 {
            assert_eq!(log.records[9].transfer.source.unwrap().span.start, 0xfe);
        }
        let view = session
            .probe()
            .unwrap()
            .transfer_provenance()
            .unwrap()
            .view()
            .unwrap();
        let chain = view
            .trace_chain(
                PhysicalSpan {
                    store: dst,
                    start,
                    end: start + 1,
                },
                None,
                4,
            )
            .unwrap();
        assert_eq!(chain.hops.len(), 3, "{log:?}");
        let copy = chain.hops[0].record;
        assert_eq!(copy.producer, dma);
        assert_eq!(copy.context.channel, Some(1));
        assert_eq!(copy.source.unwrap().span.store, src);
        assert_eq!(copy.destination.logical, Some(u64::from(second)));
        assert_eq!(chain.hops[1].record.context.channel, Some(0));
        assert_eq!(chain.hops[2].record.seq, 0);
        assert!(
            log.records[8..]
                .iter()
                .all(|row| row.control.map(u32::from) == Some(control))
        );
    }
}

fn check_transfer_replay<const PEER: bool>(load: impl Fn() -> Cartridge<PEER>) {
    let mut plain = load();
    let mut direct = load();
    let mut split = load();
    arm_transfers(&mut direct, 64);
    arm_transfers(&mut split, 64);
    // Stop before the fourth FIFO push. The discovery suffix must disappear.
    let rule = split
        .probe()
        .unwrap()
        .set_rule(pc_rule(M68K, 0xff_0046))
        .unwrap();
    let cut = next_stop(&mut split).cut;
    let prefix = history(&mut split);
    assert_eq!(prefix.cut, cut);
    assert_eq!(prefix.records.len(), 3);
    assert!(prefix.records.iter().all(|r| r.transfer.at.edge < cut.edge));
    assert!(prefix.drains.is_empty());
    split.probe().unwrap().clear_rule(rule).unwrap();
    for _ in 0..2 {
        assert_eq!(run(&mut plain), RunOutcome::FrameDone);
        let hash = plain.state_hash().unwrap();
        assert!(plain.digests().is_some());
        for session in [&mut direct, &mut split] {
            assert_eq!(run(session), RunOutcome::FrameDone);
            assert_eq!(session.state_hash().unwrap(), hash);
            assert_eq!(session.digests(), plain.digests());
        }
        let log = history(&mut direct);
        assert_eq!(log.drains.len(), 4);
        assert_eq!(log.records.len(), 12);
        assert_eq!(history(&mut split), log);
    }
}

#[test]
fn retained_dreq_replay_matches_uninterrupted_execution_and_output() {
    let cart = dma_fixture::cartridge();
    let bios = || dma_fixture::receiver(false, 0x2600_0100, 0x0600_0200, 0x5601);
    check_transfer_replay(|| stops::serial(&cart, bios()));
    check_transfer_replay(|| {
        MdSettings::default()
            .load_s32x_profile::<true>(
                &cart,
                Format::Raw,
                Box::default(),
                bios(),
                NonZeroU64::MIN,
                None,
            )
            .unwrap()
    });
}

const fn chain_span(
    store: top_host_api::MdChainStore,
    start: u32,
    layout: top_host_api::MdChainLayout,
) -> top_host_api::MdChainSpan {
    top_host_api::MdChainSpan {
        store,
        start,
        layout,
    }
}

/// Eight cartridge bytes through Work RAM, the FIFO and SDRAM to page 1.
fn check_cartridge_chain(view: &top_host_api::MdTransferChains) {
    use top_host_api::{
        MdChainCpu, MdChainEnd, MdChainHopKind as Kind,
        MdChainLayout::{Linear, Ring},
        MdChainStore::{DreqFifo, Frame1, Program, Sdram, WorkRam},
    };
    assert_eq!((view.dropped, view.gaps), (0, 0));
    let [chain] = &view.chains[..] else {
        panic!("{:?}", view.chains);
    };
    let program = chain_span(Program, 0x100, Linear);
    let stores = [
        chain_span(Frame1, 0x100, Linear),
        chain_span(Sdram, 0x100, Linear),
        chain_span(DreqFifo, 0, Ring),
        chain_span(WorkRam, 0x100, Linear),
        program,
    ];
    assert_eq!((chain.destination, chain.bytes), (stores[0], 8));
    let kinds: Vec<_> = chain.hops.iter().map(|hop| hop.kind).collect();
    assert_eq!(
        kinds,
        [
            Kind::Sh2Dma {
                chip: 0,
                channel: 1
            },
            Kind::Sh2Dma {
                chip: 0,
                channel: 0
            },
            Kind::CpuCopy(MdChainCpu::Main),
            Kind::CpuCopy(MdChainCpu::Main),
        ]
    );
    for (hop, ends) in chain.hops.iter().zip(stores.windows(2)) {
        assert_eq!((hop.destination, hop.source), (ends[0], Some(ends[1])));
        assert_eq!((hop.offset, hop.length), (0, 8));
    }
    assert!(
        chain
            .hops
            .windows(2)
            .all(|pair| pair[1].transfer < pair[0].transfer)
    );
    assert_eq!(chain.end, MdChainEnd::Origin(program));
}

fn check_chain_replay<const PEER: bool>(load: impl Fn() -> Cartridge<PEER>) {
    use top_host_api::{MdChainQuery, MdChainStore, MdProbeExt};
    let frame = MdChainQuery {
        store: Some(MdChainStore::Frame1),
        ..MdChainQuery::default()
    };
    let mut plain = load();
    let mut direct = load();
    let mut split = load();
    assert_eq!(
        direct.md_transfer_chains(&frame),
        Err(DebugError::Unavailable)
    );
    direct.md_set_transfer_chains(true).unwrap();
    split.md_set_transfer_chains(true).unwrap();
    // Stop before the third FIFO push. The discovery suffix must disappear.
    let rule = split
        .probe()
        .unwrap()
        .set_rule(pc_rule(M68K, 0xff_004e))
        .unwrap();
    let cut = next_stop(&mut split).cut;
    let prefix = split.md_transfer_chains(&MdChainQuery::default()).unwrap();
    assert_eq!(prefix.cut, cut);
    let fifo = prefix.chains.last().unwrap();
    assert_eq!(fifo.destination.store, MdChainStore::DreqFifo);
    assert_eq!((fifo.bytes, fifo.hops.len()), (4, 2));
    split.probe().unwrap().clear_rule(rule).unwrap();

    for _ in 0..2 {
        assert_eq!(run(&mut plain), RunOutcome::FrameDone);
        let hash = plain.state_hash().unwrap();
        for session in [&mut direct, &mut split] {
            assert_eq!(run(session), RunOutcome::FrameDone);
            assert_eq!(session.state_hash().unwrap(), hash);
            assert_eq!(session.digests(), plain.digests());
        }
    }
    let view = direct.md_transfer_chains(&frame).unwrap();
    check_cartridge_chain(&view);
    assert_eq!(
        split.md_transfer_chains(&frame).unwrap().chains,
        view.chains
    );

    direct.md_set_transfer_chains(false).unwrap();
    let frozen = direct.md_transfer_chains(&frame).unwrap();
    assert!(!frozen.running);
    assert_eq!(run(&mut direct), RunOutcome::FrameDone);
    assert_eq!(direct.md_transfer_chains(&frame).unwrap(), frozen);
    // An edit outside the machine restarts a running history.
    let before = split.md_transfer_chains(&frame).unwrap();
    split
        .probe()
        .unwrap()
        .edit_memory(SH_MASTER_SPACE, 0x0600_0100, &[0xff])
        .unwrap();
    let fresh = split.md_transfer_chains(&frame).unwrap();
    assert!(fresh.running && fresh.segment > before.segment);
    assert!(fresh.chains.is_empty() && fresh.transfers == 0);
}

#[test]
fn cartridge_bytes_chain_through_the_fifo_and_both_dma_channels() {
    let cart = dma_fixture::copying_cartridge();
    let bios = || dma_fixture::receiver(false, 0x2600_0100, 0x2400_0100, 0x5601);
    check_chain_replay(|| stops::serial(&cart, bios()));
    check_chain_replay(|| {
        MdSettings::default()
            .load_s32x_profile::<true>(
                &cart,
                Format::Raw,
                Box::default(),
                bios(),
                NonZeroU64::MIN,
                None,
            )
            .unwrap()
    });
}

#[test]
fn only_retained_fields_and_one_reset_period_make_up_a_history() {
    use top_host_api::{MdChainQuery, MdChainStore, MdProbeExt, MdTransferChains, ResetKind};
    let frame = MdChainQuery {
        store: Some(MdChainStore::Frame1),
        ..MdChainQuery::default()
    };
    for phase in [ExecutionPhase::Replay, ExecutionPhase::Speculative] {
        let mut session = stops::serial(
            &dma_fixture::copying_cartridge(),
            dma_fixture::receiver(false, 0x2600_0100, 0x2400_0100, 0x5601),
        );
        session.md_set_transfer_chains(true).unwrap();
        for _ in 0..2 {
            assert_eq!(run(&mut session), RunOutcome::FrameDone);
        }
        let before = session.md_transfer_chains(&frame).unwrap();
        check_cartridge_chain(&before);
        assert_eq!(run_phase(&mut session, phase), RunOutcome::FrameDone);
        assert_ne!(session.cut(), before.cut);
        // The history does not reach this cut.
        assert_eq!(
            session.md_transfer_chains(&frame),
            Err(DebugError::Unavailable)
        );
        session.md_set_transfer_chains(false).unwrap();
        let frozen = session.md_transfer_chains(&frame).unwrap();
        let expected = MdTransferChains {
            running: false,
            ..before
        };
        assert_eq!(frozen, expected);

        session.reset(ResetKind::Soft).unwrap();
        assert_eq!(session.md_transfer_chains(&frame).unwrap(), frozen);
        session.md_set_transfer_chains(true).unwrap();
        assert_eq!(run(&mut session), RunOutcome::FrameDone);
        let running = session.md_transfer_chains(&frame).unwrap();
        session.reset(ResetKind::Soft).unwrap();
        let fresh = session.md_transfer_chains(&frame).unwrap();
        assert!(fresh.running && fresh.segment > running.segment);
        assert_eq!((fresh.revision, fresh.transfers), (0, 0));
    }
}

#[test]
fn a_scheduled_reset_restarts_a_running_history_when_it_fires() {
    use top_host_api::{HostEvent, HostEventKind, MdChainQuery, MdProbeExt, ResetKind};
    /// One NTSC field in Mega Drive ticks, three to a master clock.
    const FIELD: u64 = 3 * 3420 * 262;

    let query = MdChainQuery::default();
    let mut session = stops::serial(
        &dma_fixture::copying_cartridge(),
        dma_fixture::receiver(false, 0x2600_0100, 0x2400_0100, 0x5601),
    );
    session.md_set_transfer_chains(true).unwrap();
    for _ in 0..2 {
        assert_eq!(run(&mut session), RunOutcome::FrameDone);
    }
    let before = session.md_transfer_chains(&query).unwrap();
    assert!(before.transfers > 0);
    // In the middle of the field after the next one.
    let at = Time::md(session.cut().edge + FIELD * 3 / 2);
    session
        .push_event(HostEvent {
            at: Some(at),
            kind: HostEventKind::Reset(ResetKind::Soft),
        })
        .unwrap();
    assert_eq!(session.md_transfer_chains(&query).unwrap(), before);
    assert_eq!(run(&mut session), RunOutcome::FrameDone);
    assert!(session.cut().edge < at.edge);
    let waiting = session.md_transfer_chains(&query).unwrap();
    assert_eq!(waiting.segment, before.segment);
    assert!(waiting.transfers >= before.transfers);

    assert_eq!(run(&mut session), RunOutcome::FrameDone);
    assert!(session.cut().edge > at.edge);
    let after = session.md_transfer_chains(&query).unwrap();
    assert!(after.running && after.segment > before.segment);
    let mut hops = after.chains.iter().flat_map(|chain| &chain.hops);
    assert!(hops.all(|hop| hop.first.edge >= at.edge));
}

#[test]
fn integrity_mode_refuses_transfer_chains() {
    use top_host_api::{MdChainQuery, MdProbeExt};
    let mut session = stops::serial(&dma_fixture::copying_cartridge(), fixture::firmware());
    session.md_set_transfer_chains(true).unwrap();
    assert_eq!(run(&mut session), RunOutcome::FrameDone);
    session.set_integrity_mode(true).unwrap();
    let query = MdChainQuery::default();
    assert_eq!(session.md_transfer_chains(&query), Err(DebugError::Refused));
    for enabled in [true, false] {
        assert_eq!(
            session.md_set_transfer_chains(enabled),
            Err(DebugError::Refused)
        );
    }
}

#[test]
fn short_history_evicts_old_writers_and_resets_after_edits() {
    use top_host_api::provenance::ChainStopReason;
    let mut session = stops::serial(
        &dma_fixture::cartridge(),
        dma_fixture::receiver(true, 0x2600_0100, 0x0600_0206, 0x9601),
    );
    arm_transfers(&mut session, 2);
    assert_eq!(run(&mut session), RunOutcome::FrameDone);
    let log = history(&mut session);
    assert_eq!(log.counters.evicted, 10);
    assert_eq!(log.drains_evicted, 2);
    assert_eq!(log.records[0].transfer.destination.span.start, 0x202);
    assert_eq!(log.records[1].transfer.destination.span.start, 0x200);
    let probe = session.probe().unwrap();
    let view = probe.transfer_provenance().unwrap().view().unwrap();
    let chain = view
        .trace_chain(log.records[1].transfer.destination.span, None, 4)
        .unwrap();
    assert_eq!(chain.stop, ChainStopReason::TruncatedByLoss);
    probe
        .edit_memory(SH_MASTER_SPACE, 0x0600_0200, &[0xff])
        .unwrap();
    let empty = history(&mut session);
    assert!(empty.segment > log.segment);
    assert!(empty.records.is_empty() && empty.drains.is_empty());
    assert!(!empty.counters.has_loss());
}

#[test]
fn indexed_jump_requires_the_z80_opcode_after_the_prefix() {
    for (offset, expected) in [(7, true), (5, false)] {
        let program = [
            0xdd, 0x21, 8, 0, // LD IX,8
            0xdd, 0xe9, 0, 0, // JP (IX), padding
            0x3e, 0, 0x32, offset, 0, 0x76, // Clear padding or E9, then HALT.
        ];
        let cart = stops::cartridge_with_z80(&program);
        let mut session = stops::serial(&cart, stops::firmware());
        session
            .probe()
            .unwrap()
            .md_ext_mut()
            .unwrap()
            .md_start_edges(top_host_api::CdlConfig {
                cpus: TraceCpuMask::Z80,
            })
            .unwrap();
        assert_eq!(run(&mut session), RunOutcome::FrameDone);
        let probe = session.probe().unwrap();
        let cut = probe.md_ext().unwrap().md_edge_cut().unwrap();
        let observed = cut
            .edges
            .iter()
            .any(|edge| edge.key.origin.logical() == 4 && edge.key.destination.logical() == 8);
        // The Main CPU upload fills the sparse history before JP (IX).
        // Its whole-store transfer proof must not invent an overlay.
        let history = probe.md_ext().unwrap().md_overlays().unwrap();
        assert!(history.lost_continuity);
        assert!(
            cut.view
                .records()
                .iter()
                .zip(&cut.origins)
                .any(|(row, origin)| {
                    row.logical == 4
                        && matches!(
                            row.kind,
                            top_host_api::evidence::EvidenceKind::Instruction { .. }
                        )
                        && origin.generation.is_none()
                })
        );
        assert_eq!(observed, expected);
        assert_eq!(cut.unavailable, u64::from(!expected));
    }
}

#[test]
fn observed_sh_transfers_survive_a_stop_in_the_slot_without_changing_machine_state() {
    use top_host_api::{CdlConfig, MdProbeExt, evidence::EdgeKind};
    let load = || stops::serial(&stops::edge_cartridge(), stops::edge_firmware());
    let mut plain = load();
    assert_eq!(run(&mut plain), RunOutcome::FrameDone);
    let mut session = load();
    let probe = session.probe().unwrap();
    let config = CdlConfig {
        cpus: probe.trace_cpus(),
    };
    probe.md_ext_mut().unwrap().md_start_edges(config).unwrap();
    let rule = probe.set_rule(pc_rule(SH_MASTER, 12)).unwrap();
    next_stop(&mut session);
    let probe = session.probe().unwrap();
    assert!(
        probe
            .md_ext()
            .unwrap()
            .md_edge_cut()
            .unwrap()
            .edges
            .iter()
            .all(|e| e.key.origin.scope().plane().producer.0 != 3)
    );
    probe.clear_rule(rule).unwrap();
    assert_eq!(run(&mut session), RunOutcome::FrameDone);
    assert_eq!(session.state_hash().unwrap(), plain.state_hash().unwrap());
    assert_eq!(session.digests(), plain.digests());
    let probe = session.probe().unwrap();
    let cut = probe.md_ext().unwrap().md_edge_cut().unwrap();
    for (id, store) in [(3, 14), (4, 15)] {
        for (from, to, kind) in [
            (10, 0x20, EdgeKind::Call),
            (0x20, 14, EdgeKind::Return),
            (16, 0x30, EdgeKind::Jump),
            (0x32, 0x40, EdgeKind::Call),
            (0x40, 0x36, EdgeKind::Return),
            (0x38, 0x48, EdgeKind::Jump),
        ] {
            let edge = cut
                .edges
                .iter()
                .find(|e| {
                    e.key.origin.scope().plane().producer.0 == id && e.key.origin.logical() == from
                })
                .unwrap();
            assert_eq!(edge.count, 1);
            assert_eq!(edge.key.kind, kind);
            for (endpoint, pc) in [
                (edge.key.origin, from),
                (edge.delay_slot.unwrap(), from + 2),
                (edge.key.destination, to),
            ] {
                assert_eq!(endpoint.scope().plane().store.0, store);
                assert_eq!(endpoint.scope().plane().producer.0, id);
                assert_eq!((endpoint.logical(), endpoint.physical_offset()), (pc, pc));
            }
        }
    }
    let lease = cut.access;
    probe.clear_cdl().unwrap();
    assert!(lease.upgrade().is_none());
    let empty = probe.md_ext().unwrap().md_edge_cut().unwrap();
    assert!(empty.edges.is_empty());
    assert_eq!((empty.evicted, empty.lost), (0, 0));
    probe.set_cdl_logging(None).unwrap();
    assert!(matches!(
        probe.md_ext().unwrap().md_edge_cut(),
        Err(DebugError::Unsupported)
    ));
    probe.md_ext_mut().unwrap().md_start_edges(config).unwrap();
    assert!(
        probe
            .md_ext()
            .unwrap()
            .md_edge_cut()
            .unwrap()
            .edges
            .is_empty()
    );
    let mut locked = load();
    locked.set_integrity_mode(true).unwrap();
    assert_eq!(locked.md_start_edges(config), Err(DebugError::Refused));
    assert!(matches!(locked.md_edge_cut(), Err(DebugError::Refused)));
}

#[test]
fn illegal_sh_slot_cancels_jump_and_rte_uses_its_own_slot() {
    use top_host_api::{CdlConfig, evidence::EdgeKind};
    let mut bios = fixture::firmware();
    for (rom, sp) in [
        (&mut bios.master[..], 0x0603_f000_u32),
        (&mut bios.slave[..], 0x0603_e000),
    ] {
        rom[4..8].copy_from_slice(&sp.to_be_bytes());
        // JMP @R1 to $20 with a forbidden RTS in the slot. Vector 6
        // saves the intended destination, so only RTE can reach it.
        rom[8..14].copy_from_slice(&[0xe1, 0x20, 0x41, 0x2b, 0, 0x0b]);
        rom[0x18..0x1c].copy_from_slice(&0x30_u32.to_be_bytes());
        rom[0x20..0x22].copy_from_slice(&0x001b_u16.to_be_bytes());
        rom[0x30..0x34].copy_from_slice(&[0, 0x2b, 0, 9]);
    }
    let mut session = stops::serial(&stops::cartridge(), bios);
    let probe = session.probe().unwrap();
    let cpus = trace_mask(probe, &[SH_MASTER, SH_SLAVE]);
    probe
        .md_ext_mut()
        .unwrap()
        .md_start_edges(CdlConfig { cpus })
        .unwrap();
    assert_eq!(run(&mut session), RunOutcome::FrameDone);
    let cut = session
        .probe()
        .unwrap()
        .md_ext()
        .unwrap()
        .md_edge_cut()
        .unwrap();
    assert_eq!(cut.edges.len(), 2);
    for edge in cut.edges {
        assert_eq!(edge.key.kind, EdgeKind::Return);
        assert_eq!(edge.key.origin.logical(), 0x30);
        assert_eq!(edge.delay_slot.unwrap().logical(), 0x32);
        assert_eq!(edge.key.destination.logical(), 0x20);
    }
}

#[test]
fn sh_code_windows_and_vector_bases_are_read_without_touching_the_machine() {
    use top_host_api::{CdlConfig, MdProbeExt, MdSh2Map, evidence::StoreId};
    let check = |maps: &[MdSh2Map; 2], producers: [u16; 2], sdram: StoreId| {
        for ((map, producer), vbr) in maps.iter().zip(producers).zip([0x0600_0000, 0x0600_1000]) {
            assert_eq!(map.producer.0, producer);
            assert_eq!(map.vbr, vbr);
            for address in [0x0600_0000, 0x2600_0000] {
                let window = map.windows.iter().find(|w| w.address == address).unwrap();
                assert_eq!(
                    (window.store, window.offset, window.len),
                    (sdram, 0, 0x4_0000)
                );
            }
            assert_eq!(map.windows.iter().filter(|w| w.address == 0).count(), 1);
        }
    };
    let (cart, vint) = stops::vector_cartridge();
    let load = || stops::serial(&cart, stops::vector_firmware(vint));
    let mut plain = load();
    assert_eq!(run(&mut plain), RunOutcome::FrameDone);
    let mut session = load();
    let cpus = session.probe().unwrap().trace_cpus();
    session.md_start_edges(CdlConfig { cpus }).unwrap();
    // Before the first instruction both tables are still in boot ROM.
    let reset = session.md_sh2_maps().unwrap();
    assert_eq!([reset[0].vbr, reset[1].vbr], [0; 2]);
    assert_eq!(run(&mut session), RunOutcome::FrameDone);
    let before = session.digests();
    let maps = session.md_sh2_maps().unwrap();
    assert_eq!(maps, session.md_sh2_maps().unwrap());
    assert_eq!(session.digests(), before);
    assert_eq!(before, plain.digests());
    check(&maps, [3, 4], StoreId(9));
    let handler = u64::from(vint) - 0x0200_0000;
    for map in &maps {
        let covers = map.windows.iter().any(|w| {
            w.store == StoreId(2)
                && w.address <= vint
                && vint + 4 <= w.address + w.len
                && u64::from(w.offset + (vint - w.address)) == handler
        });
        assert!(covers, "{map:?}");
    }
    assert_eq!(run(&mut plain), RunOutcome::FrameDone);
    assert_eq!(run(&mut session), RunOutcome::FrameDone);
    assert_eq!(session.digests(), plain.digests());
    session.set_integrity_mode(true).unwrap();
    assert_eq!(session.md_sh2_maps(), Err(DebugError::Refused));

    let mut joint = exact_cd_with(
        &[0x33fc, 1, 0xa1, 0x5100, 0x33fc, 3, 0xa1, 0x5100, 0x60fe],
        stops::vector_firmware(0x2000_0140),
    );
    assert_eq!(run(&mut joint), RunOutcome::FrameDone);
    let before = joint.digests();
    let maps = joint.md_sh2_maps().unwrap();
    assert_eq!(joint.digests(), before);
    check(&maps, [6, 7], StoreId(15));
    // No cartridge is inserted, so there is no program window.
    assert!(maps[0].windows.iter().all(|w| w.store != StoreId(2)));
    joint.set_integrity_mode(true).unwrap();
    assert_eq!(joint.md_sh2_maps(), Err(DebugError::Refused));
}
