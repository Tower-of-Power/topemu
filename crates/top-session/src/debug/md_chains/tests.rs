// SPDX-License-Identifier: MPL-2.0
use super::*;
use alloc::vec;
use top_cheats::{Patch, Patches};
use top_core::{
    ApplyClass, VdpDmaKind, VdpSpace,
    observe::{CycleReq, MarsDmaUnit, mcd::WordLane},
};
use top_host_api::{MdCdcSource, MdChainEnd as End, MdChainHopKind as Kind, MdTransferChain};

/// `MOVE.W (A0)+,(A1)+`
const MOVE: u16 = 0x32d8;
/// Selected disc of every test history.
const DISC: Option<u32> = Some(1);
/// `MOVE.W #imm,abs.L`
const STORE: u16 = 0x33fc;
const COPY: Kind = Kind::CpuCopy(MdChainCpu::Main);
const DREQ: Kind = Kind::Sh2Dma {
    chip: 0,
    channel: 0,
};
const AUTO: Kind = Kind::Sh2Dma {
    chip: 0,
    channel: 1,
};

/// A recorder fed by hand, one edge per step.
struct Rig {
    recorder: Recorder,
    pass: Option<Box<Pass>>,
    edge: u64,
    beats: u32,
}

impl Rig {
    fn new(cd: bool) -> Self {
        Self::with(Flow::new(), cd, STEPS)
    }

    fn with(flow: Flow, cd: bool, steps: usize) -> Self {
        let mut recorder = Recorder::default();
        recorder.start(Time::md(0), cd);
        let log = recorder.log.as_mut().unwrap();
        *log.flow = flow;
        log.pass = Some(Box::new(Pass::new(cd, steps)));
        let pass = recorder.begin(Time::md(0), Vec::new);
        Self {
            recorder,
            pass,
            edge: 0,
            beats: 0,
        }
    }

    fn at(&mut self) -> Time {
        self.edge += 1;
        Time::md(self.edge)
    }

    fn pass(&mut self) -> &mut Pass {
        self.pass.as_mut().unwrap()
    }

    /// Retain the pass and open the next one.
    fn settle(&mut self) -> Time {
        let cut = self.at();
        self.recorder.retain(cut, cut, DISC, self.pass.take());
        self.pass = self.recorder.begin(cut, Vec::new);
        cut
    }

    fn view(&mut self, query: &MdChainQuery) -> MdTransferChains {
        let cut = self.settle();
        self.recorder.view(cut, query).unwrap()
    }

    fn chains(&mut self, store: MdChainStore) -> Vec<MdTransferChain> {
        self.view(&of(store)).chains
    }

    fn insn(&mut self, pc: u32, opcode: u16) {
        let at = self.at().edge;
        let pass = self.pass();
        pass.probe(&ProbeEvent::Insn { master: 0, pc, at });
        pass.bytes(0, pc, &opcode.to_be_bytes());
    }

    fn rom(&mut self, offset: u32, data: u32) {
        let at = self.at().edge;
        let req = CycleReq {
            addr: offset,
            size: Size::Word,
            ..CycleReq::default()
        };
        self.pass().origin(&MdOrigin::Cartridge {
            req,
            at,
            data,
            status: CycleStatus::Ok,
            lanes: [0, 1].map(|lane| MdCartByte::Program {
                offset: offset + lane,
                bank: None,
            }),
        });
    }

    fn ram(&mut self, offset: u16, value: u16) {
        let at = self.at();
        self.pass().ram_write(MdRamWrite {
            master: 0,
            storage: MdRam::Work,
            address: 0xff_0000 + u32::from(offset),
            offset,
            lanes: 3,
            value,
            at,
        });
    }

    /// Copy cartridge words to Work RAM with one instruction.
    fn load(&mut self, pc: u32, from: u32, to: u16, words: u16) {
        for word in 0..words {
            self.insn(pc, MOVE);
            self.rom(from + u32::from(word) * 2, 0x1100 + u32::from(word));
            self.ram(to + word * 2, 0x1100 + word);
        }
    }

    fn vdp(&mut self, event: impl FnOnce(Time) -> VdpFifoEvent) {
        let at = self.at();
        self.pass().vdp(event(at));
    }

    fn arm(&mut self, pc: u32, kind: VdpDmaKind) {
        self.insn(pc, STORE);
        self.vdp(|at| VdpFifoEvent::DmaStart {
            master: 0,
            kind,
            source: 0,
            dest_space: Some(VdpSpace::Vram),
            dest_address: 0,
            length_beats: 1,
            increment: 2,
            at,
        });
    }

