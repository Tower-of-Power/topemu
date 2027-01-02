// SPDX-License-Identifier: MPL-2.0
//! The MD scheduler's view during an attached 32X window. The adapter
//! posts requests on the serial board. Play borrows the X island directly
//! for the duration of a window and services it on 68000 waits.
//!
//! Cooperative ordering (ADR-0012, Play scheduling contract). Before an
//! adapter control strobe at T, run both SHs over the prefix strictly
//! before T with the old map. The strobe precedes SH work at T. This
//! barrier does not reload Main service. A wait rounded down to the
//! preceding Main clock cannot reopen that prefix after the strobe.
use super::{
    MAIN,
    attached::{Attached, ExpansionHooks, NoExpansion, SlotHooks},
    cd_adapter::CdEdge,
    chips::{Chips, DMA},
    decode::{Route, Target},
    scheduler::{DeviceEdges, Devices, ExpansionRoute},
};
use crate::mcd::Boot;
use crate::x32::{
    cooperative::MainService,
    decode::MdSelect,
    map::{CartridgeSlot, Comm, Map, Select},
};
use top_bus::{Access, CycleKind, CycleReq, Timing};

/// Changes survive the MD borrow. More than one may be due at the same edge.
#[derive(Clone, Copy, Default)]
pub(crate) struct AdapterChanges {
    /// A 68000 read of `$A15102` took the value sampled before this edge.
    pub command_read: Option<u64>,
    pub command_written: Option<u64>,
    pub fm_written: Option<(u8, bool, u64)>,
    pub map_changed: Option<u64>,
    pub timing_changed: bool,
    pub reset: Option<(bool, u64)>,
}

/// X port state for one MD window. No operation holds a borrow of the host.
pub(crate) struct AdapterWindow<'a, const DIRECT: bool = false> {
    cooperative: Option<&'a mut crate::x32::XIsland>,
    main_service: MainService,
    pub watchdog: bool,
    pub command_sample: (u64, u8),
    pub map: &'a mut Map,
    overlay: &'a [u8],
    comm: Comm,
    pub post: Option<(CycleReq, bool, u32)>,
    pub ready: Option<(CycleReq, u64, Timing)>,
    pub video_ready: Option<(CycleReq, u64, Timing)>,
    pub changes: AdapterChanges,
    pub grant: Option<(CycleReq, Timing)>,
    pub effect: Option<(CycleReq, u16)>,
}

/// The 32X on the cartridge edge for one MD window. `PRO` is a flash
/// cartridge in the slot of the 32X.
pub(super) struct AdapterEdge<'a, 'b, const DIRECT: bool, const PRO: bool> {
    pub window: &'a mut AdapterWindow<'b, DIRECT>,
    /// What the slot of the 32X holds. Without an expansion unit every
    /// window treats it as an inserted cartridge; see [`AdapterEdge::held`].
    pub slot: CartridgeSlot,
}

/// A console with only the 32X attached.
pub(super) type Devices32x<'a, 'b, const DIRECT: bool = false, const PRO: bool = false> =
    Attached<'a, AdapterEdge<'a, 'b, DIRECT, PRO>, NoExpansion>;

impl<'a, const DIRECT: bool> AdapterWindow<'a, DIRECT> {
    pub(crate) fn new(
        map: &'a mut Map,
        overlay: &'a [u8],
        comm: Comm,
        main_service: MainService,
        cooperative: Option<&'a mut crate::x32::XIsland>,
    ) -> Self {
        debug_assert_eq!(DIRECT, cooperative.is_some());
        Self {
            cooperative,
            main_service,
            map,
            overlay,
            comm,
            watchdog: false,
            command_sample: (u64::MAX, 0),
            post: None,
            ready: None,
            video_ready: None,
            grant: None,
            effect: None,
            changes: AdapterChanges::default(),
        }
    }

    /// Passive guest diagnostics (`top_bus::guest`): classify an access the
    /// bus has already routed. Reads only; never changes the route or data.
    fn observe_guest(&self, chips: &mut Chips, route: Route, req: &CycleReq, at: u64) {
        use top_bus::guest::{GuestAccess, GuestCpu, GuestDiagnosticKind as Kind};
        let map = *self.map;
        if !map.aden || req.kind == CycleKind::Pin {
            return;
        }
        let address = route.address;
        // The adapter's own decode says where the cartridge is absent.
        let unmapped = route.target == Target::Float && map.select(address) == Select::Float;
        let (kind, cpu, access) = match (req.master, req.kind) {
            (DMA, CycleKind::Read) if unmapped => (
                Kind::X32DmaSourceUnmapped,
                GuestCpu::VdpDma,
                GuestAccess::Read,
            ),
            // The acknowledge is the interrupt's own bus cycle, distinct from
            // a program that only reads the vector page.
            (MAIN, CycleKind::Iack) if map.rv => (
                Kind::X32InterruptWhileRv,
                GuestCpu::M68000,
                GuestAccess::Read,
            ),
            (MAIN, CycleKind::Fetch) if unmapped => (
                if map.rv {
                    Kind::X32RvWindowFetch
                } else {
                    Kind::X32LowRomWithoutRv
                },
                GuestCpu::M68000,
                GuestAccess::Fetch,
            ),
            _ => return,
        };
        if chips.console.guest.wants(kind) {
            chips.console.guest.found(kind, cpu, access, req.addr, at);
        }
    }
    pub(super) fn md_wait<X: crate::Exec>(
        &mut self,
        chips: &mut Chips,
        at: u64,
        addr: Option<u32>,
        exec: &mut crate::Execution<'_, X>,
    ) {
        // A rounded wait can precede a strobe that already ended this window.
        if DIRECT
            && let Some(x) = self.cooperative.as_deref_mut()
            && self.changes.reset.is_none()
            && self.changes.map_changed.is_none()
        {
            x.offer(self.map, chips, at, addr, self.main_service, exec);
        }
    }
    pub(super) fn adapter_effect(
        &self,
        slot: CartridgeSlot,
        route: Route,
        req: &CycleReq,
        bank: u16,
    ) -> Option<top_bus::AdapterObservation> {
        use top_bus::AdapterObservation;
        if req.master == super::SOUND
            && req.kind.is_write()
            && route.target == Target::Psg
            && matches!(u32::from(bank) << 15, 0..=0x3f_ffff | 0x84_0000..=0x9f_ffff)
        {
            return Some(AdapterObservation::Z80PostPsg { bank });
        }
        if slot == CartridgeSlot::Inserted
            && self.map.aden
            && self.map.rv
            && req.master != DMA
            && !req.kind.is_write()
            && route.target == Target::Float
            && matches!(route.address & !3, 0x1070 | 0x2070 | 0x3070)
        {
            return Some(AdapterObservation::RvHole);
        }
        None
    }
    pub(super) fn crossing_route(&self, route: Route, req: &CycleReq) -> bool {
        if DIRECT {
            return false;
        }
        route.target == Target::Cartridge
            || (req.master != MAIN
                && !req.kind.is_write()
                && route.target == Target::Float
                && self.map.aden
                && crate::x32::md_non_main_read_port(route.address))
    }
    pub(super) fn post_adapter(&mut self, req: CycleReq, route: Route) -> Option<Access> {
        if DIRECT {
            return None;
        }
        let cart = route.target == Target::Cartridge;
        let comm = req.master == MAIN && crate::x32::map::md_crosses(self.map.aden, &req);
        if !self.crossing_route(route, &req) && !comm {
            return None;
        }
        if let Some((posted, timing)) = self.grant.take() {
            assert_eq!(posted, req);
            return Some(Access::Granted(timing));
        }
        assert!(
            self.post.replace((req, cart, route.address)).is_none(),
            "the MD window ends at its crossing post"
        );
        Some(Access::Posted)
    }

