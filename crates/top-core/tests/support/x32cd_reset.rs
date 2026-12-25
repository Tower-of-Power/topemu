// SPDX-License-Identifier: MPL-2.0
//! Exact board witnesses for crates/top-core/src/x32cd/mod.rs notes 6-7 and 12. Same-edge ordering is
//! the composition contract (U-0123), not a physical timing measurement.
use crate::{
    CD_BIOS_LEN, CdBios, CdBiosStatus, CdModel, CdRegion, Inspect, Rewind, RunOutcome, System,
    TableKind, Time,
    mcd::Boot,
    x32cd::{
        Profile, S32xCd,
        tests::{build, pending_links_power, power},
    },
};
use alloc::{vec, vec::Vec};
use core::convert::Infallible;
use top_bus::{Apply, Class, Event, Observer, SourceId};

type Tower = System<S32xCd>;

#[derive(Default, Clone)]
struct Trace {
    effects: Vec<Apply>,
    dma_grants: Vec<u64>,
}

impl Trace {
    fn dma(&self) -> Vec<Apply> {
        self.effects
            .iter()
            .copied()
            .filter(|e| e.source == SourceId::Master(5))
            .collect()
    }
}

impl Observer for Trace {
    type Reason = Infallible;
    const ENABLED: bool = true;
    fn event(&mut self, master: u8, event: &Event) {
        if master == 5
            && let Event::Cycle { grant, .. } = event
        {
            self.dma_grants.push(*grant);
        }
    }
    fn probe(&mut self, _: &top_bus::ProbeEvent, _: bool) -> top_bus::Flow<Infallible> {
        top_bus::Flow::Continue
    }
    fn apply(&mut self, storage: u16, e: &Apply) {
        // Ignore the per-resource MD callbacks that accompany each storage strobe.
        if storage < crate::Storage::Cartridge as u16 {
            return;
        }
        if matches!(
            (e.source, e.addr),
            (SourceId::Master(0), 0x02_0000..=0x03_ffff | 0xa1_2000..=0xa1_53ff)
                | (SourceId::Master(7), 0..=6 | 0xff_8000..=0xff_8032)
                | (SourceId::Master(3 | 4), 0..=12)
                | (SourceId::Master(5 | 6), _)
        ) {
            self.effects.push(*e);
        }
    }
}
impl Rewind for Trace {
    type Mark = (usize, usize);
    fn mark(&mut self) -> Self::Mark {
        (self.effects.len(), self.dma_grants.len())
    }
    fn rewind(&mut self, len: &Self::Mark) {
        self.effects.truncate(len.0);
        self.dma_grants.truncate(len.1);
    }
}

fn write(program: &mut Vec<u8>, addr: u32, data: u16) {
    // MOVE.W #data,abs.l or MOVE.B for a low lane.
    program.extend([if addr & 1 == 0 { 0x33 } else { 0x13 }, 0xfc]);
    program.extend(data.to_be_bytes());
    program.extend(addr.to_be_bytes());
}

fn machine(program: Vec<u8>, dma: bool) -> Tower {
    build_machine(program, dma, None)
}

fn machine_with_restart(program: Vec<u8>) -> Tower {
    // Provide a CD BIOS restart handler that writes a sentinel word to Work
    // RAM $FF2000 and idles cleanly after a button release.
    let mut bios = vec![0_u8; CD_BIOS_LEN];
    bios[..8].copy_from_slice(&[0, 0xff, 0xff, 0xf0, 0, 0, 4, 0]);
    let mut handler = Vec::new();
    write(&mut handler, 0xff_2000, 0xcafe);
    handler.extend([0x60, 0xfe, 0x4e, 0x71]);
    bios[0x400..0x400 + handler.len()].copy_from_slice(&handler);
    let cd = CdBios::new(
        bios.into(),
        CdRegion::Usa,
        CdModel::Model1,
        CdBiosStatus::Candidate,
    )
    .unwrap();
    build_machine(program, false, Some(cd))
}