    /// One bus DMA word, on its way to VRAM word `to`.
    fn beat(&mut self, address: u32, work_offset: Option<u16>, to: u32) {
        self.vdp(|at| VdpFifoEvent::DmaSample {
            address,
            work_offset,
            cart: [MdCartByte::Unknown; 2],
            at,
        });
        self.vdp(|at| VdpFifoEvent::Enqueue {
            master: VDP_DMA,
            source: Some(address),
            dest_space: None,
            dest_address: 0,
            code: 0,
            value: 0,
            fifo_count: u8::MAX,
            at,
        });
        for done in [false, true] {
            self.vdp(|at| VdpFifoEvent::Pop {
                registers: [0; 24],
                space: Some(VdpSpace::Vram),
                offset: to + u32::from(!done),
                lanes: 1,
                value: 0,
                entry_complete: done,
                fifo_count: u8::from(!done),
                at,
            });
        }
    }

    /// Bus DMA from Work RAM to VRAM.
    fn show(&mut self, pc: u32, from: u16, to: u32, words: u16) {
        self.arm(pc, VdpDmaKind::Bus);
        for word in 0..words {
            let offset = from + word * 2;
            let address = 0xff_0000 + u32::from(offset);
            self.beat(address, Some(offset), to + u32::from(word) * 2);
        }
    }

    /// Four bytes of a sector to 2M Word RAM through the CDC.
    fn disc(&mut self, lba: i32, to: u32) {
        for index in 0..4 {
            let at = self.at();
            self.pass().cdc(CdcEvent::Store {
                at,
                lba,
                user: Some(16),
                index,
                ring: index,
            });
        }
        let at = self.at();
        self.pass().cdc(CdcEvent::Trigger {
            at,
            destination: 7,
            ring: 0,
            length: 4,
        });
        for fetch in 0..4 {
            let at = self.at();
            let latched = fetch % 2 == 1;
            self.pass().cdc(CdcEvent::Strobe {
                at,
                destination: 7,
                fetch,
                fetched: 1,
                buffered: 0,
                latched,
            });
            if latched {
                let at = self.at();
                self.pass().cdc(CdcEvent::Commit {
                    at,
                    store: mcd::WORD,
                    offset: to + u32::from(fetch) - 1,
                    interleaved: false,
                });
            }
        }
    }

    /// Two bytes of a sector to PCM wave RAM through the CDC.
    fn wave(&mut self, lba: i32, to: u32) {
        for index in 0..2 {
            let at = self.at();
            self.pass().cdc(CdcEvent::Store {
                at,
                lba,
                user: Some(16),
                index,
                ring: index,
            });
        }
        let at = self.at();
        self.pass().cdc(CdcEvent::Trigger {
            at,
            destination: 4,
            ring: 0,
            length: 2,
        });
        for fetch in 0..2 {
            let at = self.at();
            self.pass().cdc(CdcEvent::Strobe {
                at,
                destination: 4,
                fetch,
                fetched: 1,
                buffered: 0,
                latched: true,
            });
            let at = self.at();
            self.pass().cdc(CdcEvent::Commit {
                at,
                store: mcd::PCM,
                offset: to + u32::from(fetch),
                interleaved: false,
            });
        }
    }

    /// `source` writes zero to a byte of PCM wave RAM.
    fn clear(&mut self, source: u8, addr: u32) {
        let at = self.at();
        let effect = Apply {
            source: SourceId::Master(source),
            class: ApplyClass::Change,
            at,
            order: 0,
            addr,
            written: 0,
            sampled: 0,
            status: CycleStatus::Ok,
        };
        self.pass().applied(Storage::CdWaveRam as u16, &effect);
    }

    fn reset(&mut self, master: u8) {
        let at = self.at().edge;
        self.pass().probe(&ProbeEvent::Accept {
            master,
            kind: InputKind::Reset,
            at,
        });
    }

    /// Main or the VDP reads a word of 2M Word RAM.
    fn word(&mut self, master: u8, offset: u32, data: u32) {
        let at = self.at();
        self.pass().word(&WordAccess {
            req: CycleReq {
                master,
                addr: 0x20_0000 + offset,
                size: Size::Word,
                ..CycleReq::default()
            },
            at,
            data,
            view: WordView::Linear,
            bank: None,
            priority: 0,
            lanes: [0, 1].map(|lane| {
                Some(WordLane {
                    offset: offset + lane,
                    mask: 0xff,
                    packed: 0,
                })
            }),
        });
    }

