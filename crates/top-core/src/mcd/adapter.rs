// SPDX-License-Identifier: MPL-2.0
//! MD view of the CD expansion connector during one serial window.
use super::{
    MdExt, MdMachine, Receiver,
    board::HostInput,
    chips::{Chips, DMA, RECEIVERS},
    decode::{Route, Target},
    scheduler::{DeviceEdges, DeviceView, Devices, InterruptLine, LocalDecode},
};
use crate::mcd::{Boot, CD_BIOS_LEN, CdBios, CdPlayView, Window};
use crate::x32::decode::{MdSelect, cd_select};
use top_bus::{Access, AsyncIn, Bus, CycleReq, Limit, SampleAt, Stop, Timing};

struct DevicesCd<'a> {
    chips: &'a mut Chips,
    window: &'a mut Window,
    bios: &'a CdBios,
    boot: Boot,
}

impl DevicesCd<'_> {
    fn bios_route(&self, route: Route, req: &CycleReq) -> bool {
        route.expansion_address(req).is_some_and(|address| {
            self.boot.is_bios_aperture(address) && !self.boot.selects(address)
        })
    }
}

impl MdExt for DevicesCd<'_> {}

impl Devices<3> for DevicesCd<'_> {
    // CD boot rewrites the cartridge/expansion decode and supplies PCM audio.
    // Its MD window must retain the generic connector and device hooks.
    const PLAY_CENSUS: bool = false;
    const OWN_MASTER: Option<u8> = Some(DMA);
    const RESET_SOURCE_IS_BOARD_ONLY: bool = true;
    const RECEIVERS: [Receiver; 3] = RECEIVERS;
    const HOST_RESET_EXTRAS: bool = false;
    const LIVE_CROSSINGS: bool = true;

    fn crossing_route(&self, route: Route, req: &CycleReq) -> bool {
        route
            .expansion_address(req)
            .is_some_and(|address| self.boot.selects(address))
    }

    fn route(&self, route: Route, req: &CycleReq) -> Route {
        let mut route = route.expansion_bus(req);
        match route.expansion_select(req, Some(self.boot), None) {
            MdSelect::Host => return self.chips.route(route, req),
            MdSelect::CdBios | MdSelect::CdPort | MdSelect::Vacant => route.target = Target::Float,
            MdSelect::X32(_) => unreachable!("CD-only window"),
        }
        route
    }
    fn post_adapter(&mut self, req: CycleReq, route: Route) -> Option<Access> {
        if !self.crossing_route(route, &req) {
            return None;
        }
        if let Some((posted, timing)) = self.window.grant.take() {
            assert_eq!(posted, req);
            return Some(Access::Granted(timing));
        }
        assert!(self.window.post.replace((req, route.address)).is_none());
        Some(Access::Posted)
    }
    fn crossing_posted(&self) -> bool {
        self.window.post.is_some()
    }
    fn sample(
        &mut self,
        hooks: impl crate::profile::Hooks,
        route: Route,
        req: &CycleReq,
        at: u64,
    ) -> Option<(u16, u16)> {
        if self.crossing_route(route, req) && !req.kind.is_write() {
            let (posted, data) = self.window.effects[usize::from(req.master)]?;
            assert_eq!(posted, *req);
            return Some((data, u16::MAX));
        }
        if self.bios_route(route, req) && !req.kind.is_write() {
            return Some((self.bios.word(route.address), u16::MAX));
        }
        self.chips.sample(hooks, route, req, at)
    }
    fn apply<H: crate::profile::Hooks>(&mut self, hooks: H, route: Route, req: &CycleReq, at: u64) {
        if self.crossing_route(route, req) {
            let (posted, _) = self.window.effects[usize::from(req.master)]
                .take()
                .expect("CD effect receipt");
            assert_eq!(posted, *req);
        } else if self.bios_route(route, req) {
            // Read-only boot ROM aperture; ignore writes without mutating BIOS.
        } else {
            self.chips.apply(hooks, route, req, at);
        }
    }
    fn take_dma(&mut self) -> super::chips::Dma {
        core::mem::replace(&mut self.chips.timing.dma, super::chips::Dma::POWER_ON)
    }
    fn put_dma(&mut self, dma: super::chips::Dma) {
        self.chips.timing.dma = dma;
    }
    fn selects_cartridge_save(&self, address: u32, req: &CycleReq) -> bool {
        self.chips.selects_cartridge_save(address, req)
    }
    fn response(&self, _: Route, req: &CycleReq, at: u64) -> Option<(Timing, u32, Option<u64>)> {
        (req.master == DMA)
            .then(|| Chips::extra_response(req, at))
            .flatten()
    }
    fn inline_cart(&self, _: Route, _: &CycleReq) -> bool {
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
        self.chips.next_change(v, at, d)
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
        self.chips.semantic_deadline(v, at)
    }
    fn cache_device_deadline(&self) -> bool {
        self.chips.cache_device_deadline()
    }
    fn before_samples(&mut self, hooks: impl crate::profile::Hooks, at: u64) {
        self.chips.before_samples(hooks, at);
    }
    fn change<H: crate::profile::Hooks>(&mut self, hooks: H, e: &mut DeviceEdges<'_, 3>) {
        self.chips.change(hooks, e);
    }
    fn advance(&mut self, hooks: impl crate::profile::Hooks, to: u64) {
        self.chips.advance(hooks, to);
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
    fn host_reset(&mut self, at: u64) {
        self.chips.host_reset(at);
    }
}

