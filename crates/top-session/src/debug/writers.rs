// SPDX-License-Identifier: MPL-2.0
//! Host-only physical write observations and stand-alone MD last-writer history. The board supplies
//! physical mutations in application order. The CPU's write probe supplies
//! exact provenance when it consumes the receipt.

use super::{M68K, Z80};
use alloc::{vec, vec::Vec};
use top_core::{
    Apply, Event, Flow, MdRam, MdRamWrite, Observer, ProbeEvent, Rewind, Time, VdpFifoEvent,
    VdpSpace,
};
use top_host_api::{AddressSpace, AppliedWrite, DebugError, LastWriter, SourceId, WriterOrigin};

/// The evidence dictionary has checked status, span width and lane packing.
/// Preserve accepted same-value stores here. Only the image collector can
/// decide whether they change content, independently of writer provenance.
pub(super) fn committed_bytes(
    row: &top_host_api::evidence::EvidenceRecord,
) -> Option<(top_host_api::evidence::PhysicalSpan, [u8; 4])> {
    use top_host_api::evidence::{EvidenceBacking, EvidenceKind};

    match (row.kind, row.backing) {
        (EvidenceKind::Cycle { kind, .. }, EvidenceBacking::Physical(span)) if kind.is_write() => {
            Some((span, row.data.to_le_bytes()))
        }
        _ => None,
    }
}

const WORK_BYTES: usize = 0x1_0000;
const SOUND_BYTES: usize = 0x2000;
pub(super) const VRAM_BYTES: usize = 0x1_0000;
pub(super) const CRAM_BYTES: usize = 0x80;
pub(super) const VSRAM_BYTES: usize = 0x50;

struct SpaceWriterTable {
    space: AddressSpace,
    bytes: Vec<Option<AppliedWrite>>,
}

/// Family-agnostic last-writer table over arbitrary physical spaces.
///
/// Spaces and lengths come from the family's physical address-space catalog instead of
/// assuming Mega Drive RAM/VDP layouts.
pub struct PhysicalWriters {
    from: Time,
    through: Time,
    tables: Vec<SpaceWriterTable>,
}

impl PhysicalWriters {
    /// Create empty coverage starting at `cut` for the given `(space, byte_len)` pairs.
    ///
    /// Pass physical storage lengths, never sparse addressable spans (such as `0x1_0000_0000`).
    #[must_use]
    pub fn new(cut: Time, spaces: &[(AddressSpace, usize)]) -> Self {
        let tables = spaces
            .iter()
            .map(|&(space, len)| SpaceWriterTable {
                space,
                bytes: vec![None; len],
            })
            .collect();
        Self {
            from: cut,
            through: cut,
            tables,
        }
    }

    /// Discard recorded writes and begin a fresh coverage window at `cut`.
    pub fn reset(&mut self, cut: Time) {
        self.from = cut;
        self.through = cut;
        for table in &mut self.tables {
            table.bytes.fill(None);
        }
    }

    /// Advance the covered horizon to `cut`.
    pub const fn retain(&mut self, cut: Time) {
        self.through = cut;
    }

    /// Record one applied byte write in `space` at `offset`.
    pub fn record_byte(&mut self, space: AddressSpace, offset: u64, write: AppliedWrite) {
        let Ok(index) = usize::try_from(offset) else {
            return;
        };
        let Some(table) = self.tables.iter_mut().find(|table| table.space == space) else {
            return;
        };
        if let Some(slot) = table.bytes.get_mut(index) {
            *slot = Some(write);
        }
    }

    /// Record a multi-byte applied write starting at `offset`, setting each slot's
    /// `value` to the corresponding written byte.
    pub fn record_bytes(
        &mut self,
        space: AddressSpace,
        offset: u64,
        bytes: &[u8],
        template: AppliedWrite,
    ) {
        let Ok(start) = usize::try_from(offset) else {
            return;
        };
        let Some(table) = self.tables.iter_mut().find(|table| table.space == space) else {
            return;
        };
        for (i, &byte) in bytes.iter().enumerate() {
            if let Some(slot) = start
                .checked_add(i)
                .and_then(|index| table.bytes.get_mut(index))
            {
                *slot = Some(AppliedWrite {
                    value: u64::from(byte),
                    ..template
                });
            }
        }
    }