    fn strobe(&mut self, store: StoreId, offset: u32, data: u32) -> MarsTransfer {
        let at = self.at().edge;
        MarsTransfer {
            at,
            commit: at,
            master: 0,
            seq: 0,
            address: 0xa1_5112,
            store,
            offset,
            size: Size::Word,
            lanes: 3,
            write: true,
            data,
            unit: None,
        }
    }

    /// Main pushes a word into the DREQ FIFO.
    fn push(&mut self, slot: u32, data: u32) {
        let beat = self.strobe(mars::FIFO, slot * 2, data);
        self.pass().mars(beat);
    }

    /// The master SH-2's DMAC moves one word. Its write commits `delay`
    /// edges later.
    fn dmac(&mut self, channel: u8, from: (StoreId, u32), to: (StoreId, u32), delay: u64) {
        let unit = Some(MarsDmaUnit {
            channel,
            control: 0x5601,
            request: 0,
        });
        for (write, (store, offset)) in [(false, from), (true, to)] {
            self.beats += 1;
            let beat = self.strobe(store, offset, 0);
            let beat = MarsTransfer {
                commit: beat.at + if write { delay } else { 0 },
                master: SH_DMAC,
                seq: self.beats,
                address: 0x2600_0000 + offset,
                write,
                unit,
                ..beat
            };
            self.pass().mars(beat);
        }
    }
}

fn of(store: MdChainStore) -> MdChainQuery {
    MdChainQuery {
        store: Some(store),
        ..MdChainQuery::default()
    }
}

/// First destination byte, length, movers from the newest one, and the end.
fn brief(chain: &MdTransferChain) -> (u32, u32, Vec<Kind>, End) {
    for pair in chain.hops.windows(2) {
        assert!(pair[1].transfer < pair[0].transfer, "{chain:?}");
        assert_eq!(pair[0].source, Some(pair[1].destination), "{chain:?}");
        if let Some(read) = pair[0].sampled {
            assert!(pair[1].first.edge < read.edge, "{chain:?}");
        }
    }
    (
        chain.destination.start,
        chain.bytes,
        chain.hops.iter().map(|hop| hop.kind).collect(),
        chain.end,
    )
}

fn briefs(chains: &[MdTransferChain]) -> Vec<(u32, u32, Vec<Kind>, End)> {
    chains.iter().map(brief).collect()
}

fn origin(offset: u32) -> End {
    End::Origin(linear(MdChainStore::Program, offset))
}

fn sector(lba: i32, offset: u16) -> End {
    End::Disc(MdCdcSource {
        sector: 0,
        disc: DISC,
        lba,
        user: Some(16),
        offset,
    })
}

#[test]
fn cartridge_words_reach_vram_through_work_ram() {
    let mut rig = Rig::new(false);
    rig.load(0x200, 0x400, 0x100, 4);
    rig.show(0x300, 0x100, 0x40, 4);
    let chains = rig.chains(MdChainStore::Vram);
    assert_eq!(
        briefs(&chains),
        [(0x41, 8, vec![Kind::VdpDma, COPY], origin(0x400))]
    );
    let [dma, copy] = chains[0].hops[..] else {
        unreachable!()
    };
    assert_eq!((dma.pc, copy.pc), (Some(0x300), Some(0x200)));
    assert_eq!(dma.source, Some(linear(MdChainStore::WorkRam, 0x100)));
    assert_eq!(copy.source, Some(linear(MdChainStore::Program, 0x400)));
    assert_eq!((dma.length, copy.length), (8, 8));

    // Any part of it gives the matching part of the source.
    let part = MdChainQuery {
        range: Some(0x44..0x46),
        ..of(MdChainStore::Vram)
    };
    let chains = rig.view(&part).chains;
    assert_eq!(
        briefs(&chains),
        [(0x45, 2, vec![Kind::VdpDma, COPY], origin(0x404))]
    );
    assert_eq!((chains[0].hops[1].offset, chains[0].hops[1].length), (4, 8));
}

