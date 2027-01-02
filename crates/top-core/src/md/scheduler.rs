// SPDX-License-Identifier: MPL-2.0
//! Mega Drive bus scheduling.
//!
//! # Proved fast path for SVP ROM
//!
//! On the native board, an unobserved 68000 read or fetch of a complete,
//! unpatched SVP ROM word has the same lanes as `SlotContents::sample_svp`.
//! `Svp::host_effect` does nothing on that read. Use the existing cartridge
//! storage and residue rules (ADR-0008) for its effect only. The physical
//! route stays `Target::Svp`, so `Port::reserve` still blocks DSP fetches
//! through the end of the beat. DMA, which advances a latch, stays on the
//! device path. Stepping, observation or `md-play-reference` force that path.

#[cfg(feature = "serial-measurement")]
use crate::measurement::{Bound, Mark};
use crate::profile::{Hooks, Stage};
use top_bus::{
    Access, Apply, Bus, Class, Cycle, CycleKind, CycleReq, CycleStatus, Event, Finish, Limit,
    Master, ProbeEvent, Received, Receiver, Receiving, RecordPhase, Reservation, SampleAt, Size,
    SourceId, Stop, Timing, Transaction,
};
use top_bus::{Observer, observe as obs};
use top_state::{pod_enum, pod_struct};
use top_time::{DomainId, M68000_TICKS, Time, Timebase, Z80_TICKS};

#[cfg(test)]
use crate::exec::SchedulerPath;

use super::overclock::own_work;
use super::{
    BUSREQ, MAIN, MdExt, MdIsland, RESETS, Resource, ResourceTable, SOUND, TIMEBASE,
    board::{BoardState, HostInput, PinChange, resources},
    chips::DMA,
    decode::{Route, RouteExt, Target, byte_value},
    effects::{self, Access as AccessRule, Input, Object},
    rank,
};
use crate::{Exec, StopCause, exec::Execution};

const NEVER: u64 = u64::MAX;
const M: u64 = M68000_TICKS as u64;
const Z: u64 = Z80_TICKS as u64;
const CPUS: u8 = (1 << MAIN) | (1 << SOUND);

fn apply_bank_budget<const N: usize>(
    board: &mut BoardState<N>,
    main: &mut top_m68000::M68000,
    clocks: u32,
) {
    let record = &mut board.state.transactions[usize::from(MAIN)];
    assert!(
        !matches!(record.phase(), RecordPhase::Granted | RecordPhase::Effected),
        "bank handoff follows the committed main beat"
    );
    if board.state.mode[0] == Mode::Dormant {
        // STOP has no execution to delay; discard its bank debit.
        return;
    }
    main.delay_execution(clocks);
    if record.phase() == RecordPhase::Posted {
        // A start has no occupancy. Reissue it at the delayed CPU edge.
        *record = Transaction::default();
        board.state.clear_route(usize::from(MAIN));
        board.state.mode[usize::from(MAIN)] = Mode::Running;
    }
}

fn masters(mut mask: u8) -> impl Iterator<Item = usize> {
    core::iter::from_fn(move || {
        if mask == 0 {
            return None;
        }
        let i = mask.trailing_zeros() as usize;
        mask &= mask - 1;
        Some(i)
    })
}

const fn period(i: usize) -> u64 {
    if i == 0 { M } else { Z }
}

pub(super) const fn align(i: usize, edge: u64) -> u64 {
    align_period(period(i), edge)
}

const fn align_period(period: u64, edge: u64) -> u64 {
    edge.div_ceil(period).saturating_mul(period)
}

const fn align_clock(clock: top_time::ClockDef, edge: u64) -> u64 {
    let phase = clock.phase;
    // Keep the two common divisors constant even with a runtime clock.
    let relative = edge.saturating_sub(phase);
    phase.saturating_add(match clock.period.get() {
        M => align_period(M, relative),
        Z => align_period(Z, relative),
        other => align_period(other, relative),
    })
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u8)]
pub(super) enum Mode {
    Running,
    Waiting,
    Dormant,
}

pod_enum!(Mode: u8 { Running = 0, Waiting = 1, Dormant = 2 });

/// A time reservation survives retirement of the result. The TAS lock
/// survives the gap between the read and write reservations as well.
#[derive(Clone, Copy, Eq, PartialEq)]
pub(super) struct Arbiter {
    owner: Option<u8>,
    end: Option<u64>,
    rmw: bool,
    held: bool,
}

pod_struct!(Arbiter { 1 => owner: Option<u8>, 2 => end: Option<u64>, 3 => rmw: bool, 4 => held: bool });

impl Arbiter {
    pub const FREE: Self = Self {
        owner: None,
        end: Some(0),
        rmw: false,
        held: false,
    };

    #[cfg(test)]
    pub(super) const fn reserved_for_test(owner: u8, end: u64) -> Self {
        Self {
            owner: Some(owner),
            end: Some(end),
            ..Self::FREE
        }
    }

    pub(super) const fn release_edge(self) -> Option<u64> {
        self.end
    }

    pub(super) fn holds_open(self, master: u8) -> bool {
        self.owner == Some(master) && self.end.is_none()
    }

    pub(super) fn holds_through(self, master: u8, edge: u64) -> bool {
        self.owner == Some(master) && self.end.is_some_and(|end| end >= edge)
    }

    /// Whether a read-modify-write lock stands on this bus.
    pub(super) const fn rmw(self) -> bool {
        self.rmw
    }

    /// Whether `master` holds this bus beyond its reservations.
    pub(super) fn held_by(self, master: u8) -> bool {
        self.held && self.owner == Some(master)
    }

    pub fn valid(&self, masters: usize) -> bool {
        match self.owner {
            None => self.end == Some(0) && !self.rmw && !self.held,
            Some(master) => {
                usize::from(master) < masters
                    && (!self.rmw || master == MAIN)
                    && (!self.held || master > SOUND)
            }
        }
    }

    fn earliest(self, req: &CycleReq) -> u64 {
        if (self.rmw || self.held) && self.owner != Some(req.master) {
            NEVER
        } else {
            self.end.unwrap_or(NEVER)
        }
    }

    fn reserve(&mut self, req: &CycleReq, end: Option<u64>) {
        self.owner = Some(req.master);
        self.end = end;
        self.rmw = req.kind == CycleKind::RmwRead;
    }

    fn abandon(&mut self, master: u8, at: u64) -> u64 {
        if self.owner != Some(master) {
            return at;
        }
        self.rmw = false;
        self.held = false;
        if let Some(end) = self.end {
            return at.max(end);
        }
        // An open wait has no committed effect or end.
        self.end = Some(at);
        at
    }
}

/// The samples on the two sides of a directly driven interrupt edge.
#[derive(Clone, Copy)]
pub struct InterruptLine {
    drive: Time,
    before: Received,
    after: Received,
}

impl InterruptLine {
    pub(super) const LOW: Self = Self {
        drive: Time::md(0),
        before: Received {
            level: 0,
            since: 0,
            edge_id: 0,
        },
        after: Received {
            level: 0,
            since: 0,
            edge_id: 0,
        },
    };

    pub(super) fn from_receiver(line: &Receiving<0>, receiver: &Receiver) -> Self {
        debug_assert_eq!(receiver.filter, top_bus::Filter::Direct);
        Self {
            drive: line.changed_at,
            before: line.sample(&TIMEBASE, receiver, 0),
            after: line.sample(&TIMEBASE, receiver, NEVER),
        }
    }

    fn sample(self, at: u64) -> Received {
        if TIMEBASE.cmp(Time::md(at), self.drive).is_gt() {
            self.after
        } else {
            self.before
        }
    }

    fn changes_at(self, at: u64) -> bool {
        if self.drive.domain == DomainId::Md {
            self.drive.edge == at && self.before != self.after
        } else {
            self.sample(at) != self.sample(at.saturating_add(1))
        }
    }
}

/// After both MD drives, the selected receiver sees its after sample and
/// neither interrupt can clip this entry. Equality samples the old level.
fn settled_interrupt(lines: &[InterruptLine; 2], i: usize, at: u64) -> Option<Received> {
    let [ipl, int] = lines;
    if ipl.drive.domain == DomainId::Md
        && int.drive.domain == DomainId::Md
        && at > ipl.drive.edge.max(int.drive.edge)
    {
        Some(if i == usize::from(MAIN) { ipl } else { int }.after)
    } else {
        None
    }
}

fn general_interrupt(lines: &[InterruptLine; 2], i: usize, at: u64) -> (Received, bool) {
    let [ipl, int] = lines;
    let interrupt = if i == usize::from(MAIN) { ipl } else { int }.sample(at);
    (interrupt, ipl.changes_at(at) || int.changes_at(at))
}

/// Device-side hooks. A device publishes its next change before any batch
/// and may ready transactions or acquire/release ownership at that change.
///
/// Each hook has one class (ADR-0041, section 2.3). `attached::Attached`
/// implements the trait once for every console with a unit on an edge, and
/// follows this table. A new hook gets a row here first.
///
/// | Class | Hooks and constants |
/// |---|---|
/// | Console | `now`, `skip`, `run`, `take_dma`, `put_dma`, `interrupts`, `irq_sources`, `sound_reset`, `stopped`, `observation`, `observe_open_main`, `observe_sound_denial`, `cache_device_deadline`, `fifo_wait`, `extra_route`, `extra_response`, `play_dma_request`; `RECEIVERS`, `OWN_MASTER`, `HAS_CHANGES`, `HOST_RESET_EXTRAS`, `RESET_SOURCE_IS_BOARD_ONLY`, `FOREIGN_STORAGE`, `DMA_BURSTS` |
/// | Slot | `selects_cartridge_save`, `snoop_main_write`, `adapter_effect`, `md_wait`, `before_slot_write`, `advance_tail`, `pbc_peek`, `pbc_strobe`, `pbc_media`, `pbc_pause`; `SNOOPS_MAIN_WRITES`, `DEFER_TAIL` |
/// | Expansion | `play_word_ram_ready`, `play_word_ram_access`; `HAS_CD_WORD_RAM` |
/// | Merged | `linear_rom`, `play_rom`, `inline_cart`, `local_decode`, `advance_private`, `route`, `sample`, `apply`, `response`, `crossing_route`, `crossing_posted`, `post_adapter`, `post_adapter_at`, `window_end`, `next_change`, `next_change_with_queries`, `semantic_deadline`, `change`, `advance`, `before_samples`, `host_reset`, `system_reset_level`, `host_input`, `play_closed_cycle`; `LIVE_CROSSINGS`, `PLAY_CENSUS` |
///
/// `storage_backdoor` exists only in tests and has no class. Three entries
/// are one connector's, but the other edge can switch them off:
/// `DEFER_TAIL`, `HAS_CD_WORD_RAM` and, through the execution split of the
/// expansion edge, `play_dma_request`. With a unit attached, `irq_sources`,
/// `observe_open_main` and `observe_sound_denial` keep the defaults below.
pub(super) trait Devices<const N: usize>: MdExt {
    fn md_wait<X: Exec>(&mut self, _at: u64, _exec: &mut Execution<'_, X>) {}
    fn before_slot_write<X: Exec>(
        &mut self,
        _route: Route,
        _at: u64,
        _exec: &mut Execution<'_, X>,
    ) {
    }
    const RECEIVERS: [Receiver; N];
    const HAS_CHANGES: bool = true;
    const HOST_RESET_EXTRAS: bool = true;
    const OWN_MASTER: Option<u8> = None;
    const RESET_SOURCE_IS_BOARD_ONLY: bool = false;
    const FOREIGN_STORAGE: u16 = 0;
    const LIVE_CROSSINGS: bool = false;
    /// This composition opts into plain-MD closed windows and their census.
    const PLAY_CENSUS: bool = false;
    /// The chips may serve the source words of a VDP bus DMA inside one
    /// change edge ([`DeviceEdges::fence`]). An expansion that looks at the
    /// main bus at each edge of a hold leaves this off.
    const DMA_BURSTS: bool = false;
    /// Mega CD Play fast path for Main-owned Word RAM inside `md/play.rs`.
    const HAS_CD_WORD_RAM: bool = false;
    /// A mounted cartridge can observe Main writes to local RAM.
    const SNOOPS_MAIN_WRITES: bool = false;
    fn play_word_ram_ready(&self, _address: u32) -> bool {
        false
    }
    fn play_word_ram_access(&mut self, _req: &CycleReq, _address: u32) -> u32 {
        unreachable!()
    }
    fn play_rom(&self) -> Option<(alloc::sync::Arc<[u8]>, u32)> {
        None
    }
    fn play_dma_request(&self) -> bool {
        false
    }
    /// A fixed, uncontended device cycle whose effect the Play window may
    /// deliver through the generic change path. No mapping or bus-control
    /// write is certified here. The default keeps expansion boards generic.
    fn play_closed_cycle(&self, _route: Route, _req: &CycleReq) -> bool {
        false
    }
    fn adapter_effect(
        &self,
        _: Route,
        _: &CycleReq,
        _: u16,
    ) -> Option<top_bus::AdapterObservation> {
        None
    }

    fn observe_sound_denial(&mut self, _: &CycleReq, _: bool, _: u64) {}
    fn observe_open_main(&mut self, _: &BoardState<N>, _: u32, _: u64) {}

    fn post_adapter(&mut self, req: CycleReq, _route: Route) -> Option<Access> {
        self.post_crossing(req)
    }
    fn post_adapter_at(&mut self, req: CycleReq, route: Route, _at: u64) -> Option<Access> {
        self.post_adapter(req, route)
    }
    fn crossing_route(&self, _route: Route, _req: &CycleReq) -> bool {
        false
    }

    fn window_end(&self) -> u64 {
        u64::MAX
    }
    fn crossing_posted(&self) -> bool {
        false
    }

    fn take_dma(&mut self) -> super::chips::Dma {
        unreachable!("only the live adapter runs DMA through the full port")
    }
    fn put_dma(&mut self, _: super::chips::Dma) {
        unreachable!("only the live adapter runs DMA through the full port")
    }
    fn now(&self, master: usize) -> u64;
    fn skip(&mut self, master: usize, to: u64);
    /// A device master that accepts a reset through `Bus::abandon` must
    /// report its exit through `Bus::exit_reset` at the exit edge W
    /// (ADR-0007 §5, part 6). Nothing else clears the board's reset wait.
    fn run<B: Bus>(
        &mut self,
        master: usize,
        bus: &mut B,
        reset: top_bus::AsyncIn,
        limit: Limit,
    ) -> Stop;

    /// The next edge at which `change` must run. With `deferred` a device
    /// may name its next observable edge and catch up on what lies before
    /// it in `before_samples` and `advance`.
    fn next_change(&self, _view: DeviceView<'_, N>, _at: u64, _deferred: bool) -> u64 {
        NEVER
    }

    #[cfg(feature = "x32-bench")]
    fn next_change_with_queries(
        &self,
        view: DeviceView<'_, N>,
        at: u64,
        deferred: bool,
        queries: impl top_bus::diagnostic::Queries,
    ) -> u64 {
        queries.scalar("adapter.next_change", self.next_change(view, at, deferred))
    }

    /// Clock local work strictly before the next external action. Return
    /// its next edge. A CPU may run past it only if the port catches up
    /// before replacing any shared reservation.
    fn advance_private(
        &mut self,
        _: impl crate::profile::Hooks,
        _: DeviceView<'_, N>,
        _: u64,
    ) -> u64 {
        NEVER
    }

    /// Observation-independent bound on changes to the lines and waits.
    fn semantic_deadline(&self, view: DeviceView<'_, N>, at: u64) -> u64 {
        self.next_change(view, at, false)
    }

    /// The deadline depends only on the last change hook and open waits.
    /// Compositions with occupancy-dependent work may decline caching.
    fn cache_device_deadline(&self) -> bool {
        false
    }

    #[cfg(test)]
    fn storage_backdoor(&self, _route: Route, _req: &CycleReq) -> bool {
        false
    }

    fn before_samples(&mut self, _: impl crate::profile::Hooks, _at: u64) {}
    fn stopped(&self) -> bool {
        false
    }
    fn observation(&mut self, _at: u64) -> Option<Event> {
        None
    }
    /// Extra calls at edges with no observable change must leave the device unchanged.
    fn change<H: crate::profile::Hooks>(&mut self, _: H, _edges: &mut DeviceEdges<'_, N>) {}
    fn advance(&mut self, _: impl crate::profile::Hooks, _to: u64) {}
    /// Only an internal adapter borrow may carry quiet state past its tail.
    /// The outer composition must materialize it before returning a public cut.
    const DEFER_TAIL: bool = false;
    fn advance_tail(&mut self, hooks: impl crate::profile::Hooks, to: u64) {
        self.advance(hooks, to);
    }

    fn route(&self, route: Route, _req: &CycleReq) -> Route {
        route
    }
    /// Certify that these CPU ranges have the MD board's route and storage
    /// semantics throughout this run. A certified cartridge read must also
    /// satisfy `inline_cart` and use the linear or fixture ROM sampler.
    /// Extensions with mutable decode or their own storage hooks leave the
    /// corresponding ranges out. Extra masters always use `extra_route`.
    fn local_decode(&self, _fixture_rom: bool) -> LocalDecode {
        LocalDecode::default()
    }
    fn cd_boot(&self) -> Option<crate::mcd::Boot> {
        None
    }
    fn cd_crossing(&self, _route: Route, _req: &CycleReq) -> bool {
        false
    }
    fn cart_origins(&self, _req: &CycleReq, _logical: u32) -> [obs::MdCartByte; 2] {
        [obs::MdCartByte::Unknown; 2]
    }
    fn sh_origins(&self, req: &CycleReq) -> [obs::MdCartByte; 4] {
        let mut lanes = [obs::MdCartByte::Unbacked; 4];
        for i in 0..if req.size == Size::Long { 2 } else { 1 } {
            let beat = CycleReq {
                addr: (req.addr & 0x3f_ffff) + 2 * i,
                size: if req.size == Size::Long {
                    Size::Word
                } else {
                    req.size
                },
                ..*req
            };
            // The MD owns the save device. An SH access to either
            // beat's save lane leaves the entire transfer open (U-0262).
            if self.selects_cartridge_save(beat.addr, &beat) {
                return [obs::MdCartByte::Unbacked; 4];
            }
            let start = 2 * i as usize;
            lanes[start..start + 2].copy_from_slice(&self.cart_origins(&beat, beat.addr));
        }
        lanes
    }
    fn adapter_origins(&self, _req: &CycleReq) -> Option<[obs::MdCartByte; 2]> {
        None
    }
    fn debug_sram_gate(&self) -> (bool, bool) {
        (false, false)
    }
    fn selects_cartridge_save(&self, _address: u32, _req: &CycleReq) -> bool {
        false
    }

    fn sample(
        &mut self,
        _: impl crate::profile::Hooks,
        _route: Route,
        _req: &CycleReq,
        _at: u64,
    ) -> Option<(u16, u16)> {
        None
    }
    fn apply<H: crate::profile::Hooks>(&mut self, _: H, _route: Route, _req: &CycleReq, _at: u64) {}
    fn snoop_main_write<H: Hooks>(&mut self, _: H, _: Route, _: &CycleReq, _: u64) {}
    fn pbc_peek(&self, _target: Target) -> u8 {
        0xff
    }
    fn pbc_strobe<H: Hooks>(&mut self, _: H, _route: Route, _req: &CycleReq, _at: u64) {}
    fn pbc_media(&mut self) -> Option<&mut super::pbc::Pbc> {
        None
    }
    /// Stand-alone MD enabled pending EXT/HINT/VINT and Z80 INT, before IPL encoding.
    fn irq_sources(&self) -> u8 {
        0
    }

    /// IPL and INT, in CPU order. A sample on a drive edge sees the old value.
    fn interrupts(&self) -> &[InterruptLine; 2] {
        &[InterruptLine::LOW; 2]
    }
    fn pbc_pause(&self) -> Received {
        Received::default()
    }
    fn sound_reset(&mut self, _: impl crate::profile::Hooks, _at: u64) {}
    fn system_reset_level(&mut self, button: bool, _at: u64) -> Option<bool> {
        Some(button)
    }
    fn host_reset(&mut self, _at: u64) {}
    fn host_input(&mut self, _: impl Hooks, _input: HostInput, _at: u64) -> bool {
        false
    }
    fn extra_route(route: Route, _req: &CycleReq) -> Route {
        route
    }
    fn linear_rom(&self, _route: Route) -> Option<top_cart::LinearRom<'_>> {
        None
    }
    fn inline_cart(&self, _route: Route, req: &CycleReq) -> bool {
        !req.kind.is_write()
    }

    fn fifo_wait(&self, _route: Route, _req: &CycleReq) -> bool {
        false
    }

    fn extra_response(_req: &CycleReq, _grant: u64) -> Option<(Timing, u32, Option<u64>)> {
        None
    }

    fn response(
        &self,
        _route: Route,
        _req: &CycleReq,
        _grant: u64,
    ) -> Option<(Timing, u32, Option<u64>)> {
        None
    }
}

impl Devices<2> for () {
    fn local_decode(&self, fixture_rom: bool) -> LocalDecode {
        // This composition has no device route hook or cartridge mapper.
        LocalDecode {
            aperture: None,
            enabled: true,
            svp_rom: false,
            rom_before: if fixture_rom { 0x40_0000 } else { 0 },
            rom_after: 0x40_0000,
            rom_end: 0x40_0000,
        }
    }

    const RECEIVERS: [Receiver; 2] = RESETS;
    const HAS_CHANGES: bool = false;
    const RESET_SOURCE_IS_BOARD_ONLY: bool = true;
    fn now(&self, _: usize) -> u64 {
        unreachable!()
    }
    fn skip(&mut self, _: usize, _: u64) {
        unreachable!()
    }
    fn run<B: Bus>(&mut self, _: usize, _: &mut B, _: top_bus::AsyncIn, _: Limit) -> Stop {
        unreachable!()
    }
}

/// Local to one observed change. No phase or receipt enters the machine.
pub(super) struct SvpEdge {
    pub effects: [Option<obs::svp::Word>; 3],
    pub start: Option<u16>,
    pub retired: bool,
    pub handler: Option<u16>,
}

impl SvpEdge {
    fn deliver<X: Exec>(self, exec: &mut Execution<'_, X>, at: u64) {
        if !X::OBSERVED {
            return;
        }
        // Discovery may already have executed this edge. The scheduler
        // marked it provisional before change(), so a pending Insn at T
        // replays exclusively to T. Retirement commits at T and needs T+1.
        let Some(observer) = exec.exec.observer() else {
            return;
        };
        if X::Obs::PHYSICAL_EVIDENCE && observer.wants_physical_evidence() {
            if let Some(pc) = self.start {
                observer.md_origin(obs::MdOrigin::SvpStart { at, pc });
            }
            for word in self.effects.into_iter().flatten() {
                observer.md_origin(obs::MdOrigin::SvpWord { at, word });
            }
        }
        if !observer.wants_svp_probes() || !exec.matching() {
            return;
        }
        let master = super::SSP1601_MASTER;
        if let Some(pc) = self.start {
            exec.probe(&ProbeEvent::Insn {
                master,
                pc: u32::from(pc),
                at,
            });
        }
        if let Some(pc) = self.handler {
            // The DSP accepts the interrupt and enters the handler on
            // this same clock. Pair them for the step's acceptance time.
            exec.probe(&ProbeEvent::Accept {
                master,
                kind: top_bus::InputKind::Interrupt,
                at,
            });
            exec.probe_committed(
                &ProbeEvent::HandlerEntry {
                    master,
                    pc: u32::from(pc),
                    at,
                },
                Some(at),
            );
        } else if self.retired {
            exec.probe_committed(&ProbeEvent::InsnEnd { master, at }, Some(at));
        }
    }
}

/// Operations a device can perform at a scheduler change edge. The
/// transaction remains owned by its requesting master.
pub struct DeviceEdges<'a, const N: usize> {
    board: &'a mut BoardState<N>,
    at: u64,
    receivers: &'a [Receiver; N],
    own_master: Option<u8>,
    pub(super) exact: bool,
    /// The first edge at which the host or the cut can look at the board, or
    /// 0 when each beat of the DMA needs its own turn.
    pub(super) fence: u64,
    pub(super) svp: Option<SvpEdge>,
    #[cfg(test)]
    foreign: u16,
    #[cfg(test)]
    invalid_access: Option<Object>,
    updated: u8,
}

impl<const N: usize> DeviceEdges<'_, N> {
    #[must_use]
    pub const fn at(&self) -> u64 {
        self.at
    }

    #[cfg(test)]
    pub(super) fn main_free(&self) -> u64 {
        main_free(self.board)
    }

    #[cfg(test)]
    pub(super) fn busreq(&self) -> &top_bus::Receiving<0> {
        self.view().busreq
    }

    /// Master `i`'s open wait as a device change at this edge sees it. A
    /// wait granted at or after this edge does not exist for the change
    /// yet: changes at an instant precede its starts (ADR-0002 §3.2, E2).
    /// Under Play a CPU can run ahead of deferred dots and hold such a wait.
    pub(super) fn open_request(&self, i: usize) -> Option<OpenWait> {
        self.view().open_wait(i).filter(|wait| wait.grant < self.at)
    }

    #[must_use]
    pub fn view(&self) -> DeviceView<'_, N> {
        DeviceView::from_board(self.board)
    }

    #[cfg(test)]
    pub(super) fn foreign_work_word(&mut self, addr: u32, write: Option<u16>) -> Option<u16> {
        if self.foreign & Object::Work.bit() == 0 {
            self.invalid_access = Some(Object::Work);
            return None;
        }
        Some(self.board.foreign_work_word(addr, write))
    }

    #[cfg(test)]
    pub(super) fn drive_reset_for_test(&mut self, master: u8) {
        let i = usize::from(master);
        self.board.state.reset[i].drive(&TIMEBASE, &self.receivers[i], 1, Time::md(self.at));
        self.updated |= 1 << master;
    }

    /// Makes this device's independently clocked, dormant master runnable.
    pub fn wake(&mut self, master: u8) {
        if master > SOUND
            && self.own_master == Some(master)
            && let Some(mode) = self.board.state.mode.get_mut(usize::from(master))
            && *mode == Mode::Dormant
        {
            *mode = Mode::Running;
            self.updated |= 1 << master;
        }
    }

    /// Ready a granted waiter. All newly scheduled phases must follow this
    /// change. Each open arbiter retains ownership until its supplied end
    /// (the main-bus end can differ on a compound transfer).
    #[must_use]
    pub fn ready(
        &mut self,
        master: u8,
        effect: u64,
        end: u64,
        sample: SampleAt,
        main_end: u64,
    ) -> bool {
        let i = usize::from(master);
        if self.view().open_wait(i).is_none() {
            return false;
        }
        let route = self.board.state.route(i);
        let bridge = route.uses(Resource::Main) && route.uses(Resource::Sound);
        let record = &mut self.board.state.transactions[i];
        let clock = self.receivers[i].clock;
        if effect <= self.at
            || align_clock(clock, effect) != effect
            || align_clock(clock, end) != end
            || matches!(sample, SampleAt::At(edge) if align_clock(clock, edge) != edge)
            || end == NEVER
            || main_end < effect
            || main_end > end && !bridge
            || matches!(sample, SampleAt::At(edge) if edge <= self.at && record.timing().sample != sample && record.timing().sample != SampleAt::None)
            || !record.resolve_open(effect, end, sample)
        {
            return false;
        }
        if master == MAIN
            && matches!(
                self.board.state.route(i).target,
                Target::VdpData | Target::VdpStatus
            )
        {
            self.board.state.bank_resume = self
                .board
                .state
                .bank_resume
                .max(align(usize::from(SOUND), end));
        }
        if master == SOUND {
            self.board.state.bank_main_end = 0;
            self.board.state.bank_resume = 0;
        }
        self.updated |= 1 << master;
        if self.board.state.mode[i] == Mode::Waiting {
            self.board.state.open_ready[i] = Some(self.at);
        }
        for (bus, arbiter) in self.board.state.reservations.iter_mut().enumerate() {
            if arbiter.owner == Some(master) && arbiter.end.is_none() {
                arbiter.end = Some(if bus == 0 { main_end } else { end });
            }
        }
        true
    }

    pub(super) fn ready_crossing(&mut self, req: CycleReq, timing: Timing) {
        let local = &self.board.state.transactions[usize::from(req.master)];
        assert_eq!(*local.req(), req);
        assert_eq!(local.timing().grant, timing.grant);
        let end = timing.end.expect("outward readiness has an end");
        let main_end = if req.master == SOUND && self.board.state.bank_main_end != 0 {
            let (normal, _, _) = self::timing(
                self.board,
                self.board.state.route(usize::from(SOUND)),
                &req,
                local.timing().grant,
                Z,
            );
            self.board
                .state
                .bank_main_end
                .saturating_add(end.saturating_sub(normal.end.unwrap()))
                .max(timing.effect.unwrap())
        } else {
            end
        };
        assert!(self.ready(
            req.master,
            timing.effect.unwrap(),
            end,
            timing.sample,
            main_end
        ));
        // Serial 32X learns the PEN release only when the open beat resolves.
        if req.master == MAIN
            && crate::x32::video::storage(req.addr, false) == Some(crate::Storage::X32Cram)
            && end - timing.grant > u64::from(crate::x32::video::md_clocks(&req)) * M
        {
            self.board.state.bank_resume = self
                .board
                .state
                .bank_resume
                .max(align(usize::from(SOUND), end));
        }
    }

    /// The DMA request is an ownership transfer at a change edge. Wait
    /// for the current beat and TAS sequence. An admitted CPU-to-Z80
    /// cycle occupies the CPU's pins through its sound-bus reservation.
    #[must_use]
    pub fn hold_main(&mut self, master: u8) -> bool {
        if usize::from(master) >= N || master <= SOUND || self.at < main_free(self.board) {
            return false;
        }
        let main = &mut self.board.state.reservations[0];
        main.owner = Some(master);
        main.held = true;
        true
    }

    /// Record a beat of the holder that the device served by itself.
    pub(super) fn reserve_main(&mut self, master: u8, end: u64) {
        let main = &mut self.board.state.reservations[0];
        debug_assert!(main.held_by(master) && main.end.is_some_and(|old| old <= end));
        main.end = Some(end);
        main.rmw = false;
    }

    /// The board's route for a beat of this device.
    pub(super) fn route(&self, req: &CycleReq) -> Route {
        self.board.route(req)
    }

    pub(super) fn work_word(&self, address: u32) -> u16 {
        self.board.work_word(address)
    }

    /// End the hold. Any already granted source beat retains its end.
    #[must_use]
    pub fn release_main(&mut self, master: u8) -> bool {
        let main = &mut self.board.state.reservations[0];
        if !main.held || main.owner != Some(master) {
            return false;
        }
        main.held = false;
        self.board.state.bank_resume = self
            .board
            .state
            .bank_resume
            .max(align(usize::from(SOUND), self.at));
        true
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Occupancy {
    pub owner: Option<u8>,
    pub release: Option<u64>,
    pub tas_lock: bool,
    pub hold: bool,
}

#[derive(Clone, Copy)]
pub struct OpenWait {
    pub(super) route: Route,
    pub master: u8,
    pub kind: CycleKind,
    pub address: u32,
    pub size: top_bus::Size,
    pub data: u32,
    pub request: Time,
    pub fc: u8,
    pub refresh: Option<u16>,
    pub extra_clocks: u16,
    pub grant: u64,
}

/// A device can see reservations and open waits, independent of when a
/// closed result was applied or retired (ADR-0008 §8.1).
#[derive(Clone, Copy)]
pub struct DeviceView<'a, const N: usize> {
    state: &'a super::board::Scalars<N>,
    #[cfg(test)]
    busreq: &'a top_bus::Receiving<0>,
}