    /// Query the last writer for one byte of `space`.
    ///
    /// # Errors
    /// Returns [`DebugError::InvalidTarget`] when `space` is unknown or `offset` is
    /// out of range.
    pub fn last_writer(&self, space: AddressSpace, offset: u64) -> Result<LastWriter, DebugError> {
        let table = self
            .tables
            .iter()
            .find(|table| table.space == space)
            .ok_or(DebugError::InvalidTarget)?;
        let index = usize::try_from(offset).map_err(|_| DebugError::InvalidTarget)?;
        let slot = table.bytes.get(index).ok_or(DebugError::InvalidTarget)?;
        Ok(slot.map_or(
            LastWriter::UnknownBeforeCoverage {
                from: self.from,
                through: self.through,
            },
            |write| LastWriter::Covered {
                from: self.from,
                through: self.through,
                write,
            },
        ))
    }
}

/// One staged physical VDP commit (M4-1), folded into the VDP tables on
/// retention in the order the DMA/FIFO pass recorded it.
#[derive(Clone, Copy)]
pub(super) struct VdpCommit {
    pub space: VdpSpace,
    pub offset: u32,
    pub lanes: u8,
    pub value: u16,
    pub at: Time,
}

pub(super) struct Writers {
    from: Time,
    through: Time,
    bytes: Vec<Option<AppliedWrite>>,
    /// VRAM + CRAM + VSRAM last-writer tables (M4-1), same layout rules
    /// as `bytes`: word commits fill both byte slots.
    vdp_bytes: Vec<Option<AppliedWrite>>,
    // Only the current core call is staged. Retention folds it into the
    // fixed-size table in board application order.
    journal: Vec<(MdRamWrite, WriterOrigin)>,
    shadow: Shadow,
    #[cfg(test)]
    pub(crate) publications: usize,
    #[cfg(test)]
    pub(crate) applications: usize,
}

#[derive(Clone, Copy, Default)]
pub(super) struct Shadow {
    pcs: [Option<u32>; 2],
    pending: [Option<usize>; 2],
}

impl Writers {
    pub fn new(cut: Time) -> Self {
        Self {
            from: cut,
            through: cut,
            bytes: vec![None; WORK_BYTES + SOUND_BYTES],
            vdp_bytes: vec![None; VRAM_BYTES + CRAM_BYTES + VSRAM_BYTES],
            journal: Vec::new(),
            shadow: Shadow::default(),
            #[cfg(test)]
            publications: 0,
            #[cfg(test)]
            applications: 0,
        }
    }

    pub fn reset(&mut self, cut: Time) {
        self.from = cut;
        self.through = cut;
        self.bytes.fill(None);
        self.vdp_bytes.fill(None);
        self.journal.clear();
        self.shadow = Shadow::default();
    }

    pub fn last_writer_vdp(&self, space: VdpSpace, offset: u32) -> LastWriter {
        self.vdp_bytes[vdp_index(space, offset) as usize].map_or(
            LastWriter::UnknownBeforeCoverage {
                from: self.from,
                through: self.through,
            },
            |write| LastWriter::Covered {
                from: self.from,
                through: self.through,
                write,
            },
        )
    }

    pub fn retain(&mut self, cut: Time) {
        self.through = cut;
        self.shadow.pending = [None; 2];
        for (write, origin) in self.journal.drain(..) {
            #[cfg(test)]
            {
                self.publications += 1;
            }
            let index = index(write.storage, write.offset);
            let record = AppliedWrite {
                origin,
                source: if write.master == 0 { M68K } else { Z80 },
                lanes: write.lanes,
                value: u64::from(write.value & 0xff),
                at: write.at,
            };
            if write.lanes == 3 {
                debug_assert_eq!(write.offset & 1, 0, "word writes start on an even byte");
                self.bytes[index] = Some(AppliedWrite {
                    value: u64::from(write.value >> 8),
                    ..record
                });
                self.bytes[index + 1] = Some(record);
            } else {
                self.bytes[index] = Some(record);
            }
        }
    }

