// SPDX-License-Identifier: MPL-2.0
//! Native MD cartridge and Mega CD evidence (ADR-0084). A pass takes ownership of the
//! journal and only appends. Rewind restores its length and the CPU shadows.
//! Sparse flags change once, after discovery and disposable tie checks.

use super::md_overlays::{Journal, Pins};
use super::{M68K, M68K_SPACE, Z80, Z80_SPACE, evidence::SparseCdl};
use alloc::{sync::Arc, vec, vec::Vec};
use core::num::NonZeroU8;
use top_core::{
    Md, System, Time,
    cartridge::Mapper,
    observe::{MdCartByte as Byte, MdOrigin},
};
use top_host_api::{
    CdlConfig, MdEdgeCut, TraceCpuMask,
    evidence::{EvidenceImage, EvidenceOrigin},
};
use top_host_api::{
    DebugError,
    evidence::{
        CycleKind, CycleRole, CycleStatus, EvidenceBacking as Backing, EvidenceKey as Key,
        EvidenceKind as Kind, EvidencePart as Part, EvidencePlane, EvidenceRecord as Row,
        EvidenceView, MAX_BYTES, MAX_RECORDS, MAX_VIEW_BYTES, PhysicalSpan, ProducerDescriptor,
        ProducerId, ProducerKind, Size, StoreDescriptor, StoreId,
    },
};

pub(crate) const MAIN: ProducerId = ProducerId(1);
pub(crate) const SOUND: ProducerId = ProducerId(2);
pub(crate) const PROGRAM: StoreId = StoreId(2);
pub(crate) const SRAM: StoreId = StoreId(8);
pub(crate) const SUB: ProducerId = ProducerId(3);
pub(crate) const CDC: ProducerId = ProducerId(4);
pub(crate) const STAMP: ProducerId = ProducerId(5);
pub(crate) use top_core::observe::mcd::{BACKUP, BIOS, BRAM, PCM, PRG, WORD, WORK, ZRAM};
pub(crate) const CPUS: [ProducerDescriptor; 2] = [
    ProducerDescriptor {
        id: MAIN,
        name: "Main 68000",
        kind: ProducerKind::Cpu { isa: "m68000" },
        source: Some(M68K),
        space: M68K_SPACE,
        unit: NonZeroU8::MIN,
    },
    ProducerDescriptor {
        id: SOUND,
        name: "Sound Z80",
        kind: ProducerKind::Cpu { isa: "z80" },
        source: Some(Z80),
        space: Z80_SPACE,
        unit: NonZeroU8::MIN,
    },
];
pub(crate) const CD_PRODUCERS: [ProducerDescriptor; 5] = [
    CPUS[0],
    CPUS[1],
    ProducerDescriptor {
        id: SUB,
        name: "Sub 68000",
        kind: ProducerKind::Cpu { isa: "m68000" },
        source: Some(crate::SUB_68K),
        space: crate::SUB_68K_SPACE,
        unit: NonZeroU8::MIN,
    },
    ProducerDescriptor {
        id: CDC,
        name: "CDC DMA",
        kind: ProducerKind::Dma,
        source: Some(top_host_api::SourceId(9)),
        space: crate::WORD_RAM_SPACE,
        unit: NonZeroU8::MIN,
    },
    ProducerDescriptor {
        id: STAMP,
        name: "Stamp ASIC",
        kind: ProducerKind::Device,
        source: Some(top_host_api::SourceId(10)),
        space: crate::WORD_RAM_SPACE,
        unit: NonZeroU8::MIN,
    },
];
// Up to six outstanding samples per shadow, including the trace-only
// shadow, retained state, pass and both nested rewind marks. Reserve extra
// headroom for split lanes and temporary admission.
const LIMIT: usize = MAX_RECORDS - 128;
const _: () =
    assert!(SparseCdl::MAX_PAYLOAD_BYTES + MAX_VIEW_BYTES + 16 * size_of::<Shadow>() <= MAX_BYTES);

