// SPDX-License-Identifier: MPL-2.0
//! Local cycles under the closed-window contract; generic port is the oracle.
use super::super::{
    BoardState, CycleKind, CycleReq, Devices, GrantClass, LocalDecode, M, MAIN, NEVER, RecordPhase,
    SOUND, Transaction, Z, effects,
};
use crate::md::Refresh;
use crate::md::decode::{Route, Target};
use crate::md::scheduler::Arbiter;
use alloc::sync::Arc;
use top_bus::{Cycle, CycleStatus, SampleAt, Size, Timing};

#[cfg(test)]
extern crate std;
#[cfg(test)]
std::thread_local! { static MUTANT: core::cell::Cell<u8> = const { core::cell::Cell::new(0) }; }
#[cfg(test)]
pub(super) fn set_mutant(id: u8) {
    MUTANT.set(id);
}
#[cfg(test)]
std::thread_local! { static COVERAGE: core::cell::Cell<u64> = const { core::cell::Cell::new(0) }; }
#[cfg(test)]
pub(super) fn coverage(reset: bool) -> u64 {
    let old = COVERAGE.get();
    if reset {
        COVERAGE.set(0);
    }
    old
}
fn hit(id: u8) {
    let _ = id;
    #[cfg(test)]
    COVERAGE.set(COVERAGE.get() | (1 << id));
}
fn corrupted(id: u8) -> bool {
    #[cfg(test)]
    {
        MUTANT.get() == id
    }
    #[cfg(not(test))]
    {
        let _ = id;
        false
    }
}

fn request_hits(req: &CycleReq, route: Route) {
    match route.target {
        Target::Cartridge => hit(u8::from(req.kind == CycleKind::Fetch)),
        Target::WorkRam => hit(if req.kind.is_write() { 6 } else { 5 }),
        Target::SoundRam => hit(match req.kind {
            CycleKind::Fetch => {
                if ((req.request.edge + 2 * Z) % M) == 0 {
                    12
                } else {
                    11
                }
            }
            CycleKind::Write => 14,
            _ => 13,
        }),
        _ => {}
    }
    hit(match req.size {
        Size::Word => 2,
        _ => {
            if req.addr & 1 == 0 {
                3
            } else {
                4
            }
        }
    });
}