impl<'a, const N: usize> DeviceView<'a, N> {
    fn from_board(board: &'a BoardState<N>) -> Self {
        Self {
            state: &board.state,
            #[cfg(test)]
            busreq: &board.state.busreq,
        }
    }

    /// Reservations block through their end tick. An open wait or RMW
    /// lock cannot release until the next scheduler intervention.
    pub(super) fn svp_free_at(self, resource: top_svp::Resource) -> u64 {
        let i = match resource {
            top_svp::Resource::Rom | top_svp::Resource::RomOverlay => 0,
            top_svp::Resource::Dram => 1,
        };
        let reservation = self.state.svp_buses[i];
        if reservation.owner.is_none() {
            0
        } else if reservation.rmw {
            NEVER
        } else {
            reservation.end.map_or(NEVER, |end| end.saturating_add(1))
        }
    }

    #[must_use]
    pub fn occupancy(self, bus: Resource) -> Option<Occupancy> {
        let arbiter = self.state.reservations.get(bus as usize)?;
        Some(Occupancy {
            owner: arbiter.owner,
            release: arbiter.end,
            tas_lock: arbiter.rmw,
            hold: arbiter.held,
        })
    }

    #[must_use]
    pub fn open_wait(self, i: usize) -> Option<OpenWait> {
        let record = self.state.transactions.get(i)?;
        if record.phase() != RecordPhase::Granted {
            return None;
        }
        let timing = record.timing();
        timing.end.is_none().then(|| {
            let req = record.req();
            OpenWait {
                route: self.state.route(i),
                master: req.master,
                kind: req.kind,
                address: req.addr,
                size: req.size,
                data: req.data,
                request: req.request,
                fc: req.fc,
                refresh: req.refresh,
                extra_clocks: req.extra_clocks,
                grant: timing.grant,
            }
        })
    }

    // Deliberate test-only back door for ADR-0008 test 20b (M24/M25).
    #[cfg(test)]
    pub(super) fn closed_record(self, i: usize) -> &'a Transaction {
        &self.state.transactions[i]
    }

    /// The earliest grant of a CPU's open wait on the VDP data port.
    pub(super) fn open_vdp_wait_grant(self) -> Option<u64> {
        (0..2)
            .filter_map(|i| self.open_wait(i))
            .filter(|wait| wait.route.target == Target::VdpData)
            .map(|wait| wait.grant)
            .min()
    }

    pub(super) fn main_free(self) -> u64 {
        main_free_from(self.state.reservations)
    }
}

pub(super) fn main_free<const N: usize>(board: &BoardState<N>) -> u64 {
    DeviceView::from_board(board).main_free()
}

fn main_free_from([main, sound]: [Arbiter; 2]) -> u64 {
    if main.held || main.rmw {
        return NEVER;
    }
    let end = main.end.unwrap_or(NEVER);
    if sound.owner == Some(MAIN) {
        end.max(sound.end.unwrap_or(NEVER))
    } else {
        end
    }
}

fn ordinary_bank(route: Route, req: &CycleReq) -> bool {
    req.master == SOUND
        && req.addr >= 0x8000
        && route.uses(Resource::Main)
        && !matches!(
            route.target,
            Target::VdpData | Target::VdpStatus | Target::VdpCounter
        )
}

/// A posted bank byte retains BR across clock-grid rounding. The main
/// CPU's already committed TAS write can still close its lock.
// VDP targets retain ownership too; only ordinary memory gets the fixed timing.
fn bank_claim<const N: usize>(board: &BoardState<N>) -> bool {
    let r = &board.state.transactions[usize::from(SOUND)];
    r.phase() == RecordPhase::Posted
        && r.req().addr >= 0x8000
        && board.route(r.req()).uses(Resource::Main)
}

#[inline(always)]
#[allow(clippy::inline_always)] // Fold the master's fixed clock grid at the grant site.
fn earliest<const N: usize>(
    board: &BoardState<N>,
    req: &CycleReq,
    route: Route,
    floor: u64,
    clock: top_time::ClockDef,
) -> u64 {
    let mut edge = req.request.edge.max(floor);
    if req.master == SOUND && route.uses(Resource::Main) {
        edge = edge.max(board.state.bank_resume);
    }
    if req.master == MAIN
        && req.kind != CycleKind::RmwWrite
        && (route.uses(Resource::Main) || route.uses(Resource::Sound))
        && bank_claim(board)
    {
        return NEVER;
    }
    for (i, bus) in Resource::MD_BUSES.into_iter().enumerate() {
        let arbiter = board.state.reservations[i];
        // DMA ownership also stops the 68000 at its sound aperture,
        // whose admitted beats only reserve the sound bus.
        if route.uses(bus)
            || (N > 2
                && bus == Resource::Main
                && req.master == MAIN
                && arbiter.held
                && route.uses(Resource::Sound))
        {
            edge = edge.max(arbiter.earliest(req));
        }
    }
    align_clock(clock, edge)
}

/// I1 is a property of every physical reservation, including both
/// reservations of a bridged cycle (ADR-0008 §2.2).
fn reservation_valid(route: Route, timing: Timing, main_end: Option<u64>) -> bool {
    match timing.effect {
        Some(effect) if route.uses(Resource::Main) => main_end.is_some_and(|end| {
            effect <= end
                && timing
                    .end
                    .is_some_and(|outer| end <= outer || route.uses(Resource::Sound))
        }),
        None => main_end.is_none(),
        Some(_) => true,
    }
}

#[cfg(test)]
#[test]
fn compound_reservation_covers_its_effect_but_can_release_early() {
    let route = Route {
        target: Target::WorkRam,
        address: 0xff_0000,
        buses: Resource::Main.bit() | Resource::Sound.bit(),
    };
    let timing = Timing {
        grant: 0,
        effect: Some(135),
        end: Some(270),
        sample: SampleAt::At(225),
    };
    assert!(reservation_valid(route, timing, Some(168)));
    assert!(reservation_valid(route, timing, Some(135)));
    // The fixed bank budget may release main after the sound cycle when
    // the committed CPU beat incurred refresh. Ordinary single-bus cycles
    // retain the original outer-end invariant.
    assert!(reservation_valid(route, timing, Some(294)));
    assert!(!reservation_valid(
        Route {
            buses: Resource::Main.bit(),
            ..route
        },
        timing,
        Some(294)
    ));
    assert!(!reservation_valid(route, timing, Some(134)));
}

// ADR-0008 §8.1, D1: a device names only its own master in `wake`.
#[cfg(test)]
#[test]
fn wake_reaches_only_the_devices_own_master() {
    let receivers = [RESETS[0], RESETS[1], RESETS[0]];
    for (own_master, woken) in [(Some(2), true), (None, false), (Some(SOUND), false)] {
        let mut board = BoardState::new(
            super::Board::EARLY_NTSC,
            alloc::boxed::Box::default(),
            alloc::boxed::Box::default(),
            &receivers,
        );
        board.state.mode[2] = Mode::Dormant;
        let mut edges = DeviceEdges {
            board: &mut board,
            at: 0,
            receivers: &receivers,
            own_master,
            exact: false,
            fence: 0,
            svp: None,
            foreign: 0,
            invalid_access: None,
            updated: 0,
        };
        edges.wake(2);
        assert_eq!(edges.updated != 0, woken);
        assert_eq!(board.state.mode[2] == Mode::Running, woken);
    }
}

// ADR-0002 §3.2, E2: a device change at an instant precedes the starts
// at that instant, so it does not see a wait granted there. Under Play a
// change can run after a CPU that went ahead of it opened that wait.
#[cfg(test)]
#[test]
fn a_change_sees_an_open_wait_only_after_its_grant() {
    let receivers = [RESETS[0], RESETS[1], RESETS[0]];
    let mut board = BoardState::new(
        super::Board::EARLY_NTSC,
        alloc::boxed::Box::default(),
        alloc::boxed::Box::default(),
        &receivers,
    );
    let grant = 210;
    let req = CycleReq {
        master: MAIN,
        seq: 0,
        request: Time::md(grant),
        kind: CycleKind::Read,
        addr: 0x00c0_0000,
        size: top_bus::Size::Word,
        data: 0,
        fc: 5,
        refresh: None,
        extra_clocks: 0,
    };
    let route = board.route(&req);
    assert_eq!(route.target, Target::VdpData);
    let record = &mut board.state.transactions[0];
    *record = Transaction::posted(req);
    let open = Timing {
        grant,
        sample: SampleAt::None,
        effect: None,
        end: None,
    };
    assert!(record.grant(u16::from(route.target as u8), open, 4));
    board.state.set_route(0, route);
    for (at, seen) in [(grant - 1, false), (grant, false), (grant + 1, true)] {
        let edges = DeviceEdges {
            board: &mut board,
            at,
            receivers: &receivers,
            own_master: None,
            exact: false,
            fence: 0,
            svp: None,
            foreign: 0,
            invalid_access: None,
            updated: 0,
        };
        assert_eq!(edges.open_request(0).is_some(), seen, "at {at}");
        assert_eq!(edges.view().open_vdp_wait_grant(), Some(grant), "at {at}");
    }
}

#[cfg(test)]
#[test]
fn hold_waits_for_the_main_reservation_only() {
    let board_config = super::Board {
        external_refresh: None,
        ..super::Board::EARLY_NTSC
    };
    let receivers = [RESETS[0], RESETS[1], RESETS[0]];
    let req = CycleReq {
        master: SOUND,
        seq: 0,
        request: Time::md(0),
        kind: CycleKind::Read,
        addr: 0x8000,
        size: top_bus::Size::Byte,
        data: 0,
        fc: 0,
        refresh: None,
        extra_clocks: 0,
    };
    for edge in 0..=270 {
        let mut board = BoardState::new(
            board_config,
            alloc::boxed::Box::default(),
            alloc::boxed::Box::default(),
            &receivers,
        );
        let route = board.route(&req);
        let (cycle, _, main_end) = timing(&board, route, &req, 0, Z);
        assert_eq!(
            (cycle.effect, main_end, cycle.end),
            (Some(135), Some(168), Some(270))
        );
        assert!(
            !effects::entry(route.target, req.master, req.kind, true).covered(route, &req, true, 0)
        );
        board.state.reservations[0].reserve(&req, main_end);
        board.state.reservations[1].reserve(&req, cycle.end);
        let mut edges = DeviceEdges {
            board: &mut board,
            at: edge,
            receivers: &receivers,
            own_master: Some(2),
            exact: false,
            fence: 0,
            svp: None,
            foreign: 0,
            invalid_access: None,
            updated: 0,
        };
        assert_eq!(edges.hold_main(2), edge >= 168);
        assert_eq!(
            edges.view().occupancy(Resource::Sound).unwrap().release,
            Some(270)
        );
    }
}

// Normal handoff, including the clock-grid gap after the committed main
// beat, is inside the three extra T (crates/top-core/src/md/board.rs amendment reference 600). An outward
// cartridge select may add its own wait after the bridge has opened.
fn bank_timing<const N: usize>(
    board: &BoardState<N>,
    req: &CycleReq,
    grant: u64,
    nominal: u64,
    ticks: u64,
) -> (u64, u64) {
    let record = &board.state.transactions[usize::from(SOUND)];
    let open = record.granted(req.master, req.seq) && record.timing().end.is_none();
    let source_wait = if open {
        grant.saturating_sub(record.timing().grant)
    } else {
        0
    };
    let origin = if open && board.state.bank_main_end == 0 {
        grant
    } else {
        req.request
            .edge
            .max(board.state.bank_resume)
            .saturating_add(source_wait)
    };
    let end = origin.saturating_add(nominal * ticks);
    let main_end = if open {
        // Old File v3 open receipts have no saved split; finish their
        // already issued byte with the former shared-end projection.
        if board.state.bank_main_end == 0 {
            end
        } else {
            board.state.bank_main_end.saturating_add(source_wait)
        }
    } else {
        origin.max(main_free(board)).saturating_add(8 * M)
    };
    (end, main_end)
}

#[inline(always)]
#[allow(clippy::inline_always)] // Fold CPU clock periods in the per-beat division.
pub(super) fn timing<const N: usize>(
    board: &BoardState<N>,
    route: Route,
    req: &CycleReq,
    grant: u64,
    ticks: u64,
) -> (Timing, u32, Option<u64>) {
    let (timing, clocks, main_end, _) = timing_with_refresh(board, route, req, grant, ticks);
    (timing, clocks, main_end)
}

#[inline(always)]
#[allow(clippy::inline_always)] // Shared with `Port::grant` to report refresh waits without duplicating timing rules.
fn timing_with_refresh<const N: usize>(
    board: &BoardState<N>,
    route: Route,
    req: &CycleReq,
    grant: u64,
    ticks: u64,
) -> (Timing, u32, Option<u64>, u64) {
    let from_sound = req.master == SOUND;
    let bridged = from_sound && route.uses(Resource::Main);
    let bridge_in = !from_sound && route.uses(Resource::Sound);
    let base = match (from_sound, req.kind) {
        (_, CycleKind::Pin) => 0,
        (false, CycleKind::Iack) => {
            // placeholder: end on first eligible E falling edge (U-0085).
            let phase = (grant / M % 10 + 10 - board.state.e_origin / M % 10) % 10;
            9 + (11 - phase) % 10
        }
        (false, _) => 4 + u64::from(bridge_in),
        (true, CycleKind::Fetch | CycleKind::IoRead | CycleKind::IoWrite) => 4,
        (true, CycleKind::Iack) => 6,
        (true, _) => 3,
    };
    let nominal = base + u64::from(req.extra_clocks) + 3 * u64::from(bridged);
    let nominal = match &board.overclock {
        Some(overclock) => {
            own_work(route, req).map_or(nominal, |own| u64::from(overclock.peek(own)))
        }
        None => nominal,
    };
    let overlap = 8 * M;
    let fixed_bank = ordinary_bank(route, req);
    let refresh = match route.address {
        0..=0x7f_ffff if route.uses(Resource::Main) && req.kind != CycleKind::Iack => {
            board.config.external_refresh
        }
        0xe0_0000..=0xff_ffff if route.target == Target::WorkRam => board.config.work_refresh,
        _ => None,
    };
    let wait = refresh.filter(|_| !fixed_bank).map_or(0, |r| {
        r.extra(grant, if bridged { overlap } else { nominal * ticks })
    });
    let (end, main_end) = if fixed_bank {
        bank_timing(board, req, grant, nominal, ticks)
    } else {
        let end = grant.saturating_add((nominal + wait.div_ceil(ticks)) * ticks);
        (
            end,
            if bridged {
                grant.saturating_add(overlap + wait)
            } else {
                end
            },
        )
    };
    // MAX is the exclusive terminal bound. A close beyond it has
    // no observable sample or effect on the representable timeline.
    let open = route.target == Target::Open || end == NEVER;
    let sample = if from_sound {
        if open {
            SampleAt::Open
        } else {
            SampleAt::At(end - ticks)
        }
    } else {
        SampleAt::None
    };
    // SPEC-QUESTION: 5. placeholder U-0120. Data-timed Z80 cycles
    // publish before the last-T sample. A compound transfer samples its
    // target on the last sound-clock edge inside the main-bus overlap.
    let effect = if bridged {
        (main_end / Z * Z).min(end - Z)
    } else if from_sound && matches!(req.kind, CycleKind::Fetch | CycleKind::Iack) {
        end - 2 * Z
    } else {
        end
    };
    let clocks = u32::try_from(nominal).expect("u16 extension and bounded bus costs");
    (
        Timing {
            grant,
            sample,
            effect: (!open).then_some(effect),
            end: (!open).then_some(end),
        },
        clocks,
        (!open).then_some(main_end),
        wait,
    )
}

fn storage_rom<'a, E: Responses>(
    ext: &'a E,
    route: Route,
    req: &CycleReq,
) -> Option<top_cart::LinearRom<'a>> {
    if matches!(route.target, Target::Cartridge | Target::Svp) && !req.kind.is_write() {
        ext.linear_rom(route)
    } else {
        None
    }
}

fn effect_entry<X: Exec, const N: usize>(
    board: &BoardState<N>,
    ext: &impl Responses,
    route: Route,
    req: &CycleReq,
) -> effects::Entry {
    if route.target == Target::Svp {
        // SlotContents::route checks host_peek on a new grant. A restored
        // grant already has its route, so check the host beat here too.
        let rom = !cfg!(feature = "md-play-reference")
            && !X::OBSERVED
            && !X::STEPPED
            && board.svp
            && req.master == MAIN
            && matches!(req.kind, CycleKind::Fetch | CycleKind::Read)
            && (req.size == Size::Byte || (req.size == Size::Word && route.address & 1 == 0))
            && route.buses == Resource::Main.bit()
            && storage_rom(ext, route, req).is_some();
        let target = if rom { Target::Cartridge } else { Target::Svp };
        return effects::entry(target, req.master, req.kind, rom);
    }
    effects::entry(
        route.target,
        req.master,
        req.kind,
        !ext.crossing_route(route, req)
            && (board.has_fixture_rom() || storage_rom(ext, route, req).is_some()),
    )
}

#[derive(Clone, Copy)]
pub(super) struct GrantClass {
    entry: effects::Entry,
    covered: bool,
}

impl GrantClass {
    fn new<const N: usize>(
        entry: effects::Entry,
        route: Route,
        req: &CycleReq,
        foreign: u16,
    ) -> Self {
        let covered = entry.covered(route, req, N > 2, foreign);
        Self { entry, covered }
    }
}

fn sample_effect<X: Exec, E: Responses, const N: usize>(
    board: &BoardState<N>,
    ext: &mut E,
    route: Route,
    req: &CycleReq,
    edge: u64,
    exec: &mut Execution<'_, X>,
    entry: effects::Entry,
) -> (u32, CycleStatus) {
    if E::PBC {
        let data = if req.kind.is_write() {
            0
        } else if route.target.is_pbc_board() {
            ext.pbc_media()
                .expect("PBC route requires PBC media")
                .read(route, &board.sound)
        } else {
            let (byte, _) = ext
                .sample(exec.exec.hooks(), route, req, edge)
                .expect("PBC I/O target drives a byte");
            byte.to_le_bytes()[0]
        };
        return (u32::from(data), CycleStatus::Ok);
    }
    let audit_foreign = exec.audit().then(|| ext.foreign_storage());
    if let Some(foreign) = audit_foreign {
        for object in entry.objects() {
            if let AccessRule::Witnessed(bus) = object.access(N > 2, foreign) {
                let arbiter = board.state.reservations[bus as usize];
                if !arbiter.holds_through(req.master, edge) {
                    exec.audit_access(
                        object.storage(),
                        req.master,
                        edge,
                        crate::AuditDeclaration::Witness(bus as u8),
                    );
                }
            }
        }
    }
    let storage = entry.object;
    let result = if storage == Some(Object::Cartridge)
        && let Some(linear) = storage_rom(ext, route, req)
    {
        #[cfg(test)]
        if !X::STEPPED && req.master == MAIN {
            linear_rom_coverage::hit();
        }
        board.read(
            route,
            req,
            edge,
            exec,
            None,
            storage,
            Some(linear),
            audit_foreign,
        )
    } else {
        let device = storage
            .is_none()
            .then(|| ext.sample(exec.exec.hooks(), route, req, edge))
            .flatten();
        board.read(route, req, edge, exec, device, storage, None, audit_foreign)
    };
    if !req.kind.is_write() {
        trace_serial_cart(exec, ext, route, req, edge, result);
    }
    result
}

fn cd_cpu_lanes(
    boot: crate::mcd::Boot,
    route: Route,
    req: &CycleReq,
    tas_work_ram_write: bool,
) -> Option<[obs::MdCartByte; 2]> {
    use obs::{MdCartByte as Byte, mcd};
    let address = route.address;
    match route.target {
        Target::WorkRam => {
            if req.kind == CycleKind::RmwWrite && !tas_work_ram_write {
                Some([Byte::IgnoredWrite; 2])
            } else {
                Some([address, address + 1].map(|a| Byte::Storage(mcd::WORK, a & 0xffff)))
            }
        }
        Target::SoundRam => {
            let lane = Byte::Storage(mcd::ZRAM, address & 0x1fff);
            // Word reads duplicate one byte. Only D15..8 reaches RAM on writes.
            Some([
                lane,
                if req.kind.is_write() {
                    Byte::IgnoredWrite
                } else {
                    lane
                },
            ])
        }
        _ if route
            .expansion_address(req)
            .is_some_and(|a| boot.is_bios_aperture(a)) =>
        {
            if req.kind.is_write() {
                Some([Byte::IgnoredWrite; 2])
            } else {
                Some([address, address + 1].map(|a| Byte::Storage(mcd::BIOS, a & 0x1_ffff)))
            }
        }
        _ => None,
    }
}

// Scheduled reads all sample before any change on the edge. Writes use the
// mapping at their own application turn. Inline completions share this hook.
fn cpu_origin<X: Exec, const N: usize>(
    exec: &mut Execution<'_, X>,
    board: &BoardState<N>,
    ext: &impl Responses,
    route: Route,
    req: &CycleReq,
    at: u64,
    (data, status): (u32, CycleStatus),
) {
    if X::OBSERVED
        && X::Obs::ENABLED
        && X::Obs::VDP_DMA_FIFO
        && X::Obs::PHYSICAL_EVIDENCE
        && req.master == DMA
    {
        let Some(observer) = exec.exec.observer() else {
            return;
        };
        if observer.wants_vdp_fifo() && observer.wants_physical_evidence() {
            let [lo, hi, ..] = route.address.to_le_bytes();
            let work_offset = (status == CycleStatus::Ok && route.target == Target::WorkRam)
                .then_some(u16::from_le_bytes([lo, hi]));
            let cart = if status == CycleStatus::Ok && route.target == Target::Cartridge {
                ext.cart_origins(
                    &CycleReq {
                        addr: route.address,
                        ..*req
                    },
                    req.addr,
                )
            } else {
                [obs::MdCartByte::Unknown; 2]
            };
            observer.md_vdp_fifo(top_bus::VdpFifoEvent::DmaSample {
                address: req.addr,
                work_offset,
                cart,
                at: Time::md(at),
            });
        }
        return;
    }
    if X::OBSERVED
        && X::Obs::ENABLED
        && X::Obs::PHYSICAL_EVIDENCE
        && matches!(req.master, MAIN | SOUND)
        && !matches!(req.kind, CycleKind::Pin | CycleKind::Iack)
        && (X::Obs::MARS_ORIGINS
            || matches!(route.target, Target::Cartridge | Target::Svp)
            || ext.cd_boot().is_some()
            || req.master == MAIN && req.kind == CycleKind::Fetch)
    {
        use obs::{MdCartByte as Byte, mars};
        let Some(observer) = exec.exec.observer().filter(|o| o.wants_physical_evidence()) else {
            return;
        };
        let cd = ext.cd_boot();
        // Crossings were already resolved in the CD island, before either CPU
        // can change the bank or grant. Do not shift the fetch queue twice.
        if cd.is_some() && ext.cd_crossing(route, req) {
            return;
        }
        let mapped = CycleReq {
            addr: route.address,
            ..*req
        };
        let lanes = match route.target {
            Target::Cartridge | Target::Svp => Some(ext.cart_origins(&mapped, req.addr)),
            // Writes are observed at storage_change, after the TAS gate.
            Target::WorkRam if X::Obs::MARS_ORIGINS && !req.kind.is_write() => {
                Some([0, 1].map(|i| Byte::Storage(mars::WORK, (mapped.addr + i) & 0xffff)))
            }
            Target::SoundRam if X::Obs::MARS_ORIGINS && !req.kind.is_write() => {
                Some([Byte::Storage(mars::SOUND, mapped.addr & 0x1fff); 2])
            }
            // The expansion ROM answers before the adapter. Both use
            // Float, including when a 32X is installed over a disc boot.
            Target::Float if X::Obs::MARS_ORIGINS => cd
                .and_then(|boot| cd_cpu_lanes(boot, route, req, board.config.tas_work_ram_write))
                .or_else(|| ext.adapter_origins(&mapped)),
            _ => {
                cd.and_then(|boot| cd_cpu_lanes(boot, route, req, board.config.tas_work_ram_write))
            }
        };
        let Some(lanes) = lanes else {
            if req.master == MAIN && req.kind == CycleKind::Fetch {
                observer.md_origin(obs::MdOrigin::OtherFetch);
            }
            return;
        };
        observer.md_origin(obs::MdOrigin::Cartridge {
            req: *req,
            at,
            data,
            status,
            lanes,
        });
    }
}

fn trace_serial_cart<X: Exec>(
    exec: &mut Execution<'_, X>,
    ext: &impl Responses,
    route: Route,
    req: &CycleReq,
    edge: u64,
    result: (u32, CycleStatus),
) {
    if !exec.serial_stream() || route.target != Target::Cartridge {
        return;
    }
    let (storage, peers) = if ext.selects_cartridge_save(route.address, req) {
        (crate::Storage::X32CartridgeSave, crate::x32::M_MASK)
    } else {
        (crate::Storage::X32Cartridge, crate::x32::ALL)
    };
    let class = if req.kind.is_write() {
        Class::Change
    } else {
        Class::Sample
    };
    exec.storage(storage, req, class, edge, peers, result);
}

#[cfg(test)]
mod linear_rom_coverage {
    extern crate std;

    use alloc::{boxed::Box, vec};
    use core::{cell::Cell, num::NonZeroU64};

    use crate::{Board, Inspect, Play, RunOutcome, Silent, System, TableKind, Time};

    std::thread_local!(static HITS: Cell<u64> = const { Cell::new(0) });

    pub(super) fn hit() {
        HITS.set(HITS.get() + 1);
    }