pub(crate) fn writable_program(mapper: Mapper) -> bool {
    matches!(
        mapper,
        Mapper::MegaSdSsf2
            | Mapper::MegaSdWritable
            | Mapper::EverDriveX
            | Mapper::EverDrivePro
            | Mapper::EverDriveV2
    )
}

pub(super) struct Log {
    pub sparse: SparseCdl<'static>,
    retained: usize,
    pins: core::cell::OnceCell<Result<Pins, DebugError>>,
    rows: Vec<Row>,
    shadow: Shadow,
    ranks: [u8; 2],
}

impl Log {
    pub fn new(system: &System<Md>, edges: bool) -> Result<Self, DebugError> {
        let len = system.debug_cart_rom().map_or(0, <[u8]>::len);
        let sram = system.debug_cart_sram().map_or(0, <[u8]>::len);
        let mut stores = vec![];
        if len != 0 {
            stores.push(StoreDescriptor {
                id: PROGRAM,
                name: "Cartridge program",
                byte_len: len as u64,
            });
        }
        if sram != 0 {
            stores.push(StoreDescriptor {
                id: SRAM,
                name: "Parallel SRAM",
                byte_len: sram as u64,
            });
        }
        for (id, name, len) in [
            (WORK, "Work RAM", system.work_ram().len()),
            (ZRAM, "Sound RAM", system.sound_ram().len()),
        ] {
            stores.push(StoreDescriptor {
                id,
                name,
                byte_len: len as u64,
            });
        }
        stores.sort_unstable_by_key(|s| s.id);
        let planes: Vec<_> = CPUS
            .iter()
            .flat_map(|cpu| {
                stores.iter().map(move |s| EvidencePlane {
                    producer: cpu.id,
                    store: s.id,
                })
            })
            .collect();
        let writable = system
            .cartridge_board()
            .is_ok_and(|board| writable_program(board.mapper));
        let writes: Vec<_> = stores
            .iter()
            .map(|s| s.id)
            .filter(|&id| id != PROGRAM || writable)
            .collect();
        Ok(Self {
            sparse: SparseCdl::with_dictionary(&CPUS, stores.into(), planes.into(), writes.into())?,
            retained: 0,
            pins: core::cell::OnceCell::new(),
            rows: Vec::with_capacity(if edges {
                super::md_edges::ROW_LIMIT
            } else {
                LIMIT
            }),
            shadow: Shadow {
                edges,
                ..Shadow::default()
            },
            ranks: [system.debug_md_rank(0), system.debug_md_rank(1)],
        })
    }

    pub fn clear(&mut self) {
        self.rows.clear();
        self.retained = 0;
        self.pins.take();
        self.sparse.clear();
        self.shadow = Shadow {
            edges: self.shadow.edges,
            ..Shadow::default()
        };
    }