    pub(super) fn window_end(&self) -> u64 {
        self.changes
            .reset
            .map_or(u64::MAX, |(_, at)| at + 1)
            .min(self.changes.map_changed.map_or(u64::MAX, |at| at + 1))
    }
    pub(super) fn crossing_posted(&self) -> bool {
        self.post.is_some()
    }

    pub(super) fn pro_route(
        &self,
        mut route: Route,
        req: &CycleReq,
        bootable: bool,
        cd: bool,
    ) -> Option<Route> {
        let address = route.expansion_address(req)?;
        let map = &*self.map;
        let selected = match address {
            0xa1_30ec..=0xa1_30ef => return None,
            0xa1_3000..=0xa1_30ff => !req.kind.is_write() || !map.aden || map.rv,
            0..=0xff if bootable && map.aden => return None,
            0..=0x3f_ffff if bootable => !map.aden || map.rv,
            0..=0x3f_ffff if !cd => false,
            0x40_0000..=0x7f_ffff if !bootable && cd => !map.aden || map.rv,
            0x88_0000..=0x8f_ffff => map.aden && !map.rv && !req.kind.is_write(),
            0x90_0000..=0x9f_ffff => map.aden && !map.rv,
            _ => return None,
        };
        if route.target == Target::TmssRom && bootable && !map.aden {
            return None;
        }
        route.target = if selected {
            Target::Cartridge
        } else {
            Target::Float
        };
        Some(route)
    }

    pub(super) fn pro_offset(&self, address: u32) -> u32 {
        crate::x32::map::cartridge_aperture(address, self.map.bank).unwrap_or(address & 0x3f_ffff)
    }

    fn pro_sample(
        &mut self,
        chips: &mut Chips,
        hooks: impl crate::profile::Hooks,
        route: Route,
        req: &CycleReq,
        at: u64,
    ) -> Option<(u16, u16)> {
        if req.kind.is_write() {
            return None;
        }
        let word =
            if (0xa1_3000..=0xa1_30ff).contains(&route.address) {
                chips.slot.pro.as_deref_mut()?.time_read(route.address)?
            } else {
                let offset = self.pro_offset(route.address) & !1;
                if chips.slot.pro.as_deref()?.m92_mapped(offset)
                    && let Some(x) = self.cooperative.as_deref_mut()
                {
                    x.catch_up(self.map, chips, at, hooks, &mut ());
                }
                u16::try_from(chips.slot.pro.as_deref_mut()?.read_at(
                    offset,
                    top_bus::Size::Word,
                    at,
                ))
                .unwrap()
            };
        Some((word, u16::MAX))
    }

    fn pro_apply<H: crate::profile::Hooks>(
        &mut self,
        chips: &mut Chips,
        hooks: H,
        route: Route,
        req: &CycleReq,
        at: u64,
    ) -> bool {
        if !req.kind.is_write() {
            return false;
        }
        let conflict = self.map.aden && !self.map.rv && req.master == MAIN;
        let cart_route = route.target == Target::Cartridge;
        let controls = matches!(route.address, 0xa1_5100..=0xa1_5101 | 0xa1_5106..=0xa1_5107);
        if (conflict || cart_route || controls)
            && let Some(x) = self.cooperative.as_deref_mut()
        {
            x.catch_up(self.map, chips, at, hooks, &mut ());
        }
        let cart = chips.slot.pro.as_deref_mut().unwrap();
        if conflict {
            cart.main_write(
                &CycleReq {
                    addr: route.address,
                    ..*req
                },
                at,
            );
        }
        if cart_route {
            if (0xa1_3000..=0xa1_30ff).contains(&route.address) {
                cart.time_write(&CycleReq {
                    addr: route.address,
                    ..*req
                });
            } else {
                let offset = self.pro_offset(route.address);
                let direct_low = route.address < 0x08_0000 && self.map.aden && cart.bootable();
                cart.write(req, offset, direct_low, at);
            }
        }
        cart_route
    }