fn build_machine(mut program: Vec<u8>, dma: bool, cd_bios: Option<CdBios>) -> Tower {
    let mut p = power(Boot::Disc, Profile::Exact);
    if let Some(cd) = cd_bios {
        p.firmware.cd = cd;
    }
    // Cold PC at $10, warm PC at the idle loop at $40.
    let mut rom = [0_u8; 0x54];
    for (i, word) in [0x10_u32, 0x603_f000, 0x40, 0x603_f000].iter().enumerate() {
        rom[4 * i..4 * i + 4].copy_from_slice(&word.to_be_bytes());
    }
    rom[0x40..0x44].copy_from_slice(&[0xaf, 0xfe, 0, 9]);
    rom[0x10..0x14].copy_from_slice(&[0xaf, 0xfe, 0, 9]);
    p.firmware.adapter.slave[..rom.len()].copy_from_slice(&rom);
    if dma {
        // Channel 0, fixed FIFO source, incrementing SDRAM destination.
        // Set SAR, DAR, TCR, CHCR, then DMAOR.DME. Wait in a private loop.
        for (i, op) in [
            0xd10c_u16, 0xd00d, 0x2102, 0xd00d, 0x1101, 0xe008, 0x1102, 0xd00c, 0x1103, 0xe001,
            0x110c, 0xaffe, 0x0009,
        ]
        .iter()
        .enumerate()
        {
            rom[16 + 2 * i..18 + 2 * i].copy_from_slice(&op.to_be_bytes());
        }
        for (i, word) in [0xffff_ff80_u32, 0x2000_4012, 0x2600_2100, 0x44e1]
            .iter()
            .enumerate()
        {
            rom[0x44 + 4 * i..0x48 + 4 * i].copy_from_slice(&word.to_be_bytes());
        }
    }
    p.firmware.adapter.master[..rom.len()].copy_from_slice(&rom);
    let mut s = build(p).unwrap();
    program.extend([0x60, 0xfe, 0x4e, 0x71]);
    s.machine
        .sys
        .md
        .seed_writer(&[0, 0xff, 0xff, 0xfc, 0, 0xff, 0x10, 0], &program);
    s
}

fn reach(s: &mut Tower, trace: &mut Inspect<Trace>, edge: u64) {
    let t = Time::md(edge);
    assert_eq!(s.run_until(trace, t, &mut s.slot()), RunOutcome::Reached(t));
}

fn pump(words: u16) -> Vec<u8> {
    let mut main = Vec::new();
    write(&mut main, 0xa1_5100, 3);
    write(&mut main, 0xa1_5110, 8);
    write(&mut main, 0xa1_5107, 4);
    for i in 0..words {
        write(&mut main, 0xa1_5112, 0x8123 + i);
    }
    main
}

#[test]
fn overlapping_sh_and_cd_grants_complete_cd_once_in_either_priority_order() {
    for reverse in [false, true] {
        let mut p = pending_links_power();
        p.board.reverse_priority = reverse;
        let mut s = build(p).unwrap();
        let mut trace = Inspect::trace(Trace::default(), TableKind::Exact);
        let mut recovery = s.slot();
        let effect = (0..262 * 10_260)
            .step_by(top_time::SH2_TICKS as usize)
            .find_map(|edge| {
                let t = Time::md(edge);
                assert_eq!(
                    s.run_until(&mut trace, t, &mut recovery),
                    RunOutcome::Reached(t)
                );
                let sys = &s.machine.sys;
                sys.slot.link.pair_comm_cycle.pending_effect()?;
                sys.expansion.link.main_effect()
            })
            .expect("overlapping SH COMM and Main CD gate grants");
        trace.obs.effects.clear();
        reach(&mut s, &mut trace, effect);
        assert_eq!(s.machine.sys.expansion.link.main_effect(), Some(effect));
        reach(&mut s, &mut trace, effect + 1);
        assert_eq!(s.machine.sys.expansion.link.main_effect(), None);
        reach(&mut s, &mut trace, effect + 21);
        let reads: Vec<_> = trace
            .obs
            .effects
            .iter()
            .filter(|e| e.addr == 0xa1_2002)
            .collect();
        assert_eq!(reads.len(), 1, "{:?}", trace.obs.effects);
        assert_eq!(reads[0].at, Time::md(effect));
    }
}