const CD_BIOS_MASK: u32 = 0x1_ffff;
const _: () = assert!(CD_BIOS_MASK as usize + 1 == CD_BIOS_LEN);

struct DevicesCdPlay<'a, 'b> {
    chips: &'a mut Chips,
    window: &'a mut Window,
    cd: &'a mut CdPlayView<'b>,
    external_refresh: Option<super::Refresh>,
}

impl DevicesCdPlay<'_, '_> {
    fn bios_route(&self, route: Route, req: &CycleReq) -> bool {
        let boot = self.cd.boot();
        route
            .expansion_address(req)
            .is_some_and(|address| boot.is_bios_aperture(address) && !boot.selects(address))
    }

    fn base_timing(&self, req: &CycleReq, route: Route, at: u64) -> (Timing, u32) {
        if req.master == DMA {
            let (timing, charged, _) = Chips::extra_response(req, at).unwrap();
            return (timing, charged);
        }
        let ticks = u64::from(top_time::M68000_TICKS);
        let nominal = 4 + u64::from(req.extra_clocks);
        let wait = if route.address <= 0x7f_ffff {
            self.external_refresh
                .map_or(0, |r| r.extra(at, nominal * ticks))
        } else {
            0
        };
        let end = at.saturating_add((nominal + wait.div_ceil(ticks)) * ticks);
        (
            Timing {
                grant: at,
                sample: SampleAt::None,
                effect: Some(end),
                end: Some(end),
            },
            u32::try_from(nominal).unwrap(),
        )
    }
}

impl MdExt for DevicesCdPlay<'_, '_> {}

impl Devices<3> for DevicesCdPlay<'_, '_> {
    const PLAY_CENSUS: bool = true;
    const HAS_CD_WORD_RAM: bool = true;
    const OWN_MASTER: Option<u8> = Some(DMA);
    const RESET_SOURCE_IS_BOARD_ONLY: bool = true;
    const RECEIVERS: [Receiver; 3] = RECEIVERS;
    const HOST_RESET_EXTRAS: bool = false;
    const LIVE_CROSSINGS: bool = true;

    fn play_word_ram_ready(&self, address: u32) -> bool {
        self.cd.play_word_ram_ready(address)
    }

    fn play_word_ram_access(&mut self, req: &CycleReq, address: u32) -> u32 {
        self.cd.play_word_ram_access(req, address)
    }

