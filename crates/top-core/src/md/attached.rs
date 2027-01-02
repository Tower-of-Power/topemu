// SPDX-License-Identifier: MPL-2.0
//! The scheduler's view of a console with a unit on the cartridge edge, on
//! the expansion edge, or on both (ADR-0041, section 2.3).
//!
//! [`Attached`] implements the device hooks once. The class of each hook is
//! in the table next to [`Devices`]. A console hook goes to [`Chips`], a hook
//! with one connector goes to that connector, and a merged hook is combined
//! here:
//!
//! - Decode runs in physical order: slot, expansion, console.
//! - The group that answers a cycle samples and applies it.
//! - Deadlines take the minimum.
//! - A crossing belongs to the first edge that selects it.
//!
//! A plain console has no unit to merge. [`Chips`] serves the scheduler
//! directly there, and it is also the console and native-slot half of every
//! hook below. Slot contents are still inside [`Chips`], so each slot hook
//! receives the chip block as an argument until the units own them.
//!
//! # Signals between the edges
//!
//! The units do not know each other. What one needs from the other crosses as
//! one of these signals:
//!
//! | Signal | Driven by | Read by | Meaning |
//! |---|---|---|---|
//! | [`ExpansionHooks::PRESENT`] | expansion | slot, merge | A unit is on the expansion edge |
//! | [`ExpansionHooks::boot`] | expansion | slot, merge | Which 4 MiB half the expansion unit answers in (`/CART`) |
//! | [`SlotHooks::ACTIVE`] | slot | merge | The slot holds an adapter, so a route may carry a translated address |
//! | [`SlotHooks::RAW_STROBES`] | slot | merge | The slot must see every strobe: no linear ROM, no closed cycle, no Word RAM shortcut |
//! | [`SlotHooks::supplies_rom`] | slot | merge | The slot supplies the linear ROM at this address |
//! | [`SlotHooks::bars_boot_rom`] | slot | merge | The boot ROM cannot use the linear cartridge path |
//! | [`SlotHooks::floats_expansion`] | slot | merge | The slot holds the expansion window undriven |
//! | [`SlotHooks::contend`] | slot | merge | The slot drives the bus together with the expansion unit |
//!
//! # The combined console, hook by hook
//!
//! The 32X with a Mega CD had its own wrapper before this module. This is the
//! comparison of that wrapper with the merge, made by reading both. "Same"
//! means the same terms in the same order after the constants of the pair
//! are put in: `ACTIVE` and `PRESENT` are true, both edges carry one `PLAY`,
//! and the PAC never meets a 32X. The number is the item of ADR-0041,
//! section 2.3.
//!
//! | Hook | Combined wrapper | Merge |
//! |---|---|---|
//! | Console hooks | Forwarded to the chip block | Same |
//! | `irq_sources`, `observe_open_main`, `observe_sound_denial` | Defaults of the trait | Same |
//! | `sample`, `route` with a flash cartridge that does not boot (1) | The CD window floats | `floats_expansion` |
//! | `sample` with a bootable flash cartridge, ADEN and RV (2) | AND with the CD answer | `contend` |
//! | RAM cartridge in the CD boot window, `system_reset_level` (3) | SH-2 side caught up before the change | `AdapterEdge::catch_up`, selected by the slot content |
//! | `HAS_CD_WORD_RAM` (4) | `PLAY && !PRO` | `RAW_STROBES` switches it off |
//! | `play_rom`, `linear_rom`, `inline_cart` (5) | Inserted cartridge, else the CD BIOS, and none with a flash cartridge | `supplies_rom` and `RAW_STROBES` |
//! | `local_decode`, `play_closed_cycle` (5) | None with a flash cartridge or outside Play | Same |
//! | `route` (6) | Flash cartridge, its boot half, then one select for both edges; a CD select floats with an inserted cartridge | `claim_route`, then the select, then `bars_boot_rom` |
//! | `crossing_route`, `crossing_posted`, `post_adapter_at` (7) | CD first, only on a floating route | `ACTIVE` in `expansion_selects` |
//! | `sample` (8) | Float, CD crossing, BIOS, flash cartridge, RAM cartridge, 32X | Same |
//! | `apply` (8) | Flash cartridge, CD crossing, BIOS, RAM cartridge, 32X | Same |
//! | `advance` (9) | PWM staged late | The tail is settled only without an expansion unit |
//! | `response`, `next_change`, `semantic_deadline`, `change` (10) | 32X side only | The slot's term; the CD side has never had one of its own |
//! | `DEFER_TAIL` (10) | Not set | Off with an expansion unit |
//! | `adapter_effect` (11) | Real slot content | `AdapterEdge::held` |
//! | `md_wait` (12) | Always asks the window, which acts only in Play | Same |
//! | `play_dma_request` (12) | `PLAY` guard | The split of the expansion edge |
//! | `play_word_ram_ready` (12) | No guard of its own | The CD edge guards it with `PLAY`. It is only asked under `HAS_CD_WORD_RAM`, which already needs `PLAY` |
//! | `post_adapter` (12) | Default of the trait | The slot's post. The scheduler calls only `post_adapter_at` |
//! | `advance_tail` (12) | Default: `advance` | Same |
use super::{
    MdExt,
    board::HostInput,
    chips::{Chips, DMA, Dma, RECEIVERS},
    decode::{Route, Target},
    scheduler::{DeviceEdges, DeviceView, Devices, ExpansionRoute, InterruptLine, LocalDecode},
};
use crate::mcd::{Boot, WordRamBeats};
use crate::profile::Hooks;
use crate::x32::{
    decode::MdSelect,
    map::{CartridgeSlot, Map},
};
use alloc::sync::Arc;
use top_bus::{Access, AsyncIn, Bus, CycleReq, Event, Limit, Receiver, Stop, Timing};