#[test]
fn an_overwrite_splits_what_is_read_later_and_nothing_read_before() {
    let mut rig = Rig::new(false);
    rig.load(0x200, 0x400, 0x100, 4);
    rig.insn(0x250, STORE);
    rig.ram(0x102, 0xbeef);
    rig.show(0x300, 0x100, 0x40, 4);
    let first = rig.chains(MdChainStore::Vram);
    let kinds = vec![Kind::VdpDma, COPY];
    let rows = briefs(&first);
    let [left, middle, right] = &rows[..] else {
        panic!("{first:?}")
    };
    assert_eq!(*left, (0x41, 2, kinds.clone(), origin(0x400)));
    assert_eq!(*right, (0x45, 4, kinds, origin(0x404)));
    assert_eq!((middle.0, middle.1), (0x43, 2));
    assert_eq!(middle.2, [Kind::VdpDma]);
    assert!(matches!(
        middle.3,
        End::CpuWrite {
            cpu: MdChainCpu::Main,
            pc: Some(0x250),
            ..
        }
    ));

    // The buffer is reused after the DMA.
    rig.load(0x280, 0x800, 0x100, 4);
    assert_eq!(rig.chains(MdChainStore::Vram), first);
}

#[test]
fn only_a_move_of_equal_words_counts_as_a_copy() {
    let mut rig = Rig::new(false);
    // Another value, another instruction and a register in between.
    rig.insn(0x200, MOVE);
    rig.rom(0x400, 0x1234);
    rig.ram(0x100, 0x1235);
    rig.insn(0x202, MOVE);
    rig.rom(0x402, 0x1234);
    rig.insn(0x204, STORE);
    rig.ram(0x102, 0x1234);
    // `MOVE.W (A0),D0`
    rig.insn(0x206, 0x3010);
    rig.rom(0x404, 0x1234);
    rig.ram(0x104, 0x1234);
    let query = MdChainQuery {
        min_hops: 0,
        range: Some(0xfe..0x106),
        ..of(MdChainStore::WorkRam)
    };
    let chains = rig.view(&query).chains;
    let ends: Vec<_> = chains
        .iter()
        .map(|chain| {
            assert!(chain.hops.is_empty());
            match chain.end {
                End::CpuWrite { pc, .. } => (chain.destination.start, chain.bytes, pc),
                End::Unresolved => (chain.destination.start, chain.bytes, None),
                other => panic!("{other:?}"),
            }
        })
        .collect();
    assert_eq!(
        ends,
        [
            (0xfe, 2, None),
            (0x100, 2, Some(0x200)),
            (0x102, 2, Some(0x204)),
            (0x104, 2, Some(0x206)),
        ]
    );
}

#[test]
fn disc_bytes_reach_vram_one_word_ram_beat_late() {
    let mut rig = Rig::new(true);
    rig.disc(20, 0x1000);
    rig.arm(0x300, VdpDmaKind::Bus);
    // The gate delivers the word it latched for the previous beat.
    for beat in 0..3 {
        rig.word(VDP_DMA, 0x1000 + beat * 2, 0);
        rig.beat(0x20_1000 + beat * 2, None, 0x40 + beat * 2);
    }
    // Later sectors reuse the buffer.
    rig.disc(21, 0x1000);
    let chains = rig.chains(MdChainStore::Vram);
    assert_eq!(
        briefs(&chains),
        [
            (0x41, 2, vec![Kind::VdpDma], End::Unresolved),
            (0x43, 4, vec![Kind::VdpDma, Kind::CdcDma], sector(20, 0)),
        ]
    );
    assert_eq!(
        chains[1].hops[0].source,
        Some(linear(MdChainStore::WordRam, 0x1000))
    );
    let word = rig.chains(MdChainStore::WordRam);
    let rows = briefs(&word);
    let [(0x1000, 4, kinds, End::Disc(source))] = &rows[..] else {
        panic!("{word:?}")
    };
    assert_eq!(kinds, &[Kind::CdcDma]);
    assert_eq!((source.lba, source.offset), (21, 0));
}

#[test]
fn cartridge_words_reach_the_framebuffer_through_the_fifo_and_sdram() {
    let mut rig = Rig::new(false);
    for i in 0..4 {
        rig.insn(0x200, MOVE);
        rig.rom(0x400 + i * 2, 0x2200 + i);
        rig.push(i, 0x2200 + i);
    }
    for i in 0..4 {
        rig.dmac(0, (mars::FIFO, i * 2), (mars::SDRAM, 0x100 + i * 2), 0);
    }
    // The first slot is in use again.
    rig.insn(0x240, STORE);
    rig.push(0, 0xbeef);
    for i in 0..4 {
        rig.dmac(1, (mars::SDRAM, 0x102 + i * 2), (mars::PAGE[1], i * 2), 3);
    }
    let sdram = rig.chains(MdChainStore::Sdram);
    assert_eq!(
        briefs(&sdram),
        [(0x100, 8, vec![DREQ, COPY], origin(0x400))]
    );
    assert_eq!(
        sdram[0].hops[0].source,
        Some(span(MdChainStore::DreqFifo, 0, MdChainLayout::Ring))
    );
    for _ in 0..3 {
        rig.at();
    }
    // One word past the end of what the FIFO brought.
    let frame = rig.chains(MdChainStore::Frame1);
    assert_eq!(
        briefs(&frame),
        [
            (0, 6, vec![AUTO, DREQ, COPY], origin(0x402)),
            (6, 2, vec![AUTO], End::Unresolved),
        ]
    );
    let hop = frame[0].hops[0];
    assert_eq!(hop.first.edge, hop.sampled.unwrap().edge + 4);
}