    /// The DMA observer has already discarded provisional commits.
    pub fn retain_vdp_commits(
        &mut self,
        commits: impl IntoIterator<Item = (VdpCommit, WriterOrigin, SourceId)>,
    ) {
        for (commit, origin, source) in commits {
            let index = vdp_index(commit.space, commit.offset) as usize;
            let record = AppliedWrite {
                origin,
                source,
                lanes: commit.lanes,
                value: u64::from(commit.value & 0xff),
                at: commit.at,
            };
            if commit.lanes == 3 {
                debug_assert_eq!(commit.offset & 1, 0, "word commits start even");
                self.vdp_bytes[index] = Some(AppliedWrite {
                    value: u64::from(commit.value >> 8),
                    ..record
                });
                self.vdp_bytes[index + 1] = Some(record);
            } else {
                self.vdp_bytes[index] = Some(record);
            }
        }
    }

    pub fn discard(&mut self) {
        self.journal.clear();
        self.shadow.pending = [None; 2];
    }

    pub fn last_writer(&self, storage: MdRam, offset: u16) -> LastWriter {
        self.bytes[index(storage, offset)].map_or(
            LastWriter::UnknownBeforeCoverage {
                from: self.from,
                through: self.through,
            },
            |write| LastWriter::Covered {
                from: self.from,
                through: self.through,
                write,
            },
        )
    }
}

fn vdp_index(space: VdpSpace, offset: u32) -> u32 {
    offset
        + match space {
            VdpSpace::Vram => 0,
            VdpSpace::Cram => u32::try_from(VRAM_BYTES).expect("VRAM_BYTES fits u32"),
            VdpSpace::Vsram => u32::try_from(VRAM_BYTES + CRAM_BYTES).expect("VDP tables fit u32"),
        }
}

fn index(storage: MdRam, offset: u16) -> usize {
    usize::from(offset)
        + match storage {
            MdRam::Work => 0,
            MdRam::Sound => WORK_BYTES,
        }
}

fn origin(master: u8, pc: Option<u32>) -> WriterOrigin {
    let mask = if master == 0 { 0xff_ffff } else { 0xffff };
    pc.map_or(WriterOrigin::Unknown, |pc| WriterOrigin::Instruction {
        pc: pc & mask,
    })
}

pub(super) struct WriterObserver<'a, O> {
    pub base: &'a mut O,
    pub writers: &'a mut Writers,
}

