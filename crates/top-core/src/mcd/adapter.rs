// SPDX-License-Identifier: MPL-2.0
//! MD view of the CD expansion connector during one serial window.
use super::{
    MdExt, MdMachine, VDP_FAULT_SOURCE,
    chips::{Chips, DMA},
    decode::{Route, Target},
    scheduler::{DeviceEdges, DeviceView, Devices, ExpansionRoute, LocalDecode},
};
use crate::mcd::{Boot, CD_BIOS_LEN, CdPlayView, Window};
use crate::x32::decode::{MdSelect, cd_select};
use top_bus::{Access, CycleReq, SampleAt, Timing};

const CD_BIOS_MASK: u32 = 0x1_ffff;
const _: () = assert!(CD_BIOS_MASK as usize + 1 == CD_BIOS_LEN);

/// The MD-facing half of the CD link. No borrow of the host chips or runtime:
/// the same port can be lent to a window with another expansion installed.
pub(crate) struct CdPort<'a, 'b, const PLAY: bool> {
    pub window: &'a mut Window,
    pub cd: &'a mut CdPlayView<'b>,
}

impl<const PLAY: bool> CdPort<'_, '_, PLAY> {
    pub(super) fn crossing_route(&self, route: Route, req: &CycleReq) -> bool {
        route
            .expansion_address(req)
            .is_some_and(|address| self.cd.boot().selects(address))
    }

    pub(super) fn bios_route(&self, route: Route, req: &CycleReq) -> bool {
        let boot = self.cd.boot();
        route
            .expansion_address(req)
            .is_some_and(|address| boot.is_bios_aperture(address) && !boot.selects(address))
    }

    pub(super) fn target(select: MdSelect, req: &CycleReq) -> Target {
        match select {
            // /CART keeps TMSS unmapped even after a boot-select write.
            MdSelect::CdBios if PLAY && !req.kind.is_write() => Target::Cartridge,
            MdSelect::CdBios | MdSelect::CdPort | MdSelect::Vacant => Target::Float,
            MdSelect::Host | MdSelect::X32(_) => unreachable!("not a CD select"),
        }
    }

    pub(super) fn play_rom(&self) -> Option<(alloc::sync::Arc<[u8]>, u32)> {
        (PLAY && self.cd.boot() == Boot::Disc)
            .then(|| (self.cd.bios().shared_bytes(), CD_BIOS_MASK))
    }