    pub fn view(&self) -> Result<EvidenceView<'_>, DebugError> {
        self.sparse.view(
            &self.rows[..self.retained],
            self.shadow.dropped.saturating_add(self.sparse.dropped()),
        )
    }

    pub fn begin(&mut self) -> Pass {
        Pass {
            start: self.rows.len(),
            rows: core::mem::take(&mut self.rows),
            shadow: self.shadow,
        }
    }

    pub fn pins(&self, system: &System<Md>, epoch: u64) -> Result<&Pins, DebugError> {
        let view = self.view()?;
        self.pins
            .get_or_init(|| {
                let images = view
                    .stores()
                    .iter()
                    .map(|store| {
                        let bytes = match store.id {
                            WORK => system.work_ram(),
                            ZRAM => system.sound_ram(),
                            SRAM => system.debug_cart_sram().expect("installed SRAM"),
                            _ => system.debug_cart_rom().expect("installed program"),
                        };
                        EvidenceImage {
                            store: store.id,
                            generation: u64::from(store.id.0),
                            writable: self.sparse.is_writable(store.id),
                            bytes: Arc::from(bytes),
                            labels: Arc::from([]),
                        }
                    })
                    .collect();
                let mut origins: Vec<_> = view
                    .records()
                    .iter()
                    .map(|row| {
                        let physical = match row.backing {
                            Backing::Physical(span) => Some(span),
                            _ => None,
                        };
                        EvidenceOrigin {
                            generation: physical.map(|s| u64::from(s.store.0)),
                            mapping_revision: physical.map(|s| {
                                MdEdgeCut::translation(
                                    row.logical + u64::from(row.part.byte),
                                    s.start,
                                )
                            }),
                        }
                    })
                    .collect();
                let journal = Journal {
                    view,
                    private: &self.rows[self.retained..],
                    write_gaps: self.shadow.write_gaps,
                    sparse: &self.sparse,
                    cut: system.cut(),
                    epoch,
                    stores: &[WORK, ZRAM],
                };
                let overlays = journal.resolve(
                    &mut origins,
                    |a, b| Self::order(self.ranks, a, b),
                    |a, b| a.edge.cmp(&b.edge),
                    |_| None,
                )?;
                Ok(Pins {
                    edge_current: Vec::new(),
                    images,
                    origins,
                    overlays,
                })
            })
            .as_ref()
            .map_err(|&error| error)
    }

    fn order(ranks: [u8; 2], a: Key, b: Key) -> core::cmp::Ordering {
        let key = |k: Key| {
            (
                k.at.edge,
                ranks[usize::from(k.producer == SOUND)],
                k.ordinal,
            )
        };
        key(a).cmp(&key(b))
    }

    pub fn finish(&mut self, mut pass: Pass, retain: bool, config: CdlConfig) {
        if retain {
            self.pins.take();
            pass.start = self.retained;
            let ranks = self.ranks;
            pass.retain_selected(
                |a, b| Self::order(ranks, a, b),
                &mut self.sparse,
                |p| {
                    config.cpus.contains(if p == SOUND {
                        TraceCpuMask::Z80
                    } else {
                        TraceCpuMask::M68K
                    })
                },
            );
            self.retained = pass.start;
            self.shadow = pass.shadow;
        } else {
            pass.rows.truncate(pass.start);
        }
        self.rows = pass.rows;
    }
}

pub(crate) type Opcode = (Byte, Option<top_host_api::MdWordView>);

#[derive(Clone, Copy)]
struct Sample {
    word_view: Option<top_host_api::MdWordView>,
    seq: u32,
    addr: u32,
    data: [u8; 2],
    lanes: [Byte; 2],
    key: Option<Key>,
}

#[derive(Clone, Copy)]
struct SoundRead {
    sample: Sample,
    key: Key,
    kind: CycleKind,
    status: CycleStatus,
    enabled: bool,
}

#[derive(Default, Clone, Copy)]
pub(crate) struct Shadow {
    edges: bool,
    ir: [Option<Sample>; 2],
    irc: [Option<Sample>; 2],
    sound: Option<SoundRead>,
    receipt: Option<(u64, u32)>,
    operand: Option<Sample>,
    consume: Option<u64>,
    last: [Option<Key>; 5],
    lost_writes: u32,
    // Earliest missed physical write per native clock. Compare the two
    // domains only on the owning board, after rollback and peer settlement.
    write_gaps: [Option<Time>; 2],
    // Expanded boards share the journal with additional processors
    // and capture instructions outside the native cartridge windows.
    expanded_limit: Option<usize>,
    dropped: u64,
}

impl Shadow {
    pub fn boundary(&mut self, event: &top_core::ProbeEvent) {
        use top_core::observe::InputKind;
        if let top_core::ProbeEvent::Accept {
            master,
            kind: InputKind::Reset | InputKind::Interrupt,
            ..
        } = *event
        {
            self.reset_cpu(master);
        }
    }