#[test]
fn disc_bytes_reach_sdram_through_word_ram_and_the_fifo() {
    let mut rig = Rig::new(true);
    rig.disc(30, 0x2000);
    for i in 0..2 {
        rig.insn(0x200, MOVE);
        rig.word(0, 0x2000 + i * 2, 0x55 + i);
        rig.push(i, 0x55 + i);
        rig.dmac(0, (mars::FIFO, i * 2), (mars::SDRAM, i * 2), 0);
    }
    let chains = rig.chains(MdChainStore::Sdram);
    assert_eq!(
        briefs(&chains),
        [(0, 4, vec![DREQ, COPY, Kind::CdcDma], sector(30, 0))]
    );
}

#[test]
fn a_loss_forgets_every_earlier_writer() {
    let mut rig = Rig::with(Flow::new(), false, 32);
    rig.load(0x200, 0x400, 0x100, 2);
    rig.settle();
    rig.show(0x300, 0x100, 0x40, 2);
    assert_eq!(rig.chains(MdChainStore::Vram)[0].hops.len(), 2);

    // Two steps per word.
    rig.load(0x200, 0x400, 0x200, 17);
    let view = rig.view(&of(MdChainStore::Vram));
    assert_eq!((view.dropped, view.gaps), (2, 1));
    assert!(view.chains.is_empty());
    rig.show(0x300, 0x100, 0x40, 1);
    rig.load(0x200, 0x400, 0x100, 1);
    rig.show(0x300, 0x100, 0x42, 1);
    assert_eq!(
        briefs(&rig.chains(MdChainStore::Vram)),
        [
            (0x41, 2, vec![Kind::VdpDma], End::Loss),
            (0x43, 2, vec![Kind::VdpDma, COPY], origin(0x400)),
        ]
    );
}

#[test]
fn evicted_and_deep_transfers_end_the_chain() {
    let mut rig = Rig::with(Flow::with_capacity(2), false, STEPS);
    rig.load(0x200, 0x400, 0x100, 1);
    rig.show(0x300, 0x100, 0x40, 1);
    rig.arm(0x380, VdpDmaKind::Copy);
    rig.vdp(|at| VdpFifoEvent::CopyRead {
        address: 0x40,
        offset: 0x41,
        at,
    });
    rig.vdp(|at| VdpFifoEvent::InternalCommit {
        kind: VdpDmaKind::Copy,
        registers: [0; 24],
        space: Some(VdpSpace::Vram),
        offset: 0x81,
        lanes: 1,
        value: 0x11,
        suppressed: false,
        at,
    });
    let query = MdChainQuery {
        range: Some(0x80..0x82),
        ..of(MdChainStore::Vram)
    };
    let view = rig.view(&query);
    assert_eq!((view.transfers, view.transfers_evicted), (3, 1));
    assert_eq!(
        briefs(&view.chains),
        [(0x81, 1, vec![Kind::VdpCopy, Kind::VdpDma], End::Evicted)]
    );
    assert_eq!(view.chains[0].hops[0].pc, Some(0x380));
    let shallow = MdChainQuery { depth: 1, ..query };
    assert_eq!(
        briefs(&rig.view(&shallow).chains),
        [(0x81, 1, vec![Kind::VdpCopy], End::Depth)]
    );
}