    #[test]
    fn play_samples_linear_rom_on_a_parallel_save_board() {
        let mut rom = vec![0; 0x202];
        rom[..8].copy_from_slice(&[0, 0xff, 0xff, 0xf0, 0, 0, 2, 0]);
        rom[0x1b0..0x1bc].copy_from_slice(b"RA\xf8\x20\x00\x20\x00\x01\x00\x20\x00\x03");
        rom[0x200..].copy_from_slice(&[0x60, 0xfe]); // BRA.S to self.
        let machine = |id| {
            System::power_on(
                Board::EARLY_NTSC,
                rom.clone().into(),
                Box::new([]),
                NonZeroU64::new(id).unwrap(),
            )
            .unwrap()
        };
        let mut play = machine(1);
        let mut exact = machine(2);
        assert_eq!(play.export_save().unwrap().len(), 2);
        let end = Time::md(20_000);
        HITS.set(0);
        assert_eq!(
            play.run_until(&mut Play, end, &mut play.slot()),
            RunOutcome::Reached(end)
        );
        assert!(
            HITS.get() > 0,
            "Play never sampled the cartridge ROM as storage"
        );
        let mut inspect = Inspect::trace(Silent, TableKind::Exact);
        assert_eq!(
            exact.run_until(&mut inspect, end, &mut exact.slot()),
            RunOutcome::Reached(end)
        );
        let (mut scratch, mut cache) = play.hash_tools();
        assert_eq!(
            play.state_hash(&mut scratch, &mut cache).unwrap(),
            exact.state_hash(&mut scratch, &mut cache).unwrap()
        );
    }
}

#[derive(Clone, Copy)]
struct Effect {
    route: Route,
    req: CycleReq,
    timing: Timing,
    data: u32,
    status: CycleStatus,
    entry: effects::Entry,
}

pub(super) fn bus_cause(
    req: &CycleReq,
    route: Route,
    timing: Timing,
    status: CycleStatus,
    reverse: bool,
) -> obs::Cause {
    obs::Cause::Bus {
        order: rank(req.master, reverse),
        beat: obs::Beat {
            request: *req,
            route: route.address,
            grant: timing.grant,
            end: timing.end,
            status,
            // The outstanding route was frozen by the arbiter. The bridge preserves
            // all nine bank bits in its resolved address, even across a later bank write.
            bank: (req.master == SOUND && req.addr >= 0x8000)
                .then(|| u16::try_from(route.address >> 15).expect("nine-bit Z80 bank")),
        },
    }
}

fn main_ram_write(storage: Option<Object>, req: &CycleReq) -> bool {
    req.master == MAIN
        && req.kind.is_write()
        && matches!(storage, Some(Object::Work | Object::Sound))
}

impl Effect {
    fn at<X: Exec, const N: usize>(
        board: &BoardState<N>,
        ext: &mut impl Responses,
        exec: &mut Execution<'_, X>,
        i: usize,
        edge: u64,
    ) -> Option<Self> {
        let record = &board.state.transactions[i];
        if record.pending_effect() != Some(edge) {
            return None;
        }
        let route = board.state.route(i);
        let req = *record.req();
        // Device masters acquire their backing ROM view here, through
        // DeviceResponses rather than the extra master's grant port.
        let entry = board.grant_classes[i].map_or_else(
            || effect_entry::<X, N>(board, ext, route, &req),
            |class| class.entry,
        );
        let (data, status) = sample_effect(board, ext, route, &req, edge, exec, entry);
        if !req.kind.is_write() {
            cpu_origin(exec, board, ext, route, &req, edge, (data, status));
            // A reset can abandon the CPU receipt without cancelling the
            // physical sample. No result or after-probe will follow it.
            if X::OBSERVED
                && X::Obs::ENABLED
                && X::Obs::PHYSICAL_EVIDENCE
                && req.master == SOUND
                && record.is_abandoned()
                && let Some(observer) = exec.exec.observer()
                && observer.wants_physical_evidence()
            {
                observer.md_origin(obs::MdOrigin::SoundEnd);
            }
        }
        Some(Self {
            route,
            req,
            timing: record.timing(),
            data,
            status,
            entry,
        })
    }

    fn apply<E: Responses, X: Exec, const N: usize>(
        self,
        board: &mut BoardState<N>,
        ext: &mut E,
        exec: &mut Execution<'_, X>,
        edge: u64,
    ) {
        if self.req.kind.is_write() {
            cpu_origin(
                exec,
                board,
                ext,
                self.route,
                &self.req,
                edge,
                (self.req.data, self.status),
            );
            trace_serial_cart(
                exec,
                ext,
                self.route,
                &self.req,
                edge,
                (self.req.data, self.status),
            );
        }
        #[cfg(feature = "x32-bench")]
        if X::STRUCTURAL {
            if self.req.kind.is_write() && self.route.address == 0xa1_5100 {
                exec.structural(crate::structural::Record::FmWrite {
                    master: self.req.master,
                    at: edge,
                    owner: self.req.data >> (8 * (self.req.size as u32 - 1)) & 0x80 != 0,
                });
            }
            if crate::x32::video::selects(self.route.address, false) {
                exec.structural(crate::structural::Record::MdVideoAccess(edge));
            }
        }
        let storage = self.entry.object;
        if E::PBC && self.route.target.is_pbc_board() {
            if self.req.kind.is_write() {
                ext.pbc_media()
                    .expect("PBC route requires PBC media")
                    .write(self.route, &mut board.sound, byte_value(&self.req));
            }
        } else if storage.is_none() {
            if E::ADAPTER && self.req.kind.is_write() {
                ext.before_slot_write(self.route, edge, exec);
            }
            ext.apply(
                exec.exec.md_hooks(|| {
                    bus_cause(
                        &self.req,
                        self.route,
                        self.timing,
                        self.status,
                        board.config.reverse_priority,
                    )
                }),
                self.route,
                &self.req,
                edge,
            );
        }
        if E::SNOOPS_MAIN_WRITES && main_ram_write(storage, &self.req) {
            ext.snoop_main_write(exec.exec.md_device_hooks(), self.route, &self.req, edge);
        }
        observe_adapter(board, ext, self.route, &self.req, edge, exec);
        board.change(
            self.route,
            &self.req,
            self.data,
            edge,
            storage,
            exec,
            || (self.timing, self.status),
        );
        if self.route.target == Target::ResetPin {
            ext.reset_pin(Time::md(edge), board.state.pin);
        }
        let i = usize::from(self.req.master);
        let record = &mut board.state.transactions[i];
        let ok = record.apply_effect(self.data, self.status);
        debug_assert!(ok);
        if record.phase() == RecordPhase::Idle {
            board.state.clear_route(i);
        }
        self.emit(exec, edge, board, ext);
    }

    fn emit<X: Exec, const N: usize>(
        self,
        exec: &mut Execution<'_, X>,
        edge: u64,
        board: &BoardState<N>,
        ext: &impl Responses,
    ) {
        // Both scheduled and inline effects arrive here after device and board
        // changes. A CPU's later receipt alone cannot establish what was mapped.
        if X::OBSERVED
            && X::Obs::MD_LATCHES
            && self.status == CycleStatus::Ok
            && matches!(self.req.kind, CycleKind::Write | CycleKind::RmwWrite)
            && matches!(
                self.route.target,
                Target::Bank | Target::BootSelect | Target::Cartridge
            )
            && let Some(observer) = exec.exec.observer()
        {
            observer.md_latches(board.debug_latches(ext.debug_sram_gate()));
        }
        // Work counters stay on their own const gate. The cycle record is
        // built only when this execution is observed, so Play never
        // constructs it (debug observation, zero disabled cost).
        exec.count(|c| c.masters[usize::from(self.req.master)].cycles += 1);
        if !X::OBSERVED || !X::Obs::BUS_STREAMS {
            return;
        }
        exec.event(
            self.req.master,
            &Event::Cycle {
                seq: self.req.seq,
                target: u16::from(self.route.target as u8),
                kind: self.req.kind,
                addr: self.req.addr,
                data: if self.req.kind.is_write() {
                    self.req.data
                } else {
                    self.data
                },
                status: self.status,
                request: self.req.request.edge,
                grant: self.timing.grant,
                effect: edge,
                end: self.timing.end.unwrap_or(edge),
            },
        );
    }
}

fn observe_adapter<E: Responses, X: Exec, const N: usize>(
    board: &BoardState<N>,
    ext: &E,
    route: Route,
    req: &CycleReq,
    at: u64,
    exec: &mut Execution<'_, X>,
) {
    use top_bus::AdapterObservation;
    if !E::ADAPTER || !X::OBSERVED || !X::Obs::BUS_STREAMS {
        return;
    }
    let observation = match route.target {
        Target::ResetPin if board.state.pin != (req.data != 0) => {
            Some(AdapterObservation::ResetPin(req.data != 0))
        }
        Target::BusRequest if req.kind.is_write() && super::decode::upper(req, route.address) => {
            let asserted = super::decode::bus_word(req) & 0x100 != 0;
            (asserted != (board.state.busreq.level != 0))
                .then_some(AdapterObservation::BusRequest(asserted))
        }
        _ => ext.adapter_effect(route, req, board.state.bank_value()),
    };
    if let Some(observation) = observation {
        exec.event(
            req.master,
            &Event::Adapter {
                strict: true,
                observation,
                addr: route.address,
                at,
            },
        );
    }
}

fn trace<X: Exec>(
    exec: &mut Execution<'_, X>,
    req: &CycleReq,
    route: Route,
    class: Class,
    at: u64,
    data: u32,
    status: CycleStatus,
) {
    if !X::OBSERVED || !X::Obs::BUS_STREAMS {
        return;
    }
    let touched = resources(route, req);
    for resource in Resource::MD {
        if touched & resource.bit() != 0 {
            exec.apply(
                resource as u16,
                &Apply {
                    source: SourceId::Master(req.master),
                    class,
                    at: Time::md(at),
                    order: req.master,
                    addr: route.address,
                    written: req.data,
                    sampled: data,
                    status,
                },
            );
        }
    }
}

#[derive(Clone, Copy, Default)]
struct Promise {
    pass: u64,
    floor: u64,
}

impl Promise {
    fn extend(&mut self, pass: u64, floor: u64) {
        if floor > self.floor {
            *self = Self { pass, floor };
        }
    }

    fn excludes(self, edge: u64) -> bool {
        self.pass <= edge && edge < self.floor
    }
}

struct FloorAudit<const N: usize> {
    starts: [Promise; N],
    changes: [Promise; Input::ALL.len()],
    device: Promise,
}

impl<const N: usize> FloorAudit<N> {
    const fn new() -> Self {
        Self {
            starts: [Promise { pass: 0, floor: 0 }; N],
            changes: [Promise { pass: 0, floor: 0 }; Input::ALL.len()],
            device: Promise { pass: 0, floor: 0 },
        }
    }

    fn end_epoch(&mut self) {
        *self = Self::new();
    }

    fn start<X: Exec>(
        &self,
        exec: &mut Execution<'_, X>,
        master: u8,
        edge: u64,
        already_posted: bool,
    ) {
        // This is a promise about a fresh request, including an immediate
        // grant. A retry already in the arbiter predates its premises.
        if already_posted {
            return;
        }
        let Promise { pass, floor } = self.starts[usize::from(master)];
        if self.starts[usize::from(master)].excludes(edge) {
            exec.audit_access(
                crate::Storage::BusControl,
                master,
                edge,
                crate::AuditDeclaration::StartFrontier { pass, floor },
            );
        }
    }

    fn changed<X: Exec>(&self, exec: &mut Execution<'_, X>, input: Input, edge: u64) {
        let promise = self.changes[input as usize];
        if promise.excludes(edge) {
            exec.audit_access(
                crate::Storage::BusControl,
                u8::from((input as u8) >= Input::SoundReset as u8),
                edge,
                crate::AuditDeclaration::ChangeFloor {
                    input: input as u8,
                    pass: promise.pass,
                    floor: promise.floor,
                },
            );
        }
    }
}

/// Immutable board wiring. The save aperture includes both lanes even
/// when disabled. Mutable bank, signature, development, BUSREQ/BUSACK
/// and reset selects are confined to the general decoder. Boot select
/// is checked live. Mapper/SRAM latch writes cannot alter these ranges:
/// non-linear boards and the entire save aperture are excluded. CPU or
/// host reset, restore and load never carry a resolved route forward.
#[derive(Clone, Copy, Default)]
pub(super) struct LocalDecode {
    pub aperture: Option<(u8, u32, u32)>,
    pub enabled: bool,
    /// Only for the native Play kernel, where shared grants clock the DSP.
    pub svp_rom: bool,
    /// Linear reads below this exclusive boundary.
    pub rom_before: u32,
    /// Linear reads at or above this boundary, within the board ROM aperture.
    pub rom_after: u32,
    /// Exclusive upper bound of the local linear ROM aperture (`0x40_0000` on MD, `0x2_0000` on Mode 2 BIOS).
    pub rom_end: u32,
}

impl LocalDecode {
    pub(super) fn expansion(
        cd: Option<crate::mcd::Boot>,
        adapter: Option<(&crate::x32::map::Map, crate::x32::map::CartridgeSlot)>,
        direct: bool,
        cartridge: impl FnOnce() -> Self,
    ) -> Self {
        use crate::{mcd::Boot, x32::map::CartridgeSlot};
        if cd == Some(Boot::Disc) {
            return Self::disc_bios();
        }
        let Some((map, slot)) = adapter else {
            return cartridge();
        };
        // Native cart and vector reads use the general route. The high
        // apertures can only alias a certified part of an inserted cart.
        let aperture = if direct && slot == CartridgeSlot::Inserted && map.aden && !map.rv {
            let d = cartridge();
            Some((map.bank, d.rom_before, d.rom_after))
        } else {
            None
        };
        Self {
            aperture,
            enabled: true,
            ..Self::default()
        }
    }

    /// Certify only the primary BIOS aperture, excluding the CD H-INT
    /// vector. The mirrors still use the general expansion route.
    const fn disc_bios() -> Self {
        Self {
            aperture: None,
            enabled: true,
            svp_rom: false,
            rom_before: 0x70,
            rom_after: 0x74,
            rom_end: 0x2_0000,
        }
    }

    fn linear_address(self, address: u32, boot_internal: bool) -> bool {
        !boot_internal
            && address < self.rom_end
            && (address < self.rom_before || address >= self.rom_after)
    }

    fn adapter_rom(self, q: &CycleReq, boot: bool) -> Option<u32> {
        let (bank, before, after) = self.aperture?;
        if boot
            || q.master != MAIN
            || q.size == Size::Long
            || !matches!(q.kind, CycleKind::Read | CycleKind::Fetch)
        {
            return None;
        }
        let offset = crate::x32::map::cartridge_aperture(q.addr & 0xff_ffff, bank)?;
        (offset < before || offset >= after).then_some(offset)
    }
    pub(super) fn route(self, req: &CycleReq, boot_internal: bool) -> Option<Route> {
        if !self.enabled {
            return None;
        }
        let address = req.addr & 0xff_ffff;
        if let Some(offset) = self.adapter_rom(req, boot_internal) {
            return Some(Route {
                target: Target::Cartridge,
                address: offset,
                buses: Resource::Main.bit(),
            });
        }
        let (target, bus) = match req.master {
            SOUND
                if req.addr <= 0x3fff
                    && !matches!(
                        req.kind,
                        CycleKind::IoRead | CycleKind::IoWrite | CycleKind::Iack
                    ) =>
            {
                (Target::SoundRam, Resource::Sound)
            }
            MAIN if !matches!(req.kind, CycleKind::Pin | CycleKind::Iack) => {
                if address >= 0xe0_0000 {
                    (Target::WorkRam, Resource::Main)
                } else if !req.kind.is_write()
                    && req.size != Size::Long
                    && self.linear_address(address, boot_internal)
                {
                    (Target::Cartridge, Resource::Main)
                } else {
                    return None;
                }
            }
            _ => return None,
        };
        Some(Route {
            target,
            address,
            buses: bus.bit(),
        })
    }
}

pub(super) trait ExpansionRoute: Sized {
    /// The VDP source is connected to Main, including at a base decode
    /// that would have used the sound bridge for an ordinary CPU access.
    fn expansion_bus(self, req: &CycleReq) -> Self;

    fn expansion_address(self, req: &CycleReq) -> Option<u32>;

    fn expansion_select(
        self,
        req: &CycleReq,
        cd: Option<crate::mcd::Boot>,
        adapter: Option<(&crate::x32::map::Map, crate::x32::map::CartridgeSlot)>,
    ) -> crate::x32::decode::MdSelect;
}

impl ExpansionRoute for Route {
    fn expansion_bus(mut self, req: &CycleReq) -> Self {
        if req.master == DMA {
            self.buses = Resource::Main.bit();
        }
        self
    }

    #[inline]
    fn expansion_address(self, req: &CycleReq) -> Option<u32> {
        (self.uses(Resource::Main) && !matches!(req.kind, CycleKind::Pin | CycleKind::Iack))
            .then_some(self.address)
    }

    #[inline]
    fn expansion_select(
        self,
        req: &CycleReq,
        cd: Option<crate::mcd::Boot>,
        adapter: Option<(&crate::x32::map::Map, crate::x32::map::CartridgeSlot)>,
    ) -> crate::x32::decode::MdSelect {
        use crate::mcd::Boot;
        use crate::x32::decode::{MdSelect, md_select};
        if adapter.is_some() && cd == Some(Boot::Cartridge) && self.target == Target::TmssRom {
            return MdSelect::Host;
        }
        self.expansion_address(req)
            .map_or(MdSelect::Host, |address| {
                md_select(address, req, cd, adapter)
            })
    }
}

#[cfg(feature = "x32-bench")]
fn census_class(decode: LocalDecode, boot: bool, route: Route, req: &CycleReq) -> &'static str {
    if decode.route(req, boot) == Some(route)
        && !matches!(req.kind, CycleKind::RmwRead | CycleKind::RmwWrite)
    {
        "local"
    } else if req.master == SOUND && (route.uses(Resource::Main) || route.target == Target::Bank) {
        "bank"
    } else {
        match route.target {
            Target::Cartridge | Target::TmssRom => "rom",
            Target::WorkRam => "work_ram",
            Target::SoundRam => "z80_ram",
            Target::Ym => "ym2612",
            Target::Psg => "psg",
            Target::VdpData | Target::VdpStatus | Target::VdpCounter | Target::VdpDebug => "vdp",
            Target::Io
            | Target::Version
            | Target::BusRequest
            | Target::Reset
            | Target::MemoryMode => "io",
            _ => "other",
        }
    }
}

#[derive(Clone, Copy)]
struct SchedulingPolicy {
    extension: &'static str,
    execution: &'static str,
    exact: bool,
    pbc: bool,
    table: usize,
}
impl PartialEq for SchedulingPolicy {
    fn eq(&self, other: &Self) -> bool {
        // Static type-name identity takes a pointer check first, not a string
        // scan on each of the hundreds of thousands of adapter borrows. The
        // pointer is not an identity: each codegen unit that instantiates
        // `type_name` may carry its own copy of the string (#266), so a
        // pointer miss falls back to the contents. `table` is a `static`
        // address (`Composition::table`).
        fn same(a: &'static str, b: &'static str) -> bool {
            core::ptr::eq(a, b) || a == b
        }
        self.table == other.table
            && self.exact == other.exact
            && self.pbc == other.pbc
            && same(self.extension, other.extension)
            && same(self.execution, other.execution)
    }
}

/// Derived scheduling state, excluded from images, hashes and identity.
/// Effects update these fields in the same pass as their canonical inputs.
pub(super) struct Scheduling<const N: usize> {
    policy: Option<SchedulingPolicy>,
    floor_audit: FloorAudit<N>,
    // Write-through deadlines retained across run cuts. Slot i
    // equals transactions[i].pending_effect() while i is in `active |
    // dormant_effects`, and NEVER otherwise. Every transition that sets or
    // clears a pending effect writes it: the grant in `Port::cycle`,
    // `inline_effect`, `change`, `Port::abandon` and `refresh_source`.
    // `check_deadlines` asserts this on every pass of every test run.
    effect_deadlines: [u64; N],
    // Owner-local derived metadata. A dormant master has an own bound only when an
    // offer, reset release or wake edge is already known.
    active: u8,
    dormant_effects: u8,
    floor_sensitive: u8,
    pending_resets: u8,
    // The earliest next transition of a receiver in `pending_resets`.
    // Recomputed whenever `refresh` is given reset inputs.
    reset_deadline: u64,
    device_reset_wakes: u8,
    wakes: [u64; N],
    influencers: [u8; N],
    decode: LocalDecode,
    deferred_until: u64,
    deferred_resets: u8,
    deferred_cpus: u8,
    /// How far the Z80 goes first in a closed window (`play/ahead.rs`). It
    /// follows the code that runs and never changes a result.
    sound_reach: play::ahead::Reach,
}

impl<const N: usize> Scheduling<N> {
    pub(super) fn invalidate_decode(&mut self) {
        self.policy = None;
    }
}

impl<const N: usize> Default for Scheduling<N> {
    fn default() -> Self {
        Self {
            policy: None,
            floor_audit: FloorAudit::new(),
            effect_deadlines: [NEVER; N],
            active: 0,
            dormant_effects: 0,
            floor_sensitive: 0,
            pending_resets: 0,
            reset_deadline: NEVER,
            device_reset_wakes: 0,
            wakes: [NEVER; N],
            influencers: [0; N],
            decode: LocalDecode::default(),
            deferred_until: 0,
            deferred_resets: 0,
            deferred_cpus: 0,
            sound_reach: play::ahead::Reach::default(),
        }
    }
}

impl<const N: usize> MdIsland<N> {
    /// Materialize only the interval actually visited by an internal adapter
    /// window. Never consume a producer at the exclusive caller cut.
    pub(super) fn materialize<E: Devices<N>>(&mut self, extension: &mut E, hooks: impl Hooks) {
        let until = core::mem::take(&mut self.scheduling.deferred_until);
        if until == 0 {
            return;
        }
        hooks.work(Stage::MdMaterialize, 1);
        let _scope = hooks.scope(Stage::MdMaterialize);
        let last = until - 1;
        for i in masters(core::mem::take(&mut self.scheduling.deferred_resets)) {
            self.board.state.reset[i].advance(&TIMEBASE, &E::RECEIVERS[i], Time::md(last));
        }
        let cpus = core::mem::take(&mut self.scheduling.deferred_cpus);
        if cpus & (1 << MAIN) != 0 {
            self.main.skip_to(last);
        }
        if cpus & (1 << SOUND) != 0 {
            self.sound.skip_to(last);
        }
        extension.advance(crate::profile::Inclusive(hooks), until);
    }
}

// A deliberately narrow M certificate: no local action, route or receiver
// transition can run before the answer. Waiting/unknown classes stay at t.
impl MdIsland<3> {
    pub(super) fn adapter_empty_prefix<X: Exec>(
        &self,
        chips: &super::chips::Chips,
        exec: &Execution<'_, X>,
        from: u64,
    ) -> (u64, bool) {
        let expected = SchedulingPolicy {
            extension: core::any::type_name::<super::adapter::Devices32x<'_, '_>>(),
            execution: core::any::type_name::<X>(),
            exact: exec.exact(),
            pbc: false,
            table: core::ptr::from_ref(exec.table) as usize,
        };
        let b = &self.board.state;
        // Reject due/unknown phases before the more expensive device graph.
        // A timed wait contributes its actual due edge, never a predicted route.
        let mut floor = NEVER;
        for i in 0..3 {
            let record = &b.transactions[i];
            let clock = || match i {
                0 => self.main.now(),
                1 => self.sound.now(),
                _ => chips.now(i),
            };
            let next = match b.mode[i] {
                Mode::Running if record.phase() != RecordPhase::Posted => clock(),
                Mode::Waiting => match record.phase() {
                    RecordPhase::Granted => record.pending_effect().unwrap_or(from),
                    RecordPhase::Effected => clock(),
                    RecordPhase::Idle | RecordPhase::Posted => from,
                },
                Mode::Dormant => {
                    let wake = match i {
                        0 => b.main_wake,
                        1 => b.sound_wake,
                        _ => None,
                    };
                    if wake.is_some() || (b.awaiting_release[i] && b.reset[i].seen == 0) {
                        from
                    } else {
                        NEVER
                    }
                }
                Mode::Running => from,
            };
            floor = floor
                .min(next)
                .min(record.pending_effect().unwrap_or(NEVER));
            if floor <= from {
                return (from, false);
            }
        }
        if X::OBSERVED
            || X::STEPPED
            || chips.console.strict
            || exec.exact()
            || self.scheduling.policy != Some(expected)
            || self.board.schedule_dirty != 0
            || self.scheduling.floor_sensitive != 0
            || self.scheduling.pending_resets != 0
            || !chips.cache_device_deadline()
            || chips.stopped()
            || b.reset
                .iter()
                .zip(super::chips::RECEIVERS)
                .enumerate()
                .any(|(i, (r, receiver))| {
                    !quiet_reset(r, &receiver) || r.async_input(&receiver).edge_id != b.decided[i]
                })
        {
            return (from, false);
        }
        let local = floor.min(b.host[0].at).min(b.ack_pending.at).max(from);
        let device = chips.semantic_deadline(DeviceView::from_board(&self.board), from);
        // Passive dot catch-up can move the conservative video lower bound.
        // Retain only a canonical local deadline that wins independently of it.
        (local.min(device), local <= device)
    }

    pub(super) fn defer_empty_adapter(&mut self, to: u64) {
        self.scheduling.deferred_until = to;
        self.scheduling.deferred_resets |= 7;
        for i in 0..2 {
            if self.board.state.mode[i] == Mode::Dormant {
                self.scheduling.deferred_cpus |= 1 << i;
            }
        }
    }
}

// Reset receiving stages settle at the start of the same-instant group,
// before samples, host changes, ranked effects and new starts (E1–E5).
// This helper owns ascending source order, independent of CPU grant rank.
#[allow(clippy::inline_always)] // Preserve the established hot empty-mask path.
#[inline(always)]
fn settle_reset_sources<const N: usize>(
    resets: &mut [Receiving<1>; N],
    receivers: &[Receiver; N],
    pending: u8,
    edge: u64,
    mut consumed: impl FnMut(usize, u8, &[Receiving<1>; N]),
) -> u8 {
    let mut updated = 0;
    for i in masters(pending) {
        let seen = resets[i].seen;
        resets[i].advance(&TIMEBASE, &receivers[i], Time::md(edge));
        updated |= u8::from(seen != resets[i].seen) << i;
        consumed(i, seen, resets);
    }
    updated
}

// A level comparison alone is insufficient: a drive at the next sampling
// edge still presents `prev`. Defer only once that old-source sample cannot
// introduce a tap, capture, release or edge ID transition.
fn quiet_reset(line: &Receiving<1>, receiver: &Receiver) -> bool {
    receiver.filter == top_bus::Filter::Stages(1)
        && line.taps[0] == line.level
        && line.seen == line.level
        && (line.prev == line.level
            || (line.changed_at.domain == receiver.clock.domain
                && line.tap_edge >= line.changed_at.edge))
}

struct IslandView<'a, const N: usize> {
    main: &'a mut top_m68000::M68000,
    sound: &'a mut top_z80::Z80,
    board: &'a mut BoardState<N>,
}
/// A borrow of the persistent scheduler. Floors, audits and adapter-window
/// device deadlines have run-local lifetimes and are deliberately fresh.
pub(super) struct Runtime<'a, 'b, E, X: Exec, const N: usize, const PBC: bool = false> {
    island: IslandView<'a, N>,
    scheduling: &'a mut Scheduling<N>,
    extension: &'a mut E,
    exec: &'a mut Execution<'b, X>,
    table: &'static ResourceTable,
    at: u64,
    settled: [u64; N],
    device_deadline: Option<u64>,
    // Hot per-pass values live in this borrow and are committed by Drop on
    // every exit, including a posted adapter crossing and observer stop.
    active: u8,
    pending_resets: u8,
    decode: LocalDecode,
    effect_deadlines: [u64; N],
}

impl<E, X: Exec, const N: usize, const PBC: bool> Drop for Runtime<'_, '_, E, X, N, PBC> {
    fn drop(&mut self) {
        self.scheduling.active = self.active;
        self.scheduling.pending_resets = self.pending_resets;
        self.scheduling.decode = self.decode;
        self.scheduling.effect_deadlines = self.effect_deadlines;
    }
}

impl<'a, 'b, E: Devices<N>, X: Exec, const N: usize> Runtime<'a, 'b, E, X, N> {
    pub fn new(
        island: &'a mut MdIsland<N>,
        extension: &'a mut E,
        exec: &'a mut Execution<'b, X>,
        from: u64,
    ) -> Self {
        Self::new_profile(island, extension, exec, from)
    }
}

