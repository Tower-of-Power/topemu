// SPDX-License-Identifier: MPL-2.0
use super::*;

const CONTROL: u32 = 0x00a1_5106;
const COUNT: u32 = 0x00a1_5110;
const FIFO: u32 = 0x00a1_5112;
const ABORT_CRC: u32 = 0xdc2f_9af0;
const FINAL_CRC: u32 = 0x848c_f298;
const END: u64 = 75_000;

pub(super) fn receiver(abort: bool) -> Vec<u8> {
    let mut code = vec![0, 0, 0, 8, 0x06, 3, 0xf0, 0];
    let mut pool = Vec::new();
    let load = |code: &mut Vec<u8>, pool: &mut Vec<_>, reg: u16, value: u32| {
        pool.push((code.len(), value));
        emit(code, &[0xd000 | reg << 8]);
    };
    for (address, value) in [
        (0xffff_ff80, 0x2000_4012), // SAR0, fixed FIFO port
        (0xffff_ff84, 0x2000_4020), // DAR0, increment across COMM
        (0xffff_ff88, 8),
        (0xffff_ff8c, 0x44e1),
    ] {
        load(&mut code, &mut pool, 1, address);
        load(&mut code, &mut pool, 0, value);
        emit(&mut code, &[0x2102]); // MOV.L R0,@R1
    }
    // Hold DMAOR clear until the MD publishes a destination metadata word.
    load(&mut code, &mut pool, 1, 0x2000_400e);
    emit(&mut code, &[0x6011, 0x2008, 0x89fc]); // MOV.W @R1,R0 / TST R0,R0 / BT
    load(&mut code, &mut pool, 2, 0xffff_ffb0);
    emit(&mut code, &[0xe001, 0x2202]);
    if abort {
        // Disable the channel after word four while the producer is paused.
        load(&mut code, &mut pool, 1, 0x2000_4026);
        emit(&mut code, &[0x6011, 0x2008, 0x89fc]);
        load(&mut code, &mut pool, 1, 0xffff_ff8c);
        emit(&mut code, &[0xe000, 0x2102]);
    }
    emit(&mut code, &[0x001b, 0x0009]); // SLEEP
    if code.len() & 3 != 0 {
        emit(&mut code, &[0x0009]);
    }
    for (pc, literal) in pool {
        code[pc + 1] = u8::try_from((code.len() - ((pc + 4) & !3)) / 4).unwrap();
        code.extend(literal.to_be_bytes());
    }
    code
}

fn machine(id: u64, abort: bool) -> System<S32x> {
    let mut writer = Vec::new();
    store(&mut writer, COUNT, 8, true);
    store(&mut writer, CONTROL, 4, true);
    for pushed in 0..=9 {
        if pushed != 0 {
            store(&mut writer, FIFO, 0x5100 + pushed, true);
        }
        // Sample 68S/FULL and the producer count after each prefix including zero.
        emit(&mut writer, &[0x3039, 0xa1, 0x5106, 0x3239, 0xa1, 0x5110]);
        if (abort && pushed == 4) || (!abort && pushed == 9) {
            store(&mut writer, 0xa1_510e, 0x2468, true);
            // Give the designated receiver time to drain and, for the abort, clear DE.
            emit(&mut writer, &[0x743c, 0x51ca, 0xfffe]); // MOVEQ #60,D2 / DBF D2,*
        }
    }
    // Hand the actual received words back to the MD and persist them in cartridge SRAM.
    store(&mut writer, CONTROL, 1, true);
    store(&mut writer, 0xa1_30f1, 1, false);
    for i in 0..8 {
        emit(&mut writer, &[0x33f9, 0xa1, 0x5120 + 2 * i, 0x20, 2 * i]);
    }
    emit(&mut writer, &[0x4e72, 0x2700]);
    let words: Vec<_> = writer
        .chunks_exact(2)
        .map(|p| u16::from_be_bytes([p[0], p[1]]))
        .collect();
    live_cart_image(id, &words, &receiver(abort), |cart| {
        cart[0x1b0..0x1bc].copy_from_slice(b"RA\xe0\x20\x00\x20\x00\x00\x00\x20\x00\x0f");
    })
}

fn crc32(bytes: &[u8]) -> u32 {
    let mut value = u32::MAX;
    for &byte in bytes {
        value ^= u32::from(byte);
        for _ in 0..8 {
            value = (value >> 1) ^ (0xedb8_8320 & 0u32.wrapping_sub(value & 1));
        }
    }
    !value
}

