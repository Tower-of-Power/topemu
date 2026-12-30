// SPDX-License-Identifier: MPL-2.0
//! Opcode origins for the cartridge observer. Mirror the two fetch slots of
//! the 68000 (including discarded reads) and the Z80 transaction returning
//! its first M1 byte. Neither the cut's map nor a data read can fill a hole.
//! Only observed runs own this shadow. No dependency on CDL journal capacity.

use super::cycles::{PRODUCERS, dictionary};
use alloc::{collections::VecDeque, vec::Vec};
use top_core::{
    CycleKind, CycleStatus, NeoBusEvent, Size, System,
    neogeo::{NeoGeo, NeoGeoCpu, prelude::*},
    observe::{DecodeEvent, FetchWindow, InputKind, StackBoundary, StackFlow},
};
use top_host_api::{
    NeoGeoProducerPc as Pc, NeoGeoTransfer,
    evidence::{
        ContinuitySegment, EvidenceBacking, EvidenceKind, EvidencePlane, EvidenceRecord,
        EvidenceView, InstructionMapping, OccurrenceId, PhysicalSpan, ProducerId, StoreDescriptor,
    },
};

#[derive(Clone, Copy)]
struct Fetch {
    address: u64,
    data: u32,
    mapping: Option<InstructionMapping>,
}

#[derive(Clone, Copy)]
struct Start {
    at: u64,
    origin: Pc,
    bytes: u32,
    expected: Option<u32>,
    profile: bool,
}

#[derive(Clone, Default)]
struct Cpu {
    start: Option<Start>,
    calls: VecDeque<(u64, NeoGeoTransfer)>,
    destination: Option<u32>,
}

#[derive(Clone, Default)]
pub(crate) struct Shadow {
    cpus: [Cpu; 2],
    ir: Option<Fetch>,
    irc: Option<Fetch>,
    sound: Option<(u32, Fetch)>,
    window: Option<FetchWindow>,
    pending: Option<Fetch>,
}

pub(crate) struct Capture {
    stores: Vec<StoreDescriptor>,
    planes: Vec<EvidencePlane>,
    segment: u64,
    pub(crate) shadow: Shadow,
}

impl Capture {
    pub(crate) fn new(board: &System<NeoGeo>) -> Self {
        let (stores, planes) = dictionary(board).unwrap_or_default();
        Self {
            stores,
            planes,
            segment: 1,
            shadow: Shadow::default(),
        }
    }

    pub(crate) fn invalidate(&mut self) {
        self.segment = self.segment.saturating_add(1);
        let mut fresh = Shadow::default();
        for (cpu, old) in fresh.cpus.iter_mut().zip(&mut self.shadow.cpus) {
            cpu.calls = core::mem::take(&mut old.calls);
        }
        self.shadow = fresh;
    }

    fn mapping(&self, window: FetchWindow, row: &EvidenceRecord) -> Option<InstructionMapping> {
        let EvidenceBacking::Physical(span) = row.backing else {
            return None;
        };
        self.project(window, row.part.event.producer, row.logical, span)
    }

    pub(super) fn rom_windows(&self, board: &System<NeoGeo>) -> Vec<InstructionMapping> {
        self.windows(board, false)
    }

    pub(super) fn windows(&self, board: &System<NeoGeo>, symbols: bool) -> Vec<InstructionMapping> {
        let mut mappings = Vec::new();
        let rom = [
            (NeoGeoCpu::Main, PRODUCERS[0].id, 0, 0x10_0000),
            (NeoGeoCpu::Main, PRODUCERS[0].id, 0x20_0000, 0x30_0000),
            (NeoGeoCpu::Sound, PRODUCERS[1].id, 0, 0xf800),
            (
                NeoGeoCpu::Main,
                PRODUCERS[0].id,
                0xc0_0000,
                if symbols { 0xc2_0000 } else { 0xd0_0000 },
            ),
        ];
        let extra = [
            (NeoGeoCpu::Main, PRODUCERS[0].id, 0x10_0000, 0x11_0000),
            (NeoGeoCpu::Sound, PRODUCERS[1].id, 0xf800, 0x1_0000),
        ];
        for (cpu, producer, mut address, end) in
            rom.into_iter().chain(extra.into_iter().filter(|_| symbols))
        {
            while address < end {
                // Keep BIOS:0 unambiguous. The switchable vector alias is
                // only a symbol window when it actually selects P.
                let vectors = cpu == NeoGeoCpu::Main && address == 0;
                let fetch = if symbols {
                    !vectors
                } else {
                    vectors || address >= 0xc0_0000
                };
                let (window, byte) = if fetch {
                    board.neogeo_debug_fetch_window(cpu, address)
                } else {
                    board.neogeo_debug_rom_window(cpu, address)
                };
                let mut next = window.end;
                if let Some(mapping) =
                    byte.and_then(|span| self.project(window, producer, u64::from(address), span))
                {
                    next = u32::try_from(mapping.scope.logical().end).unwrap_or(next);
                    mappings.push(mapping);
                }
                address = next;
            }
        }
        mappings
    }