#[test]
fn vres_during_prg_grant_at_line_end_keeps_one_effect() {
    // Seven lines end on a Main clock. Start the RAM writer so the
    // external strobe of its first MOVE lands on that exact edge.
    let end = 7 * 10_260;
    let mut main = vec![];
    write(&mut main, 0x02_0020, 0x1234);
    let mut s = machine(main, false);
    s.machine
        .sys
        .md
        .start_writer(0xff_1000, 0xff_fffc, end - 16 * 21);
    let mut trace = Inspect::trace(Trace::default(), TableKind::Exact);
    reach(&mut s, &mut trace, end - 100);
    let mut start = s.slot();
    s.save(&mut start).unwrap();
    let grant = end - 4 * 21;
    for reset in [end, end - 1, end + 1, grant + 1, grant, grant - 1] {
        s.load(&mut start).unwrap();
        trace.obs = Trace::default();
        s.machine.sys.md.queue_reset_for_test(reset, true);
        reach(&mut s, &mut trace, end);
        assert!(trace.obs.effects.is_empty(), "{:?}", trace.obs.effects);
        let granted = reset >= grant;
        assert_eq!(
            s.machine.sys.expansion.link.main_effect(),
            granted.then_some(end),
            "reset at {reset}"
        );
        let mut pending = s.slot();
        s.save(&mut pending).unwrap();
        s.load(&mut pending).unwrap();
        reach(&mut s, &mut trace, end + 200);
        let m = &s.machine.sys;
        assert!(m.md.system_reset_asserted());
        assert_eq!(m.slot.link.map.vres_at, Some(reset));
        assert_eq!(m.slot.link.map.irq.levels(), [14; 2]);
        assert!(m.slot.link.map.released);
        assert_eq!(m.expansion.link.main_effect(), None);
        let writes: Vec<_> = trace
            .obs
            .effects
            .iter()
            .filter(|e| e.addr == 0x02_0020)
            .collect();
        assert_eq!(writes.len(), usize::from(granted));
        if !granted {
            continue;
        }
        assert_eq!((writes[0].at, writes[0].written), (Time::md(end), 0x1234));
    }
}

#[test]
fn sub_res0_then_sres_preserve_the_adapter_and_partial_fifo() {
    let mut main = pump(3);
    write(&mut main, 0xa1_2006, 0x1234);
    write(&mut main, 0xa1_2010, 0xbeef);
    write(&mut main, 0xa1_2001, 1);
    main.extend([0x4e, 0x71].repeat(60));
    write(&mut main, 0xa1_2001, 0);
    main.extend([0x4e, 0x71].repeat(60));
    write(&mut main, 0xa1_2001, 1);
    let mut s = machine(main, false);
    let mut sub = vec![0, 7, 0xff, 0xf0, 0, 0, 0, 8];
    write(&mut sub, 0xff_8030, 3);
    write(&mut sub, 0xff_8001, 0);
    // Read back timer, command and ready after RES0. Publish status
    // and block on Main-owned Word RAM until SRES is accepted.
    for addr in [0xff_8030_u32, 0xff_8010, 0xff_8000] {
        sub.extend([0x30, 0x39]);
        sub.extend(addr.to_be_bytes());
    }
    write(&mut sub, 0xff_8020, 0x5678);
    sub.extend([0x30, 0x39, 0, 8, 0, 0, 0x60, 0xfe]);
    s.machine.sys.expansion.island.blocks_mut(|b| {
        if b.id().key == 1 {
            assert!(b.write(0, &sub));
        }
    });
    let mut trace = Inspect::trace(Trace::default(), TableKind::Exact);
    reach(&mut s, &mut trace, 10_000);
    s.machine.sys.expansion.island.assert_sub_held();
    let mut slot = s.slot();
    s.save(&mut slot).unwrap();
    s.load(&mut slot).unwrap();
    reach(&mut s, &mut trace, 20_000);
    let sub_reads: Vec<_> = trace
        .obs
        .effects
        .iter()
        .filter(|e| e.source == SourceId::Master(7) && e.class == Class::Sample)
        .map(|e| (e.addr, e.sampled))
        .collect();
    let once = [
        (0, 7),
        (2, 0xfff0),
        (4, 0),
        (6, 8),
        (0xff_8030, 0),
        (0xff_8010, 0xbeef),
        (0xff_8000, 1),
    ];
    assert_eq!(sub_reads, once.repeat(2));
    let m = &s.machine.sys;
    assert!(m.slot.link.map.aden && m.slot.link.map.released);
    assert_eq!(m.slot.link.map.vres_at, None);
    m.slot.island.assert_sh_pins([1; 2], [0; 2]);
    let fifo = m.slot.island.cd_fifo();
    assert!(fifo.armed && !fifo.pin);
    assert_eq!((fifo.count, fifo.write, fifo.read), (5, 3, 0));
    assert_eq!(&fifo.blocks[0][..3], &[0x8123, 0x8124, 0x8125]);
}

