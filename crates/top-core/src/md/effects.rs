// SPDX-License-Identifier: MPL-2.0
//! Effect classes and their witnesses (ADR-0008 §§2.1–2.5).
use top_bus::{CycleKind, CycleReq, Size};
use top_time::Z80_TICKS;

use super::{
    MAIN, MAIN_CLOCK, Resource, SOUND,
    chips::DMA,
    decode::{MASTERS, Map, Route, RouteExt, Target},
};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u8)]
pub(super) enum Class {
    Other,
    Fixed,
    Store,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u8)]
pub(super) enum Object {
    Cartridge,
    Firmware,
    Work,
    Sound,
    Residue,
    BusRequest,
    Reset,
    Bank,
    Vdp,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Access {
    Witnessed(Resource),
    Private(u8),
    Shared(u8, Resource),
    Open,
}

impl Object {
    const ALL: [Self; 9] = [
        Self::Cartridge,
        Self::Firmware,
        Self::Work,
        Self::Sound,
        Self::Residue,
        Self::BusRequest,
        Self::Reset,
        Self::Bank,
        Self::Vdp,
    ];

    pub const fn storage(self) -> crate::Storage {
        match self {
            Self::Cartridge => crate::Storage::Cartridge,
            Self::Firmware => crate::Storage::TmssRom,
            Self::Work => crate::Storage::WorkRam,
            Self::Sound => crate::Storage::SoundRam,
            Self::Residue => crate::Storage::Residue,
            Self::BusRequest | Self::Reset => crate::Storage::BusControl,
            Self::Bank => crate::Storage::Bank,
            Self::Vdp => crate::Storage::VdpPort,
        }
    }

    pub const fn bit(self) -> u16 {
        1 << self as u8
    }

    pub const fn access(self, dma: bool, foreign: u16) -> Access {
        if foreign & self.bit() != 0 {
            return Access::Open;
        }
        match self {
            Self::Cartridge | Self::Firmware | Self::Work => Access::Witnessed(Resource::Main),
            Self::Sound => Access::Witnessed(Resource::Sound),
            // A partially driven DMA source word also resolves against this latch.
            Self::Residue if dma => Access::Shared(MAIN, Resource::Main),
            Self::Residue => Access::Private(MAIN),
            _ => Access::Open,
        }
    }
}

#[derive(Clone, Copy)]
pub(super) struct Entry {
    pub class: Class,
    pub object: Option<Object>,
    pub residue: bool,
}

impl Entry {
    pub fn covered(self, route: Route, req: &CycleReq, dma: bool, foreign: u16) -> bool {
        self.class != Class::Other
            && route.buses.is_power_of_two()
            && super::board::resources(route, req) == route.buses
            && self.footprint_covered(route, req.master, dma, foreign)
    }

    fn footprint_covered(self, route: Route, caller: u8, dma: bool, foreign: u16) -> bool {
        self.objects()
            .all(|object| match object.access(dma, foreign) {
                Access::Witnessed(bus) => route.uses(bus),
                Access::Private(master) => caller == master,
                Access::Shared(master, bus) => caller == master && route.uses(bus),
                Access::Open => false,
            })
    }

    pub fn objects(self) -> impl Iterator<Item = Object> {
        self.object
            .into_iter()
            .chain(self.residue.then_some(Object::Residue))
    }

    fn validate(self, route: Route, req: &CycleReq, dma: bool) -> Result<(), &'static str> {
        for object in self.objects() {
            if self.class != Class::Other
                && matches!(
                    object,
                    Object::BusRequest | Object::Reset | Object::Bank | Object::Vdp
                )
            {
                return Err("V2: storage names a device, line or map latch");
            }
            match object.access(dma, 0) {
                Access::Private(master) if req.master != master => {
                    return Err("V3: foreign master names a private object");
                }
                Access::Shared(master, bus) if req.master != master && !route.uses(bus) => {
                    return Err("V3a: foreign master route does not reserve the shared witness");
                }
                Access::Witnessed(bus) if !route.uses(bus) => {
                    return Err("V4: route does not reserve the witness");
                }
                _ => {}
            }
        }
        Ok(())
    }
}

