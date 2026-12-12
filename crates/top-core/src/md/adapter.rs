// SPDX-License-Identifier: MPL-2.0
//! The MD scheduler's view during an attached 32X window. The adapter
//! posts requests on the serial board. Play borrows the X island directly
//! for the duration of a window and services it on 68000 waits.
use super::{
    MAIN, MdExt, Receiver,
    board::HostInput,
    chips::{Chips, DMA, RECEIVERS},
    decode::{Route, Target},
    scheduler::{DeviceEdges, DeviceView, Devices, InterruptLine, LocalDecode},
};
use crate::x32::{
    decode::MdSelect,
    map::{CartridgeSlot, Comm, Map, Select},
};
use top_bus::{Access, AsyncIn, Bus, CycleKind, CycleReq, Limit, Stop, Timing};

pub(crate) struct AdapterWindow<'a> {
    pub cooperative: Option<&'a mut crate::x32::XIsland>,
    pub boot_policy: crate::x32::map::BootPolicy,
    pub watchdog: bool,
    pub command_sample: (u64, u8),
    pub command_written: Option<u64>,
    pub fm_written: Option<(u8, bool, u64)>,
    pub map: &'a mut Map,
    pub overlay: &'a [u8],
    pub comm: Comm,
    pub post: Option<(CycleReq, bool, u32)>,
    pub ready: Option<(CycleReq, u64, Timing)>,
    pub video_ready: Option<(CycleReq, u64, Timing)>,
    pub map_changed: Option<u64>,
    pub timing_changed: bool,
    pub reset: Option<(bool, u64)>,
    pub grant: Option<(CycleReq, Timing)>,
    pub effect: Option<(CycleReq, u16)>,
}

pub(super) struct Devices32x<'a, 'b, const DIRECT: bool = false> {
    pub chips: &'a mut Chips,
    pub window: &'a mut AdapterWindow<'b>,
}

impl<const DIRECT: bool> MdExt for Devices32x<'_, '_, DIRECT> {}

impl<const DIRECT: bool> Devices32x<'_, '_, DIRECT> {
    /// Passive guest diagnostics (`top_bus::guest`): classify an access the
    /// bus has already routed. Reads only; never changes the route or data.
    fn observe_guest(&mut self, route: Route, req: &CycleReq, at: u64) {
        use top_bus::guest::{GuestAccess, GuestCpu, GuestDiagnosticKind as Kind};
        let map = *self.window.map;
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
        if self.chips.guest.wants(kind) {
            self.chips.guest.found(kind, cpu, access, req.addr, at);
        }
    }
}

impl<const DIRECT: bool> Devices<3> for Devices32x<'_, '_, DIRECT> {
    const OWN_MASTER: Option<u8> = Some(DMA);
    const RESET_SOURCE_IS_BOARD_ONLY: bool = true;
    const RECEIVERS: [Receiver; 3] = RECEIVERS;
    const HOST_RESET_EXTRAS: bool = false;
    const LIVE_CROSSINGS: bool = true;
    const PLAY_CENSUS: bool = DIRECT;
    fn play_dma_request(&self) -> bool {
        self.chips.play_dma_request()
    }
    fn play_closed_cycle(&self, route: Route, req: &CycleReq) -> bool {
        route.target != Target::Cartridge && self.chips.play_closed_cycle(route, req)
    }
    fn md_wait<X: crate::Exec>(&mut self, at: u64, exec: &mut crate::Execution<'_, X>) {
        // The outer driver must catch up to a pending write using the old pin.
        if DIRECT
            && let Some(x) = self.window.cooperative.as_deref_mut()
            && at >= x.next_md_check()
            && self.window.reset.is_none()
        {
            x.offer(self.window.map, self.chips, at, exec);
        }
    }
    // The cooperative path owns a long MD window. Settle its tail so the next
    // window can enter the native slice with both CPUs materialized.
    const DEFER_TAIL: bool = !DIRECT;