impl<'a, 'b, E: Devices<N>, X: Exec, const N: usize, const PBC: bool>
    Runtime<'a, 'b, E, X, N, PBC>
{
    #[allow(clippy::too_many_lines)] // Repair and retained-source initialization form one entry.
    pub fn new_profile(
        island: &'a mut MdIsland<N>,
        extension: &'a mut E,
        exec: &'a mut Execution<'b, X>,
        from: u64,
    ) -> Self {
        let _constructor =
            crate::profile::calendar_sample(exec.exec.hooks(), Stage::MdContext, from);
        // Touch and influence sets are `u8` masks, so one island loop
        // schedules at most eight masters. The masters on the Mega Drive
        // clock tree are the 68000, the Z80, VDP DMA, the two SH-2s and
        // their two DMACs: seven, and the SVP DSP never joins the 32X
        // ones. The sub-68000 and CDC DMA belong to the Mega CD island's
        // own loop and domain (ADR-0004 §8). One loop over every master
        // ADR-0002 §3.1 lists for MD + MCD + 32X would need nine, and the
        // masks must widen before anything is built that way.
        const {
            assert!(N >= 2 && N <= 8);
            assert!(!E::DEFER_TAIL || E::HAS_CHANGES);
        }
        #[cfg(feature = "x32-bench")]
        if X::STRUCTURAL {
            exec.structural(crate::structural::Record::Count("md.runtime_constructs", 1));
        }
        let policy = SchedulingPolicy {
            extension: core::any::type_name::<E>(),
            execution: core::any::type_name::<X>(),
            exact: exec.exact(),
            pbc: PBC,
            table: core::ptr::from_ref(exec.table) as usize,
        };
        let cold = island.scheduling.policy != Some(policy);
        if cold {
            island.materialize(extension, exec.exec.md_device_hooks());
        }
        let board = &mut island.board;
        debug_assert_eq!(PBC, board.pbc);
        // Restores/policy changes and explicitly invalidated out-of-runtime
        // writes may require repair. Ordinary effects retain their grant class.
        if cold {
            // The class says which object answers a pending cycle, and that
            // depends on the attached devices: only the fast Mega CD path
            // reads the BIOS as a linear ROM.
            board.grant_classes = [None; N];
        }
        if cold || board.schedule_dirty != 0 {
            // Older images can carry a board wait after the CPU has already
            // left reset (reference 251). Preserve the image at load and repair it
            // before computing the next run's dormant sources.
            if board.state.awaiting_release[0] && !island.main.held_in_reset() {
                board.state.awaiting_release[0] = false;
            }
            if board.state.awaiting_release[1] && !island.sound.held_in_reset() {
                board.state.awaiting_release[1] = false;
            }
            // A restore or policy change clears the derived classes. Rebuild the
            // live CPU grants; ordinary run cuts keep the original class.
            let responses = DeviceResponses::<_, N, PBC>(&mut *extension);
            for i in 0..2 {
                let record = &board.state.transactions[i];
                if board.grant_classes[i].is_none() && record.phase() == RecordPhase::Granted {
                    let route = board.state.route(i);
                    let req = record.req();
                    let entry = effect_entry::<X, N>(board, &responses, route, req);
                    board.grant_classes[i] =
                        Some(GrantClass::new::<N>(entry, route, req, E::FOREIGN_STORAGE));
                }
            }
        }
        let decode = if cold {
            Some(extension.local_decode(board.has_fixture_rom()))
        } else {
            None
        };
        if X::Obs::BUS_IRQ_TELEMETRY {
            exec.md_wants_bus_irq = exec.exec.md_device_hooks().wants_bus_irq();
            if exec.md_wants_bus_irq {
                exec.md_irq_sources = extension.irq_sources();
            }
        }
        let mut runtime = Self {
            table: exec.table,
            island: IslandView {
                main: &mut island.main,
                sound: &mut island.sound,
                board: &mut island.board,
            },
            active: island.scheduling.active,
            pending_resets: island.scheduling.pending_resets,
            decode: island.scheduling.decode,
            effect_deadlines: island.scheduling.effect_deadlines,
            scheduling: &mut island.scheduling,
            extension,
            exec,
            at: from,
            settled: [from; N],
            device_deadline: None,
        };
        // A 32X window ends at an RV, bank or adapter-enable change. Reload
        // the translated aperture without rebuilding the island's live calendar.
        if !cold && E::LIVE_CROSSINGS {
            runtime.decode = runtime
                .extension
                .local_decode(runtime.island.board.has_fixture_rom());
            runtime.scheduling.decode = runtime.decode;
        }
        let present = u8::MAX >> (8 - N);
        if let Some(decode) = decode {
            *runtime.scheduling = Scheduling {
                decode,
                policy: Some(policy),
                ..Scheduling::default()
            };
            runtime.active = 0;
            runtime.pending_resets = 0;
            runtime.decode = decode;
            runtime.effect_deadlines = [NEVER; N];
            runtime.refresh(present, present);
            // The all-active case does not change `active` in refresh.
            if runtime.active == 0 {
                runtime.close_inactive();
            }
            #[cfg(feature = "x32-bench")]
            if X::STRUCTURAL {
                runtime
                    .exec
                    .structural(crate::structural::Record::Count("md.runtime_rebuilds", 1));
            }
        } else {
            let dirty = core::mem::take(&mut runtime.island.board.schedule_dirty);
            // Finite wakes are functions of this run's floor and the dormant
            // CPU clock; stable NEVER leaves survive without reconstruction.
            let updated = dirty | runtime.scheduling.floor_sensitive;
            let reset_inputs = runtime.pending_resets | dirty;
            if updated | reset_inputs != 0 {
                runtime.refresh(updated, reset_inputs);
            }
        }
        runtime.island.board.schedule_dirty = 0;
        // Audit promises belong to this borrow even though their allocation is
        // retained. Plain Play never constructs or copies this scratch state.
        if X::STEPPED {
            runtime.scheduling.floor_audit = FloorAudit::new();
        }
        #[cfg(any(debug_assertions, feature = "calendar-verify"))]
        runtime.check_scheduling();
        runtime
    }

    /// Recompute independently before cached metadata is consumed, including
    /// cache hits. This oracle never reads the retained masks or wake leaves.
    #[cfg(any(debug_assertions, feature = "calendar-verify"))]
    fn check_scheduling(&self) {
        let mut active = 0;
        let mut dormant_effects = 0;
        let mut device_wakes = 0;
        let mut pending = 0;
        for i in 0..N {
            if PBC && i != usize::from(SOUND) {
                continue;
            }
            let s = &self.island.board.state;
            let dormant = s.mode[i] == Mode::Dormant;
            let wake = if dormant {
                self.dormant_source_uncounted(i)
            } else {
                NEVER
            };
            if !dormant || wake != NEVER {
                active |= 1 << i;
            } else if s.transactions[i].pending_effect().is_some() {
                dormant_effects |= 1 << i;
            }
            if dormant {
                assert_eq!(self.scheduling.wakes[i], wake, "MD wake {i}");
            }
            assert_eq!(
                self.effect_deadlines[i],
                s.transactions[i].pending_effect().unwrap_or(NEVER),
                "MD effect {i}"
            );
            if E::HAS_CHANGES
                && i > usize::from(SOUND)
                && dormant
                && (s.reset[i].edge_id != s.decided[i]
                    || (s.reset[i].seen == 0 && s.awaiting_release[i]))
            {
                device_wakes |= 1 << i;
            }
            if s.reset[i].level != s.reset[i].seen {
                pending |= 1 << i;
            }
        }
        assert_eq!(self.active, active, "MD active");
        assert_eq!(
            self.scheduling.dormant_effects, dormant_effects,
            "MD dormant effects"
        );
        assert_eq!(
            self.scheduling.device_reset_wakes, device_wakes,
            "MD reset wakes"
        );
        assert_eq!(self.pending_resets, pending, "MD pending resets");
        assert_eq!(
            self.scheduling.reset_deadline,
            self.live_reset_deadline(),
            "MD reset deadline"
        );
        let mut graph = core::array::from_fn::<_, N, _>(|i| self.table.influencers(master_id(i)));
        if N > 2 {
            for i in masters((u8::MAX >> (8 - N)) & !active) {
                let peers = graph[i];
                for set in &mut graph {
                    if *set & (1 << i) != 0 {
                        *set |= peers;
                    }
                }
            }
        }
        assert_eq!(self.scheduling.influencers, graph, "MD influencers");
    }

    fn refresh(&mut self, updated: u8, reset_inputs: u8) {
        let active = self.active;
        for i in masters(updated) {
            self.refresh_source(i);
        }
        for i in masters(reset_inputs) {
            let reset = &self.island.board.state.reset[i];
            self.pending_resets =
                self.pending_resets & !(1 << i) | (u8::from(reset.level != reset.seen) << i);
        }
        // Change passes include every pending receiver in reset_inputs.
        if reset_inputs != 0 {
            self.scheduling.reset_deadline = self.live_reset_deadline();
        }
        if active != self.active {
            self.close_inactive();
        }
    }

    fn refresh_source(&mut self, i: usize) {
        #[cfg(feature = "x32-bench")]
        if X::STRUCTURAL {
            self.exec
                .structural(crate::structural::Record::Count("md.source_refreshes", 1));
        }
        let s = &self.island.board.state;
        let bit = 1 << i;
        if PBC && i != usize::from(SOUND) {
            debug_assert_eq!(s.mode[i], Mode::Dormant);
            debug_assert_eq!(s.transactions[i].phase(), RecordPhase::Idle);
            return;
        }
        let dormant = s.mode[i] == Mode::Dormant;
        self.scheduling.floor_sensitive &= !bit;
        if E::HAS_CHANGES && i > usize::from(SOUND) {
            let reset = &s.reset[i];
            let pending =
                reset.edge_id != s.decided[i] || (reset.seen == 0 && s.awaiting_release[i]);
            self.scheduling.device_reset_wakes =
                self.scheduling.device_reset_wakes & !bit | (u8::from(dormant && pending) << i);
        }
        // A device can time an open effect in its change hook. Refresh
        // copies that effect as well as a grant retained by a sleeper.
        if dormant {
            self.scheduling.wakes[i] = self.dormant_source(i);
            if self.scheduling.wakes[i] != NEVER {
                self.scheduling.floor_sensitive |= bit;
            }
            if self.scheduling.wakes[i] == NEVER {
                self.active &= !bit;
                let pending = s.transactions[i].pending_effect();
                self.effect_deadlines[i] = pending.unwrap_or(NEVER);
                let pending = pending.is_some();
                self.scheduling.dormant_effects =
                    self.scheduling.dormant_effects & !bit | (u8::from(pending) << i);
                return;
            }
        }
        self.effect_deadlines[i] = s.transactions[i].pending_effect().unwrap_or(NEVER);
        self.active |= bit;
        self.scheduling.dormant_effects &= !bit;
    }

    fn close_inactive(&mut self) {
        self.scheduling.influencers =
            core::array::from_fn(|i| self.table.influencers(master_id(i)));
        if N > 2 {
            // Inactive masters have no own bound below the horizon. Eliminate
            // them from the graph, retaining each path through them to a live
            // source. This preserves the wake chain in ADR-0002 §5.1.
            let present = u8::MAX >> (8 - N);
            for i in masters(present & !self.active) {
                let peers = self.scheduling.influencers[i];
                for set in &mut self.scheduling.influencers {
                    if *set & (1 << i) != 0 {
                        #[cfg(test)]
                        self.exec.path_hit(SchedulerPath::InactiveInfluencers);
                        *set |= peers;
                    }
                }
            }
        }
    }

    fn now(&self, i: usize) -> u64 {
        match i {
            0 if E::DEFER_TAIL && self.scheduling.deferred_cpus & (1 << MAIN) != 0 => self
                .island
                .main
                .skipped_now(self.scheduling.deferred_until - 1),
            1 if E::DEFER_TAIL && self.scheduling.deferred_cpus & (1 << SOUND) != 0 => self
                .island
                .sound
                .skipped_now(self.scheduling.deferred_until - 1),
            0 => self.island.main.now(),
            1 => self.island.sound.now(),
            _ => self.extension.now(i),
        }
    }

    fn skip(&mut self, i: usize, to: u64) {
        match i {
            0 => self.island.main.skip_to(to),
            1 => self.island.sound.skip_to(to),
            _ => self.extension.skip(i, to),
        }
    }

    #[allow(clippy::unused_self)] // Structural builds record this query on the execution.
    fn align(&self, i: usize, edge: u64) -> u64 {
        #[cfg(feature = "x32-bench")]
        if X::STRUCTURAL {
            self.exec
                .structural(crate::structural::Record::Count("md.grid_alignments", 1));
        }
        align_clock(E::RECEIVERS[i].clock, edge)
    }

    #[inline]
    fn offer(&self, i: usize) -> u64 {
        let value = self.offer_uncounted(i);
        #[cfg(feature = "x32-bench")]
        if X::STRUCTURAL {
            self.exec.structural(crate::structural::Record::Query(
                match i {
                    0 => "scheduler.offer.0",
                    1 => "scheduler.offer.1",
                    2 => "scheduler.offer.2",
                    3 => "scheduler.offer.3",
                    4 => "scheduler.offer.4",
                    5 => "scheduler.offer.5",
                    6 => "scheduler.offer.6",
                    7 => "scheduler.offer.7",
                    _ => unreachable!("master slot"),
                },
                [value, i as u64, 0, 0],
            ));
        }
        value
    }

    fn offer_uncounted(&self, i: usize) -> u64 {
        let s = &self.island.board.state;
        let reset = s.reset[i].async_input(&E::RECEIVERS[i]);
        if reset.edge_id == s.decided[i] {
            return NEVER;
        }
        let now = self.now(i);
        let at = self.align(i, reset.since.max(self.settled[i]).max(now).max(self.at));
        if reset.released.is_none_or(|edge| at <= edge.max(now)) {
            at
        } else {
            NEVER
        }
    }

    fn sound_halt_samples(&self) -> bool {
        self.island.sound.halted()
            && !self.island.sound.busack()
            && self.island.board.state.reset[1].seen == 0
    }

    fn dormant_source(&self, i: usize) -> u64 {
        let value = self.dormant_source_uncounted(i);
        #[cfg(feature = "x32-bench")]
        if X::STRUCTURAL {
            self.exec
                .structural(crate::structural::Record::InstanceQuery(
                    "scheduler.dormant_source",
                    u8::try_from(i).unwrap(),
                    [value, 0, 0, 0],
                ));
        }
        value
    }
    fn dormant_source_uncounted(&self, i: usize) -> u64 {
        let s = &self.island.board.state;
        let offer = self.offer(i);
        let reset = &s.reset[i];
        let release = reset.seen == 0 && s.awaiting_release[i];
        let wake = match i {
            0 => s.main_wake,
            1 => s.sound_wake,
            _ => None,
        };
        if !release && wake.is_none() {
            return offer;
        }
        let now = self.now(i);
        let at = now.max(self.at);
        let release = if release {
            at.max(reset.seen_at)
        } else {
            NEVER
        };
        let wake = wake.map_or(NEVER, |edge| {
            let at = at.max(edge);
            if i == usize::from(SOUND) && self.sound_halt_samples() {
                // Bus request is sampled on a dummy M1 boundary,
                // every four T, and sees the previous level at equality.
                let stride = 4 * Z;
                now.saturating_add(
                    at.saturating_sub(now)
                        .div_ceil(stride)
                        .saturating_mul(stride),
                )
            } else {
                at
            }
        });
        offer.min(release).min(wake)
    }

    #[allow(clippy::inline_always)] // Keep the running case in each source-selection site.
    #[inline(always)]
    fn source(&self, i: usize) -> (u64, bool) {
        let value = self.source_uncounted(i);
        #[cfg(feature = "x32-bench")]
        if X::STRUCTURAL {
            self.exec.structural(crate::structural::Record::Query(
                match i {
                    0 => "scheduler.source.0",
                    1 => "scheduler.source.1",
                    2 => "scheduler.source.2",
                    3 => "scheduler.source.3",
                    4 => "scheduler.source.4",
                    5 => "scheduler.source.5",
                    6 => "scheduler.source.6",
                    7 => "scheduler.source.7",
                    _ => unreachable!("master slot"),
                },
                [value.0, u64::from(value.1), i as u64, 0],
            ));
        }
        value
    }

    fn source_uncounted(&self, i: usize) -> (u64, bool) {
        let state = &self.island.board.state;
        let record = &state.transactions[i];
        // A running master can take an earlier reset offer only on a granted Pin.
        if state.mode[i] == Mode::Running
            && !(record.phase() == RecordPhase::Granted && record.req().kind == CycleKind::Pin)
        {
            #[cfg(test)]
            self.exec.path_hit(SchedulerPath::RunningSource);
            return (self.now(i).max(self.at), false);
        }
        #[cfg(test)]
        self.exec.path_hit(SchedulerPath::GeneralSource);
        self.general_source(i)
    }

    #[inline(never)]
    fn general_source(&self, i: usize) -> (u64, bool) {
        let value = self.general_source_uncounted(i);
        #[cfg(feature = "x32-bench")]
        if X::STRUCTURAL {
            self.exec
                .structural(crate::structural::Record::InstanceQuery(
                    "scheduler.general_source",
                    u8::try_from(i).unwrap(),
                    [value.0, u64::from(value.1), 0, 0],
                ));
        }
        value
    }
    fn general_source_uncounted(&self, i: usize) -> (u64, bool) {
        if PBC && i != usize::from(SOUND) {
            return (NEVER, false);
        }
        let s = &self.island.board.state;
        match s.mode[i] {
            Mode::Running => {
                let at = self.now(i).max(self.at);
                let record = &s.transactions[i];
                let reset = s.reset[i].async_input(&E::RECEIVERS[i]);
                // A pending, unapplied Pin has no physical occupancy. The
                // 68000 can revoke it on a capture before its effect.
                if record.phase() == RecordPhase::Granted
                    && record.req().kind == CycleKind::Pin
                    && reset.edge_id != s.decided[i]
                {
                    let offer = self.align(
                        i,
                        reset
                            .since
                            .max(self.settled[i])
                            .max(self.at)
                            .max(record.timing().grant),
                    );
                    return (at.min(offer), false);
                }
                (at, false)
            }
            Mode::Waiting => {
                let at = self.now(i).max(self.at);
                let record = &s.transactions[i];
                let grant = if record.phase() == RecordPhase::Posted {
                    let req = record.req();
                    earliest(
                        self.island.board,
                        req,
                        self.extension
                            .route(self.island.board.route_profile(req, PBC), req),
                        at,
                        E::RECEIVERS[i].clock,
                    )
                } else {
                    NEVER
                };
                let offer = self.offer(i);
                let ready = s.open_ready[i].map_or(NEVER, |ready| at.max(ready));
                let resume = if record.phase() == RecordPhase::Effected {
                    at
                } else {
                    ready
                };
                (grant.min(offer).min(resume), grant < offer.min(resume))
            }
            Mode::Dormant => (self.scheduling.wakes[i], false),
        }
    }

    /// The release of an already granted cycle is independent of Posted
    /// arbitration. An inline result can leave only the reservation behind.
    fn start_frontier(&self, i: usize) -> u64 {
        let value = self.start_frontier_uncounted(i);
        #[cfg(feature = "x32-bench")]
        if X::STRUCTURAL {
            self.exec
                .structural(crate::structural::Record::InstanceQuery(
                    "scheduler.start_frontier",
                    u8::try_from(i).unwrap(),
                    [value, 0, 0, 0],
                ));
        }
        value
    }
    fn start_frontier_uncounted(&self, i: usize) -> u64 {
        let state = &self.island.board.state;
        let now = self.now(i).max(self.at);
        let record = &state.transactions[i];
        match record.phase() {
            RecordPhase::Posted => now.max(record.req().request.edge),
            RecordPhase::Granted if record.req().kind == CycleKind::Pin => {
                // A reset can revoke a pending Pin before its effect,
                // which is what Master::now reports in Finish.
                self.at.max(record.timing().grant)
            }
            RecordPhase::Granted | RecordPhase::Effected => {
                record.timing().end.map_or(now, |end| end.max(now))
            }
            RecordPhase::Idle => state
                .reservations
                .iter()
                .filter(|arbiter| arbiter.owner == Some(master_id(i)))
                .filter_map(|arbiter| arbiter.end)
                .fold(now, u64::max),
        }
    }

    fn semantic_deadline(&self) -> u64 {
        let value = self.semantic_deadline_uncounted();
        #[cfg(feature = "x32-bench")]
        if X::STRUCTURAL {
            self.exec
                .structural(crate::structural::Record::InstanceQuery(
                    "scheduler.semantic_deadline",
                    u8::MAX,
                    [value, 0, 0, 0],
                ));
        }
        value
    }
    fn semantic_deadline_uncounted(&self) -> u64 {
        if E::HAS_CHANGES {
            self.extension
                .semantic_deadline(DeviceView::from_board(self.island.board), self.at)
        } else {
            NEVER
        }
    }

    /// An overclocked 68000 reaches the effect of its cycle earlier.
    fn cycle_lead(&self, writer: usize, stock: u64) -> u64 {
        match &self.island.board.overclock {
            Some(overclock) if writer == usize::from(MAIN) => overclock.lead(),
            _ => stock,
        }
    }

    fn input_floor(
        &self,
        i: usize,
        input: Input,
        change: u64,
        device: u64,
        for_effect: bool,
    ) -> u64 {
        let state = &self.island.board.state;
        let mut floor = self.exec.target.min(state.host[0].at);
        if input.device() {
            floor = floor.min(device);
        }
        if !E::RESET_SOURCE_IS_BOARD_ONLY {
            // An extension without declarations may drive any CPU input.
            floor = floor.min(change);
            for writer in masters(self.active & !CPUS) {
                floor = floor.min(self.at.max(self.now(writer)));
            }
        }
        if let Some(lead) = input.cycle_lead(i ^ 1) {
            let writer = i ^ 1;
            let mut start = self.start_frontier(writer);
            if input == Input::SoundReset && for_effect && state.mode[writer] == Mode::Dormant {
                let wake = self.scheduling.wakes[writer].min(self.semantic_deadline());
                start = start.max(wake);
            }
            let lead = self.cycle_lead(writer, lead);
            floor = floor.min(start.saturating_add(lead));
            for writer in 0..2 {
                let record = &state.transactions[writer];
                if let Some(edge) = record.pending_effect()
                    && input.may_change(state.route(writer).target, record.req().kind)
                {
                    floor = floor.min(edge);
                }
            }
        }
        floor
    }

    #[cold]
    fn audit_floors(&mut self, change: u64) -> u64 {
        let at = self.at;
        let epoch_end = self.exec.target.min(self.island.board.state.host[0].at);
        let device = self.semantic_deadline();
        self.scheduling
            .floor_audit
            .device
            .extend(at, device.min(epoch_end));
        for i in 0..N {
            let start = self.start_frontier(i).min(epoch_end);
            // The start frontier is monotone within an epoch. A stop request
            // can lower the exclusive ceiling, which ends the epoch early and
            // bounds every earlier promise.
            let previous = self.scheduling.floor_audit.starts[i];
            if previous.excludes(at) && start < previous.floor.min(epoch_end) {
                self.exec.audit_access(
                    crate::Storage::BusControl,
                    master_id(i),
                    at,
                    crate::AuditDeclaration::StartFrontier {
                        pass: previous.pass,
                        floor: previous.floor,
                    },
                );
            }
            self.scheduling.floor_audit.starts[i].extend(at, start);
        }
        for (i, inputs) in Input::FOR_CPU.into_iter().enumerate() {
            for &input in inputs {
                let mut floor = self.input_floor(i, input, change, device, false);
                if let Some(lead) = input.cycle_lead(i) {
                    // A future grant of the receiver can lower its batch
                    // limit. Promise only as far as such an effect here.
                    let lead = self.cycle_lead(i, lead);
                    floor = floor.min(self.start_frontier(i).saturating_add(lead));
                }
                self.scheduling.floor_audit.changes[input as usize].extend(at, floor);
            }
        }
        device
    }

    fn audit_inputs(&self) -> [Received; Input::ALL.len()] {
        let state = &self.island.board.state;
        let [ipl, int] = self.extension.interrupts();
        let after = self.at.saturating_add(1);
        let reset = |i: usize| Received {
            level: state.reset[i].level,
            since: state.reset[i].changed_at.edge,
            edge_id: 0,
        };
        [
            reset(0),
            ipl.sample(after),
            reset(1),
            state.busreq.sample(&TIMEBASE, &BUSREQ, after),
            int.sample(after),
            self.extension.pbc_pause(),
        ]
    }

    fn live_reset_deadline(&self) -> u64 {
        let value = self.live_reset_deadline_uncounted();
        #[cfg(feature = "x32-bench")]
        if X::STRUCTURAL {
            self.exec
                .structural(crate::structural::Record::InstanceQuery(
                    "scheduler.live_reset_deadline",
                    u8::MAX,
                    [value, 0, 0, 0],
                ));
        }
        value
    }
    fn live_reset_deadline_uncounted(&self) -> u64 {
        let s = &self.island.board.state;
        let mut next = NEVER;
        for i in masters(self.pending_resets) {
            next = next.min(
                s.reset[i]
                    .next_transition(&TIMEBASE, &E::RECEIVERS[i])
                    .unwrap_or(NEVER),
            );
        }
        next
    }

    // Independent of the exclusive peer/target limit on this entry.
    #[cfg(feature = "serial-measurement")]
    fn change_bound(&self) -> Bound {
        let board = &self.island.board.state;
        let mut bound = Bound::UNBOUNDED;
        bound.include(board.host[0].at, Bound::HOST);
        bound.include(self.semantic_deadline(), Bound::DEVICE);
        bound.include(self.device_deadline.unwrap_or(NEVER), Bound::DEVICE);
        bound.include(board.ack_pending.at, Bound::LINE);
        bound.include(self.scheduling.reset_deadline, Bound::LINE);
        for (i, &edge) in self.effect_deadlines.iter().enumerate() {
            bound.include(edge, Bound::EFFECT | (1 << i));
        }
        bound
    }

    #[inline]
    fn next_change(&mut self) -> u64 {
        let value = self.next_change_uncounted();
        #[cfg(feature = "x32-bench")]
        if X::STRUCTURAL {
            self.exec.structural(crate::structural::Record::Query(
                "scheduler.next_change",
                [value, 0, 0, 0],
            ));
        }
        value
    }

    #[inline]
    fn defer_devices(&self) -> bool {
        (!X::OBSERVED || (!X::Obs::BUS_STREAMS && !self.island.board.svp))
            && !self.exec.exact()
            && !self.exec.checking_ties()
    }

    fn next_change_uncounted(&mut self) -> u64 {
        let board = &self.island.board.state;
        let mut next = board.host[0].at.min(board.ack_pending.at);
        next = next
            .min(self.effect_deadlines[0])
            .min(self.effect_deadlines[1]);
        if N > 2 {
            for &effect in &self.effect_deadlines[2..] {
                next = next.min(effect);
            }
        }
        next = next.min(self.scheduling.reset_deadline);
        #[cfg(test)]
        self.check_deadlines(next);
        if E::HAS_CHANGES {
            let device = if let Some(deadline) = self.device_deadline {
                deadline
            } else {
                // Both the observer and the exact schedule keep every edge.
                // An observer without bus streams matches CPU probes only,
                // so quiet dots may batch like Play; SVP boards stay
                // non-deferred because `next_change(..., true)` skips
                // `svp.next_edge()`.
                let deferred = self.defer_devices();
                #[cfg(feature = "x32-bench")]
                let deadline = if X::STRUCTURAL {
                    self.extension.next_change_with_queries(
                        DeviceView::from_board(self.island.board),
                        self.at,
                        deferred,
                        self.exec.query_hook(u8::MAX),
                    )
                } else {
                    self.extension.next_change(
                        DeviceView::from_board(self.island.board),
                        self.at,
                        deferred,
                    )
                };
                #[cfg(not(feature = "x32-bench"))]
                let deadline = self.extension.next_change(
                    DeviceView::from_board(self.island.board),
                    self.at,
                    deferred,
                );
                if self.extension.cache_device_deadline() {
                    self.device_deadline = Some(deadline);
                }
                deadline
            };
            next = next.min(device);
        }
        next
    }

    #[cfg(test)]
    fn check_deadlines(&self, selected: u64) {
        use deadline_coverage::Piece;

        let board = &self.island.board.state;
        let mut reference = board.host[0].at.min(board.ack_pending.at);
        let mut check = |piece, cached, live| {
            assert_eq!(cached, live, "{piece:?} at {}", self.at);
            reference = reference.min(live);
            if !X::STEPPED && cached != NEVER {
                deadline_coverage::hit(piece);
            }
        };
        // A missing refresh can leave both the pending mask and the cached
        // deadline stale. Read the receivers directly for this comparison.
        let reset = board
            .reset
            .iter()
            .zip(&E::RECEIVERS)
            .filter(|(reset, _)| reset.level != reset.seen)
            .filter_map(|(reset, receiver)| reset.next_transition(&TIMEBASE, receiver))
            .min()
            .unwrap_or(NEVER);
        check(Piece::Reset, self.scheduling.reset_deadline, reset);
        let eligible = self.active | self.scheduling.dormant_effects;
        for i in 0..N {
            let live = if eligible & (1 << i) == 0 {
                NEVER
            } else {
                board.transactions[i].pending_effect().unwrap_or(NEVER)
            };
            let path = match i {
                0 => Piece::MainEffect,
                1 => Piece::SoundEffect,
                _ => Piece::DeviceEffect,
            };
            check(path, self.effect_deadlines[i], live);
        }
        assert_eq!(selected, reference, "selected change edge at {}", self.at);
    }

    #[allow(clippy::too_many_lines)] // Keep the ordered scheduler stages together.
    fn change(&mut self, edge: u64, audit_deadline: Option<u64>) {
        #[cfg(feature = "x32-bench")]
        if E::PLAY_CENSUS && X::STRUCTURAL {
            self.exec
                .structural(crate::structural::Record::Count("md.p1.change_passes", 1));
            let device = self.device_deadline.unwrap_or_else(|| {
                self.extension.next_change(
                    DeviceView::from_board(self.island.board),
                    self.at,
                    self.defer_devices(),
                )
            });
            if device == edge {
                self.exec
                    .structural(crate::structural::Record::Count("md.p1.change.device", 1));
            }
            if self.island.board.state.host[0].at == edge {
                self.exec
                    .structural(crate::structural::Record::Count("md.p1.change.host", 1));
            }
        }
        let board = &mut *self.island.board;
        let mut reset_inputs = self.pending_resets;
        let mut updated = settle_reset_sources(
            &mut board.state.reset,
            &E::RECEIVERS,
            self.pending_resets,
            edge,
            |i, seen, resets| {
                if i == usize::from(SOUND) && seen == 0 && resets[i].seen != 0 {
                    self.extension.sound_reset(self.exec.exec.hooks(), edge);
                }
            },
        );
        if PBC && board.state.host[0].at == edge {
            Self::host_changes(board, self.extension, self.exec, edge);
            reset_inputs = u8::MAX >> (8 - N);
        }
        self.extension
            .before_samples(self.exec.exec.md_device_hooks(), edge);
        if PBC && self.extension.stopped() {
            return;
        }
        let mut responses = DeviceResponses::<_, N, PBC>(&mut *self.extension);
        let mut effects = [None; N];
        let candidates = self.active | self.scheduling.dormant_effects;
        if candidates & (1 << MAIN) != 0 {
            effects[0] = Effect::at(board, &mut responses, self.exec, 0, edge);
        }
        if candidates & (1 << SOUND) != 0 {
            effects[1] = Effect::at(board, &mut responses, self.exec, 1, edge);
        }
        if N > 2 {
            for i in masters(candidates & !CPUS) {
                effects[i] = Effect::at(board, &mut responses, self.exec, i, edge);
            }
        }
        let reverse = board.config.reverse_priority;
        let order = |i| if reverse { N - 1 - i } else { i };
        for effect in (0..N).map(order).filter_map(|i| effects[i]) {
            #[cfg(feature = "x32-bench")]
            if X::STRUCTURAL {
                self.exec.structural(crate::structural::Record::MdCensus {
                    kind: "change",
                    slot: effect.req.master,
                    owner: effect.req.master,
                    class: census_class(
                        self.decode,
                        board.internal_boot(),
                        effect.route,
                        &effect.req,
                    ),
                    phase: "applied",
                });
            }
            trace(
                self.exec,
                &effect.req,
                effect.route,
                Class::Sample,
                edge,
                effect.data,
                effect.status,
            );
        }
        if board.state.host[0].at == edge {
            Self::host_changes(board, self.extension, self.exec, edge);
            reset_inputs = u8::MAX >> (8 - N);
        }
        let ack = board.state.ack_pending;
        if ack.at == edge {
            board
                .state
                .busack
                .drive(&TIMEBASE, &BUSREQ, u8::from(ack.asserted), Time::md(edge));
            if X::OBSERVED && X::Obs::MD_EVENTS {
                let mut fact = obs::ObservationFact::new(
                    obs::CLAIM_Z80_GRANT,
                    obs::KIND_Z80_BUS_GRANT,
                    obs::SOURCE_Z80_OWNERSHIP,
                    obs::SOURCE_M68000,
                    Time::md(edge),
                    obs::Cause::Device,
                    obs::Detail::Ownership {
                        asserted: ack.asserted,
                        decision: Some(Time::md(ack.at)),
                    },
                );
                fact.stage = obs::Stage::BusackDrive;
                fact.phase = obs::Phase::Effect;
                fact.initiator = Some(obs::SOURCE_Z80);
                if let Some(observer) = self.exec.exec.observer() {
                    observer.md_fact(fact);
                }
            }
            board.state.ack_pending = PinChange::NONE;
        }
        let mut device_delivered = false;
        for effect in (0..N).map(order).filter_map(|i| effects[i]) {
            trace(
                self.exec,
                &effect.req,
                effect.route,
                Class::Change,
                edge,
                effect.data,
                effect.status,
            );
            if X::Obs::RULE_EVENTS
                && matches!(
                    effect.route.target,
                    Target::VdpData
                        | Target::VdpStatus
                        | Target::Psg
                        | Target::Ym
                        | Target::Autovector
                )
                && let Some(observer) = self.exec.exec.observer()
            {
                let regs = match effect.req.master {
                    MAIN => Some(
                        self.island
                            .main
                            .registers()
                            .sample(Some(self.island.main.debug_pc() & 0x00ff_ffff)),
                    ),
                    SOUND => Some(self.island.sound.state().regs.sample()),
                    _ => None,
                };
                observer.md_registers(regs);
            }
            Self::apply_effect(board, self.extension, self.exec, effect, edge);
            if audit_deadline.is_some() {
                let target = effect.route.target;
                let kind = effect.req.kind;
                device_delivered |=
                    Input::Ipl.may_change(target, kind) || Input::Int.may_change(target, kind);
            }
            self.scheduling.dormant_effects &= !(1 << effect.req.master);
            self.effect_deadlines[usize::from(effect.req.master)] = NEVER;
            match effect.route.target {
                Target::Reset => reset_inputs |= 1 << SOUND,
                Target::BusRequest => updated |= 1 << SOUND,
                _ => {}
            }
        }
        self.observe_irq_edges(edge);
        if E::HAS_CHANGES {
            if let Some(deadline) = audit_deadline
                && device_delivered
            {
                // A delivered cycle ends the standalone promise before the
                // hook (ADR-0009 §8). The dependency floors still bind.
                self.scheduling.floor_audit.device = Promise::default();
                if self.semantic_deadline() < deadline {
                    for input in [Input::Ipl, Input::Int] {
                        self.scheduling.floor_audit.changed(self.exec, input, edge);
                    }
                }
            }
            let device_updates = self.device_change(edge);
            self.observe_irq_edges(edge);
            updated |= device_updates;
            if !E::RESET_SOURCE_IS_BOARD_ONLY {
                reset_inputs |= device_updates;
            }
            self.device_deadline = None;
        }
        if updated | reset_inputs != 0 {
            self.refresh(updated, reset_inputs);
        }
    }

    fn apply_effect(
        board: &mut BoardState<N>,
        extension: &mut E,
        exec: &mut Execution<'_, X>,
        effect: Effect,
        edge: u64,
    ) {
        let lines = |board: &BoardState<N>| {
            (
                board.state.busreq,
                board.state.busack,
                board.state.reset,
                board.state.pin,
            )
        };
        let schedules = |board: &BoardState<N>, extension: &E| {
            (
                extension.next_change(DeviceView::from_board(board), edge, false),
                board.state.ack_pending.at,
                board.state.sound_wake,
                board.state.main_wake,
            )
        };
        let audit = (exec.audit() && effect.entry.object.is_some()).then(|| {
            (
                lines(board),
                board.effect_map_inputs(),
                schedules(board, extension),
            )
        });

        effect.apply(
            board,
            &mut DeviceResponses::<_, N, PBC>(extension),
            exec,
            edge,
        );
        // The back door only drives the line. The drive site below is what
        // must report it (ADR-0008 test 7b).
        #[cfg(test)]
        if extension.storage_backdoor(effect.route, &effect.req) {
            board.storage_backdoor(edge);
        }

        if let Some((before_lines, before_map, before_deadlines)) = audit {
            let error = if before_lines != lines(board) {
                Some(crate::AuditDeclaration::Drive)
            } else if before_map != board.effect_map_inputs() {
                Some(crate::AuditDeclaration::DecodeInput)
            } else if before_deadlines != schedules(board, extension) {
                Some(crate::AuditDeclaration::Deadline)
            } else {
                None
            };
            if let Some(error) = error {
                let storage = if error == crate::AuditDeclaration::Drive {
                    crate::Storage::BusControl
                } else {
                    crate::Storage::BoardLatches
                };
                exec.audit_access(storage, effect.req.master, edge, error);
            }
        }
    }

    fn device_change(&mut self, edge: u64) -> u8 {
        let bursts = E::DMA_BURSTS
            && !cfg!(feature = "md-play-reference")
            && !X::OBSERVED
            && !X::STEPPED
            && !X::COUNTED
            && !self.exec.audit()
            && self.defer_devices();
        let fence = if bursts {
            self.exec.target.min(self.island.board.state.host[0].at)
        } else {
            0
        };
        let mut edges = DeviceEdges {
            board: self.island.board,
            at: edge,
            receivers: &E::RECEIVERS,
            own_master: E::OWN_MASTER,
            exact: self.exec.exact(),
            fence,
            svp: None,
            #[cfg(test)]
            foreign: E::FOREIGN_STORAGE,
            #[cfg(test)]
            invalid_access: None,
            updated: 0,
        };
        // A more conservative declaration does not break a live promise.
        // Compare the hook's changes with the promise made at its pass.
        let before =
            (self.exec.audit() && self.scheduling.floor_audit.device.excludes(edge)).then(|| {
                (
                    self.extension
                        .interrupts()
                        .map(|line| line.sample(edge.saturating_add(1))),
                    edges.board.state.open_ready,
                )
            });
        self.extension
            .change(self.exec.exec.md_device_hooks(), &mut edges);
        if X::OBSERVED {
            if let Some(svp) = edges.svp.take() {
                svp.deliver(self.exec, edge);
            }
        }
        if let Some((lines, ready)) = before
            && (lines
                != self
                    .extension
                    .interrupts()
                    .map(|line| line.sample(edge.saturating_add(1)))
                || ready != edges.board.state.open_ready)
        {
            let Promise { pass, floor } = self.scheduling.floor_audit.device;
            self.exec.audit_access(
                crate::Storage::VdpPort,
                E::OWN_MASTER.unwrap_or(u8::MAX),
                edge,
                crate::AuditDeclaration::SemanticDeadline { pass, floor },
            );
        }
        #[cfg(test)]
        if let Some(object) = edges.invalid_access {
            self.exec.audit_access(
                object.storage(),
                E::OWN_MASTER.unwrap_or(u8::MAX),
                edge,
                crate::AuditDeclaration::ForeignAccess,
            );
        }
        if X::OBSERVED
            && X::Obs::BUS_STREAMS
            && let Some(event) = self.extension.observation(edge)
        {
            self.exec.event(super::chips::DMA, &event);
        }
        // A device can move its own clock in a change hook while it
        // remains asleep. A reset offer or release depends on that clock.
        let mut updated = edges.updated | self.scheduling.device_reset_wakes;
        let after = edge.saturating_add(1);
        let [ipl, int] = self.extension.interrupts();
        if !PBC
            && self.island.board.state.mode[0] == Mode::Dormant
            && ipl.changes_at(edge)
            && ipl.sample(after).level > ipl.sample(edge).level
        {
            self.island.board.state.main_wake = Some(self.align(0, after));
            updated |= 1 << MAIN;
        }
        if int.changes_at(edge)
            && int.sample(edge).level == 0
            && int.sample(after).level != 0
            && self.sound_halt_samples()
        {
            self.island.board.state.sound_wake = Some(self.align(1, after));
            updated |= 1 << SOUND;
        }
        updated
    }

    #[cold]
    fn host_changes(
        board: &mut BoardState<N>,
        ext: &mut E,
        exec: &mut Execution<'_, X>,
        edge: u64,
    ) {
        let mut host_order = 0;
        while board.state.host[0].at == edge {
            if let Some(event) = board.state.pop_host() {
                if let Some(input) = event.input {
                    if ext.host_input(
                        exec.exec.md_hooks(|| obs::Cause::Host(host_order)),
                        input,
                        edge,
                    ) && X::OBSERVED
                    {
                        exec.event(
                            MAIN,
                            &Event::HostInput {
                                port: input.port as u8,
                                payload: input.record.bytes(),
                                at: edge,
                                order: host_order,
                            },
                        );
                    }
                    host_order += 1;
                    continue;
                }
                if let Some(asserted) = ext.system_reset_level(event.asserted, edge) {
                    board.host_reset(super::board::HostChange { asserted, ..event });
                    if asserted {
                        ext.host_reset(edge);
                        if X::OBSERVED
                            && X::Obs::MD_LATCHES
                            && let Some(observer) = exec.exec.observer()
                        {
                            observer.md_latches(board.debug_latches(ext.debug_sram_gate()));
                        }
                    }
                }
                for (i, receiver) in E::RECEIVERS
                    .iter()
                    .enumerate()
                    .skip(2)
                    .filter(|_| E::HOST_RESET_EXTRAS)
                {
                    if board.state.reset[i].level != u8::from(event.asserted) {
                        board.state.reset[i].drive(
                            &TIMEBASE,
                            receiver,
                            u8::from(event.asserted),
                            Time::md(edge),
                        );
                    }
                }
                if X::OBSERVED {
                    exec.apply(
                        Resource::Board as u16,
                        &Apply {
                            source: SourceId::Host,
                            class: Class::Change,
                            at: Time::md(edge),
                            order: host_order,
                            addr: 0,
                            written: u32::from(event.asserted),
                            sampled: 0,
                            status: CycleStatus::Ok,
                        },
                    );
                }
                host_order += 1;
            }
        }
    }

    #[inline]
    fn frontier(&self, first: usize, sources: &[(u64, bool); N], change: u64) -> u64 {
        let value = self.frontier_uncounted(first, sources, change);
        #[cfg(feature = "x32-bench")]
        if X::STRUCTURAL {
            self.exec
                .structural(crate::structural::Record::InstanceQuery(
                    "scheduler.frontier",
                    u8::try_from(first).unwrap(),
                    [value, 0, 0, 0],
                ));
        }
        value
    }

    fn frontier_uncounted(&self, first: usize, sources: &[(u64, bool); N], change: u64) -> u64 {
        let horizon = change.min(self.exec.target);
        if N == 2 && !X::STEPPED {
            return horizon.min(sources[first ^ 1].0);
        }
        let peers = self.scheduling.influencers[first] & self.active & !(1 << first);
        if N == 2 || self.active & !CPUS == 0 {
            let other = first ^ 1;
            return if peers & (1 << other) == 0 {
                horizon
            } else {
                horizon.min(sources[other].0)
            };
        }
        let mut frontiers = [horizon; N];
        for i in masters(self.active & !(1 << first)) {
            frontiers[i] = sources[i].0.min(horizon);
        }

        // Close the bounds of posted, open and dormant masters over
        // the remaining influence graph. A path back to the caller is
        // handled by that caller's own bus port and its dynamic bound.
        for _ in 1..N {
            let mut changed = false;
            for i in masters(self.active & !(1 << first)) {
                if self.island.board.state.mode[i] == Mode::Running {
                    continue;
                }
                let influencers = self.scheduling.influencers[i] & self.active;
                let bound =
                    masters(influencers).fold(frontiers[i], |bound, j| bound.min(frontiers[j]));
                changed |= bound < frontiers[i];
                frontiers[i] = bound;
            }
            if !changed {
                break;
            }
        }

        masters(peers).fold(horizon, |bound, i| bound.min(frontiers[i]))
    }

    pub fn run(self) {
        self.run_with_policy::<true>();
    }

    pub(crate) fn run_with_policy<const LOOKAHEAD: bool>(self) {
        self.run_window::<LOOKAHEAD>();
    }

    #[cfg(feature = "serial-measurement")]
    fn measure_frontiers(&mut self, sources: &[(u64, bool); N]) {
        self.exec
            .measure(self.at, Mark::MChanges(self.change_bound()));
        let mut floor = Bound::UNBOUNDED;
        for i in masters(self.active) {
            floor.include(sources[i].0, 1 << i);
        }
        self.exec.measure(self.at, Mark::M(floor));
    }

    #[cfg(feature = "serial-measurement")]
    fn measure_change(&mut self, edge: u64, host: bool) {
        if host {
            self.exec.measure(edge, Mark::Host);
        }
        if self.device_deadline == Some(edge) {
            self.exec.measure(edge, Mark::Device);
        }
    }

    #[allow(clippy::too_many_lines)] // One ordered frontier, change and grant loop.
    pub(super) fn run_window<const LOOKAHEAD: bool>(mut self) -> u64 {
        let play_enabled = !cfg!(feature = "md-play-reference")
            && LOOKAHEAD
            && !X::OBSERVED
            && !X::STEPPED
            && !X::COUNTED
            && self.play_composition();
        let mut play_blocked = None;
        let mut general: Option<(u64, u64)> = None;
        loop {
            if let Some((from, why)) = general.take() {
                let ticks = self.at.saturating_sub(from);
                crate::counts::add(23, ticks);
                for bit in 0..12 {
                    if why & (1 << bit) != 0 {
                        crate::counts::add(48 + bit, ticks);
                    }
                }
                if why >> 12 & 1 != 0 {
                    crate::counts::add(45, ticks);
                    if why & 0xfff == 1 << 2 {
                        crate::counts::add(46, ticks);
                    }
                }
                if why >> 13 != 0 {
                    crate::counts::add(47, ticks);
                }
                if why == 0 {
                    crate::counts::add(60, ticks);
                }
            }
            let entered = self.at;
            #[cfg(any(debug_assertions, feature = "calendar-verify"))]
            self.check_scheduling();
            // A peer entry can settle a CPU during recovery from a loaded
            // image. Retry on the same modes that Play admits.
            if play_blocked.is_some_and(|i| self.play_cpu_ready(i)) {
                play_blocked = None;
            }
            if play_enabled && play_blocked.is_none() && play::run(&mut self) {
                crate::counts::add(22, self.at.saturating_sub(entered));
                continue;
            }
            if play_enabled && play_blocked.is_none() {
                play_blocked = (0..2).find(|&i| !self.play_cpu_ready(i));
            }
            let mut sources = [(NEVER, false); N];
            if self.active & (1 << MAIN) != 0 {
                sources[0] = self.source(0);
            }
            if self.active & (1 << SOUND) != 0 {
                sources[1] = self.source(1);
            }
            let reverse = self.island.board.config.reverse_priority;
            // Discover starts before granting a posted request at equality.
            let key = |i| (sources[i], rank(master_id(i), reverse));
            let mut first = usize::from(key(1) < key(0));
            if N > 2 {
                for i in masters(self.active & !CPUS) {
                    sources[i] = self.source(i);
                    if (sources[i], rank(master_id(i), reverse))
                        < (sources[first], rank(master_id(first), reverse))
                    {
                        first = i;
                    }
                }
            }
            #[cfg(any(debug_assertions, feature = "calendar-verify"))]
            for (i, &source) in sources.iter().enumerate() {
                let expected = if self.island.board.state.mode[i] == Mode::Dormant {
                    if PBC && i != usize::from(SOUND) {
                        (NEVER, false)
                    } else {
                        (self.dormant_source_uncounted(i), false)
                    }
                } else {
                    self.general_source_uncounted(i)
                };
                assert_eq!(source, expected, "source {i} at {}", self.at);
            }
            let (at, grant) = sources[first];
            // A device stop is followed as a Ties scan: keep examining CPU
            // ties without retrying the device change that already failed.
            // Scan discovery uses the same device-stop treatment.
            let change = if X::OBSERVED && self.exec.checking_ties() && self.extension.stopped() {
                NEVER
            } else {
                self.next_change()
            };
            let edge = at.min(change);
            if play_enabled {
                let mut why = 0;
                for (bit, &(_, bad)) in self.play_rejections(change).iter().enumerate() {
                    why |= u64::from(bad) << bit;
                }
                let mode = &self.island.board.state.mode;
                why |= u64::from(mode[0] == Mode::Dormant) << 12;
                why |= u64::from(mode[1] == Mode::Dormant) << 13;
                general = Some((self.at, why));
            }
            #[cfg(feature = "serial-measurement")]
            if X::MEASURE {
                self.measure_frontiers(&sources);
            }
            // Changes (including host effects) precede the DSP on a tie.
            // Starts follow it. Nothing at the exclusive cut has happened.
            let private = if !X::OBSERVED && !self.exec.exact() && self.island.board.svp {
                let before = if at < change {
                    at.saturating_add(1)
                } else {
                    change
                };
                self.extension.advance_private(
                    self.exec.exec.hooks(),
                    DeviceView::from_board(self.island.board),
                    before.min(self.exec.target),
                )
            } else {
                NEVER
            };
            if edge >= self.exec.target {
                #[cfg(feature = "x32-bench")]
                if E::PLAY_CENSUS
                    && X::STRUCTURAL
                    && self.island.board.state.reservations[0].held_by(super::chips::DMA)
                {
                    self.exec.structural(crate::structural::Record::Count(
                        "md.p1.dma_hold_ticks",
                        self.exec.target - self.at,
                    ));
                }
                self.exec.check_frontier(edge);
                break;
            }
            debug_assert!(edge >= self.at);
            #[cfg(feature = "x32-bench")]
            if E::PLAY_CENSUS
                && X::STRUCTURAL
                && self.island.board.state.reservations[0].held_by(super::chips::DMA)
            {
                self.exec.structural(crate::structural::Record::Count(
                    "md.p1.dma_hold_ticks",
                    edge - self.at,
                ));
            }
            // An acquired bus or an open wait can span several Main service
            // periods without a new CPU request. Check at these wait edges too.
            if E::LIVE_CROSSINGS
                && E::PLAY_CENSUS
                && (self.island.board.state.reservations[0].held_by(super::chips::DMA)
                    || self.island.board.state.mode[0] == Mode::Waiting)
            {
                self.extension.md_wait(edge / M * M, self.exec);
            }
            self.at = edge;
            let audit = self.exec.audit();
            let audit_deadline = audit.then(|| self.audit_floors(change));
            if change <= at {
                let before = audit.then(|| self.audit_inputs());
                let host = self.island.board.state.host[0].at == edge;
                self.exec.verify_cut(edge);
                #[cfg(feature = "serial-measurement")]
                self.measure_change(edge, host);
                crate::counts::add(14, 1);
                self.change(edge, audit_deadline);
                play_blocked = None;
                self.exec.target = self.exec.target.min(self.extension.window_end());
                if let Some(before) = before {
                    if host || self.extension.stopped() {
                        self.scheduling.floor_audit.end_epoch();
                    } else {
                        let after = self.audit_inputs();
                        for input in Input::ALL {
                            if before[input as usize] != after[input as usize] {
                                self.scheduling.floor_audit.changed(self.exec, input, edge);
                            }
                        }
                    }
                }
                if self.extension.stopped() && !self.exec.checking_ties() {
                    self.exec.target = edge;
                    break;
                }
                continue;
            }

            // The DSP cannot drive either CPU's pins. During Play, CPU-local
            // work can cross DSP clocks. The port synchronizes shared grants
            // below, and effects still bound the next scheduler iteration.
            let deadline = if first < 2 && private > at {
                change
            } else {
                change.min(private)
            };
            let frontier = self.frontier(first, &sources, deadline);
            let bound = if at >= frontier || self.exec.exact() || grant {
                at.saturating_add(1).min(self.exec.target)
            } else {
                frontier
            };
            let horizon = if LOOKAHEAD {
                self.effect_horizon(first, change)
            } else {
                0
            };
            // Fix the CPU slot for the entire entry, including Port setup
            // and settlement. Additional masters share the indexed path.
            #[cfg(feature = "x32-bench")]
            if E::PLAY_CENSUS && X::STRUCTURAL && first < 2 {
                self.census_entry(change);
            }
            crate::counts::add(11 + first.min(2), 1);
            match first {
                0 => self.run_master::<0>(first, at, bound, grant, &sources, horizon),
                1 => self.run_master::<1>(first, at, bound, grant, &sources, horizon),
                _ => self.run_master::<2>(first, at, bound, grant, &sources, horizon),
            }
            if play_blocked == Some(first) {
                play_blocked = None;
            }
            if self.extension.crossing_posted() {
                return self.island.board.state.transactions[first]
                    .req()
                    .request
                    .edge
                    .max(at);
            }
        }

        let _tail = crate::profile::calendar_sample(
            self.exec.exec.hooks(),
            Stage::MdTail,
            self.exec.target,
        );
        let deferred =
            E::DEFER_TAIL && !cfg!(feature = "md-eager-tail") && !X::OBSERVED && !self.exec.exact();
        if E::HAS_CHANGES {
            if deferred {
                self.extension.advance_tail(
                    crate::profile::Inclusive(self.exec.exec.md_device_hooks()),
                    self.exec.target,
                );
                self.scheduling.deferred_until = self.exec.target;
            } else {
                self.extension.advance(
                    crate::profile::Inclusive(self.exec.exec.md_device_hooks()),
                    self.exec.target,
                );
                self.observe_irq_edges(self.exec.target);
                // Quiet-dot deferral during the main loop can jump past `target`,
                // hiding a quiet dot that lands exactly on `target`. Now that
                // `advance` has rendered all dots strictly before `target`,
                // recompute the non-deferred device edge so `Pass::Ties` still
                // runs for any `RenderError` landing on a quiet dot at `target`.
                if X::OBSERVED
                    && self.defer_devices()
                    && !self.exec.frontier_at_target
                    && !self.extension.stopped()
                {
                    let device = self.extension.next_change(
                        DeviceView::from_board(self.island.board),
                        self.exec.target,
                        false,
                    );
                    if device == self.exec.target {
                        self.exec.check_frontier(device);
                    }
                }
            }
        }
        // No phase at the target is part of this cut. Dormant clocks and
        // settled receiving stages reach their last edge before it.
        if let Some(last) = self.exec.target.checked_sub(1) {
            for (i, receiver) in E::RECEIVERS.iter().enumerate() {
                if self.island.board.state.mode[i] == Mode::Dormant {
                    if deferred && i < 2 {
                        self.scheduling.deferred_cpus |= 1 << i;
                        #[cfg(feature = "x32-bench")]
                        if X::STRUCTURAL {
                            self.exec.structural(crate::structural::Record::Count(
                                "md.dormant_clock_deferrals",
                                1,
                            ));
                        }
                    } else {
                        self.skip(i, last);
                    }
                }
                if deferred && quiet_reset(&self.island.board.state.reset[i], receiver) {
                    self.scheduling.deferred_resets |= 1 << i;
                    #[cfg(feature = "x32-bench")]
                    if X::STRUCTURAL {
                        self.exec.structural(crate::structural::Record::Count(
                            "md.receiver_deferrals",
                            1,
                        ));
                    }
                    continue;
                }
                #[cfg(feature = "x32-bench")]
                let before = self.island.board.state.reset[i];
                let before_reset = (
                    self.island.board.state.reset[i].seen,
                    self.island.board.state.reset[i].edge_id,
                );
                self.island.board.state.reset[i].advance(&TIMEBASE, receiver, Time::md(last));
                if before_reset
                    != (
                        self.island.board.state.reset[i].seen,
                        self.island.board.state.reset[i].edge_id,
                    )
                {
                    self.island.board.schedule_dirty |= 1 << i;
                }
                #[cfg(feature = "x32-bench")]
                if X::STRUCTURAL {
                    use crate::structural::Record;
                    self.exec
                        .structural(Record::Count("md.receiver_advances", 1));
                    self.exec.structural(Record::Count(
                        "md.receiver_seen_transitions",
                        u64::from(before.seen != self.island.board.state.reset[i].seen),
                    ));
                    self.exec.structural(Record::Count(
                        "md.stable_one_tap_advances",
                        u64::from(
                            before.taps.len() == 1
                                && before.taps[0] == before.level
                                && before.seen == before.level,
                        ),
                    ));
                }
            }
        }
        self.exec.target
    }

    #[cfg(test)]
    pub(super) fn inspect_start_promise(mut self, posted: bool, host: bool, decrease: bool) {
        // Exercise the diagnostic with a bad declaration. A fresh request
        // can falsify it, an old Posted request and a new epoch cannot.
        self.scheduling.floor_audit.starts[0] = Promise {
            pass: 10,
            floor: 100,
        };
        let edge = 40;
        if host {
            self.scheduling.floor_audit.end_epoch();
        }
        if decrease {
            self.at = edge;
            self.audit_floors(NEVER);
        } else {
            self.scheduling
                .floor_audit
                .start(self.exec, MAIN, edge, posted);
        }
    }

    #[cfg(test)]
    pub(super) fn inspected_sound_horizon(&self) -> u64 {
        self.effect_horizon(usize::from(SOUND), NEVER)
    }

    #[inline(never)]
    fn bank_budget(&mut self, clocks: u32) {
        apply_bank_budget(self.island.board, self.island.main, clocks);
    }

    fn effect_horizon(&self, i: usize, change: u64) -> u64 {
        if i > usize::from(SOUND) || self.exec.exact() || self.exec.stopping() {
            return 0;
        }
        let state = &self.island.board.state;
        let reset = &state.reset[i];
        if reset.edge_id != state.decided[i] {
            return 0;
        }
        let input = if i == usize::from(SOUND) {
            Input::SoundReset
        } else {
            Input::MainReset
        };
        let mut horizon = self.input_floor(i, input, change, NEVER, true);
        if self.pending_resets & (1 << i) != 0 {
            horizon = horizon.min(
                reset
                    .next_transition(&TIMEBASE, &E::RECEIVERS[i])
                    .unwrap_or(NEVER),
            );
        }
        horizon
    }

    fn census_local_record(&self, i: usize) -> bool {
        let board = &*self.island.board;
        let record = &board.state.transactions[i];
        if record.phase() == RecordPhase::Idle {
            return self.effect_deadlines[i] == NEVER;
        }
        let req = record.req();
        let timing = record.timing();
        matches!(record.phase(), RecordPhase::Granted | RecordPhase::Effected)
            && usize::from(req.master) == i
            && !record.is_abandoned()
            && !matches!(
                req.kind,
                CycleKind::Pin | CycleKind::Iack | CycleKind::RmwRead | CycleKind::RmwWrite
            )
            && timing.effect.is_some()
            && timing.end.is_some()
            && self.decode.route(req, board.internal_boot()) == Some(board.state.route(i))
            && self.effect_deadlines[i] == record.pending_effect().unwrap_or(NEVER)
    }

    #[cfg(feature = "x32-bench")]
    fn census_live_records(&self) {
        use crate::structural::Record;
        for (i, record) in self.island.board.state.transactions.iter().enumerate() {
            if record.phase() == RecordPhase::Idle {
                continue;
            }
            let req = record.req();
            let route = if record.phase() == RecordPhase::Posted {
                self.extension
                    .route(self.island.board.route_profile(req, PBC), req)
            } else {
                self.island.board.state.route(i)
            };
            let class = census_class(self.decode, self.island.board.internal_boot(), route, req);
            let phase = match record.phase() {
                RecordPhase::Posted => "posted",
                RecordPhase::Granted
                    if record.timing().effect.is_some() && record.timing().end.is_some() =>
                {
                    "granted_fixed"
                }
                RecordPhase::Granted => "granted_open",
                RecordPhase::Effected => "effected",
                RecordPhase::Idle => unreachable!(),
            };
            let slot = master_id(i);
            self.exec.structural(Record::MdCensus {
                kind: "live",
                slot,
                owner: req.master,
                class,
                phase,
            });
            if i >= 2 || !self.census_local_record(i) {
                self.exec.structural(Record::MdCensus {
                    kind: "excluded",
                    slot,
                    owner: req.master,
                    class,
                    phase,
                });
            }
        }
    }

    // Only a settled reset can park the Z80 in Play. An inactive source
    // excludes even a scheduled BUSREQ sample. HALT and BUSACK remain on
    // the generic path, as does any abandoned beat still owing an effect.
    #[inline]
    fn play_sound_parked(&self) -> bool {
        let s = &self.island.board.state;
        s.mode[1] == Mode::Dormant
            && self.active & (1 << SOUND) == 0
            && s.awaiting_release[1]
            && s.reset[1].seen != 0
            && self.island.sound.held_in_reset()
            && s.transactions[1].phase() == RecordPhase::Idle
    }

    // A 68000 in STOP has no cycle until an interrupt line rises. Every line
    // edge is a device change, which fences the window, and the driver owns
    // the wake. A source with a reset or wake edge is still active.
    #[inline]
    fn play_main_parked(&self) -> bool {
        let s = &self.island.board.state;
        s.mode[0] == Mode::Dormant
            && self.active & (1 << MAIN) == 0
            && s.mode[1] == Mode::Running
            && !s.awaiting_release[0]
            && s.transactions[0].phase() == RecordPhase::Idle
            && !self.island.board.svp
    }

    #[inline]
    fn play_cpu_ready(&self, i: usize) -> bool {
        self.island.board.state.mode[i] == Mode::Running
            || if i == 0 {
                self.play_main_parked()
            } else {
                self.play_sound_parked()
            }
    }

    // A parked clock can still be at the previous cut. Sample settled
    // inputs at the first live CPU edge without advancing that clock.
    #[inline]
    fn play_at(&self) -> u64 {
        if self.active & (1 << SOUND) == 0 {
            self.now(0).max(self.at)
        } else if self.active & (1 << MAIN) == 0 {
            self.now(1).max(self.at)
        } else {
            self.now(0).min(self.now(1))
        }
    }

    #[inline]
    fn play_blocked_cpu(&self) -> Option<usize> {
        (0..2).find(|&i| {
            (!play::admission_mutated(2) && !self.play_cpu_ready(i))
                || (!play::admission_mutated(3) && !self.census_local_record(i))
        })
    }
    #[cfg(test)]
    fn play_admit(&self, change: u64) -> bool {
        self.play_blocked_cpu().is_none() && self.play_admit_after_cpus(change)
    }

    #[inline]
    fn play_composition(&self) -> bool {
        // The Play kernel folds stock 68000 costs.
        E::PLAY_CENSUS
            && !PBC
            && self.island.board.overclock.is_none()
            && if self.island.board.svp {
                !E::LIVE_CROSSINGS && self.decode.svp_rom
            } else {
                self.decode.enabled
            }
    }

    #[inline]
    fn play_admit_after_cpus(&self, change: u64) -> bool {
        let board = &*self.island.board;
        let s = &board.state;
        let at = self.play_at();
        (play::admission_mutated(0)
            || (!X::OBSERVED
                && !X::STEPPED
                && !self.exec.exact()
                && !self.exec.audit()
                && !self.exec.stopping()
                && !self.exec.serial_stream()))
            && (play::admission_mutated(1) || self.play_composition())
            && (play::admission_mutated(4)
                || (self.pending_resets == 0
                    && (0..2).all(|i| s.reset[i].edge_id == s.decided[i])
                    && !s.awaiting_release[0]
                    && (!s.awaiting_release[1] || self.play_sound_parked())))
            && (play::admission_mutated(5)
                || (self.scheduling.deferred_cpus == 0 && self.scheduling.deferred_resets == 0))
            && (play::admission_mutated(6) || s.reservations.iter().all(|a| !a.rmw && !a.held))
            && (play::admission_mutated(7)
                || (self.active & !CPUS == 0 && !self.extension.play_dma_request()))
            && (play::admission_mutated(8)
                || (board.bank_stolen == 0 && s.bank_resume <= at && s.bank_main_end <= at))
            && (play::admission_mutated(9)
                || (s.busreq.level == 0
                    && s.busreq.sample(&TIMEBASE, &BUSREQ, at).level == 0
                    && !self.island.sound.busack()))
            && (play::admission_mutated(10)
                || (s.ack_pending.at == NEVER
                    && s.main_wake.is_none()
                    && s.sound_wake.is_none()
                    && settled_interrupt(self.extension.interrupts(), 0, at).is_some()))
            && (play::admission_mutated(11) || change.min(self.exec.target) > at)
    }

    fn play_rejections(&self, change: u64) -> [(&'static str, bool); 12] {
        let board = &*self.island.board;
        let state = &board.state;
        let at = self.play_at();
        [
            (
                "md.p1.excluded.execution",
                X::OBSERVED
                    || X::STEPPED
                    || self.exec.exact()
                    || self.exec.audit()
                    || self.exec.stopping()
                    || self.exec.serial_stream(),
            ),
            ("md.p1.excluded.composition", !self.play_composition()),
            (
                "md.p1.excluded.mode",
                (0..2).any(|i| !self.play_cpu_ready(i)),
            ),
            (
                "md.p1.excluded.record",
                (0..2).any(|i| !self.census_local_record(i)),
            ),
            (
                "md.p1.excluded.reset",
                self.pending_resets != 0
                    || (0..2).any(|i| state.reset[i].edge_id != state.decided[i])
                    || state.awaiting_release[0]
                    || (state.awaiting_release[1] && !self.play_sound_parked()),
            ),
            (
                "md.p1.excluded.deferred",
                self.scheduling.deferred_cpus != 0 || self.scheduling.deferred_resets != 0,
            ),
            (
                "md.p1.excluded.bus",
                state.reservations.iter().any(|a| a.rmw || a.held),
            ),
            (
                "md.p1.excluded.dma",
                self.active & !CPUS != 0 || self.extension.play_dma_request(),
            ),
            (
                "md.p1.excluded.bank",
                board.bank_stolen != 0 || state.bank_resume > at || state.bank_main_end > at,
            ),
            (
                "md.p1.excluded.busreq",
                state.busreq.level != 0
                    || state.busreq.sample(&TIMEBASE, &BUSREQ, at).level != 0
                    || self.island.sound.busack(),
            ),
            (
                "md.p1.excluded.line",
                state.ack_pending.at != NEVER
                    || state.main_wake.is_some()
                    || state.sound_wake.is_some()
                    || settled_interrupt(self.extension.interrupts(), 0, at).is_none(),
            ),
            ("md.p1.excluded.horizon", change.min(self.exec.target) <= at),
        ]
    }

    /// Census the proposed admission predicate without changing execution.
    /// Reasons overlap: they are diagnostics, not a partition of entries.
    #[cfg(feature = "x32-bench")]
    fn census_entry(&self, change: u64) {
        use crate::structural::Record;
        let reasons = self.play_rejections(change);
        self.census_live_records();
        self.exec.structural(Record::Count("md.p1.cpu_entries", 1));
        self.exec.structural(Record::Count(
            "md.p1.closed_entries",
            u64::from(reasons.iter().all(|(_, excluded)| !excluded)),
        ));
        for (name, excluded) in reasons {
            self.exec
                .structural(Record::Count(name, u64::from(excluded)));
        }
    }

    #[allow(clippy::too_many_lines)] // One scheduler entry and its settlement.
    fn run_master<const SLOT: usize>(
        &mut self,
        selected: usize,
        at: u64,
        mut bound: u64,
        grant: bool,
        sources: &[(u64, bool); N],
        horizon: u64,
    ) {
        let i = if SLOT < 2 { SLOT } else { selected };
        #[cfg(test)]
        {
            assert_eq!(i, selected, "entry slot at {at}");
            self.exec.path_hit(match SLOT {
                0 => SchedulerPath::MainEntry,
                1 => SchedulerPath::SoundEntry,
                _ => SchedulerPath::DeviceEntry,
            });
        }
        #[cfg(test)]
        let original_bound = bound;
        // Only the CPU's exit phase clears its reset wait (ADR-0007 §5,
        // part 6; reference 251). A wait that outlives the exit would make the
        // release a source at the current edge for ever: fail here instead.
        debug_assert!(
            !self.island.board.state.awaiting_release[i]
                || match i {
                    0 => self.island.main.held_in_reset(),
                    1 => self.island.sound.held_in_reset(),
                    _ => true,
                },
            "master {i}: board reset wait outlived the CPU's reset exit",
        );
        if E::DEFER_TAIL {
            // Commit the old dormant continuation before any wake, reset
            // acceptance, refresh sample or instruction changes its phase.
            if self.scheduling.deferred_cpus & (1 << i) != 0 {
                self.skip(i, self.scheduling.deferred_until - 1);
                self.scheduling.deferred_cpus &= !(1 << i);
            }
            if self.scheduling.deferred_resets & (1 << i) != 0 {
                self.island.board.state.reset[i].advance(
                    &TIMEBASE,
                    &E::RECEIVERS[i],
                    Time::md(self.scheduling.deferred_until - 1),
                );
                self.scheduling.deferred_resets &= !(1 << i);
            }
        }
        let mode = self.island.board.state.mode[i];
        if mode == Mode::Dormant && self.now(i) < at {
            // A reset offer can qualify a pulse using the previous dummy sample.
            let reset_offer =
                i == usize::from(SOUND) && self.sound_halt_samples() && self.offer(i) == at;
            self.skip(
                i,
                if reset_offer {
                    at.saturating_sub(1)
                } else {
                    at
                },
            );
        }

        let board = &mut *self.island.board;
        board.state.open_ready[i] = None;
        let reset = board.state.reset[i].async_input(&E::RECEIVERS[i]);
        let busreq = if i == usize::from(SOUND) {
            board.state.busreq.sample(&TIMEBASE, &BUSREQ, at)
        } else {
            top_bus::Received::default()
        };
        if i == usize::from(SOUND) && board.state.busreq.changed_at.edge == at {
            bound = bound.min(at.saturating_add(1));
        }
        if i == usize::from(SOUND) && board.state.sound_wake.is_some_and(|edge| edge <= at) {
            board.state.sound_wake = None;
        }
        if i == usize::from(MAIN) && board.state.main_wake.is_some_and(|edge| edge <= at) {
            board.state.main_wake = None;
        }
        let lines = self.extension.interrupts();
        let (interrupt, clip) = if let Some(sample) = settled_interrupt(lines, i, at) {
            #[cfg(test)]
            self.exec.path_hit(SchedulerPath::SettledInterrupt);
            (sample, false)
        } else {
            #[cfg(test)]
            self.exec.path_hit(SchedulerPath::GeneralInterrupt);
            general_interrupt(lines, i, at)
        };
        if clip {
            bound = bound.min(at.saturating_add(1));
        }
        #[cfg(test)]
        {
            // Use the loop's dynamic winner and original bound. Check the
            // sample metadata and clip independently, even if another term
            // has already limited this entry to one tick.
            let expected = general_interrupt(lines, selected, at);
            assert_eq!(
                (interrupt, clip),
                expected,
                "interrupt entry {selected} at {at}"
            );
            let busreq_edge =
                selected == usize::from(SOUND) && board.state.busreq.changed_at.edge == at;
            let expected_bound = if busreq_edge || expected.1 {
                original_bound.min(at.saturating_add(1))
            } else {
                original_bound
            };
            assert_eq!(bound, expected_bound, "entry bound {selected} at {at}");
        }
        let before_ack = i == usize::from(SOUND) && self.island.sound.busack();
        let mut port = Port::<_, _, N, SLOT> {
            board,
            exec: self.exec,
            extension: DeviceResponses::<_, N, PBC>(self.extension),
            i,
            bound,
            horizon,
            foreign: E::FOREIGN_STORAGE,
            device_deadline: &mut self.device_deadline,
            effect_deadline: &mut self.effect_deadlines[i],
            at,
            grant,
            sources,
            decode: self.decode,
            active: self.active,
            clock: E::RECEIVERS[i].clock,
            refusal: None,
            floor_audit: &mut self.scheduling.floor_audit,
        };
        // The 68000 reports IRC bytes during Pre, without a timestamp.
        // On a subscribed port keep that callback on its own phase edge.
        let timed_bytes = SLOT == 0 && port.wants_origins();
        let steps = if port.exec.exact() || grant || timed_bytes {
            1
        } else {
            port.exec.steps()
        };
        let limit = Limit {
            until: bound,
            steps,
        };
        port.exec.count(|c| c.masters[i].scheduler_entries += 1);
        #[cfg(feature = "x32-bench")]
        if X::STRUCTURAL {
            port.exec.structural(crate::structural::Record::Count(
                "md.useful_master_entries",
                1,
            ));
        }
        let before = if X::OBSERVED && port.exec.exec.activity(master_id(i)).is_some() {
            super::debugger::activity::PhaseRegisters::sample(
                i,
                self.island.main,
                self.island.sound,
            )
        } else {
            None
        };
        let stage = match SLOT {
            0 => Stage::M68000,
            1 => Stage::Z80,
            _ => Stage::Vdp,
        };
        let scope = port.exec.exec.hooks().scope(stage);
        let stop = if i == usize::from(MAIN) {
            self.island.main.run(
                &mut port,
                &top_m68000::Inputs {
                    reset,
                    ipl: interrupt,
                },
                limit,
            )
        } else if i == usize::from(SOUND) {
            let nmi = if PBC {
                port.extension.0.pbc_pause()
            } else {
                Received::default()
            };
            self.island.sound.run(
                &mut port,
                &top_z80::Z80Inputs {
                    reset,
                    busreq,
                    int: interrupt,
                    nmi,
                },
                limit,
            )
        } else if E::LIVE_CROSSINGS {
            let mut dma = port.extension.0.take_dma();
            let stop = dma.run(&mut port, limit);
            port.extension.0.put_dma(dma);
            stop
        } else {
            {
                // The device port cannot hold the device itself: its `run`
                // borrows the device while the port is the bus. Denials
                // observed on this port are therefore recorded here and
                // flushed to the device once the run returns (below).
                let mut denial = None;
                let stop = {
                    let mut device_port = Port::<_, _, N, 2> {
                        board: port.board,
                        extension: ExtraResponses(E::extra_response, E::extra_route, &mut denial),
                        exec: port.exec,
                        i,
                        bound,
                        horizon: 0,
                        foreign: E::FOREIGN_STORAGE,
                        device_deadline: port.device_deadline,
                        effect_deadline: port.effect_deadline,
                        at,
                        grant,
                        sources,
                        decode: LocalDecode::default(),
                        active: port.active,
                        clock: port.clock,
                        refusal: None,
                        floor_audit: port.floor_audit,
                    };
                    let stop = port.extension.0.run(i, &mut device_port, reset, limit);
                    port.bound = device_port.bound;
                    port.refusal = device_port.refusal;
                    stop
                };
                if let Some((req, reset, at)) = denial {
                    port.extension.observe_sound_denial(&req, reset, at);
                }
                stop
            }
        };
        drop(scope);
        if SLOT == 0
            && !PBC
            && port.board.state.transactions[i].phase() == RecordPhase::Granted
            && port.board.state.route(i).target == Target::Open
        {
            // A locked TMSS VDP access has a grant but no completion edge.
            port.extension
                .0
                .observe_open_main(port.board, self.island.main.debug_pc(), at);
        }
        if let Some(before) = before
            && let Some(activity) = port.exec.exec.activity(master_id(i))
        {
            before.record(self.island.main, self.island.sound, activity);
        }
        let limit = port.until();
        let now = match i {
            0 => self.island.main.now(),
            1 => self.island.sound.now(),
            _ => port.extension.0.now(i),
        };
        if X::OBSERVED {
            // Phases normally run below the live bound. A phase may charge
            // clocks past it, leaving the next edge beyond the cut.
            port.exec
                .verify_cut(at.max(now.min(limit.saturating_sub(1))));
        }
        if X::COUNTED {
            let cause = match stop {
                Stop::Bound if now >= port.exec.target => StopCause::Target,
                // The master stands at its own unapplied effect: the port
                // could not apply it in the granting call (ADR-0002 §10).
                Stop::Bound
                    if now >= limit
                        && port.board.state.transactions[i].pending_effect() == Some(now) =>
                {
                    StopCause::EffectWait
                }
                Stop::Bound if now >= limit => StopCause::Bound,
                Stop::Blocked => port.refusal.unwrap_or(StopCause::EffectWait),
                Stop::Dormant => StopCause::Dormant,
                Stop::Bound => StopCause::StepLimit,
            };
            port.exec.count(|c| c.masters[i].stops[cause as usize] += 1);
        }
        #[cfg(feature = "serial-measurement")]
        if X::MEASURE {
            let id = master_id(i);
            if mode == Mode::Dormant && stop != Stop::Dormant {
                port.exec.measure(at, Mark::Wake(id));
            }
            if mode != Mode::Dormant && stop == Stop::Dormant {
                port.exec.measure(at, Mark::Dormant(id));
            }
            if mode != Mode::Waiting && stop == Stop::Blocked {
                port.exec.measure(at, Mark::Wait(id));
            }
        }
        let s = &mut self.island.board.state;
        s.mode[i] = match stop {
            Stop::Bound => Mode::Running,
            Stop::Blocked => Mode::Waiting,
            Stop::Dormant => Mode::Dormant,
        };
        if stop != Stop::Bound || now >= limit {
            self.settled[i] = limit;
        }
        if i == usize::from(SOUND) && before_ack != self.island.sound.busack() {
            let after_ack = !before_ack;
            // Assert at M-cycle retirement. A release resumes on its
            // receiving grid; reset can make the aperture unavailable earlier.
            s.ack_pending = PinChange {
                at: if after_ack { now } else { at },
                asserted: after_ack,
            };
        }
        if !PBC && i == usize::from(SOUND) && self.island.board.bank_stolen != 0 {
            let clocks = core::mem::take(&mut self.island.board.bank_stolen);
            if X::Obs::BUS_IRQ_TELEMETRY
                && self.exec.md_wants_bus_irq
                && self.island.board.state.mode[usize::from(MAIN)] != Mode::Dormant
            {
                self.exec
                    .exec
                    .md_device_hooks()
                    .bus_irq(top_bus::BusIrqEvent::BankStolen {
                        ticks: u64::from(clocks) * M,
                        at: Time::md(now),
                    });
            }
            self.bank_budget(clocks);
        }
        if mode == Mode::Dormant || stop == Stop::Dormant {
            let active = self.active;
            self.refresh_source(i);
            if self.active != active {
                self.close_inactive();
            }
        }
    }

    fn observe_irq_edges(&mut self, edge: u64) {
        if !X::Obs::BUS_IRQ_TELEMETRY || !self.exec.md_wants_bus_irq {
            return;
        }
        let current = self.extension.irq_sources();
        let changed = self.exec.md_irq_sources ^ current;
        if changed != 0 {
            self.exec.md_irq_sources = current;
            let hooks = self.exec.exec.md_device_hooks();
            let regs = &self.island.sound.state().regs;
            emit_irq_edges(
                changed,
                current,
                Time::md(edge),
                self.extension.interrupts()[1].drive,
                ((self.island.main.registers().sr >> 8) & 7) as u8,
                !regs.iff1 || regs.ei,
                &mut |event| hooks.bus_irq(event),
            );
        }
    }
}

#[inline(never)]
fn emit_irq_edges(
    changed: u8,
    current: u8,
    edge: Time,
    sound_edge: Time,
    main_mask: u8,
    sound_masked: bool,
    emit: &mut dyn FnMut(top_bus::BusIrqEvent),
) {
    use top_bus::{BusIrqEvent, IrqSource};
    for (bit, source, level) in [
        (1, IrqSource::M68kExt, 2),
        (2, IrqSource::M68kHint, 4),
        (4, IrqSource::M68kVint, 6),
        (8, IrqSource::Z80Int, 1),
    ] {
        if changed & bit == 0 {
            continue;
        }
        let at = if bit == 8 { sound_edge } else { edge };
        if current & bit == 0 {
            emit(BusIrqEvent::IrqDeassert { source, level, at });
        } else {
            let masked = if bit == 8 {
                sound_masked
            } else {
                level <= main_mask
            };
            emit(BusIrqEvent::IrqAssert {
                source,
                level,
                masked,
                at,
            });
        }
    }
}

#[inline(never)]
fn emit_grant_waits(
    req: &CycleReq,
    route: Route,
    at: u64,
    busreq: bool,
    refresh_wait: u64,
    emit: &mut dyn FnMut(top_bus::BusIrqEvent),
) {
    let delay = at.saturating_sub(req.request.edge);
    if delay > 0 {
        let category = if req.master == SOUND && route.uses(Resource::Main) && req.addr >= 0x8000 {
            top_bus::BusWaitCategory::Z80Bank
        } else if req.master == MAIN && route.uses(Resource::Sound) && busreq {
            top_bus::BusWaitCategory::BusReq
        } else {
            top_bus::BusWaitCategory::Arbitration
        };
        emit(top_bus::BusIrqEvent::Wait {
            master: req.master,
            category,
            ticks: delay,
            request: req.request.edge,
            grant: at,
            at: Time::md(at),
        });
    }
    if refresh_wait > 0 {
        emit(top_bus::BusIrqEvent::Wait {
            master: req.master,
            category: top_bus::BusWaitCategory::Refresh,
            ticks: refresh_wait,
            request: req.request.edge,
            grant: at,
            at: Time::md(at),
        });
    }
}

#[path = "play.rs"]
mod play;

fn retain_boundary<X: Exec>(
    exec: &mut Execution<'_, X>,
    i: usize,
    master: u8,
    at: u64,
    handler_pc: Option<u32>,
) {
    if exec.pass == crate::exec::Pass::Run {
        let index = i * 2 + usize::from(handler_pc.is_some());
        exec.boundaries[index] = Some(crate::exec::Boundary::with_time(
            master,
            Time::md(at),
            handler_pc,
            exec.irq_at[i],
        ));
    }
}

fn master_id(i: usize) -> u8 {
    // The resource mask has at most eight slots.
    i.to_le_bytes()[0]
}

trait Responses: MdExt {
    fn md_wait<X: Exec>(&mut self, _at: u64, _exec: &mut Execution<'_, X>) {}
    fn before_slot_write<X: Exec>(
        &mut self,
        _route: Route,
        _at: u64,
        _exec: &mut Execution<'_, X>,
    ) {
    }
    #[cfg(feature = "x32-bench")]
    const PLAY_CENSUS: bool = false;
    const PBC: bool = false;
    const CPU_CLOCKS: [top_time::ClockDef; 2] = [RESETS[0].clock, RESETS[1].clock];
    const ADAPTER: bool = false;
    const SNOOPS_MAIN_WRITES: bool = false;
    fn observe_sound_denial(&mut self, _: &CycleReq, _: bool, _: u64) {}
    fn adapter_effect(
        &self,
        _: Route,
        _: &CycleReq,
        _: u16,
    ) -> Option<top_bus::AdapterObservation> {
        None
    }
    fn post_adapter(&mut self, req: CycleReq, _route: Route) -> Option<Access> {
        self.post_crossing(req)
    }
    fn post_adapter_at(&mut self, req: CycleReq, route: Route, _at: u64) -> Option<Access> {
        self.post_adapter(req, route)
    }
    fn crossing_route(&self, _: Route, _: &CycleReq) -> bool {
        false
    }
    fn foreign_storage(&self) -> u16 {
        0
    }
    fn route(&self, route: Route, req: &CycleReq) -> Route;
    fn cd_boot(&self) -> Option<crate::mcd::Boot> {
        None
    }
    fn cd_crossing(&self, _route: Route, _req: &CycleReq) -> bool {
        false
    }
    fn cart_origins(&self, _req: &CycleReq, _logical: u32) -> [obs::MdCartByte; 2] {
        [obs::MdCartByte::Unknown; 2]
    }
    fn adapter_origins(&self, _req: &CycleReq) -> Option<[obs::MdCartByte; 2]> {
        None
    }
    fn debug_sram_gate(&self) -> (bool, bool) {
        (false, false)
    }
    fn selects_cartridge_save(&self, _address: u32, _req: &CycleReq) -> bool {
        false
    }
    fn sample(
        &mut self,
        _: impl crate::profile::Hooks,
        _route: Route,
        _req: &CycleReq,
        _at: u64,
    ) -> Option<(u16, u16)> {
        None
    }
    fn apply<H: crate::profile::Hooks>(&mut self, _: H, _route: Route, _req: &CycleReq, _at: u64) {}
    fn snoop_main_write<H: Hooks>(&mut self, _: H, _: Route, _: &CycleReq, _: u64) {}
    fn pbc_media(&mut self) -> Option<&mut super::pbc::Pbc> {
        None
    }
    fn linear_rom(&self, _route: Route) -> Option<top_cart::LinearRom<'_>> {
        None
    }
    fn inline_cart(&self, _route: Route, req: &CycleReq) -> bool {
        !req.kind.is_write()
    }

    fn fifo_wait(&self, _route: Route, _req: &CycleReq) -> bool {
        false
    }
    fn response(
        &self,
        route: Route,
        req: &CycleReq,
        grant: u64,
    ) -> Option<(Timing, u32, Option<u64>)>;
}

struct DeviceResponses<'a, E, const N: usize, const PBC: bool>(&'a mut E);
impl<E: Devices<N>, const N: usize, const PBC: bool> MdExt for DeviceResponses<'_, E, N, PBC> {
    fn post_crossing(&mut self, req: CycleReq) -> Option<Access> {
        self.0.post_crossing(req)
    }
    fn reset_pin(&mut self, at: Time, asserted: bool) {
        self.0.reset_pin(at, asserted);
    }
}
impl<E: Devices<N>, const N: usize, const PBC: bool> Responses for DeviceResponses<'_, E, N, PBC> {
    #[cfg(feature = "x32-bench")]
    const PLAY_CENSUS: bool = E::PLAY_CENSUS;
    const PBC: bool = PBC;
    const CPU_CLOCKS: [top_time::ClockDef; 2] = [E::RECEIVERS[0].clock, E::RECEIVERS[1].clock];
    fn md_wait<X: Exec>(&mut self, at: u64, exec: &mut Execution<'_, X>) {
        self.0.md_wait(at, exec);
    }
    fn before_slot_write<X: Exec>(&mut self, route: Route, at: u64, exec: &mut Execution<'_, X>) {
        self.0.before_slot_write(route, at, exec);
    }
    const ADAPTER: bool = E::LIVE_CROSSINGS;
    const SNOOPS_MAIN_WRITES: bool = E::SNOOPS_MAIN_WRITES;
    fn observe_sound_denial(&mut self, req: &CycleReq, reset: bool, at: u64) {
        if !PBC {
            self.0.observe_sound_denial(req, reset, at);
        }
    }
    fn adapter_effect(
        &self,
        route: Route,
        req: &CycleReq,
        bank: u16,
    ) -> Option<top_bus::AdapterObservation> {
        self.0.adapter_effect(route, req, bank)
    }
    fn post_adapter(&mut self, req: CycleReq, route: Route) -> Option<Access> {
        self.0.post_adapter(req, route)
    }
    fn post_adapter_at(&mut self, req: CycleReq, route: Route, at: u64) -> Option<Access> {
        self.0.post_adapter_at(req, route, at)
    }
    fn crossing_route(&self, route: Route, req: &CycleReq) -> bool {
        E::LIVE_CROSSINGS && self.0.crossing_route(route, req)
    }
    fn foreign_storage(&self) -> u16 {
        E::FOREIGN_STORAGE
    }
    fn route(&self, route: Route, req: &CycleReq) -> Route {
        self.0.route(route, req)
    }
    fn cd_boot(&self) -> Option<crate::mcd::Boot> {
        self.0.cd_boot()
    }
    fn cd_crossing(&self, route: Route, req: &CycleReq) -> bool {
        self.0.cd_crossing(route, req)
    }
    fn cart_origins(&self, req: &CycleReq, logical: u32) -> [obs::MdCartByte; 2] {
        self.0.cart_origins(req, logical)
    }
    fn adapter_origins(&self, req: &CycleReq) -> Option<[obs::MdCartByte; 2]> {
        self.0.adapter_origins(req)
    }
    fn debug_sram_gate(&self) -> (bool, bool) {
        self.0.debug_sram_gate()
    }
    fn selects_cartridge_save(&self, address: u32, req: &CycleReq) -> bool {
        self.0.selects_cartridge_save(address, req)
    }
    fn sample(
        &mut self,
        hooks: impl crate::profile::Hooks,
        route: Route,
        req: &CycleReq,
        at: u64,
    ) -> Option<(u16, u16)> {
        if PBC {
            Some((u16::from(self.0.pbc_peek(route.target)), 0xff))
        } else {
            self.0.sample(hooks, route, req, at)
        }
    }
    fn apply<H: crate::profile::Hooks>(&mut self, hooks: H, route: Route, req: &CycleReq, at: u64) {
        if PBC {
            self.0.pbc_strobe(hooks, route, req, at);
        } else {
            self.0.apply(hooks, route, req, at);
        }
    }
    fn snoop_main_write<H: Hooks>(&mut self, hooks: H, route: Route, req: &CycleReq, at: u64) {
        self.0.snoop_main_write(hooks, route, req, at);
    }
    fn pbc_media(&mut self) -> Option<&mut super::pbc::Pbc> {
        self.0.pbc_media()
    }
    fn linear_rom(&self, route: Route) -> Option<top_cart::LinearRom<'_>> {
        self.0.linear_rom(route)
    }
    fn inline_cart(&self, route: Route, req: &CycleReq) -> bool {
        self.0.inline_cart(route, req)
    }
    fn fifo_wait(&self, route: Route, req: &CycleReq) -> bool {
        self.0.fifo_wait(route, req)
    }
    fn response(
        &self,
        route: Route,
        req: &CycleReq,
        grant: u64,
    ) -> Option<(Timing, u32, Option<u64>)> {
        self.0.response(route, req, grant)
    }
}