fn sram_crc(system: &System<S32x>) -> u32 {
    let mut crc = None;
    system.machine.sys.blocks(|block| {
        if block.id()
            == (top_state::MemId {
                path: *b"CART",
                key: 2,
            })
        {
            assert_eq!(block.len(), 16);
            crc = Some(crc32(block.bytes()));
        }
    });
    crc.unwrap()
}

#[test]
fn sram_crcs_follow_from_the_numbered_words() {
    // The 68000 copies COMM words 0-7 to SRAM: the DMAC delivered words
    // $5101.. into them, and COMM words it never reached stay zero.
    let image = |delivered: u16| {
        (1..=8u16)
            .flat_map(|i| (if i <= delivered { 0x5100 + i } else { 0 }).to_be_bytes())
            .collect::<Vec<u8>>()
    };
    assert_eq!(crc32(&image(8)), FINAL_CRC);
    assert_eq!(crc32(&image(4)), ABORT_CRC);
}

/// Strict reports other than pin samples: U-0205 (`DreqReset`) for the
/// receiver's pre-write polls of destination metadata `$2000400E` before the
/// 68000 writes `$A1510E`, U-0203 (`DreqCount`) for each count read inside a
/// partial block (prefixes 1-3 and 5-7), and after the consumer abort for the
/// forced 68S clear that discards the queued second block.
fn assert_strict_reports(trace: &Trace, abort: bool) {
    use top_bus::AdapterObservation::{DreqCount, DreqMask, DreqReset, DreqSignal, DreqStatus};
    let meta_write = trace
        .applies
        .iter()
        .find_map(|(_, a)| {
            (a.addr == 0x00a1_510e && a.class == top_bus::Class::Change).then_some(a.at.edge)
        })
        .expect("MD writes the destination metadata register");
    let resets: Vec<_> = trace
        .adapter
        .iter()
        .filter(|a| a.1 == DreqReset)
        .map(|&(_, _, addr, at)| (addr, at))
        .collect();
    assert!(
        !resets.is_empty(),
        "receiver polls $2000400E before the MD writes $A1510E"
    );
    assert!(
        resets
            .iter()
            .all(|&(addr, at)| addr == 0x2000_400e && at <= meta_write),
        "unexpected U-0205 report: {resets:?} (meta write at {meta_write})"
    );
    let reports: Vec<_> = trace
        .adapter
        .iter()
        .filter(|a| matches!(a.1, DreqMask | DreqStatus | DreqCount | DreqSignal))
        .map(|&(_, ob, addr, _)| (ob, addr))
        .collect();
    let mut expected = vec![(DreqCount, COUNT); 6];
    if abort {
        expected.push((DreqCount, CONTROL));
    }
    assert_eq!(reports, expected);
}

