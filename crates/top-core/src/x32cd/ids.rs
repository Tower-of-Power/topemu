// SPDX-License-Identifier: MPL-2.0
//! Local dependency masks and the observation namespace (32xcd-composition.md, D4).
use top_bus::{Apply, CycleReq, ProbeEvent, Reservation, SourceId};
use top_time::{DomainId, M68000_TICKS, SH2_TICKS, Z80_TICKS};

use crate::{
    MasterSlot, Resource, ResourceTable, TableKind,
    exec::{MAX_MASTERS, static_table},
};

const MX_IDS: [u8; 7] = [0, 1, 2, 3, 4, 5, 6];
const MC_IDS: [u8; 6] = [0, 1, 2, 7, 8, 9];
const SESSION_IDS: [u8; 10] = [1, 2, 5, 3, 4, 6, 7, 8, 9, 10];
const CPU_PERIODS: [u32; 10] = [
    M68000_TICKS,
    Z80_TICKS,
    0,
    SH2_TICKS,
    SH2_TICKS,
    0,
    0,
    crate::mcd::SUB_PERIOD,
    0,
    0,
];
const MD_SLOTS: u8 = MasterSlot::MasterSh2 as u8;
const MD: u8 = (1 << MD_SLOTS) - 1;
const MX: u8 = (1 << MX_IDS.len()) - 1;
const MC: u8 = (1 << MC_IDS.len()) - 1;
const ROWS: usize = Resource::CdSubBus as usize + 1;
pub(crate) const CD_SLOTS: usize = MC_IDS.len() - MD_SLOTS as usize;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum LocalMaster {
    Mx(u8),
    Mc(u8),
}

const _: () =
    assert!(LocalMaster::Mc(crate::mcd::SUB_MASTER).combined().id() == crate::mcd::SUB_ACTIVITY);

impl LocalMaster {
    pub(crate) const fn combined(self) -> CombinedMaster {
        let id = match self {
            Self::Mx(slot) => MX_IDS[slot as usize],
            Self::Mc(slot) => MC_IDS[slot as usize],
        };
        CombinedMaster(id)
    }