    fn play_rom(&self) -> Option<(alloc::sync::Arc<[u8]>, u32)> {
        match self.cd.boot() {
            Boot::Cartridge => self.chips.play_rom(),
            Boot::Disc => Some((self.cd.bios().shared_bytes(), CD_BIOS_MASK)),
        }
    }

    fn play_dma_request(&self) -> bool {
        self.chips.play_dma_request()
    }

    fn play_closed_cycle(&self, route: Route, req: &CycleReq) -> bool {
        !self.crossing_route(route, req) && self.chips.play_closed_cycle(route, req)
    }

    fn local_decode(&self, fixture_rom: bool) -> LocalDecode {
        LocalDecode::expansion(Some(self.cd.boot()), None, true, || {
            self.chips.local_decode(fixture_rom)
        })
    }

    fn linear_rom(&self, addr: u32) -> Option<top_cart::LinearRom<'_>> {
        let boot = self.cd.boot();
        match boot {
            Boot::Cartridge if addr < boot.base() => self.chips.linear_rom(addr),
            Boot::Disc if cd_select(boot, addr) == MdSelect::CdBios => Some(
                top_cart::LinearRom::new(self.cd.bios().bytes(), CD_BIOS_MASK),
            ),
            _ => None,
        }
    }

    fn inline_cart(&self, route: Route, req: &CycleReq) -> bool {
        let boot = self.cd.boot();
        match boot {
            Boot::Cartridge if route.address < boot.base() => self.chips.inline_cart(route, req),
            _ => self.bios_route(route, req) && !req.kind.is_write(),
        }
    }

    fn crossing_route(&self, route: Route, req: &CycleReq) -> bool {
        route
            .expansion_address(req)
            .is_some_and(|address| self.cd.boot().selects(address))
    }

    fn route(&self, route: Route, req: &CycleReq) -> Route {
        let mut route = route.expansion_bus(req);
        route.target = match route.expansion_select(req, Some(self.cd.boot()), None) {
            MdSelect::Host => return self.chips.route(route, req),
            // /CART keeps TMSS unmapped even after a boot-select write.
            MdSelect::CdBios if !req.kind.is_write() => Target::Cartridge,
            MdSelect::CdBios | MdSelect::CdPort | MdSelect::Vacant => Target::Float,
            MdSelect::X32(_) => unreachable!("CD-only window"),
        };
        route
    }

    fn post_adapter_at(&mut self, req: CycleReq, route: Route, at: u64) -> Option<Access> {
        if !self.crossing_route(route, &req) {
            return None;
        }
        if let Some((posted, timing)) = self.window.grant.take() {
            assert_eq!(posted, req);
            return Some(Access::Granted(timing));
        }
        let base = self.base_timing(&req, route, at);
        if let Some(timing) = self.cd.try_grant_inline(req, route.address, at, base) {
            return Some(Access::Granted(timing));
        }
        assert!(self.window.post.replace((req, route.address)).is_none());
        Some(Access::Posted)
    }

    fn crossing_posted(&self) -> bool {
        self.window.post.is_some()
    }

    fn sample(
        &mut self,
        hooks: impl crate::profile::Hooks,
        route: Route,
        req: &CycleReq,
        at: u64,
    ) -> Option<(u16, u16)> {
        if self.crossing_route(route, req) && !req.kind.is_write() {
            let slot = usize::from(req.master);
            if let Some((posted, data)) = self.window.effects[slot] {
                assert_eq!(posted, *req);
                return Some((data, u16::MAX));
            }
            let data = self.cd.resolve_inline_effect(slot, req, at);
            self.window.effects[slot] = Some((*req, data));
            return Some((data, u16::MAX));
        }
        if self.bios_route(route, req) && !req.kind.is_write() {
            return Some((self.cd.bios().word(route.address), u16::MAX));
        }
        self.chips.sample(hooks, route, req, at)
    }

    fn apply<H: crate::profile::Hooks>(&mut self, hooks: H, route: Route, req: &CycleReq, at: u64) {
        if self.crossing_route(route, req) {
            let slot = usize::from(req.master);
            if let Some((posted, _)) = self.window.effects[slot].take() {
                assert_eq!(posted, *req);
            } else {
                let _ = self.cd.resolve_inline_effect(slot, req, at);
            }
        } else if self.bios_route(route, req) {
            // Read-only boot ROM aperture; ignore writes without mutating BIOS.
        } else {
            self.chips.apply(hooks, route, req, at);
        }
    }

    fn take_dma(&mut self) -> super::chips::Dma {
        core::mem::replace(&mut self.chips.timing.dma, super::chips::Dma::POWER_ON)
    }
    fn put_dma(&mut self, dma: super::chips::Dma) {
        self.chips.timing.dma = dma;
    }
    fn selects_cartridge_save(&self, address: u32, req: &CycleReq) -> bool {
        self.chips.selects_cartridge_save(address, req)
    }
    fn response(&self, _: Route, req: &CycleReq, at: u64) -> Option<(Timing, u32, Option<u64>)> {
        (req.master == DMA)
            .then(|| Chips::extra_response(req, at))
            .flatten()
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
        self.chips.next_change(v, at, d)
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
        self.chips.semantic_deadline(v, at)
    }
    fn cache_device_deadline(&self) -> bool {
        self.chips.cache_device_deadline()
    }
    fn before_samples(&mut self, hooks: impl crate::profile::Hooks, at: u64) {
        self.chips.before_samples(hooks, at);
    }
    fn change<H: crate::profile::Hooks>(&mut self, hooks: H, e: &mut DeviceEdges<'_, 3>) {
        self.chips.change(hooks, e);
    }
    fn advance(&mut self, hooks: impl crate::profile::Hooks, to: u64) {
        self.chips.advance(hooks, to);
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
    fn host_reset(&mut self, at: u64) {
        self.chips.host_reset(at);
    }
}