    // The caller has already selected the expansion. A CD port can handle
    // its own selects before delegating the remaining routes here.
    pub(super) fn refine(
        &self,
        chips: &Chips,
        mut route: Route,
        req: &CycleReq,
        select: MdSelect,
    ) -> Route {
        let map = &*self.map;
        match select {
            MdSelect::X32(Select::Host) if crate::x32::map::answers_before_aden(req) => {
                route.target = Target::Float;
            }
            MdSelect::Host | MdSelect::X32(Select::Host) => return chips.route(route, req),
            MdSelect::X32(Select::Cartridge(address)) => {
                route.address = address;
                route.target = Target::Cartridge;
            }
            MdSelect::X32(Select::Float)
                if req.master == MAIN
                    && map.native_wide_ssf_sram_window(route.address)
                    && chips.slot.cart.native().is_some_and(|cart| {
                        cart.selects_wide_ssf_32x_sram(&CycleReq {
                            addr: route.address,
                            ..*req
                        })
                    }) =>
            {
                route.target = Target::Cartridge;
            }
            MdSelect::X32(Select::Adapter | Select::Float) | MdSelect::Vacant => {
                route.target = Target::Float;
            }
            MdSelect::CdBios | MdSelect::CdPort => unreachable!("CD select passed to the X port"),
        }
        route
    }
    pub(super) fn sample(
        &mut self,
        chips: &mut Chips,
        hooks: impl crate::profile::Hooks,
        route: Route,
        req: &CycleReq,
        at: u64,
    ) -> Option<(u16, u16)> {
        self.observe_guest(chips, route, req, at);
        if DIRECT && crate::x32::map::ren_read(req) {
            let word = u16::from_be_bytes(
                [0xa1_5100, 0xa1_5101].map(|a| self.map.read(self.overlay, &self.comm, a)),
            ) | 0x80;
            return Some((word, u16::MAX));
        }
        if !req.kind.is_write()
            && let Some(x) = self.cooperative.as_deref_mut()
        {
            let mapped = CycleReq {
                addr: route.address,
                ..*req
            };
            if let Some(data) = x.md_access(hooks, self.map, chips, &mapped, at) {
                let w = u16::try_from(data & 0xffff).unwrap();
                return Some((
                    if req.size == top_bus::Size::Byte {
                        (w & 255) * 257
                    } else {
                        w
                    },
                    u16::MAX,
                ));
            }
        }
        if route.target == Target::Float
            && !req.kind.is_write()
            && (self.map.select(route.address) == Select::Adapter
                || crate::x32::map::answers_before_aden(req))
        {
            if let Some((posted, data)) = self.effect
                && posted == *req
            {
                return Some((data, u16::MAX));
            }
            if route.address <= 0xff
                && self.overlay.is_empty()
                && !(0x70..=0x73).contains(&route.address)
            {
                return Some((0, 0));
            }
            let a = route.address & !1;
            if a == 0xa1_5102 && at == self.command_sample.0 {
                self.changes.command_read = Some(at);
                return Some((u16::from(self.command_sample.1), u16::MAX));
            }
            return Some((
                u16::from_be_bytes([a, a + 1].map(|a| self.map.read(self.overlay, &self.comm, a))),
                u16::MAX,
            ));
        }
        let sample = chips.sample(hooks, route, req, at);
        if route.target == Target::Cartridge
            && req.master == MAIN
            && self.map.native_wide_ssf_sram_window(req.addr & 0xff_ffff)
        {
            // A word strobe can select SRAM, but the high ROM lane still floats.
            return sample.map(|(data, mask)| (data & 0xff, mask & 0xff));
        }
        sample
    }
    pub(super) fn apply<H: crate::profile::Hooks>(
        &mut self,
        chips: &mut Chips,
        hooks: H,
        route: Route,
        req: &CycleReq,
        at: u64,
    ) {
        self.observe_guest(chips, route, req, at);
        if req.kind.is_write()
            && let Some(x) = self.cooperative.as_deref_mut()
        {
            let mapped = CycleReq {
                addr: route.address,
                ..*req
            };
            let rv = self.map.rv;
            if x.md_access(hooks, self.map, chips, &mapped, at).is_some() {
                if rv != self.map.rv {
                    chips.console.diagnostics.rv_toggle();
                    self.changes.map_changed = Some(at);
                }
                return;
            }
        }
        if let Some((posted, _)) = self.effect
            && posted == *req
        {
            self.effect = None;
            return;
        }
        if route.target == Target::Float
            && self.map.select(route.address) == Select::Adapter
            && req.kind.is_write()
        {
            let released = self.map.released;
            let old_window = (self.map.bank, self.map.aden);
            let rv = self.map.rv;
            let fm = self.map.irq.fm;
            let data = req.data.to_be_bytes();
            for (i, &byte) in data[4 - req.size as usize..].iter().enumerate() {
                self.map.write(
                    &mut self.comm,
                    route.address + u32::try_from(i).unwrap(),
                    byte,
                );
            }
            let window_changed = old_window != (self.map.bank, self.map.aden);
            if rv != self.map.rv {
                chips.console.diagnostics.rv_toggle();
            }
            if window_changed {
                chips
                    .console
                    .diagnostics
                    .push(self.map.diagnostic_controls());
                self.changes.map_changed = Some(at);
            }
            if route.address == 0xa1_5100 {
                self.changes.fm_written = Some((req.master, self.map.irq.fm, at));
            }
            if route.address == 0xa1_5103
                || (route.address == 0xa1_5102 && req.size == top_bus::Size::Word)
            {
                self.changes.command_written = Some(at);
            }
            if fm != self.map.irq.fm
                || rv != self.map.rv
                || self.changes.command_written.is_some()
                || self.changes.fm_written.is_some()
            {
                self.changes.map_changed = Some(at);
            }
            if released != self.map.released {
                self.changes.reset = Some((self.map.released, at));
            }
        } else {
            chips.apply(hooks, route, req, at);
            // With M5 clear, R0.M4 also moves the picture and the V step.
            if route.target == Target::VdpStatus
                && req.kind.is_write()
                && (matches!(req.data & 0xff00, 0x8100 | 0x8c00)
                    || (req.data & 0xff00 == 0x8000
                        && chips.console.vdp.raster().observed_position().mode[1] & 4 == 0))
            {
                self.changes.timing_changed = true;
                self.changes.map_changed = Some(at);
            }
        }
    }
    pub(super) fn response(
        &self,
        route: Route,
        req: &CycleReq,
        at: u64,
    ) -> Option<(Timing, u32, Option<u64>)> {
        let dma = (req.master == DMA)
            .then(|| Chips::extra_response(req, at))
            .flatten();
        if !DIRECT || route.target != Target::Float || !self.map.aden {
            return dma;
        }
        let x = self.cooperative.as_deref()?;
        let clock = u64::from(top_time::M68000_TICKS);
        let base = dma
            .and_then(|(t, _, _)| t.end)
            .unwrap_or(at + (4 + u64::from(req.extra_clocks)) * clock);
        let ready = x.md_ready(
            self.map,
            &CycleReq {
                addr: route.address,
                ..*req
            },
            base,
        );
        if ready == base || req.master == super::SOUND {
            return dma;
        }
        let end = base + (ready - base).div_ceil(clock) * clock;
        let charged = dma.map_or_else(|| u32::try_from((end - at) / clock).unwrap(), |(_, n, _)| n);
        Some((
            Timing {
                grant: at,
                effect: Some(end),
                end: Some(end),
                sample: top_bus::SampleAt::None,
            },
            charged,
            Some(end),
        ))
    }

    pub(super) fn ready_edge(&self) -> u64 {
        self.ready
            .map_or(u64::MAX, |(_, at, _)| at)
            .min(self.video_ready.map_or(u64::MAX, |(_, at, _)| at))
    }
    pub(super) fn release_ready(&mut self, e: &mut DeviceEdges<'_, 3>) {
        if self.video_ready.is_some_and(|(_, at, _)| at == e.at()) {
            let (req, _, timing) = self.video_ready.take().unwrap();
            e.ready_crossing(req, timing);
        }
        if self.ready.is_some_and(|(_, at, _)| at == e.at()) {
            let (req, _, timing) = self.ready.take().unwrap();
            e.ready_crossing(req, timing);
        }
    }
    pub(super) fn system_reset_level(&mut self, button: bool, at: u64) -> Option<bool> {
        let old = self.map.button || self.watchdog;
        if button && !self.map.button {
            self.map.vres_at = Some(at);
            self.map.irq.raise(crate::x32::map::Encoder::VRES);
            self.changes.map_changed = Some(at);
        }
        self.map.button = button;
        let level = button || self.watchdog;
        (old != level).then_some(level)
    }
}

impl<const DIRECT: bool, const PRO: bool> AdapterEdge<'_, '_, DIRECT, PRO> {
    /// The slot content that decode, samples and effects use. It is a
    /// constant when no expansion unit is attached, so that window tests
    /// nothing per access.
    fn held<E: ExpansionHooks>(&self) -> CartridgeSlot {
        if E::PRESENT {
            self.slot
        } else {
            CartridgeSlot::Inserted
        }
    }

    fn pcb_offset(&self, address: u32) -> Option<u32> {
        if (0x40_0000..=0x7f_ffff).contains(&address) {
            Some(address - 0x40_0000)
        } else {
            crate::x32::map::cartridge_aperture(address, self.window.map.bank)
        }
    }