    /// The common MD slots stay in MX. Only CD-local initiators have CD history.
    pub(crate) const fn cd_index(self) -> Option<usize> {
        match self {
            Self::Mc(slot) if slot >= MD_SLOTS && (slot as usize) < MC_IDS.len() => {
                Some((slot - MD_SLOTS) as usize)
            }
            _ => None,
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) struct CombinedMaster(u8);

impl CombinedMaster {
    pub(crate) const fn id(self) -> u8 {
        self.0
    }

    pub(crate) const fn source(self) -> SourceId {
        SourceId::Master(self.0)
    }

    pub(crate) const fn rank(self, reverse: bool) -> u8 {
        crate::application_rank(self.0, reverse)
    }

    pub(crate) const fn session_source(self) -> u8 {
        SESSION_IDS[self.0 as usize]
    }

    pub(crate) const fn domain(self) -> DomainId {
        if (self.0 as usize) < MX_IDS.len() {
            DomainId::Md
        } else {
            DomainId::Cd
        }
    }
}

pub(super) const fn session_source(id: u8) -> Option<u8> {
    if (id as usize) < SESSION_IDS.len() {
        Some(CombinedMaster(id).session_source())
    } else {
        None
    }
}

/// The origin of an SH transfer survives both the DREQ read and the destination store.
#[cfg(test)]
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) struct DmaOrigin {
    pub(crate) master: CombinedMaster,
    pub(crate) channel: u8,
    pub(crate) beat: u8,
}

#[cfg(test)]
impl DmaOrigin {
    pub(crate) const fn sh(chip: usize, channel: u8, beat: u8) -> Self {
        let slot = [MasterSlot::MasterDmac, MasterSlot::SlaveDmac][chip] as u8;
        Self {
            master: LocalMaster::Mx(slot).combined(),
            channel,
            beat,
        }
    }
}

pub(crate) const fn is_sh_dma(master: u8) -> bool {
    master
        == LocalMaster::Mx(MasterSlot::MasterDmac as u8)
            .combined()
            .id()
        || master == LocalMaster::Mx(MasterSlot::SlaveDmac as u8).combined().id()
}

pub(crate) fn cd_reservation(mut grant: Reservation) -> Reservation {
    grant.master = LocalMaster::Mc(grant.master).combined().id();
    grant
}

pub(crate) fn cd_application(mut effect: Apply, reverse: bool) -> Apply {
    if let SourceId::Master(slot) = effect.source {
        let master = LocalMaster::Mc(slot).combined();
        effect.source = master.source();
        effect.order = master.rank(reverse);
    }
    effect
}

pub(crate) fn cd_probe(event: ProbeEvent, master: CombinedMaster) -> ProbeEvent {
    let master = master.id();
    match event {
        ProbeEvent::Insn { pc, at, .. } => ProbeEvent::Insn { master, pc, at },
        ProbeEvent::HandlerEntry { pc, at, .. } => ProbeEvent::HandlerEntry { master, pc, at },
        ProbeEvent::InsnEnd { at, .. } => ProbeEvent::InsnEnd { master, at },
        ProbeEvent::Before { addr, kind, at, .. } => ProbeEvent::Before {
            master,
            addr,
            kind,
            at,
        },
        ProbeEvent::After {
            addr,
            data,
            size,
            pc,
            kind,
            at,
            ..
        } => ProbeEvent::After {
            master,
            size,
            pc,
            addr,
            data,
            kind,
            at,
        },
        ProbeEvent::AfterWithStatus {
            addr,
            data,
            status,
            size,
            pc,
            kind,
            at,
            ..
        } => ProbeEvent::AfterWithStatus {
            master,
            size,
            pc,
            addr,
            data,
            status,
            kind,
            at,
        },
        ProbeEvent::Accept { kind, at, .. } => ProbeEvent::Accept { master, kind, at },
        ProbeEvent::AddressError { attempted, clocks } => ProbeEvent::AddressError {
            attempted: CycleReq {
                master,
                ..attempted
            },
            clocks,
        },
    }
}

const fn mx_rows() -> [u8; ROWS] {
    let mut rows = [0; ROWS];
    let mut i = 0;
    while i < ROWS {
        if i < crate::x32::FAST.touchers.len() {
            rows[i] = crate::x32::FAST.touchers[i];
        }
        // Only the three common initiators project from MC into MX.
        rows[i] |= crate::mcd::FAST.touchers[i] & MD;
        i += 1;
    }
    rows[Resource::Dreq as usize] = MX;
    rows[Resource::AdapterLines as usize] = MX;
    rows[Resource::X32DisplayPage as usize] = MX;
    rows[Resource::Pwm as usize] = MX;
    rows
}

const fn mc_rows() -> [u8; ROWS] {
    let mut rows = [0; ROWS];
    let mut i = 0;
    while i < ROWS {
        rows[i] = crate::mcd::FAST.touchers[i];
        i += 1;
    }
    // MD cartridge routes remain visible in both projections, including
    // the mapper's persistent aperture for an installed cartridge.
    rows[Resource::Cartridge as usize] = MD;
    rows[Resource::CartridgeSave as usize] = MD;
    rows[Resource::CdPrgRam as usize] = MC;
    rows[Resource::CdWordRam as usize] = MC;
    rows[Resource::CdSubBus as usize] = MC;
    rows[Resource::Comm as usize] = MC;
    rows[Resource::AdapterControl as usize] = MC;
    rows
}

const MC_FAST: ResourceTable = ResourceTable {
    touchers: &mc_rows(),
    influencers: [MC; MAX_MASTERS],
    ..crate::mcd::FAST
};
const MC_EXACT: ResourceTable =
    ResourceTable::exact::<{ MC_IDS.len() }, ROWS>(crate::mcd::describe);
const MC_AUDIT: ResourceTable = ResourceTable {
    global: true,
    audit: true,
    ..MC_FAST
};

fn describe(seed: u64, mc: &ResourceTable) -> u64 {
    use top_state::xxh64;
    let seed = (crate::x32::FAST.describe)(seed);
    let seed = xxh64(seed, &mc.fingerprint().to_le_bytes());
    let seed = xxh64(xxh64(xxh64(seed, &MX_IDS), &MC_IDS), &SESSION_IDS);
    let seed = CPU_PERIODS
        .into_iter()
        .fold(seed, |seed, period| xxh64(seed, &period.to_le_bytes()));
    xxh64(seed, b"32X-CD:D4:native-boundaries-v1:main-service-v1")
}
fn describe_fast(seed: u64) -> u64 {
    describe(seed, &MC_FAST)
}
fn describe_exact(seed: u64) -> u64 {
    describe(seed, &MC_EXACT)
}
fn describe_audit(seed: u64) -> u64 {
    describe(seed, &MC_AUDIT)
}

const MX_FAST: ResourceTable = ResourceTable {
    touchers: &mx_rows(),
    influencers: [MX; MAX_MASTERS],
    describe: describe_fast,
    ..crate::x32::FAST
};
const MX_EXACT: ResourceTable = ResourceTable {
    x32_cart_trace: MX_FAST.x32_cart_trace,
    ..ResourceTable::exact::<{ MX_IDS.len() }, ROWS>(describe_exact)
};
const MX_AUDIT: ResourceTable = ResourceTable {
    global: true,
    audit: true,
    describe: describe_audit,
    ..MX_FAST
};

/// Both projections must be checked before using a route which crosses a link.
pub(crate) const fn tables(kind: TableKind) -> (&'static ResourceTable, &'static ResourceTable) {
    match kind {
        TableKind::Fast => (static_table!(MX_FAST), static_table!(MC_FAST)),
        TableKind::Exact => (static_table!(MX_EXACT), static_table!(MC_EXACT)),
        TableKind::Audit => (static_table!(MX_AUDIT), static_table!(MC_AUDIT)),
    }
}

const _: () = {
    assert!(MX_FAST.closed(MX_IDS.len()) && MC_FAST.closed(MC_IDS.len()));
    assert!(MX_EXACT.closed(MX_IDS.len()) && MC_EXACT.closed(MC_IDS.len()));
    assert!(MX_AUDIT.closed(MX_IDS.len()) && MC_AUDIT.closed(MC_IDS.len()));
};

#[cfg(test)]
mod tests {
    use super::*;
    use top_bus::{Class, CycleKind, CycleStatus};
    use top_time::Time;