#[test]
fn adapter_res_clears_irqs_but_keeps_queued_words_and_warm_vectors() {
    let mut main = pump(4);
    write(&mut main, 0xa1_5103, 3);
    write(&mut main, 0xa1_5100, 1);
    main.extend([0x4e, 0x71].repeat(60));
    write(&mut main, 0xa1_5100, 3);
    let mut s = machine(main, false);
    let mut trace = Inspect::trace(Trace::default(), TableKind::Exact);
    reach(&mut s, &mut trace, 5500);
    let m = &s.machine.sys;
    assert!(!m.slot.link.map.released);
    assert_eq!(m.slot.link.map.irq.command(), 0);
    m.slot.island.assert_sh_pins([2; 2], [0; 2]);
    let fifo = m.slot.island.cd_fifo();
    assert_eq!((fifo.count, fifo.ready, fifo.read), (4, 1, 0));
    assert!(fifo.armed && fifo.pin);
    reach(&mut s, &mut trace, 13000);
    assert!(s.machine.sys.slot.link.map.released);
    for chip in [3, 4] {
        let vectors: Vec<_> = trace
            .obs
            .effects
            .iter()
            .filter(|e| e.source == SourceId::Master(chip))
            .map(|e| e.addr)
            .collect();
        assert_eq!(vectors, [0, 4, 8, 12]);
    }
}

#[test]
fn vres_does_not_cancel_a_sampled_dma_word() {
    let mut s = machine(pump(4), true);
    let mut trace = Inspect::trace(Trace::default(), TableKind::Exact);
    let mut saved = s.slot();
    s.save(&mut saved).unwrap();
    reach(&mut s, &mut trace, 8000);
    let dma = trace.obs.dma();
    let grants = trace.obs.dma_grants.clone();
    assert_eq!(dma.len(), 8, "{:x?}", trace.obs.effects);
    assert_eq!(grants.len(), 8);
    assert_eq!(dma[0].addr, 0x2000_4012);
    assert_eq!(dma[1].addr, 0x2600_2100);
    for edge in [grants[0], dma[0].at.edge, grants[1], dma[1].at.edge] {
        for reset in [edge - 1, edge, edge + 1] {
            s.load(&mut saved).unwrap();
            trace.obs = Trace::default();
            s.machine.sys.md.queue_reset_for_test(reset, true);
            reach(&mut s, &mut trace, 8000);
            let m = &s.machine.sys;
            m.slot.island.assert_sh_pins([1; 2], [14; 2]);
            assert!(m.slot.link.map.released);
            assert_eq!(m.slot.island.cd_fifo().read, 4);
            let actual = trace.obs.dma();
            assert_eq!(actual, dma);
        }
    }
}