#[test]
fn pages_join_into_the_whole_list() {
    let mut rig = Rig::new(false);
    for i in 0..5 {
        rig.load(0x200, 0x400 + u32::from(i) * 0x20, 0x100 + i * 4, 1);
        rig.show(0x300, 0x100 + i * 4, 0x80 + u32::from(i) * 8, 1);
    }
    let cut = rig.settle();
    let whole = rig.recorder.view(cut, &MdChainQuery::default()).unwrap();
    assert_eq!((whole.chains.len(), whole.next), (10, None));
    let mut query = MdChainQuery {
        limit: 3,
        ..MdChainQuery::default()
    };
    let mut paged = Vec::new();
    loop {
        let page = rig.recorder.view(cut, &query).unwrap();
        paged.extend(page.chains);
        query.from = page.next;
        if query.from.is_none() {
            break;
        }
    }
    assert_eq!(paged, whole.chains);

    // Work RAM holds what one hop brought, and VRAM what two did.
    query = MdChainQuery {
        min_hops: 2,
        ..MdChainQuery::default()
    };
    let long = rig.recorder.view(cut, &query).unwrap();
    assert_eq!(long.chains, whole.chains[5..]);
    query = MdChainQuery {
        max_hops: 1,
        ..MdChainQuery::default()
    };
    let short = rig.recorder.view(cut, &query).unwrap();
    assert_eq!(short.chains, whole.chains[..5]);
    query.limit = 0;
    assert_eq!(
        rig.recorder.view(cut, &query),
        Err(DebugError::InvalidTarget)
    );
}

#[test]
fn a_rewound_suffix_leaves_no_trace() {
    let mut plain = Rig::new(false);
    let mut rewound = Rig::new(false);
    for rig in [&mut plain, &mut rewound] {
        rig.insn(0x200, MOVE);
        rig.rom(0x400, 0x1234);
    }
    let (edge, mark) = (rewound.edge, rewound.pass().mark());
    rewound.ram(0x100, 0xffff);
    rewound.load(0x280, 0x800, 0x100, 4);
    rewound.pass().rewind(&mark);
    rewound.edge = edge;
    for rig in [&mut plain, &mut rewound] {
        rig.ram(0x100, 0x1234);
    }
    let query = MdChainQuery::default();
    let view = plain.view(&query);
    assert_eq!(
        briefs(&view.chains),
        [(0x100, 2, vec![COPY], origin(0x400))]
    );
    assert_eq!(rewound.view(&query), view);
}

#[test]
fn a_stopped_history_stays_until_the_timeline_changes() {
    let mut rig = Rig::new(false);
    let query = MdChainQuery::default();
    rig.load(0x200, 0x400, 0x100, 2);
    let cut = rig.settle();
    let view = rig.recorder.view(cut, &query).unwrap();
    assert_eq!((view.running, view.chains.len()), (true, 1));
    // The machine ran on without the recorder.
    assert_eq!(
        rig.recorder.view(Time::md(99), &query),
        Err(DebugError::Unavailable)
    );
    rig.recorder.stop();
    rig.recorder.disturbed();
    assert!(rig.recorder.begin(Time::md(99), Vec::new).is_none());
    let frozen = rig.recorder.view(Time::md(99), &query).unwrap();
    let expected = MdTransferChains {
        running: false,
        ..view
    };
    assert_eq!(frozen, expected);
    rig.recorder.reset_timeline(Time::md(99));
    assert_eq!(
        rig.recorder.view(Time::md(99), &query),
        Err(DebugError::Unavailable)
    );

    rig.recorder.start(Time::md(99), false);
    let fresh = rig.recorder.view(Time::md(99), &query).unwrap();
    assert!(fresh.segment > frozen.segment && fresh.chains.is_empty());
    rig.recorder.disturbed();
    let restarted = rig.recorder.view(Time::md(99), &query).unwrap();
    assert!(restarted.running && restarted.segment > fresh.segment);
}

#[test]
fn a_write_from_before_the_capture_drains_without_a_producer() {
    let mut recorder = Recorder::default();
    recorder.start(Time::md(10), false);
    let pass = recorder.begin(Time::md(10), || {
        vec![Buffered {
            at: 12,
            store: mars::PAGE[0],
            start: 4,
            bytes: 2,
        }]
    });
    recorder.retain(Time::md(20), Time::md(20), None, pass);
    let query = MdChainQuery {
        min_hops: 0,
        range: Some(4..6),
        ..of(MdChainStore::Frame0)
    };
    let view = recorder.view(Time::md(20), &query).unwrap();
    assert_eq!(briefs(&view.chains), [(4, 2, vec![], End::Unresolved)]);
}