    /// Run the SH-2 side up to `at` before the main side changes what it can
    /// observe. The serial window has no lag to settle.
    fn catch_up(&mut self, chips: &mut Chips, hooks: impl crate::profile::Hooks, at: u64) {
        if DIRECT && let Some(x) = self.window.cooperative.as_deref_mut() {
            x.catch_up(self.window.map, chips, at, hooks, &mut ());
        }
    }
}

impl<const DIRECT: bool, const PRO: bool> SlotHooks for AdapterEdge<'_, '_, DIRECT, PRO> {
    const PLAY: bool = DIRECT;
    const ACTIVE: bool = true;
    const RAW_STROBES: bool = PRO;

    fn adapter_origins(&self, req: &CycleReq) -> Option<[top_bus::observe::MdCartByte; 2]> {
        use top_bus::observe::{MdCartByte as Byte, mars};
        let window = &self.window;
        if window.map.select(req.addr) != Select::Adapter {
            return None;
        }
        if req.addr <= 0xff && !req.kind.is_write() && !window.overlay.is_empty() {
            // The writable H interrupt vector is a latch, not overlay ROM.
            return Some([req.addr, req.addr + 1].map(|addr| match addr {
                0x70..=0x73 => Byte::Unbacked,
                _ => Byte::Storage(mars::VECTOR, addr),
            }));
        }
        // The serial driver sampled ownership and FS at the crossing.
        crate::x32::video::storage(req.addr, false).map(|_| [Byte::Unknown; 2])
    }

    fn decode<E: ExpansionHooks>(&self) -> Option<(&Map, CartridgeSlot)> {
        Some((&*self.window.map, self.held::<E>()))
    }
    fn supplies_rom(&self, _: Boot, _: u32) -> bool {
        self.slot == CartridgeSlot::Inserted
    }
    fn bars_boot_rom(&self) -> bool {
        self.slot == CartridgeSlot::Inserted
    }
    /// A flash cartridge that does not boot, in a console that boots from the
    /// cartridge half, holds the expansion window undriven.
    fn floats_expansion(
        &self,
        chips: &Chips,
        route: Route,
        req: &CycleReq,
        boot: Option<Boot>,
    ) -> bool {
        PRO && route.target == Target::Float
            && (0x40_0000..=0x7f_ffff).contains(&req.addr)
            && boot == Some(Boot::Cartridge)
            && chips
                .slot
                .pro
                .as_deref()
                .is_some_and(|cart| !cart.bootable())
    }
    /// A bootable flash cartridge with ADEN and RV set drives the bus
    /// together with the expansion unit: the result is the AND of both.
    fn contend(
        &self,
        chips: &Chips,
        req: &CycleReq,
        sample: Option<(u16, u16)>,
    ) -> Option<(u16, u16)> {
        if PRO
            && self.window.map.aden
            && self.window.map.rv
            && (0x40_0000..=0x7f_ffff).contains(&req.addr)
            && let Some(cart) = chips.slot.pro.as_deref().filter(|c| c.bootable())
        {
            let word = u16::try_from(cart.read(req.addr & 0x3f_fffe, top_bus::Size::Word)).unwrap();
            return sample.map(|(data, mask)| (data & word, mask));
        }
        sample
    }

    fn claim_route(
        &self,
        chips: &Chips,
        mut route: Route,
        req: &CycleReq,
        boot: Option<Boot>,
    ) -> Option<Route> {
        if !PRO {
            return None;
        }
        let bootable = chips.slot.pro.as_deref()?.bootable();
        if let Some(route) = self.window.pro_route(route, req, bootable, boot.is_some()) {
            return Some(route);
        }
        // The flash cartridge decides which half boots. Hand the expansion
        // unit the address it would see in its own half.
        let own = boot?.base();
        let address = route.expansion_address(req)?;
        let effective = if bootable {
            Boot::Cartridge
        } else {
            Boot::Disc
        };
        if address < 0x80_0000
            && (effective.base()..effective.base() + 0x40_0000).contains(&address)
        {
            route.address = address - effective.base() + own;
            route.target = Target::Float;
            return Some(route);
        }
        None
    }
    fn refine(&self, chips: &Chips, route: Route, req: &CycleReq, select: MdSelect) -> Route {
        self.window.refine(chips, route, req, select)
    }

    fn crossing_route(&self, route: Route, req: &CycleReq) -> bool {
        self.window.crossing_route(route, req)
    }
    fn post(&mut self, req: CycleReq, route: Route) -> Option<Access> {
        self.window.post_adapter(req, route)
    }
    fn crossing_posted(&self) -> bool {
        self.window.crossing_posted()
    }

    fn sample<E: ExpansionHooks>(
        &mut self,
        chips: &mut Chips,
        hooks: impl crate::profile::Hooks,
        route: Route,
        req: &CycleReq,
        at: u64,
    ) -> Option<(u16, u16)> {
        if PRO && route.target == Target::Cartridge {
            return self.window.pro_sample(chips, hooks, route, req, at);
        }
        if self.held::<E>() == CartridgeSlot::PagedRam && route.target == Target::Cartridge {
            let offset = self.pcb_offset(route.address)?;
            let cart = chips.slot.pcb_ram_cart.as_deref().expect("mounted PCB");
            return Some((
                u16::try_from(cart.read(offset & !1, top_bus::Size::Word)).unwrap(),
                u16::MAX,
            ));
        }
        self.window.sample(chips, hooks, route, req, at)
    }
    fn claim_apply(
        &mut self,
        chips: &mut Chips,
        hooks: impl crate::profile::Hooks,
        route: Route,
        req: &CycleReq,
        at: u64,
    ) -> bool {
        PRO && self.window.pro_apply(chips, hooks, route, req, at)
    }
    fn apply<E: ExpansionHooks>(
        &mut self,
        chips: &mut Chips,
        hooks: impl crate::profile::Hooks,
        route: Route,
        req: &CycleReq,
        at: u64,
    ) {
        if self.held::<E>() == CartridgeSlot::PagedRam && req.kind.is_write() {
            if route.target == Target::Cartridge {
                // A lagging SH turn must observe the old SRAM and latches.
                self.catch_up(chips, hooks, at);
                let offset = self.pcb_offset(route.address);
                let cart = chips.slot.pcb_ram_cart.as_deref_mut().expect("mounted PCB");
                cart.write(req, route.address, offset);
                return;
            }
            if matches!(route.address, 0xa1_5100..=0xa1_5101 | 0xa1_5106..=0xa1_5107) {
                self.catch_up(chips, hooks, at);
            }
        }
        self.window.apply(chips, hooks, route, req, at);
    }
    fn response(
        &self,
        route: Route,
        req: &CycleReq,
        at: u64,
    ) -> Option<(Timing, u32, Option<u64>)> {
        self.window.response(route, req, at)
    }
    fn adapter_effect<E: ExpansionHooks>(
        &self,
        route: Route,
        req: &CycleReq,
        bank: u16,
    ) -> Option<top_bus::AdapterObservation> {
        self.window
            .adapter_effect(self.held::<E>(), route, req, bank)
    }