#[test]
fn res_revokes_dma_but_settles_physical_grants_once() {
    let mut s = machine(pump(4), true);
    let mut trace = Inspect::trace(Trace::default(), TableKind::Exact);
    let mut saved = s.slot();
    s.save(&mut saved).unwrap();
    reach(&mut s, &mut trace, 8000);
    let dma = trace.obs.dma();
    let grants = trace.obs.dma_grants.clone();
    assert_eq!(grants.len(), 8);
    let tick = u64::from(top_time::SH2_TICKS);
    for edge in [grants[0], dma[0].at.edge, grants[1], dma[1].at.edge] {
        for reset in [edge - tick, edge, edge + tick] {
            s.load(&mut saved).unwrap();
            trace.obs = Trace::default();
            reach(&mut s, &mut trace, reset);
            s.machine.sys.slot.island.receive_res(reset);
            reach(&mut s, &mut trace, reset + 1);
            let mut slot = s.slot();
            s.save(&mut slot).unwrap();
            s.load(&mut slot).unwrap();
            reach(&mut s, &mut trace, 8000);
            let expected = grants.partition_point(|&g| g < reset);
            let actual = trace.obs.dma();
            assert_eq!(actual, dma[..expected], "RES at {reset}, grants {grants:?}");
            let fifo = s.machine.sys.slot.island.cd_fifo();
            assert_eq!(usize::from(fifo.read), expected.div_ceil(2));
            assert_eq!((fifo.count, fifo.ready), (4, 1));
        }
    }
}

#[test]
fn reset_request_waits_for_main_to_accept_before_revoking_open_video() {
    let mut main = vec![];
    write(&mut main, 0xa1_5100, 3);
    write(&mut main, 0xa1_5200, 0x1234);
    let mut s = machine(main, false);
    let mut trace = Inspect::trace(Trace::default(), TableKind::Exact);
    let mut slot = s.slot();
    for at in (0..4000).step_by(21) {
        reach(&mut s, &mut trace, at);
        let cycle = &s.machine.sys.slot.link.comm_cycle;
        if cycle.req().addr != 0xa1_5200 || cycle.phase() != top_bus::RecordPhase::Granted {
            continue;
        }
        assert!(cycle.timing().end.is_none());
        s.machine.sys.md.queue_reset_for_test(at, true);
        for edge in [at + 1, at + 22, at + 43, at + 200, at + 400] {
            reach(&mut s, &mut trace, edge);
            s.save(&mut slot).unwrap();
            s.load(&mut slot)
                .unwrap_or_else(|e| panic!("reset {at}, restore {edge}: {e:?}"));
        }
        assert_eq!(
            s.machine.sys.slot.link.comm_cycle,
            top_bus::Transaction::default()
        );
        assert!(s.machine.sys.md.system_reset_asserted());
        assert!(!trace.obs.effects.iter().any(|e| e.addr == 0xa1_5200));
        return;
    }
    panic!("no open palette grant");
}

#[test]
fn natural_exhaustion_keeps_both_fifo_blocks_until_consumer_drain() {
    for abort in [false, true] {
        let mut main = pump(if abort { 5 } else { 8 });
        if abort {
            write(&mut main, 0xa1_5107, 0);
        }
        let mut s = machine(main, false);
        let mut trace = Inspect::trace(Trace::default(), TableKind::Exact);
        reach(&mut s, &mut trace, 8000);
        let fifo = s.machine.sys.slot.island.cd_fifo();
        assert!(!fifo.armed);
        if abort {
            assert_eq!(
                (fifo.count, fifo.ready, fifo.write, fifo.read),
                (3, 0, 0, 0)
            );
            assert!(!fifo.pin);
        } else {
            assert_eq!(
                (fifo.count, fifo.ready, fifo.write, fifo.read),
                (0, 3, 0, 0)
            );
            assert!(fifo.pin);
            assert_eq!(
                fifo.blocks,
                [
                    [0x8123, 0x8124, 0x8125, 0x8126],
                    [0x8127, 0x8128, 0x8129, 0x812a]
                ]
            );
        }
    }
}