pub(super) struct Facts {
    rom: Arc<[u8]>,
    mask: u32,
    decode: LocalDecode,
    boot: bool,
    refresh: Option<Boundary>,
    work_refresh: bool,
    pub lookahead: u64,
    pub declined: u8,
    pub undo: super::ahead::Undo,
    #[cfg(any(test, feature = "calendar-verify"))]
    pub effect_horizon: u64,
}
struct Boundary {
    next: u64,
    period: u64,
    wait: u64,
}
impl Boundary {
    fn new(r: Refresh, at: u64) -> Self {
        let period = u64::from(r.period);
        let phase = u64::from(r.phase);
        let origin = at % period;
        let offset = if origin <= phase {
            phase - origin
        } else {
            period - (origin - phase)
        };
        Self {
            next: at.saturating_add(offset),
            period,
            wait: u64::from(r.wait) * M,
        }
    }
    #[allow(clippy::inline_always)] // A cartridge fetch checks refresh inside the bus kernel.
    #[inline(always)]
    fn extra(&mut self, at: u64, length: u64) -> u64 {
        while self.next < at {
            self.next = self.next.saturating_add(self.period);
        }
        if self.next - at < length {
            hit(7);
            self.wait
        } else {
            hit(8);
            0
        }
    }
}
#[derive(Clone, Copy)]
pub(super) struct Cut {
    pub at: u64,
    pub bound: u64,
    pub peer: u64,
}
fn local_class(route: Route, req: &CycleReq) -> GrantClass {
    // The SVP route names the physical reservation. Only a backed ROM
    // read can reach this kernel, with the same effect as effect_entry.
    let target = match route.target {
        Target::Svp => Target::Cartridge,
        target => target,
    };
    GrantClass {
        entry: effects::entry(target, req.master, req.kind, true),
        covered: true,
    }
}
impl Facts {
    pub fn new<const N: usize>(
        board: &BoardState<N>,
        rom: Option<(Arc<[u8]>, u32)>,
        decode: LocalDecode,
        lookahead: u64,
        at: u64,
    ) -> Self {
        let (rom, mask) = rom.unwrap_or_else(|| (Arc::clone(&board.fixture_rom), u32::MAX));
        // The native SVP drives its own unmirrored window. Keep this
        // override private to the kernel so adapter translations still
        // see the cartridge's original device and patch exclusions.
        let (mask, decode) = if decode.svp_rom {
            let native = LocalDecode {
                enabled: true,
                svp_rom: true,
                rom_end: 0x20_0000,
                ..LocalDecode::default()
            };
            (u32::MAX, native)
        } else {
            (mask, decode)
        };
        Self {
            rom,
            mask,
            decode,
            boot: board.internal_boot(),
            refresh: board.config.external_refresh.map(|r| Boundary::new(r, at)),
            work_refresh: board.config.work_refresh.is_some(),
            lookahead,
            declined: 0,
            undo: super::ahead::Undo::default(),
            #[cfg(any(test, feature = "calendar-verify"))]
            effect_horizon: lookahead,
        }
    }
    #[inline]
    pub fn route(&self, req: &CycleReq) -> Option<Route> {
        if !self.decode.enabled {
            return None;
        }
        match req.master {
            MAIN => self.local_route::<0>(req),
            SOUND => self.local_route::<1>(req),
            _ => None,
        }
    }
    #[inline]
    fn local_route<const SLOT: usize>(&self, req: &CycleReq) -> Option<Route> {
        local_route::<SLOT>(
            &self.rom,
            self.mask,
            self.decode,
            self.boot,
            self.work_refresh,
            req,
        )
    }
    #[inline]
    pub fn floor<const N: usize, const SLOT: usize>(
        &self,
        board: &BoardState<N>,
        peer: u64,
    ) -> u64 {
        let floor = super::lookahead_floor::<N, SLOT>(board, peer, self.lookahead);
        if SLOT == 1 && corrupted(6) {
            floor.saturating_sub(effects::MAIN_CONTROL_LEAD)
        } else {
            floor
        }
    }
    #[inline]
    fn ahead<const N: usize, const SLOT: usize>(
        &self,
        board: &BoardState<N>,
        req: &CycleReq,
        edge: u64,
        cut: Cut,
    ) -> bool {
        if edge < cut.bound {
            return true;
        }
        let floor = self.floor::<N, SLOT>(board, cut.peer);
        #[cfg(any(test, feature = "calendar-verify"))]
        assert_eq!(
            floor, self.effect_horizon,
            "kernel lookahead vs effect_horizon"
        );
        edge < floor
            && (SLOT == 0 || req.kind != CycleKind::Fetch || (edge % M != 0) != corrupted(5))
    }
    #[allow(clippy::inline_always)] // Keep the closed bus kernel inline with both Play runners linked.
    #[inline(always)]
    pub fn cycle<E: Devices<N>, const N: usize, const SLOT: usize>(
        &mut self,
        board: &mut BoardState<N>,
        req: &CycleReq,
        route: Option<Route>,
        cut: Cut,
        start_peer: Option<u64>,
        before_shared_grant: impl FnOnce(&BoardState<N>, u64),
    ) -> super::Access {
        let record = &mut board.state.transactions[SLOT];
        if record.granted(req.master, req.seq) {
            if let Some(cycle) = record.retire() {
                board.state.clear_route(SLOT);
                return super::Access::Done(cycle);
            }
            return super::Access::Granted(record.timing());
        }
        let Some(route) = route else {
            return self.post::<N, SLOT>(board, req, 0);
        };
        request_hits(req, route);
        let at = req.request.edge.max(cut.at);
        let ticks = if SLOT == 0 { M } else { Z };
        if at >= cut.bound
            || start_peer.is_some_and(|peer| peer <= at)
            || !on_grid(E::RECEIVERS[SLOT].clock, at)
            || board.state.reservations[SLOT]
                .end
                .is_none_or(|end| end > at)
        {
            hit(18);
            return self.post::<N, SLOT>(board, req, 1);
        }
        let clocks = u64::from(corrupted(1))
            + (if SLOT == 0 || req.kind == CycleKind::Fetch {
                4
            } else {
                3
            })
            + u64::from(req.extra_clocks);
        let wait = if !corrupted(2)
            && matches!(route.target, Target::Cartridge | Target::Svp)
            && let Some(refresh) = &mut self.refresh
        {
            refresh.extra(at, clocks * ticks)
        } else {
            0
        };
        let end = at.saturating_add((clocks + wait.div_ceil(ticks)) * ticks);
        if end == NEVER {
            return self.post::<N, SLOT>(board, req, 2);
        }
        let timing = Timing {
            grant: at,
            sample: if SLOT == 0 {
                SampleAt::None
            } else {
                SampleAt::At(end - ticks)
            },
            effect: Some(if SLOT == 1 && req.kind == CycleKind::Fetch {
                end - 2 * ticks
            } else {
                end
            }),
            end: Some(end),
        };
        if SLOT == 0 && route.target == Target::Svp {
            hit(24);
            before_shared_grant(board, at);
            board.state.svp_buses[0].reserve(req, Some(end));
        }
        board.state.reservations[SLOT] = Arbiter {
            owner: Some(req.master),
            end: Some(end + u64::from(corrupted(7))),
            rmw: false,
            held: false,
        };
        let edge = timing.effect.unwrap();
        if (SLOT == 0 || req.kind == CycleKind::Fetch)
            && self.ahead::<N, SLOT>(board, req, edge, cut)
        {
            hit(21);
            let data = self.complete::<N, SLOT>(board, req, route);
            if start_peer.is_none() {
                // Discovery has already ordered this Posted start. Retire the
                // same grant and retain the same idle class as the driver.
                board.state.transactions[SLOT] = Transaction::default();
                board.state.clear_route(SLOT);
                board.grant_classes[SLOT] = Some(local_class(route, req));
            }
            return super::Access::Done(Cycle {
                grant: at,
                sample: timing.sample,
                effect: edge,
                end,
                data,
                status: CycleStatus::Ok,
            });
        }
        hit(20);
        board.state.transactions[SLOT] = Transaction::posted(*req);
        assert!(board.state.transactions[SLOT].grant(
            u16::from(route.target as u8),
            timing,
            u32::try_from(clocks).unwrap()
        ));
        board.state.set_route(SLOT, route);
        board.grant_classes[SLOT] = Some(local_class(route, req));
        super::Access::Granted(timing)
    }
    /// Fast Main-68000 Word RAM completion for Mega CD Play slices.
    /// Declines (returns `None`) whenever the access cannot complete inline
    /// before `bound`/`lookahead` or when Word RAM is not Main-owned.
    #[inline]
    pub fn word_ram_cycle<E: Devices<N>, const N: usize>(
        &mut self,
        board: &mut BoardState<N>,
        extension: &mut E,
        req: &CycleReq,
        cut: Cut,
        start_peer: Option<u64>,
    ) -> Option<super::Access> {
        if self.boot
            || req.master != MAIN
            || matches!(
                req.kind,
                CycleKind::RmwRead
                    | CycleKind::RmwWrite
                    | CycleKind::Pin
                    | CycleKind::Iack
                    | CycleKind::IoRead
                    | CycleKind::IoWrite
            )
            || req.size == Size::Long
            || (req.size == Size::Word && req.addr & 1 != 0)
            || board.state.transactions[0].phase() != RecordPhase::Idle
        {
            return None;
        }
        let address = req.addr & 0xff_ffff;
        if !extension.play_word_ram_ready(address) {
            return None;
        }
        let at = req.request.edge.max(cut.at);
        if at >= cut.bound
            || start_peer.is_some_and(|peer| peer <= at)
            || !on_grid(E::RECEIVERS[0].clock, at)
            || board.state.reservations[0].end.is_none_or(|end| end > at)
        {
            return None;
        }
        let clocks = 4 + u64::from(req.extra_clocks);
        let wait = self.refresh.as_mut().map_or(0, |r| r.extra(at, clocks * M));
        let end = at.saturating_add((clocks + wait.div_ceil(M)) * M);
        if end == NEVER || !self.ahead::<N, 0>(board, req, end, cut) {
            return None;
        }
        board.state.reservations[0] = Arbiter {
            owner: Some(req.master),
            end: Some(end),
            rmw: false,
            held: false,
        };
        let data = extension.play_word_ram_access(req, address);
        #[cfg(test)]
        crate::x32cd::differential::bus("main", end, req, data);
        if req.kind == CycleKind::Fetch {
            let [lo, hi, ..] = data.to_le_bytes();
            board.state.residue = u16::from_le_bytes([lo, hi]);
        }
        if start_peer.is_none() {
            board.state.transactions[0] = Transaction::default();
            board.state.clear_route(0);
        }
        Some(super::Access::Done(Cycle {
            grant: at,
            sample: SampleAt::None,
            effect: end,
            end,
            data,
            status: CycleStatus::Ok,
        }))
    }