    fn before_slot_write<X: crate::Exec>(
        &mut self,
        chips: &mut Chips,
        route: Route,
        at: u64,
        exec: &mut crate::Execution<'_, X>,
    ) {
        // FM/ADEN/RES, command IRQ, bank and RV (including the FIFO path).
        // Keep probes live here, just as on an ordinary Main offer.
        if DIRECT
            && route.target == Target::Float
            && (0xa1_5100..=0xa1_5107).contains(&route.address)
            && self.window.map.select(route.address) == Select::Adapter
            && let Some(x) = self.window.cooperative.as_deref_mut()
        {
            x.catch_up(self.window.map, chips, at, exec.exec.hooks(), exec);
        }
    }
    fn md_wait<X: crate::Exec>(
        &mut self,
        chips: &mut Chips,
        at: u64,
        addr: Option<u32>,
        exec: &mut crate::Execution<'_, X>,
    ) {
        self.window.md_wait(chips, at, addr, exec);
    }
    fn window_end(&self) -> u64 {
        self.window.window_end()
    }
    fn ready_edge(&self) -> u64 {
        self.window.ready_edge()
    }
    fn release_ready(&mut self, edges: &mut DeviceEdges<'_, 3>) {
        self.window.release_ready(edges);
    }
    fn system_reset_level<E: ExpansionHooks>(
        &mut self,
        chips: &mut Chips,
        button: bool,
        at: u64,
    ) -> Option<bool> {
        if button && !self.window.map.button && (PRO || self.held::<E>().ram_board()) {
            self.catch_up(chips, (), at);
        }
        self.window.system_reset_level(button, at)
    }

    fn before_samples(&mut self, chips: &mut Chips, hooks: impl crate::profile::Hooks, at: u64) {
        chips.before_board_samples::<_, PRO>(hooks, at);
    }
    fn advance(&mut self, chips: &mut Chips, hooks: impl crate::profile::Hooks, to: u64) {
        chips.advance_board::<_, PRO>(hooks, to);
    }
    fn render_tail(&mut self, chips: &mut Chips, hooks: impl crate::profile::Hooks, to: u64) {
        chips.render_tail::<_, PRO>(hooks, to);
    }
}

impl super::MdMachine {
    pub(crate) fn holds_adapter_grant(&self, req: &CycleReq) -> bool {
        self.island.board.state.transactions[usize::from(req.master)].granted(req.master, req.seq)
    }

