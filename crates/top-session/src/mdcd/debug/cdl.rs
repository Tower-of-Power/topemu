// SPDX-License-Identifier: MPL-2.0
//! Mega CD CPU coverage. The observer owns the append-only pass only while
//! running. The sparse tables and pinned export are outside discovery/replay.

use super::{
    CD_BRAM_SPACE, PRG_RAM_SPACE, SRAM_SPACE, TRACE, WORK_RAM_SPACE, Z80_RAM_SPACE, address_mask,
    slot_of,
};
use crate::{
    NativeSession, SparseCdl,
    debug::{
        cdl::summarize_space,
        md_evidence::{
            self as md, BACKUP, BIOS, BRAM, MAIN, PCM, PRG, PROGRAM, SOUND, SRAM, SUB, WORK, ZRAM,
        },
        svp::DSP,
        svp_evidence::{self, Pins},
    },
};
use alloc::{boxed::Box, collections::BTreeMap, sync::Arc, vec, vec::Vec};
use core::cell::OnceCell;
use top_core::{InputKind, MdCd, ProbeEvent, System, Time, cartridge::Mapper, observe::MdOrigin};
use top_host_api::{
    AddressSpace, CdlConfig, CdlFlags, CdlSummary, DebugError,
    evidence::{
        EvidenceBacking, EvidenceCut, EvidenceImage, EvidenceKind, EvidenceOrigin, EvidencePlane,
        EvidenceView, PhysicalEvidence, StoreDescriptor, StoreId,
    },
};
use top_probe::listing;

// V1 addresses are session memory spaces. V2 store IDs are independent.
pub(super) const ROM_SPACE: AddressSpace = AddressSpace(2);
pub(super) const BIOS_SPACE: AddressSpace = AddressSpace(9);
pub(super) const PCM_SPACE: AddressSpace = AddressSpace(13);

const STORES: [(StoreId, AddressSpace, &str); 9] = [
    (PROGRAM, ROM_SPACE, "Cartridge program"),
    (WORK, WORK_RAM_SPACE, "Main Work RAM"),
    (ZRAM, Z80_RAM_SPACE, "Z80 Sound RAM"),
    (SRAM, SRAM_SPACE, "Parallel SRAM"),
    (BIOS, BIOS_SPACE, "Mega CD BIOS"),
    (PRG, PRG_RAM_SPACE, "Sub PRG RAM"),
    (BRAM, CD_BRAM_SPACE, "Internal BRAM"),
    (PCM, PCM_SPACE, "PCM RAM"),
    (BACKUP, SRAM_SPACE, "Backup RAM cartridge"),
];

fn bytes(system: &System<MdCd>, store: StoreId) -> Option<&[u8]> {
    match store {
        PROGRAM => system.debug_cart_rom(),
        WORK => Some(system.work_ram()),
        ZRAM => Some(system.sound_ram()),
        SRAM => system.debug_cart_sram(),
        BIOS => Some(system.debug_cd_bios()),
        PRG => Some(system.cd_prg_ram()),
        BRAM => Some(system.export_cd_bram()),
        PCM => Some(system.debug_pcm_ram()),
        BACKUP if matches!(system.cartridge_board().mapper, Mapper::CdBackup(_)) => {
            Some(system.export_save())
        }
        _ => None,
    }
}

fn writable(system: &System<MdCd>, store: StoreId) -> bool {
    match store {
        PROGRAM => md::writable_program(system.cartridge_board().mapper),
        BIOS => false,
        _ => true,
    }
}

fn dictionary(system: &System<MdCd>) -> Result<SparseCdl<'static>, DebugError> {
    let mut stores = Vec::new();
    let mut planes = Vec::new();
    let mut writes = Vec::new();
    let chip = system.debug_svp();
    for (store, _, name) in STORES {
        if store == PROGRAM && chip.is_some() {
            continue;
        }
        let Some(image) = bytes(system, store) else {
            continue;
        };
        stores.push(StoreDescriptor {
            id: store,
            name,
            byte_len: image.len() as u64,
        });
        if writable(system, store) {
            writes.push(store);
        }
        let owners: &[_] = match store {
            PRG => &[MAIN, SOUND, SUB],
            BRAM | PCM => &[SUB],
            _ => &[MAIN, SOUND],
        };
        planes.extend(
            owners
                .iter()
                .map(|&producer| EvidencePlane { producer, store }),
        );
    }
    let producers: &'static [_] = if let Some(chip) = chip {
        md::svp_stores(&chip, &mut stores, &mut planes);
        writes.extend_from_slice(md::SVP_WRITABLE);
        stores.sort_unstable_by_key(|store| store.id);
        &[md::CD_CPUS[0], md::CD_CPUS[1], md::CD_CPUS[2], DSP]
    } else {
        &md::CD_CPUS
    };
    planes.sort_unstable();
    SparseCdl::with_dictionary(producers, stores.into(), planes.into(), writes.into())
}