type Response = (Timing, u32, Option<u64>);

/// The cartridge edge. The defaults are a console whose slot holds a plain
/// cartridge.
pub(super) trait SlotHooks {
    /// The execution split of this window. Both edges of one window agree.
    const PLAY: bool = true;
    const ACTIVE: bool = false;
    const RAW_STROBES: bool = false;

    fn adapter_origins(&self, _req: &CycleReq) -> Option<[top_bus::observe::MdCartByte; 2]> {
        None
    }

    /// The adapter's decode registers and what its own slot holds.
    fn decode<E: ExpansionHooks>(&self) -> Option<(&Map, CartridgeSlot)> {
        None
    }
    fn supplies_rom(&self, boot: Boot, address: u32) -> bool {
        address < boot.base()
    }
    fn bars_boot_rom(&self) -> bool {
        false
    }
    fn floats_expansion(&self, _: &Chips, _: Route, _: &CycleReq, _: Option<Boot>) -> bool {
        false
    }
    fn contend(&self, _: &Chips, _: &CycleReq, sample: Option<(u16, u16)>) -> Option<(u16, u16)> {
        sample
    }

    /// A route the slot settles before the shared select.
    fn claim_route(&self, _: &Chips, _: Route, _: &CycleReq, _: Option<Boot>) -> Option<Route> {
        None
    }
    /// The route of a cycle the expansion edge did not select.
    fn refine(&self, chips: &Chips, mut route: Route, req: &CycleReq, select: MdSelect) -> Route {
        // Disc boot releases /CART even when the non-bootable backup
        // board is fitted. The ordinary cartridge path owns its beats.
        if select == MdSelect::Vacant
            && chips
                .slot
                .cart
                .native()
                .is_some_and(|cart| matches!(cart.board().mapper, top_cart::Mapper::CdBackup(_)))
        {
            route.target = Target::Cartridge;
            return route;
        }
        if select == MdSelect::Host {
            return chips.route(route, req);
        }
        route.target = Target::Float;
        route
    }

    fn crossing_route(&self, _: Route, _: &CycleReq) -> bool {
        false
    }
    fn post(&mut self, _: CycleReq, _: Route) -> Option<Access> {
        None
    }
    fn crossing_posted(&self) -> bool {
        false
    }