#[test]
fn a_cut_between_two_ticks_drains_the_framebuffer_by_the_drive_clock() {
    let mut rig = Rig::new(true);
    rig.edge = 9_990;
    rig.insn(0x200, STORE);
    rig.push(0, 0x55);
    rig.dmac(0, (mars::FIFO, 0), (mars::PAGE[0], 4), 100);
    rig.dmac(0, (mars::FIFO, 0), (mars::PAGE[0], 6), 1000);
    // A CD deadline stopped the machine. Its edge counts another clock.
    let cut = Time {
        domain: DomainId::Cd,
        edge: 3156,
    };
    let md = Time::md(10_171);
    rig.recorder.retain(cut, md, DISC, rig.pass.take());
    let query = of(MdChainStore::Frame0);
    let view = rig.recorder.view(cut, &query).unwrap();
    assert_eq!(view.cut, cut);
    let [chain] = &view.chains[..] else {
        panic!("{:?}", view.chains);
    };
    let (start, bytes, kinds, end) = brief(chain);
    assert_eq!((start, bytes, kinds), (4, 2, vec![DREQ]));
    assert!(matches!(
        end,
        End::CpuWrite {
            cpu: MdChainCpu::Main,
            pc: Some(0x200),
            ..
        }
    ));

    let segment = view.segment;
    let pass = rig.recorder.begin(cut, Vec::new);
    let cut = Time::md(12_000);
    rig.recorder.retain(cut, cut, DISC, pass);
    let view = rig.recorder.view(cut, &query).unwrap();
    assert_eq!((view.segment, view.chains.len()), (segment, 2));
}

#[test]
fn a_cheat_forgets_who_wrote_the_bytes_it_sets() {
    let mut rig = Rig::new(false);
    rig.load(0x200, 0x400, 0x100, 4);
    rig.load(0x200, 0x500, 0xfffe, 1);
    let work = of(MdChainStore::WorkRam);
    let cut = rig.settle();
    let before = rig.recorder.view(cut, &work).unwrap();
    // The second one would leave Work RAM, so it changes nothing.
    let patches = [0xff_0102, 0xff_ffff].map(|address| Patch::RamWord {
        address,
        value: 0x1101,
    });
    rig.recorder.patched(&Patches::from_patches(patches));
    // The machine has not run with it yet.
    assert_eq!(rig.recorder.view(cut, &work).unwrap(), before);
    rig.show(0x300, 0x100, 0x40, 4);
    assert_eq!(
        briefs(&rig.chains(MdChainStore::Vram)),
        [
            (0x41, 2, vec![Kind::VdpDma, COPY], origin(0x400)),
            (0x43, 2, vec![Kind::VdpDma], End::Unresolved),
            (0x45, 4, vec![Kind::VdpDma, COPY], origin(0x404)),
        ]
    );
    assert_eq!(
        briefs(&rig.chains(MdChainStore::WorkRam)),
        [
            (0x100, 2, vec![COPY], origin(0x400)),
            (0x104, 4, vec![COPY], origin(0x404)),
            (0xfffe, 2, vec![COPY], origin(0x500)),
        ]
    );
}

#[test]
fn only_a_source_can_be_relative_to_the_program_counter() {
    // `(d16,PC)` and `(d8,PC,Xn)` as the source, an immediate, and both
    // relative modes as the destination.
    let units = [0x32fa, 0x32fb, 0x32fc, 0x35d0, 0x37d0].map(|opcode| Move::decode(opcode).units);
    assert_eq!(units, [1, 1, 0, 0, 0]);
    let mut rig = Rig::new(false);
    rig.insn(0x200, 0x32fa);
    rig.rom(0x400, 0x1234);
    rig.ram(0x100, 0x1234);
    assert_eq!(
        briefs(&rig.chains(MdChainStore::WorkRam)),
        [(0x100, 2, vec![COPY], origin(0x400))]
    );
}

#[test]
fn a_pcm_reset_forgets_wave_ram_in_one_step() {
    let mut rig = Rig::new(true);
    rig.wave(20, 0x300);
    let moved = rig.chains(MdChainStore::PcmRam);
    assert_eq!(
        briefs(&moved),
        [(0x300, 2, vec![Kind::CdcDma], sector(20, 0))]
    );
    // The CDC's own writes report here too.
    rig.clear(4, 0);
    assert_eq!(rig.chains(MdChainStore::PcmRam), moved);
    for (lba, sub) in [(21, CD_SUB), (22, SUB)] {
        let steps = rig.pass().steps.len();
        for addr in 0..0x1_0000 {
            rig.clear(sub, addr);
        }
        assert_eq!(rig.pass().steps.len(), steps + 1);
        assert!(rig.chains(MdChainStore::PcmRam).is_empty());
        rig.wave(lba, 0x300);
        let rows = briefs(&rig.chains(MdChainStore::PcmRam));
        let [(0x300, 2, _, End::Disc(source))] = &rows[..] else {
            panic!("{rows:?}")
        };
        assert_eq!((source.lba, source.offset), (lba, 0));
    }
}

