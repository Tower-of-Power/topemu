// SPDX-License-Identifier: MPL-2.0
//! Physical expansion selects and the independent synthetic seam routes.
use top_bus::{CycleKind, CycleReq, SampleAt, Size, Timing};
use top_state::{StateError, xxh64};
use top_time::DomainId;

use crate::{ArbiterId, Composition, MasterSlot, Resource, ResourceTable, Storage, mcd::Boot};

use super::{
    M_MASTERS, MASTERS,
    map::{CartridgeSlot, Map, Select},
};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum MdSelect {
    Host,
    CdBios,
    CdPort,
    Vacant,
    X32(Select),
}

#[inline]
pub(crate) fn cd_select(boot: Boot, address: u32) -> MdSelect {
    if boot.selects(address) {
        MdSelect::CdPort
    } else if boot.is_bios_aperture(address) {
        MdSelect::CdBios
    } else if boot == Boot::Disc && (0x40_0000..=0x7f_ffff).contains(&address) {
        MdSelect::Vacant
    } else {
        MdSelect::Host
    }
}

/// Classify a Main-bus access after the host has translated any Z80 bank.
/// Keep the request intact for lane selection and for matching receipts.
#[inline]
pub(crate) fn md_select(
    address: u32,
    req: &CycleReq,
    cd: Option<Boot>,
    adapter: Option<(&Map, CartridgeSlot)>,
) -> MdSelect {
    if let Some(boot) = cd {
        let target = cd_select(boot, address);
        if target != MdSelect::Host {
            if target == MdSelect::Vacant
                && let Some((map, CartridgeSlot::PagedRam)) = adapter
                && (!map.aden || map.rv)
            {
                return MdSelect::X32(Select::Cartridge(address));
            }
            return target;
        }
    }
    let Some((map, slot)) = adapter else {
        return MdSelect::Host;
    };
    // Keep the host path for hazardous Z80 adapter writes (U-0206).
    if req.master == MasterSlot::Z80 as u8
        && req.kind.is_write()
        && matches!(address, 0x84_0000..=0x9f_ffff | 0xa1_5100..=0xa1_53ff)
    {
        return MdSelect::Host;
    }
    if slot == CartridgeSlot::Inserted && map.aden && map.rv {
        // U-0201: the native DMA source keeps its own select, even in
        // the vector page and the CPU's RV holes.
        if req.master == MasterSlot::MdVdpDma as u8 && address <= 0x3f_ffff {
            return MdSelect::X32(Select::Cartridge(address));
        }
        if matches!(address & !3, 0x1070 | 0x2070 | 0x3070) {
            return MdSelect::X32(Select::Float);
        }
    }
    let select = map.select(address);
    if slot == CartridgeSlot::PagedRam {
        // crates/top-cart/src/x32cd/ram_cart.rs. Keep the physical Main address on the route
        // so the CD BIOS shortcut cannot consume a translated PCB access.
        if (0xa1_3000..=0xa1_30ff).contains(&address) && select == Select::Host {
            return if req.kind.is_write() && (!map.aden || map.rv) {
                MdSelect::X32(Select::Cartridge(address))
            } else {
                MdSelect::Vacant
            };
        }
        if matches!(select, Select::Cartridge(_)) {
            return if req.kind.is_write() && (0x88_0000..=0x8f_ffff).contains(&address) {
                MdSelect::Vacant
            } else {
                MdSelect::X32(Select::Cartridge(address))
            };
        }
    }
    // crates/top-core/src/x32cd/mod.rs register map: neither high ROM window supplies data on pure disc,
    // even with ADEN set. RV cannot redirect a vacant window to CD.
    if slot == CartridgeSlot::Empty
        && (matches!(select, Select::Cartridge(_))
            || matches!(address, 0..=0x3f_ffff | 0x88_0000..=0x9f_ffff)
            || (select == Select::Host && (0xa1_3000..=0xa1_30ff).contains(&address)))
    {
        MdSelect::Vacant
    } else if cd.is_some()
        && matches!(select, Select::Cartridge(_))
        && req.kind.is_write()
        && (0x88_0000..=0x8f_ffff).contains(&address)
    {
        // The fixed 32X CD ROM window is read-only. The banked window
        // forwards writes to the selected child (crates/top-core/src/x32cd/mod.rs register map).
        MdSelect::X32(Select::Float)
    } else {
        MdSelect::X32(select)
    }
}

pub(super) const BUS_RESOURCES: [Resource; 4] = [
    Resource::Main,
    Resource::Sound,
    Resource::PairBus,
    Resource::Cartridge,
];