const KINDS: [CycleKind; 9] = [
    CycleKind::Read,
    CycleKind::Write,
    CycleKind::Fetch,
    CycleKind::IoRead,
    CycleKind::IoWrite,
    CycleKind::Iack,
    CycleKind::RmwRead,
    CycleKind::RmwWrite,
    CycleKind::Pin,
];

pub(super) const fn entry(target: Target, master: u8, kind: CycleKind, rom: bool) -> Entry {
    let object = match target {
        Target::Cartridge if rom && !kind.is_write() => Some(Object::Cartridge),
        Target::TmssRom => Some(Object::Firmware),
        Target::WorkRam => Some(Object::Work),
        Target::SoundRam => Some(Object::Sound),
        _ => None,
    };
    // A 68000 fetch writes the latch. A read may merge it into the
    // undriven bits, including on floating and mapper/device routes.
    let residue = master != SOUND
        && !kind.is_write()
        && !matches!(kind, CycleKind::Pin)
        && (!matches!(target, Target::Autovector) || matches!(kind, CycleKind::Fetch));
    let class = if object.is_none() {
        Class::Other
    } else if kind.is_write() || (residue && matches!(kind, CycleKind::Fetch)) {
        Class::Store
    } else {
        Class::Fixed
    };
    Entry {
        class,
        object,
        residue,
    }
}

/// CPU inputs whose receiving values are passed to an engine. Reset is
/// queried by each asynchronous decision. Interrupts and BUSREQ are
/// snapshots of the entry edge (ADR-0009 W9).
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
#[repr(u8)]
pub(super) enum Input {
    MainReset,
    Ipl,
    SoundReset,
    BusRequest,
    Int,
    Nmi,
}

impl Input {
    pub const ALL: [Self; 6] = [
        Self::MainReset,
        Self::Ipl,
        Self::SoundReset,
        Self::BusRequest,
        Self::Int,
        Self::Nmi,
    ];
    pub const FOR_CPU: [&'static [Self]; 2] = [
        &[Self::MainReset, Self::Ipl],
        &[Self::SoundReset, Self::BusRequest, Self::Int, Self::Nmi],
    ];

    pub const fn handed(self) -> bool {
        matches!(self, Self::Ipl | Self::BusRequest | Self::Int | Self::Nmi)
    }

    pub const fn device(self) -> bool {
        matches!(self, Self::Ipl | Self::Int)
    }

    pub const fn affected_by(self, target: Target, kind: CycleKind) -> bool {
        if matches!(self, Self::Ipl) && matches!(target, Target::Autovector) {
            return true;
        }
        if self.device() && matches!(target, Target::PbcVdpControl | Target::PbcVdpStatus) {
            return true;
        }
        // The VDP data read can change an open wait. Other line and
        // deadline changes from a port strobe require a write.
        if self.device() && matches!(target, Target::VdpData) {
            return true;
        }
        if !kind.is_write() {
            return false;
        }
        match self {
            Self::MainReset | Self::Nmi => false,
            Self::SoundReset => matches!(target, Target::Reset),
            Self::BusRequest => matches!(target, Target::BusRequest),
            Self::Ipl | Self::Int => matches!(
                target,
                Target::Io | Target::VdpStatus | Target::VdpDebug | Target::Cartridge | Target::Svp
            ),
        }
    }

    /// `affected_by`, plus the native status read, which clears the VDP
    /// requests while M5 is clear. Only audits ask. The table digest covers
    /// `affected_by` alone, so existing Files keep their identity.
    pub const fn may_change(self, target: Target, kind: CycleKind) -> bool {
        self.affected_by(target, kind)
            || (matches!(self, Self::Ipl)
                && matches!(target, Target::VdpStatus)
                && !kind.is_write())
    }

    pub const fn cycle_lead(self, writer: usize) -> Option<u64> {
        match (self, writer) {
            (Self::MainReset | Self::Nmi, _) => None,
            (_, 0) => Some(MAIN_CONTROL_LEAD),
            (_, 1) => Some(SOUND_BRIDGE_LEAD),
            _ => None,
        }
    }
}