#[derive(Clone, Copy)]
struct Open {
    pc: u32,
    pos: u32,
    limit: u32,
}

pub(crate) struct Mark(md::Mark, [Option<Open>; 3]);

pub(super) struct Run {
    config: CdlConfig,
    journal: md::Pass,
    open: [Option<Open>; 3],
}

impl Run {
    pub fn mark(&self) -> Mark {
        Mark(self.journal.mark(), self.open)
    }

    pub fn rewind(&mut self, mark: &Mark) {
        self.journal.rewind(&mark.0);
        self.open = mark.1;
    }

    pub fn origin(&mut self, event: MdOrigin) {
        let enabled = match event {
            MdOrigin::SvpWord { .. } => self.config.cpus.contains(top_host_api::MD_SSP1601_TRACE),
            MdOrigin::Cartridge { req, .. } => {
                // Keep replacement evidence even when the issuing CPU is
                // filtered. CDC DMA provenance and replacements are RE-MD-19.
                req.kind.is_write()
                    || slot_of(req.master)
                        .is_some_and(|slot| self.config.cpus.contains(TRACE[slot]))
            }
            _ => true,
        };
        let _ = self
            .journal
            .observe(event, enabled || md::shared_write(event));
    }

    pub fn probe(&mut self, event: &ProbeEvent) {
        match *event {
            ProbeEvent::Insn { master, pc, .. } => {
                if let Some(slot) = slot_of(master) {
                    self.open[slot] = self.config.cpus.contains(TRACE[slot]).then_some(Open {
                        pc: pc & address_mask(slot),
                        pos: 0,
                        limit: u32::MAX,
                    });
                }
            }
            ProbeEvent::Accept {
                master,
                kind: InputKind::Reset | InputKind::Interrupt,
                ..
            } => {
                if master == 1 {
                    self.origin(MdOrigin::SoundEnd);
                }
                self.journal.reset_cpu(master);
                self.close(master);
            }
            ProbeEvent::InsnEnd { master, .. } => self.close(master),
            _ => {}
        }
    }

    fn close(&mut self, master: u8) {
        if let Some(slot) = slot_of(master) {
            self.open[slot] = None;
        }
    }

    pub fn instruction(&mut self, master: u8, address: u32, data: &[u8]) {
        let Some(slot) = slot_of(master) else { return };
        let Some(open) = &mut self.open[slot] else {
            return;
        };
        let mask = address_mask(slot);
        if open.pos >= open.limit || address & mask != open.pc.wrapping_add(open.pos) & mask {
            return;
        }
        // The 68000 also announces lookahead words after the last operand.
        if slot != 1 && open.pos == 0 {
            let [hi, lo] = *data else { return };
            open.limit = u32::from(listing::m68k_bytes(u16::from_be_bytes([hi, lo])));
        }
        self.journal.instruction(master, open.pc, open.pos, data);
        open.pos = open.pos.saturating_add(if slot == 1 { 1 } else { 2 });
    }
}

pub(crate) struct Log {
    pub(super) sparse: SparseCdl<'static>,
    pub(super) run: Option<Box<Run>>,
    retained_cut: Time,
    frozen: OnceCell<Result<Pins, DebugError>>,
    initial_iram: Vec<u8>,
}

impl Log {
    pub(super) fn new(system: &System<MdCd>, config: CdlConfig) -> Result<Self, DebugError> {
        Ok(Self {
            sparse: dictionary(system)?,
            run: Some(Box::new(Run {
                config,
                journal: md::Pass::cd(),
                open: [None; 3],
            })),
            retained_cut: system.cut(),
            frozen: OnceCell::new(),
            initial_iram: Vec::new(),
        })
    }