#[test]
fn live_dreq0_block_transitions_and_consumer_abort() {
    for abort in [false, true] {
        let make = |id| machine(id, abort);
        let mut fast = make(4);
        let mut observed = Inspect::trace(Trace::default(), TableKind::Fast);
        run(&mut fast, &mut observed, END);
        let trace = &observed.obs;
        let effects = |addr, class| {
            trace.applies.iter().filter_map(move |(_, a)| {
                (a.addr == addr && a.class == class).then_some((a.at.edge, a.sampled))
            })
        };
        let sample = top_bus::Class::Sample;
        let pops: Vec<_> = effects(0x2000_4012, sample).collect();
        let delivered: u32 = if abort { 4 } else { 8 };
        assert_eq!(
            pops.iter().map(|p| p.1).collect::<Vec<_>>(),
            (1..=delivered).map(|i| 0x5100 + i).collect::<Vec<_>>()
        );
        let status: Vec<_> = effects(CONTROL, sample).map(|p| p.1).collect();
        assert_eq!(
            status,
            (0..=9)
                .map(|i| if i < 8 {
                    4
                } else if abort {
                    0
                } else {
                    128
                })
                .collect::<Vec<_>>()
        );
        assert_eq!(
            effects(COUNT, sample).map(|p| p.1).collect::<Vec<_>>(),
            (0u32..=9)
                .map(|i| 8u32.saturating_sub(i))
                .collect::<Vec<_>>()
        );
        let pushes: Vec<_> = effects(FIFO, top_bus::Class::Change).map(|p| p.0).collect();
        let pins = trace.dreq_transitions(MasterSlot::SlaveDmac, top_bus::DreqChannel::Dreq0);
        let clock = |t| (t / 7 + 1) * 7;
        let grid = |t| (t / 350 + 1) * 350;
        let mut expected = vec![(grid(pushes[3]), true)];
        for (i, &(pop, _)) in pops.iter().enumerate() {
            let low = clock(pop);
            expected.push((low, false));
            if i + 1 < pops.len() {
                expected.push((clock(low), true));
            }
        }
        if abort {
            expected.push((grid(pushes[7]), true));
            let clear = effects(CONTROL, top_bus::Class::Change)
                .next_back()
                .unwrap()
                .0;
            expected.push((grid(clear), false));
        }
        assert_eq!(pins, expected);
        assert_strict_reports(trace, abort);
        let mut edges: Vec<_> = effects(FIFO, top_bus::Class::Change).map(|p| p.0).collect();
        edges.extend(pops.iter().map(|p| p.0));
        edges.extend(pins.iter().map(|p| p.0));
        let mut cuts: Vec<_> = edges
            .iter()
            .flat_map(|&e| [e - 1, e + 2])
            .filter(|t| !edges.contains(t))
            .collect();
        cuts.push(END);
        cuts.sort_unstable();
        cuts.dedup();
        let exact = interrupt_cuts(make, &cuts, |system, at| {
            if !abort && at > pushes[7] && at <= pops[3].0 + 2 {
                let mut fifo = system.machine.sys.slot.island.fifo;
                let req = CycleReq {
                    addr: CONTROL,
                    kind: CycleKind::Read,
                    size: Size::Word,
                    ..CycleReq::default()
                };
                let (control, _) = fifo.access(&req, &mut false, at);
                assert_eq!(control & 128 != 0, at <= pops[3].0, "FULL at {at}");
            }
            if at == END {
                assert_eq!(sram_crc(system), if abort { ABORT_CRC } else { FINAL_CRC });
            }
        });
        assert_eq!(trace.adapter, exact.adapter);
        assert_eq!(trace.applies, exact.applies);
    }
}

#[test]
fn sh_longword_across_count_and_fifo_pops_only_the_low_word() {
    let mut writer = Vec::new();
    store(&mut writer, COUNT, 8, true);
    store(&mut writer, CONTROL, 4, true);
    for value in 0x5101..=0x5104 {
        store(&mut writer, FIFO, value, true);
    }
    store(&mut writer, 0xa1_5120, 1, true);
    emit(&mut writer, &[0x60fe]);
    let words: Vec<_> = writer
        .chunks_exact(2)
        .map(|w| u16::from_be_bytes([w[0], w[1]]))
        .collect();
    let slave: Vec<_> = [
        0, 8, 0x0603, 0xf000, 0xd104, 0x6011, 0x2008,
        0x89fc, // poll the producer's COMM sentinel
        0xd203, 0x6322, 0x8521, // MOV.L @R2,R3 then MOV.W @(2,R2),R0
        0x001b, 0x0009, 0x0009, 0x2000, 0x4020, 0x2000, 0x4010,
    ]
    .into_iter()
    .flat_map(u16::to_be_bytes)
    .collect();
    let mut system = live_cart_boot(1, &words, &slave);
    run(&mut system, &mut Play, END);
    let regs = system.inspect_32x().sh[1].regs.r;
    assert_eq!(regs[3], 0x0004_5101);
    assert_eq!(regs[0], 0x5102);
}