    #[inline]
    fn post<const N: usize, const SLOT: usize>(
        &mut self,
        board: &mut BoardState<N>,
        req: &CycleReq,
        cause: u8,
    ) -> super::Access {
        self.declined = cause;
        if !corrupted(9) {
            board.state.transactions[SLOT] = Transaction::posted(*req);
        }
        super::Access::Posted
    }
    #[inline]
    fn complete<const N: usize, const SLOT: usize>(
        &mut self,
        board: &mut BoardState<N>,
        req: &CycleReq,
        route: Route,
    ) -> u32 {
        if SLOT == 1 {
            let index = req.addr as usize & 0x1fff;
            return if req.kind.is_write() {
                self.undo.note(index, board.sound.bytes()[index]);
                let ok = board.sound.set(index, req.data.to_le_bytes()[0]);
                debug_assert!(ok);
                0
            } else {
                u32::from(board.sound.bytes()[index])
            };
        }
        let a = route.address as usize;
        let data = if req.kind.is_write() {
            0
        } else {
            match route.target {
                Target::SoundRam => u32::from(board.sound.bytes()[a & 0x1fff]),
                Target::WorkRam | Target::Cartridge | Target::Svp => {
                    let (bytes, hi, lo) = if route.target == Target::WorkRam {
                        (
                            board.work.bytes(),
                            (a & 0xffff) & !1,
                            ((a & 0xffff) & !1) + 1,
                        )
                    } else {
                        (
                            self.rom.as_ref(),
                            ((route.address & !1) & self.mask) as usize,
                            (((route.address & !1) + 1) & self.mask) as usize,
                        )
                    };
                    if req.size == Size::Byte {
                        u32::from(bytes[if (a & 1 == 0) == corrupted(4) { lo } else { hi }])
                    } else {
                        u32::from(u16::from_be_bytes([bytes[hi], bytes[lo]]))
                    }
                }
                _ => unreachable!("kernel route"),
            }
        };
        if req.kind.is_write() {
            let ok = if route.target == Target::SoundRam {
                board.sound.set(a & 0x1fff, req.data.to_le_bytes()[0])
            } else if req.size == Size::Byte {
                board.work.set(
                    (a & 0xffff) ^ usize::from(corrupted(4)),
                    req.data.to_le_bytes()[0],
                )
            } else {
                board.work.set16(
                    a & 0xfffe,
                    u16::from_le_bytes([req.data.to_le_bytes()[0], req.data.to_le_bytes()[1]]),
                )
            };
            debug_assert!(ok);
        } else if req.master == MAIN && req.kind == CycleKind::Fetch {
            let [lo, hi, ..] = data.to_le_bytes();
            board.state.residue = u16::from_le_bytes([lo, hi]) ^ u16::from(corrupted(3));
        }
        data
    }
    #[allow(clippy::inline_always)] // Keep the closed bus kernel inline with both Play runners linked.
    #[inline(always)]
    pub fn finish<const N: usize, const SLOT: usize>(
        &mut self,
        board: &mut BoardState<N>,
        master: u8,
        seq: u32,
        cut: Cut,
        deadline: &mut u64,
    ) -> super::Finish {
        let record = &board.state.transactions[SLOT];
        if !record.granted(master, seq) || record.is_abandoned() {
            return super::Finish::Pending;
        }
        // Admission keeps only this CPU's unabandoned local record. Its grant
        // established coverage and reserved its private bus through end. No
        // admitted peer can touch that bus, and every external change fences
        // the slice, so holds_through/covered remain proved until retirement.
        if record.phase() != RecordPhase::Effected {
            let req = *record.req();
            let route = board.state.route(SLOT);
            let edge = record.timing().effect.unwrap();
            if !self.ahead::<N, SLOT>(board, &req, edge, cut) {
                hit(22);
                return super::Finish::Pending;
            }
            hit(if edge < cut.bound { 15 } else { 16 });
            let data = self.complete::<N, SLOT>(board, &req, route);
            assert!(board.state.transactions[SLOT].apply_effect(data, CycleStatus::Ok));
            *deadline = NEVER;
        }
        hit(23);
        let record = &mut board.state.transactions[SLOT];
        record.mark_sample_taken();
        let result = record.retire().unwrap();
        board.state.clear_route(SLOT);
        super::Finish::Done(result)
    }
}