impl<O: Observer> Observer for WriterObserver<'_, O> {
    type Reason = O::Reason;
    const ENABLED: bool = true;
    const BUS_PROBES: u8 = O::BUS_PROBES | top_core::bus_probes::WRITE;
    const BUS_STREAMS: bool = O::BUS_STREAMS;
    const VDP_DMA_FIFO: bool = O::VDP_DMA_FIFO;
    const VDP_RASTER: bool = O::VDP_RASTER;
    fn wants_vdp_raster(&self) -> bool {
        self.base.wants_vdp_raster()
    }
    fn md_vdp_raster(&self, event: top_core::av::md_raster::MdRasterEvent) {
        self.base.md_vdp_raster(event);
    }
    const BUS_IRQ_TELEMETRY: bool = O::BUS_IRQ_TELEMETRY;
    const MD_RAM_WRITES: bool = true;
    const STACK_BOUNDARIES: bool = O::STACK_BOUNDARIES;

    fn wants_vdp_fifo(&self) -> bool {
        self.base.wants_vdp_fifo()
    }

    fn md_vdp_fifo(&self, event: VdpFifoEvent) {
        self.base.md_vdp_fifo(event);
    }
    fn wants_bus_irq(&self) -> bool {
        self.base.wants_bus_irq()
    }
    fn md_bus_irq(&self, event: top_core::BusIrqEvent) {
        self.base.md_bus_irq(event);
    }

    fn md_stack(&mut self, master: u8, event: top_core::observe::StackBoundary, bank: u16) {
        self.base.md_stack(master, event, bank);
    }

    fn md_ram_write(&mut self, write: MdRamWrite) {
        let master = usize::from(write.master);
        if let Some(&pc) = self.writers.shadow.pcs.get(master)
            && let Some(pending) = self.writers.shadow.pending.get_mut(master)
        {
            #[cfg(test)]
            {
                self.writers.applications += 1;
            }
            let origin = origin(write.master, pc);
            *pending = Some(self.writers.journal.len());
            self.writers.journal.push((write, origin));
        }
    }

    fn probe(&mut self, event: &ProbeEvent, resumed: bool) -> Flow<Self::Reason> {
        use top_core::observe::InputKind;
        let shadow = &mut self.writers.shadow;
        let write_probe = if O::BUS_PROBES & top_core::bus_probes::READ != 0
            && let ProbeEvent::AfterWithStatus {
                master,
                addr,
                size,
                pc,
                data,
                kind,
                at,
                ..
            } = *event
        {
            ProbeEvent::After {
                master,
                addr,
                size,
                pc,
                data,
                kind,
                at,
            }
        } else {
            *event
        };
        match write_probe {
            ProbeEvent::Insn { master, pc, .. } => {
                if let Some(slot) = shadow.pcs.get_mut(usize::from(master)) {
                    *slot = Some(pc);
                }
            }
            ProbeEvent::InsnEnd { master, .. }
            | ProbeEvent::Accept {
                master,
                kind: InputKind::Interrupt | InputKind::Reset,
                ..
            } => {
                if let Some(slot) = shadow.pcs.get_mut(usize::from(master)) {
                    *slot = None;
                }
            }
            ProbeEvent::After {
                master,
                addr,
                pc,
                at,
                kind,
                ..
            } if kind.is_write() => {
                if let Some(pending) = shadow.pending.get_mut(usize::from(master))
                    && let Some(index) = *pending
                    && let Some((write, stored_origin)) = self.writers.journal.get_mut(index)
                    && write.at.edge == at
                    && write.address == addr
                {
                    *stored_origin = origin(master, pc);
                    *pending = None;
                }
            }
            _ => {}
        }
        self.base.probe(event, resumed)
    }

    fn event(&mut self, master: u8, event: &Event) {
        self.base.event(master, event);
    }

    fn apply(&mut self, resource: u16, event: &Apply) {
        self.base.apply(resource, event);
    }
}