    // Route and device requirements are independent of the installed masks.
    const MX_REQUIRED: &[(Resource, u8)] = &[
        (Resource::Main, 0x07),
        (Resource::Sound, 0x03),
        (Resource::Bridge, 0x03),
        (Resource::Board, 0x03),
        (Resource::Vdp, 0x03),
        (Resource::PairBus, 0x78),
        (Resource::Sdram, 0x78),
        (Resource::Cartridge, 0x7f),
        (Resource::CartridgeSave, 0x07),
        (Resource::AdapterControl, 0x7f),
        (Resource::Comm, 0x7f),
        (Resource::Dreq, 0x7f),
        (Resource::AdapterLines, 0x7f),
        (Resource::Pwm, 0x7f),
        (Resource::X32VdpRegisters, 0x7f),
        (Resource::X32Cram, 0x7f),
        (Resource::X32DrawPage, 0x7f),
        (Resource::X32DisplayPage, 0x7f),
        (Resource::MasterSh2Private, 0x28),
        (Resource::SlaveSh2Private, 0x50),
        (Resource::CdPrgRam, 0x07),
        (Resource::CdWordRam, 0x07),
    ];
    const MC_REQUIRED: &[(Resource, u8)] = &[
        (Resource::Main, 0x07),
        (Resource::Sound, 0x03),
        (Resource::Bridge, 0x03),
        (Resource::Board, 0x03),
        (Resource::Vdp, 0x03),
        (Resource::Cartridge, 0x07),
        (Resource::CartridgeSave, 0x07),
        (Resource::AdapterControl, 0x3f),
        (Resource::Comm, 0x3f),
        (Resource::CdPrgRam, 0x3f),
        (Resource::CdWordRam, 0x3f),
        (Resource::CdSubBus, 0x3f),
    ];