    pub(super) fn linear_rom(&self, addr: u32) -> Option<top_cart::LinearRom<'_>> {
        (PLAY && self.cd.boot() == Boot::Disc && cd_select(Boot::Disc, addr) == MdSelect::CdBios)
            .then(|| top_cart::LinearRom::new(self.cd.bios().bytes(), CD_BIOS_MASK))
    }

    fn base_timing(
        external_refresh: Option<super::Refresh>,
        req: &CycleReq,
        address: u32,
        at: u64,
    ) -> (Timing, u32) {
        if req.master == DMA {
            let (timing, charged, _) = Chips::extra_response(req, at).unwrap();
            return (timing, charged);
        }
        let ticks = u64::from(top_time::M68000_TICKS);
        let nominal = 4 + u64::from(req.extra_clocks);
        let wait = if address <= 0x7f_ffff {
            external_refresh.map_or(0, |r| r.extra(at, nominal * ticks))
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

    /// Called only for a CD crossing. A returning grant always wins over a
    /// new inline decision, even if the gate changed while MD was suspended.
    pub(crate) fn post(
        &mut self,
        req: CycleReq,
        address: u32,
        at: u64,
        refresh: Option<super::Refresh>,
    ) -> Access {
        if let Some((posted, timing)) = self.window.grant.take() {
            assert_eq!(posted, req);
            return Access::Granted(timing);
        }
        if !PLAY && self.window.post == Some((req, address)) {
            return Access::Posted;
        }
        if PLAY {
            let base = Self::base_timing(refresh, &req, address, at);
            if let Some(timing) = self.cd.try_grant_inline(req, address, base) {
                return Access::Granted(timing);
            }
        }
        assert!(self.window.post.replace((req, address)).is_none());
        Access::Posted
    }

    pub(crate) fn sample(&mut self, req: &CycleReq, at: u64) -> Option<(u16, u16)> {
        let slot = usize::from(req.master);
        if let Some((posted, data)) = self.window.effects[slot] {
            assert_eq!(posted, *req);
            return Some((data, u16::MAX));
        }
        PLAY.then(|| {
            // Only DMA can repeat a sample before apply.
            #[cfg(debug_assertions)]
            if req.master != DMA {
                let previous = self.window.inline_reads[slot].replace(*req);
                debug_assert!(previous.is_none(), "inline CD read sampled twice");
            }
            let data = self.cd.resolve_inline_effect(slot, req, at);
            // VDP DMA can repeat a sample across an MD exit. Retain its old
            // Word RAM latch until apply, without advancing the latch twice.
            if req.master == DMA {
                self.window.effects[slot] = Some((*req, data));
            }
            (data, u16::MAX)
        })
    }

    pub(crate) fn apply(&mut self, req: &CycleReq, at: u64) {
        let slot = usize::from(req.master);
        if let Some((posted, _)) = self.window.effects[slot].take() {
            assert_eq!(posted, *req);
        } else {
            assert!(PLAY, "missing CD effect receipt");
            // Inline reads already consumed their crossing at sample.
            if req.kind.is_write() {
                self.cd.resolve_inline_effect(slot, req, at);
                return;
            }
            #[cfg(debug_assertions)]
            {
                let sampled = self.window.inline_reads[slot].take();
                debug_assert_eq!(
                    sampled,
                    Some(*req),
                    "inline CD read applied without a matching sample"
                );
            }
        }
    }
}

// Keep the window's concrete sink type all the way through grouped dots.
// Line zero is observed even in a headless run without an output arena.
#[derive(Clone, Copy)]
struct LdHooks<H>(H, Option<u64>);
impl<H: crate::profile::Hooks> crate::profile::Hooks for LdHooks<H> {
    type Guard = H::Guard;
    const OBSERVED: bool = H::OBSERVED;
    const LD: bool = true;
    fn ld_line_zero(&mut self) -> &mut Option<u64> {
        &mut self.1
    }
    fn cause(self) -> top_bus::observe::Cause {
        self.0.cause()
    }
    fn fact(self, fact: top_bus::observe::ObservationFact) {
        self.0.fact(fact);
    }
    fn work(self, stage: crate::profile::Stage, n: u64) {
        self.0.work(stage, n);
    }
    fn scope(self, stage: crate::profile::Stage) -> Self::Guard {
        self.0.scope(stage)
    }
}

struct DevicesCd<'a, 'b, const PLAY: bool, const PAC: bool> {
    chips: &'a mut Chips,
    port: CdPort<'a, 'b, PLAY>,
    external_refresh: Option<super::Refresh>,
}

impl<const PLAY: bool, const PAC: bool> MdExt for DevicesCd<'_, '_, PLAY, PAC> {}

impl<const PLAY: bool, const PAC: bool> Devices<3> for DevicesCd<'_, '_, PLAY, PAC> {
    const PLAY_CENSUS: bool = PLAY;
    const HAS_CD_WORD_RAM: bool = PLAY;
    super::adapter::forward_md_host!();

    fn before_samples(&mut self, hooks: impl crate::profile::Hooks, at: u64) {
        if PAC {
            self.chips.before_samples(LdHooks(hooks, None), at);
        } else {
            self.chips.before_samples(hooks, at);
        }
    }

    fn play_word_ram_ready(&self, address: u32) -> bool {
        PLAY && self.port.cd.play_word_ram_ready(address)
    }

    fn play_word_ram_access(&mut self, req: &CycleReq, address: u32) -> u32 {
        self.port.cd.play_word_ram_access(req, address)
    }

    fn play_rom(&self) -> Option<(alloc::sync::Arc<[u8]>, u32)> {
        if PLAY && self.port.cd.boot() == Boot::Cartridge {
            self.chips.play_rom()
        } else {
            self.port.play_rom()
        }
    }

    fn play_dma_request(&self) -> bool {
        PLAY && self.chips.play_dma_request()
    }

    fn play_closed_cycle(&self, route: Route, req: &CycleReq) -> bool {
        PLAY && !self.crossing_route(route, req) && self.chips.play_closed_cycle(route, req)
    }

    fn local_decode(&self, fixture_rom: bool) -> LocalDecode {
        if !PLAY {
            return LocalDecode::default();
        }
        LocalDecode::expansion(Some(self.port.cd.boot()), None, true, || {
            self.chips.local_decode(fixture_rom)
        })
    }

    fn linear_rom(&self, addr: u32) -> Option<top_cart::LinearRom<'_>> {
        if PLAY && addr < self.port.cd.boot().base() {
            self.chips.linear_rom(addr)
        } else {
            self.port.linear_rom(addr)
        }
    }

    fn inline_cart(&self, route: Route, req: &CycleReq) -> bool {
        PLAY && if route.address < self.port.cd.boot().base() {
            self.chips.inline_cart(route, req)
        } else {
            self.port.bios_route(route, req) && !req.kind.is_write()
        }
    }

    fn crossing_route(&self, route: Route, req: &CycleReq) -> bool {
        self.port.crossing_route(route, req)
    }

    fn route(&self, route: Route, req: &CycleReq) -> Route {
        let mut route = route.expansion_bus(req);
        let select = route.expansion_select(req, Some(self.port.cd.boot()), None);
        if select == MdSelect::Host {
            return self.chips.route(route, req);
        }
        route.target = CdPort::<PLAY>::target(select, req);
        route
    }

    fn post_adapter_at(&mut self, req: CycleReq, route: Route, at: u64) -> Option<Access> {
        self.crossing_route(route, &req).then(|| {
            self.port
                .post(req, route.address, at, self.external_refresh)
        })
    }

    fn crossing_posted(&self) -> bool {
        self.port.window.post.is_some()
    }

    fn sample(
        &mut self,
        hooks: impl crate::profile::Hooks,
        route: Route,
        req: &CycleReq,
        at: u64,
    ) -> Option<(u16, u16)> {
        if !req.kind.is_write() {
            if self.crossing_route(route, req) {
                return self.port.sample(req, at);
            }
            if self.port.bios_route(route, req) {
                return Some((self.port.cd.bios().word(route.address), u16::MAX));
            }
        }
        self.chips.sample(hooks, route, req, at)
    }

    fn apply<H: crate::profile::Hooks>(&mut self, hooks: H, route: Route, req: &CycleReq, at: u64) {
        if self.crossing_route(route, req) {
            self.port.apply(req, at);
        } else if !self.port.bios_route(route, req) {
            self.chips.apply(hooks, route, req, at);
        }
    }

    fn response(&self, _: Route, req: &CycleReq, at: u64) -> Option<(Timing, u32, Option<u64>)> {
        (req.master == DMA)
            .then(|| Chips::extra_response(req, at))
            .flatten()
    }
    fn next_change(&self, v: DeviceView<'_, 3>, at: u64, d: bool) -> u64 {
        self.chips.next_change(v, at, d)
    }
    fn semantic_deadline(&self, v: DeviceView<'_, 3>, at: u64) -> u64 {
        self.chips.semantic_deadline(v, at)
    }
    fn change<H: crate::profile::Hooks>(&mut self, hooks: H, e: &mut DeviceEdges<'_, 3>) {
        if PAC {
            self.chips.change(LdHooks(hooks, None), e);
        } else {
            self.chips.change(hooks, e);
        }
    }
    fn advance(&mut self, hooks: impl crate::profile::Hooks, to: u64) {
        if PAC {
            self.chips
                .advance_board::<_, false>(LdHooks(hooks, None), to);
        } else {
            self.chips.advance_board::<_, false>(hooks, to);
        }
    }
}

impl MdMachine {
    pub(crate) fn run_cd<X: crate::Exec, const PLAY: bool, const PAC: bool>(
        &mut self,
        exec: &mut crate::Execution<'_, X>,
        from: u64,
        port: CdPort<'_, '_, PLAY>,
    ) -> u64 {
        let mut devices = DevicesCd::<PLAY, PAC> {
            chips: &mut self.chips,
            port,
            external_refresh: self.island.board.config.external_refresh,
        };
        let reached = super::scheduler::Runtime::new(&mut self.island, &mut devices, exec, from)
            .run_window::<PLAY>();
        if let Some((at, error)) = self.chips.console.error {
            exec.stop_device(at, VDP_FAULT_SOURCE, error);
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