#[test]
fn button_preserves_a_partly_written_fifo_block() {
    let mut s = machine_with_restart(pump(3));
    let mut trace = Inspect::trace(Trace::default(), TableKind::Exact);
    reach(&mut s, &mut trace, 5_000);
    let m = &s.machine.sys;
    assert!(m.slot.link.map.aden && m.slot.link.map.released);
    let fifo = m.slot.island.cd_fifo();
    assert!(fifo.armed && !fifo.pin);
    assert_eq!(
        (fifo.count, fifo.ready, fifo.write, fifo.read),
        (5, 0, 3, 0)
    );
    assert_eq!(&fifo.blocks[0][..3], &[0x8123, 0x8124, 0x8125]);
    assert_eq!(&s.work_ram()[0x2000..0x2002], &[0, 0]);

    let reset_edge = s.next_md_tick().edge;
    s.submit_soft_reset().unwrap();
    reach(&mut s, &mut trace, reset_edge + 1_000);
    assert!(s.machine.sys.md.system_reset_asserted());
    let mut slot = s.slot();
    s.save(&mut slot).unwrap();
    s.load(&mut slot).unwrap();

    // Past the 132-M68K-clock front-panel pulse (2,772 MD ticks).
    reach(&mut s, &mut trace, reset_edge + 4_500);
    let m = &s.machine.sys;
    assert!(!m.md.system_reset_asserted());
    assert_eq!(&s.work_ram()[0x2000..0x2002], &[0xca, 0xfe]);
    assert!(m.slot.link.map.aden && m.slot.link.map.released);
    assert_eq!(m.slot.link.map.vres_at, Some(reset_edge));
    assert_eq!(m.slot.link.map.irq.levels(), [14; 2]);
    m.slot.island.assert_sh_pins([1; 2], [14; 2]);
    let fifo = m.slot.island.cd_fifo();
    assert!(fifo.armed && !fifo.pin);
    assert_eq!(
        (fifo.count, fifo.ready, fifo.write, fifo.read),
        (5, 0, 3, 0)
    );
    assert_eq!(&fifo.blocks[0][..3], &[0x8123, 0x8124, 0x8125]);
}

