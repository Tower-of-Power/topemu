// SPDX-License-Identifier: MPL-2.0
//! MD view of the CD expansion connector during one serial window.
use super::{
    MdMachine, VDP_FAULT_SOURCE,
    attached::{Attached, ConsoleSlot, ExpansionHooks},
    chips::{Chips, DMA},
    decode::{Route, Target},
    scheduler::{Devices, ExpansionRoute},
};
use crate::mcd::{Boot, CD_BIOS_LEN, CdPlayView, Window, WordRamBeats};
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

/// The Mega CD on the expansion edge for one MD window.
pub(super) struct CdEdge<'a, 'b, const PLAY: bool, const PAC: bool> {
    pub port: CdPort<'a, 'b, PLAY>,
    pub external_refresh: Option<super::Refresh>,
}

impl<const PLAY: bool, const PAC: bool> ExpansionHooks for CdEdge<'_, '_, PLAY, PAC> {
    const PRESENT: bool = true;
    const PLAY: bool = PLAY;
    const LASERDISC: bool = PAC;

    fn boot(&self) -> Option<Boot> {
        Some(self.port.cd.boot())
    }
    fn selects(&self, route: Route, req: &CycleReq) -> bool {
        self.port.crossing_route(route, req)
    }
    fn boot_rom_route(&self, route: Route, req: &CycleReq) -> bool {
        self.port.bios_route(route, req)
    }
    fn target(select: MdSelect, req: &CycleReq) -> Target {
        CdPort::<PLAY>::target(select, req)
    }
    fn boot_rom_word(&self, address: u32) -> u16 {
        self.port.cd.bios().word(address)
    }
    fn play_rom(&self) -> Option<(alloc::sync::Arc<[u8]>, u32)> {
        self.port.play_rom()
    }
    fn linear_rom(&self, address: u32) -> Option<top_cart::LinearRom<'_>> {
        self.port.linear_rom(address)
    }
    fn word_ram_ready(&self, address: u32) -> bool {
        PLAY && self.port.cd.play_word_ram_ready(address)
    }
    fn word_ram_access(&mut self, req: &CycleReq, address: u32) -> u32 {
        self.port.cd.play_word_ram_access(req, address)
    }
    fn word_ram_beats(&self, address: u32) -> Option<WordRamBeats> {
        PLAY.then(|| self.port.cd.word_ram_beats(address)).flatten()
    }
    fn dma_latch(&mut self) -> &mut u16 {
        self.port.cd.dma_latch()
    }

    fn post(&mut self, req: CycleReq, address: u32, at: u64) -> Access {
        self.port.post(req, address, at, self.external_refresh)
    }
    fn crossing_posted(&self) -> bool {
        self.port.window.post.is_some()
    }
    fn sample(&mut self, req: &CycleReq, at: u64) -> Option<(u16, u16)> {
        self.port.sample(req, at)
    }
    fn apply(&mut self, req: &CycleReq, at: u64) {
        self.port.apply(req, at);
    }
}

impl MdMachine {
    pub(crate) fn run_cd<X: crate::Exec, const PLAY: bool, const PAC: bool>(
        &mut self,
        exec: &mut crate::Execution<'_, X>,
        from: u64,
        port: CdPort<'_, '_, PLAY>,
    ) -> u64 {
        let mut devices = Attached {
            chips: &mut self.chips,
            slot: ConsoleSlot,
            expansion: CdEdge::<PLAY, PAC> {
                port,
                external_refresh: self.island.board.config.external_refresh,
            },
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