    pub(crate) fn run_32xcd<X: crate::Exec, const PLAY: bool, const PRO: bool>(
        &mut self,
        exec: &mut crate::Execution<'_, X>,
        from: u64,
        window: &mut AdapterWindow<'_, PLAY>,
        cd: &mut super::CdPort<'_, '_, PLAY>,
        slot: CartridgeSlot,
    ) -> u64 {
        let rv = window.map.aden && window.map.rv;
        self.with_adapter(exec, from, rv, |island, chips, exec| {
            // The CD and X ports share exactly one set of host devices.
            // Exact has neither an inline ROM path nor private lead on
            // either link. The PAC does not take a 32X.
            let mut devices = Attached {
                chips,
                slot: AdapterEdge::<PLAY, PRO> { window, slot },
                expansion: CdEdge::<PLAY, false> {
                    port: super::CdPort {
                        window: cd.window,
                        cd: cd.cd,
                    },
                    external_refresh: island.board.config.external_refresh,
                },
            };
            super::scheduler::Runtime::new(island, &mut devices, exec, from).run_window::<PLAY>()
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Resource;
    use crate::md::decode::{MASTERS, RouteExt};
    use crate::md::{Board, MdMachine, MdOptions};
    use alloc::{boxed::Box, vec};
    use top_bus::Size;
    use top_cart::Image;

    fn physical_request(
        address: u32,
        master: u8,
        size: Size,
        kind: CycleKind,
    ) -> (CycleReq, Route) {
        let sound = master == super::super::SOUND;
        let req = CycleReq {
            addr: if sound {
                0x8000 | (address & 0x7fff)
            } else {
                address
            },
            master,
            size,
            kind,
            ..CycleReq::default()
        };
        let host = super::super::decode::Map {
            bank: u16::try_from(address >> 15).unwrap(),
            sound_accessible: false,
            tmss: false,
            internal_boot: false,
            unlocked: true,
        };
        let route = host.route(&req, MASTERS);
        assert_eq!(route.address, address);
        assert_eq!(route.uses(Resource::Sound), sound);
        (req, route)
    }

    // Composition contract from crates/top-core/src/x32cd/mod.rs register map (single-source, ares).
    #[allow(clippy::too_many_lines)] // Keep the address matrix with its initiators and map bits.
    #[test]
    fn boot_first_matrix_keeps_both_vectors_and_gate_on_their_own_devices() {
        use super::super::SOUND;
        use MdSelect::{CdBios, CdPort, Host, Vacant, X32};
        for (boot, slot) in [
            (Boot::Disc, CartridgeSlot::Empty),
            (Boot::Cartridge, CartridgeSlot::Inserted),
        ] {
            for aden in [false, true] {
                for rv in [false, true] {
                    let mut map = Map::POWER;
                    map.aden = aden;
                    map.rv = rv;
                    map.bank = 2;
                    let select = |address, master, size, kind| {
                        let (req, route) = physical_request(address, master, size, kind);
                        route.expansion_select(&req, Some(boot), Some((&map, slot)))
                    };
                    for (master, size, lane) in [
                        (MAIN, Size::Word, 0),
                        (MAIN, Size::Byte, 0),
                        (MAIN, Size::Byte, 1),
                        (SOUND, Size::Byte, 0),
                        (SOUND, Size::Byte, 1),
                        (DMA, Size::Word, 0),
                    ] {
                        let read = |address| select(address + lane, master, size, CycleKind::Read);
                        for mirror in (0..0x20_0000).step_by(0x4_0000) {
                            let address = boot.base() + mirror;
                            assert_eq!(read(address + 0x6e), CdBios);
                            assert_eq!(read(address + 0x70), CdPort);
                            assert_eq!(read(address + 0x72), CdPort);
                            assert_eq!(read(address + 0x74), CdBios);
                            assert_eq!(read(address + 0x2_0000), CdPort);
                            assert_eq!(read(address + 0x20_0000), CdPort);
                        }
                        assert_eq!(read(0xa1_2006), CdPort);
                        assert_eq!(read(0xa1_2046), CdPort);
                        assert_eq!(read(0xa1_30ec), X32(Select::Adapter));
                        assert_eq!(read(0xa1_5100), X32(Select::Adapter));
                        assert_eq!(
                            read(0x84_0000),
                            X32(if aden { Select::Adapter } else { Select::Host })
                        );
                        if boot == Boot::Disc {
                            assert_eq!(read(0x40_0070), Vacant);
                            assert_eq!(read(0x60_0000), Vacant);
                            for address in [0x88_0000, 0x8f_fffe, 0x90_0000, 0x9f_fffe] {
                                assert_eq!(read(address), Vacant);
                            }
                        } else {
                            assert_eq!(
                                read(0x70),
                                X32(if !aden {
                                    Select::Host
                                } else if rv && master == DMA {
                                    Select::Cartridge(0x70)
                                } else {
                                    Select::Adapter
                                })
                            );
                            assert_eq!(
                                read(0x20_0000),
                                X32(if !aden {
                                    Select::Host
                                } else if rv {
                                    Select::Cartridge(0x20_0000 + lane)
                                } else {
                                    Select::Float
                                })
                            );
                            assert_eq!(
                                read(0x1070),
                                X32(if !aden {
                                    Select::Host
                                } else if rv && master == DMA {
                                    Select::Cartridge(0x1070)
                                } else {
                                    Select::Float
                                })
                            );
                            if aden && !rv {
                                assert_eq!(read(0x88_0000), X32(Select::Cartridge(lane)));
                                assert_eq!(
                                    read(0x90_0000),
                                    X32(Select::Cartridge(0x20_0000 + lane))
                                );
                            }
                        }
                    }
                    assert_eq!(select(0x84_0000, SOUND, Size::Byte, CycleKind::Write), Host);
                    assert_eq!(select(0xa1_5101, SOUND, Size::Byte, CycleKind::Write), Host);
                    if aden && !rv {
                        assert_eq!(
                            select(0x88_0000, MAIN, Size::Word, CycleKind::Write),
                            if boot == Boot::Disc {
                                Vacant
                            } else {
                                X32(Select::Float)
                            }
                        );
                        assert_eq!(
                            select(0x90_0000, MAIN, Size::Word, CycleKind::Write),
                            if boot == Boot::Disc {
                                Vacant
                            } else {
                                X32(Select::Cartridge(0x20_0000))
                            }
                        );
                    }
                    let vector_write = select(0x70, MAIN, Size::Word, CycleKind::Write);
                    assert_eq!(
                        vector_write,
                        match (boot, aden) {
                            (Boot::Disc, _) => CdPort,
                            (Boot::Cartridge, true) => X32(Select::Adapter),
                            (Boot::Cartridge, false) => X32(Select::Host),
                        }
                    );
                    assert_eq!(select(0x70, MAIN, Size::Word, CycleKind::Iack), Host);
                    let (req, mut route) =
                        physical_request(0x70, MAIN, Size::Word, CycleKind::Read);
                    route.target = Target::TmssRom;
                    assert_eq!(
                        route.expansion_select(&req, Some(boot), Some((&map, slot))),
                        if boot == Boot::Disc { CdPort } else { Host }
                    );
                }
            }
        }
    }

    #[test]
    fn machine_build_checks_the_svp_irom_and_fallback_setting() {
        let options = MdOptions {
            cartridge_board: Some(top_cart::Board {
                mapper: top_cart::Mapper::Svp,
                ..top_cart::Board::linear(1000)
            }),
            ..MdOptions::default()
        };
        let build = |irom: &[u8], options| {
            MdMachine::build(
                Board::EARLY_NTSC,
                Image::from_raw(vec![0; 0x200].into_boxed_slice()),
                Box::default(),
                irom,
                options,
            )
        };
        assert!(matches!(
            build(
                &[],
                MdOptions {
                    strict_video: true,
                    ..options
                }
            ),
            Err(crate::MdLoadError::SvpIromMissing)
        ));
        assert!(matches!(
            build(&[0], options),
            Err(crate::MdLoadError::SvpIrom)
        ));
        assert!(build(&[], options).is_ok());
    }

    fn md_with_save_lane(options: MdOptions) -> MdMachine {
        let mut rom = vec![0; 0x200];
        rom[0x1b0..0x1bc].copy_from_slice(b"RA\xf8\x20\x00\x20\x00\x01\x00\x20\x00\x03");
        let (mut md, _) = MdMachine::build(
            Board::EARLY_NTSC,
            Image::from_raw(rom.into_boxed_slice()),
            Box::default(),
            &[],
            options,
        )
        .unwrap();
        md.chips.slot.cart.native_mut().unwrap().apply(
            &CycleReq {
                addr: 0xa1_30f1,
                kind: CycleKind::Write,
                size: Size::Byte,
                data: 1,
                ..CycleReq::default()
            },
            top_time::Time::md(0),
        );
        md
    }

    fn test_window(map: &mut Map) -> AdapterWindow<'_> {
        AdapterWindow::new(map, &[], Comm::EMPTY, MainService::CARTRIDGE, None)
    }

    #[test]
    fn pro_time_writes_use_the_rv_gate_without_changing_normal_boards() {
        let (req, route) = physical_request(0xa1_30f2, MAIN, Size::Word, CycleKind::Write);
        for (aden, rv) in [(false, false), (true, false), (true, true)] {
            let mut md = md_with_save_lane(MdOptions::default());
            let mut map = Map::POWER;
            map.aden = aden;
            map.rv = rv;
            let mut port = test_window(&mut map);
            let pro = port.pro_route(route, &req, true, false).unwrap();
            assert_eq!(
                pro.target,
                if aden && !rv {
                    Target::Float
                } else {
                    Target::Cartridge
                }
            );
            let select =
                route.expansion_select(&req, None, Some((port.map, CartridgeSlot::Inserted)));
            assert_eq!(
                port.refine(&md.chips, route, &req, select).target,
                Target::Cartridge
            );
            md.mount_pro(
                crate::x32::pro::Cart::new(crate::ProMount::default(), None, &[], false).unwrap(),
            );
            let (read, route) = physical_request(0xa1_30d4, MAIN, Size::Word, CycleKind::Read);
            let pro = port.pro_route(route, &read, true, false).unwrap();
            assert_eq!(
                port.pro_sample(&mut md.chips, (), pro, &read, 0),
                Some((0x55a1, u16::MAX))
            );
        }
    }

    #[test]
    fn pure_disc_bios_read_does_not_report_a_cartridge_rv_hole() {
        let mut map = Map::POWER;
        map.aden = true;
        map.rv = true;
        let port = test_window(&mut map);
        let (req, mut route) = physical_request(0x1070, MAIN, Size::Word, CycleKind::Read);
        let select = route.expansion_select(
            &req,
            Some(Boot::Disc),
            Some((port.map, CartridgeSlot::Empty)),
        );
        assert_eq!(select, MdSelect::CdBios);
        route.target = super::super::CdPort::<false>::target(select, &req);
        assert_eq!(
            port.adapter_effect(CartridgeSlot::Empty, route, &req, 0),
            None
        );
        assert_eq!(
            port.adapter_effect(CartridgeSlot::Inserted, route, &req, 0),
            Some(top_bus::AdapterObservation::RvHole)
        );
    }

    struct ShInstructions(u8);
    impl top_bus::Observer for ShInstructions {
        const ENABLED: bool = true;
        type Reason = ();
        fn event(&mut self, _: u8, _: &top_bus::Event) {}
        fn apply(&mut self, _: u16, _: &top_bus::Apply) {}
        fn probe(&mut self, event: &top_bus::ProbeEvent, _: bool) -> top_bus::Flow<()> {
            if let top_bus::ProbeEvent::Insn { master, .. } = *event {
                self.0 |= 1 << master;
            }
            top_bus::Flow::Continue
        }
    }

    #[test]
    fn rounded_wait_after_adapter_write_cannot_expose_new_map_to_lagging_shs() {
        use crate::{Composition, Execution, Inspect, S32x, S32xFirmware, System, TableKind};

        fn reader<const N: usize>(address: u32) -> Box<[u8; N]> {
            let mut rom = Box::new([0; N]);
            rom[..8].copy_from_slice(&[0, 0, 0, 8, 6, 3, 0xf0, 0]);
            // MOV.L @(1,PC),R1 / MOV.W @R1,R2 / SLEEP
            rom[8..14].copy_from_slice(&[0xd1, 1, 0x62, 0x11, 0, 0x1b]);
            rom[16..20].copy_from_slice(&address.to_be_bytes());
            rom
        }

        let clock = u64::from(top_time::M68000_TICKS);
        let edge = 15 * clock + 1;
        for (addr, size, data) in [
            (0xa1_5100, Size::Word, 0x8003), // FM
            (0xa1_5101, Size::Byte, 2),      // ADEN, keep RES released
            (0xa1_5101, Size::Byte, 1),      // RES, keep ADEN set
            (0xa1_5103, Size::Byte, 1),      // Command IRQ
            (0xa1_5104, Size::Word, 2),      // Bank
            (0xa1_5107, Size::Byte, 1),      // RV through the FIFO
        ] {
            let mut system = System::<S32x>::load_cartridge(
                Board::EARLY_NTSC,
                Image::from_raw(vec![0; 512].into()),
                Box::default(),
                MdOptions::default(),
                S32xFirmware {
                    overlay: Box::new([0; 256]),
                    master: reader(0x2000_4000),
                    slave: reader(0x2000_4006),
                },
                core::num::NonZeroU64::MIN,
            )
            .unwrap();
            let m = &mut system.machine.sys;
            let map = &mut m.slot.link.map;
            map.aden = true;
            map.released = true;
            let mut window = m.slot.island.play_window(map, &[], MainService::CARTRIDGE);
            let mut adapter = Devices32x::<true> {
                chips: &mut m.md.chips,
                slot: AdapterEdge {
                    window: &mut window,
                    slot: CartridgeSlot::Inserted,
                },
                expansion: NoExpansion,
            };
            let mut trace = Inspect::trace(ShInstructions(0), TableKind::Fast);
            let mut exec = Execution::for_test(&mut trace, edge + 1, S32x::table(TableKind::Fast));
            let (mut req, base) = physical_request(addr, MAIN, size, CycleKind::Write);
            req.data = data;
            let route = adapter.route(base, &req);
            // No Main offer yet. A wait in the closing tick would be
            // presented at 315, one tick before the strobe at 316.
            adapter.before_slot_write(route, edge, &mut exec);
            assert_eq!(exec.exec.obs.0, (1 << 3) | (1 << 4), "{addr:x}");
            adapter.apply((), route, &req, edge);
            assert_eq!(adapter.window_end(), edge + 1);
            adapter.md_wait(edge / clock * clock, Some(addr), &mut exec);
            assert_eq!(m.slot.island.next_main_service(), 0, "{addr:x}");
            for chip in 0..2 {
                assert!(m.slot.island.play_clock(chip) >= edge, "{addr:x}");
            }
            let view = system.inspect_32x();
            assert!(view.sh_retired.iter().all(|&count| count >= 2), "{addr:x}");
            assert_eq!(view.sh[0].regs.r[2], 0x0200, "{addr:x}");
            assert_eq!(view.sh[1].regs.r[2], 0, "{addr:x}");
            let map = &system.machine.sys.slot.link.map;
            assert_eq!(map.irq.fm, addr == 0xa1_5100);
            assert_eq!(map.aden, (addr, data) != (0xa1_5101, 2));
            assert_eq!(map.released, (addr, data) != (0xa1_5101, 1));
            assert_eq!(map.irq.command(), u8::from(addr == 0xa1_5103));
            assert_eq!(map.bank, if addr == 0xa1_5104 { 2 } else { 0 });
            assert_eq!(map.rv, addr == 0xa1_5107);
        }
    }

    #[test]
    fn port_keeps_the_granted_bank_and_both_reset_edges() {
        let mut md = md_with_save_lane(MdOptions::default());
        let mut map = Map::POWER;
        map.aden = true;
        map.released = true;
        let mut port = test_window(&mut map);
        let (read, base) = physical_request(0x90_0100, MAIN, Size::Word, CycleKind::Read);
        let route = |port: &AdapterWindow, chips: &Chips| {
            let select =
                base.expansion_select(&read, None, Some((port.map, CartridgeSlot::Inserted)));
            port.refine(chips, base, &read, select)
        };
        let latched = route(&port, &md.chips);
        assert_eq!(latched.address, 0x100);
        assert_eq!(port.post_adapter(read, latched), Some(Access::Posted));
        let (req, cart, address) = port.post.take().unwrap();
        assert!(cart);
        assert_eq!(address, latched.address);
        let timing = Timing {
            grant: 3,
            sample: top_bus::SampleAt::None,
            effect: None,
            end: None,
        };
        port.grant = Some((req, timing));
        let mut write = |port: &mut AdapterWindow, addr, data, at| {
            let (mut req, mut route) = physical_request(addr, MAIN, Size::Word, CycleKind::Write);
            req.data = data;
            route.target = Target::Float;
            port.apply(&mut md.chips, (), route, &req, at);
        };
        write(&mut port, 0xa1_5104, 2, 4);
        assert_eq!(port.changes.map_changed, Some(4));
        assert_eq!(
            port.post_adapter(read, latched),
            Some(Access::Granted(timing))
        );
        assert!(port.grant.is_none() && port.post.is_none());
        write(&mut port, 0xa1_5100, 0x8001, 4);
        assert_eq!(port.changes.reset, Some((false, 4)));
        assert_eq!(port.changes.fm_written, Some((MAIN, true, 4)));
        assert_eq!(port.window_end(), 5);
        port.changes = AdapterChanges::default();
        write(&mut port, 0xa1_5100, 3, 5);
        assert_eq!(port.changes.reset, Some((true, 5)));
        assert_eq!(route(&port, &md.chips).address, 0x20_0100);
    }

    // crates/top-core/src/x32/map.rs, "CMD readback at a shared edge": a
    // 68000 read on the edge of an SH `$401A` clear takes the request bits
    // from before that edge, and the window marks it for the strict report.
    #[test]
    fn command_read_on_the_sampled_edge_takes_the_earlier_value_and_is_marked() {
        let mut md = md_with_save_lane(MdOptions::default());
        let mut map = Map::POWER;
        map.aden = true;
        let mut port = test_window(&mut map);
        let (mut request, mut route) =
            physical_request(0xa1_5102, MAIN, Size::Word, CycleKind::Write);
        request.data = 3;
        route.target = Target::Float;
        port.apply(&mut md.chips, (), route, &request, 4);
        assert_eq!(port.changes.command_written, Some(4));
        assert_eq!(port.map.irq.command(), 3);

        // The driver samples both bits before the SH effects of edge 9. The
        // master's clear is one of them, and the encoder holds it afterwards.
        port.changes = AdapterChanges::default();
        port.command_sample = (9, port.map.irq.command());
        let mut comm = Comm::EMPTY;
        port.map.write(&mut comm, 0xa1_5103, 2);
        let (read, mut route) = physical_request(0xa1_5102, MAIN, Size::Word, CycleKind::Read);
        route.target = Target::Float;
        assert_eq!(
            port.sample(&mut md.chips, (), route, &read, 9),
            Some((3, u16::MAX))
        );
        assert_eq!(port.changes.command_read, Some(9));

        // One tick later the same read sees the encoder and is no tie.
        port.changes = AdapterChanges::default();
        assert_eq!(
            port.sample(&mut md.chips, (), route, &read, 10),
            Some((2, u16::MAX))
        );
        assert_eq!(port.changes.command_read, None);
    }

    #[test]
    fn cartridge_save_lane_and_adapter_receipts() {
        let mut md = md_with_save_lane(MdOptions::default());
        let req = CycleReq {
            addr: 0x0220_0000,
            size: Size::Word,
            ..CycleReq::default()
        };
        assert_eq!(
            md.read_sh_cart::<false>(&req, 0x20_0000, 0),
            Err(crate::md::ShCartOpen::SaveLane)
        );

        let mut map = Map::POWER;
        map.aden = true;
        let mut window = test_window(&mut map);
        let mut adapter = Devices32x::<false> {
            chips: &mut md.chips,
            slot: AdapterEdge {
                window: &mut window,
                slot: CartridgeSlot::Inserted,
            },
            expansion: NoExpansion,
        };
        let read = CycleReq {
            master: super::super::SOUND,
            addr: 0x8100,
            size: Size::Byte,
            ..req
        };
        let aperture = Route {
            target: Target::Open,
            address: 0x88_0100,
            buses: Resource::Main.bit(),
        };
        assert_eq!(adapter.route(aperture, &read).target, Target::Cartridge);
        assert_eq!(
            adapter.route(
                aperture,
                &CycleReq {
                    kind: CycleKind::Write,
                    ..read
                }
            ),
            aperture
        );

        let comm = Route {
            target: Target::Float,
            address: 0xa1_5120,
            ..aperture
        };
        let posted = CycleReq {
            master: MAIN,
            addr: comm.address,
            ..req
        };
        adapter.slot.window.effect = Some((posted, 0xabcd));
        assert_eq!(
            adapter.sample((), comm, &posted, 0),
            Some((0xabcd, u16::MAX))
        );
        assert_eq!(
            adapter.sample(
                (),
                comm,
                &CycleReq {
                    seq: posted.seq + 1,
                    ..posted
                },
                0
            ),
            Some((0, u16::MAX))
        );

        let dma = CycleReq { master: DMA, ..req };
        let (timing, charge, release) = adapter.response(aperture, &dma, 30).unwrap();
        assert_eq!(
            (timing.effect, timing.end, charge, release),
            (Some(48), Some(48), 18, Some(48))
        );
        assert_eq!(adapter.response(aperture, &read, 30), None);
    }

    #[test]
    fn non_main_pwm_reads_cross_only_when_enabled_and_keep_dreq_separate() {
        for aden in [false, true] {
            let mut map = Map::POWER;
            map.aden = aden;
            let port = test_window(&mut map);
            for (master, size) in [(super::super::SOUND, Size::Byte), (DMA, Size::Word)] {
                for addr in [0xa1_5130, 0xa1_5134, 0xa1_5138, 0xa1_5139] {
                    if size == Size::Word && addr & 1 != 0 {
                        continue;
                    }
                    let (req, mut route) = physical_request(addr, master, size, CycleKind::Read);
                    route.target = Target::Float;
                    assert_eq!(port.crossing_route(route, &req), aden);
                }
                let (write, mut route) =
                    physical_request(0xa1_5134, master, size, CycleKind::Write);
                route.target = Target::Float;
                assert!(!port.crossing_route(route, &write));
                let (dreq, mut route) = physical_request(0xa1_5106, master, size, CycleKind::Read);
                route.target = Target::Float;
                assert!(!port.crossing_route(route, &dreq));
            }
        }
    }

    // Single-source (PicoDrive), emulator-only board. Check that the normal
    // board still floats here and that the SRAM select does not expose ROM.
    #[test]
    fn wide_ssf_only_drives_the_native_sram_lane_with_rv_clear() {
        use top_cart::{Board as CartBoard, Mapper};
        let mut md = md_with_save_lane(MdOptions::default());
        let wide = CartBoard {
            mapper: Mapper::SsfWide8,
            ..md.chips.slot.cart.native().unwrap().board()
        };
        let mut map = Map::POWER;
        map.aden = true;
        let mut window = test_window(&mut map);
        let mut adapter = Devices32x::<false> {
            chips: &mut md.chips,
            slot: AdapterEdge {
                window: &mut window,
                slot: CartridgeSlot::Inserted,
            },
            expansion: NoExpansion,
        };
        let route = |adapter: &Devices32x<'_, '_>, req: &CycleReq| {
            adapter.route(
                Route {
                    target: Target::Cartridge,
                    address: req.addr,
                    buses: Resource::Main.bit(),
                },
                req,
            )
        };
        let word = CycleReq {
            master: MAIN,
            kind: CycleKind::Read,
            addr: 0x20_0000,
            size: Size::Word,
            ..CycleReq::default()
        };
        assert_eq!(route(&adapter, &word).target, Target::Float);

        let mut md = md_with_save_lane(MdOptions {
            cartridge_board: Some(wide),
            ..MdOptions::default()
        });
        adapter.chips = &mut md.chips;
        let routed = route(&adapter, &word);
        assert_eq!(routed.target, Target::Cartridge);
        assert_eq!(adapter.sample((), routed, &word, 0), Some((0, 0xff)));

        for (addr, size) in [(0x20_0000, Size::Byte), (0x20_0005, Size::Byte)] {
            let req = CycleReq { addr, size, ..word };
            assert_eq!(route(&adapter, &req).target, Target::Float);
        }

        let write = CycleReq {
            kind: CycleKind::Write,
            data: 0x1234,
            ..word
        };
        adapter.apply((), route(&adapter, &write), &write, 0);
        assert_eq!(adapter.sample((), routed, &word, 0), Some((0x34, 0xff)));

        for control in [3, 0] {
            let f1 = CycleReq {
                addr: 0xa1_30f1,
                size: Size::Byte,
                data: control,
                ..write
            };
            adapter.apply((), route(&adapter, &f1), &f1, 0);
            let routed = route(&adapter, &word);
            if control == 3 {
                assert_eq!(routed.target, Target::Cartridge);
                let overwrite = CycleReq {
                    data: 0xffff,
                    ..write
                };
                adapter.apply((), routed, &overwrite, 0);
                assert_eq!(adapter.sample((), routed, &word, 0), Some((0x34, 0xff)));
            } else {
                assert_eq!(routed.target, Target::Float);
            }
        }
    }
}