#[test]
fn button_leaves_the_cd_side_running() {
    let mut main = Vec::new();
    write(&mut main, 0xa1_5100, 3);
    write(&mut main, 0xa1_2006, 0x1234);
    write(&mut main, 0xa1_2010, 0xbeef);
    write(&mut main, 0xa1_2001, 1);
    let mut s = machine_with_restart(main);
    // Sub increments D0 and writes it to status register $FF8020 continuously.
    let sub: &[u8] = &[
        0x00, 0x07, 0xff, 0xf0, // SP = $07FFF0
        0x00, 0x00, 0x00, 0x08, // PC = $000008
        0x70, 0x00, // MOVEQ #0, D0
        0x52, 0x40, // ADDQ.W #1, D0
        0x33, 0xc0, 0x00, 0xff, 0x80, 0x20, // MOVE.W D0, ($00FF8020).L
        0x60, 0xf6, // BRA.S -$0A (back to ADDQ.W)
    ];
    s.machine.sys.expansion.island.blocks_mut(|b| {
        if b.id().key == 1 {
            assert!(b.write(0, sub));
        }
    });
    let sub_writes = |obs: &Trace| -> Vec<u32> {
        obs.effects
            .iter()
            .filter(|e| {
                e.source == SourceId::Master(7) && e.class == Class::Change && e.addr == 0xff_8020
            })
            .map(|e| e.written)
            .collect()
    };

    let mut trace = Inspect::trace(Trace::default(), TableKind::Exact);
    reach(&mut s, &mut trace, 6_000);
    let before = sub_writes(&trace.obs);
    assert!(
        !before.is_empty(),
        "expected Sub writes before button: {:?}",
        trace.obs.effects
    );

    let reset_edge = s.next_md_tick().edge;
    let release_edge = reset_edge + 132 * u64::from(top_time::M68000_TICKS);
    s.submit_soft_reset().unwrap();
    reach(&mut s, &mut trace, reset_edge + 1_400);
    assert!(s.machine.sys.md.system_reset_asserted());
    let during = sub_writes(&trace.obs);
    assert!(
        during.len() > before.len(),
        "expected Sub writes during button pulse: before={} during={}",
        before.len(),
        during.len()
    );

    let mut slot = s.slot();
    s.save(&mut slot).unwrap();
    s.load(&mut slot).unwrap();
    reach(&mut s, &mut trace, release_edge + 3_000);

    let m = &s.machine.sys;
    assert!(!m.md.system_reset_asserted());
    assert_eq!(&s.work_ram()[0x2000..0x2002], &[0xca, 0xfe]);
    assert!(m.slot.link.map.aden && m.slot.link.map.released);
    assert_eq!(m.slot.link.map.vres_at, Some(reset_edge));
    assert_eq!(m.slot.link.map.irq.levels(), [14; 2]);
    m.slot.island.assert_sh_pins([1; 2], [14; 2]);

    // Sub fetched its reset vectors only once (at release), never on the button.
    let sub_vectors: Vec<_> = trace
        .obs
        .effects
        .iter()
        .filter(|e| e.source == SourceId::Master(7) && e.class == Class::Sample && e.addr <= 6)
        .map(|e| (e.addr, e.sampled))
        .collect();
    assert_eq!(sub_vectors, [(0, 7), (2, 0xfff0), (4, 0), (6, 8)]);

    // Sub kept publishing consecutive status values before, during and after
    // the front-panel button pulse.
    let after = sub_writes(&trace.obs);
    assert!(
        after.len() > during.len(),
        "expected Sub writes after button release: during={} after={}",
        during.len(),
        after.len()
    );
    let expected: Vec<_> = (1..=u32::try_from(after.len()).unwrap()).collect();
    assert_eq!(after, expected, "Sub counter restarted or skipped");
}

#[test]
fn res_during_pending_cd_prg_grant_settles_cd_grant_once() {
    let end = 7 * 10_260;
    let mut main = Vec::new();
    write(&mut main, 0x02_0020, 0x1234);
    let mut s = machine(main, false);
    s.machine
        .sys
        .md
        .start_writer(0xff_1000, 0xff_fffc, end - 16 * 21);
    let mut trace = Inspect::trace(Trace::default(), TableKind::Exact);
    reach(&mut s, &mut trace, end - 100);
    let mut start = s.slot();
    s.save(&mut start).unwrap();
    let grant = end - 4 * 21;
    let tick = u64::from(top_time::SH2_TICKS);
    for reset in [
        grant - tick,
        grant,
        grant + tick,
        end - tick,
        end,
        end + tick,
    ] {
        s.load(&mut start).unwrap();
        trace.obs = Trace::default();
        reach(&mut s, &mut trace, reset);
        s.machine.sys.slot.island.receive_res(reset);
        if reset <= end {
            reach(&mut s, &mut trace, end);
            assert!(trace.obs.effects.is_empty(), "{:?}", trace.obs.effects);
            assert_eq!(
                s.machine.sys.expansion.link.main_effect(),
                Some(end),
                "RES at {reset}"
            );
            let mut pending = s.slot();
            s.save(&mut pending).unwrap();
            s.load(&mut pending).unwrap();
        }
        reach(&mut s, &mut trace, end + 200);
        let m = &s.machine.sys;
        m.slot.island.assert_sh_pins([2; 2], [0; 2]);
        assert_eq!(m.expansion.link.main_effect(), None);
        let writes: Vec<_> = trace
            .obs
            .effects
            .iter()
            .filter(|e| e.addr == 0x02_0020)
            .collect();
        assert_eq!(writes.len(), 1, "RES at {reset}: {writes:?}");
        assert_eq!((writes[0].at, writes[0].written), (Time::md(end), 0x1234));
    }
}