/// A 68000 access whose effect lands on the edge of an SH-2 FIFO pop, or
/// `late_clocks` 68000 clocks after it. The FIFO starts full, with one word
/// left in the block that the pop releases.
///
/// The 68000 accesses the adapter only on its own clock grid, so the pop must
/// lie on that grid and the delay is a whole number of clocks. From a start on
/// the grid the program reaches its access after a constant time.
fn pop_against(md: &[u16], md_addr: u32, late_clocks: u64) -> (System<S32x>, Trace, u64) {
    let clock = u64::from(top_time::M68000_TICKS);
    let late = late_clocks * clock;
    // MOV.L #$20004012,R1 / 64 NOPs / MOV.W @R1,R0 / SLEEP. The NOPs leave room
    // for the 68000 to fetch its instruction before the pop.
    let mut slave = vec![0, 8, 0x0603, 0xf000, 0xd121];
    slave.extend([0x0009; 64]);
    slave.extend([0x6011, 0x001b, 0x0009, 0x2000, 0x4012]);
    let slave: Vec<_> = slave.into_iter().flat_map(u16::to_be_bytes).collect();
    let attempt = |start| {
        let mut system = live_cart_boot(1, md, &slave);
        let fifo = &mut system.machine.sys.slot.island.fifo;
        let mut access = |addr, kind, data| {
            let req = CycleReq {
                addr,
                kind,
                size: Size::Word,
                data,
                ..CycleReq::default()
            };
            fifo.access(&req, &mut false, 0).0
        };
        access(COUNT, CycleKind::Write, 16);
        access(CONTROL, CycleKind::Write, 4);
        for i in 1..=8 {
            access(FIFO, CycleKind::Write, 0x5100 + i);
        }
        for i in 1..=3 {
            assert_eq!(access(0x2000_4012, CycleKind::Read, 0), 0x5100 + i);
        }
        assert!(fifo.full());
        system
            .machine
            .sys
            .md
            .start_writer(0xff_1000, 0xff_fff0, start);
        let mut audit = Inspect::trace(Trace::default(), TableKind::Audit);
        run(&mut system, &mut audit, 20_000);
        let edge = |addr| {
            let mut hits = audit.obs.applies.iter().filter(|(_, a)| a.addr == addr);
            let edge = hits.next().expect("one access").1.at.edge;
            assert!(hits.next().is_none(), "a second access to {addr:x}");
            edge
        };
        let (pop, access) = (edge(0x2000_4012), edge(md_addr));
        (system, audit.obs, pop, access)
    };
    let (_, _, pop, latency) = attempt(0);
    assert_eq!(pop % clock, 0, "the pop is not on a 68000 clock edge");
    let start = (pop + late)
        .checked_sub(latency)
        .expect("the pop leaves room for the 68000 fetch");
    let (system, trace, pop, access) = attempt(start);
    assert_eq!(access, pop + late, "the 68000 access missed its edge");
    (system, trace, pop)
}

fn applied_at(trace: &Trace, edge: u64) -> Vec<(top_bus::SourceId, top_bus::Class, u32)> {
    trace
        .applies
        .iter()
        .filter(|(_, a)| a.at.edge == edge && [CONTROL, FIFO, 0x2000_4012].contains(&a.addr))
        .map(|(_, a)| (a.source, a.class, a.sampled))
        .collect()
}

#[test]
fn full_poll_on_the_edge_of_a_pop_samples_before_the_pop() {
    use top_bus::{Class::Sample, SourceId::Master};
    // MOVE.W $A15106,D0 / BRA.S *
    let poll = [0x3039, 0x00a1, 0x5106, 0x60fe];
    let (_, trace, pop) = pop_against(&poll, CONTROL, 0);
    assert_eq!(
        applied_at(&trace, pop),
        [(Master(0), Sample, 0x84), (Master(4), Sample, 0x5104)],
        "the tied poll still sees FULL and 68S"
    );
    let (_, trace, pop) = pop_against(&poll, CONTROL, 1);
    assert_eq!(applied_at(&trace, pop), [(Master(4), Sample, 0x5104)]);
    assert_eq!(
        applied_at(&trace, pop + u64::from(top_time::M68000_TICKS)),
        [(Master(0), Sample, 4)],
        "the pop released the block"
    );
}

#[test]
fn push_to_a_full_fifo_on_the_edge_of_a_pop_is_lost() {
    use top_bus::{AdapterObservation::DreqSignal, SourceId::Master};
    // MOVE.W #$5109,$A15112 / BRA.S *
    let push = [0x33fc, 0x5109, 0x00a1, 0x5112, 0x60fe];
    let lost = |trace: &Trace| {
        trace
            .adapter
            .iter()
            .any(|&(_, ob, addr, _)| ob == DreqSignal && addr == FIFO)
    };
    let (system, trace, pop) = pop_against(&push, FIFO, 0);
    let order: Vec<_> = applied_at(&trace, pop).iter().map(|a| a.0).collect();
    assert_eq!(order, [Master(0), Master(4)]);
    assert!(lost(&trace), "strict inspection reports the write at FULL");
    let view = system.machine.sys.slot.island.fifo.inspect();
    assert_eq!((view.count, view.write, view.read), (8, 0, 4));

    let (system, trace, _) = pop_against(&push, FIFO, 1);
    assert!(!lost(&trace));
    let view = system.machine.sys.slot.island.fifo.inspect();
    assert_eq!((view.count, view.write, view.read), (7, 1, 4));
    assert_eq!(view.blocks[0][0], 0x5109);
}