pub(super) const CART: u32 = 0;
pub(super) const COMM: u32 = 1;
pub(super) const SDRAM: u32 = 2;
/// Selects the same object through the slower aperture.
pub(super) const SLOW: u32 = 4;
const ADDRESS_CLASSES: [u32; 8] = [
    CART,
    COMM,
    SDRAM,
    3,
    SLOW | CART,
    SLOW | COMM,
    SLOW | SDRAM,
    SLOW | 3,
];
/// Latest end of a cycle, in ticks after its target select.
const SPAN: u64 = 5;
pub(super) const CART_BUS: u8 = 1 << ArbiterId::Cartridge as u8;
const MAIN: u8 = 1 << ArbiterId::Main as u8;
const SOUND: u8 = 1 << ArbiterId::Sound as u8;
const PAIR: u8 = 1 << ArbiterId::Pair as u8;

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) struct Route {
    pub storage: Storage,
    pub initiator: u8,
    /// Ticks from the target select to the effect.
    pub lead: u64,
    /// Ticks from the effect to the end.
    pub hold: u64,
}

impl Route {
    pub fn buses(self) -> u8 {
        self.initiator | if self.cart() { CART_BUS } else { 0 }
    }

    pub const fn cart(self) -> bool {
        matches!(self.storage, Storage::X32Cartridge)
    }
}

/// Synthetic requests use a separate port. No guest address reaches this
/// decoder. Unsupported kinds, widths or address classes have no route.
pub(super) const fn route(req: &CycleReq) -> Option<Route> {
    const M68K: u8 = MasterSlot::M68000 as u8;
    const Z80: u8 = MasterSlot::Z80 as u8;
    const VDP: u8 = MasterSlot::MdVdpDma as u8;
    const FIRST_X: u8 = MasterSlot::MasterSh2 as u8;
    const LAST_X: u8 = MasterSlot::SlaveDmac as u8;
    if !matches!(req.request.domain, DomainId::Md)
        || !matches!(req.size, Size::Word)
        || !matches!(req.kind, CycleKind::Read | CycleKind::Write)
    {
        return None;
    }
    let initiator = match req.master {
        M68K | VDP => MAIN,
        Z80 => MAIN | SOUND,
        FIRST_X..=LAST_X => PAIR,
        _ => return None,
    };
    let storage = match object(req.addr) {
        CART => Storage::X32Cartridge,
        COMM => Storage::X32Comm,
        SDRAM if req.master as usize >= M_MASTERS => Storage::X32Sdram,
        _ => return None,
    };
    let (lead, hold) = if req.addr & SLOW == 0 { (1, 1) } else { (3, 2) };
    Some(Route {
        storage,
        initiator,
        lead,
        hold,
    })
}

/// The object an address class selects, through either aperture.
pub(super) const fn object(addr: u32) -> u32 {
    if addr < 2 * SLOW { addr & !SLOW } else { addr }
}

pub(super) const fn timing(route: Route, grant: u64, select: u64) -> Timing {
    let effect = select.checked_add(route.lead);
    Timing {
        grant,
        sample: SampleAt::None,
        effect,
        end: match effect {
            Some(effect) => effect.checked_add(route.hold),
            None => None,
        },
    }
}

pub(super) const fn start_fits(at: u64) -> bool {
    at <= u64::MAX - SPAN
}

// W1/W8: the seam uses explicit reach and conservatively treats waiters as
// inhibiting. This is separate from route decoding, so W2 can check it.
pub(super) const NEVER_REACH: [u8; MASTERS] = [
    SOUND | PAIR,
    PAIR,
    SOUND | PAIR,
    MAIN | SOUND,
    MAIN | SOUND,
    MAIN | SOUND,
    MAIN | SOUND,
];
const WAITERS_INHIBIT: u8 = MAIN | SOUND | PAIR | CART_BUS;

fn sweep(mut visit: impl FnMut(&CycleReq, Option<Route>)) {
    for master in 0..u8::try_from(MASTERS).expect("master mask") {
        for addr in ADDRESS_CLASSES {
            for size in [Size::Byte, Size::Word, Size::Long] {
                for kind in [
                    CycleKind::Read,
                    CycleKind::Write,
                    CycleKind::Fetch,
                    CycleKind::Iack,
                    CycleKind::IoRead,
                    CycleKind::IoWrite,
                    CycleKind::RmwRead,
                    CycleKind::RmwWrite,
                    CycleKind::Pin,
                ] {
                    let req = CycleReq {
                        master,
                        addr,
                        size,
                        kind,
                        request: top_time::Time::md(0),
                        ..CycleReq::default()
                    };
                    visit(&req, route(&req));
                }
            }
        }
    }
}

pub(super) fn describe(seed: u64) -> u64 {
    let mut digest = xxh64(seed, &NEVER_REACH);
    digest = xxh64(digest, &[WAITERS_INHIBIT]);
    sweep(|_, entry| {
        if let Some(route) = entry {
            digest = xxh64(digest, &(route.storage as u16).to_le_bytes());
            digest = xxh64(digest, &[route.buses()]);
            let timing = timing(route, 0, 0);
            for edge in [timing.effect, timing.end] {
                digest = xxh64(digest, &edge.expect("fixture timing").to_le_bytes());
            }
        } else {
            digest = xxh64(digest, &[0]);
        }
    });
    let md = crate::Md::table(crate::TableKind::Fast).fingerprint();
    super::pair::describe(xxh64(digest, &md.to_le_bytes()))
}