type ExtraResponse = fn(&CycleReq, u64) -> Option<(Timing, u32, Option<u64>)>;

/// Extra-master responses: route and timing come from the device's
/// associated `extra_*` function hooks. A sound-bus denial observed on
/// this port is recorded in the caller's cell instead of reaching the
/// device directly: the device's `run` borrows it while this port is its
/// bus, so the caller flushes the first recorded denial to the observer
/// after the run (the diagnostic latch reports a kind at most once, so
/// later denials in the same entry would not be reported either way).
struct ExtraResponses<'a>(
    ExtraResponse,
    fn(Route, &CycleReq) -> Route,
    &'a mut Option<(CycleReq, bool, u64)>,
);
impl MdExt for ExtraResponses<'_> {}
impl Responses for ExtraResponses<'_> {
    fn observe_sound_denial(&mut self, req: &CycleReq, reset: bool, at: u64) {
        if self.2.is_none() {
            *self.2 = Some((*req, reset, at));
        }
    }
    fn route(&self, route: Route, req: &CycleReq) -> Route {
        (self.1)(route, req)
    }
    fn response(
        &self,
        _route: Route,
        req: &CycleReq,
        grant: u64,
    ) -> Option<(Timing, u32, Option<u64>)> {
        (self.0)(req, grant)
    }
}