impl MdMachine {
    pub(crate) fn run_cd_play<X: crate::Exec>(
        &mut self,
        exec: &mut crate::Execution<'_, X>,
        from: u64,
        window: &mut Window,
        cd: &mut CdPlayView<'_>,
    ) -> u64 {
        let external_refresh = self.island.board.config.external_refresh;
        let mut devices = DevicesCdPlay {
            chips: &mut self.chips,
            window,
            cd,
            external_refresh,
        };
        let reached = super::scheduler::Runtime::new(&mut self.island, &mut devices, exec, from)
            .run_window::<true>();
        if let Some((at, error)) = self.chips.error {
            exec.stop_device(at, error);
        }
        reached
    }

    pub(crate) fn run_cd<X: crate::Exec>(
        &mut self,
        exec: &mut crate::Execution<'_, X>,
        from: u64,
        window: &mut Window,
        bios: &CdBios,
        boot: Boot,
    ) -> u64 {
        let mut devices = DevicesCd {
            chips: &mut self.chips,
            window,
            bios,
            boot,
        };
        let reached = super::scheduler::Runtime::new(&mut self.island, &mut devices, exec, from)
            .run_window::<false>();
        if let Some((at, error)) = self.chips.error {
            exec.stop_device(at, error);
        }
        reached
    }
    pub(crate) fn cd_timing(&self, req: &CycleReq, at: u64) -> (Timing, u32) {
        if req.master == DMA {
            let (timing, charged, _) = Chips::extra_response(req, at).unwrap();
            return (timing, charged);
        }
        let mut route = self.island.board.route(req);
        route.target = Target::Float;
        let ticks = if req.master == super::SOUND { 45 } else { 21 };
        let (timing, charged, _) =
            super::scheduler::timing(&self.island.board, route, req, at, ticks);
        (timing, charged)
    }
}