    pub fn reset_cpu(&mut self, master: u8) {
        if matches!(master, 0 | 7) {
            let slot = usize::from(master == 7);
            self.ir[slot] = None;
            self.irc[slot] = None;
        } else if master == 1 {
            self.sound = None;
            self.receipt = None;
            self.operand = None;
        }
    }

    // At a boundary IR and IRC are the two most recent program fetches.
    // Redirects refill both, including after a discarded DBcc or TRAPV
    // read. Inside the instruction only the latest (IRC) can be consumed.
    // A non-cartridge fetch advances the queue with a hole.
    fn fetch(&mut self, master: u8, sample: Option<Sample>) {
        let slot = usize::from(master == 7);
        self.ir[slot] = self.irc[slot];
        self.irc[slot] = sample;
    }

    fn key(&mut self, master: u8, at: u64) -> Key {
        let i = match master {
            0 | 1 => usize::from(master),
            7 => 2, // Sub
            8 => 3, // CDC
            9 => 4, // stamp ASIC
            _ => unreachable!("MD evidence producer"),
        };
        let ordinal = self.last[i].filter(|k| k.at.edge == at).map_or(0, |k| {
            k.ordinal
                .checked_add(1)
                .expect("bounded producer phases per edge")
        });
        let key = Key {
            producer: CD_PRODUCERS[i].id,
            at: if master >= 7 {
                Time {
                    domain: top_time::DomainId::Cd,
                    edge: at,
                }
            } else {
                Time::md(at)
            },
            ordinal,
        };
        self.last[i] = Some(key);
        key
    }

    pub fn observe(&mut self, event: MdOrigin, rows: Option<&mut Vec<Row>>) -> Option<Cycle> {
        self.sample(event, rows, None)
    }

    fn sample(
        &mut self,
        event: MdOrigin,
        rows: Option<&mut Vec<Row>>,
        word_view: Option<top_host_api::MdWordView>,
    ) -> Option<Cycle> {
        match event {
            MdOrigin::OtherFetch => self.fetch(0, None),
            MdOrigin::MainByte { at } => self.consume = Some(at),
            MdOrigin::SoundReceipt { at, seq } => {
                self.receipt = Some((at, seq));
                self.operand = None;
            }
            MdOrigin::SoundByte => {
                self.consume = self.receipt.map(|(at, _)| at);
                return self.finish_sound(rows, true);
            }
            MdOrigin::SoundEnd => {
                let cycle = self.finish_sound(rows, false);
                self.receipt = None;
                return cycle;
            }
            MdOrigin::Cartridge {
                req,
                at,
                data,
                status,
                mut lanes,
            } => {
                if status != CycleStatus::Ok {
                    lanes = [Byte::Unbacked; 2];
                }
                let [lo, hi, ..] = data.to_le_bytes();
                let bytes = if req.size == Size::Word {
                    [hi, lo]
                } else {
                    [lo, 0]
                };
                let mut sample = Sample {
                    word_view,
                    seq: req.seq,
                    addr: req.addr,
                    data: bytes,
                    lanes,
                    key: None,
                };
                let key = self.key(req.master, at);
                if req.master == 1 && !req.kind.is_write() {
                    self.sound = Some(SoundRead {
                        sample,
                        key,
                        kind: req.kind,
                        status,
                        enabled: rows.is_some(),
                    });
                    return None;
                }
                let kind = Kind::Cycle {
                    kind: req.kind,
                    role: if req.kind == CycleKind::Fetch {
                        CycleRole::Opcode
                    } else {
                        CycleRole::Data
                    },
                    status,
                };
                if let Some(rows) = rows {
                    sample.key = self.append(rows, key, kind, sample, req.size, 0);
                }
                if req.kind == CycleKind::Fetch {
                    self.fetch(req.master, Some(sample));
                } else {
                    return Some(Cycle {
                        master: req.master,
                        at,
                        lanes,
                        size: req.size,
                        write: req.kind.is_write(),
                    });
                }
            }
        }
        None
    }