trait PortResponses<const N: usize>: Responses {
    fn before_shared_grant(&mut self, _: impl crate::profile::Hooks, _: DeviceView<'_, N>, _: u64) {
    }
}

impl<const N: usize> PortResponses<N> for ExtraResponses<'_> {}

impl<E: Devices<N>, const N: usize, const PBC: bool> PortResponses<N>
    for DeviceResponses<'_, E, N, PBC>
{
    fn before_shared_grant(
        &mut self,
        hooks: impl crate::profile::Hooks,
        view: DeviceView<'_, N>,
        at: u64,
    ) {
        self.0.advance_private(hooks, view, at.saturating_add(1));
    }
}

/// One master's view of the board. Timed effects may be inlined strictly
/// below the caller's bound if they cannot emit a line or map change.
struct Port<'a, 'b, E, X: Exec, const N: usize, const SLOT: usize> {
    board: &'a mut BoardState<N>,
    extension: E,
    exec: &'a mut Execution<'b, X>,
    i: usize,
    bound: u64,
    horizon: u64,
    foreign: u16,
    device_deadline: &'a mut Option<u64>,
    effect_deadline: &'a mut u64,
    at: u64,
    grant: bool,
    sources: &'a [(u64, bool); N],
    decode: LocalDecode,
    active: u8,
    clock: top_time::ClockDef,
    refusal: Option<StopCause>,
    floor_audit: &'a mut FloorAudit<N>,
}