    pub(super) fn seed(&mut self, system: &System<MdCd>) {
        if self.initial_iram.is_empty() {
            if let Some(chip) = system.debug_svp() {
                self.initial_iram.extend_from_slice(chip.iram);
            }
        }
    }

    fn stopped(&self) -> &Run {
        self.run.as_deref().expect("returned observer journal")
    }

    pub(super) fn config(&self) -> CdlConfig {
        self.stopped().config
    }

    fn view(&self) -> Result<EvidenceView<'_>, DebugError> {
        self.stopped().journal.view(&self.sparse)
    }

    pub(super) fn has_gap(&self, cut: Time) -> bool {
        self.retained_cut != cut
    }

    pub(super) fn clear(&mut self, cut: Time) {
        self.retained_cut = cut;
        self.frozen.take();
        self.sparse.clear();
        self.initial_iram.clear();
        let run = self.run.as_deref_mut().expect("stopped");
        run.open = [None; 3];
        run.journal.clear();
    }

    pub(super) fn retain(&mut self, system: &System<MdCd>, mut run: Box<Run>) {
        self.frozen.take();
        let cpus = run.config.cpus;
        run.journal.retain_cd(system, &mut self.sparse, |producer| {
            cpus.contains(match producer {
                MAIN => TRACE[0],
                SOUND => TRACE[1],
                SUB => TRACE[2],
                id if id == DSP.id => top_host_api::MD_SSP1601_TRACE,
                _ => unreachable!("Mega CD CPU producer"),
            })
        });
        self.retained_cut = system.cut();
        self.run = Some(run);
    }

    pub(super) fn read(
        &self,
        space: AddressSpace,
        offset: u64,
        len: usize,
    ) -> Result<Vec<CdlFlags>, DebugError> {
        let view = self.view()?;
        let store = view
            .stores()
            .iter()
            .find(|store| space_of(store.id) == Some(space))
            .ok_or(DebugError::InvalidTarget)?;
        if offset
            .checked_add(len as u64)
            .is_none_or(|end| end > store.byte_len)
        {
            return Err(DebugError::InvalidTarget);
        }
        let mut flags = vec![CdlFlags::NONE; len];
        let mut scratch = [CdlFlags::NONE; SparseCdl::MAX_READ_BYTES];
        for plane in view.planes().iter().filter(|p| p.store == store.id) {
            // The legacy map has no DSP attribution bit.
            if plane.producer == DSP.id {
                continue;
            }
            let cpu = if plane.producer == SOUND {
                CdlFlags::Z80
            } else {
                CdlFlags::M68K
            };
            let mut start = offset;
            for chunk in flags.chunks_mut(scratch.len()) {
                let part = &mut scratch[..chunk.len()];
                self.sparse
                    .read(store.id, Some(plane.producer), start, part)?;
                start += chunk.len() as u64;
                for (out, &byte) in chunk.iter_mut().zip(part.iter()) {
                    if !byte.is_empty() {
                        *out |= byte | cpu;
                    }
                }
            }
        }
        Ok(flags)
    }

    pub(super) fn summary(&self, epoch: u64) -> Result<CdlSummary, DebugError> {
        let mut spaces = Vec::new();
        for store in self.view()?.stores() {
            let Some(space) = space_of(store.id) else {
                continue;
            };
            let len = usize::try_from(store.byte_len).map_err(|_| DebugError::InvalidTarget)?;
            spaces.push(summarize_space(space, &self.read(space, 0, len)?));
        }
        Ok(CdlSummary {
            config: Some(self.config()),
            epoch,
            ram_code_writes: self.sparse.ram_code_writes(),
            spaces,
        })
    }
}

fn space_of(store: StoreId) -> Option<AddressSpace> {
    STORES.iter().find(|s| s.0 == store).map(|s| s.1)
}