    // Bridged effect <= sample = end - Z, so Timing::result_first is
    // true. Z80::await_result schedules Finish at effect. take_result
    // reports instruction_bytes and After there, before the later input
    // sample and M-cycle end. Match both transaction and effect.
    fn finish_sound(&mut self, rows: Option<&mut Vec<Row>>, instruction: bool) -> Option<Cycle> {
        let read = self.sound.take()?;
        let mut sample = read.sample;
        let at = read.key.at.edge;
        let matched = self.receipt == Some((at, sample.seq));
        let role = match (matched && instruction, read.kind == CycleKind::Fetch) {
            (true, true) => CycleRole::Opcode,
            (true, false) => CycleRole::Operand,
            (false, true) => CycleRole::Dummy,
            (false, false) => CycleRole::Data,
        };
        let kind = Kind::Cycle {
            kind: read.kind,
            role,
            status: read.status,
        };
        if let Some(rows) = rows.filter(|_| read.enabled) {
            sample.key = self.append(rows, read.key, kind, sample, Size::Byte, 0);
        }
        if instruction && matched {
            self.operand = Some(sample);
        }
        (role == CycleRole::Data && read.enabled).then_some(Cycle {
            master: 1,
            at,
            lanes: sample.lanes,
            size: Size::Byte,
            write: false,
        })
    }

    fn consumed(&mut self, master: u8, first: bool, addr: u32, bytes: &[u8]) -> Option<Sample> {
        self.consume.take()?;
        let sample = if master == 1 {
            self.operand.take()
        } else if first {
            self.ir[usize::from(master == 7)]
        } else {
            self.irc[usize::from(master == 7)]
        }?;
        (sample.addr == addr && sample.data.get(..bytes.len()) == Some(bytes)).then_some(sample)
    }

    pub fn opcode(&mut self, master: u8, addr: u32, bytes: &[u8]) -> Option<Opcode> {
        let sample = self.consumed(master, true, addr, bytes)?;
        Some((sample.lanes[0], sample.word_view))
    }

    pub fn word_origin(&mut self, access: &top_core::observe::mcd::WordAccess) {
        if !matches!(access.req.master, 0 | 1 | 7) {
            return;
        }
        let lanes = access
            .lanes
            .map(|lane| lane.map_or(Byte::Unbacked, |l| Byte::Storage(WORD, l.offset)));
        let _ = self.sample(
            MdOrigin::Cartridge {
                req: access.req,
                at: access.at.edge,
                data: access.data,
                status: CycleStatus::Ok,
                lanes,
            },
            None,
            Some(access.view),
        );
    }

    // Without a complete write history, matching bytes alone cannot
    // establish that a writable image is still the same occurrence.
    fn miss_writes(&mut self, at: Time, writes: &[Byte]) {
        for &lane in writes {
            if let Backing::Physical(span) = backing(lane) {
                self.lost_writes |= 1 << span.store.0;
                let gap = &mut self.write_gaps[usize::from(at.domain == top_time::DomainId::Cd)];
                if gap.is_none_or(|old| at.edge < old.edge) {
                    *gap = Some(at);
                }
            }
        }
    }