impl<E: PortResponses<N>, X: Exec, const N: usize, const SLOT: usize> Port<'_, '_, E, X, N, SLOT> {
    #[cfg(feature = "x32-bench")]
    fn census_request(
        &self,
        req: &CycleReq,
        route: Route,
        local: Option<Route>,
        phase: RecordPhase,
    ) {
        if E::PLAY_CENSUS && X::STRUCTURAL && phase == RecordPhase::Idle {
            use crate::structural::Record;
            let class = if req.master == SOUND
                && (route.uses(Resource::Main) || route.target == Target::Bank)
            {
                "md.p1.request.bank"
            } else {
                match route.target {
                    Target::WorkRam => "md.p1.request.work_ram",
                    Target::Cartridge | Target::TmssRom => "md.p1.request.rom",
                    Target::SoundRam => "md.p1.request.z80_ram",
                    Target::Ym => "md.p1.request.ym2612",
                    Target::Psg => "md.p1.request.psg",
                    Target::VdpData | Target::VdpStatus | Target::VdpCounter | Target::VdpDebug => {
                        "md.p1.request.vdp"
                    }
                    Target::Io
                    | Target::Version
                    | Target::BusRequest
                    | Target::Reset
                    | Target::MemoryMode => "md.p1.request.io",
                    _ => "md.p1.request.other",
                }
            };
            self.exec.structural(Record::Count(class, 1));
            self.exec.structural(Record::Count(
                if req.master <= SOUND {
                    "md.p1.cpu_requests"
                } else {
                    "md.p1.device_requests"
                },
                1,
            ));
            if local.is_some() && !matches!(req.kind, CycleKind::RmwRead | CycleKind::RmwWrite) {
                self.exec
                    .structural(Record::Count("md.p1.local_requests", 1));
            }
        }
    }

    fn slot(&self) -> usize {
        if SLOT < 2 { SLOT } else { self.i }
    }

    fn clock(&self) -> top_time::ClockDef {
        if SLOT < 2 {
            E::CPU_CLOCKS[SLOT]
        } else {
            self.clock
        }
    }

    /// Targets whose effect drives no line and changes no map bit, so the
    /// effect may be applied in the granting call when its edge is before
    /// the caller's bound (ADR-0002 §4.1). The bound is at most the other
    /// master's frontier, the next pending change and the run target, so
    /// nothing that could observe the target has a phase at or before the
    /// effect. Cartridge writes stay on the general path: a mapper or a
    /// save-RAM latch will make them map changes.
    fn inline_target(&self, route: Route, req: &CycleReq) -> bool {
        if self.exec.exact() || self.grant || self.i > usize::from(SOUND) {
            return false;
        }
        if self.i == usize::from(SOUND) {
            matches!(route.target, Target::SoundRam | Target::SoundFloat)
                && !route.uses(Resource::Main)
        } else {
            match route.target {
                Target::TmssRom | Target::WorkRam => !route.uses(Resource::Sound),
                // Only immutable ROM reads. DRAM, mailbox, controls and DMA
                // still need their ordered device effects.
                Target::Svp => {
                    !X::OBSERVED
                        && route.address < 0x20_0000
                        && matches!(req.kind, CycleKind::Read | CycleKind::Fetch)
                        && !route.uses(Resource::Sound)
                }
                Target::Cartridge => {
                    self.extension.inline_cart(route, req) && !route.uses(Resource::Sound)
                }
                _ => false,
            }
        }
    }

    fn can_inline_edge(&self, edge: u64, route: Route, req: &CycleReq) -> bool {
        edge < self.until()
            && ((N == 2 || self.active & !CPUS == 0) && !X::STEPPED
                || !self.peer_at_or_before(
                    route,
                    req,
                    edge,
                    #[cfg(test)]
                    SchedulerPath::InlinePeerCheck,
                ))
    }

    fn peer_at_or_before(
        &self,
        route: Route,
        req: &CycleReq,
        at: u64,
        #[cfg(test)] path: SchedulerPath,
    ) -> bool {
        let i = self.slot();
        #[cfg(test)]
        if matches!(path, SchedulerPath::InlinePeerCheck) {
            self.exec.path_hit(path);
        }
        let is_toucher = |i: usize| {
            at >= self.sources[i].0 && {
                #[cfg(test)]
                if matches!(path, SchedulerPath::StartTouchers) {
                    self.exec.path_hit(path);
                }
                let touched = resources(route, req);
                Resource::MD
                    .into_iter()
                    .any(|r| touched & r.bit() != 0 && self.exec.table.touchers(r) & (1 << i) != 0)
            }
        };
        if N == 2 || self.active & !CPUS == 0 {
            is_toucher(i ^ 1)
        } else {
            masters(self.active & !(1 << i)).any(is_toucher)
        }
    }

    fn trace_inline(
        &mut self,
        req: &CycleReq,
        route: Route,
        edge: u64,
        data: u32,
        status: CycleStatus,
    ) {
        for class in [Class::Sample, Class::Change] {
            trace(self.exec, req, route, class, edge, data, status);
        }
        self.exec
            .count(|c| c.masters[self.i].inline_completions += 1);
    }

    fn can_look_ahead(&self, route: Route, req: &CycleReq, edge: u64, covered: bool) -> bool {
        edge < self.horizon
            && edge < self.exec.target
            && covered
            && (req.master != SOUND
                || !matches!(req.kind, CycleKind::Fetch | CycleKind::Iack)
                || self.active & (1 << MAIN) == 0
                || edge % M != 0)
            && Resource::MD_BUSES.into_iter().all(|bus| {
                !route.uses(bus) || {
                    let reservation = self.board.state.reservations[bus as usize];
                    reservation.holds_through(req.master, edge)
                }
            })
    }

    fn count_lookahead(&mut self, edge: u64) {
        #[cfg(test)]
        if edge >= self.until() {
            self.exec.path_hit(SchedulerPath::EarlyEffect);
        }
        if X::COUNTED && edge >= self.until() {
            self.exec.count(|c| c.masters[self.i].lookahead += 1);
        }
    }

    fn inline_effect(&mut self, edge: u64) {
        let i = self.slot();
        if let Some(effect) = Effect::at(self.board, &mut self.extension, self.exec, i, edge) {
            *self.effect_deadline = NEVER;
            self.trace_inline(&effect.req, effect.route, edge, effect.data, effect.status);
            if effect.entry.object.is_none() {
                *self.device_deadline = None;
            }
            effect.apply(self.board, &mut self.extension, self.exec, edge);
        }
    }

    fn complete_inline(
        &mut self,
        req: &CycleReq,
        route: Route,
        timing: Timing,
        edge: u64,
        entry: effects::Entry,
        local: bool,
    ) -> Access {
        // The same storage read/change and reservation witness serve both
        // paths. Skip device sampling only for a certified local descriptor.
        let (data, status) = if local {
            let rom = storage_rom(&self.extension, route, req);
            #[cfg(test)]
            {
                port_coverage::hit(route.target, true);
                if rom.is_some() {
                    linear_rom_coverage::hit();
                }
            }
            self.board
                .read(route, req, edge, self.exec, None, entry.object, rom, None)
        } else {
            sample_effect(
                self.board,
                &mut self.extension,
                route,
                req,
                edge,
                self.exec,
                entry,
            )
        };
        let value = if req.kind.is_write() { req.data } else { data };
        cpu_origin(
            self.exec,
            self.board,
            &self.extension,
            route,
            req,
            edge,
            (value, status),
        );
        self.trace_inline(req, route, edge, data, status);
        // All inline targets leave the lines and map alone. The receipt is
        // returned directly, while each arbiter retains its reservation.
        let storage = entry.object;
        if storage.is_none() {
            *self.device_deadline = None;
            self.extension.apply(
                self.exec.exec.md_hooks(|| {
                    bus_cause(
                        req,
                        route,
                        timing,
                        status,
                        self.board.config.reverse_priority,
                    )
                }),
                route,
                req,
                edge,
            );
        }
        if E::SNOOPS_MAIN_WRITES && main_ram_write(storage, req) {
            self.extension
                .snoop_main_write(self.exec.exec.md_device_hooks(), route, req, edge);
        }
        observe_adapter(self.board, &self.extension, route, req, edge, self.exec);
        self.board
            .change(route, req, data, edge, storage, self.exec, || {
                (timing, status)
            });
        Effect {
            route,
            req: *req,
            timing,
            data,
            status,
            entry,
        }
        .emit(self.exec, edge, self.board, &self.extension);
        Access::Done(Cycle {
            grant: timing.grant,
            sample: timing.sample,
            effect: edge,
            end: timing.end.unwrap(),
            data,
            status,
        })
    }

    fn count_refusal(&mut self, req: &CycleReq, route: Route, at: u64, posted: bool) {
        self.refusal = Some(if at >= self.exec.target {
            StopCause::Target
        } else if at >= self.until() {
            StopCause::Bound
        } else if earliest(self.board, req, route, at, self.clock()) != at {
            StopCause::PostedBusy
        } else {
            StopCause::PostedTie
        });
        #[cfg(feature = "x32-bench")]
        if X::STRUCTURAL && self.refusal == Some(StopCause::PostedBusy) {
            use crate::structural::{BoundaryEvent, ORIGINS, Record};
            let bus = if route.uses(Resource::Bridge) {
                "bridge"
            } else if route.uses(Resource::Main) {
                "main"
            } else {
                "sound"
            };
            self.exec.structural(Record::Boundary(
                BoundaryEvent::MdBusWait,
                ORIGINS[self.i],
                bus,
                1,
            ));
        }
        self.exec.count(|c| {
            c.masters[self.i].refusals += 1;
            c.masters[self.i].posts += u64::from(!posted);
            for (i, bus) in Resource::MD_BUSES.into_iter().enumerate() {
                let arbiter = self.board.state.reservations[i];
                if (route.uses(bus)
                    || (bus == Resource::Main
                        && req.master == MAIN
                        && arbiter.held
                        && route.uses(Resource::Sound)))
                    && arbiter.earliest(req) > at
                {
                    c.buses[i].waits += 1;
                }
            }
        });
    }

    #[cfg(feature = "serial-measurement")]
    fn measure_start(&mut self, req: &CycleReq, route: Route, timing: Timing, at: u64) {
        let banked = req.master == SOUND && route.uses(Resource::Main) && req.addr & 0x8000 != 0;
        let resource = match route.target {
            Target::Cartridge if self.extension.selects_cartridge_save(route.address, req) => {
                Resource::CartridgeSave
            }
            Target::Cartridge => Resource::Cartridge,
            Target::Float if crate::x32::map::Comm::md_offset(req).is_some() => Resource::Comm,
            Target::Float if crate::x32::md_stream_port(req) => {
                crate::x32::video::storage(req.addr, false)
                    .unwrap_or(crate::Storage::X32AdapterControl)
                    .resource()
            }
            _ if route.uses(Resource::Bridge) => Resource::Bridge,
            _ if route.uses(Resource::Main) => Resource::Main,
            _ => Resource::Sound,
        };
        let mut floor = Bound::UNBOUNDED;
        for i in masters(self.active) {
            let next = if i == self.i {
                timing.end.unwrap_or(at)
            } else {
                self.sources[i].0.max(at)
            };
            floor.include(next, 1 << i);
        }
        if let Some(effect) = timing.effect {
            floor.include(effect, Bound::EFFECT | (1 << self.i));
        }
        self.exec.measure(at, Mark::M(floor));
        self.exec.measure(
            at,
            Mark::Start {
                master: req.master,
                banked,
                resource,
                end: timing.end,
            },
        );
    }

    fn reserve(&mut self, req: &CycleReq, route: Route, timing: Timing, main_end: Option<u64>) {
        if self.board.svp && (route.target == Target::Svp || req.master == super::chips::DMA) {
            let resource = match route.address {
                0..=0x1f_ffff if route.target != Target::TmssRom => Some(0),
                0x30_0000..=0x37_ffff | 0x39_0000..=0x3a_ffff => Some(1),
                _ => None,
            };
            if let Some(i) = resource {
                self.board.state.svp_buses[i].reserve(req, main_end);
            }
        }

        for (i, bus) in Resource::MD_BUSES.into_iter().enumerate() {
            let arbiter = &mut self.board.state.reservations[i];
            let locked =
                req.kind == CycleKind::RmwWrite && arbiter.rmw && arbiter.owner == Some(req.master);
            if route.uses(bus) || locked {
                let end = if bus == Resource::Main {
                    main_end
                } else {
                    timing.end
                };
                arbiter.reserve(req, end);
                self.exec.count(|c| c.buses[i].grants += 1);
                if X::OBSERVED && X::Obs::BUS_STREAMS {
                    self.exec.reserve(
                        bus as u16,
                        &Reservation {
                            master: req.master,
                            seq: req.seq,
                            grant: Time::md(timing.grant),
                            end: end.map(Time::md),
                        },
                    );
                }
            }
        }
    }
    #[allow(clippy::too_many_lines)] // Grant validation and reservation precede either completion path.
    fn request_cycle(&mut self, req: &CycleReq) -> Access {
        let i = self.slot();
        let record = &mut self.board.state.transactions[i];
        if record.granted(req.master, req.seq) {
            if let Some(cycle) = record.retire() {
                self.board.state.clear_route(i);
                return Access::Done(cycle);
            }
            let timing = record.timing();
            if X::COUNTED && timing.effect.is_none() {
                self.refusal = Some(StopCause::OpenWait);
            }
            return Access::Granted(timing);
        }
        let phase = record.phase();
        let posted = phase == RecordPhase::Posted;
        let local = if self.exec.exact() || self.exec.serial_stream() {
            None
        } else {
            self.decode.route(req, self.board.internal_boot())
        };
        #[cfg(test)]
        if !X::STEPPED && !X::OBSERVED {
            port_coverage::hit(local.map_or(Target::Open, |r| r.target), false);
        }
        let route = local.unwrap_or_else(|| {
            self.extension
                .route(self.board.route_profile(req, E::PBC), req)
        });
        #[cfg(feature = "x32-bench")]
        self.census_request(req, route, local, phase);
        #[cfg(test)]
        assert_eq!(
            route,
            self.extension
                .route(self.board.route_profile(req, E::PBC), req)
        );
        let at = req.request.edge.max(self.at);
        // RESET's committed pin cycle cannot be moved by an external owner.
        // Treat its remaining duration as an exceptional handoff barrier.
        if req.master == SOUND && route.uses(Resource::Main) {
            let main = &self.board.state.transactions[usize::from(MAIN)];
            if main.req().kind == CycleKind::Pin
                && matches!(main.phase(), RecordPhase::Granted | RecordPhase::Effected)
                && let Some(end) = main.timing().end
            {
                self.board.state.bank_resume = self
                    .board
                    .state
                    .bank_resume
                    .max(align(usize::from(SOUND), end));
            }
        }
        if self.exec.audit() {
            self.floor_audit.start(self.exec, req.master, at, posted);
        }
        let waits_for_peer = !self.grant
            && self.peer_at_or_before(
                route,
                req,
                at,
                #[cfg(test)]
                SchedulerPath::StartTouchers,
            );
        if waits_for_peer
            || earliest(self.board, req, route, at, self.clock()) != at
            || at >= self.until()
        {
            if !posted {
                self.board.state.transactions[i] = Transaction::posted(*req);
            }
            if X::COUNTED {
                self.count_refusal(req, route, at, posted);
            }
            return Access::Posted;
        }
        let response = match self.extension.post_adapter_at(*req, route, at) {
            Some(Access::Posted) => {
                self.board.state.transactions[i] = Transaction::posted(*req);
                return Access::Posted;
            }
            Some(Access::Granted(receipt)) => {
                let charged = if self.extension.crossing_route(route, req) {
                    self.extension
                        .response(route, req, at)
                        .unwrap_or_else(|| {
                            timing(self.board, route, req, at, self.clock().period.get())
                        })
                        .1
                } else {
                    crate::x32::video::md_clocks(req)
                };
                let main_end = if req.master == SOUND && route.uses(Resource::Main) {
                    // The adapter receipt carries the outer Z80 cycle. Keep
                    // the MD main-bus overlap separate on this path as well.
                    let (_, _, overlap) =
                        timing(self.board, route, req, at, self.clock().period.get());
                    overlap
                        .zip(receipt.effect)
                        .map(|(end, effect)| end.max(effect))
                } else {
                    receipt.end
                };
                Some((receipt, charged, main_end))
            }
            Some(Access::Done(_)) => unreachable!("outward grant requires a continuation"),
            None => self.extension.response(route, req, at),
        };
        let (mut timing, charged, mut main_end, refresh_wait) = match response {
            Some((timing, charged, main_end)) => (timing, charged, main_end, 0),
            None => timing_with_refresh(self.board, route, req, at, self.clock().period.get()),
        };
        let fifo_wait = self.extension.fifo_wait(route, req);
        if fifo_wait {
            timing.effect = None;
            timing.end = None;
            if timing.sample != SampleAt::None {
                timing.sample = SampleAt::Open;
            }
            main_end = None;
        }
        let entry = if local.is_some() {
            effects::entry(route.target, req.master, req.kind, true)
        } else {
            effect_entry::<X, N>(self.board, &self.extension, route, req)
        };
        let invalid_open =
            timing.effect.is_none() && (response.is_some() || fifo_wait) && entry.object.is_some();
        if invalid_open || !reservation_valid(route, timing, main_end) {
            self.exec.audit_access(
                entry
                    .object
                    .map_or(crate::Storage::BusControl, Object::storage),
                req.master,
                at,
                if invalid_open {
                    crate::AuditDeclaration::OpenStorage
                } else {
                    crate::AuditDeclaration::InvalidReservation
                },
            );
            if !posted {
                self.board.state.transactions[i] = Transaction::posted(*req);
            }
            return Access::Posted;
        }
        if charged == 0 || !timing.valid_for(req.request.edge) || timing.grant != at {
            if !posted {
                self.board.state.transactions[i] = Transaction::posted(*req);
            }
            return Access::Posted;
        }
        // SLOT 0 is the 68000 specialization and SLOT 1 the Z80's. The VDP
        // DMA is a main-bus master sharing the 68000 address map but runs on
        // the indexed device path (SLOT >= 2), so the master check, not the
        // slot alone, admits it alongside the 68000. Both masters float the
        // sound aperture when the board decode finds no sound grant (see
        // decode::Map::route and BoardState's `sound_accessible`); the Z80
        // reaches its own RAM/YM on the sound bus and never takes this
        // main-bus Float route, so it does not fire here. The observer
        // stays opt-in and cold (see GuestWatch::sound_denied).
        if (SLOT == 0 || req.master == DMA)
            && route.target == Target::Float
            && (0xa0_0000..=0xa0_ffff).contains(&route.address)
        {
            // The granted board decode already rejected the sound aperture.
            self.extension
                .observe_sound_denial(req, self.board.state.reset[1].level != 0, at);
        }
        if E::ADAPTER
            && X::OBSERVED
            && req.master == SOUND
            && req.kind.is_write()
            && matches!(route.address, 0x84_0000..=0x9f_ffff | 0xa1_5100..=0xa1_53ff)
        {
            self.exec.event(
                SOUND,
                &Event::Adapter {
                    strict: true,
                    observation: top_bus::AdapterObservation::Z80WriteLockup,
                    addr: route.address,
                    at,
                },
            );
        }
        let inline_target = if local.is_some() {
            !self.grant
        } else {
            self.inline_target(route, req)
        };
        let class = if local.is_some() && self.foreign == 0 {
            // Each local object has one matching witness. A main-CPU fetch
            // also owns residue; its main-bus reservation covers that latch.
            Some(GrantClass {
                entry,
                covered: true,
            })
        } else {
            (i <= usize::from(SOUND)).then(|| GrantClass::new::<N>(entry, route, req, self.foreign))
        };
        #[cfg(test)]
        if let Some(class) = class {
            assert_eq!(
                class.covered,
                GrantClass::new::<N>(
                    effect_entry::<X, N>(self.board, &self.extension, route, req),
                    route,
                    req,
                    self.foreign
                )
                .covered
            );
        }

        #[cfg(feature = "serial-measurement")]
        if X::MEASURE && route.buses != 0 {
            self.measure_start(req, route, timing, at);
        }
        if req.master == SOUND && req.addr >= 0x8000 && route.uses(Resource::Main) {
            let projected = self::timing(self.board, route, req, at, self.clock().period.get());
            let open_memory = timing.end.is_none()
                && projected.0.end.is_some()
                && ordinary_bank(route, req)
                && route.target != Target::Open;
            if timing.end.is_some() || open_memory {
                self.board.bank_stolen += 8;
            }
            if open_memory {
                self.board.state.bank_main_end = projected.2.unwrap();
            } else if timing.end.is_some() {
                self.board.state.bank_resume = 0;
                self.board.state.bank_main_end = 0;
            }
        }
        if req.master == MAIN
            && (matches!(req.kind, CycleKind::Iack | CycleKind::Pin)
                || (E::ADAPTER
                    && response.is_some()
                    && crate::x32::video::storage(req.addr, false)
                        == Some(crate::Storage::X32Cram)
                    && charged > 4 + u32::from(req.extra_clocks)))
            && let Some(end) = timing.end
        {
            // A committed peripheral/pin handshake or PEN wait can outlive the
            // normal bank cycle. Retain its readiness even if lookahead
            // retires the receipt before the Z80 reaches its request.
            self.board.state.bank_resume = self
                .board
                .state
                .bank_resume
                .max(align(usize::from(SOUND), end));
        }
        if req.master == MAIN
            && req.kind == CycleKind::RmwWrite
            && bank_claim(self.board)
            && let Some(end) = timing.end
        {
            // Finish the already committed TAS lock before admitting BR.
            self.board.state.bank_resume = align(usize::from(SOUND), end);
        }
        // The first grant was synchronized by the scheduler. For a later
        // grant in this CPU entry the DSP must see the previous reservation
        // through the grant tick itself. No peer or effect can intervene
        // before the port bound.
        if !X::OBSERVED
            && self.board.svp
            && route.target == Target::Svp
            && at > self.at
            && !self.exec.exact()
        {
            self.extension.before_shared_grant(
                self.exec.exec.hooks(),
                DeviceView::from_board(self.board),
                at,
            );
        }
        self.reserve(req, route, timing, main_end);
        if response.is_none()
            && let Some(overclock) = &mut self.board.overclock
            && let Some(own) = own_work(route, req)
        {
            // Every refusal is behind: this is the one charge of the cycle.
            overclock.charge(own);
        }
        // A full FIFO may add a separate stall after this grant.
        if X::Obs::BUS_IRQ_TELEMETRY
            && self.exec.md_wants_bus_irq
            && req.master <= SOUND
            && (at > req.request.edge || refresh_wait > 0)
        {
            let hooks = self.exec.exec.md_device_hooks();
            emit_grant_waits(
                req,
                route,
                at,
                self.board.state.busreq.level != 0,
                if timing.end.is_some() {
                    refresh_wait
                } else {
                    0
                },
                &mut |event| hooks.bus_irq(event),
            );
        }
        if timing.end.is_none() {
            *self.device_deadline = None;
            if self.exec.audit() && route.target == Target::VdpData {
                // The device sees the open strobe before its effect edge.
                self.floor_audit.device = Promise::default();
            }
        }
        // A fresh request can leave the record idle from start to receipt.
        // Other cases publish the latched request before the grant.
        let inline_edge = match timing.effect {
            Some(edge)
                if timing.result_first()
                    && (inline_target && self.can_inline_edge(edge, route, req)
                        || self.can_look_ahead(
                            route,
                            req,
                            edge,
                            class.is_some_and(|c| c.covered),
                        )) =>
            {
                Some(edge)
            }
            _ => None,
        };
        let direct = phase == RecordPhase::Idle && inline_edge.is_some();
        if !direct {
            let record = &mut self.board.state.transactions[i];
            if !posted {
                *record = Transaction::posted(*req);
            }
            let granted = record.grant(u16::from(route.target as u8), timing, charged);
            debug_assert!(granted);
            self.board.state.set_route(i, route);
            self.board.grant_classes[i] = class;
        }

        self.exec.count(|c| c.masters[i].grants += 1);
        trace(self.exec, req, route, Class::Start, at, 0, CycleStatus::Ok);
        if let Some(edge) = inline_edge {
            self.count_lookahead(edge);
            if direct {
                return self.complete_inline(req, route, timing, edge, entry, local.is_some());
            }
            self.inline_effect(edge);
            if let Some(cycle) = self.board.state.transactions[i].retire() {
                self.board.state.clear_route(i);
                return Access::Done(cycle);
            }
        }
        if !inline_target && let Some(edge) = timing.effect {
            self.bound = self.bound.min(edge);
            if entry.object.is_none() {
                self.horizon = self.horizon.min(edge);
            }
        }
        if X::COUNTED && timing.effect.is_none() {
            self.refusal = Some(StopCause::OpenWait);
        }
        // Only a timed grant that survives this entry publishes a deadline.
        // A retired receipt has already cleared its deadline at application.
        if let Some(edge) = timing.effect.filter(|_| inline_edge.is_none()) {
            *self.effect_deadline = edge;
        }
        Access::Granted(timing)
    }