/// BUSACK release can follow the Z80's asynchronous decision immediately.
/// W6 defaults any other decision lead to zero.
pub(super) const BUSACK_RELEASE_LEAD: u64 = 0;
pub(super) const MAIN_CONTROL_LEAD: u64 = minimum_lead(MAIN_CLOCK.period.get(), MAIN_CLOCK.cost, 4);
// U-0120. The bridged effect is three physical Z80 clocks after its grant.
pub(super) const SOUND_BRIDGE_LEAD: u64 = 3 * Z80_TICKS as u64;

pub(super) const fn minimum_lead(period: u64, cost: top_time::Ratio, nominal: u16) -> u64 {
    let (p, q) = cost.parts();
    let scaled = nominal as u64 * p as u64 / q as u64;
    let clocks = if scaled == 0 { 1 } else { scaled };
    clocks * period
}

pub(super) fn fingerprint(mut seed: u64) -> u64 {
    for master in [MAIN, SOUND, DMA] {
        for target in Target::NATIVE {
            for kind in KINDS {
                for rom in [false, true] {
                    let entry = entry(target, master, kind, rom);
                    seed = top_state::xxh64(
                        seed,
                        &[
                            target as u8,
                            master,
                            kind as u8,
                            entry.class as u8,
                            entry.object.map_or(u8::MAX, |o| o as u8),
                            u8::from(entry.residue),
                        ],
                    );
                }
            }
        }
    }
    for object in Object::ALL {
        for dma in [false, true] {
            let rule = match object.access(dma, 0) {
                Access::Witnessed(bus) => bus as u8,
                Access::Private(master) => 8 + master,
                Access::Shared(master, bus) => 16 + 8 * master + bus as u8,
                Access::Open => u8::MAX,
            };
            seed = top_state::xxh64(seed, &[object as u8, rule]);
        }
    }
    for input in Input::ALL {
        seed = top_state::xxh64(
            seed,
            &[
                input as u8,
                u8::from(input.handed()),
                u8::from(input.device()),
            ],
        );
        for writer in 0..2 {
            seed = top_state::xxh64(
                seed,
                &input.cycle_lead(writer).unwrap_or(u64::MAX).to_le_bytes(),
            );
        }
        for target in Target::NATIVE {
            for kind in KINDS {
                seed = top_state::xxh64(seed, &[u8::from(input.affected_by(target, kind))]);
            }
        }
    }
    top_state::xxh64(seed, &BUSACK_RELEASE_LEAD.to_le_bytes())
}

fn request(master: u8, kind: CycleKind, size: Size, addr: u32) -> CycleReq {
    CycleReq {
        master,
        kind,
        size,
        addr,
        request: top_time::Time::md(0),
        seq: 0,
        data: 0,
        fc: 0,
        refresh: None,
        extra_clocks: 0,
    }
}

// Endpoints and lane representatives of the decoder's address classes.
// The VDP's mirrored lane/port select is swept separately.
const MAIN_CLASSES: &[u32] = &[
    0, 1, 0x3f_ffff, 0x40_0000, 0x7f_ffff, 0x80_0000, 0x9f_ffff, 0xa0_0000, 0xa0_0001, 0xa0_2000,
    0xa0_3fff, 0xa0_4000, 0xa0_5fff, 0xa0_6000, 0xa0_60ff, 0xa0_6100, 0xa0_7eff, 0xa0_7f00,
    0xa0_8000, 0xa0_8001, 0xa0_afff, 0xa0_ffff, 0xa1_0000, 0xa1_001f, 0xa1_0020, 0xa1_1000,
    0xa1_1100, 0xa1_1200, 0xa1_1300, 0xa1_2000, 0xa1_3000, 0xa1_4000, 0xa1_4002, 0xa1_4100,
    0xa1_4101, 0xb0_0000, 0xc0_0000, 0xdf_ffff, 0xe0_0000, 0xe0_0001, 0xff_ffff,
];
const SOUND_CLASSES: &[u32] = &[
    0, 1, 0x1fff, 0x2000, 0x3fff, 0x4000, 0x5fff, 0x6000, 0x60ff, 0x6100, 0x7eff, 0x7f00, 0x7f10,
    0x7f1f, 0x7f20, 0x8000, 0x8001, 0xffff,
];