    fn append(
        &mut self,
        rows: &mut Vec<Row>,
        key: Key,
        kind: Kind,
        sample: Sample,
        size: Size,
        pos: u32,
    ) -> Option<Key> {
        let count = size as usize;
        let limit = if self.edges {
            super::md_edges::ROW_LIMIT
        } else {
            self.expanded_limit.unwrap_or(LIMIT)
        };
        if rows.len() + count > limit {
            let writes = if matches!(kind, Kind::Cycle { kind, .. } if kind.is_write()) {
                &sample.lanes[..count]
            } else {
                &[]
            };
            self.dropped = self.dropped.saturating_add(count as u64);
            self.miss_writes(key.at, writes);
            return None;
        }
        for (i, (&lane, &data)) in sample
            .lanes
            .iter()
            .zip(&sample.data)
            .take(count)
            .enumerate()
        {
            let byte = u32::from(i != 0);
            let kind = match kind {
                Kind::Instruction { fetch } => Kind::Instruction {
                    fetch: fetch.map(|part| Part { byte, ..part }),
                },
                cycle @ Kind::Cycle { .. } => cycle,
            };
            rows.push(Row {
                part: Part {
                    event: key,
                    byte: pos + byte,
                },
                logical: u64::from(sample.addr),
                kind,
                backing: backing(lane),
                size: Size::Byte,
                data: u32::from(data),
            });
        }
        Some(key)
    }
}

pub(crate) fn backing(lane: Byte) -> Backing {
    let (store, offset) = match lane {
        Byte::Program { offset, .. } => (PROGRAM, offset),
        Byte::Sram(offset) => (SRAM, offset),
        Byte::CdBackup(offset) => (BACKUP, offset),
        Byte::Storage(store, offset) => (store, offset),
        Byte::IgnoredWrite => return Backing::IgnoredWrite,
        Byte::Unbacked => return Backing::Unbacked,
        Byte::Unknown => return Backing::Unknown,
    };
    let start = u64::from(offset);
    Backing::Physical(PhysicalSpan {
        store,
        start,
        end: start + 1,
    })
}

pub(crate) struct Cycle {
    pub master: u8,
    pub at: u64,
    pub size: Size,
    pub lanes: [Byte; 2],
    pub write: bool,
}

pub(crate) struct Pass {
    start: usize,
    rows: Vec<Row>,
    shadow: Shadow,
}

#[derive(Clone, Copy)]
pub(crate) struct Mark(usize, Shadow);

impl Pass {
    pub(crate) fn clear(&mut self) {
        self.start = 0;
        self.rows.clear();
        self.shadow = Shadow {
            expanded_limit: self.shadow.expanded_limit,
            ..Shadow::default()
        };
    }