pub(super) fn validate<const SCI_LINK: bool>(
    tables: [&ResourceTable; 3],
    mut required: [u8; Resource::COUNT],
    never_reach: [u8; MASTERS],
) -> Result<(), StateError> {
    let mut valid = true;
    required[Resource::PairBus as usize] |= super::X_MASK;
    required[Resource::Sdram as usize] |= super::X_MASK;
    for resource in [
        Resource::X32VdpRegisters,
        Resource::X32Cram,
        Resource::X32DrawPage,
    ] {
        required[resource as usize] |= super::ALL;
    }
    required[Resource::MasterSh2Private as usize] |=
        (1 << MasterSlot::MasterSh2 as u8) | (1 << MasterSlot::MasterDmac as u8);
    required[Resource::SlaveSh2Private as usize] |=
        (1 << MasterSlot::SlaveSh2 as u8) | (1 << MasterSlot::SlaveDmac as u8);
    if SCI_LINK {
        required[Resource::MasterSh2Private as usize] |= 1 << MasterSlot::SlaveSh2 as u8;
        required[Resource::SlaveSh2Private as usize] |= 1 << MasterSlot::MasterSh2 as u8;
    }
    sweep(|req, entry| {
        let Some(route) = entry else { return };
        // W2: with a map-independent decoder, Never is the only restricted
        // reach. W3's map dimension has a single state.
        valid &= route.buses() & never_reach[usize::from(req.master)] == 0;
        let master = 1 << req.master;
        // V5: each aperture's monotone timing also resolves its open waits.
        valid &= route.lead >= 1 && route.hold >= 1 && route.lead + route.hold <= SPAN;
        for (grant, select) in [(0, 0), (0, 1), (u64::MAX - SPAN, u64::MAX - SPAN)] {
            let timing = timing(route, grant, select);
            valid &= timing.valid_for(grant)
                && timing.effect.is_some_and(|edge| edge > select)
                && timing.end.is_some_and(|end| timing.effect < Some(end));
        }
        required[route.storage.resource() as usize] |= master;
        for (bus, res) in BUS_RESOURCES.into_iter().enumerate() {
            if route.buses() & (1 << bus) != 0 {
                required[res as usize] |= master;
            }
        }
    });
    // V1–V4/W4: the seam has only Other/Open objects. No route returns a
    // storage witness or a closed response, including cartridge reads.
    // V6: installed resource influence closure. W5–W7/W9: the seam has
    // no reservation-view device, sample/decision lead, deadline or core
    // input. External deadlines/grants therefore confer no early start.
    valid &= tables.into_iter().all(|table| {
        table.closed(MASTERS)
            && required
                .iter()
                .enumerate()
                .all(|(i, expected)| expected & !table.touchers.get(i).copied().unwrap_or(0) == 0)
    });
    if valid {
        Ok(())
    } else {
        Err(StateError::InvalidScalar)
    }
}

#[cfg(test)]
#[test]
fn pcb_rv_gates_only_the_paged_board_and_keeps_the_cd_low() {
    // Single-source F, crates/top-cart/src/x32cd/ram_cart.rs.
    for aden in [false, true] {
        for rv in [false, true] {
            let mut map = Map::POWER;
            map.aden = aden;
            map.rv = rv;
            let classify = |slot, address, kind| {
                md_select(
                    address,
                    &CycleReq {
                        addr: address,
                        size: Size::Word,
                        kind,
                        ..CycleReq::default()
                    },
                    Some(if slot == CartridgeSlot::Inserted {
                        Boot::Cartridge
                    } else {
                        Boot::Disc
                    }),
                    Some((&map, slot)),
                )
            };
            let admitted = !aden || rv;
            for (address, kind) in [
                (0x40_0000, CycleKind::Fetch),
                (0x5f_fffe, CycleKind::Write),
                (0x60_0000, CycleKind::Read),
                (0x7f_fffe, CycleKind::Write),
                (0xa1_30f0, CycleKind::Write),
                (0xa1_30f2, CycleKind::Write),
            ] {
                assert_eq!(
                    classify(CartridgeSlot::PagedRam, address, kind),
                    if admitted {
                        MdSelect::X32(Select::Cartridge(address))
                    } else {
                        MdSelect::Vacant
                    }
                );
            }
            assert_eq!(
                classify(CartridgeSlot::PagedRam, 0, CycleKind::Fetch),
                MdSelect::CdBios
            );
            assert_eq!(
                classify(CartridgeSlot::PagedRam, 0xa1_30f0, CycleKind::Read),
                MdSelect::Vacant
            );
            assert_eq!(
                classify(CartridgeSlot::Inserted, 0xa1_30f2, CycleKind::Write),
                MdSelect::X32(Select::Host)
            );
        }
    }
}