type ExtraRoute = fn(Route, &CycleReq) -> Route;
type InvalidEntry = (CycleReq, Route, &'static str);

fn check_route(
    map: &Map,
    req: &CycleReq,
    extra: Option<ExtraRoute>,
    entry_for: &impl Fn(Target, u8, CycleKind, bool) -> Entry,
    visit: &mut impl FnMut(Route, &CycleReq),
) -> Result<(), InvalidEntry> {
    let mut route = map.route(req, MASTERS);
    // The CPU mapper may change the target on a main-bus route without
    // changing its reservation. The DMA rewrite can change the bus itself.
    if req.master == DMA
        && let Some(rewrite) = extra
    {
        route = rewrite(route, req);
    }
    visit(route, req);
    for rom in [true, false] {
        entry_for(route.target, req.master, req.kind, rom)
            .validate(route, req, extra.is_some())
            .map_err(|why| (*req, route, why))?;
    }
    if req.master == SOUND
        && req.addr < 0x4000
        && !matches!(
            req.kind,
            CycleKind::IoRead | CycleKind::IoWrite | CycleKind::Iack
        )
        && (route.target != Target::SoundRam || route.address & 0x1fff != req.addr & 0x1fff)
    {
        return Err((*req, route, "V4: Z80 RAM alias"));
    }
    Ok(())
}

pub(super) fn validate(extra: Option<ExtraRoute>) -> Result<(), InvalidEntry> {
    validate_with(extra, entry)
}

fn validate_with(
    extra: Option<ExtraRoute>,
    entry_for: impl Fn(Target, u8, CycleKind, bool) -> Entry,
) -> Result<(), InvalidEntry> {
    sweep(extra, entry_for, |_, _| {})
}

pub(super) fn requirements() -> Result<[u8; crate::Resource::COUNT], InvalidEntry> {
    let mut rows = [0; crate::Resource::COUNT];
    sweep(
        Some(<super::chips::Chips as super::scheduler::Devices<3>>::extra_route),
        entry,
        |route, req| {
            let resources = super::board::resources(route, req);
            if route.target == Target::Cartridge {
                // A cartridge select may resolve to the installed mapper's
                // persistent aperture. Reserve the corresponding audit row.
                rows[crate::Resource::Cartridge as usize] |= 1 << req.master;
                rows[crate::Resource::CartridgeSave as usize] |= 1 << req.master;
            }
            for (resource, row) in rows.iter_mut().take(super::MD_RESOURCES).enumerate() {
                if resources & (1 << resource) != 0 {
                    *row |= 1 << req.master;
                }
            }
        },
    )?;
    Ok(rows)
}

fn sweep(
    extra: Option<ExtraRoute>,
    entry_for: impl Fn(Target, u8, CycleKind, bool) -> Entry,
    mut visit: impl FnMut(Route, &CycleReq),
) -> Result<(), InvalidEntry> {
    // MAIN/DMA decoding is independent of the sound bank. Conversely a
    // banked Z80 request uses the main decoder for the translated address.
    for flags in 0..16 {
        let mut map = Map {
            bank: 0,
            sound_accessible: flags & 1 != 0,
            tmss: flags & 2 != 0,
            internal_boot: flags & 4 != 0,
            unlocked: flags & 8 != 0,
        };
        for kind in KINDS {
            for size in [Size::Byte, Size::Word, Size::Long] {
                for addr in MAIN_CLASSES.iter().copied().chain(0xc0_0000..0xc0_0020) {
                    check_route(
                        &map,
                        &request(MAIN, kind, size, addr),
                        extra,
                        &entry_for,
                        &mut visit,
                    )?;
                    if extra.is_some() {
                        check_route(
                            &map,
                            &request(DMA, kind, size, addr),
                            extra,
                            &entry_for,
                            &mut visit,
                        )?;
                    }
                }
                for addr in SOUND_CLASSES
                    .iter()
                    .copied()
                    .chain(0x7f00..0x7f20)
                    .filter(|a| *a < 0x8000)
                {
                    check_route(
                        &map,
                        &request(SOUND, kind, size, addr),
                        extra,
                        &entry_for,
                        &mut visit,
                    )?;
                }
                // Each bank hits the start, both lanes and end of its
                // 32 KiB window. Smaller select ranges come from MAIN_CLASSES.
                for bank in 0..512 {
                    map.bank = bank;
                    for addr in [0x8000, 0x8001, 0xffff] {
                        check_route(
                            &map,
                            &request(SOUND, kind, size, addr),
                            extra,
                            &entry_for,
                            &mut visit,
                        )?;
                    }
                }
                for addr in MAIN_CLASSES.iter().copied().chain(0xc0_0000..0xc0_0020) {
                    map.bank = u16::try_from(addr >> 15).expect("24-bit address");
                    check_route(
                        &map,
                        &request(SOUND, kind, size, 0x8000 | (addr & 0x7fff)),
                        extra,
                        &entry_for,
                        &mut visit,
                    )?;
                }
            }
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn storage_class_validation_refuses_mislabelled_targets() {
        for (target, object) in [
            (Target::BusRequest, Object::BusRequest),
            (Target::Reset, Object::Reset),
            (Target::Bank, Object::Bank),
            (Target::VdpData, Object::Vdp),
        ] {
            let route = Route {
                target,
                address: 0,
                buses: Resource::Main.bit(),
            };
            let req = request(MAIN, CycleKind::Write, Size::Word, 0);
            let mutant = Entry {
                class: Class::Store,
                object: Some(object),
                residue: false,
            };
            assert_eq!(
                mutant.validate(route, &req, false),
                Err("V2: storage names a device, line or map latch"),
                "{target:?}"
            );
        }
        let route = Route {
            target: Target::SoundRam,
            address: 0,
            buses: Resource::Sound.bit(),
        };
        let req = request(SOUND, CycleKind::Write, Size::Byte, 0);
        let mut mutant = entry(route.target, req.master, req.kind, true);
        mutant.object = Some(Object::Work);
        assert_eq!(
            mutant.validate(route, &req, false),
            Err("V4: route does not reserve the witness")
        );
        let own = request(MAIN, CycleKind::Write, Size::Word, 0xff_0000);
        let work = Route {
            target: Target::WorkRam,
            address: own.addr,
            buses: Resource::Main.bit(),
        };
        let declared = entry(work.target, own.master, own.kind, false);
        assert!(declared.covered(work, &own, false, 0));
        assert!(!declared.covered(work, &own, false, Object::Work.bit()));

        mutant.object = Some(Object::Residue);
        assert_eq!(
            mutant.validate(route, &req, false),
            Err("V3: foreign master names a private object")
        );

        // The table's own DMA source entry names the residue, so a table
        // that kept the latch private beside a DMA master is refused.
        let beat = request(DMA, CycleKind::Read, Size::Word, 0x24);
        let source = Route {
            target: Target::Cartridge,
            address: beat.addr,
            buses: Resource::Main.bit(),
        };
        let declared = entry(source.target, beat.master, beat.kind, true);
        assert!(declared.objects().any(|object| object == Object::Residue));
        assert_eq!(declared.validate(source, &beat, true), Ok(()));
        assert_eq!(
            declared.validate(source, &beat, false),
            Err("V3: foreign master names a private object")
        );
        let fetch = request(MAIN, CycleKind::Fetch, Size::Word, 0x200);
        let rom = Route {
            target: Target::Cartridge,
            address: fetch.addr,
            buses: Resource::Main.bit(),
        };
        let fetched = entry(rom.target, fetch.master, fetch.kind, true);
        assert!(fetched.covered(rom, &fetch, false, 0));
        assert!(fetched.covered(rom, &fetch, true, 0));
    }

    // Test 21d. The single-bus DMA entry gets as far as the coverage
    // predicate, independently of L7's horizon for hold engines.
    #[test]
    fn shared_coverage_requires_the_owner() {
        let route = Route {
            target: Target::Cartridge,
            address: 0x100,
            buses: Resource::Main.bit(),
        };
        let rom = entry(route.target, DMA, CycleKind::Read, true);
        assert!(rom.residue);
        let owner = request(MAIN, CycleKind::Read, Size::Word, route.address);
        let holder = request(DMA, CycleKind::Read, Size::Word, route.address);
        assert!(rom.covered(route, &owner, true, 0));
        assert!(!rom.covered(route, &holder, true, 0));
    }

    #[test]
    fn shared_coverage_requires_the_bus() {
        let aperture = Route {
            target: Target::SoundRam,
            address: 0,
            buses: Resource::Sound.bit(),
        };
        let fetch = request(MAIN, CycleKind::Fetch, Size::Word, 0xa0_0000);
        let entry = entry(aperture.target, MAIN, fetch.kind, true);
        assert!(entry.residue);
        assert!(!entry.covered(aperture, &fetch, true, 0));
        // Exercise C3 independently of the real aperture's C1 bridge veto.
        assert!(entry.footprint_covered(aperture, MAIN, false, 0));
        assert!(!entry.footprint_covered(aperture, MAIN, true, 0));
    }

    #[test]
    fn shared_validation_rejects_an_off_bus_z80_entry() {
        let local_read = |target, master, kind, rom| {
            let mut effect = entry(target, master, kind, rom);
            if target == Target::SoundRam && master == SOUND && kind == CycleKind::Read {
                effect.residue = true;
            }
            effect
        };
        let (req, route, why) = validate_with(Some(dma_route), local_read).unwrap_err();
        assert_eq!(
            (req.master, req.addr, req.kind),
            (SOUND, 0, CycleKind::Read)
        );
        assert_eq!(route.target, Target::SoundRam);
        assert_eq!(
            why,
            "V3a: foreign master route does not reserve the shared witness"
        );
    }

    fn dma_route(route: Route, req: &CycleReq) -> Route {
        use super::super::{chips::Chips, scheduler::Devices};

        Chips::extra_route(route, req)
    }

    #[test]
    fn shared_validation_checks_the_final_dma_route_even_without_storage() {
        let rewrite = |route: Route, req: &CycleReq| {
            if req.addr == 0xb0_0000 && req.kind == CycleKind::Read {
                Route {
                    target: Target::Float,
                    buses: 0,
                    ..route
                }
            } else {
                dma_route(route, req)
            }
        };
        let (req, route, why) = validate(Some(rewrite)).unwrap_err();
        assert_eq!(
            (req.master, req.addr, req.kind),
            (DMA, 0xb0_0000, CycleKind::Read)
        );
        assert_eq!(route.target, Target::Float);
        assert_eq!(
            why,
            "V3a: foreign master route does not reserve the shared witness"
        );
    }

    #[test]
    fn reset_lead_is_a_lower_bound_at_every_cost_remainder() {
        for (p, q) in [(1, 1), (1, 13), (4, 7), (3, 2)] {
            let ratio = top_time::Ratio::new(p, q).unwrap();
            let clock = top_time::ClockDef {
                cost: ratio,
                ..MAIN_CLOCK
            };
            let ticks = clock.period.get();
            let lead = minimum_lead(clock.period.get(), clock.cost, 4);
            let mut cost = top_bus::Cost::default();
            for _ in 0..q {
                let charge = cost.charge(ratio, 4);
                assert!(u64::from(charge) * ticks >= lead);
                cost.charge(ratio, 1);
            }
            if p == 1 && q == 13 {
                assert_eq!(lead, ticks);
            }
            if p == q {
                assert_eq!(lead, 84);
            }
        }
    }

    #[test]
    fn storage_route_sweep() {
        assert!(validate(None).is_ok());
        assert!(validate(Some(dma_route)).is_ok());
    }
}