    pub(crate) fn view<'a>(
        &'a self,
        sparse: &'a SparseCdl<'_>,
    ) -> Result<EvidenceView<'a>, DebugError> {
        sparse.view(
            &self.rows[..self.start],
            self.shadow.dropped.saturating_add(sparse.dropped()),
        )
    }

    // Excluded CPU writes share the journal limit and rollback marks. At
    // commit they stay behind the public prefix, invisible to both CDL planes
    // and the borrowed evidence view. Only freeze needs their physical keys.
    pub(crate) fn retain_selected(
        &mut self,
        order: impl Fn(Key, Key) -> core::cmp::Ordering,
        sparse: &mut SparseCdl<'_>,
        included: impl Fn(ProducerId) -> bool,
    ) {
        let suffix = &mut self.rows[self.start..];
        let private = |row: &Row| !included(row.part.event.producer);
        suffix.sort_unstable_by(|a, b| {
            private(a)
                .cmp(&private(b))
                .then_with(|| order(a.part.event, b.part.event))
                .then_with(|| a.part.byte.cmp(&b.part.byte))
        });
        let count = suffix.partition_point(|row| !private(row));
        sparse
            .retain(&suffix[..count])
            .expect("validated MD-family events");
        self.start += count;
    }

    pub(crate) fn excluded_writes(&self) -> &[Row] {
        &self.rows[self.start..]
    }

    pub(crate) fn complete_writes(&self, store: StoreId) -> bool {
        self.shadow.lost_writes & (1 << store.0) == 0
    }

    pub(crate) fn empty(capacity: usize) -> Self {
        Self {
            start: 0,
            rows: Vec::with_capacity(capacity),
            shadow: Shadow {
                expanded_limit: Some(capacity),
                ..Shadow::default()
            },
        }
    }

    pub(crate) fn records(&self) -> &[Row] {
        &self.rows
    }

    pub(crate) fn rows(&mut self) -> &mut Vec<Row> {
        &mut self.rows
    }

    pub(crate) fn miss_writes(&mut self, at: Time, writes: &[Byte]) {
        self.shadow.miss_writes(at, writes);
    }

    pub(crate) fn write_gaps(&self) -> [Option<Time>; 2] {
        self.shadow.write_gaps
    }

    pub(crate) fn clear_settled_gap(&mut self, cut: Time) {
        if self.shadow.write_gaps[0].is_some_and(|at| at.edge < cut.edge) {
            self.shadow.write_gaps[0] = None;
        }
    }

    pub(crate) fn lose_transfer(&mut self, count: usize) {
        self.shadow.dropped = self.shadow.dropped.saturating_add(count as u64);
    }

    pub(crate) fn take_losses(&mut self) -> u64 {
        core::mem::take(&mut self.shadow.dropped)
    }

    pub fn mark(&self) -> Mark {
        Mark(self.rows.len(), self.shadow)
    }

    pub fn rewind(&mut self, mark: &Mark) {
        self.rows.truncate(mark.0);
        self.shadow = mark.1;
    }

    pub fn reset_cpu(&mut self, master: u8) {
        self.shadow.reset_cpu(master);
    }

    pub fn observe(&mut self, event: MdOrigin, enabled: bool) -> Option<Cycle> {
        self.shadow
            .observe(event, enabled.then_some(&mut self.rows))
    }

    pub fn consumption(&self) -> Option<u64> {
        self.shadow.consume
    }

    pub fn instruction(&mut self, master: u8, pc: u32, pos: u32, bytes: &[u8]) -> [Byte; 2] {
        let mask = if master == 1 { 0xffff } else { 0xff_ffff };
        let addr = pc.wrapping_add(pos) & mask;
        let unknown = [Byte::Unknown; 2];
        let Some(at) = self.shadow.consume else {
            return unknown;
        };
        let sample = self.shadow.consumed(master, pos == 0, addr, bytes);
        if self.shadow.expanded_limit.is_none()
            && sample.is_none()
            && (if master == 0 {
                addr > 0x7f_ffff
            } else {
                addr < 0x8000
            })
        {
            return unknown;
        }
        let key = self.shadow.key(master, at);
        let fetch = sample
            .and_then(|s| s.key)
            .map(|event| Part { event, byte: 0 });
        let kind = Kind::Instruction { fetch };
        let size = if master == 1 { Size::Byte } else { Size::Word };
        let lanes = sample.map_or(unknown, |s| s.lanes);
        let instruction = Sample {
            word_view: None,
            addr: pc,
            data: [bytes[0], bytes.get(1).copied().unwrap_or(0)],
            lanes: if fetch.is_some() { lanes } else { unknown },
            seq: 0,
            key: None,
        };
        let _ = self
            .shadow
            .append(&mut self.rows, key, kind, instruction, size, pos);
        lanes
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use top_core::observe::CycleReq;

    #[test]
    fn frozen_program_writability_matches_the_mapper() {
        use top_core::{Board, MdOptions, cartridge};
        let linear = cartridge::Board::linear(top_core::cartridge_ticks_per_ms(false));
        for mapper in [
            linear.mapper,
            Mapper::MegaSdWritable,
            Mapper::EverDriveX,
            Mapper::EverDrivePro,
            Mapper::EverDriveV2,
        ] {
            let options = MdOptions {
                cartridge_board: Some(cartridge::Board { mapper, ..linear }),
                ..MdOptions::default()
            };
            let system = System::<Md>::load_image(
                Board::EARLY_NTSC,
                &[0; 0x400],
                cartridge::Format::Raw,
                alloc::boxed::Box::default(),
                &[],
                options,
                core::num::NonZeroU64::MIN,
            )
            .unwrap();
            let log = Log::new(&system, false).unwrap();
            let pins = log.pins(&system, 0).unwrap();
            let program = pins
                .images
                .iter()
                .find(|image| image.store == PROGRAM)
                .unwrap();
            assert_eq!(program.writable, mapper != linear.mapper, "{mapper:?}");
        }
    }

    fn fetch(seq: u32) -> MdOrigin {
        MdOrigin::Cartridge {
            req: CycleReq {
                seq,
                addr: 0x200,
                size: Size::Word,
                kind: CycleKind::Fetch,
                ..CycleReq::default()
            },
            at: 10,
            data: 0x4e71,
            status: CycleStatus::Ok,
            lanes: [
                Byte::Program {
                    offset: 0x200,
                    bank: Some(0),
                },
                Byte::Unbacked,
            ],
        }
    }

    #[test]
    fn identical_redirect_refills_replace_the_old_fetch_occurrence() {
        let mut pass = Pass {
            start: 0,
            rows: Vec::new(),
            shadow: Shadow::default(),
        };
        let _ = pass.observe(fetch(1), true);
        let _ = pass.observe(MdOrigin::OtherFetch, true);
        let mut refill = fetch(3);
        if let MdOrigin::Cartridge { lanes, .. } = &mut refill {
            lanes[0] = Byte::Program {
                offset: 0x18_0200,
                bank: Some(3),
            };
        }
        let _ = pass.observe(refill, true);
        let _ = pass.observe(MdOrigin::OtherFetch, true);
        let _ = pass.observe(MdOrigin::MainByte { at: 11 }, true);
        let lanes = pass.instruction(0, 0x200, 0, &[0x4e, 0x71]);
        assert!(matches!(lanes[0], Byte::Program { bank: Some(3), .. }));
        assert_eq!(
            pass.rows[4].kind,
            Kind::Instruction {
                fetch: Some(pass.rows[2].part)
            }
        );
        assert_eq!(pass.rows[4].backing, pass.rows[2].backing);
        assert_ne!(pass.rows[4].backing, pass.rows[0].backing);
    }

    #[test]
    fn split_fetch_overflow_and_redirect_restore_the_whole_mark() {
        let mut pass = Pass {
            start: 0,
            rows: Vec::with_capacity(LIMIT),
            shadow: Shadow::default(),
        };
        let _ = pass.observe(fetch(1), true);
        let mark = pass.mark();
        pass.rows.resize(LIMIT - 1, pass.rows[0]);
        let _ = pass.observe(fetch(2), true);
        assert_eq!(pass.rows.len(), LIMIT - 1);
        assert_eq!(pass.shadow.dropped, 2);
        assert!(pass.shadow.irc[0].unwrap().key.is_none());
        pass.reset_cpu(0);
        pass.rewind(&mark);
        assert_eq!(pass.shadow.dropped, 0);
        let _ = pass.observe(MdOrigin::OtherFetch, true);
        let _ = pass.observe(MdOrigin::MainByte { at: 10 }, true);
        pass.instruction(0, 0x200, 0, &[0x4e, 0x71]);
        assert_eq!(pass.rows.len(), 4);
        for i in 0..2 {
            let row = pass.rows[2 + i];
            assert_eq!(row.part.event.ordinal, 1);
            assert_eq!(
                row.kind,
                Kind::Instruction {
                    fetch: Some(pass.rows[i].part)
                }
            );
            assert_eq!(row.backing, pass.rows[i].backing);
            assert_eq!(row.data, pass.rows[i].data);
        }
        pass.reset_cpu(0);
        let _ = pass.observe(MdOrigin::MainByte { at: 11 }, true);
        pass.instruction(0, 0x200, 0, &[0x4e, 0x71]);
        assert!(
            pass.rows[4..]
                .iter()
                .all(|row| row.backing == Backing::Unknown
                    && row.kind == Kind::Instruction { fetch: None })
        );
    }
}