    fn sample<E: ExpansionHooks>(
        &mut self,
        chips: &mut Chips,
        hooks: impl Hooks,
        route: Route,
        req: &CycleReq,
        at: u64,
    ) -> Option<(u16, u16)> {
        chips.sample(hooks, route, req, at)
    }
    /// A write the slot takes before any other unit. `true` ends the cycle.
    fn claim_apply(
        &mut self,
        _: &mut Chips,
        _: impl Hooks,
        _: Route,
        _: &CycleReq,
        _: u64,
    ) -> bool {
        false
    }
    fn apply<E: ExpansionHooks>(
        &mut self,
        chips: &mut Chips,
        hooks: impl Hooks,
        route: Route,
        req: &CycleReq,
        at: u64,
    ) {
        chips.apply(hooks, route, req, at);
    }
    fn response(&self, _: Route, req: &CycleReq, at: u64) -> Option<Response> {
        (req.master == DMA)
            .then(|| Chips::extra_response(req, at))
            .flatten()
    }
    fn adapter_effect<E: ExpansionHooks>(
        &self,
        _: Route,
        _: &CycleReq,
        _: u16,
    ) -> Option<top_bus::AdapterObservation> {
        None
    }

    fn md_wait<X: crate::Exec>(&mut self, _: &mut Chips, _: u64, _: &mut crate::Execution<'_, X>) {}
    fn before_slot_write<X: crate::Exec>(
        &mut self,
        _: &mut Chips,
        _: Route,
        _: u64,
        _: &mut crate::Execution<'_, X>,
    ) {
    }
    fn window_end(&self) -> u64 {
        u64::MAX
    }
    /// The next edge at which the slot releases a waiting master.
    fn ready_edge(&self) -> u64 {
        u64::MAX
    }
    fn release_ready(&mut self, _: &mut DeviceEdges<'_, 3>) {}
    fn system_reset_level<E: ExpansionHooks>(
        &mut self,
        _: &mut Chips,
        button: bool,
        _: u64,
    ) -> Option<bool> {
        Some(button)
    }

    fn before_samples(&mut self, chips: &mut Chips, hooks: impl Hooks, at: u64) {
        chips.before_board_samples::<_, false>(hooks, at);
    }
    fn advance(&mut self, chips: &mut Chips, hooks: impl Hooks, to: u64) {
        chips.advance_board::<_, false>(hooks, to);
    }
    fn render_tail(&mut self, chips: &mut Chips, hooks: impl Hooks, to: u64) {
        chips.render_tail::<_, false>(hooks, to);
    }
}

/// The console's own slot with a cartridge in it, or empty.
pub struct ConsoleSlot;
impl SlotHooks for ConsoleSlot {}

/// The expansion edge. The defaults are an open connector.
pub(super) trait ExpansionHooks {
    const PRESENT: bool = false;
    /// The execution split of this window. An open connector restricts
    /// nothing.
    const PLAY: bool = true;
    /// The board samples report `LaserDisc` line zero.
    const LASERDISC: bool = false;

    fn boot(&self) -> Option<Boot> {
        None
    }
    fn selects(&self, _: Route, _: &CycleReq) -> bool {
        false
    }
    fn boot_rom_route(&self, _: Route, _: &CycleReq) -> bool {
        false
    }
    fn target(_: MdSelect, _: &CycleReq) -> Target {
        unreachable!("no unit on the expansion edge")
    }
    fn boot_rom_word(&self, _: u32) -> u16 {
        unreachable!("no unit on the expansion edge")
    }
    fn play_rom(&self) -> Option<(Arc<[u8]>, u32)> {
        None
    }
    fn linear_rom(&self, _: u32) -> Option<top_cart::LinearRom<'_>> {
        None
    }
    fn word_ram_ready(&self, _: u32) -> bool {
        false
    }
    fn word_ram_access(&mut self, _: &CycleReq, _: u32) -> u32 {
        unreachable!("no unit on the expansion edge")
    }
    /// The beats of a VDP DMA that reads Word RAM here. `None` also when the
    /// storage or its owner can change inside this window.
    fn word_ram_beats(&self, _: u32) -> Option<WordRamBeats> {
        None
    }
    /// The word that the next of these beats returns.
    fn dma_latch(&mut self) -> &mut u16 {
        unreachable!("no unit on the expansion edge")
    }

    fn post(&mut self, _: CycleReq, _: u32, _: u64) -> Access {
        unreachable!("no unit on the expansion edge")
    }
    fn crossing_posted(&self) -> bool {
        false
    }
    fn sample(&mut self, _: &CycleReq, _: u64) -> Option<(u16, u16)> {
        None
    }
    fn apply(&mut self, _: &CycleReq, _: u64) {}
}

/// Nothing on the expansion edge.
pub struct NoExpansion;
impl ExpansionHooks for NoExpansion {}

/// The hooks' sink with the `LaserDisc` line-zero stamp.
// Keep the window's concrete sink type all the way through grouped dots.
// Line zero is observed even in a headless run without an output arena.
#[derive(Clone, Copy)]
struct LdHooks<H>(H, Option<u64>);
impl<H: Hooks> Hooks for LdHooks<H> {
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

/// One console window with what the two edges lend to it.
pub(super) struct Attached<'a, SW, EW> {
    pub chips: &'a mut Chips,
    pub slot: SW,
    pub expansion: EW,
}

impl<SW, EW> MdExt for Attached<'_, SW, EW> {}

impl<SW: SlotHooks, EW: ExpansionHooks> Attached<'_, SW, EW> {
    /// Play for the whole window. An edge without a unit does not restrict it.
    const PLAY: bool = SW::PLAY && EW::PLAY;