    #[test]
    fn both_local_tables_are_closed_and_cover_routes() {
        let md = crate::md::route_requirements().unwrap();
        for kind in [TableKind::Fast, TableKind::Exact, TableKind::Audit] {
            let (mx, mc) = tables(kind);
            assert!(mx.closed(7) && mc.closed(6));
            assert!(mx.covers(MX_REQUIRED) && mc.covers(MC_REQUIRED));
            for (resource, required) in md.into_iter().enumerate() {
                assert_eq!(
                    mx.touchers[resource] & required,
                    required,
                    "MX row {resource}"
                );
                assert_eq!(
                    mc.touchers[resource] & required,
                    required,
                    "MC row {resource}"
                );
            }
            assert_eq!(mx.global, kind != TableKind::Fast);
            assert_eq!(mc.global, mx.global);
            assert_eq!(mc.audit, mx.audit);
            assert_eq!(mx.audit, kind == TableKind::Audit);
        }
    }

    #[test]
    fn removing_a_toucher_preserves_closure_but_fails_coverage() {
        let mx = ResourceTable {
            touchers: &const {
                let mut rows = mx_rows();
                rows[Resource::Dreq as usize] &= !(1 << 5);
                rows
            },
            ..MX_FAST
        };
        let mc = ResourceTable {
            touchers: &const {
                let mut rows = mc_rows();
                rows[Resource::CdWordRam as usize] &= !(1 << 4);
                rows
            },
            ..MC_FAST
        };
        assert!(mx.closed(7) && mc.closed(6));
        assert!(!mx.covers(MX_REQUIRED));
        assert!(!mc.covers(MC_REQUIRED));
    }

    #[test]
    fn all_ten_master_sources_have_stable_domains_and_ranks() {
        let masters = [
            LocalMaster::Mx(0),
            LocalMaster::Mx(1),
            LocalMaster::Mx(2),
            LocalMaster::Mx(3),
            LocalMaster::Mx(4),
            LocalMaster::Mx(5),
            LocalMaster::Mx(6),
            LocalMaster::Mc(3),
            LocalMaster::Mc(4),
            LocalMaster::Mc(5),
        ];
        let session = [1, 2, 5, 3, 4, 6, 7, 8, 9, 10];
        for (i, local) in masters.into_iter().enumerate() {
            let id = u8::try_from(i).unwrap();
            let master = local.combined();
            assert_eq!(master.source(), SourceId::Master(id));
            assert_eq!(master.rank(false), id);
            assert_eq!(master.rank(true), 255 - id);
            assert_eq!(master.session_source(), session[i]);
            assert_eq!(
                master.domain(),
                if i < 7 { DomainId::Md } else { DomainId::Cd }
            );
            assert_eq!(local.cd_index(), i.checked_sub(7));
        }
        for common in 0..3 {
            assert_eq!(
                LocalMaster::Mc(common).combined(),
                LocalMaster::Mx(common).combined()
            );
            assert_eq!(LocalMaster::Mc(common).cd_index(), None);
        }
    }

    #[test]
    fn dma_origin_is_independent_of_target_and_peer() {
        let at = Time {
            domain: DomainId::Cd,
            edge: 24,
        };
        let write = Apply {
            source: SourceId::Master(4),
            class: Class::Change,
            at,
            order: 4,
            addr: 0x80100,
            written: 0x1234,
            sampled: 0,
            status: CycleStatus::Ok,
        };
        for reverse in [false, true] {
            for (local, combined) in [(2, 2), (4, 8), (5, 9)] {
                let effect = cd_application(
                    Apply {
                        source: SourceId::Master(local),
                        ..write
                    },
                    reverse,
                );
                let rank = if reverse { 255 - combined } else { combined };
                assert_eq!(
                    effect,
                    Apply {
                        source: SourceId::Master(combined),
                        order: rank,
                        ..write
                    }
                );
            }
        }
        for source in [SourceId::Device(3), SourceId::Stage(3), SourceId::Host] {
            let effect = Apply {
                source,
                at: Time::drive(4),
                ..write
            };
            assert_eq!(cd_application(effect, true), effect);
        }

        for (chip, id) in [(0, 5), (1, 6)] {
            let origin = DmaOrigin::sh(chip, 1, 2);
            let pop = CycleReq {
                master: origin.master.id(),
                request: Time::md(21),
                kind: CycleKind::Read,
                addr: 0x4012,
                ..CycleReq::default()
            };
            let store = CycleReq {
                kind: CycleKind::Write,
                addr: 0x0600_001c,
                request: Time::md(28),
                ..pop
            };
            assert_eq!(
                (pop.master, store.master, origin.channel, origin.beat),
                (id, id, 1, 2)
            );
        }
    }
}