    fn adapter_effect(
        &self,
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
        if self.window.map.aden
            && self.window.map.rv
            && req.master != DMA
            && !req.kind.is_write()
            && route.target == Target::Float
            && matches!(route.address & !3, 0x1070 | 0x2070 | 0x3070)
        {
            return Some(AdapterObservation::RvHole);
        }
        None
    }
    fn take_dma(&mut self) -> super::chips::Dma {
        core::mem::replace(&mut self.chips.timing.dma, super::chips::Dma::POWER_ON)
    }
    fn put_dma(&mut self, dma: super::chips::Dma) {
        self.chips.timing.dma = dma;
    }
    fn crossing_route(&self, route: Route, req: &CycleReq) -> bool {
        if DIRECT {
            return false;
        }
        route.target == Target::Cartridge
            || (req.master != MAIN
                && !req.kind.is_write()
                && route.target == Target::Float
                && self.window.map.aden
                && crate::x32::video::selects(route.address, false))
    }
    fn post_adapter(&mut self, req: CycleReq, route: Route) -> Option<Access> {
        if DIRECT {
            return None;
        }
        let cart = route.target == Target::Cartridge;
        let comm =
            req.master == MAIN && self.window.boot_policy.crosses(self.window.map.aden, &req);
        if !self.crossing_route(route, &req) && !comm {
            return None;
        }
        if let Some((posted, timing)) = self.window.grant.take() {
            assert_eq!(posted, req);
            return Some(Access::Granted(timing));
        }
        assert!(
            self.window
                .post
                .replace((req, cart, route.address))
                .is_none(),
            "the MD window ends at its crossing post"
        );
        Some(Access::Posted)
    }