    fn wants_origins(&mut self) -> bool {
        X::OBSERVED
            && X::Obs::ENABLED
            && X::Obs::PHYSICAL_EVIDENCE
            && self
                .exec
                .exec
                .observer()
                .is_some_and(|o| o.wants_physical_evidence())
    }

    fn sound_origin(&mut self, event: obs::MdOrigin) {
        if SLOT == 1
            && self.wants_origins()
            && let Some(observer) = self.exec.exec.observer()
        {
            observer.md_origin(event);
        }
    }

    fn finish_cycle(&mut self, master: u8, seq: u32) -> Finish {
        let i = self.slot();
        let record = &self.board.state.transactions[i];
        if !record.granted(master, seq) || record.is_abandoned() {
            return Finish::Pending;
        }
        if record.phase() == RecordPhase::Effected {
            let record = &mut self.board.state.transactions[i];
            record.mark_sample_taken();
            let cycle = record.retire().expect("effected record retains a result");
            self.board.state.clear_route(i);
            return Finish::Done(cycle);
        }
        let timing = record.timing();
        let req = *record.req();
        let route = self.board.state.route(i);
        let unapplied = record.pending_effect();
        let early = timing.effect.is_some_and(|effect| effect >= self.until());
        let covered = self.board.grant_classes[i].is_some_and(|class| class.covered);
        let lookahead = unapplied.filter(|&edge| self.can_look_ahead(route, &req, edge, covered));
        if early && unapplied.is_some() && lookahead.is_none() {
            // An early refusal spends no phase and leaves the record
            // exactly as if the caller had stopped at the bound.
            return Finish::Pending;
        }

        self.board.state.transactions[i].mark_sample_taken();
        let inline = lookahead.or_else(|| {
            if self.inline_target(route, &req) {
                timing
                    .effect
                    .filter(|&edge| self.can_inline_edge(edge, route, &req))
            } else {
                None
            }
        });
        if let Some(edge) = inline {
            self.count_lookahead(edge);
            self.inline_effect(edge);
        }
        if let Some(cycle) = self.board.state.transactions[i].retire() {
            self.board.state.clear_route(i);
            Finish::Done(cycle)
        } else {
            if X::COUNTED {
                self.refusal = Some(if timing.effect.is_none() {
                    StopCause::OpenWait
                } else {
                    StopCause::EffectWait
                });
            }
            Finish::Pending
        }
    }
}

impl<E: PortResponses<N>, X: Exec, const N: usize, const SLOT: usize> top_bus::Bus
    for Port<'_, '_, E, X, N, SLOT>
{
    const OBSERVED: bool = X::OBSERVED;
    const ACCESS_PROBES: bool = X::OBSERVED && X::Obs::BUS_PROBES != top_bus::bus_probes::NONE;
    const ACCESS_PROBE_STATUS: bool = X::Obs::BUS_PROBES & top_bus::bus_probes::READ != 0;
    const INSTRUCTION_BYTES: bool = X::OBSERVED && X::Obs::MD_BYTES;
    const STACK_BOUNDARIES: bool = X::OBSERVED && X::Obs::STACK_BOUNDARIES;
    fn stack_boundary(&mut self, event: obs::StackBoundary) {
        if let Some(observer) = self.exec.exec.observer() {
            observer.md_stack(master_id(self.i), event, self.board.state.bank_value());
        }
    }
    const RULE_REGISTERS: bool = X::Obs::RULE_EVENTS;
    fn wants_pc_registers(&self, master: u8, pc: u32) -> bool {
        self.exec.exec.wants_pc_registers(master, pc)
    }
    fn pc_registers(&mut self, registers: obs::RegisterSample) {
        if let Some(obs) = self.exec.exec.observer() {
            obs.md_registers(Some(registers));
        }
    }
    fn instruction_bytes(&mut self, address: u32, bytes: &[u8]) {
        if Self::INSTRUCTION_BYTES
            && let Some(observer) = self.exec.exec.observer()
        {
            if X::Obs::ENABLED && X::Obs::PHYSICAL_EVIDENCE && observer.wants_physical_evidence() {
                observer.md_origin(if SLOT == 0 {
                    obs::MdOrigin::MainByte { at: self.at }
                } else {
                    obs::MdOrigin::SoundByte
                });
            }
            observer.md_bytes(master_id(self.i), address, bytes);
        }
    }
    const COUNT_STEPS: bool = X::COUNTED;

    #[cfg(feature = "serial-measurement")]
    fn phase_step(&mut self, edge: u64) {
        self.exec.measure(
            edge.max(self.at).min(self.bound - 1),
            Mark::Step(master_id(self.i)),
        );
    }

    fn step(&mut self) {
        self.exec.count(|c| c.masters[self.i].steps += 1);
    }

    fn cycle(&mut self, req: &CycleReq) -> Access {
        let hooks = self.exec.exec.hooks();
        let _scope = hooks.scope(Stage::Scheduler);
        hooks.work(Stage::Scheduler, 1);
        if SLOT == 0 {
            self.extension.md_wait(req.request.edge, self.exec);
        }
        let access = self.request_cycle(req);
        if X::OBSERVED
            && SLOT == 1
            && let Access::Done(cycle) = access
        {
            self.sound_origin(obs::MdOrigin::SoundReceipt {
                at: cycle.effect,
                seq: req.seq,
            });
        }
        access
    }

    fn finish(&mut self, master: u8, seq: u32) -> Finish {
        let _scope = self.exec.exec.hooks().scope(Stage::Scheduler);
        let finish = self.finish_cycle(master, seq);
        if X::OBSERVED
            && SLOT == 1
            && let Finish::Done(cycle) = finish
        {
            self.sound_origin(obs::MdOrigin::SoundReceipt {
                at: cycle.effect,
                seq,
            });
        }
        finish
    }

    fn abandon(&mut self, master: u8, at: u64) -> u64 {
        self.exec.count(|c| c.masters[self.i].offers += 1);
        let s = &mut self.board.state;
        s.decided[self.i] = s.reset[self.i].edge_id;
        s.awaiting_release[self.i] = true;
        let record = &mut s.transactions[self.i];
        *self.device_deadline = None;
        let mut free = record.abandon().unwrap_or(at).max(at);
        if master == SOUND {
            s.bank_main_end = 0;
        }
        // An abandoned physical beat still owes its effect. A revoked
        // pin cycle loses its deadline here, before further CPU steps.
        *self.effect_deadline = record.pending_effect().unwrap_or(NEVER);
        if record.phase() == RecordPhase::Idle {
            s.clear_route(self.i);
        }
        for arbiter in s.reservations.iter_mut().chain(&mut s.svp_buses) {
            // The bus can remain occupied after an effect-first result
            // retired the transaction (ADR-0007 §5, scenario k).
            free = free.max(arbiter.abandon(master, at));
        }
        // Not reached (4e-2c review sweep: host reset at every edge of a
        // RESET pulse, Play and one-step Exact). `pin` is set by the effect
        // of RESET's first Pin; `decide_reset` revokes that Pin only before
        // its effect and masks reset from its commit to the second Pin's.
        // Release builds keep the release as the safe outcome.
        debug_assert!(
            master != MAIN || !s.pin,
            "68000 reset accepted with the RESET pin asserted at {at}"
        );
        if master == MAIN && s.pin {
            s.pin = false;
            self.extension.reset_pin(Time::md(at), false);
            if E::ADAPTER && X::OBSERVED {
                self.exec.event(
                    master,
                    &Event::Adapter {
                        strict: true,
                        observation: top_bus::AdapterObservation::ResetPin(false),
                        addr: 0,
                        at,
                    },
                );
            }
        }
        free
    }

    fn dismiss(&mut self, _master: u8, _at: u64) {
        self.exec.count(|c| c.masters[self.i].offers += 1);
        let s = &mut self.board.state;
        s.decided[self.i] = s.reset[self.i].edge_id;
    }

    fn exit_reset(&mut self, master: u8, at: u64) {
        debug_assert_eq!(usize::from(master), self.i);
        debug_assert!(at < self.until());
        self.board.state.awaiting_release[self.i] = false;
    }

    fn granted(&self, master: u8, seq: u32) -> bool {
        self.board.state.transactions[self.i].granted(master, seq)
    }

    fn until(&self) -> u64 {
        if X::OBSERVED {
            self.bound.min(self.exec.target)
        } else {
            self.bound
        }
    }

    fn charge(&mut self, nominal: u16) -> u32 {
        let clocks = match &mut self.board.overclock {
            Some(overclock) if self.i == usize::from(MAIN) => overclock.charge(nominal),
            _ => u32::from(nominal.max(1)),
        };
        self.exec
            .count(|c| c.masters[self.i].internal_clocks += u64::from(clocks));
        clocks
    }

    fn fold_start(&self) -> bool {
        !self.exec.exact()
    }

    fn boundary_horizon(&self) -> u64 {
        self.exec
            .combined_boundary_horizon()
            .unwrap_or(self.exec.stop_at)
    }

    fn interrupt_at(&mut self, accepted: Option<u64>) {
        self.exec.irq_at[self.i] = accepted.map(Time::md);
    }

    fn interrupt_accepted(&mut self, accepted: u64, level: u8) {
        self.interrupt_at(Some(accepted));
        if X::Obs::BUS_IRQ_TELEMETRY && self.exec.md_wants_bus_irq && self.i < 2 {
            let source = if self.i == usize::from(SOUND) {
                top_bus::IrqSource::Z80Int
            } else {
                top_bus::IrqSource::m68k(level)
            };
            self.exec
                .exec
                .md_device_hooks()
                .bus_irq(top_bus::BusIrqEvent::IrqAck {
                    source,
                    level,
                    at: Time::md(accepted),
                });
        }
    }

    fn instruction_retired(&mut self, _: u64) {
        self.exec.exec.hooks().work(
            if self.i == 0 {
                Stage::M68000
            } else {
                Stage::Z80
            },
            1,
        );
    }

    fn committed(&mut self, at: u64) {
        self.exec.last_commit[self.i] = at;
    }

    #[allow(clippy::inline_always)] // Keep legacy write probes on their existing event path.
    #[inline(always)]
    fn completed_probe(&mut self, event: ProbeEvent, status: CycleStatus) {
        if !Self::OBSERVED {
            return;
        }
        if let ProbeEvent::After {
            master,
            addr,
            size,
            pc,
            data,
            kind,
            at,
        } = event
        {
            self.probe(&ProbeEvent::AfterWithStatus {
                master,
                addr,
                size,
                pc,
                data,
                status,
                kind,
                at,
            });
        } else {
            self.probe(&event);
        }
    }

    #[allow(clippy::inline_always)] // Keep the CPU probe kind visible to the collector.
    #[inline(always)]
    fn probe(&mut self, event: &ProbeEvent) {
        if Self::OBSERVED {
            use top_bus::bus_probes;
            if SLOT == 1
                && matches!(
                    event,
                    ProbeEvent::After { .. } | ProbeEvent::AfterWithStatus { .. }
                )
            {
                self.sound_origin(obs::MdOrigin::SoundEnd);
            }
            let probes = X::Obs::BUS_PROBES;
            match event {
                ProbeEvent::Before { .. } | ProbeEvent::AddressError { .. }
                    if probes & bus_probes::ALL == 0 =>
                {
                    return;
                }
                ProbeEvent::After { kind, .. } | ProbeEvent::AfterWithStatus { kind, .. }
                    if probes & bus_probes::ALL == 0 =>
                {
                    let subscribed = (probes & bus_probes::WRITE != 0 && *kind == CycleKind::Write)
                        || (probes & bus_probes::READ != 0
                            && matches!(kind, CycleKind::Read | CycleKind::RmwRead))
                        || (probes & bus_probes::RMW_WRITE != 0 && *kind == CycleKind::RmwWrite)
                        || (X::Obs::MD_RAM_WRITES && kind.is_write());
                    if !subscribed {
                        return;
                    }
                }
                _ => {}
            }
            if X::OBSERVED
                && X::Obs::MD_EVENTS
                && let Some(observer) = self.exec.exec.observer()
            {
                match *event {
                    ProbeEvent::Insn { master, pc, at } => observer.md_instruction(
                        master,
                        obs::InstructionStart {
                            at: Time::md(at),
                            pc,
                            bank: (master == SOUND).then_some(self.board.state.bank_value()),
                        },
                    ),
                    ProbeEvent::Accept {
                        master,
                        kind: top_bus::InputKind::Interrupt,
                        at,
                    } => {
                        let source = obs::cpu_source(master).expect("MD CPU");
                        let mut fact = obs::ObservationFact::new(
                            obs::CLAIM_IRQ_ACCEPT,
                            obs::KIND_IRQ_ACCEPT,
                            source,
                            source,
                            Time::md(at),
                            obs::Cause::Device,
                            obs::Detail::Accepted,
                        );
                        fact.stage = obs::Stage::CpuDecision;
                        fact.phase = obs::Phase::Accept;
                        observer.md_fact(fact);
                    }
                    _ => {}
                }
            }
            self.exec.probe(event);
            if let ProbeEvent::Accept { master, kind, at } = *event {
                self.exec.event(master, &Event::Input { kind, at });
            }
        }
    }

    fn probe_reset(&mut self, master: u8, decision: u64, free: u64) {
        if Self::OBSERVED {
            let kind = top_bus::InputKind::Reset;
            let event = ProbeEvent::Accept {
                master,
                kind,
                at: decision,
            };
            self.exec.probe_committed(&event, Some(free));
            self.exec
                .event(master, &Event::Input { kind, at: decision });
        }
    }

    fn retain_boundary(&mut self, master: u8, at: u64, handler_pc: Option<u32>) {
        retain_boundary(self.exec, self.i, master, at, handler_pc);
    }

    fn probe_boundary(&mut self, event: &ProbeEvent, commit: u64) {
        if Self::OBSERVED {
            if X::OBSERVED
                && X::Obs::MD_EVENTS
                && let ProbeEvent::HandlerEntry { master, pc, at } = *event
                && let Some(observer) = self.exec.exec.observer()
            {
                let source = obs::cpu_source(master).expect("MD CPU");
                let fact = obs::ObservationFact::handler(
                    source,
                    Time::md(at),
                    pc,
                    self.exec.irq_at[self.i],
                );
                observer.md_fact(fact);
            }
            self.exec.probe_committed(event, Some(commit));
        }
    }
}

#[test]
fn general_entry_samples_keep_the_old_level_on_an_md_drive_edge() {
    // Play and Exact share this function, so only an absolute check sees
    // a wrong line, a late sample or a dropped clip.
    let line = |edge, since| InterruptLine {
        drive: Time::md(edge),
        before: Received {
            level: 0,
            since,
            edge_id: since,
        },
        after: Received {
            level: 1,
            since: since + 1,
            edge_id: since + 2,
        },
    };
    let (a, b) = (line(10, 3), line(20, 7));
    for lines in [[a, b], [b, a]] {
        for at in [0, 9, 10, 11, 19, 20, 21, NEVER] {
            for i in 0..3 {
                let own = lines[usize::from(i != usize::from(MAIN))];
                let level = if at > own.drive.edge {
                    own.after
                } else {
                    own.before
                };
                let clip = at == 10 || at == 20;
                assert_eq!(
                    general_interrupt(&lines, i, at),
                    (level, clip),
                    "entry {i} at {at}"
                );
            }
        }
    }
}

#[test]
fn settled_entry_samples_cover_both_drives_and_both_domains() {
    // Distinct metadata makes a wrong line visible even at equal levels.
    let line = |drive, since| InterruptLine {
        drive,
        before: Received {
            level: 0,
            since,
            edge_id: since,
        },
        after: Received {
            level: 1,
            since: since + 1,
            edge_id: since + 2,
        },
    };
    for domain in [DomainId::Md, DomainId::Cd] {
        let drive = Time { domain, edge: 20 };
        let latest = TIMEBASE.to_ref_floor(drive).max(10);
        let a = line(Time::md(10), 3);
        let b = line(drive, 7);
        for lines in [[a, b], [b, a], [b, b]] {
            for at in [0, 9, 10, 11, 19, 20, 21, latest, latest + 1, NEVER] {
                for i in 0..3 {
                    let sample = settled_interrupt(&lines, i, at);
                    assert_eq!(sample.is_some(), domain == DomainId::Md && at > 20);
                    if let Some(sample) = sample {
                        assert_eq!((sample, false), general_interrupt(&lines, i, at));
                    }
                }
            }
        }
    }
}

#[test]
fn interrupt_snapshot_keeps_the_old_sample_on_the_drive_edge() {
    let receiver = Receiver {
        clock: super::MAIN_CLOCK,
        filter: top_bus::Filter::Direct,
        edge_rule: top_bus::EdgeRule::Into(7),
    };
    let mut line = Receiving::default();
    for (edge, level) in [(M, 7), (2 * M, 4)] {
        line.drive(&TIMEBASE, &receiver, level, Time::md(edge));
        let snapshot = InterruptLine::from_receiver(&line, &receiver);
        for at in [edge - 1, edge, edge + 1] {
            assert_eq!(snapshot.sample(at), line.sample(&TIMEBASE, &receiver, at));
            assert_eq!(snapshot.changes_at(at), at == edge);
        }
    }
}

#[cfg(test)]
#[path = "../../tests/support/port.rs"]
mod port_coverage;

#[cfg(test)]
pub(super) mod deadline_coverage {
    extern crate std;

    use core::cell::Cell;

    #[derive(Debug)]
    pub(super) enum Piece {
        Reset,
        MainEffect,
        SoundEffect,
        DeviceEffect,
    }

    std::thread_local!(static HITS: Cell<Option<[u64; 4]>> = const { Cell::new(None) });

    pub(super) fn hit(piece: Piece) {
        if let Some(mut hits) = HITS.get() {
            hits[piece as usize] += 1;
            HITS.set(Some(hits));
        }
    }

    pub(in crate::md) fn count<T>(run: impl FnOnce() -> T) -> (T, [u64; 4]) {
        HITS.set(Some([0; 4]));
        let result = run();
        (result, HITS.take().unwrap())
    }
}

#[cfg(test)]
#[path = "../../tests/support/observed_edges.rs"]
pub(super) mod observed_edges;

#[cfg(test)]
mod retained_tests {
    extern crate std;
    use super::*;
    use crate::md::MdPass;
    use top_state::Stateful;

    pub(super) fn island() -> MdIsland<2> {
        MdIsland {
            main: top_m68000::M68000::power_on(
                super::super::MAIN_CONFIG,
                super::super::initial_main(),
                0,
            ),
            sound: top_z80::Z80::power_on(super::super::SOUND_CONFIG, 0),
            board: BoardState::new(
                super::super::Board::EARLY_NTSC,
                alloc::boxed::Box::default(),
                alloc::boxed::Box::default(),
                &RESETS,
            ),
            scheduling: Scheduling::default(),
        }
    }
    fn enter(md: &mut MdIsland<2>, from: u64) {
        let mut play = crate::Play;
        let mut exec = Execution::new(&mut play, from + 1, &super::super::FAST);
        let mut extension = ();
        let _runtime = Runtime::new(md, &mut extension, &mut exec, from);
    }

    #[test]
    fn retained_sources_accept_external_reset_and_floor_changes() {
        let mut md = island();
        md.board.state.mode[0] = Mode::Dormant;
        md.board.state.main_wake = Some(210);
        enter(&mut md, 0);
        assert_eq!(md.scheduling.wakes[0], 210);
        enter(&mut md, 211);
        assert_eq!(md.scheduling.wakes[0], 211);
        md.board.host_reset(super::super::board::HostChange {
            at: 212,
            asserted: true,
            input: None,
        });
        enter(&mut md, 212);
        assert_ne!(md.scheduling.pending_resets & 1, 0);
    }

    fn pending_grant() -> MdIsland<2> {
        let mut md = island();
        let req = CycleReq {
            master: MAIN,
            seq: 0,
            request: Time::md(0),
            kind: CycleKind::Write,
            addr: 0xff_0000,
            size: top_bus::Size::Word,
            data: 0xa55a,
            fc: 5,
            refresh: None,
            extra_clocks: 0,
        };
        let route = md.board.route(&req);
        md.board.state.set_route(0, route);
        md.board.state.transactions[0] = Transaction::posted(req);
        assert!(md.board.state.transactions[0].grant(
            u16::from(route.target as u8),
            Timing {
                grant: 0,
                sample: SampleAt::None,
                effect: Some(84),
                end: Some(84)
            },
            4
        ));
        md
    }

    #[test]
    fn retained_policy_switches_are_cold_with_a_pending_grant() {
        struct Observed;
        impl Observer for Observed {
            type Reason = ();
            const ENABLED: bool = true;
            const MD_EVENTS: bool = true;
            fn event(&mut self, _: u8, _: &Event) {}
            fn apply(&mut self, _: u16, _: &Apply) {}
            fn probe(&mut self, _: &ProbeEvent, _: bool) -> top_bus::Flow<()> {
                top_bus::Flow::Continue
            }
        }
        fn inspected(md: &mut MdIsland<2>, kind: crate::TableKind) {
            let mut observed = crate::Inspect::trace(Observed, kind);
            let table = match kind {
                crate::TableKind::Exact => &super::super::EXACT,
                _ => &super::super::FAST,
            };
            let previous = md.scheduling.policy;
            md.scheduling.effect_deadlines[0] = NEVER;
            {
                let mut exec = Execution::new(&mut observed, 2, table);
                let mut extension = ();
                let _runtime = Runtime::new(md, &mut extension, &mut exec, 1);
            }
            assert!(md.scheduling.policy != previous);
            assert_eq!(md.scheduling.effect_deadlines[0], 84);
            assert_eq!(md.board.state.transactions[0].phase(), RecordPhase::Granted);
        }
        let mut md = pending_grant();
        enter(&mut md, 1);
        for _ in 0..2 {
            // Same observed execution type: this isolates table/Exact changes
            // from observer attachment; both transition classes must go cold.
            for table in [
                crate::TableKind::Fast,
                crate::TableKind::Exact,
                crate::TableKind::Fast,
            ] {
                inspected(&mut md, table);
            }
            let previous = md.scheduling.policy;
            md.scheduling.effect_deadlines[0] = NEVER;
            enter(&mut md, 1);
            assert!(md.scheduling.policy != previous);
            assert_eq!(md.scheduling.effect_deadlines[0], 84);
        }
    }

    #[test]
    fn retained_context_is_cold_after_a_mid_grant_restore() {
        let mut md = pending_grant();
        enter(&mut md, 1);
        assert_eq!(md.scheduling.effect_deadlines[0], 84);
        assert!(md.board.grant_classes[0].is_some());
        let mut image = super::super::board::IslandScalars {
            main: top_m68000::M68000::scalar_seed(super::super::initial_main(), 0),
            sound: *md.sound.state(),
            board: md.board.state,
        };
        md.save_scalars(&mut image);
        md.scheduling.effect_deadlines[0] = NEVER;
        md.load_scalars(&image);
        assert!(md.scheduling.policy.is_none());
        assert!(md.board.grant_classes[0].is_none());
        enter(&mut md, 1);
        assert_eq!(md.scheduling.effect_deadlines[0], 84);
        assert!(md.board.grant_classes[0].is_some());
    }

    #[test]
    #[cfg(any(debug_assertions, feature = "calendar-verify"))]
    fn retained_oracle_rejects_each_missing_source_invalidation() {
        for mutant in 0..6 {
            let mut md = island();
            md.board.state.mode[0] = Mode::Dormant;
            enter(&mut md, 0);
            match mutant {
                0 => md.scheduling.active ^= 1,
                1 => md.scheduling.wakes[0] = 42,
                2 => md.scheduling.effect_deadlines[0] = 42,
                3 => md.scheduling.pending_resets ^= 1,
                4 => md.scheduling.reset_deadline = 42,
                _ => md.scheduling.influencers[0] ^= 1,
            }
            // Deliberately skip the constructor's repairs: the every-pass
            // oracle must reject the retained answer before selection.
            let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                let mut play = crate::Play;
                let mut exec = Execution::new(&mut play, 1, &super::super::FAST);
                let runtime: Runtime<'_, '_, (), crate::Play, 2> = Runtime {
                    island: IslandView {
                        main: &mut md.main,
                        sound: &mut md.sound,
                        board: &mut md.board,
                    },
                    active: md.scheduling.active,
                    pending_resets: md.scheduling.pending_resets,
                    decode: md.scheduling.decode,
                    effect_deadlines: md.scheduling.effect_deadlines,
                    scheduling: &mut md.scheduling,
                    extension: &mut (),
                    exec: &mut exec,
                    table: &super::super::FAST,
                    at: 0,
                    settled: [0; 2],
                    device_deadline: None,
                };
                runtime.check_scheduling();
            }));
            assert!(result.is_err(), "mutant {mutant} was consumed");
        }
    }
}

#[cfg(test)]
#[path = "../../tests/support/md_materialization.rs"]
mod materialization_tests;