#[test]
fn a_reset_starts_the_history_over_where_it_fires() {
    let mut rig = Rig::new(false);
    rig.load(0x200, 0x400, 0x100, 2);
    let work = of(MdChainStore::WorkRam);
    let before = rig.view(&work);
    assert_eq!((before.transfers, before.chains.len()), (1, 1));

    // Neither the other processors nor a rewound run restart it.
    for master in [1, SUB] {
        rig.reset(master);
    }
    let (edge, mark) = (rig.edge, rig.pass().mark());
    rig.reset(0);
    rig.pass().rewind(&mark);
    rig.edge = edge;
    let kept = rig.view(&work);
    assert_eq!(
        (kept.segment, &kept.chains),
        (before.segment, &before.chains)
    );

    // One pass holds transfers from both sides of the reset.
    rig.load(0x200, 0x500, 0x200, 1);
    rig.push(0, 0x55);
    rig.dmac(0, (mars::FIFO, 0), (mars::PAGE[0], 4), 1);
    rig.dmac(0, (mars::FIFO, 0), (mars::PAGE[0], 8), 1000);
    let fired = rig.edge;
    rig.reset(0);
    rig.show(0x300, 0x100, 0x40, 1);
    rig.load(0x200, 0x600, 0x300, 1);
    let after = rig.view(&MdChainQuery::default());
    assert!(after.running && after.segment > before.segment);
    assert_eq!((after.revision, after.transfers), (1, 2));
    assert_eq!(
        briefs(&after.chains),
        [
            (0x300, 2, vec![COPY], origin(0x600)),
            (0x41, 2, vec![Kind::VdpDma], End::Unresolved),
        ]
    );
    let mut hops = after.chains.iter().flat_map(|chain| &chain.hops);
    assert!(hops.all(|hop| hop.first.edge > fired));

    // A framebuffer write from before it drains without a producer.
    rig.edge += 2000;
    let page = MdChainQuery {
        min_hops: 0,
        range: Some(4..10),
        ..of(MdChainStore::Frame0)
    };
    let drained = rig.view(&page);
    assert_eq!(drained.segment, after.segment);
    assert_eq!(briefs(&drained.chains), [(4, 6, vec![], End::Unresolved)]);
}

#[test]
fn hop_limits_count_past_the_depth_of_the_query() {
    let mut rig = Rig::new(false);
    rig.load(0x200, 0x400, 0x100, 1);
    rig.show(0x300, 0x100, 0x40, 1);
    let shallow = MdChainQuery {
        depth: 1,
        ..of(MdChainStore::Vram)
    };
    let cut = [(0x41, 2, vec![Kind::VdpDma], End::Depth)];
    assert_eq!(briefs(&rig.view(&shallow).chains), cut);
    let long = MdChainQuery {
        min_hops: 2,
        ..shallow.clone()
    };
    assert_eq!(briefs(&rig.view(&long).chains), cut);
    let short = MdChainQuery {
        max_hops: 1,
        ..shallow
    };
    assert!(rig.view(&short).chains.is_empty());
}

#[test]
fn the_word_ram_latch_outlives_a_dma() {
    let mut rig = Rig::new(true);
    rig.disc(20, 0x1000);
    for to in [0x40, 0x60] {
        rig.arm(0x300, VdpDmaKind::Bus);
        for offset in [0, 2] {
            rig.word(VDP_DMA, 0x1000 + offset, 0);
            rig.beat(0x20_1000 + offset, None, to + offset);
        }
    }
    let kinds = vec![Kind::VdpDma, Kind::CdcDma];
    assert_eq!(
        briefs(&rig.chains(MdChainStore::Vram)),
        [
            (0x41, 2, vec![Kind::VdpDma], End::Unresolved),
            (0x43, 2, kinds.clone(), sector(20, 0)),
            // The last word of the first DMA.
            (0x61, 2, kinds.clone(), sector(20, 2)),
            (0x63, 2, kinds, sector(20, 0)),
        ]
    );
}

#[test]
fn the_history_stays_within_its_documented_memory() {
    let (owners, rows) = flow::footprint();
    assert!(owners <= 47 << 20, "{owners}");
    assert!(rows <= 9 << 20, "{rows}");
    let steps = STEPS * size_of::<Step>();
    assert!(steps <= 32 << 20, "{steps}");
}