    fn window_end(&self) -> u64 {
        self.window
            .reset
            .map_or(u64::MAX, |(_, at)| at + 1)
            .min(self.window.map_changed.map_or(u64::MAX, |at| at + 1))
    }
    fn crossing_posted(&self) -> bool {
        self.window.post.is_some()
    }
    fn play_rom(&self) -> Option<(alloc::sync::Arc<[u8]>, u32)> {
        self.chips.play_rom()
    }
    fn local_decode(&self, _: bool) -> LocalDecode {
        LocalDecode::expansion(
            None,
            Some((self.window.map, CartridgeSlot::Inserted)),
            DIRECT,
            || self.chips.local_decode(false),
        )
    }
    fn route(&self, route: Route, req: &CycleReq) -> Route {
        let mut route = route.expansion_bus(req);
        let map = &*self.window.map;
        match route.expansion_select(req, None, Some((map, CartridgeSlot::Inserted))) {
            MdSelect::X32(Select::Host)
                if self.window.boot_policy.access(map.aden, req).is_some() =>
            {
                route.target = Target::Float;
            }
            MdSelect::Host | MdSelect::X32(Select::Host) => return self.chips.route(route, req),
            MdSelect::X32(Select::Cartridge(address)) => {
                route.address = address;
                route.target = Target::Cartridge;
            }
            MdSelect::X32(Select::Float)
                if req.master == MAIN
                    && map.native_wide_ssf_sram_window(route.address)
                    && self.chips.cart.native().is_some_and(|cart| {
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
            MdSelect::CdBios | MdSelect::CdPort => unreachable!("32X-only window"),
        }
        route
    }
    fn sample(
        &mut self,
        hooks: impl crate::profile::Hooks,
        route: Route,
        req: &CycleReq,
        at: u64,
    ) -> Option<(u16, u16)> {
        self.observe_guest(route, req, at);
        if DIRECT && let Some(id) = self.window.boot_policy.access(self.window.map.aden, req) {
            self.window.map.boot_fired |= crate::VideoHacks::STRICT.with(id, true).bits();
        }
        if DIRECT && self.window.boot_policy.ren && crate::x32::map::ren_read(req) {
            let word = u16::from_be_bytes([0xa1_5100, 0xa1_5101].map(|a| {
                self.window
                    .map
                    .read(self.window.overlay, &self.window.comm, a)
            })) | 0x80;
            return Some((word, u16::MAX));
        }
        if !req.kind.is_write()
            && let Some(x) = self.window.cooperative.as_deref_mut()
        {
            let mapped = CycleReq {
                addr: route.address,
                ..*req
            };
            if let Some(data) = x.md_access(hooks, self.window.map, self.chips, &mapped, at) {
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
            && self.window.map.select(route.address) == Select::Adapter
            && !req.kind.is_write()
        {
            if let Some((posted, data)) = self.window.effect
                && posted == *req
            {
                return Some((data, u16::MAX));
            }
            if route.address <= 0xff
                && self.window.overlay.is_empty()
                && !(0x70..=0x73).contains(&route.address)
            {
                return Some((0, 0));
            }
            let a = route.address & !1;
            if a == 0xa1_5102 && at == self.window.command_sample.0 {
                return Some((u16::from(self.window.command_sample.1), u16::MAX));
            }
            return Some((
                u16::from_be_bytes([a, a + 1].map(|a| {
                    self.window
                        .map
                        .read(self.window.overlay, &self.window.comm, a)
                })),
                u16::MAX,
            ));
        }
        let sample = self.chips.sample(hooks, route, req, at);
        if route.target == Target::Cartridge
            && req.master == MAIN
            && self
                .window
                .map
                .native_wide_ssf_sram_window(req.addr & 0xff_ffff)
        {
            // A word strobe can select SRAM, but the high ROM lane still floats.
            return sample.map(|(data, mask)| (data & 0xff, mask & 0xff));
        }
        sample
    }
    fn apply<H: crate::profile::Hooks>(&mut self, hooks: H, route: Route, req: &CycleReq, at: u64) {
        self.observe_guest(route, req, at);
        if req.kind.is_write()
            && let Some(x) = self.window.cooperative.as_deref_mut()
        {
            let mapped = CycleReq {
                addr: route.address,
                ..*req
            };

            if let Some(id) = self.window.boot_policy.access(self.window.map.aden, req) {
                self.window.map.boot_fired |= crate::VideoHacks::STRICT.with(id, true).bits();
            }
            let rv = self.window.map.rv;
            if (self.window.map.aden || self.window.boot_policy.access(false, req).is_some())
                && x.md_access(hooks, self.window.map, self.chips, &mapped, at)
                    .is_some()
            {
                if rv != self.window.map.rv {
                    self.window.map_changed = Some(at);
                }
                return;
            }
        }
        if let Some((posted, _)) = self.window.effect
            && posted == *req
        {
            self.window.effect = None;
            return;
        }
        if route.target == Target::Float
            && self.window.map.select(route.address) == Select::Adapter
            && req.kind.is_write()
        {
            let released = self.window.map.released;
            let old_window = (self.window.map.bank, self.window.map.aden);
            let rv = self.window.map.rv;
            let fm = self.window.map.irq.fm;
            let data = req.data.to_be_bytes();
            for (i, &byte) in data[4 - req.size as usize..].iter().enumerate() {
                self.window.map.write(
                    &mut self.window.comm,
                    route.address + u32::try_from(i).unwrap(),
                    byte,
                );
            }
            if old_window != (self.window.map.bank, self.window.map.aden) {
                self.window.map_changed = Some(at);
            }
            if route.address == 0xa1_5100 {
                self.window.fm_written = Some((req.master, self.window.map.irq.fm, at));
            }
            if route.address == 0xa1_5103
                || (route.address == 0xa1_5102 && req.size == top_bus::Size::Word)
            {
                self.window.command_written = Some(at);
            }
            if fm != self.window.map.irq.fm
                || rv != self.window.map.rv
                || self.window.command_written.is_some()
                || self.window.fm_written.is_some()
            {
                self.window.map_changed = Some(at);
            }
            if released != self.window.map.released {
                self.window.reset = Some((self.window.map.released, at));
            }
        } else {
            self.chips.apply(hooks, route, req, at);
            if route.target == Target::VdpStatus
                && req.kind.is_write()
                && matches!(req.data & 0xff00, 0x8100 | 0x8c00)
            {
                self.window.timing_changed = true;
                self.window.map_changed = Some(at);
            }
        }
    }
    fn selects_cartridge_save(&self, address: u32, req: &CycleReq) -> bool {
        self.chips.selects_cartridge_save(address, req)
    }
    fn response(
        &self,
        route: Route,
        req: &CycleReq,
        at: u64,
    ) -> Option<(Timing, u32, Option<u64>)> {
        let dma = (req.master == DMA)
            .then(|| Chips::extra_response(req, at))
            .flatten();
        if !DIRECT || route.target != Target::Float || !self.window.map.aden {
            return dma;
        }
        let x = self.window.cooperative.as_deref()?;
        let clock = u64::from(top_time::M68000_TICKS);
        let base = dma
            .and_then(|(t, _, _)| t.end)
            .unwrap_or(at + (4 + u64::from(req.extra_clocks)) * clock);
        let ready = x.md_ready(
            self.window.map,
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
    fn linear_rom(&self, addr: u32) -> Option<top_cart::LinearRom<'_>> {
        if DIRECT {
            self.chips.linear_rom(addr)
        } else {
            None
        }
    }
    fn inline_cart(&self, route: Route, req: &CycleReq) -> bool {
        if DIRECT {
            return self.chips.inline_cart(route, req);
        }
        false
    }
    fn stopped(&self) -> bool {
        self.chips.stopped()
    }
    fn observation(&mut self, at: u64) -> Option<top_bus::Event> {
        self.chips.observation(at)
    }
    fn now(&self, i: usize) -> u64 {
        self.chips.now(i)
    }
    fn skip(&mut self, i: usize, to: u64) {
        self.chips.skip(i, to);
    }
    fn run<B: Bus>(&mut self, i: usize, bus: &mut B, reset: AsyncIn, limit: Limit) -> Stop {
        self.chips.run(i, bus, reset, limit)
    }
    fn next_change(&self, v: DeviceView<'_, 3>, at: u64, d: bool) -> u64 {
        self.chips
            .next_change(v, at, d)
            .min(self.window.ready.map_or(u64::MAX, |(_, ready, _)| ready))
            .min(
                self.window
                    .video_ready
                    .map_or(u64::MAX, |(_, ready, _)| ready),
            )
    }
    #[cfg(feature = "x32-bench")]
    fn next_change_with_queries(
        &self,
        v: DeviceView<'_, 3>,
        at: u64,
        d: bool,
        queries: impl top_bus::diagnostic::Queries,
    ) -> u64 {
        // Equality proof for this duplicate query body: tools/top-bench/src/x32.rs::native_counter_and_exact_replays_match.
        let value = {
            self.chips
                .next_change_with_queries(v, at, d, queries)
                .min(self.window.ready.map_or(u64::MAX, |(_, ready, _)| ready))
                .min(
                    self.window
                        .video_ready
                        .map_or(u64::MAX, |(_, ready, _)| ready),
                )
        };
        queries.scalar("adapter.next_change", value)
    }

    fn advance_private(
        &mut self,
        hooks: impl crate::profile::Hooks,
        v: DeviceView<'_, 3>,
        before: u64,
    ) -> u64 {
        self.chips.advance_private(hooks, v, before)
    }
    fn semantic_deadline(&self, v: DeviceView<'_, 3>, at: u64) -> u64 {
        self.chips
            .semantic_deadline(v, at)
            .min(self.window.ready.map_or(u64::MAX, |(_, ready, _)| ready))
            .min(
                self.window
                    .video_ready
                    .map_or(u64::MAX, |(_, ready, _)| ready),
            )
    }
    fn cache_device_deadline(&self) -> bool {
        self.chips.cache_device_deadline()
    }
    fn before_samples(&mut self, hooks: impl crate::profile::Hooks, at: u64) {
        self.chips.before_samples(hooks, at);
    }
    fn change<H: crate::profile::Hooks>(&mut self, hooks: H, e: &mut DeviceEdges<'_, 3>) {
        self.chips.change(hooks, e);
        if self
            .window
            .video_ready
            .is_some_and(|(_, at, _)| at == e.at())
        {
            let (req, _, timing) = self.window.video_ready.take().unwrap();
            e.ready_crossing(req, timing);
        }
        if self.window.ready.is_some_and(|(_, at, _)| at == e.at()) {
            let (req, _, timing) = self.window.ready.take().unwrap();
            e.ready_crossing(req, timing);
        }
    }
    fn advance(&mut self, hooks: impl crate::profile::Hooks, to: u64) {
        if DIRECT {
            // The cooperative tail queues the outstanding PWM samples before
            // advancing the mixer to this cut.
            self.chips.render_tail(hooks, to);
        } else {
            self.chips.advance(hooks, to);
        }
    }
    fn advance_tail(&mut self, hooks: impl crate::profile::Hooks, to: u64) {
        // Raster deadlines are read by the adapter prefix, so keep that
        // cursor canonical. Audio is caught up in spans at its consumers.
        self.chips.render_tail(hooks, to);
    }
    fn fifo_wait(&self, r: Route, q: &CycleReq) -> bool {
        self.chips.fifo_wait(r, q)
    }
    fn interrupts(&self) -> &[InterruptLine; 2] {
        self.chips.interrupts()
    }
    fn sound_reset(&mut self, hooks: impl crate::profile::Hooks, at: u64) {
        self.chips.sound_reset(hooks, at);
    }
    fn host_input(&mut self, hooks: impl crate::profile::Hooks, v: HostInput, at: u64) -> bool {
        self.chips.host_input(hooks, v, at)
    }
    fn system_reset_level(&mut self, button: bool, at: u64) -> Option<bool> {
        let old = self.window.map.button || self.window.watchdog;
        if button && !self.window.map.button {
            self.window.map.vres_at = Some(at);
            self.window.map.irq.raise(crate::x32::map::Encoder::VRES);
            self.window.map_changed = Some(at);
        }
        self.window.map.button = button;
        let level = button || self.window.watchdog;
        (old != level).then_some(level)
    }
    fn host_reset(&mut self, at: u64) {
        self.chips.host_reset(at);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Resource;
    use crate::mcd::Boot;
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
        let route = host.route(&req);
        assert_eq!(route.address, address);
        assert_eq!(route.uses(Resource::Sound), sound);
        (req, route)
    }

    // Composition contract from 32xcd/system.md §2 (single-source, ares).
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
                            assert_eq!(
                                read(0x88_0000),
                                if aden && !rv {
                                    Vacant
                                } else {
                                    X32(map.select(0x88_0000 + lane))
                                }
                            );
                            assert_eq!(
                                read(0x90_0000),
                                if aden && !rv {
                                    Vacant
                                } else {
                                    X32(map.select(0x90_0000 + lane))
                                }
                            );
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
        md.chips.cart.native_mut().unwrap().apply(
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
        AdapterWindow {
            cooperative: None,
            boot_policy: crate::x32::map::BootPolicy::DEFAULT,
            watchdog: false,
            command_sample: (0, 0),
            command_written: None,
            fm_written: None,
            map,
            overlay: &[],
            comm: Comm::EMPTY,
            post: None,
            ready: None,
            video_ready: None,
            map_changed: None,
            timing_changed: false,
            reset: None,
            grant: None,
            effect: None,
        }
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
            md.read_sh_cart(&req, 0x20_0000, 0),
            Err(crate::md::ShCartOpen::SaveLane)
        );

        let mut map = Map::POWER;
        map.aden = true;
        let mut window = test_window(&mut map);
        let mut adapter = Devices32x::<false> {
            chips: &mut md.chips,
            window: &mut window,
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
        adapter.window.effect = Some((posted, 0xabcd));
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

    // Single-source (PicoDrive), emulator-only board. Check that the normal
    // board still floats here and that the SRAM select does not expose ROM.
    #[test]
    fn wide_ssf_only_drives_the_native_sram_lane_with_rv_clear() {
        use top_cart::{Board as CartBoard, Mapper};
        let mut md = md_with_save_lane(MdOptions::default());
        let wide = CartBoard {
            mapper: Mapper::SsfWide8,
            ..md.chips.cart.native().unwrap().board()
        };
        let mut map = Map::POWER;
        map.aden = true;
        let mut window = test_window(&mut map);
        let mut adapter = Devices32x::<false> {
            chips: &mut md.chips,
            window: &mut window,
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