/// A membership test needs no rounded timestamp. Keep the receiver's phase
/// (U-0059), including clocks whose first edge is later than this request.
fn on_grid(clock: top_time::ClockDef, at: u64) -> bool {
    let phase = clock.phase;
    let result = at >= phase && (at - phase) % clock.period.get() == 0;
    #[cfg(any(test, feature = "calendar-verify"))]
    assert_eq!(result, super::super::align_clock(clock, at) == at);
    result
}

#[test]
fn grid_membership_keeps_nonzero_receiver_phases() {
    for period in [1, 21, 45] {
        for phase in 0..period {
            let clock = top_time::ClockDef {
                period: core::num::NonZeroU64::new(period).unwrap(),
                phase,
                ..crate::md::RESETS[0].clock
            };
            for at in (0..=period * 3).chain((u64::MAX - 150)..u64::MAX) {
                assert_eq!(
                    on_grid(clock, at),
                    super::super::align_clock(clock, at) == at
                );
            }
        }
    }
}

#[inline]
fn local_route<const SLOT: usize>(
    rom: &[u8],
    mask: u32,
    decode: LocalDecode,
    boot: bool,
    work_refresh: bool,
    req: &CycleReq,
) -> Option<Route> {
    if matches!(
        req.kind,
        CycleKind::RmwRead
            | CycleKind::RmwWrite
            | CycleKind::Pin
            | CycleKind::Iack
            | CycleKind::IoRead
            | CycleKind::IoWrite
    ) {
        hit(19);
        return None;
    }
    if req.size == Size::Long
        || (req.master == SOUND && req.size != Size::Byte)
        || (req.size == Size::Word && req.addr & 1 != 0)
    {
        hit(19);
        return None;
    }
    let address = req.addr & 0xff_ffff;
    if let Some(offset) = decode.adapter_rom(req, boot) {
        let hi = offset & !1;
        if rom.get((hi & mask) as usize).is_some() && rom.get(((hi + 1) & mask) as usize).is_some()
        {
            return Some(Route {
                target: Target::Cartridge,
                address: offset,
                buses: 1,
            });
        }
    }
    let target = if SLOT == 1 {
        if req.addr > 0x3fff {
            return None;
        }
        Target::SoundRam
    } else if address >= 0xe0_0000 {
        Target::WorkRam
    } else if !req.kind.is_write() && decode.linear_address(address, boot) {
        if decode.svp_rom {
            Target::Svp
        } else {
            Target::Cartridge
        }
    } else {
        return None;
    };
    let route = Route {
        target,
        address,
        buses: 1 << SLOT,
    };
    if matches!(route.target, Target::Cartridge | Target::Svp) {
        let a = route.address & !1;
        if a & mask != a {
            hit(10);
        }
        if rom.get((a & mask) as usize).is_none() || rom.get(((a + 1) & mask) as usize).is_none() {
            hit(9);
            hit(19);
            return None;
        }
    }
    if route.target == Target::WorkRam && work_refresh {
        hit(19);
        return None;
    }
    Some(route)
}