    fn project(
        &self,
        window: FetchWindow,
        producer: ProducerId,
        logical: u64,
        span: PhysicalSpan,
    ) -> Option<InstructionMapping> {
        let store = self
            .stores
            .binary_search_by_key(&span.store, |s| s.id)
            .ok()?;
        let store = &self.stores[store];
        let plane = EvidencePlane {
            producer,
            store: span.store,
        };
        self.planes.binary_search(&plane).ok()?;
        let view = EvidenceView::new(
            &PRODUCERS,
            core::slice::from_ref(store),
            core::slice::from_ref(&plane),
            &[],
            0,
        )
        .ok()?;
        // Clip both sides at a ROM wrap or a partial last bank. In particular
        // a small M1 can mirror several times inside a single ZMC window.
        let back = logical
            .checked_sub(u64::from(window.first))?
            .min(span.start);
        let ahead = u64::from(window.end).checked_sub(logical)?;
        let end = (span.start + ahead).min(store.byte_len);
        if end < span.end || self.segment == u64::MAX {
            return None;
        }
        let scope = view
            .location_scope(
                producer,
                logical - back,
                PhysicalSpan {
                    store: span.store,
                    start: span.start - back,
                    end,
                },
                OccurrenceId {
                    segment: ContinuitySegment(self.segment),
                    ordinal: 1,
                },
            )
            .ok()?;
        Some(InstructionMapping {
            scope,
            bank: window.bank.map(u64::from),
            slot: Some(u64::from(window.slot)),
        })
    }

    pub(crate) fn fragment(&mut self, row: &EvidenceRecord) {
        if row.part.byte != 0
            || !matches!(
                row.kind,
                EvidenceKind::Cycle {
                    kind: CycleKind::Fetch,
                    ..
                }
            )
        {
            return;
        }
        let main = row.part.event.producer == PRODUCERS[0].id;
        let mapping = self
            .shadow
            .window
            .take()
            .filter(|_| {
                matches!(
                    row.kind,
                    EvidenceKind::Cycle {
                        status: CycleStatus::Ok,
                        ..
                    }
                ) && row.size == if main { Size::Word } else { Size::Byte }
            })
            .and_then(|window| self.mapping(window, row));
        if main {
            self.shadow.main_fetch(row, mapping);
        } else {
            self.shadow.pending = Some(Fetch {
                address: row.logical,
                data: row.data,
                mapping,
            });
        }
    }
}

pub(crate) struct Decoded {
    pub(crate) master: u8,
    pub(crate) start: u64,
    pub(crate) origin: Pc,
    pub(crate) offset: u32,
    pub(crate) data: [u8; 2],
    pub(crate) profile: bool,
}

impl Shadow {
    pub(crate) fn main_fetch(&mut self, row: &EvidenceRecord, mapping: Option<InstructionMapping>) {
        self.ir = self.irc.replace(Fetch {
            address: row.logical,
            data: row.data,
            mapping,
        });
    }

    pub(crate) fn window(&mut self, window: FetchWindow) {
        self.window = Some(window);
    }

    pub(crate) fn cycle(&mut self, seq: u32) {
        if let Some(fetch) = self.pending.take() {
            self.sound = Some((seq, fetch));
        }
    }

    pub(crate) fn start(&mut self, master: u8, pc: u32, at: u64, profile: bool) {
        self.cpus[usize::from(master)].start = Some(Start {
            at,
            origin: Pc { pc, mapping: None },
            bytes: 0,
            expected: None,
            profile,
        });
    }

    pub(crate) fn accept(&mut self, master: u8, kind: InputKind) {
        let cpu = &mut self.cpus[usize::from(master)];
        cpu.start = None;
        cpu.destination = None;
        if matches!(kind, InputKind::Reset | InputKind::Halted) {
            if master == 0 {
                self.ir = None;
                self.irc = None;
            } else {
                self.sound = None;
            }
        }
    }

    pub(crate) fn decode(&mut self, event: DecodeEvent) -> Option<Decoded> {
        let (master, address, data, size, mask) = match event {
            DecodeEvent::M68kWord { address, word } => {
                (0, address & 0xff_ffff, word.to_be_bytes(), 2, 0xff_ffff)
            }
            DecodeEvent::Z80Byte { address, value, .. } => (1, address, [value, 0], 1, 0xffff),
        };
        let cpu = &mut self.cpus[usize::from(master)];
        let start = cpu.start.as_mut()?;
        if start.origin.pc.wrapping_add(start.bytes) & mask != address
            || start.expected.is_some_and(|len| start.bytes >= len)
        {
            return None;
        }
        if start.bytes == 0 {
            let fetch = match event {
                DecodeEvent::M68kWord { word, .. } => {
                    start.expected = Some(u32::from(top_probe::listing::m68k_bytes(word)));
                    self.ir
                        .take()
                        .filter(|f| f.data == u32::from(word.swap_bytes()))
                }
                DecodeEvent::Z80Byte { seq, value, .. } => self
                    .sound
                    .take()
                    .filter(|(id, f)| *id == seq && f.data == u32::from(value))
                    .map(|(_, f)| f),
            };
            start.origin.mapping = fetch
                .filter(|f| f.address == u64::from(address))
                .and_then(|f| f.mapping);
            let destination = cpu.destination.take();
            if let Some((_, transfer)) = cpu
                .calls
                .back_mut()
                .filter(|_| destination == Some(address))
            {
                transfer.destination = start.origin.mapping;
            }
        }
        let offset = start.bytes;
        start.bytes = start.bytes.saturating_add(size);
        Some(Decoded {
            master,
            start: start.at,
            origin: start.origin,
            offset,
            data,
            profile: start.profile,
        })
    }