impl<O: Rewind> Rewind for WriterObserver<'_, O> {
    type Mark = (O::Mark, Shadow, usize, [Option<WriterOrigin>; 2]);

    fn mark(&mut self) -> Self::Mark {
        (
            self.base.mark(),
            self.writers.shadow,
            self.writers.journal.len(),
            self.writers
                .shadow
                .pending
                .map(|i| i.map(|i| self.writers.journal[i].1)),
        )
    }

    fn rewind(&mut self, (base, shadow, len, origins): &Self::Mark) {
        self.base.rewind(base);
        self.writers.shadow = *shadow;
        self.writers.journal.truncate(*len);
        for (index, origin) in shadow.pending.into_iter().zip(*origins) {
            if let Some((index, origin)) = index.zip(origin) {
                self.writers.journal[index].1 = origin;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use top_probe::Mux;

    #[test]
    fn later_application_wins_on_the_same_edge() {
        let mut writers = Writers::new(Time::md(0));
        let mut mux = Mux::default();
        let mut observer = WriterObserver {
            base: &mut mux,
            writers: &mut writers,
        };
        let write = MdRamWrite {
            master: 0,
            storage: MdRam::Sound,
            address: 0xa0_0001,
            offset: 1,
            lanes: 1,
            value: 0x11,
            at: Time::md(42),
        };
        observer.md_ram_write(write);
        observer.md_ram_write(MdRamWrite {
            master: 1,
            address: 0x2001,
            value: 0x22,
            ..write
        });
        writers.retain(Time::md(43));
        assert_eq!(
            writers.last_writer(MdRam::Sound, 1),
            LastWriter::Covered {
                from: Time::md(0),
                through: Time::md(43),
                write: AppliedWrite {
                    origin: WriterOrigin::Unknown,
                    source: Z80,
                    lanes: 1,
                    value: 0x22,
                    at: Time::md(42),
                },
            }
        );
    }

    #[test]
    fn vdp_word_commit_fills_both_byte_slots() {
        let mut writers = Writers::new(Time::md(0));
        writers.retain_vdp_commits([(
            VdpCommit {
                space: top_core::VdpSpace::Cram,
                offset: 2,
                lanes: 3,
                value: 0x0eee,
                at: Time::md(7),
            },
            WriterOrigin::Dma { beat: 3 },
            SourceId(0),
        )]);
        writers.retain(Time::md(8));
        let hi = writers.last_writer_vdp(top_core::VdpSpace::Cram, 2);
        let lo = writers.last_writer_vdp(top_core::VdpSpace::Cram, 3);
        let LastWriter::Covered { write: hi, .. } = hi else {
            panic!("expected covered CRAM high byte");
        };
        let LastWriter::Covered { write: lo, .. } = lo else {
            panic!("expected covered CRAM low byte");
        };
        assert_eq!(
            (hi.lanes, hi.value, hi.origin),
            (3, 0x0e, WriterOrigin::Dma { beat: 3 })
        );
        assert_eq!((lo.lanes, lo.value), (3, 0xee));
        assert_eq!(hi.source, SourceId(0));
    }

    #[test]
    fn physical_writers_track_custom_spaces_and_32bit_pcs() {
        const DRAM: AddressSpace = AddressSpace(40);
        const VRAM: AddressSpace = AddressSpace(41);
        const RISC32: SourceId = SourceId(10);
        const DMA: SourceId = SourceId(12);

        let mut writers = PhysicalWriters::new(Time::md(10), &[(DRAM, 64), (VRAM, 32)]);
        assert_eq!(
            writers.last_writer(DRAM, 0x10),
            Ok(LastWriter::UnknownBeforeCoverage {
                from: Time::md(10),
                through: Time::md(10),
            })
        );

        writers.record_bytes(
            DRAM,
            0x10,
            &[0xde, 0xad, 0xbe, 0xef],
            AppliedWrite {
                origin: WriterOrigin::Instruction { pc: 0x8000_1008 },
                source: RISC32,
                lanes: 0,
                value: 0,
                at: Time::md(50),
            },
        );
        writers.record_byte(
            VRAM,
            0x04,
            AppliedWrite {
                origin: WriterOrigin::Dma { beat: 7 },
                source: DMA,
                lanes: 0,
                value: 0x42,
                at: Time::md(60),
            },
        );
        writers.retain(Time::md(65));

        assert_eq!(
            writers.last_writer(DRAM, 0x10),
            Ok(LastWriter::Covered {
                from: Time::md(10),
                through: Time::md(65),
                write: AppliedWrite {
                    origin: WriterOrigin::Instruction { pc: 0x8000_1008 },
                    source: RISC32,
                    lanes: 0,
                    value: 0xde,
                    at: Time::md(50),
                },
            })
        );
        assert_eq!(
            writers.last_writer(VRAM, 0x04),
            Ok(LastWriter::Covered {
                from: Time::md(10),
                through: Time::md(65),
                write: AppliedWrite {
                    origin: WriterOrigin::Dma { beat: 7 },
                    source: DMA,
                    lanes: 0,
                    value: 0x42,
                    at: Time::md(60),
                },
            })
        );
        assert_eq!(
            writers.last_writer(AddressSpace(99), 0),
            Err(DebugError::InvalidTarget)
        );
        assert_eq!(
            writers.last_writer(VRAM, 32),
            Err(DebugError::InvalidTarget)
        );
    }
}