#[cfg(test)]
#[test]
fn boot_first_local_rom_routes_agree_with_expansion_selects() {
    use crate::md::scheduler::ExpansionRoute;
    use crate::{
        mcd::Boot,
        x32::{
            decode::MdSelect,
            map::{CartridgeSlot, Map, Select},
        },
    };
    let rom = alloc::vec![0; 0x40_0000];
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
                let adapter = Some((&map, slot));
                let decode =
                    LocalDecode::expansion(Some(boot), adapter, true, LocalDecode::default);
                let mask = if boot == Boot::Disc {
                    0x1_ffff
                } else {
                    0x3f_ffff
                };
                for (address, size) in [
                    (0x6e, Size::Long), // High word in ROM, low word in the vector.
                    (0x6e, Size::Word),
                    (0x70, Size::Word),
                    (0x71, Size::Byte),
                    (0x72, Size::Word),
                    (0x74, Size::Word),
                    (0x1_fffe, Size::Long), // Low word in PRG RAM.
                    (0x2_0000, Size::Word),
                    (0x4_0070, Size::Word),
                    (0x20_0000, Size::Word),
                    (0x40_0070, Size::Word),
                    (0x60_0000, Size::Word),
                    (0x88_0070, Size::Word),
                    (0x90_0070, Size::Word),
                    (0xa1_2006, Size::Word),
                ] {
                    let req = CycleReq {
                        addr: address,
                        size,
                        kind: CycleKind::Fetch,
                        master: MAIN,
                        ..CycleReq::default()
                    };
                    let route = Route {
                        target: Target::Open,
                        address,
                        buses: 1,
                    };
                    let general = route.expansion_select(&req, Some(boot), adapter);
                    let offset = match (boot, general, size) {
                        (_, _, Size::Long) => None,
                        (Boot::Disc, MdSelect::CdBios, _) if address < 0x2_0000 => Some(address),
                        (_, MdSelect::X32(Select::Cartridge(offset)), _)
                            if address >= 0x88_0000 =>
                        {
                            Some(offset)
                        }
                        _ => None,
                    };
                    let expected = offset.map(|address| Route {
                        target: Target::Cartridge,
                        address,
                        buses: 1,
                    });
                    assert_eq!(
                        local_route::<0>(&rom, mask, decode, false, false, &req),
                        expected
                    );
                    assert_eq!(decode.route(&req, false), expected);
                    if boot.word_ram(address) {
                        assert_eq!(general, MdSelect::CdPort);
                        assert_eq!(expected, None);
                    }
                    let banked = CycleReq {
                        addr: 0x8000 | (address & 0x7fff),
                        master: SOUND,
                        size: Size::Byte,
                        ..req
                    };
                    let dma = CycleReq {
                        master: crate::MasterSlot::MdVdpDma as u8,
                        ..req
                    };
                    for external in [banked, dma] {
                        assert!(decode.route(&external, false).is_none());
                    }
                }
            }
        }
    }
}

pub(super) fn accepts_records<const N: usize>(
    board: &BoardState<N>,
    rom: Option<&(Arc<[u8]>, u32)>,
    decode: LocalDecode,
) -> bool {
    let (rom, mask) = rom.map_or((board.fixture_rom.as_ref(), u32::MAX), |(rom, mask)| {
        (rom.as_ref(), *mask)
    });
    (0..2).all(|i| {
        let record = &board.state.transactions[i];
        record.phase() == RecordPhase::Idle
            || if i == 0 {
                local_route::<0>(
                    rom,
                    mask,
                    decode,
                    board.internal_boot(),
                    board.config.work_refresh.is_some(),
                    record.req(),
                )
                .is_some()
            } else {
                local_route::<1>(
                    rom,
                    mask,
                    decode,
                    board.internal_boot(),
                    board.config.work_refresh.is_some(),
                    record.req(),
                )
                .is_some()
            }
    })
}