    /// The expansion unit answers this cycle through its crossing. A route
    /// translated by an adapter can carry an address of the expansion window
    /// without selecting it.
    fn expansion_selects(&self, route: Route, req: &CycleReq) -> bool {
        EW::PRESENT
            && (!SW::ACTIVE || route.target == Target::Float)
            && !self
                .slot
                .floats_expansion(self.chips, route, req, self.expansion.boot())
            && self.expansion.selects(route, req)
    }

    /// The expansion unit's boot ROM answers this cycle.
    fn boot_rom_answers(&self, route: Route, req: &CycleReq) -> bool {
        EW::PRESENT
            && (!SW::ACTIVE
                || route.target == Target::Float
                || (Self::PLAY && !self.slot.bars_boot_rom() && route.target == Target::Cartridge))
            && self.expansion.boot_rom_route(route, req)
    }

    /// Tell the host that the 68000 read the 32X identification with no
    /// adapter attached. Nothing answers there, so the read still floats.
    fn note_x32_search(&mut self, route: Route, req: &CycleReq) {
        if matches!(route.address, 0xa1_30ec..=0xa1_30ef)
            && req.master == super::MAIN
            && !req.kind.is_write()
            && let Some(out) = &mut self.chips.av.output
        {
            out.x32_sought = true;
        }
    }

    /// The slot, and not the expansion unit, supplies the linear ROM here.
    fn slot_supplies_rom(&self, address: u32) -> bool {
        self.expansion
            .boot()
            .is_none_or(|boot| self.slot.supplies_rom(boot, address))
    }
}