// ADR-0085 pins images only at export. Keep the latest installation of
// each byte. Superseded bytes and stale prefetches are reported as losses
// instead of disassembling them from a different image.
impl Log {
    fn pins(&self, system: &System<MdCd>, view: EvidenceView<'_>) -> Result<Pins, DebugError> {
        let journal = &self.stopped().journal;
        let chip = system.debug_svp();
        let attached = chip.is_some();
        let cart = |store| attached && svp_evidence::cartridge(store);
        let Pins {
            mut images,
            mut origins,
        } = if let Some(chip) = chip {
            let svp = crate::debug::svp_view(system.cut(), Some(chip))?;
            svp_evidence::pins(
                &self.sparse,
                view,
                &self.initial_iram,
                &svp,
                journal.writes(system),
            )?
        } else {
            Pins {
                images: Vec::new(),
                origins: vec![
                    EvidenceOrigin {
                        generation: None,
                        mapping_revision: None
                    };
                    view.records().len()
                ],
            }
        };
        for store in view.stores().iter().filter(|store| !cart(store.id)) {
            let image = bytes(system, store.id).expect("installed store");
            images.push(EvidenceImage {
                store: store.id,
                generation: 0,
                writable: writable(system, store.id),
                bytes: Arc::from(image),
                labels: Arc::from([]),
            });
        }
        let mut latest = BTreeMap::new();
        for row in view.records().iter().chain(journal.excluded_writes()) {
            let (EvidenceBacking::Physical(span), EvidenceKind::Cycle { kind, .. }) =
                (row.backing, row.kind)
            else {
                continue;
            };
            if kind.is_write() && !cart(span.store) {
                let event = row.part.event;
                let last = latest.entry((span.store, span.start)).or_insert(event);
                if md::cd_order(system, *last, event).is_lt() {
                    *last = event;
                }
                let image = images
                    .iter_mut()
                    .find(|im| im.store == span.store)
                    .expect("declared store");
                image.generation += 1;
            }
        }
        for (row, origin) in view.records().iter().zip(&mut origins) {
            if let EvidenceBacking::Physical(span) = row.backing {
                if cart(span.store) {
                    continue;
                }
                let image = images
                    .iter()
                    .find(|im| im.store == span.store)
                    .expect("declared store");
                let current = journal.complete_writes(span.store)
                    && latest.get(&(span.store, span.start)).is_none_or(|&write| {
                        // Reads sample before writes at the same instant.
                        // Instructions belong to their fetch, even across a stop.
                        let sample = match row.kind {
                            EvidenceKind::Instruction { fetch: Some(fetch) } => fetch.event,
                            EvidenceKind::Cycle { kind, .. } if kind.is_write() => {
                                return write == row.part.event;
                            }
                            _ => row.part.event,
                        };
                        system
                            .compare_cd_cuts(write.at, sample.at)
                            .is_some_and(core::cmp::Ordering::is_lt)
                    });
                let index = usize::try_from(span.start).expect("bounded store");
                if current && u32::from(image.bytes[index]) == row.data {
                    origin.generation = Some(image.generation);
                }
                // Identify the observed translation within this producer/store.
                // A remap changes the delta even for identical instruction bytes.
                let logical = row.logical + u64::from(row.part.byte);
                origin.mapping_revision = Some(span.start.wrapping_sub(logical));
            }
        }
        images.sort_unstable_by_key(|image| (image.store, image.generation));
        Ok(Pins { images, origins })
    }
}

impl NativeSession<MdCd> {
    pub(super) fn cd_log(&self) -> Result<&Log, DebugError> {
        self.admit_debugger()?;
        self.staging
            .debug
            .as_ref()
            .and_then(|debug| debug.cdl.as_ref())
            .ok_or(DebugError::Unavailable)
    }
}

impl PhysicalEvidence for NativeSession<MdCd> {
    fn read(&self) -> Result<EvidenceView<'_>, DebugError> {
        self.cd_log()?.view()
    }

    fn freeze(&self) -> Result<EvidenceCut<'_>, DebugError> {
        let log = self.cd_log()?;
        if log.has_gap(self.system.cut()) {
            return Err(DebugError::Unavailable);
        }
        let view = log.view()?;
        let pins = log
            .frozen
            .get_or_init(|| log.pins(&self.system, view))
            .as_ref()
            .map_err(|error| *error)?;
        let debug = self.staging.debug.as_ref().ok_or(DebugError::Unavailable)?;
        Ok(EvidenceCut {
            view,
            cut: self.system.cut(),
            mapping_revision: self.system.debug_epoch(),
            symbol_revision: 0,
            origins: &pins.origins,
            images: &pins.images,
            access: Arc::downgrade(debug.cdl_access.as_ref().ok_or(DebugError::Unavailable)?),
        })
    }
}