    pub(crate) fn instruction(&self, master: usize) -> Option<(u64, Pc)> {
        self.cpus.get(master)?.start.map(|s| (s.at, s.origin))
    }

    pub(crate) fn pc(&self, master: usize) -> Option<Pc> {
        self.cpus.get(master)?.start.map(|s| s.origin)
    }

    pub(crate) fn event(&self, event: NeoBusEvent) -> Option<Pc> {
        match event {
            NeoBusEvent::LspcWrite { .. }
            | NeoBusEvent::PaletteWrite { .. }
            | NeoBusEvent::CommandPost { .. }
            | NeoBusEvent::ReplyRead { .. }
            | NeoBusEvent::WatchdogKick { .. } => self.pc(0),
            NeoBusEvent::CommandRead { .. }
            | NeoBusEvent::ReplyPost { .. }
            | NeoBusEvent::NmiGate { .. }
            | NeoBusEvent::YmWrite { .. } => self.pc(1),
            _ => None,
        }
    }

    pub(crate) fn boundary(&mut self, master: u8, boundary: StackBoundary) {
        let cpu = &mut self.cpus[usize::from(master)];
        let producer = cpu.start.take().map(|s| s.origin);
        cpu.destination = None;
        if boundary.flow != StackFlow::Ordinary {
            // Same bound as top_probe::stack::StackJournal.
            if cpu.calls.len() == 64 {
                cpu.calls.pop_front();
            }
            cpu.calls.push_back((
                boundary.at,
                NeoGeoTransfer {
                    producer,
                    destination: None,
                },
            ));
            cpu.destination = Some(boundary.pc);
        }
    }

    pub(crate) fn transfer(&self, master: u8, at: u64) -> Option<NeoGeoTransfer> {
        self.cpus[usize::from(master)]
            .calls
            .iter()
            .find(|row| row.0 == at)
            .map(|row| row.1)
    }
}

// Parallel to the append-only physical journal. A mark saves two lengths,
// never another copy of the dictionary or the retained prefix.
#[derive(Default)]
pub(super) struct Origins {
    rows: Vec<(u32, u16)>,
    contexts: Vec<InstructionMapping>,
}

impl Origins {
    pub(super) const fn budget(rows: usize) -> usize {
        rows * size_of::<(u32, u16)>()
            + top_host_api::evidence::MAX_INSTRUCTION_CONTEXTS * size_of::<InstructionMapping>()
    }

    pub(super) fn reserve(&mut self, limit: usize) {
        self.rows.truncate(limit);
        self.rows.shrink_to(limit);
        self.rows.reserve_exact(limit - self.rows.len());
    }

    pub(super) fn clear(&mut self) {
        self.rows.clear();
        self.contexts.clear();
    }

    pub(super) fn mark(&self) -> (usize, usize) {
        (self.rows.len(), self.contexts.len())
    }

    pub(super) fn rewind(&mut self, mark: (usize, usize)) {
        self.rows.truncate(mark.0);
        self.contexts.truncate(mark.1);
    }

    fn intern(&mut self, mapping: InstructionMapping) -> Option<u16> {
        if let Some(i) = self.contexts.iter().position(|&old| old == mapping) {
            return u16::try_from(i).ok();
        }
        let i = self.contexts.len();
        if i >= top_host_api::evidence::MAX_INSTRUCTION_CONTEXTS {
            return None;
        }
        self.contexts.push(mapping);
        u16::try_from(i).ok()
    }

    pub(super) fn extend(&mut self, len: usize, pc: Option<Pc>) {
        if len <= self.rows.len() {
            self.rows.truncate(len);
            return;
        }
        let value = pc.map_or((u32::MAX, u16::MAX), |p| {
            (
                p.pc,
                p.mapping.and_then(|m| self.intern(m)).unwrap_or(u16::MAX),
            )
        });
        self.rows.resize(len, value);
    }

    pub(super) fn get(&self, index: usize) -> Option<Pc> {
        let &(pc, id) = self.rows.get(index)?;
        (pc != u32::MAX).then(|| Pc {
            pc,
            mapping: self.contexts.get(usize::from(id)).copied(),
        })
    }
}
