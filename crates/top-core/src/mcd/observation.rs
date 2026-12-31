// SPDX-License-Identifier: MPL-2.0
//! Mega CD observation namespace (ADR-0041 §2.7). The ordinary standalone
//! trace uses local slots. Joint inspection reports combined master IDs.
//! Session source IDs are translated separately at the debugger boundary.

use top_bus::{
    Apply, CycleKind, CycleReq, CycleStatus, Event, Observer, ProbeEvent, Reservation, Size,
    observe::{
        MdCartByte as Byte, MdOrigin,
        mcd::{self, CdcEvent},
    },
};
use top_time::{DomainTimebase, Time, Timebase};

use super::{
    MegaCdUnit,
    cdc::{self, Cdc},
    gate::Port,
    word::Mode,
};
use crate::run::ObservationBank;
use crate::x32cd::ids;
use crate::{
    AuditDeclaration, AuditError, Exec, Execution, MasterCounters, MasterSlot, Resource, Storage,
};

const _: () = assert!(ids::CD_SLOTS <= crate::run::MAX_SECOND_MASTERS);

/// CDC pointers are 16 bits wide over a 16 KiB buffer.
const RING: u16 = 0x3fff;

impl<S, Config> crate::md::Tower<S, MegaCdUnit, Config>
where
    crate::md::TowerOf<S, MegaCdUnit>: crate::Composition<Machine = Self>,
{
    pub(crate) fn with_cd_bank<X: Exec, T>(
        &mut self,
        exec: &mut Execution<'_, X>,
        reverse: bool,
        run: impl FnOnce(&mut Self, &mut Execution<'_, X>) -> T,
    ) -> T {
        let table = ids::tables(exec.policy().table_kind()).1;
        let sources = ids::cd_sources(reverse);
        let bank = self
            .expansion
            .observations
            .take()
            .filter(|bank| {
                core::ptr::eq(bank.table(), table) && core::ptr::eq(bank.sources(), sources)
            })
            .unwrap_or_else(|| ObservationBank::new(table, sources));
        let (bank, result) = exec
            .with_second_bank::<crate::md::TowerOf<S, MegaCdUnit>, _>(bank, |exec| run(self, exec));
        self.expansion.observations = Some(bank);
        result
    }
}

impl<'a, X: Exec> Execution<'a, X> {
    pub(super) const fn cd_events(&mut self) -> CdEvents<'_, 'a, X> {
        CdEvents(self)
    }

    pub(super) fn cd_wants_pc_registers(&self, slot: u8, pc: u32) -> bool {
        X::OBSERVED
            && self
                .second_bank()
                .and_then(|bank| bank.source(slot))
                .is_some_and(|source| self.policy().wants_pc_registers(source.master, pc))
    }

    pub(super) fn cd_boundary_horizon(&self, at: u64) -> u64 {
        if X::STEPPED && self.second_bank().is_some() {
            at
        } else {
            u64::MAX
        }
    }
}

/// The CD observation boundary. Requests and transactions stay in the MC
/// namespace until an observer, counter bank or stop collector consumes them.
pub(super) struct CdEvents<'b, 'a, X: Exec>(&'b mut Execution<'a, X>);

impl<X: Exec> CdEvents<'_, '_, X> {
    pub(super) fn observed(&self) -> bool {
        X::OBSERVED
            || (X::STEPPED
                && self
                    .0
                    .second_bank()
                    .is_some_and(|bank| bank.table().is_audit()))
    }

    pub(super) fn event(&mut self, slot: u8, event: &Event) {
        let master = self
            .0
            .second_bank()
            .and_then(|bank| bank.source(slot))
            .map_or(slot, |source| source.master);
        self.0.event(master, event);
    }

    pub(super) fn grant(&mut self, resource: Resource, grant: Reservation) {
        // Standalone CD reports the grant in its existing Cycle event.
        if X::OBSERVED
            && let Some(source) = self
                .0
                .second_bank()
                .and_then(|bank| bank.source(grant.master))
        {
            self.0.reserve(
                resource as u16,
                &Reservation {
                    master: source.master,
                    ..grant
                },
            );
        }
    }

    pub(super) fn count(&mut self, slot: u8, update: impl FnOnce(&mut MasterCounters)) {
        if X::COUNTED {
            if let Some(index) = self.history_slot(slot) {
                self.0.count_second(index, update);
            } else {
                self.0.count(|c| update(&mut c.masters[usize::from(slot)]));
            }
        }
    }

    pub(super) fn device_beat(&mut self, slot: u8) {
        if X::COUNTED && self.0.second_bank().is_some() {
            self.count(slot, |c| c.cycles += 1);
        }
    }

    pub(super) fn combined(&self) -> bool {
        self.0.second_bank().is_some()
    }

    /// Combined Word RAM changes are byte applications in physical RAM order.
    /// The standalone stream retains the legacy bus address and transfer width.
    pub(super) fn word_write(
        &mut self,
        effect: &Apply,
        bytes: impl IntoIterator<Item = (usize, u8)>,
    ) {
        for (addr, value) in bytes {
            self.apply(
                Storage::CdWordRam,
                &Apply {
                    addr: u32::try_from(addr).unwrap(),
                    written: u32::from(value),
                    ..*effect
                },
            );
        }
    }

    pub(super) fn apply(&mut self, storage: Storage, effect: &Apply) {
        let mut effect = *effect;
        if let Some(bank) = self.0.second_bank() {
            let local = effect.source;
            effect = ids::cd_application(effect, bank);
            if X::STEPPED
                && bank.table().is_audit()
                && let (top_bus::SourceId::Master(slot), top_bus::SourceId::Master(master)) =
                    (local, effect.source)
                && bank.table().touchers(storage.resource()) & (1 << slot) == 0
                && self.0.audit_error.is_none()
            {
                self.0.audit_error = Some(AuditError {
                    at: effect.at,
                    storage: storage.into(),
                    master,
                    missing: AuditDeclaration::Toucher,
                });
            }
        }
        self.0.apply(storage as u16, &effect);
    }

    pub(super) fn pc_registers(&mut self, registers: top_bus::observe::RegisterSample) {
        if X::OBSERVED
            && let Some(obs) = self.0.exec.observer()
        {
            obs.md_registers(Some(registers));
        }
    }

    // Resolve only successful effects. Crossings still carry the original
    // CPU request, even when the Z80 bridge selected a different MD address.
    pub(super) fn crossing(
        &mut self,
        cd: &super::CdPlayView<'_>,
        cross: &super::Crossing,
        at: u64,
        value: u16,
    ) {
        if !X::OBSERVED || !X::Obs::ENABLED || !X::Obs::PHYSICAL_EVIDENCE {
            return;
        }
        let req = *cross.cycle.req();
        let Some(obs) = self.0.exec.observer().filter(|o| {
            o.wants_physical_evidence()
                || req.kind.is_write()
                    && cd.config.boot.word_ram(cross.address)
                    && o.wants_mcd_writers()
        }) else {
            return;
        };
        let address = cross.address;
        let boot = cd.config.boot;
        // The VDP latches Word RAM one beat ahead of the word it receives.
        // Only FIFO telemetry can pair the two.
        let latch = X::Obs::VDP_DMA_FIFO
            && req.master == MasterSlot::MdVdpDma as u8
            && boot.word_ram(address)
            && !cross.word.main_blocked()
            && obs.wants_vdp_fifo();
        if req.master > 1 && !latch {
            return;
        }
        if boot.word_ram(address) {
            let mode = cross.word;
            let (view, lanes) = mode.observed(
                Port::Main,
                &CycleReq {
                    addr: address,
                    ..req
                },
                value,
            );
            obs.mcd_word(&mcd::WordAccess {
                req,
                at: Time::md(at),
                data: bus_data(&req, address, value),
                view,
                bank: mode.bank(Port::Main),
                priority: mode.stamp_priority(),
                lanes,
            });
            return;
        }
        let lanes = if boot.is_bios_aperture(address) && address & 2 == 0 && !req.kind.is_write() {
            [
                Byte::Storage(mcd::BIOS, 0x70 + (address & 1)),
                Byte::Storage(mcd::BIOS, 0x71),
            ]
        } else if (boot.base()..boot.base() + 0x20_0000).contains(&address)
            && address & 0x2_0000 != 0
        {
            let Some(offset) = cd.c.gate.debug_main_prg_offset(address) else {
                return;
            };
            let first = u32::try_from(offset).expect("512 KiB PRG RAM");
            [
                Byte::Storage(mcd::PRG, first),
                Byte::Storage(mcd::PRG, first + 1),
            ]
        } else {
            // Gate registers have no storage plane.
            if req.kind == CycleKind::Fetch && req.master == 0 {
                obs.md_origin(MdOrigin::OtherFetch);
            }
            return;
        };
        let data = bus_data(&req, address, value);
        obs.md_origin(MdOrigin::Cartridge {
            req,
            at,
            data,
            status: CycleStatus::Ok,
            lanes,
        });
    }

    pub(super) fn sub_origin(
        &mut self,
        island: &super::Island,
        req: &CycleReq,
        at: u64,
        data: u32,
        word_sample: Option<u16>,
    ) {
        if !X::OBSERVED
            || !X::Obs::ENABLED
            || !X::Obs::PHYSICAL_EVIDENCE
            || matches!(req.kind, CycleKind::Pin | CycleKind::Iack)
        {
            return;
        }
        let Some(obs) = self.0.exec.observer().filter(|o| {
            o.wants_physical_evidence()
                || word_sample.is_some() && req.kind.is_write() && o.wants_mcd_writers()
        }) else {
            return;
        };
        if let Some(old) = word_sample {
            let mode = island.lines.word_mode;
            let (view, lanes) = mode.observed(Port::Sub, req, old);
            obs.mcd_word(&mcd::WordAccess {
                req: CycleReq {
                    master: super::sub::SUB_ACTIVITY,
                    ..*req
                },
                at: super::cd(at),
                data: if req.kind.is_write() { req.data } else { data },
                view,
                bank: mode.bank(Port::Sub),
                priority: mode.stamp_priority(),
                lanes,
            });
            return;
        }
        let address = req.addr & 0xf_ffff;
        let write = req.kind.is_write();
        let miss = if write {
            Byte::IgnoredWrite
        } else {
            Byte::Unbacked
        };
        let low = |byte| {
            let mut lanes = [miss; 2];
            if req.strobes().1 {
                lanes[usize::from(req.size == Size::Word)] = byte;
            }
            lanes
        };
        let lanes = match address {
            0..=0x7_ffff if write && !island.gate.sub_prg_writable(address as usize) => [miss; 2],
            0..=0x7_ffff => [
                Byte::Storage(mcd::PRG, address),
                Byte::Storage(mcd::PRG, address + 1),
            ],
            0xe_0000..=0xe_ffff => low(Byte::Storage(mcd::BRAM, (address >> 1) & 0x1fff)),
            0xf_0000..=0xf_7fff if address & 0x2000 != 0 => low(Byte::Storage(
                mcd::PCM,
                (u32::from(island.pcm.bank) << 12) | ((address >> 1) & 0xfff),
            )),
            _ if req.kind == CycleKind::Fetch => [Byte::Unknown; 2],
            _ => return,
        };
        obs.md_origin(MdOrigin::Cartridge {
            req: CycleReq {
                master: super::sub::SUB_ACTIVITY,
                ..*req
            },
            at,
            data: if write { req.data } else { data },
            status: CycleStatus::Ok,
            lanes,
        });
    }

    /// The CDC sample to compare after an operation, taken only while the
    /// CDC stream has a consumer.
    pub(super) fn cdc_view(&mut self, cdc: &Cdc) -> Option<cdc::View> {
        if !X::OBSERVED || !X::Obs::ENABLED {
            return None;
        }
        self.0
            .exec
            .observer()
            .filter(|o| o.wants_mcd_cdc())
            .map(|_| cdc.view())
    }

    fn cdc_event(&mut self, event: CdcEvent) {
        if !X::OBSERVED || !X::Obs::ENABLED {
            return;
        }
        if let Some(obs) = self.0.exec.observer().filter(|o| o.wants_mcd_cdc()) {
            obs.mcd_cdc(&event);
        }
    }

    /// Serial byte `index` of the sector `raw` at absolute `frame` reached the
    /// decoder.
    pub(super) fn cdc_input(
        &mut self,
        before: &cdc::View,
        cdc: &Cdc,
        edge: u64,
        (frame, index): (u32, u16),
        raw: &[u8; 2352],
    ) {
        let after = cdc.view();
        let at = Time::drive(edge);
        if after.wa != before.wa {
            self.cdc_event(CdcEvent::Store {
                at,
                lba: crate::diagnostics::lba(frame),
                user: top_disc::mode2::format(raw).user_data(),
                index,
                ring: before.wa & RING,
            });
        }
        if index == 2351 && after.valid_until != before.valid_until {
            self.cdc_event(CdcEvent::Block {
                at,
                ring: after.pt.wrapping_sub(12) & RING,
                header: after.header,
                subheader: after.subheader,
                status: after.status,
                control: after.control,
            });
        }
    }

    pub(super) fn cdc_strobe(&mut self, before: &cdc::View, cdc: &Cdc, edge: u64) {
        let after = cdc.view();
        let [fetched, _] = after.dac.wrapping_sub(before.dac).to_le_bytes();
        self.cdc_event(CdcEvent::Strobe {
            at: super::cd(edge),
            destination: after.destination,
            fetch: before.dac & RING,
            fetched,
            buffered: before.buffered,
            latched: after.ready || after.staged,
        });
    }

    fn cdc_commit(&mut self, mode: Mode, storage: Storage, effect: &Apply) {
        let store = match storage {
            Storage::CdPrgRam => mcd::PRG,
            Storage::CdWordRam => mcd::WORD,
            _ => mcd::PCM,
        };
        self.cdc_event(CdcEvent::Commit {
            at: effect.at,
            store,
            offset: effect.addr,
            interleaved: storage == Storage::CdWordRam && mode.bank(Port::Sub).is_some(),
        });
    }

    /// One accepted access to the CDC ports. `req` carries the lanes and
    /// data; `offset` is the gate register.
    pub(super) fn cdc_port(
        &mut self,
        before: &cdc::View,
        cdc: &Cdc,
        (port, offset): (Port, u32),
        req: &CycleReq,
        at: Time,
    ) {
        let after = cdc.view();
        let (upper, lower) = req.strobes();
        let [_, _, _, value] = req.data.to_be_bytes();
        let write = req.kind.is_write() && port == Port::Sub;
        let event = match offset {
            8 if before.ready && !after.ready => CdcEvent::HostRead {
                at,
                main: port == Port::Main,
            },
            4 if write && upper => CdcEvent::Abort { at },
            6 if write && lower => match before.selected {
                1 if value & 2 == 0 => CdcEvent::Abort { at },
                6 if before.output_enabled => CdcEvent::Trigger {
                    at,
                    destination: before.destination,
                    ring: before.dac & RING,
                    length: u32::from(before.dbc) + 1,
                },
                15 => CdcEvent::Abort { at },
                _ => return,
            },
            _ => return,
        };
        self.cdc_event(event);
    }

    /// RES0 empties the FIFO without a port access.
    pub(super) fn cdc_reset(&mut self, edge: u64) {
        self.cdc_event(CdcEvent::Abort {
            at: super::cd(edge),
        });
    }

    fn cdc_prg(&mut self, effect: &Apply) {
        if !X::OBSERVED || !X::Obs::ENABLED || !X::Obs::PHYSICAL_EVIDENCE {
            return;
        }
        let Some(obs) = self
            .0
            .exec
            .observer()
            .filter(|o| o.wants_physical_evidence())
        else {
            return;
        };
        obs.md_origin(MdOrigin::Cartridge {
            req: CycleReq {
                master: ids::LocalMaster::Mc(super::CDC_DMA).combined().id(),
                addr: effect.addr,
                data: effect.written,
                kind: CycleKind::Write,
                size: Size::Word,
                ..CycleReq::default()
            },
            at: effect.at.edge,
            data: effect.written,
            status: CycleStatus::Ok,
            lanes: [
                Byte::Storage(mcd::PRG, effect.addr),
                Byte::Storage(mcd::PRG, effect.addr + 1),
            ],
        });
    }

    pub(super) fn cdc_apply(&mut self, mode: Mode, storage: Storage, effect: &Apply) {
        self.cdc_commit(mode, storage, effect);
        if storage == Storage::CdPrgRam {
            self.cdc_prg(effect);
        }
        if storage == Storage::CdWordRam {
            self.word_device(
                mode,
                CycleReq {
                    master: super::CDC_DMA,
                    addr: effect.addr,
                    data: effect.written,
                    kind: CycleKind::Write,
                    size: Size::Word,
                    ..CycleReq::default()
                },
                effect.at.edge,
                u16::MAX,
            );
            if self.combined() {
                let address = effect.addr as usize;
                let [_, _, hi, lo] = effect.written.to_be_bytes();
                self.word_write(effect, [(address, hi), (address + 1, lo)]);
                return;
            }
        }
        self.apply(storage, effect);
    }

    /// Device addresses are already in physical 2M order. A stamp store
    /// can leave either byte, or even three of its four pixels, untouched.
    pub(super) fn word_device(&mut self, mode: Mode, req: CycleReq, edge: u64, mask: u16) {
        if !X::OBSERVED || !X::Obs::ENABLED || !X::Obs::PHYSICAL_EVIDENCE {
            return;
        }
        let Some(obs) = self.0.exec.observer().filter(|o| {
            o.wants_physical_evidence() || req.kind.is_write() && o.wants_mcd_writers()
        }) else {
            return;
        };
        let [_, _, hi, lo] = req.data.to_be_bytes();
        let masks = mask.to_be_bytes();
        let lanes = core::array::from_fn(|i| {
            (masks[i] != 0).then_some(mcd::WordLane {
                offset: req.addr + u32::from(i != 0),
                mask: masks[i],
                packed: [hi, lo][i],
            })
        });
        let view = if req.master == super::CDC_DMA {
            mcd::WordView::Dma
        } else {
            mcd::WordView::Stamp
        };
        obs.mcd_word(&mcd::WordAccess {
            req: CycleReq {
                master: ids::LocalMaster::Mc(req.master).combined().id(),
                ..req
            },
            at: super::cd(edge),
            data: req.data,
            view,
            bank: mode.bank(Port::Sub),
            priority: mode.stamp_priority(),
            lanes,
        });
    }

    pub(super) fn instruction_bytes(&mut self, master: u8, at: u64, address: u32, bytes: &[u8]) {
        if X::OBSERVED
            && let Some(obs) = self.0.exec.observer()
        {
            if X::Obs::ENABLED && X::Obs::PHYSICAL_EVIDENCE && obs.wants_physical_evidence() {
                obs.md_origin(MdOrigin::MainByte { at });
            }
            obs.md_bytes(master, address, bytes);
        }
    }

    fn history_slot(&self, slot: u8) -> Option<u8> {
        self.0.second_bank()?.source(slot)?.history
    }

    pub(super) fn committed(&mut self, slot: u8, edge: u64) {
        if X::OBSERVED
            && let Some(index) = self.history_slot(slot)
        {
            self.0.note_second_commit(index, edge);
        }
    }

    pub(super) fn interrupt_at(&mut self, slot: u8, edge: Option<u64>) {
        if (X::OBSERVED || X::STEPPED)
            && let Some(index) = self.history_slot(slot)
        {
            let _ = self.0.set_second_interrupt_acceptance(index, edge);
        }
    }

    pub(super) fn probe(&mut self, event: &ProbeEvent, commit: Option<u64>, time: &DomainTimebase) {
        if !self.combined() {
            self.0
                .probe_with_rules(event, None, super::sub::SUB_PROBE_RULES);
            return;
        }
        self.0.probe_second(*event, commit, |through| {
            Time::md(time.align_after(&super::MD, through))
        });
    }
}

fn bus_data(req: &CycleReq, address: u32, value: u16) -> u32 {
    if req.kind.is_write() {
        req.data
    } else if req.size == Size::Byte {
        u32::from(value.to_be_bytes()[(address & 1) as usize])
    } else {
        u32::from(value)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::mcd::bram_tests::build;
    use crate::md::MdPass;
    use crate::run::Pass;
    use crate::{Inspect, MdCd, ResourceTable, Rewind, RuleMatch, StopSite, TableKind};
    use alloc::{vec, vec::Vec};
    use top_bus::{Class, CycleReq, CycleStatus, Flow};
    use top_time::DomainId;

    #[derive(Default)]
    struct CdTrace {
        events: Vec<(u8, Event)>,
        grants: Vec<Reservation>,
        applications: Vec<(u16, Apply)>,
    }

    impl Observer for CdTrace {
        type Reason = Vec<RuleMatch<ProbeEvent>>;
        const ENABLED: bool = true;

        fn event(&mut self, master: u8, event: &Event) {
            self.events.push((master, *event));
        }

        fn apply(&mut self, storage: u16, effect: &Apply) {
            self.applications.push((storage, *effect));
        }

        fn reserve(&mut self, _: u16, grant: &Reservation) {
            self.grants.push(*grant);
        }

        fn wants_pc_registers(&self, master: u8, pc: u32) -> bool {
            master == 7 && pc == 0x100
        }

        fn probe(&mut self, event: &ProbeEvent, _: bool) -> Flow<Self::Reason> {
            Flow::Stop(vec![RuleMatch {
                rule_id: 1,
                reason: *event,
            }])
        }
    }

    impl Rewind for CdTrace {
        type Mark = ();
        fn mark(&mut self) {}
        fn rewind(&mut self, (): &()) {}
    }

    fn cd(edge: u64) -> Time {
        Time {
            domain: DomainId::Cd,
            edge,
        }
    }

    #[test]
    fn register_filter_uses_the_combined_master_before_session_translation() {
        let kind = TableKind::Exact;
        let mut inspect = Inspect::trace(CdTrace::default(), kind);
        let mut exec = Execution::new(&mut inspect, 700, ids::tables(kind).0);
        let bank = ObservationBank::new(ids::tables(kind).1, ids::cd_sources(false));
        assert!(!exec.cd_wants_pc_registers(3, 0x100));
        exec.with_second_bank::<MdCd, _>(bank, |exec| {
            assert!(exec.cd_wants_pc_registers(3, 0x100));
            assert!(!exec.cd_wants_pc_registers(4, 0x100));
            assert_eq!(crate::S32xCd::debugger_source(7), Some(8));
        });
        assert!(!exec.cd_wants_pc_registers(3, 0x100));
    }

    #[test]
    fn simultaneous_local_slot_three_uses_separate_history() {
        let kind = TableKind::Exact;
        let mut inspect = Inspect::trace(CdTrace::default(), kind);
        let system = build(&[0x60, 0xfe], true, false, 1);
        let mut receipts = system.joint_receipts();
        let time = DomainTimebase::new(top_time::Epoch::NTSC_CD);
        let mut exec = Execution::new(&mut inspect, 700, ids::tables(kind).0)
            .with_joint_matches::<MdCd, _>(0, Pass::Scan, &receipts);
        let bank = ObservationBank::new(ids::tables(kind).1, ids::cd_sources(true));
        exec.with_second_bank::<MdCd, _>(bank, |exec| {
            // These are the same instant even though the two edge numbers differ.
            let sh = ProbeEvent::Insn {
                master: 3,
                at: 567,
                pc: 0x200,
            };
            let sub = ProbeEvent::Insn {
                master: 3,
                at: 176,
                pc: 0x100,
            };
            exec.last_commit[3] = 567;
            exec.count(|c| c.masters[3].steps += 1);
            exec.probe_with_rules(&sh, None, crate::x32::SH2_PROBE_RULES);
            let mut events = exec.cd_events();
            events.count(3, |c| c.steps += 2);
            events.probe(&sub, None, &time);
            events.probe(&sub, None, &time);

            let hits = &exec.requests;
            assert_eq!(hits.len(), 3);
            assert_eq!(hits[0].cut, Time::md(567));
            assert_eq!(hits[1].cut, cd(176));
            assert_eq!(hits[2].cut, cd(176));
            assert!(hits.iter().all(|hit| hit.pending));
            assert_eq!(
                (hits[0].source, hits[0].at, hits[0].occurrence),
                (top_bus::SourceId::Master(3), Time::md(567), 0)
            );
            assert_eq!(
                (hits[1].source, hits[1].at, hits[1].occurrence),
                (top_bus::SourceId::Master(7), cd(176), 0)
            );
            assert_eq!(hits[2].occurrence, 1);
            assert_eq!(exec.exec.counters.masters[3].steps, 1);
            assert_eq!(exec.second_bank().unwrap().counters(0).unwrap().steps, 2);

            let mut events = exec.cd_events();
            events.probe(
                &ProbeEvent::Accept {
                    master: 3,
                    at: 180,
                    kind: top_bus::InputKind::Interrupt,
                },
                None,
                &time,
            );
            events.probe(
                &ProbeEvent::InsnEnd { master: 3, at: 184 },
                Some(180),
                &time,
            );
            events.probe(
                &ProbeEvent::HandlerEntry {
                    master: 3,
                    at: 184,
                    pc: 0x400,
                },
                Some(180),
                &time,
            );
            assert_eq!(exec.irq_at[3], None);
            assert!(exec.boundaries[6..8].iter().all(Option::is_none));
        });
        let report = exec.finish_joint::<MdCd>(system.machine());
        assert!(receipts.accept::<MdCd>(
            system.machine(),
            &report.pass.receipts,
            &report.second,
            cd(181)
        ));
        let mut boundaries = receipts.announcements();
        let end = boundaries.next().unwrap();
        let handler = boundaries.next().unwrap();
        assert_eq!(end.event(), ProbeEvent::InsnEnd { master: 7, at: 184 });
        assert_eq!(end.at(), cd(184));
        assert_eq!(
            handler.event(),
            ProbeEvent::HandlerEntry {
                master: 7,
                at: 184,
                pc: 0x400
            }
        );
        assert_eq!(
            (handler.at(), handler.accepted_at()),
            (cd(184), Some(cd(180)))
        );
        assert_eq!(report.second.interrupt_acceptance(0), None);
    }

    #[test]
    fn cd_observer_translates_grants_effects_and_attempted_requests() {
        const MISSING: ResourceTable = ResourceTable {
            touchers: &[0; Resource::CdSubBus as usize + 1],
            ..*ids::tables(TableKind::Audit).1
        };
        let kind = TableKind::Audit;
        let mut inspect = Inspect::trace(CdTrace::default(), kind);
        let mut exec = Execution::new(&mut inspect, 100, ids::tables(kind).0);
        let time = DomainTimebase::new(top_time::Epoch::NTSC_CD);
        let bank = ObservationBank::new(ids::tables(kind).1, ids::cd_sources(true));
        let (bank, ()) = exec.with_second_bank::<MdCd, _>(bank, |exec| {
            // Trace observers may return Stop for every probe. Only a
            // collector with a filter should retain those requests.
            exec.cd_events()
                .probe(&ProbeEvent::InsnEnd { master: 3, at: 0 }, None, &time);
            assert!(exec.requests.is_empty());
        });
        let system = build(&[0x60, 0xfe], true, false, 1);
        let mut exec = exec.with_joint_matches::<MdCd, _>(0, Pass::Scan, &system.joint_receipts());
        let attempted = CycleReq {
            master: 3,
            addr: 0x80001,
            request: cd(4),
            ..CycleReq::default()
        };
        let effect = Apply {
            source: top_bus::SourceId::Master(3),
            class: Class::Change,
            at: cd(4),
            order: 252,
            addr: 0x80000,
            written: 0xabcd,
            sampled: 0,
            status: CycleStatus::Ok,
        };
        let grant = Reservation {
            master: 3,
            seq: 10,
            grant: cd(0),
            end: Some(cd(4)),
        };
        let event = Event::Input {
            kind: top_bus::InputKind::Wake,
            at: 4,
        };
        exec.with_second_bank::<MdCd, _>(bank, |exec| {
            let mut events = exec.cd_events();
            events.event(3, &event);
            events.grant(Resource::CdSubBus, grant);
            events.apply(Storage::CdWordRam, &effect);
            events.committed(3, 4);
            events.probe(
                &ProbeEvent::AddressError {
                    attempted,
                    clocks: 4,
                },
                None,
                &time,
            );

            assert_eq!(exec.exec.obs.events, [(7, event)]);
            assert_eq!(exec.exec.obs.grants, [Reservation { master: 7, ..grant }]);
            assert_eq!(
                exec.exec.obs.applications,
                [(
                    Storage::CdWordRam as u16,
                    Apply {
                        source: top_bus::SourceId::Master(7),
                        order: 248,
                        ..effect
                    }
                )]
            );
            assert_eq!(
                exec.requests[0].site,
                StopSite::Probe(ProbeEvent::AddressError {
                    attempted: CycleReq {
                        master: 7,
                        ..attempted
                    },
                    clocks: 4,
                })
            );
            assert_eq!(exec.requests[0].at, cd(4));
            assert_eq!(exec.requests[0].cut, Time::md(13));
            assert!(!exec.requests[0].pending); // The earlier application committed at this edge.
            assert_eq!(exec.last_commit[3], u64::MAX);
            assert_eq!(exec.audit_error, None);
        });
        // Removing the local bit reports an audit fault under the combined ID.
        let bank = ObservationBank::new(&MISSING, ids::cd_sources(true));
        exec.with_second_bank::<MdCd, _>(bank, |exec| {
            exec.cd_events().apply(Storage::CdWordRam, &effect);
            assert_eq!(
                exec.audit_error,
                Some(AuditError {
                    at: cd(4),
                    storage: Storage::CdWordRam.into(),
                    master: 7,
                    missing: AuditDeclaration::Toucher,
                })
            );
        });
    }
}