// `irq_sources`, `observe_open_main` and `observe_sound_denial` keep the
// defaults of the trait: with a unit attached, no window has ever reported
// them. Forwarding them would change what an observer sees.
impl<SW: SlotHooks, EW: ExpansionHooks> Devices<3> for Attached<'_, SW, EW> {
    // Console.
    const OWN_MASTER: Option<u8> = Some(DMA);
    // `md_wait` of the adapter needs each edge of a hold.
    const DMA_BURSTS: bool = Self::PLAY && EW::PRESENT && !SW::ACTIVE;
    const RESET_SOURCE_IS_BOARD_ONLY: bool = true;
    const RECEIVERS: [Receiver; 3] = RECEIVERS;
    const HOST_RESET_EXTRAS: bool = false;
    fn take_dma(&mut self) -> Dma {
        core::mem::replace(&mut self.chips.console.timing.dma, Dma::POWER_ON)
    }
    fn put_dma(&mut self, dma: Dma) {
        self.chips.console.timing.dma = dma;
    }
    fn stopped(&self) -> bool {
        self.chips.stopped()
    }
    fn observation(&mut self, at: u64) -> Option<Event> {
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
    fn cache_device_deadline(&self) -> bool {
        self.chips.cache_device_deadline()
    }
    fn fifo_wait(&self, route: Route, req: &CycleReq) -> bool {
        self.chips.fifo_wait(route, req)
    }
    fn interrupts(&self) -> &[InterruptLine; 2] {
        self.chips.interrupts()
    }
    fn sound_reset(&mut self, hooks: impl Hooks, at: u64) {
        self.chips.sound_reset(hooks, at);
    }
    fn play_dma_request(&self) -> bool {
        EW::PLAY && self.chips.play_dma_request()
    }

    fn cd_boot(&self) -> Option<Boot> {
        self.expansion.boot()
    }

    fn cd_crossing(&self, route: Route, req: &CycleReq) -> bool {
        self.expansion_selects(route, req)
    }

    // Slot.
    const SNOOPS_MAIN_WRITES: bool = SW::RAW_STROBES;
    /// Only a unit on the cartridge edge alone defers its tail. With an
    /// expansion unit the window ends settled.
    const DEFER_TAIL: bool = SW::ACTIVE && !SW::PLAY && !EW::PRESENT;
    fn debug_sram_gate(&self) -> (bool, bool) {
        self.chips.debug_sram_gate()
    }
    fn selects_cartridge_save(&self, address: u32, req: &CycleReq) -> bool {
        self.chips.selects_cartridge_save(address, req)
    }
    fn snoop_main_write<H: Hooks>(&mut self, hooks: H, route: Route, req: &CycleReq, at: u64) {
        self.slot.claim_apply(self.chips, hooks, route, req, at);
    }
    fn adapter_effect(
        &self,
        route: Route,
        req: &CycleReq,
        bank: u16,
    ) -> Option<top_bus::AdapterObservation> {
        self.slot.adapter_effect::<EW>(route, req, bank)
    }
    fn md_wait<X: crate::Exec>(&mut self, at: u64, exec: &mut crate::Execution<'_, X>) {
        self.slot.md_wait(self.chips, at, exec);
    }
    fn before_slot_write<X: crate::Exec>(
        &mut self,
        route: Route,
        at: u64,
        exec: &mut crate::Execution<'_, X>,
    ) {
        self.slot.before_slot_write(self.chips, route, at, exec);
    }
    fn advance_tail(&mut self, hooks: impl Hooks, to: u64) {
        if SW::ACTIVE && !EW::PRESENT {
            // Raster deadlines are read by the adapter prefix, so keep that
            // cursor canonical. Audio is caught up in spans at its consumers.
            self.slot.render_tail(self.chips, hooks, to);
        } else {
            self.advance(hooks, to);
        }
    }

    // Expansion.
    const HAS_CD_WORD_RAM: bool = EW::PRESENT && EW::PLAY && !SW::RAW_STROBES;
    fn play_word_ram_ready(&self, address: u32) -> bool {
        self.expansion.word_ram_ready(address)
    }
    fn play_word_ram_access(&mut self, req: &CycleReq, address: u32) -> u32 {
        self.expansion.word_ram_access(req, address)
    }

    // Merged.
    const LIVE_CROSSINGS: bool = true;
    const PLAY_CENSUS: bool = Self::PLAY;

    fn play_rom(&self) -> Option<(Arc<[u8]>, u32)> {
        if SW::RAW_STROBES || !EW::PLAY {
            None
        } else if self.slot_supplies_rom(0) {
            self.chips.play_rom()
        } else {
            self.expansion.play_rom()
        }
    }
    fn linear_rom(&self, route: Route) -> Option<top_cart::LinearRom<'_>> {
        if SW::RAW_STROBES || !Self::PLAY || route.target == Target::Svp {
            None
        } else if self.slot_supplies_rom(route.address) {
            self.chips.linear_rom(route)
        } else {
            self.expansion.linear_rom(route.address)
        }
    }
    fn inline_cart(&self, route: Route, req: &CycleReq) -> bool {
        Self::PLAY
            && !SW::RAW_STROBES
            && if self.slot_supplies_rom(route.address) {
                self.chips.inline_cart(route, req)
            } else {
                self.expansion.boot_rom_route(route, req) && !req.kind.is_write()
            }
    }
    fn local_decode(&self, fixture_rom: bool) -> LocalDecode {
        if SW::RAW_STROBES || !EW::PLAY {
            return LocalDecode::default();
        }
        LocalDecode::expansion(
            self.expansion.boot(),
            self.slot.decode::<EW>(),
            Self::PLAY,
            || self.chips.local_decode(fixture_rom),
        )
    }
    fn play_closed_cycle(&self, route: Route, req: &CycleReq) -> bool {
        EW::PLAY
            && !SW::RAW_STROBES
            && (!SW::ACTIVE || route.target != Target::Cartridge)
            && (!EW::PRESENT || !self.crossing_route(route, req))
            && self.chips.play_closed_cycle(route, req)
    }

    fn cart_origins(&self, req: &CycleReq, logical: u32) -> [top_bus::observe::MdCartByte; 2] {
        // Mode 1 keeps the SVP board's own ROM and shared DRAM decoder.
        if !SW::ACTIVE && self.cd_boot().is_some() && self.chips.slot.svp.is_none() {
            return self
                .chips
                .slot
                .cart
                .native()
                .map_or([top_bus::observe::MdCartByte::Unknown; 2], |cart| {
                    cart.debug_cd_origins(req)
                });
        }
        let mut lanes = self.chips.cart_origins(req, logical);
        if req.master == super::MAIN
            && req.addr & 1 == 0
            && self
                .slot
                .decode::<EW>()
                .is_some_and(|(map, _)| map.native_wide_ssf_sram_window(logical & 0xff_ffff))
        {
            lanes[0] = top_bus::observe::MdCartByte::Unbacked;
        }
        lanes
    }
    fn adapter_origins(&self, req: &CycleReq) -> Option<[top_bus::observe::MdCartByte; 2]> {
        let lanes = self.slot.adapter_origins(req)?;
        Some(if EW::PRESENT {
            lanes.map(crate::S32xCd::adapter_byte)
        } else {
            lanes
        })
    }

    fn route(&self, route: Route, req: &CycleReq) -> Route {
        let mut route = route.expansion_bus(req);
        let boot = self.expansion.boot();
        if let Some(claimed) = self.slot.claim_route(self.chips, route, req, boot) {
            return claimed;
        }
        let select = route.expansion_select(req, boot, self.slot.decode::<EW>());
        if matches!(select, MdSelect::CdPort | MdSelect::CdBios) {
            // Only the primary boot ROM can use MD's linear ROM path.
            route.target = if self.slot.bars_boot_rom() {
                Target::Float
            } else {
                EW::target(select, req)
            };
            return route;
        }
        self.slot.refine(self.chips, route, req, select)
    }

    fn crossing_route(&self, route: Route, req: &CycleReq) -> bool {
        self.expansion_selects(route, req) || self.slot.crossing_route(route, req)
    }
    fn post_adapter(&mut self, req: CycleReq, route: Route) -> Option<Access> {
        self.slot.post(req, route)
    }
    fn post_adapter_at(&mut self, req: CycleReq, route: Route, at: u64) -> Option<Access> {
        if self.expansion_selects(route, &req) {
            return Some(self.expansion.post(req, route.address, at));
        }
        self.slot.post(req, route)
    }
    fn crossing_posted(&self) -> bool {
        self.slot.crossing_posted() || self.expansion.crossing_posted()
    }
    fn window_end(&self) -> u64 {
        self.slot.window_end()
    }

    /// A read asks the expansion unit first. The slot can hold its window
    /// undriven, or drive the bus together with it.
    fn sample(
        &mut self,
        hooks: impl Hooks,
        route: Route,
        req: &CycleReq,
        at: u64,
    ) -> Option<(u16, u16)> {
        if self
            .slot
            .floats_expansion(self.chips, route, req, self.expansion.boot())
        {
            return None;
        }
        if !req.kind.is_write() {
            if self.expansion_selects(route, req) {
                let sample = self.expansion.sample(req, at);
                return self.slot.contend(self.chips, req, sample);
            }
            if self.boot_rom_answers(route, req) {
                let word = self.expansion.boot_rom_word(route.address);
                return self.slot.contend(self.chips, req, Some((word, u16::MAX)));
            }
        }
        if EW::PRESENT && !SW::ACTIVE {
            self.note_x32_search(route, req);
        }
        self.slot.sample::<EW>(self.chips, hooks, route, req, at)
    }
    /// A write asks the slot first: a unit that sees every strobe takes its
    /// own cycles before the expansion unit does.
    fn apply<H: Hooks>(&mut self, hooks: H, route: Route, req: &CycleReq, at: u64) {
        if self.slot.claim_apply(self.chips, hooks, route, req, at) {
            return;
        }
        if self.expansion_selects(route, req) {
            self.expansion.apply(req, at);
        } else if !self.boot_rom_answers(route, req) {
            self.slot.apply::<EW>(self.chips, hooks, route, req, at);
        }
    }
    fn response(&self, route: Route, req: &CycleReq, at: u64) -> Option<Response> {
        self.slot.response(route, req, at)
    }

    fn next_change(&self, view: DeviceView<'_, 3>, at: u64, deferred: bool) -> u64 {
        self.chips
            .next_change(view, at, deferred)
            .min(self.slot.ready_edge())
    }
    #[cfg(feature = "x32-bench")]
    fn next_change_with_queries(
        &self,
        view: DeviceView<'_, 3>,
        at: u64,
        deferred: bool,
        queries: impl top_bus::diagnostic::Queries,
    ) -> u64 {
        // The recorded query counts of a console with only an expansion unit
        // do not look inside the chip block.
        let value = if SW::ACTIVE {
            self.chips
                .next_change_with_queries(view, at, deferred, queries)
                .min(self.slot.ready_edge())
        } else {
            self.next_change(view, at, deferred)
        };
        queries.scalar("adapter.next_change", value)
    }
    fn semantic_deadline(&self, view: DeviceView<'_, 3>, at: u64) -> u64 {
        self.chips
            .semantic_deadline(view, at)
            .min(self.slot.ready_edge())
    }
    fn advance_private(&mut self, hooks: impl Hooks, view: DeviceView<'_, 3>, before: u64) -> u64 {
        self.chips.advance_private(hooks, view, before)
    }
    fn before_samples(&mut self, hooks: impl Hooks, at: u64) {
        if EW::LASERDISC {
            self.slot
                .before_samples(self.chips, LdHooks(hooks, None), at);
        } else {
            self.slot.before_samples(self.chips, hooks, at);
        }
    }
    fn change<H: Hooks>(&mut self, hooks: H, edges: &mut DeviceEdges<'_, 3>) {
        if Self::DMA_BURSTS {
            let unit = &mut self.expansion;
            if EW::LASERDISC {
                self.chips.change_with(LdHooks(hooks, None), edges, unit);
            } else {
                self.chips.change_with(hooks, edges, unit);
            }
        } else if EW::LASERDISC {
            self.chips.change(LdHooks(hooks, None), edges);
        } else {
            self.chips.change(hooks, edges);
        }
        self.slot.release_ready(edges);
    }
    fn advance(&mut self, hooks: impl Hooks, to: u64) {
        if SW::ACTIVE && SW::PLAY && !EW::PRESENT {
            // The cooperative tail queues the outstanding PWM samples before
            // advancing the mixer to this cut.
            self.slot.render_tail(self.chips, hooks, to);
        } else if EW::LASERDISC {
            self.slot.advance(self.chips, LdHooks(hooks, None), to);
        } else {
            // Stage FM/PSG through each forced expansion edge before the unit
            // changes a held sample. PWM waits until the adapter tail arrives.
            self.slot.advance(self.chips, hooks, to);
        }
    }
    fn host_input(&mut self, hooks: impl Hooks, input: HostInput, at: u64) -> bool {
        self.chips.host_input(hooks, input, at)
    }
    fn host_reset(&mut self, at: u64) {
        self.chips.host_reset(at);
    }
    fn system_reset_level(&mut self, button: bool, at: u64) -> Option<bool> {
        self.slot.system_reset_level::<EW>(self.chips, button, at)
    }
}
