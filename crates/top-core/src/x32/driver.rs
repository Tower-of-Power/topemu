// SPDX-License-Identifier: MPL-2.0

#[cfg(feature = "serial-measurement")]
use crate::measurement::{Bound, Mark};
use top_bus::{
    Access, Class, Cycle, CycleReq, CycleStatus, Event, Observer, RecordPhase, Reservation,
    SampleAt, Timing, Transaction,
};
use top_state::{StateError, pod_struct};
use top_time::Time;

use crate::md::{ExpansionSide, NoExpansion};
use crate::{ArbiterId, Exec, Execution, MdExt, System};
#[cfg(test)]
use crate::{ResourceTable, exec::SchedulerPath};

use super::cooperative::{next_irq, take_irqs};
use super::{Harness, M_MASTERS, MASTERS, S32xMachine, S32xProfile, XIsland, decode, rank};
use decode::{BUS_RESOURCES, CART_BUS, Route};

const NEVER: u64 = u64::MAX;

fn video_origin(
    req: &CycleReq,
    at: u64,
    data: u32,
    [a, b]: [top_bus::observe::MdCartByte; 2],
) -> top_bus::observe::Sh2Origin {
    use top_bus::observe::{MdCartByte, Sh2Origin};
    Sh2Origin::cycle(
        req,
        at,
        data,
        [a, b, MdCartByte::Unbacked, MdCartByte::Unbacked],
    )
}

/// Count only accepted grants. The cell census also sees provisional posts
/// and revisits the same record whenever the outer driver returns.
#[cfg(feature = "x32-bench")]
fn count_open_grant<X: Exec>(
    exec: &Execution<'_, X>,
    req: &CycleReq,
    timing: Timing,
    address: u32,
) {
    use crate::structural::{BoundaryEvent, ORIGINS, Record};
    if X::STRUCTURAL && timing.end.is_none() {
        let sh = usize::from(req.master) >= M_MASTERS;
        let target = match super::video::storage(address, sh) {
            Some(crate::Storage::X32Cram) => "palette",
            Some(crate::Storage::X32DrawPage) => "framebuffer",
            Some(_) => "video-register",
            None => "cart",
        };
        exec.structural(Record::Boundary(
            BoundaryEvent::OpenWait,
            ORIGINS[usize::from(req.master)],
            target,
            1,
        ));
    }
}

/// A readiness check can leave the same open device transaction pending on
/// several visits. Count those visits separately from opening the transaction.
#[cfg(feature = "x32-bench")]
fn count_video_retry<X: Exec>(exec: &Execution<'_, X>, record: &Transaction, ready: u64, at: u64) {
    use crate::structural::{BoundaryEvent, ORIGINS, Record};
    if !X::STRUCTURAL
        || ready <= at
        || record.phase() != RecordPhase::Granted
        || record.timing().end.is_some()
    {
        return;
    }
    let req = record.req();
    let sh = usize::from(req.master) >= M_MASTERS;
    let target = match super::video::storage(req.addr, sh) {
        Some(crate::Storage::X32Cram) => "palette",
        Some(crate::Storage::X32DrawPage) => "framebuffer",
        _ => return,
    };
    exec.structural(Record::Boundary(
        BoundaryEvent::Retry,
        ORIGINS[usize::from(req.master)],
        target,
        1,
    ));
}

/// B0 observes intervals on the serial driver; this does not certify a window.
#[cfg(feature = "x32-bench")]
fn cell_cycle<X: Exec>(
    exec: &Execution<'_, X>,
    req: &CycleReq,
    timing: Timing,
    cart: bool,
    address: u32,
    owned: bool,
) {
    if !X::STRUCTURAL {
        return;
    }
    let sh = usize::from(req.master) >= M_MASTERS;
    let address = if sh { address & !0x2000_0000 } else { address };
    let class = if cart {
        "cart"
    } else if if sh {
        address == 0x4012
    } else {
        address == 0xa1_5112
    } {
        "fifo"
    } else if if sh {
        (0x4030..=0x403f).contains(&address)
    } else {
        (0xa1_5130..=0xa1_513f).contains(&address)
    } {
        "pwm"
    } else if super::video::selects(address, sh) {
        if sh && !owned {
            "video-not-owner"
        } else {
            "video"
        }
    } else if if sh {
        (0x4020..=0x402f).contains(&address)
    } else {
        (0xa1_5120..=0xa1_512f).contains(&address)
    } {
        "comm"
    } else {
        "control"
    };
    exec.structural(crate::structural::Record::CellCycle(
        crate::structural::CellCycle {
            master: req.master,
            seq: req.seq,
            select: req.request.edge,
            grant: timing.grant,
            end: timing.end,
            class,
            cart,
            outward: !(sh && owned && class == "video"),
        },
    ));
}

#[cfg(feature = "x32-bench")]
use crate::structural::{
    STOP_MD_CART_POST, STOP_MD_MAP_CHANGE, STOP_MD_OTHER_POST, STOP_MD_RESET, STOP_MD_TIMING_CHANGE,
};

#[derive(Clone, Copy)]
pub(super) struct Transfers {
    pub records: [Transaction; MASTERS],
}

pod_struct!(Transfers { 1 => records: [Transaction; MASTERS] });

struct Outbox {
    requests: [Option<CycleReq>; MASTERS],
}

impl Outbox {
    const fn new() -> Self {
        Self {
            requests: [None; MASTERS],
        }
    }
}

impl MdExt for Outbox {
    fn post_crossing(&mut self, req: CycleReq) -> Option<Access> {
        decode::route(&req)?;
        let slot = &mut self.requests[usize::from(req.master)];
        assert!(slot.is_none());
        *slot = Some(req);
        Some(Access::Posted)
    }
}

#[derive(Clone, Copy)]
pub(super) struct Receipt {
    pub req: CycleReq,
    pub cycle: Cycle,
}

fn advance_board<X: Exec>(
    md: &mut crate::MdMachine,
    exec: &mut Execution<'_, X>,
    from: u64,
    limit: u64,
) {
    if from < limit {
        #[cfg(test)]
        exec.path_hit(SchedulerPath::X32BoardAdvance);
        exec.fault_window(from, limit, |exec, from| md.run_x32(exec, from));
    }
}

impl Harness {
    fn run<X: Exec>(
        &mut self,
        exec: &Execution<'_, X>,
        limits: [u64; M_MASTERS],
        reverse: bool,
        port: &mut Outbox,
    ) {
        #[cfg(not(test))]
        let _ = exec;
        #[cfg(test)]
        exec.path_hit(SchedulerPath::X32MWindow);
        self.port.run(limits, reverse, port, || {
            #[cfg(test)]
            exec.path_hit(SchedulerPath::X32MPost);
        });
    }
}

impl XIsland {
    fn run<X: Exec>(
        &mut self,
        exec: &Execution<'_, X>,
        limits: [u64; super::X_MASTERS],
        reverse: bool,
        port: &mut Outbox,
    ) {
        #[cfg(not(test))]
        let _ = exec;
        #[cfg(test)]
        exec.path_hit(SchedulerPath::X32XWindow);
        self.port.run(limits, reverse, port, || {
            #[cfg(test)]
            exec.path_hit(SchedulerPath::X32XPost);
        });
    }

    fn effect(&mut self, req: CycleReq) -> u32 {
        let target = if decode::object(req.addr) == decode::COMM {
            &mut self.port.latch
        } else {
            &mut self.sdram_fixture
        };
        latch(target, req)
    }
}

fn latch(target: &mut u32, req: CycleReq) -> u32 {
    if req.kind.is_write() {
        *target = req.data;
    }
    *target
}

impl Transfers {
    pub(super) fn new() -> Self {
        Self {
            records: [Transaction::default(); MASTERS],
        }
    }

    #[allow(clippy::needless_pass_by_value)] // The driver consumes the island's outbox.
    fn accept(&mut self, outbox: Outbox) {
        for (record, req) in self.records.iter_mut().zip(outbox.requests) {
            if let Some(req) = req {
                assert_eq!(record.phase(), RecordPhase::Idle);
                *record = Transaction::posted(req);
            }
        }
    }

    fn next_phase(&self) -> u64 {
        self.records
            .iter()
            .filter_map(|record| match record.phase() {
                RecordPhase::Granted => record.pending_effect(),
                RecordPhase::Effected => record.timing().end,
                RecordPhase::Idle | RecordPhase::Posted => None,
            })
            .min()
            .unwrap_or(NEVER)
    }

    fn occupied(record: &Transaction, route: Route) -> u8 {
        if !matches!(record.phase(), RecordPhase::Granted | RecordPhase::Effected) {
            0
        } else if record.timing().end.is_some() {
            route.buses()
        } else {
            // An open cart wait retains the initiator grant.
            route.initiator
        }
    }

    pub(super) fn validate(&self) -> Result<(), StateError> {
        let mut occupied = 0;
        for (i, record) in self.records.iter().enumerate() {
            if !record.is_valid() || record.is_abandoned() {
                return Err(StateError::InvalidScalar);
            }
            if record.phase() == RecordPhase::Idle {
                continue;
            }
            let req = record.req();
            let route = decode::route(req).ok_or(StateError::InvalidScalar)?;
            let timing = record.timing();
            let held = Self::occupied(record, route);
            if usize::from(req.master) != i
                || !decode::start_fits(req.request.edge)
                || occupied & held != 0
                || (held != 0
                    && (record.target() != route.storage as u16
                        || record.charged() != 1
                        || !matches!(timing.sample, SampleAt::None)
                        || timing.end.is_none() && !route.cart()
                        || timing.effect.zip(timing.end).is_some_and(|(effect, end)| {
                            effect
                                .checked_sub(route.lead)
                                .is_none_or(|at| at < timing.grant)
                                || effect.checked_add(route.hold) != Some(end)
                        })))
            {
                return Err(StateError::InvalidScalar);
            }
            occupied |= held;
        }
        Ok(())
    }

    fn settle<X: Exec>(
        &mut self,
        at: u64,
        order: [usize; MASTERS],
        m: &mut super::Endpoint<M_MASTERS>,
        x: &mut XIsland,
        exec: &mut Execution<'_, X>,
    ) {
        // A sample sees pre-edge state. Finish every read before any
        // change, then apply writes in the configured rank order.
        for write in [false, true] {
            for i in order {
                let record = &mut self.records[i];
                let req = *record.req();
                if record.pending_effect() != Some(at) || req.kind.is_write() != write {
                    continue;
                }
                let route = route(&req);
                let data = if route.cart() {
                    #[cfg(test)]
                    exec.path_hit(SchedulerPath::X32MEffect);
                    latch(&mut m.latch, req)
                } else {
                    #[cfg(test)]
                    exec.path_hit(SchedulerPath::X32XEffect);
                    x.effect(req)
                };
                assert!(record.apply_effect(data, CycleStatus::Ok));
                exec.storage(
                    route.storage,
                    &req,
                    if write { Class::Change } else { Class::Sample },
                    at,
                    if matches!(route.storage, crate::Storage::X32Sdram) {
                        super::X_MASK
                    } else {
                        super::ALL
                    },
                    (data, CycleStatus::Ok),
                );
            }
        }
        for i in order {
            let record = &mut self.records[i];
            let req = *record.req();
            if record.phase() != RecordPhase::Effected || record.timing().end != Some(at) {
                continue;
            }
            let target = record.target();
            let cycle = record.retire().expect("a due cycle has its result");
            let receipt = Receipt { req, cycle };
            if i < M_MASTERS {
                #[cfg(test)]
                exec.path_hit(SchedulerPath::X32MResume);
                m.resume(0, receipt);
            } else {
                #[cfg(test)]
                exec.path_hit(SchedulerPath::X32XResume);
                x.port.resume(M_MASTERS, receipt);
            }
            exec.event(
                req.master,
                &Event::Cycle {
                    seq: req.seq,
                    target,
                    kind: req.kind,
                    addr: req.addr,
                    data: cycle.data,
                    status: cycle.status,
                    request: req.request.edge,
                    grant: cycle.grant,
                    effect: cycle.effect,
                    end: cycle.end,
                },
            );
        }
    }

    fn grant<X: Exec>(&mut self, at: u64, order: [usize; MASTERS], exec: &mut Execution<'_, X>) {
        if !decode::start_fits(at) {
            return;
        }
        let mut occupied = self
            .records
            .iter()
            .filter(|record| matches!(record.phase(), RecordPhase::Granted | RecordPhase::Effected))
            .fold(0, |mask, record| {
                mask | Self::occupied(record, route(record.req()))
            });
        for i in order {
            let record = &mut self.records[i];
            if record.phase() != RecordPhase::Posted {
                continue;
            }
            let req = *record.req();
            let route = route(&req);
            if occupied & route.initiator != 0 {
                #[cfg(test)]
                exec.path_hit(SchedulerPath::X32InitiatorBlocked);
                for id in 0..ArbiterId::Cartridge as usize {
                    if occupied & route.initiator & (1 << id) != 0 {
                        exec.count(|c| c.buses[id].waits += 1);
                    }
                }
                continue;
            }
            let timing = if route.cart() {
                #[cfg(test)]
                exec.path_hit(SchedulerPath::X32CartOpen);
                Timing {
                    grant: at,
                    sample: SampleAt::None,
                    effect: None,
                    end: None,
                }
            } else {
                #[cfg(test)]
                exec.path_hit(SchedulerPath::X32LocalGrant);
                decode::timing(route, at, at)
            };
            occupied |= route.initiator;
            assert!(record.grant(route.storage as u16, timing, 1));
            reserve(exec, route.initiator, req, at, timing.end);
        }
        self.grant_cart(at, order, occupied, exec);
    }

    fn grant_cart<X: Exec>(
        &mut self,
        at: u64,
        order: [usize; MASTERS],
        occupied: u8,
        exec: &mut Execution<'_, X>,
    ) {
        // Older selects precede later ones. Across both initiator buses at
        // equality choose SH first, then the configured fallback rank.
        let mut waiting = order
            .into_iter()
            .filter(|&i| {
                let record = &self.records[i];
                record.phase() == RecordPhase::Granted && record.timing().end.is_none()
            })
            .peekable();
        if waiting.peek().is_none() {
            return;
        }
        if occupied & CART_BUS != 0 {
            #[cfg(test)]
            exec.path_hit(SchedulerPath::X32CartWait);
            exec.count(|c| c.buses[ArbiterId::Cartridge as usize].waits += 1);
            return;
        }
        let winner = waiting
            .min_by_key(|&i| (self.records[i].timing().grant, i < M_MASTERS))
            .expect("an open cycle is waiting");
        let record = &mut self.records[winner];
        let req = *record.req();
        let timing = decode::timing(route(&req), record.timing().grant, at);
        assert!(record.resolve_open(timing.effect.unwrap(), timing.end.unwrap(), timing.sample));
        #[cfg(test)]
        exec.path_hit(SchedulerPath::X32CartGrant);
        reserve(exec, CART_BUS, req, at, timing.end);
        // Republish the same initiator reservation with its now-known end.
        publish_reservation(exec, route(&req).initiator, req, timing.grant, timing.end);
    }
}

fn route(req: &CycleReq) -> Route {
    decode::route(req).expect("only decoded requests enter the driver")
}

pub(super) fn reserve<X: Exec>(
    exec: &mut Execution<'_, X>,
    mask: u8,
    req: CycleReq,
    from: u64,
    end: Option<u64>,
) {
    exec.count(|c| {
        for id in 0..BUS_RESOURCES.len() {
            if mask & (1 << id) != 0 {
                c.buses[id].grants += 1;
            }
        }
    });
    publish_reservation(exec, mask, req, from, end);
}

fn publish_reservation<X: Exec>(
    exec: &mut Execution<'_, X>,
    mask: u8,
    req: CycleReq,
    from: u64,
    end: Option<u64>,
) {
    for (id, resource) in BUS_RESOURCES.into_iter().enumerate() {
        if mask & (1 << id) != 0 {
            exec.reserve(
                resource as u16,
                &Reservation {
                    master: req.master,
                    seq: req.seq,
                    grant: Time::md(from),
                    end: end.map(Time::md),
                },
            );
        }
    }
}

fn master_index(i: usize) -> u8 {
    u8::try_from(i).expect("master mask")
}

fn frontier(frontiers: &[u64], offset: usize, mask: u8) -> u64 {
    frontiers
        .iter()
        .enumerate()
        .filter(|(i, _)| mask & (1 << (offset + i)) != 0)
        .map(|(_, at)| *at)
        .min()
        .unwrap_or(NEVER)
}

// Diagnostic projection of peer frontiers. The synthetic driver still
// dispatches one global edge at a time.
#[cfg(test)]
pub(super) fn outward_limits<const N: usize>(
    own_offset: usize,
    peer: &[u64],
    peer_offset: usize,
    table: &ResourceTable,
    limit: u64,
) -> [u64; N] {
    core::array::from_fn(|i| {
        let mask = table.influencers(master_index(own_offset + i));
        limit.min(frontier(peer, peer_offset, mask))
    })
}

impl<const SCI_LINK: bool, const GRID: bool, const PEER: bool>
    System<S32xProfile<SCI_LINK, GRID, PEER>>
{
    #[allow(clippy::too_many_lines)] // Keep the board selection and fixture phases in one entry point.
    pub(super) fn run_serial<X: Exec>(
        machine: &mut S32xMachine<SCI_LINK, GRID, PEER>,
        exec: &mut Execution<'_, X>,
        from: u64,
    ) {
        use super::{CartridgeSchedule, map::CartridgeSlot};

        if !machine.slot.harness.fixture_endpoints {
            let schedule = machine.config.play_schedule.select(
                from,
                exec.table.global,
                &mut machine.slot.island.cooperative,
            );
            let slot = machine.slot.island.pair.cartridge_slot;
            let pro = slot == CartridgeSlot::Pro;
            match (schedule, pro) {
                (CartridgeSchedule::Cooperative, false) => {
                    machine.run_cooperative::<_, false>(exec, from);
                }
                (CartridgeSchedule::Cooperative, true) => {
                    machine.run_cooperative::<_, true>(exec, from);
                }
                #[cfg(test)]
                (CartridgeSchedule::Serial, false) if slot == CartridgeSlot::PagedRam => {
                    machine
                        .serial::<true, false>()
                        .run_adapter::<NoExpansion, _>(exec, from, exec.target, None);
                }
                (CartridgeSchedule::Serial, false) => {
                    machine
                        .serial::<false, false>()
                        .run_adapter::<NoExpansion, _>(exec, from, exec.target, None);
                }
                (CartridgeSchedule::Serial, true) => {
                    machine
                        .serial::<true, true>()
                        .run_adapter::<NoExpansion, _>(exec, from, exec.target, None);
                }
            }
            machine.md.materialize_adapter(exec);
            return;
        }
        let reverse = machine.md.reverse_rank();
        let mut order = core::array::from_fn(|i| i);
        order.sort_unstable_by_key(|i| rank(master_index(*i), reverse));
        let mut from = from;
        loop {
            let m = machine.slot.harness.port.frontiers();
            let x = machine.slot.island.port.frontiers();
            let deadline = machine
                .slot
                .harness
                .transfers
                .next_phase()
                .min(exec.target)
                .min(if GRID {
                    machine.slot.island.receiver.deadline()
                } else {
                    NEVER
                });
            let m_at = frontier(&m, 0, super::M_MASK);
            let x_at = frontier(&x, M_MASTERS, super::X_MASK);
            #[cfg(test)]
            {
                let m_limits = outward_limits::<M_MASTERS>(0, &x, M_MASTERS, exec.table, deadline);
                let x_limits =
                    outward_limits::<{ super::X_MASTERS }>(M_MASTERS, &m, 0, exec.table, deadline);
                if m.iter()
                    .zip(m_limits)
                    .chain(x.iter().zip(x_limits))
                    .any(|(&at, limit)| at != NEVER && limit < at && limit < deadline)
                {
                    exec.path_hit(SchedulerPath::X32PeerBound);
                }
            }

            // Every synthetic start is already a global frontier and each
            // slot posts once and blocks. A peer-derived limit cannot shorten
            // this one-edge entry. In 4e real M cycles join the frontier and
            // must run only to the exclusive peer/phase/host window boundary.
            let at = m_at.min(x_at).min(deadline);
            if at >= exec.target {
                #[cfg(test)]
                exec.path_hit(SchedulerPath::X32TargetCut);
                advance_board(&mut machine.md, exec, from, at);
                machine.slot.island.pair.run(exec, at);
                break;
            }

            // The MD board handles its own host and chip phases. Synthetic
            // objects are separate from that board's storage and bus ports.
            if GRID {
                machine
                    .serial::<false, false>()
                    .deliver_inputs::<NoExpansion, _>(exec, at);
                if exec.device_stop.is_some() {
                    return;
                }
            }
            let next = at + 1;
            advance_board(&mut machine.md, exec, from, next);
            machine.slot.island.pair.run(exec, next);
            if at >= exec.target {
                break;
            }

            machine.slot.harness.transfers.settle(
                at,
                order,
                &mut machine.slot.harness.port,
                &mut machine.slot.island,
                exec,
            );
            // End receipts can expose starts at this very edge. Gather them
            // with the other starts before choosing either bus's winner.
            let m_at = frontier(&machine.slot.harness.port.frontiers(), 0, super::M_MASK);
            let x_at = frontier(
                &machine.slot.island.port.frontiers(),
                M_MASTERS,
                super::X_MASK,
            );
            #[cfg(test)]
            if m_at == at && x_at == at {
                exec.path_hit(SchedulerPath::X32Equality);
            }
            // The synthetic slots drain all eligible starts in one entry.
            // The outboxes are independent, and accepting them cannot wake a slot.
            let (mut m_out, mut x_out) = (Outbox::new(), Outbox::new());
            if m_at == at {
                machine
                    .slot
                    .harness
                    .run(exec, [next; M_MASTERS], reverse, &mut m_out);
            }
            if x_at == at {
                machine
                    .slot
                    .island
                    .run(exec, [next; super::X_MASTERS], reverse, &mut x_out);
            }
            machine.slot.harness.transfers.accept(m_out);
            machine.slot.harness.transfers.accept(x_out);
            machine.slot.harness.transfers.grant(at, order, exec);
            from = next;
        }
    }
}

/// Deadlines folded into X's outward floor alongside the pair and COMM records.
#[cfg(feature = "serial-measurement")]
struct XDeadlines {
    at: u64,
    query: u64,
    certified: bool,
    cart: u64,
    fifo: Option<u64>,
    device: u64,
}

/// X's outward floor as seen at `at`. A select that waits for this
/// driver's grant was posted earlier, and is due now.
#[cfg(feature = "serial-measurement")]
fn measure_x_bound<X: Exec>(
    exec: &mut Execution<'_, X>,
    pair: &super::pair::Sh2Pair,
    cycles: [&Transaction; 2],
    deadlines: XDeadlines,
) {
    if X::MEASURE {
        let mut bound = pair.outward_bound(deadlines.certified);
        for cycle in cycles {
            if let Some(effect) = cycle.pending_effect() {
                let req = cycle.req();
                let fifo = if req.master == super::MasterSlot::M68000 as u8 {
                    super::md_stream_port(req)
                } else {
                    super::sh_stream_port(req)
                };
                bound.include(effect, if fifo { Bound::FIFO } else { Bound::COMM });
            }
        }
        let first = super::map::first_beat(cycles[0], deadlines.query);
        if first != NEVER {
            let fifo = super::sh_stream_port(cycles[0].req());
            bound.include(first, if fifo { Bound::FIFO } else { Bound::COMM });
        }
        bound.include(deadlines.cart, Bound::CART);
        bound.include(deadlines.fifo.unwrap_or(NEVER), Bound::FIFO);
        bound.include(deadlines.device, Bound::DEVICE);
        bound.edge = bound.edge.max(deadlines.at);
        exec.measure(deadlines.at, Mark::X(bound));
    }
}

/// Borrows only the pair and the two COMM records, so the MD window can
/// stay open across the query.
#[cfg(feature = "serial-measurement")]
macro_rules! measure_x_floor {
    ($machine:ident, $exec:ident, $at:expr, $query:expr, $certified:expr, $cart:expr) => {{
        let query = $query;
        measure_x_bound(
            $exec,
            &$machine.x.pair,
            [$machine.pair_comm_cycle, $machine.comm_cycle],
            XDeadlines {
                at: $at,
                query,
                certified: $certified,
                cart: $cart,
                fifo: $machine.x.fifo.deadline(),
                device: $machine
                    .x
                    .pwm
                    .deadline()
                    .min(if GRID {
                        $machine
                            .x
                            .receiver
                            .deadline()
                            .min($machine.x.receiver.pwm_deadline())
                            .min($machine.x.receiver.raster_edge(query))
                    } else {
                        NEVER
                    })
                    .min($machine.x.video.fill_edge())
                    .min($machine.x.video.latch_edge(query))
                    .min($machine.x.video.raster_edge(query))
                    .min($machine.x.video.drain_edge())
                    .min($machine.x.video.switch_edge(query)),
            },
        )
    }};
    ($machine:ident, $exec:ident, $at:expr, $query:expr, $cart:expr) => {
        measure_x_floor!($machine, $exec, $at, $query, false, $cart)
    };
}

/// Resource-specific (conservatively whole-M) promises. The first class
/// admits no M action before any of these floors; no route lookahead is used.
#[derive(Clone, Copy)]
struct OwnerFloors {
    comm: u64,
    video: u64,
    cart: u64,
}

struct OwnerTargets<'a, const GRID: bool, const PRO: bool> {
    cartridge_slot: super::map::CartridgeSlot,
    floors: OwnerFloors,
    mirror: &'a mut Transaction,
    video: &'a mut super::video::Video,
    map: &'a mut super::map::Map,
    md: &'a mut crate::md::MdMachine,
    pwm: &'a mut super::pwm::Pwm,
    fifo: &'a mut super::dreq::Fifo,
    receiver: &'a mut super::input::Receiver,
    watchdog_wired: bool,
    cut: u64,
    live_watchdog: u64,
    live_video: u64,
    after: u64,
}

impl<const GRID: bool, const PRO: bool> OwnerTargets<'_, GRID, PRO> {
    fn comm_offset(req: &CycleReq) -> Option<usize> {
        if !matches!(
            req.kind,
            top_bus::CycleKind::Read | top_bus::CycleKind::Write | top_bus::CycleKind::Fetch
        ) {
            return None;
        }
        super::map::Comm::sh_offset(req)
    }
    fn device(req: &CycleReq) -> bool {
        GRID && super::sh_stream_port(req) && !super::map::system_long(req)
    }
    fn ready_edge(&self, at: u64) -> u64 {
        if Self::device(self.mirror.req()) {
            super::devices::sh_ready::<GRID>(
                self.video,
                self.mirror,
                self.map.irq.fm,
                self.receiver,
                at,
            )
        } else {
            NEVER
        }
    }
    fn access(&mut self, req: &CycleReq, at: u64) -> u32 {
        self.after = at.saturating_add(1);
        let effect = super::devices::access::<GRID>(
            &mut super::devices::State {
                video: self.video,
                pwm: self.pwm,
                fifo: self.fifo,
                receiver: self.receiver,
            },
            self.map,
            req,
            at,
            None,
        );
        if let Some(audio) = effect.audio {
            self.md
                .pwm_configure(audio.at, audio.period, audio.source, audio.next);
        }
        effect.data
    }
    fn floor(&self, req: &CycleReq) -> u64 {
        let resource = if Self::comm_offset(req).is_some() {
            self.floors.comm
        } else if super::pair::cart_offset(req.addr, self.cartridge_slot).is_some() {
            self.floors.cart
        } else {
            self.floors.video
        };
        resource.min(self.cut).min(self.live_watchdog).min(if GRID {
            NEVER
        } else {
            self.live_video
        })
    }
    fn verify<X: Exec>(&self, req: &CycleReq, at: u64, exec: &Execution<'_, X>) {
        #[cfg(any(debug_assertions, feature = "calendar-verify"))]
        assert_eq!(
            self.floor(req),
            self.md
                .adapter_outward_floor(exec, at)
                .min(self.cut)
                .min(self.live_watchdog)
                .min(if GRID {
                    NEVER
                } else {
                    self.video.drain_edge().min(self.video.fill_edge())
                }),
            "owner resource floor after same-edge group at {at}"
        );
        let _ = (req, at, exec);
    }
}

/// No new footprint/witness is declared: this is a due pair-bus operation.
/// Sweep the finite aperture/width/kind class against the independent decoder.
pub(super) fn owner_routes_supported() -> bool {
    for alias in [0, 0x2000_0000, 0x4000_0000, 0x6000_0000] {
        for addr in 0x3ff0..=0x410f {
            for size in [
                top_bus::Size::Byte,
                top_bus::Size::Word,
                top_bus::Size::Long,
            ] {
                for kind in [
                    top_bus::CycleKind::Read,
                    top_bus::CycleKind::Write,
                    top_bus::CycleKind::Fetch,
                    top_bus::CycleKind::IoRead,
                    top_bus::CycleKind::IoWrite,
                ] {
                    let req = CycleReq {
                        master: super::MasterSlot::MasterSh2 as u8,
                        addr: addr | alias,
                        size,
                        kind,
                        ..CycleReq::default()
                    };
                    if OwnerTargets::<false, false>::comm_offset(&req).is_some()
                        && (matches!(
                            kind,
                            top_bus::CycleKind::IoRead | top_bus::CycleKind::IoWrite
                        ) || super::pair::word_register_target(&req)
                            != Some(crate::Storage::X32Comm))
                    {
                        return false;
                    }
                }
            }
        }
    }
    true
}

#[derive(Clone, Copy)]
struct OwnerPermit {
    floors: OwnerFloors,
    end: u64,
    watchdog_wired: bool,
    watchdog: u64,
    #[cfg(feature = "serial-measurement")]
    x_bound: Bound,
}

impl<X: Exec, const GRID: bool, const PRO: bool> super::pair::LocalTargets<X>
    for OwnerTargets<'_, GRID, PRO>
{
    const ENABLED: bool = true;
    fn milestone(&self, at: u64) -> u64 {
        if GRID {
            self.ready_edge(at)
                .min(self.video.drain_edge())
                .min(self.video.fill_edge())
        } else {
            NEVER
        }
    }
    fn service(&mut self, at: u64, exec: &mut Execution<'_, X>) -> Option<(CycleReq, u64)> {
        #[cfg(feature = "x32-bench")]
        if X::STRUCTURAL {
            exec.structural(crate::structural::Record::Count(
                "x.local_device_milestones",
                1,
            ));
            exec.structural(crate::structural::Record::Count(
                "x.local_device_active_milestones",
                u64::from(
                    self.mirror.phase() == RecordPhase::Granted && Self::device(self.mirror.req()),
                ),
            ));
        }
        #[cfg(feature = "x32-bench")]
        if X::STRUCTURAL
            && self.mirror.phase() == RecordPhase::Granted
            && self.mirror.timing().end.is_none()
            && super::video::selects(self.mirror.req().addr, true)
            && self.receiver.gain(self.mirror.req()).is_some()
        {
            let req = self.mirror.req();
            exec.structural(crate::structural::Record::VideoGainHold {
                master: req.master,
                seq: req.seq,
            });
        }
        let _ = &exec;
        let service = super::devices::advance::<GRID, false, _>(
            &mut super::devices::State {
                video: self.video,
                pwm: self.pwm,
                fifo: self.fifo,
                receiver: self.receiver,
            },
            self.map,
            self.mirror,
            at,
            exec.exact(),
            |_, _| (),
        );
        #[cfg(feature = "x32-bench")]
        count_video_retry(exec, self.mirror, service.ready, at);
        #[cfg(feature = "x32-bench")]
        if X::STRUCTURAL && service.first.is_some() {
            exec.structural(crate::structural::Record::Count(
                "x.local_device_effects",
                1,
            ));
        }
        #[cfg(feature = "x32-bench")]
        if let Some((req, end)) = service.resolved {
            let timing = Timing {
                end: Some(end),
                ..self.mirror.timing()
            };
            cell_cycle(exec, &req, timing, false, req.addr, self.receiver.fm(&req));
        }
        service.resolved
    }
    fn limit(
        &mut self,
        offered: u64,
        watchdog: [u64; 2],
        exec: &Execution<'_, X>,
        from: u64,
    ) -> u64 {
        <Self as super::pair::LocalTargets<X>>::refresh(self, watchdog);
        // An on-chip rewrite can arm master WDT inside this owner window.
        let device_from = from.max(self.after);
        let devices = if GRID {
            self.video
                .calendar_raster_edge(device_from)
                .min(self.video.calendar_latch_edge(device_from))
                .min(self.video.calendar_switch_edge(device_from))
                .min(self.pwm.deadline())
                .min(self.fifo.deadline().unwrap_or(NEVER))
                .min(self.receiver.deadline())
                .min(self.receiver.raster_edge(device_from))
                .min(self.receiver.pwm_deadline())
                .min(super::input::boundary(from))
        } else {
            self.live_video
        };
        let answer = offered.min(self.live_watchdog).min(devices);
        #[cfg(any(debug_assertions, feature = "calendar-verify"))]
        assert_eq!(
            answer,
            self.md
                .adapter_outward_floor(exec, from)
                .min(offered)
                .min(if self.watchdog_wired {
                    watchdog[0]
                } else {
                    NEVER
                })
                .min(devices),
            "owner limit before CPU consume at {from}"
        );
        let _ = (exec, from);
        answer
    }
    fn refresh(&mut self, watchdog: [u64; 2]) {
        self.live_watchdog = if self.watchdog_wired {
            watchdog[0]
        } else {
            NEVER
        };
        self.live_video = self.video.drain_edge().min(self.video.fill_edge());
    }
    fn grant(
        &mut self,
        req: CycleReq,
        target: crate::Storage,
        at: u64,
        exec: &Execution<'_, X>,
    ) -> Option<Timing> {
        self.verify(&req, at, exec);
        // Keep the pair's physical grant and mirrored record. COMM and known
        // X devices can remain here; split control and cart waits still yield.
        if Self::comm_offset(&req).is_none() && !Self::device(&req) {
            return None;
        }
        if self.floor(&req) <= at || self.mirror.phase() != RecordPhase::Idle {
            return None;
        }
        #[cfg(feature = "x32-bench")]
        if X::STRUCTURAL {
            exec.structural(crate::structural::Record::Query(
                "certificate.owner.grant",
                [
                    at,
                    self.floor(&req),
                    u64::from(req.addr),
                    u64::from(req.seq),
                ],
            ));
        }
        let end = at.saturating_add(super::video::sh_clocks(&req) * u64::from(top_time::SH2_TICKS));
        let timing = if Self::device(&req) && super::video::selects(req.addr, true) {
            open_cart(req, at)
        } else {
            Timing {
                grant: at,
                effect: Some(end),
                end: Some(end),
                sample: SampleAt::None,
            }
        };
        *self.mirror = Transaction::posted(req);
        assert!(self.mirror.grant(target as u16, timing, 1));
        #[cfg(feature = "x32-bench")]
        count_open_grant(exec, &req, timing, req.addr);
        #[cfg(feature = "x32-bench")]
        if X::STRUCTURAL && Self::device(&req) {
            exec.structural(crate::structural::Record::Count("x.local_device_grants", 1));
            exec.structural(crate::structural::Record::Count(
                match target {
                    crate::Storage::X32DrawPage => "x.local_framebuffer_grants",
                    crate::Storage::X32Cram => "x.local_palette_grants",
                    crate::Storage::X32VdpRegisters => "x.local_vdp_grants",
                    _ if super::pwm::Pwm::sh(&req) => "x.local_pwm_grants",
                    _ => "x.local_fifo_grants",
                },
                1,
            ));
        }
        #[cfg(feature = "x32-bench")]
        cell_cycle(exec, &req, timing, false, req.addr, self.receiver.fm(&req));
        Some(timing)
    }
    fn can_effect(
        &self,
        req: &CycleReq,
        target: crate::Storage,
        at: u64,
        exec: &Execution<'_, X>,
    ) -> bool {
        self.verify(req, at, exec);
        if self.floor(req) <= at || (req.size == top_bus::Size::Long && !Self::device(req)) {
            return false;
        }
        if let Some(offset) = super::pair::cart_offset(req.addr, self.cartridge_slot) {
            return !req.kind.is_write()
                && !self.map.rv
                && self.md.peek_sh_cart_board::<PRO>(req, offset, at).is_ok();
        }
        if self.mirror.pending_effect() != Some(at) || self.mirror.req() != req {
            return false;
        }
        Self::comm_offset(req).is_some()
            || Self::device(req)
            || (matches!(
                target,
                crate::Storage::X32DrawPage | crate::Storage::X32Cram
            ) && !self.video.fill_pending()
                && super::video::storage(req.addr, true) == Some(target))
    }
    fn effect(
        &mut self,
        req: CycleReq,
        target: crate::Storage,
        at: u64,
        comm: &mut super::map::Comm,
        exec: &mut Execution<'_, X>,
    ) -> (u32, CycleStatus) {
        #[cfg(feature = "x32-bench")]
        crate::structural::sh_access(exec, &req);
        #[cfg(feature = "x32-bench")]
        if X::STRUCTURAL {
            exec.structural(crate::structural::Record::Query(
                "certificate.owner.effect",
                [
                    at,
                    self.floor(&req),
                    u64::from(req.addr),
                    u64::from(req.seq),
                ],
            ));
        }
        let _ = &exec;

        if let Some(offset) = super::pair::cart_offset(req.addr, self.cartridge_slot) {
            return (
                self.md
                    .read_sh_cart::<PRO>(&req, offset, at)
                    .expect("qualified ROM route"),
                CycleStatus::Ok,
            );
        }
        #[cfg(feature = "x32-bench")]
        if X::STRUCTURAL && Self::device(&req) {
            exec.structural(crate::structural::Record::Count(
                "x.local_device_effects",
                1,
            ));
        }
        let data = if let Some(offset) = Self::comm_offset(&req) {
            comm.access(&req, offset)
        } else if Self::device(&req) {
            if super::video::long_vdp(&req) {
                let high = self.video.regs.half.take().expect("first local VDP word");
                let low = CycleReq {
                    addr: req.addr + 2,
                    size: top_bus::Size::Word,
                    data: req.data & 0xffff,
                    ..req
                };
                u32::from(high.data) << 16 | self.access(&low, at)
            } else {
                self.access(&req, at)
            }
        } else {
            assert!(matches!(
                target,
                crate::Storage::X32DrawPage | crate::Storage::X32Cram
            ));
            self.video
                .access(
                    &req,
                    if GRID {
                        self.receiver.fm(&req)
                    } else {
                        self.map.irq.fm
                    },
                    at,
                )
                .0
        };
        assert!(self.mirror.apply_effect(data, CycleStatus::Ok));
        let cycle = self.mirror.retire().expect("due owner effect");
        (cycle.data, cycle.status)
    }
}

/// Only one post can end discovery. The other link may still carry an
/// older grant or a receipt, neither of which is consumed by this exit.
enum WindowPost {
    Cd(CycleReq, u32),
    X(CycleReq, bool, u32),
}

impl WindowPost {
    fn take(
        window: &mut crate::md::AdapterWindow<'_>,
        cd: Option<&mut crate::md::CdPort<'_, '_, false>>,
    ) -> Option<Self> {
        Self::take_pending(&mut window.post, cd.map(|port| &mut port.window.post))
    }

    fn take_pending(
        x: &mut Option<(CycleReq, bool, u32)>,
        cd: Option<&mut Option<(CycleReq, u32)>>,
    ) -> Option<Self> {
        // Both post slots start empty. Exact run_window runs one master
        // for one step, then returns immediately on crossing_posted().
        // md::attached's post_adapter_at routes that start to just one port,
        // and this take drains it before re-entry. SH pair requests use
        // separate records. Thus even tied masters cannot fill both slots
        // today. Keep a second post intact if discovery is ever batched.
        x.take()
            .map(|(req, cart, addr)| Self::X(req, cart, addr))
            .or_else(|| cd?.take().map(|(req, addr)| Self::Cd(req, addr)))
    }
}

#[test]
fn simultaneous_posts_retain_the_cd_request_until_selected() {
    let a = CycleReq {
        addr: 0xa1_5120,
        ..CycleReq::default()
    };
    let b = CycleReq {
        addr: 0xa1_2002,
        master: 1,
        ..CycleReq::default()
    };
    let mut x = Some((a, false, a.addr));
    let mut cd = Some((b, b.addr));
    assert!(
        matches!(WindowPost::take_pending(&mut x, Some(&mut cd)), Some(WindowPost::X(req, false, addr)) if req == a && addr == a.addr)
    );
    assert_eq!(cd, Some((b, b.addr)));
    assert!(
        matches!(WindowPost::take_pending(&mut x, Some(&mut cd)), Some(WindowPost::Cd(req, addr)) if req == b && addr == b.addr)
    );
    assert!(WindowPost::take_pending(&mut x, Some(&mut cd)).is_none());
}

/// Serial-board phases shared by the cartridge and combined drivers.
/// Every owner and link is lent separately, including the sole MD host.
pub(crate) struct Serial<
    'a,
    const GRID: bool,
    const PEER: bool,
    const SPLIT: bool = false,
    const PRO: bool = false,
> {
    pub md: &'a mut crate::MdMachine,
    pub x: &'a mut XIsland,
    pub map: &'a mut super::map::Map,
    pub comm_cycle: &'a mut Transaction,
    pub pair_comm_cycle: &'a mut Transaction,
    pub irq_edges: &'a mut [Option<u64>; 3],
    pub sound_cart_end: &'a mut Option<u64>,
    pub overlay: &'a [u8],
    pub strict: bool,
    pub main_service: super::cooperative::MainService,
    pub corrected_wdt: bool,
}

impl<const SCI_LINK: bool, const GRID: bool, const PEER: bool> S32xMachine<SCI_LINK, GRID, PEER> {
    fn serial<const SPLIT: bool, const PRO: bool>(&mut self) -> Serial<'_, GRID, PEER, SPLIT, PRO> {
        Serial {
            md: &mut self.md,
            x: &mut self.slot.island,
            map: &mut self.slot.link.map,
            comm_cycle: &mut self.slot.link.comm_cycle,
            pair_comm_cycle: &mut self.slot.link.pair_comm_cycle,
            irq_edges: &mut self.slot.link.irq_edges,
            sound_cart_end: &mut self.slot.link.sound_cart_end,
            overlay: &self.slot.harness.overlay,
            strict: self.config.strict,
            main_service: self.config.main_service,
            corrected_wdt: self.config.corrected_wdt,
        }
    }

    #[cfg(test)]
    pub(super) fn owner_floor<X: Exec>(&mut self, exec: &Execution<'_, X>, from: u64) -> u64 {
        self.serial::<false, false>()
            .owner_permit(exec, from)
            .map_or(from, |permit| permit.end)
    }
}

impl<const GRID: bool, const PEER: bool, const SPLIT: bool, const PRO: bool>
    Serial<'_, GRID, PEER, SPLIT, PRO>
{
    #[cfg(feature = "x32-bench")]
    fn census_cell_records<X: Exec>(&self, exec: &Execution<'_, X>) {
        if !X::STRUCTURAL {
            return;
        }
        for (record, cart) in [
            (self.md.cart_cycle(), true),
            (Some(*self.comm_cycle), false),
        ] {
            if let Some(record) = record.filter(|r| r.phase() != RecordPhase::Idle) {
                cell_cycle(
                    exec,
                    record.req(),
                    record.timing(),
                    cart,
                    record.req().addr,
                    false,
                );
            }
        }
        for record in self.x.pair.debug_records() {
            if record.phase() == RecordPhase::Idle {
                continue;
            }
            let req = record.req();
            let cart = super::pair::cart_offset(req.addr, self.x.pair.cartridge_slot).is_some();
            if cart || super::pair::outward_register(req).is_some() {
                cell_cycle(
                    exec,
                    req,
                    record.timing(),
                    cart,
                    req.addr,
                    self.x.receiver.fm(req),
                );
            }
        }
    }

    #[cfg(feature = "x32-bench")]
    fn unresolved_nonlocal(&self) -> bool {
        self.md
            .cart_cycle()
            .is_some_and(|r| r.timing().end.is_none())
            || self
                .x
                .pair
                .cart_cycle()
                .is_some_and(|r| r.timing().end.is_none())
            || (self.comm_cycle.phase() == RecordPhase::Granted
                && self.comm_cycle.timing().end.is_none())
    }

    fn deliver_inputs<E: ExpansionSide, X: Exec>(&mut self, exec: &mut Execution<'_, X>, at: u64) {
        if self.x.receiver.failed() {
            exec.stop_device(
                at,
                crate::md::VDP_FAULT_SOURCE,
                crate::RenderError::LegacySchedule,
            );
            return;
        }
        let mut sources = take_irqs(self.irq_edges, at);
        if PEER && self.x.pair.turns.vres_due == Some(at) {
            self.x.pair.turns.vres_due = None;
            sources |= super::map::Encoder::VRES;
        }
        let delivery =
            super::input::deliver_board::<E>(&mut self.x.receiver, &mut self.x.fifo, at, sources);
        for source in [1, 4, 8] {
            if sources & source != 0 {
                self.raise_register_source(exec, at, source);
            }
        }
        if let Some(delivery) = &delivery {
            if let Some(phase) = delivery.phase {
                #[cfg(feature = "x32-bench")]
                if X::STRUCTURAL {
                    exec.structural(crate::structural::Record::Count(
                        "receiver.phase_adoptions",
                        1,
                    ));
                }
                self.x.video.capture_until(at);
                self.x.video.adopt_phase(phase);
            }
            if self.x.receiver.failed() {
                exec.stop_device(
                    at,
                    crate::md::VDP_FAULT_SOURCE,
                    crate::RenderError::LegacySchedule,
                );
                return;
            }
            for pin in delivery.pins() {
                match pin {
                    super::input::Pin::Reset(released) => {
                        self.x
                            .pair
                            .deliver_reset(released, at)
                            .expect("receiver reset stops both SH contexts at its delivery edge");
                    }
                    super::input::Pin::Dreq(channel, level, targets) => {
                        self.drive_dreq_to(exec, targets, channel, level, at);
                    }
                }
            }
        }
        if !self.overlay.is_empty() && (delivery.is_some() || sources != 0) {
            let levels = delivery.map_or_else(|| self.x.receiver.levels(), |d| d.levels);
            self.x.pair.deliver_irq(levels, at);
        }
    }

    fn video_ready(&self, record: &Transaction, sh: bool, at: u64) -> u64 {
        if sh {
            return super::devices::sh_ready::<GRID>(
                &self.x.video,
                record,
                self.map.irq.fm,
                &self.x.receiver,
                at,
            );
        }
        Self::md_video_ready(
            self.md,
            &self.x.video,
            record,
            self.map.irq.fm,
            &self.x.receiver,
            at,
        )
    }
    pub(super) fn md_video_ready(
        md: &crate::md::MdMachine,
        video: &super::video::Video,
        record: &Transaction,
        fm: bool,
        receiver: &super::input::Receiver,
        at: u64,
    ) -> u64 {
        if record.phase() != RecordPhase::Granted || record.timing().end.is_some() {
            return NEVER;
        }
        let req = *record.req();
        if GRID && let Some(due) = receiver.gain(&req) {
            return due.max(at);
        }
        let fm = if GRID { receiver.fm(&req) } else { fm };
        if req.master != super::MasterSlot::M68000 as u8 {
            let address = md.latched_address(&req);
            let translated = CycleReq {
                addr: address,
                ..req
            };
            let (nominal, _) = md.cd_timing(&req, record.timing().grant);
            let start = nominal.effect.unwrap().max(at.saturating_add(1));
            let earliest = video.earliest(&translated, false, fm, start);
            let clock = if req.master == super::MasterSlot::Z80 as u8 {
                u64::from(top_time::Z80_TICKS)
            } else {
                1
            };
            return super::cart_ready_edge(earliest, clock).saturating_sub(1);
        }
        let period = u64::from(top_time::M68000_TICKS);
        let nominal = record
            .timing()
            .grant
            .saturating_add(u64::from(super::video::md_clocks(&req)) * period);
        super::cart_ready_edge(
            video.earliest(&req, false, fm, nominal.max(at.saturating_add(1))),
            period,
        )
        .saturating_sub(1)
    }

    fn resolve_video(record: &mut Transaction, at: u64) -> (CycleReq, u64, Timing) {
        let end = at + 1;
        assert!(record.resolve_open(end, end, SampleAt::None));
        (*record.req(), at, record.timing())
    }

    fn stream_effect<X: Exec>(
        &mut self,
        exec: &mut Execution<'_, X>,
        req: &CycleReq,
        at: u64,
        sampled: Option<[u8; 2]>,
    ) -> u32 {
        let fm = if GRID {
            self.x.receiver.fm(req)
        } else {
            self.map.irq.fm
        };
        let strict_access = X::OBSERVED && self.x.video.strict_access(req, fm);
        let transfers = super::pair::transfers(exec);
        let fifo = (transfers && matches!(req.addr & !0x2000_0000, 0xa1_5112 | 0x4012))
            .then(|| self.x.fifo.inspect());
        let effect = super::devices::access_with_fills::<GRID>(
            &mut super::devices::State {
                video: &mut self.x.video,
                pwm: &mut self.x.pwm,
                fifo: &mut self.x.fifo,
                receiver: &mut self.x.receiver,
            },
            self.map,
            req,
            at,
            sampled,
            |fill| {
                if transfers {
                    exec.observe(|obs| obs.mars_fill(fill));
                }
            },
        );
        if let Some(before) = fifo {
            let after = self.x.fifo.inspect();
            let slot = if before.write != after.write {
                Some(before.write)
            } else if before.read != after.read {
                Some(before.read)
            } else {
                None
            };
            if let Some(slot) = slot {
                self.x.pair.transfer(
                    exec,
                    req,
                    at,
                    effect.data,
                    (top_bus::observe::mars::FIFO, u32::from(slot) * 2, 3),
                );
            }
        } else if transfers && (req.master >= 5 || req.kind.is_write()) {
            if let Some(lanes) = self.x.video.debug_lanes(req, fm) {
                self.x
                    .pair
                    .video_transfer(exec, req, at, effect.data, lanes, &self.x.video);
            }
        }
        if X::OBSERVED && X::Obs::ENABLED && X::Obs::MARS_ORIGINS && X::Obs::PHYSICAL_EVIDENCE {
            exec.observe(|obs| {
                if !obs.wants_physical_evidence() {
                    return;
                }
                if let Some(lanes) = self.x.video.debug_lanes(req, fm) {
                    if req.master < 2 {
                        obs.mars_video(self.comm_cycle.req(), lanes);
                    } else if matches!(req.master, 3 | 4) {
                        obs.sh2_origin(req.master, video_origin(req, at, effect.data, lanes));
                    }
                }
            });
        }
        self.publish_device_effect(exec, req, at, effect, strict_access)
    }
    fn publish_device_effect<X: Exec>(
        &mut self,
        exec: &mut Execution<'_, X>,
        req: &CycleReq,
        at: u64,
        effect: super::devices::Effect,
        strict_access: bool,
    ) -> u32 {
        if let Some(audio) = effect.audio {
            self.md
                .pwm_configure(audio.at, audio.period, audio.source, audio.next);
        }
        let (data, unknown) = (effect.data, effect.observation);
        if X::OBSERVED
            && let Some(observation) = unknown
        {
            exec.event(
                req.master,
                &top_bus::Event::Adapter {
                    strict: match observation {
                        top_bus::AdapterObservation::VdpAccess => {
                            !req.kind.is_write() && strict_access
                        }
                        top_bus::AdapterObservation::VdpTiming => {
                            req.kind.is_write() && strict_access
                        }
                        _ => true,
                    },
                    observation,
                    addr: req.addr,
                    at,
                },
            );
        }
        data
    }

    fn complete_md_comm<X: Exec>(
        &mut self,
        exec: &mut Execution<'_, X>,
        from: u64,
        before: super::map::Comm,
        peer_write: Option<(usize, usize)>,
        sampled: Option<[u8; 2]>,
    ) -> (CycleReq, u16) {
        #[cfg(test)]
        exec.path_hit(SchedulerPath::X32CommMdEffect);
        let req = *self.comm_cycle.req();
        #[cfg(feature = "serial-measurement")]
        exec.measure(from, Mark::Reply(req.master));
        let physical = if req.master == super::MasterSlot::M68000 as u8 {
            req.addr
        } else {
            self.md.latched_address(&req)
        };
        let translated = CycleReq {
            addr: physical,
            ..req
        };
        let (target, data, word) = if super::map::ren_read(&translated) {
            let word = u16::from_be_bytes(
                [0xa1_5100, 0xa1_5101].map(|a| self.map.read(self.overlay, &before, a)),
            ) | 0x80;
            let data = if req.size == top_bus::Size::Byte {
                word & 0xff
            } else {
                word
            };
            (crate::Storage::X32AdapterControl, u32::from(data), word)
        } else if super::md_stream_port(&translated) {
            let data = self.stream_effect(exec, &translated, from, sampled);
            let [lo, hi, ..] = data.to_le_bytes();
            let word = if req.size == top_bus::Size::Byte && physical & 1 == 0 {
                u16::from(lo) << 8
            } else {
                u16::from_le_bytes([lo, hi])
            };
            (
                super::video::storage(physical, false).unwrap_or(crate::Storage::X32AdapterControl),
                data,
                word,
            )
        } else {
            let offset = (req.addr & 15) as usize;
            let start = offset & !1;
            let word = u16::from_be_bytes([before.bytes[start], before.bytes[start + 1]]);
            if req.kind.is_write() {
                #[cfg(test)]
                if let Some((lo, hi)) = peer_write {
                    exec.path_hit(if offset < hi && lo < offset + req.size as usize {
                        SchedulerPath::X32CommOverlap
                    } else {
                        SchedulerPath::X32CommDisjoint
                    });
                }
                let mut written = before;
                written.access(&req, offset);
                if super::pair::transfers(exec) {
                    let blocked = peer_write.filter(|_| !self.md.reverse_rank());
                    self.x
                        .pair
                        .comm_transfer(exec, &translated, from, req.data, blocked);
                }
                self.x.pair.comm.merge_md(
                    &written,
                    offset..offset + req.size as usize,
                    peer_write,
                    self.md.reverse_rank(),
                );
            }
            let data = if req.kind.is_write() {
                req.data
            } else if req.size == top_bus::Size::Byte {
                u32::from(before.bytes[offset])
            } else {
                u32::from(word)
            };
            (crate::Storage::X32Comm, data, word)
        };
        assert!(self.comm_cycle.apply_effect(data, CycleStatus::Ok));
        exec.storage(
            target,
            &req,
            if req.kind.is_write() {
                Class::Change
            } else {
                Class::Sample
            },
            from,
            super::ALL,
            (data, CycleStatus::Ok),
        );
        self.comm_cycle.retire().expect("completed COMM transfer");
        (req, word)
    }

    fn complete_sh_stream<X: Exec>(
        &mut self,
        exec: &mut Execution<'_, X>,
        req: CycleReq,
        from: u64,
        sampled: Option<[u8; 2]>,
    ) -> u32 {
        if super::video::long_vdp(&req) {
            let first = self.x.video.regs.half.take().expect("first VDP beat");
            let second = CycleReq {
                size: top_bus::Size::Word,
                addr: req.addr + 2,
                data: req.data & 0xffff,
                ..req
            };
            let low = self.stream_effect(exec, &second, from, None);
            u32::from(first.data) << 16 | low
        } else {
            self.stream_effect(exec, &req, from, sampled)
        }
    }

    fn sh_register_effect<X: Exec>(
        &mut self,
        exec: &mut Execution<'_, X>,
        req: CycleReq,
        at: u64,
        sampled: Option<[u8; 2]>,
    ) -> u32 {
        #[cfg(feature = "x32-bench")]
        crate::structural::sh_access(exec, &req);
        if let Some(offset) = super::map::Comm::sh_offset(&req) {
            let data = self.x.pair.comm.access(&req, offset);
            if (req.master >= 5 || req.kind.is_write()) && super::pair::transfers(exec) {
                self.x.pair.comm_transfer(exec, &req, at, data, None);
            }
            return data;
        }
        if super::sh_stream_port(&req) {
            return self.complete_sh_stream(exec, req, at, sampled);
        }
        if super::map::Encoder::register(&req) {
            let (data, unknown) = self.map.irq.access_with_slot(
                &req,
                self.map.aden,
                if PRO && self.md.pro().is_some_and(super::pro::Cart::bootable) {
                    super::map::CartridgeSlot::Inserted
                } else {
                    self.x.pair.cartridge_slot
                },
            );
            #[cfg(feature = "x32-bench")]
            if X::STRUCTURAL && req.kind.is_write() && req.addr & !0x2000_0000 == 0x4000 {
                exec.structural(crate::structural::Record::FmWrite {
                    master: req.master,
                    at,
                    owner: self.map.irq.fm,
                });
            }
            if GRID && req.kind.is_write() {
                self.x.receiver.encoder_write(&req, self.map.aden, at);
                #[cfg(feature = "x32-bench")]
                if X::STRUCTURAL {
                    exec.structural(crate::structural::Record::LeadOwner(
                        self.x.receiver.sh_owners(),
                    ));
                }
                self.x.pair.deliver_irq(self.x.receiver.levels(), at);
            }
            if X::OBSERVED && unknown {
                exec.event(
                    req.master,
                    &Event::Adapter {
                        strict: true,
                        observation: top_bus::AdapterObservation::IrqLatch,
                        addr: req.addr,
                        at,
                    },
                );
            }
            return data;
        }
        // Preserve the established PWM trailing-hole response for a long at $4038.
        if req.addr & !0x2000_0000 == 0x403a {
            if X::OBSERVED {
                exec.event(
                    req.master,
                    &Event::Adapter {
                        strict: true,
                        observation: top_bus::AdapterObservation::PwmRegister,
                        addr: req.addr,
                        at,
                    },
                );
            }
            return 0;
        }
        if req.kind.is_write() {
            req.data
        } else {
            0xffff
        }
    }

    // Two pushes into one PWM FIFO on an edge apply in the lane order of
    // `settle_comm_window`. No source gives the ASIC's order (U-0054).
    fn report_tied_pwm_pushes<X: Exec>(
        &self,
        exec: &mut Execution<'_, X>,
        from: u64,
        sh_beat: Option<CycleReq>,
    ) {
        let md = *self.comm_cycle.req();
        if md.master == super::MasterSlot::M68000 as u8
            && (0xa1_5134..=0xa1_5139).contains(&md.addr)
            && (md.size != top_bus::Size::Byte || md.addr & 1 != 0)
            && let Some(beat) = sh_beat.filter(|r| r.kind.is_write())
            && (0x4034..=0x4039).contains(&(beat.addr & !0x2000_0000))
        {
            let ports = [md.addr, beat.addr].map(|a| ((a & 15) - 4) / 2);
            if ports[0] == ports[1] || ports.contains(&2) {
                exec.event(
                    beat.master,
                    &top_bus::Event::Adapter {
                        strict: true,
                        observation: top_bus::AdapterObservation::PwmTiming,
                        addr: beat.addr,
                        at: from,
                    },
                );
            }
        }
    }

    fn settle_comm_window<X: Exec>(
        &mut self,
        exec: &mut Execution<'_, X>,
        from: u64,
        effect: u64,
        run_peer: bool,
        limit: u64,
        sampled: Option<[u8; 2]>,
    ) -> Option<(CycleReq, u16)> {
        let before = self.x.pair.comm;
        let sh_beat = super::map::sh_effect(self.pair_comm_cycle, from);
        let peer_write = sh_beat.filter(|r| r.kind.is_write()).and_then(|r| {
            super::map::Comm::sh_offset(&r).map(|offset| (offset, offset + r.size as usize))
        });
        let sh_due = self.pair_comm_cycle.pending_effect() == Some(from);
        let md_write = self.comm_cycle.req().kind.is_write();
        let sh_write = self.pair_comm_cycle.req().kind.is_write();
        if X::OBSERVED && effect == from && md_write {
            self.report_tied_pwm_pushes(exec, from, sh_beat);
        }
        // One result per source at this edge. Samples precede changes.
        // Tied writes follow the COMM lane priority (winner applies last).
        let md_first = effect == from
            && sh_beat.is_some()
            && match (md_write, sh_write) {
                (false, true) => true,
                // Admission samples FULL before a coincident pop releases the block.
                (true, false) => {
                    self.comm_cycle.req().addr == 0xa1_5112
                        && sh_beat.is_some_and(|r| r.addr & !0x2000_0000 == 0x4012)
                        && self.x.fifo.full()
                }
                // An SH FIFO read samples the word and then removes it.
                (false, false) if sh_beat.is_some_and(|r| super::dreq::Fifo::sh(&r)) => true,
                (true, true) | (false, false) => !self.md.reverse_rank(),
            };
        let mut receipt =
            md_first.then(|| self.complete_md_comm(exec, from, before, peer_write, sampled));
        if let Some(beat) = sh_beat {
            let req = *self.pair_comm_cycle.req();
            let mut data = self.sh_register_effect(exec, beat, from, sampled);
            if super::map::system_long(&req) {
                if X::OBSERVED {
                    let target = super::pair::word_register_target(&beat);
                    exec.storage(
                        target.unwrap_or(crate::Storage::X32OpenBus),
                        &beat,
                        if beat.kind.is_write() {
                            Class::Change
                        } else {
                            Class::Sample
                        },
                        from,
                        super::ALL,
                        (
                            data,
                            if target.is_some() {
                                CycleStatus::Ok
                            } else {
                                CycleStatus::OpenBus
                            },
                        ),
                    );
                }
                if req.kind.is_write() {
                    data = req.data;
                } else if sh_due {
                    let high = self
                        .map
                        .sh_read_high
                        .take()
                        .expect("first system register word");
                    data |= u32::from(high) << 16;
                } else {
                    self.map.sh_read_high =
                        Some(u16::try_from(data).expect("system register word"));
                }
            }
            if sh_due {
                #[cfg(test)]
                exec.path_hit(SchedulerPath::X32CommShEffect);
                assert!(self.pair_comm_cycle.apply_effect(data, CycleStatus::Ok));
                #[cfg(feature = "x32-bench")]
                if X::STRUCTURAL {
                    exec.structural(crate::structural::Record::Count(
                        "x.peer_effect_receipts",
                        1,
                    ));
                }
                self.x.pair.accept_effect(
                    req,
                    self.pair_comm_cycle.retire().unwrap().data,
                    CycleStatus::Ok,
                );
            }
        }
        if run_peer {
            #[cfg(test)]
            exec.path_hit(SchedulerPath::X32AdapterPeer);
            self.x.pair.run(exec, limit);
        }
        if effect == from && !md_first {
            receipt = Some(self.complete_md_comm(exec, from, before, peer_write, sampled));
        }
        receipt
    }

    // CPUs accept reset independently. Only the initiator can revoke a
    // grant. Drop a matching open wait after that decision and before the
    // next readiness scan. A timed mirror must still deliver its one effect,
    // even if the initiator will discard the receipt (ADR-0007 §5).
    fn reconcile_open_grants(&mut self) {
        let open = |r: &Transaction| r.phase() == RecordPhase::Granted && r.timing().end.is_none();
        if open(self.comm_cycle) && !self.md.holds_adapter_grant(self.comm_cycle.req()) {
            self.comm_cycle.abandon();
        }
        if open(self.pair_comm_cycle)
            && !self.x.pair.holds_adapter_grant(self.pair_comm_cycle.req())
        {
            self.pair_comm_cycle.abandon();
            self.x.video.regs.half = None;
        }
    }

    fn cart_candidate(&self) -> Option<Transaction> {
        // Pair-bus and main-bus ownership are latched by the islands before
        // either can contend here. Equal selects prefer the SH side.
        let sh = self.x.pair.cart_cycle().filter(|r| {
            r.timing().end.is_none()
                && !self.map.rv
                && (!SPLIT || self.x.cart_read.is_none_or(|read| read.early.is_none()))
        });
        let md = self.md.cart_cycle().filter(|r| r.timing().end.is_none());
        match (sh, md) {
            (Some(sh), Some(md)) if md.timing().grant < sh.timing().grant => Some(md),
            (Some(sh), _) => Some(sh),
            (None, md) => md,
        }
    }

    fn cart_end(&self) -> Option<u64> {
        let early = if SPLIT {
            self.x
                .cart_read
                .filter(|read| !read.invalid)
                .and_then(|read| read.early)
        } else {
            None
        };
        early.or(*self.sound_cart_end).or_else(|| {
            self.md
                .cart_cycle()
                .and_then(|r| r.timing().end)
                .or_else(|| {
                    if PRO && self.x.cart_read.is_some_and(|read| read.invalid) {
                        None
                    } else {
                        self.x.pair.cart_cycle().and_then(|r| r.timing().end)
                    }
                })
        })
    }

    fn invalid_cart_candidate(&self) -> Option<Transaction> {
        (self.map.rv && self.x.cart_read.is_none_or(|read| read.early.is_none()))
            .then(|| {
                self.x
                    .pair
                    .cart_cycle()
                    .filter(|r| r.timing().end.is_none())
            })
            .flatten()
    }

    fn invalid_cart_edge(&self, from: u64) -> u64 {
        self.x
            .cart_read
            .filter(|read| read.invalid)
            .and_then(|read| {
                read.early
                    .or_else(|| self.x.pair.cart_cycle().and_then(|r| r.pending_effect()))
            })
            .or_else(|| {
                self.invalid_cart_candidate()
                    .map(|r| r.timing().grant.saturating_add(1).max(from))
            })
            .unwrap_or(NEVER)
    }

    fn cart_end_counted<X: Exec>(&self, exec: &Execution<'_, X>) -> Option<u64> {
        let value = self.cart_end();
        #[cfg(feature = "x32-bench")]
        if X::STRUCTURAL {
            exec.structural(crate::structural::Record::Query(
                "driver.cart_end",
                [value.unwrap_or(NEVER), u64::from(value.is_some()), 0, 0],
            ));
        }
        let _ = exec;
        value
    }
    fn cart_edge<X: Exec>(&self, from: u64, exec: &Execution<'_, X>) -> u64 {
        let value = self
            .cart_end_counted(exec)
            .or_else(|| {
                self.cart_candidate()
                    .map(|r| r.timing().grant.saturating_add(1).max(from))
            })
            .unwrap_or(NEVER);
        let value = if PRO {
            value.min(self.invalid_cart_edge(from))
        } else {
            value
        };
        #[cfg(feature = "x32-bench")]
        if X::STRUCTURAL {
            exec.structural(crate::structural::Record::Query(
                "driver.cart_edge",
                [value, 0, 0, 0],
            ));
        }
        value
    }

    fn cart_candidate_at<X: Exec>(&self, exec: &Execution<'_, X>, at: u64) -> Option<Transaction> {
        let md = if X::OBSERVED || X::STEPPED || exec.exact() {
            None
        } else {
            self.md
                .cart_cycle()
                .filter(|r| r.timing().end.is_none() && r.timing().grant < at)
        };
        let record = if let Some(md) = md {
            let r = if at == md.timing().grant + 1 {
                md.timing().grant
            } else {
                at
            };
            let floor = self.x.pair.cart_floor(exec, r);
            #[cfg(feature = "x32-bench")]
            if X::STRUCTURAL {
                exec.structural(crate::structural::Record::Count(
                    match floor.cmp(&r) {
                        core::cmp::Ordering::Greater => "cart.floor_strict_readiness",
                        core::cmp::Ordering::Equal => "cart.serial_equal_readiness",
                        core::cmp::Ordering::Less => "cart.serial_readiness",
                    },
                    1,
                ));
            }
            if floor > r {
                md // No X select can precede or tie this M select.
            } else {
                // At equality, all same-instant selects must be collected.
                // The ordinary resolver includes them and gives SH the tie.
                self.cart_candidate().filter(|r| r.timing().grant < at)?
            }
        } else {
            self.cart_candidate().filter(|r| r.timing().grant < at)?
        };
        Some(record)
    }

    fn read_cart_word(&mut self, req: &CycleReq, invalid: bool, at: u64) -> u32 {
        if invalid {
            return if req.size == top_bus::Size::Byte {
                0xff
            } else {
                0xffff
            };
        }
        let offset = super::pair::cart_offset(req.addr, self.x.pair.cartridge_slot)
            .expect("posted cartridge aperture");
        self.md
            .read_sh_cart::<PRO>(req, offset, at)
            .unwrap_or(0xffff)
    }

    fn finish_first_cart_word(&mut self, at: u64) {
        let Some(mut read) = self.x.cart_read else {
            return;
        };
        let Some(record) = self.x.pair.cart_cycle().filter(|r| read.matches(r.req())) else {
            self.x.cart_read = None;
            return;
        };
        if read.early == Some(at) {
            let req = super::map::word_beat(*record.req(), false);
            let word = self.read_cart_word(&req, read.invalid, at);
            read.high = Some(u16::try_from(word).unwrap());
            read.invalid = false;
            read.early = None;
            self.x.cart_read = Some(read);
        }
    }

    fn latch_first_cart_word(&mut self, req: CycleReq, end: Option<u64>, invalid: bool) -> bool {
        if req.size != top_bus::Size::Long || self.x.cart_read.is_some() {
            return false;
        }
        self.x.cart_read = Some(super::CartRead {
            master: req.master,
            seq: req.seq,
            high: None,
            early: end,
            invalid,
        });
        true
    }

    fn begin_invalid_cart<X: Exec>(&mut self, exec: &mut Execution<'_, X>, at: u64) {
        let Some(record) = self
            .invalid_cart_candidate()
            .filter(|r| r.timing().grant < at)
        else {
            return;
        };
        let req = *record.req();
        let grant = record.timing().grant;
        let select = if at == grant + 1 { grant } else { at };
        let tick = u64::from(top_time::SH2_TICKS);
        let end = super::cart_ready_edge(select, tick).saturating_add(2 * tick);
        if !self.latch_first_cart_word(req, Some(end), true) {
            let read = self.x.cart_read.get_or_insert(super::CartRead {
                master: req.master,
                seq: req.seq,
                high: None,
                early: None,
                invalid: true,
            });
            read.invalid = true;
            publish_reservation(exec, 1 << ArbiterId::Pair as u8, req, grant, Some(end));
            self.x.pair.ready_cart(req, at, end, exec);
        }
    }

    #[allow(clippy::too_many_lines)] // Keep cartridge resolution and its observer publications in one phase.
    fn settle_cart<X: Exec>(
        &mut self,
        exec: &mut Execution<'_, X>,
        at: u64,
    ) -> Option<(CycleReq, u64, Timing)> {
        #[cfg(feature = "x32-bench")]
        if X::STRUCTURAL {
            use crate::structural::{BoundaryEvent, Record};
            exec.structural(Record::Boundary(
                BoundaryEvent::Resolver,
                "board",
                "cart",
                1,
            ));
        }
        if SPLIT {
            self.finish_first_cart_word(at);
        }
        if let Some(record) = self
            .x
            .pair
            .cart_cycle()
            .filter(|r| r.pending_effect() == Some(at))
        {
            let req = *record.req();
            let read = if SPLIT && let Some(read) = self.x.cart_read.take() {
                let beat = if read.high.is_some() {
                    super::map::word_beat(req, true)
                } else {
                    req
                };
                let value = self.read_cart_word(&beat, read.invalid, at);
                Ok((u32::from(read.high.unwrap_or(0)) << 16) | value)
            } else {
                let offset = super::pair::cart_offset(req.addr, self.x.pair.cartridge_slot)
                    .expect("posted cartridge aperture");
                self.md.read_sh_cart::<PRO>(&req, offset, at)
            };
            if X::OBSERVED && read == Err(crate::md::ShCartOpen::SaveLane) {
                exec.event(
                    req.master,
                    &top_bus::Event::Adapter {
                        strict: true,
                        observation: top_bus::AdapterObservation::ShSaveLane,
                        addr: req.addr,
                        at,
                    },
                );
            }
            let (data, status) =
                read.map_or((0, CycleStatus::OpenBus), |data| (data, CycleStatus::Ok));
            #[cfg(feature = "x32-bench")]
            if X::STRUCTURAL {
                exec.structural(crate::structural::Record::Count(
                    "x.peer_effect_receipts",
                    1,
                ));
            }
            super::pair::origin(exec, req.master, || {
                use top_bus::observe::{MdCartByte, Sh2Origin};
                let lanes = if status == CycleStatus::Ok && !PRO {
                    self.md.debug_sh_origins(&req)
                } else {
                    [MdCartByte::Unbacked; 4]
                };
                Sh2Origin::Cycle {
                    address: req.addr,
                    kind: req.kind,
                    size: req.size,
                    data,
                    at,
                    lanes,
                    status,
                }
            });
            self.x.pair.accept_effect(req, data, status);
        }
        if PRO {
            self.begin_invalid_cart(exec, at);
        }
        if self.cart_end_counted(exec) == Some(at) {
            *self.sound_cart_end = None;
            #[cfg(test)]
            exec.path_hit(SchedulerPath::X32LiveCartEnd);
        }
        if self.cart_end_counted(exec).is_some_and(|end| end > at) {
            return None;
        }
        #[cfg(feature = "x32-bench")]
        if X::STRUCTURAL {
            use crate::structural::{BoundaryEvent, ORIGINS, Record};
            if let Some(wait) = self
                .x
                .pair
                .cart_cycle()
                .filter(|r| self.map.rv && r.timing().end.is_none())
            {
                exec.structural(Record::Boundary(
                    BoundaryEvent::Retry,
                    ORIGINS[usize::from(wait.req().master)],
                    "rv",
                    1,
                ));
            }
        }
        let record = self.cart_candidate_at(exec, at)?;
        let req = *record.req();
        let sh = usize::from(req.master) >= M_MASTERS;
        let grant = record.timing().grant;
        // The resolver sees the full select group on the next reference
        // tick. This scheduler phase does not add a wait to the beat.
        let select = if at == grant + 1 { grant } else { at };
        let (timing, main_end) = if sh {
            let timing = super::pair::cart_timing(grant, select);
            if SPLIT && self.latch_first_cart_word(req, timing.end, false) {
                reserve(exec, CART_BUS, req, at, timing.end);
                return None;
            }
            (timing, None)
        } else {
            let (response, _, main_end) = self.md.cart_response(&req, select);
            (Timing { grant, ..response }, main_end)
        };
        if X::OBSERVED {
            let addr = if sh {
                req.addr
            } else {
                self.md.cart_bus_address(&req)
            };
            let observation = if sh {
                Some(top_bus::AdapterObservation::ShMinimumWait)
            } else {
                (0x88_0000..=0x9f_ffff)
                    .contains(&addr)
                    .then_some(top_bus::AdapterObservation::HighWindowRefresh { cm: self.map.cm })
            };
            if let Some(observation) = observation {
                exec.event(
                    req.master,
                    &top_bus::Event::Adapter {
                        strict: true,
                        observation,
                        addr,
                        at,
                    },
                );
            }
        }
        #[cfg(feature = "x32-bench")]
        cell_cycle(exec, &req, timing, true, req.addr, false);
        let end = timing.end.filter(|&end| end != NEVER)?;
        if req.master == crate::MasterSlot::Z80 as u8 {
            *self.sound_cart_end = Some(end);
        }
        reserve(exec, CART_BUS, req, at, Some(end));
        let initiator = if sh {
            1 << ArbiterId::Pair as u8
        } else if req.master == crate::MasterSlot::Z80 as u8 {
            (1 << ArbiterId::Main as u8) | (1 << ArbiterId::Sound as u8)
        } else {
            1 << ArbiterId::Main as u8
        };
        // The bank bridge's sound/cartridge cycle and MD main-bus
        // exclusion have different ends. Publish the same split as the
        // inner MD scheduler, including after an early data receipt.
        let main = 1 << ArbiterId::Main as u8;
        publish_reservation(exec, initiator & !main, req, grant, Some(end));
        if initiator & main != 0 {
            publish_reservation(exec, main, req, grant, main_end);
        }
        #[cfg(test)]
        exec.path_hit(SchedulerPath::X32LiveCartReady);
        if sh {
            self.x.pair.ready_cart(req, at, end, exec);
            None
        } else {
            Some((req, at, timing))
        }
    }

    fn accept_sh_post<X: Exec>(&mut self, exec: &mut Execution<'_, X>, from: u64) {
        let Some(req) = self.x.pair.take_post() else {
            return;
        };
        #[cfg(feature = "x32-bench")]
        cell_cycle(
            exec,
            &req,
            open_cart(req, from),
            super::pair::cart_offset(req.addr, self.x.pair.cartridge_slot).is_some(),
            req.addr,
            self.x.receiver.fm(&req),
        );
        if super::pair::cart_offset(req.addr, self.x.pair.cartridge_slot).is_some() {
            #[cfg(test)]
            exec.path_hit(SchedulerPath::X32LiveCartGrant);
            self.x.pair.accept_grant(req, open_cart(req, from), exec);
            #[cfg(feature = "x32-bench")]
            count_open_grant(exec, &req, open_cart(req, from), req.addr);
            #[cfg(feature = "serial-measurement")]
            measure_x_floor!(
                self,
                exec,
                from,
                from.saturating_add(1),
                self.cart_edge(from, exec)
            );
            return;
        }
        #[cfg(test)]
        exec.path_hit(SchedulerPath::X32CommShGrant);
        let end =
            from.saturating_add(super::video::sh_clocks(&req) * u64::from(top_time::SH2_TICKS));
        let timing = Timing {
            grant: from,
            effect: Some(end),
            end: Some(end),
            sample: SampleAt::None,
        };
        assert_eq!(self.pair_comm_cycle.phase(), RecordPhase::Idle);
        *self.pair_comm_cycle = Transaction::posted(req);
        let storage = super::pair::outward_register(&req).expect("outward register");
        if X::OBSERVED
            && (if GRID {
                self.x.receiver.fm(&req)
            } else {
                self.map.irq.fm
            })
            && req.kind.is_write()
            && storage == crate::Storage::X32DrawPage
            && self.x.video.fill_pending()
        {
            exec.event(
                req.master,
                &top_bus::Event::Adapter {
                    observation: top_bus::AdapterObservation::VdpTiming,
                    addr: req.addr,
                    at: from,
                    strict: true,
                },
            );
        }
        let timing = if super::video::selects(req.addr, true) {
            open_cart(req, from)
        } else {
            timing
        };
        assert!(self.pair_comm_cycle.grant(storage as u16, timing, 1));
        #[cfg(feature = "x32-bench")]
        count_open_grant(exec, &req, timing, req.addr);
        #[cfg(feature = "x32-bench")]
        cell_cycle(
            exec,
            &req,
            timing,
            false,
            req.addr,
            self.x.receiver.fm(&req),
        );
        self.x.pair.accept_grant(req, timing, exec);
        #[cfg(feature = "serial-measurement")]
        measure_x_floor!(
            self,
            exec,
            from,
            from.saturating_add(1),
            self.cart_edge(from, exec)
        );
    }

    fn raise_sources<X: Exec>(&mut self, exec: &mut Execution<'_, X>, at: u64) {
        let sources = take_irqs(self.irq_edges, at);
        for source in [1, 4, 8] {
            if sources & source != 0 {
                self.raise_source(exec, at, source);
            }
        }
    }

    fn raise_source<X: Exec>(&mut self, exec: &mut Execution<'_, X>, at: u64, source: u8) {
        self.raise_register_source(exec, at, source);
        if GRID {
            self.x.receiver.raise(source);
        }
    }

    fn raise_register_source<X: Exec>(&mut self, exec: &mut Execution<'_, X>, at: u64, source: u8) {
        let missed = self.map.irq.raise(source);
        for (master, masked) in [crate::MasterSlot::MasterSh2, crate::MasterSlot::SlaveSh2]
            .into_iter()
            .zip(missed)
        {
            if X::OBSERVED && masked {
                exec.event(
                    master as u8,
                    &top_bus::Event::Adapter {
                        strict: true,
                        observation: top_bus::AdapterObservation::IrqLatch,
                        addr: 0x4000,
                        at,
                    },
                );
            }
        }
    }

    fn drive_dreq<X: Exec>(
        &mut self,
        exec: &mut Execution<'_, X>,
        channel: top_bus::DreqChannel,
        level: bool,
        at: u64,
    ) {
        self.x.pair.sample_dreq(channel as usize, level, at);
        if X::OBSERVED {
            let addr = match channel {
                top_bus::DreqChannel::Dreq0 => 0x2000_4012,
                top_bus::DreqChannel::Dreq1 => 0x2000_4030,
            };
            exec.event(
                super::MasterSlot::MasterDmac as u8,
                &top_bus::Event::Adapter {
                    strict: true,
                    observation: top_bus::AdapterObservation::DreqPin { channel, level },
                    addr,
                    at,
                },
            );
        }
    }

    fn drive_dreq_to<X: Exec>(
        &mut self,
        exec: &mut Execution<'_, X>,
        targets: u8,
        channel: top_bus::DreqChannel,
        level: bool,
        at: u64,
    ) {
        self.x
            .pair
            .sample_dreq_to(targets, channel as usize, level, at);
        if X::OBSERVED {
            for chip in 0..2 {
                if targets & (1 << chip) != 0 {
                    exec.event(
                        super::MasterSlot::MasterDmac as u8 + chip,
                        &top_bus::Event::Adapter {
                            strict: true,
                            observation: top_bus::AdapterObservation::DreqPin { channel, level },
                            addr: match channel {
                                top_bus::DreqChannel::Dreq0 => 0x2000_4012,
                                top_bus::DreqChannel::Dreq1 => 0x2000_4030,
                            },
                            at,
                        },
                    );
                }
            }
        }
    }

    fn service_pwm<X: Exec>(&mut self, exec: &mut Execution<'_, X>, from: u64) -> bool {
        if let Some(level) = self.x.pwm.sample_request(from)
            && !GRID
        {
            self.drive_dreq(exec, top_bus::DreqChannel::Dreq1, level, from);
        }
        if self.x.pwm.period_due(from) {
            #[cfg(feature = "x32-bench")]
            if X::STRUCTURAL {
                exec.structural(crate::structural::Record::Boundary(
                    crate::structural::BoundaryEvent::PwmPeriod,
                    "pwm",
                    "mixer",
                    1,
                ));
            }
            let timer = self.x.pwm.tick(from);
            let (widths, clipped) = self.x.pwm.pulse();
            self.md
                .pwm_frame(from, self.x.pwm.audio_period(), self.x.pwm.audio_source());
            if X::OBSERVED {
                exec.event(
                    super::MasterSlot::MasterSh2 as u8,
                    &top_bus::Event::PwmPulse { widths, at: from },
                );
                for observation in [
                    Some(top_bus::AdapterObservation::PwmGain),
                    clipped.then_some(top_bus::AdapterObservation::PwmTiming),
                ]
                .into_iter()
                .flatten()
                {
                    exec.event(
                        super::MasterSlot::MasterSh2 as u8,
                        &top_bus::Event::Adapter {
                            strict: true,
                            observation,
                            addr: 0x4030,
                            at: from,
                        },
                    );
                }
            }
            if timer {
                if GRID {
                    self.raise_register_source(exec, from, 1);
                } else {
                    self.raise_source(exec, from, 1);
                }
            }
            return timer;
        }
        false
    }

    fn watchdog_reset<X: Exec>(
        &mut self,
        exec: &mut Execution<'_, X>,
        at: u64,
        before: bool,
    ) -> bool {
        let asserted = self.corrected_wdt && self.x.pair.master_watchdog();
        if asserted != before {
            if X::OBSERVED {
                exec.event(
                    crate::MasterSlot::MasterSh2 as u8,
                    &top_bus::Event::Adapter {
                        strict: true,
                        observation: top_bus::AdapterObservation::WatchdogReset,
                        at,
                        addr: 0,
                    },
                );
            }
            if !self.map.button {
                self.md.drive_system_reset(at, asserted);
            }
        }
        asserted
    }

    fn observe_vres_cart<X: Exec>(
        &self,
        exec: &mut Execution<'_, X>,
        at: u64,
        record: &Transaction,
    ) {
        if self.map.vres_at.is_some_and(|start| {
            start <= at
                && record.timing().grant
                    < start.saturating_add(128 * u64::from(top_time::M68000_TICKS))
        }) {
            exec.event(
                record.req().master,
                &top_bus::Event::Adapter {
                    strict: true,
                    observation: top_bus::AdapterObservation::VresCartridge,
                    addr: record.req().addr,
                    at,
                },
            );
        }
    }

    /// Re-enter only when the current same-edge group has no outside phase.
    /// All M/resource promises are freshly read; none is cached by this path.
    #[allow(clippy::too_many_lines)] // Keep the measured permit and its diagnostic bounds together.
    fn owner_permit<X: Exec>(&self, exec: &Execution<'_, X>, from: u64) -> Option<OwnerPermit> {
        if X::OBSERVED
            || X::STEPPED
            || exec.exact()
            || (SPLIT && self.x.cart_read.is_some())
            || self.strict
            || !self.x.pair.owner_entry_covered(from)
        {
            return None;
        }
        let (m, _) = self.md.adapter_outward_prefix(exec, from);
        if m <= from {
            return None;
        }
        let watchdog_wired = self.corrected_wdt && !self.map.button;
        let watchdog = if watchdog_wired {
            self.x.pair.md_reset_deadline(exec)
        } else {
            NEVER
        };
        let video = self
            .x
            .video
            .calendar_raster_edge(from)
            .min(self.x.video.calendar_latch_edge(from))
            .min(self.x.video.calendar_switch_edge(from))
            .min(if GRID {
                NEVER
            } else {
                self.x.video.fill_edge().min(self.x.video.drain_edge())
            });
        let local = GRID && OwnerTargets::<GRID, PRO>::device(self.pair_comm_cycle.req());
        let other = self
            .comm_cycle
            .pending_effect()
            .unwrap_or(NEVER)
            .min(self.x.fifo.deadline().unwrap_or(NEVER))
            .min(self.x.pwm.deadline())
            .min(next_irq(self.irq_edges))
            .min(watchdog)
            .min(self.video_ready(self.comm_cycle, false, from))
            .min(if local {
                NEVER
            } else {
                self.video_ready(self.pair_comm_cycle, true, from)
            })
            .min(super::map::first_beat(self.pair_comm_cycle, from).min(
                if super::map::system_long(self.pair_comm_cycle.req()) {
                    self.pair_comm_cycle.pending_effect().unwrap_or(NEVER)
                } else {
                    NEVER
                },
            ));
        let cart = if self
            .x
            .pair
            .cart_cycle()
            .is_some_and(|r| r.timing().end.is_some())
            && self.md.cart_cycle().is_none()
            && self.sound_cart_end.is_none()
        {
            NEVER // the already-ready SH receipt is handled at its owning due edge
        } else {
            self.cart_edge(from, exec)
        };
        let grid = if GRID {
            self.x.receiver.deadline()
        } else {
            NEVER
        };
        let receiver = if GRID {
            grid.min(self.x.receiver.pwm_deadline())
                .min(self.x.receiver.raster_edge(from))
        } else {
            NEVER
        };
        let end = exec
            .target
            .min(m)
            .min(video)
            .min(other)
            .min(cart)
            .min(receiver);
        if end <= from {
            return None;
        }
        #[cfg(feature = "x32-bench")]
        if X::STRUCTURAL {
            exec.structural(crate::structural::Record::PeerBoardDeadlines {
                grid,
                device: video.min(other).min(cart).min(receiver),
            });
        }
        let floors = OwnerFloors {
            comm: m.min(other),
            video: m.min(video).min(other),
            cart: m.min(cart).min(other),
        };
        #[cfg(feature = "serial-measurement")]
        let x_bound = {
            let mut bound = Bound::UNBOUNDED;
            if let Some(effect) = self.comm_cycle.pending_effect() {
                let fifo = if self.comm_cycle.req().master == super::MasterSlot::M68000 as u8 {
                    super::md_stream_port(self.comm_cycle.req())
                } else {
                    super::sh_stream_port(self.comm_cycle.req())
                };
                bound.include(effect, if fifo { Bound::FIFO } else { Bound::COMM });
            }
            let first = super::map::first_beat(self.pair_comm_cycle, from);
            if first != NEVER {
                let fifo = super::sh_stream_port(self.pair_comm_cycle.req());
                bound.include(first, if fifo { Bound::FIFO } else { Bound::COMM });
            }
            if super::map::system_long(self.pair_comm_cycle.req())
                && let Some(effect) = self.pair_comm_cycle.pending_effect()
            {
                let fifo = super::sh_stream_port(self.pair_comm_cycle.req());
                bound.include(effect, if fifo { Bound::FIFO } else { Bound::COMM });
            }
            bound.include(cart, Bound::CART);
            bound.include(self.x.fifo.deadline().unwrap_or(NEVER), Bound::FIFO);
            let device = video
                .min(receiver)
                .min(self.x.pwm.deadline())
                .min(next_irq(self.irq_edges))
                .min(watchdog)
                .min(self.video_ready(self.comm_cycle, false, from))
                .min(if local {
                    NEVER
                } else {
                    self.video_ready(self.pair_comm_cycle, true, from)
                });
            bound.include(device, Bound::DEVICE);
            bound.edge = bound.edge.max(from);
            bound
        };
        Some(OwnerPermit {
            floors,
            end,
            watchdog_wired,
            watchdog,
            #[cfg(feature = "serial-measurement")]
            x_bound,
        })
    }

    fn owner_window<X: Exec>(
        &mut self,
        exec: &mut Execution<'_, X>,
        from: u64,
        #[cfg(feature = "serial-measurement")] due_x: bool,
        #[cfg(feature = "serial-measurement")] owner_stop: &mut u64,
    ) -> Option<u64> {
        let OwnerPermit {
            floors,
            end,
            watchdog_wired,
            watchdog,
            #[cfg(feature = "serial-measurement")]
            x_bound,
        } = self.owner_permit(exec, from)?;
        #[cfg(feature = "x32-bench")]
        if X::STRUCTURAL {
            exec.structural(crate::structural::Record::OuterStart(from, false));
        }
        let live_video = self.x.video.drain_edge().min(self.x.video.fill_edge());
        #[cfg(feature = "serial-measurement")]
        let pair_edge = self.x.pair.outward_bound(false).edge.max(from);
        let reached = self.x.pair.run_owned(
            exec,
            end,
            &mut OwnerTargets::<GRID, PRO> {
                cartridge_slot: self.x.pair.cartridge_slot,
                floors,
                mirror: self.pair_comm_cycle,
                video: &mut self.x.video,
                map: self.map,
                md: self.md,
                pwm: &mut self.x.pwm,
                fifo: &mut self.x.fifo,
                receiver: &mut self.x.receiver,
                watchdog_wired,
                cut: end,
                live_watchdog: watchdog,
                live_video,
                after: from,
            },
        );
        if reached <= from {
            return None;
        }
        #[cfg(feature = "serial-measurement")]
        if X::MEASURE && (due_x || pair_edge < reached) {
            let mut bound = x_bound;
            if let Some(master) = self.x.pair.post_master() {
                bound.include(reached - 1, Bound::PAIR | (1 << master));
            } else if reached < end {
                bound.include(reached, Bound::DEVICE);
                *owner_stop = reached;
            }
            let mark_at = if due_x { from } else { pair_edge };
            bound.edge = bound.edge.max(mark_at);
            exec.measure(mark_at, Mark::X(bound));
        }
        #[cfg(any(debug_assertions, feature = "calendar-verify"))]
        assert!(
            reached <= self.md.adapter_outward_floor(exec, from),
            "owner window crossed the first possible M action at {from}"
        );
        exec.fault_window(from, reached, |exec, _| {
            let _md_scope =
                crate::profile::Hooks::scope(exec.exec.hooks(), crate::profile::Stage::Scheduler);
            self.md.skip_empty_adapter::<_, PRO>(exec, reached);
        });
        // An unqualified post has retained its original select edge and owned
        // continuation. Hand it to the same resolver used by Exact/observed.
        self.accept_sh_post(exec, reached - 1);
        #[cfg(feature = "x32-bench")]
        if X::STRUCTURAL {
            use crate::structural::Record;
            exec.structural(Record::Count("outer.entries", 1));
            exec.structural(Record::Count(
                "outer.unresolved_nonlocal_visits",
                u64::from(self.unresolved_nonlocal()),
            ));
            exec.structural(Record::Count("outer.owner_windows", 1));
            exec.structural(Record::Window("md", reached - from, reached - from));
            exec.structural(Record::OuterEnd(false));
        }
        #[cfg(test)]
        exec.path_hit(SchedulerPath::X32OwnerWindow);
        #[cfg(feature = "x32-bench")]
        self.census_cell_records(exec);
        Some(reached)
    }

    #[allow(clippy::too_many_lines)] // Keep the X/M equality group and exclusive MD window in phase order.
    pub(crate) fn run_adapter<E: ExpansionSide, X: Exec>(
        &mut self,
        exec: &mut Execution<'_, X>,
        mut from: u64,
        mut bound: u64,
        mut cd: Option<crate::md::CdPort<'_, '_, false>>,
    ) -> u64 {
        let _driver_scope =
            crate::profile::Hooks::scope(exec.exec.hooks(), crate::profile::Stage::XDriver);

        // Chip mutation generations survive re-entry. Observer/table/policy
        // changes start a new epoch; restore invalidates the owning leaves.
        if !E::SLICES_TIME {
            self.x.begin_serial(exec);
        }
        // A private empty interval survives passive tails. Any real M entry
        // invalidates it; public cuts, restore and policy changes start cold.
        let mut m_empty_until = from;
        #[cfg(feature = "serial-measurement")]
        let mut owner_stop = NEVER;
        while from < bound.min(exec.target) {
            #[cfg(feature = "x32-bench")]
            if X::STRUCTURAL {
                self.census_cell_records(exec);
                for (name, active) in self.md.cell_admission_states() {
                    exec.structural(crate::structural::Record::Count(name, u64::from(active)));
                }
                exec.structural(crate::structural::Record::Count("cell.md-state.samples", 1));
            }
            let external_irq = self.irq_edges.contains(&Some(from));
            #[cfg(feature = "serial-measurement")]
            let due_x = (GRID && self.x.receiver.deadline() == from) || owner_stop == from;
            #[cfg(feature = "serial-measurement")]
            if owner_stop <= from {
                owner_stop = NEVER;
            }
            if GRID {
                self.deliver_inputs::<E, _>(exec, from);
            }
            if exec.device_stop.is_some_and(|stop| stop.at.edge <= from) {
                return from;
            }
            #[cfg(feature = "x32-bench")]
            if X::STRUCTURAL {
                let (until, cause) = [
                    (exec.target, "target"),
                    (self.x.receiver.deadline(), "receiver"),
                    (self.x.receiver.pwm_deadline(), "pwm"),
                    (self.x.receiver.raster_edge(from), "raster"),
                    (self.x.fifo.deadline().unwrap_or(NEVER), "fifo"),
                    (next_irq(self.irq_edges), "submitted"),
                    (self.md.census_reset_deadline(), "host-reset"),
                    (
                        if self.corrected_wdt && !self.map.button {
                            self.x.pair.md_reset_deadline(exec)
                        } else {
                            NEVER
                        },
                        "watchdog",
                    ),
                ]
                .into_iter()
                .min_by_key(|&(at, _)| at)
                .unwrap();
                exec.structural(crate::structural::Record::LeadHorizon(from, until, cause));
                exec.structural(crate::structural::Record::LeadOwner(if GRID {
                    self.x.receiver.sh_owners()
                } else {
                    [self.map.irq.fm; 2]
                }));
            }
            if !E::SLICES_TIME
                && !PEER
                && let Some(end) = self.owner_window(
                    exec,
                    from,
                    #[cfg(feature = "serial-measurement")]
                    due_x,
                    #[cfg(feature = "serial-measurement")]
                    &mut owner_stop,
                )
            {
                m_empty_until = 0;
                from = end;
                continue;
            }
            let prefix_hooks = exec.exec.hooks();
            let prefix_scope =
                crate::profile::calendar_sample(prefix_hooks, crate::profile::Stage::XPrefix, from);
            let cached_empty = m_empty_until > from;
            let (m_local_floor, m_stable) = if E::SLICES_TIME {
                (from, false)
            } else if cached_empty {
                #[cfg(any(debug_assertions, feature = "calendar-verify"))]
                assert_eq!(
                    m_empty_until,
                    self.md.adapter_outward_floor(exec, from),
                    "M empty floor invalidated before use at {from}"
                );
                (m_empty_until, true)
            } else {
                self.md.adapter_outward_prefix(exec, from)
            };
            // Master WDT can drive the MD reset receiver in the equality group.
            let reset_deadline = if self.corrected_wdt && !self.map.button {
                self.x.pair.md_reset_deadline(exec)
            } else {
                NEVER
            };
            let m_floor = m_local_floor.min(reset_deadline);
            #[cfg(feature = "x32-bench")]
            if X::STRUCTURAL {
                exec.structural(crate::structural::Record::Count(
                    "md.outward_floor_cache_hits",
                    u64::from(cached_empty),
                ));
            }
            let (local_peer, x_floor) = if PEER {
                let next = if X::OBSERVED {
                    self.x.pair.cooperative_frontier(from)
                } else {
                    self.x.pair.board_frontier(from)
                };
                (next, next)
            } else if m_floor > from {
                self.x.pair.certified_frontiers(exec, from)
            } else {
                let local = self.x.pair.frontier_counted(exec);
                (local, local)
            };
            // No M action can invalidate X's private prefix before this bound.
            let peer = if m_floor > from {
                x_floor.min(m_floor)
            } else {
                local_peer
            };
            let cart = self.cart_edge(from, exec);
            #[cfg(feature = "serial-measurement")]
            measure_x_floor!(
                self,
                exec,
                from,
                from,
                m_floor > from && !X::OBSERVED && !X::STEPPED && !exec.exact(),
                cart
            );
            #[cfg(test)]
            exec.path_hit(SchedulerPath::X32AdapterWindow);
            let effect = self.comm_cycle.pending_effect().unwrap_or(NEVER);
            let irq = next_irq(self.irq_edges);
            let irq = if PEER {
                irq.min(self.x.pair.turns.vres_due.unwrap_or(NEVER))
            } else {
                irq
            };
            let pwm = self.x.pwm.deadline();
            let first_word = super::map::first_beat(self.pair_comm_cycle, from);
            let drain = self.x.video.drain_edge();
            let fm = self.map.irq.fm;
            #[cfg(feature = "x32-bench")]
            if X::STRUCTURAL {
                for (record, sh) in [(&*self.comm_cycle, false), (&*self.pair_comm_cycle, true)] {
                    let req = record.req();
                    if record.phase() == RecordPhase::Granted
                        && record.timing().end.is_none()
                        && super::video::selects(req.addr, sh)
                        && self.x.receiver.gain(req).is_some()
                    {
                        exec.structural(crate::structural::Record::VideoGainHold {
                            master: req.master,
                            seq: req.seq,
                        });
                    }
                }
            }
            // A first longword beat precedes the display swap in advance.
            let first_lanes = if X::OBSERVED
                && X::Obs::ENABLED
                && (X::Obs::MARS_ORIGINS && X::Obs::PHYSICAL_EVIDENCE || X::Obs::MARS_TRANSFERS)
            {
                exec.observe(|obs| {
                    let req = *self.pair_comm_cycle.req();
                    if !super::video::long_vdp(&req)
                        || !(obs.wants_physical_evidence() || obs.wants_mars_transfers())
                    {
                        return None;
                    }
                    let beat = super::map::word_beat(req, false);
                    let owner = if GRID {
                        self.x.receiver.fm(&beat)
                    } else {
                        self.map.irq.fm
                    };
                    self.x.video.debug_lanes(&beat, owner)
                })
                .flatten()
            } else {
                None
            };
            // The first word strobe precedes fill completion on a tie.
            let mut committed_fill = None;
            let service = super::devices::advance_with_fills::<GRID, true, _>(
                &mut super::devices::State {
                    video: &mut self.x.video,
                    pwm: &mut self.x.pwm,
                    fifo: &mut self.x.fifo,
                    receiver: &mut self.x.receiver,
                },
                self.map,
                self.pair_comm_cycle,
                from,
                exec.exact(),
                |video, receiver| {
                    let md_ready =
                        Self::md_video_ready(self.md, video, self.comm_cycle, fm, receiver, from);
                    let video_ready = (md_ready == from).then(|| {
                        let req = *self.comm_cycle.req();
                        if req.master == super::MasterSlot::Z80 as u8 {
                            let (nominal, _) =
                                self.md.cd_timing(&req, self.comm_cycle.timing().grant);
                            let effect = from + 1;
                            let shift = effect - nominal.effect.unwrap();
                            let end = nominal.end.unwrap() + shift;
                            let sample = SampleAt::At(end - u64::from(top_time::Z80_TICKS));
                            assert!(self.comm_cycle.resolve_open(effect, end, sample));
                            (req, from, self.comm_cycle.timing())
                        } else {
                            Self::resolve_video(self.comm_cycle, from)
                        }
                    });
                    (md_ready, video_ready)
                },
                |event| {
                    if super::pair::transfers(exec) {
                        committed_fill = Some(event);
                    }
                },
            );
            #[cfg(feature = "x32-bench")]
            if let Some((req, _, timing)) = service.md.1 {
                cell_cycle(exec, &req, timing, false, req.addr, false);
            }
            #[cfg(feature = "x32-bench")]
            if let Some((req, end)) = service.resolved {
                let timing = Timing {
                    end: Some(end),
                    ..self.pair_comm_cycle.timing()
                };
                cell_cycle(
                    exec,
                    &req,
                    timing,
                    false,
                    req.addr,
                    self.x.receiver.fm(&req),
                );
            }
            let (md_ready, video_ready) = service.md;
            #[cfg(feature = "x32-bench")]
            if X::STRUCTURAL {
                use crate::structural::{BoundaryEvent, Record};
                count_video_retry(exec, self.pair_comm_cycle, service.ready, from);
                count_video_retry(exec, self.comm_cycle, service.md.0, from);
                if service.latch == from {
                    exec.structural(Record::Boundary(
                        BoundaryEvent::RasterEdge,
                        "md-vdp",
                        "line-latch",
                        1,
                    ));
                }
                if service.switch == from {
                    exec.structural(Record::Boundary(
                        BoundaryEvent::RasterEdge,
                        "md-vdp",
                        "page-select",
                        1,
                    ));
                }
            }
            let sh_ready = service.ready;
            let fill = service.fill;
            if let Some(first) = service.first {
                if let Some(lanes) = first_lanes {
                    if (first.req.master >= 5 || first.req.kind.is_write())
                        && super::pair::transfers(exec)
                    {
                        self.x.pair.video_transfer(
                            exec,
                            &first.req,
                            from,
                            first.effect.data,
                            lanes,
                            &self.x.video,
                        );
                    }
                    super::pair::origin(exec, first.req.master, || {
                        video_origin(&first.req, from, first.effect.data, lanes)
                    });
                }
                self.publish_device_effect(
                    exec,
                    &first.req,
                    from,
                    first.effect,
                    first.strict_access,
                );
            }
            if let Some(event) = committed_fill {
                exec.observe(|obs| obs.mars_fill(event));
            }
            if let Some((req, end)) = service.resolved {
                self.x.pair.ready_cart(req, from, end, exec);
            }
            let latch = service.latch;
            let switch = service.switch;
            let blank_exchange = service.blank_exchange;
            if X::OBSERVED
                && (blank_exchange || switch == from)
                && (self.x.video.buffered() || self.x.video.fill_pending())
            {
                exec.event(
                    super::MasterSlot::MasterSh2 as u8,
                    &top_bus::Event::Adapter {
                        observation: top_bus::AdapterObservation::VdpTiming,
                        addr: 0x2000_410a,
                        at: from,
                        strict: false,
                    },
                );
            }
            let request = self.x.fifo.deadline().unwrap_or(NEVER);
            if request == from {
                let level = self.x.fifo.sample(from);
                self.drive_dreq(exec, top_bus::DreqChannel::Dreq0, level, from);
            }
            let raster = if exec.exact() {
                self.x.video.raster_edge(from)
            } else {
                self.x.video.calendar_raster_edge(from)
            };
            let grid = if GRID {
                self.x.receiver.deadline()
            } else {
                NEVER
            };
            let receiver = if GRID {
                grid.min(self.x.receiver.pwm_deadline())
                    .min(self.x.receiver.raster_edge(from))
            } else {
                NEVER
            };
            let edge = peer
                .min(receiver)
                .min(raster)
                .min(effect)
                .min(cart)
                .min(irq)
                .min(request)
                .min(pwm)
                .min(first_word)
                .min(switch)
                .min(fill)
                .min(latch)
                .min(drain)
                .min(sh_ready)
                .min(md_ready);
            #[cfg(feature = "x32-bench")]
            let mut logged_causes = 0u64;
            #[cfg(feature = "x32-bench")]
            if X::STRUCTURAL {
                use crate::structural::Record;
                exec.structural(Record::PeerBoardDeadlines {
                    grid,
                    device: [
                        receiver, raster, effect, cart, irq, request, pwm, first_word, switch,
                        fill, latch, drain, sh_ready, md_ready,
                    ]
                    .into_iter()
                    .min()
                    .unwrap(),
                });
                let bounds = [
                    ("peer", peer),
                    ("video.raster_edge", raster),
                    ("outer.effect", effect),
                    ("cart", cart),
                    ("outer.irq", irq),
                    ("dreq.deadline", request),
                    ("pwm.deadline", pwm),
                    ("outer.first_word", first_word),
                    ("video.switch_edge", switch),
                    ("video.fill_edge", fill),
                    ("video.latch_edge", latch),
                    ("video.drain_edge", drain),
                    ("driver.video_ready.1", sh_ready),
                    ("driver.video_ready.0", md_ready),
                    ("target", exec.target),
                ];
                for (name, value) in [
                    ("m.outward_floor", m_floor),
                    ("x.outward_floor", x_floor),
                    ("peer.local", local_peer),
                ] {
                    exec.structural(Record::Query(name, [value, 0, 0, 0]));
                }
                exec.structural(Record::Count(
                    "outer.same_edge_fallback",
                    u64::from(edge == from),
                ));
                exec.structural(Record::Count(
                    "outer.certified_windows",
                    u64::from(peer > local_peer && edge > from),
                ));
                exec.structural(Record::Query("map.first_beat", [first_word, 0, 0, 0]));
                exec.structural(Record::OuterStart(
                    from,
                    bounds.iter().any(|(name, value)| {
                        *name != "peer" && *name != "target" && *value == from
                    }),
                ));
                let minimum = edge.min(exec.target);
                for (index, (name, value)) in bounds.into_iter().enumerate() {
                    exec.structural(Record::Query(name, [value, 0, 0, 0]));
                    if value == minimum {
                        logged_causes |= 1 << index;
                        exec.structural(Record::Count(name, 1));
                    }
                }
                exec.structural(Record::Count("outer.entries", 1));
                exec.structural(Record::Count(
                    "outer.unresolved_nonlocal_visits",
                    u64::from(self.unresolved_nonlocal()),
                ));
                exec.structural(Record::Count("outer.peer_due", u64::from(peer == from)));
            }
            drop(prefix_scope);
            let mut limit = if edge == from { from + 1 } else { edge }
                .min(exec.target)
                .min(bound);
            #[cfg(feature = "x32-bench")]
            let offered_limit = limit;
            let irq_before = self.map.irq;
            let sh_irq_write = X::OBSERVED
                .then(|| super::map::sh_effect(self.pair_comm_cycle, from))
                .flatten()
                .filter(|req| req.kind.is_write() && super::map::Encoder::register(req));
            #[cfg(feature = "x32-bench")]
            if X::STRUCTURAL && raster == from {
                exec.structural(crate::structural::Record::Boundary(
                    crate::structural::BoundaryEvent::RasterEdge,
                    "md-vdp",
                    "32x-vdp",
                    1,
                ));
            }
            let raster_irq = (raster == from)
                .then(|| self.x.video.raster_irq(from, &mut self.map.irq))
                .flatten();
            let h_reloaded = irq_before.pending_h_reload() && !self.map.irq.pending_h_reload();
            if let Some(source) = raster_irq {
                if GRID {
                    self.raise_register_source(exec, from, source);
                } else {
                    self.raise_source(exec, from, source);
                }
            }
            let period = self.x.pwm.period_due(from);
            let sampled = period.then(|| self.x.pwm.occupancy());
            let pwm_irq = pwm == from && self.service_pwm(exec, from);
            if irq == from {
                self.raise_sources(exec, from);
            }
            let wd_before = self.corrected_wdt && self.x.pair.master_watchdog();
            let cart_sample = if X::OBSERVED {
                self.x
                    .pair
                    .cart_cycle()
                    .filter(|r| r.pending_effect() == Some(from))
            } else {
                None
            };
            let ready = self.settle_cart(exec, from);
            if PEER {
                // An unrelated MD transaction can complete inside this turn.
                // Only exact device/input deadlines and actual SH meets cap private work.
                self.x.pair.peer_cap = [
                    receiver,
                    raster,
                    irq,
                    request,
                    pwm,
                    first_word,
                    switch,
                    fill,
                    latch,
                    drain,
                    sh_ready,
                    self.pair_comm_cycle.pending_effect().unwrap_or(NEVER),
                    self.x
                        .pair
                        .cart_cycle()
                        .and_then(|r| r.pending_effect())
                        .unwrap_or(NEVER),
                ]
                .into_iter()
                .filter(|&at| at > from)
                .fold(super::input::boundary(from), u64::min);
            }
            let receipt = self.settle_comm_window(exec, from, effect, peer == from, limit, sampled);
            // Settlement at `from` retires an effect or runs the pair. Publish
            // the floor that holds for the window that starts here.
            #[cfg(feature = "serial-measurement")]
            let cart = ready
                .and_then(|(_, _, t)| t.end)
                .unwrap_or_else(|| self.cart_edge(from, exec));
            #[cfg(feature = "serial-measurement")]
            if edge == from {
                measure_x_floor!(self, exec, from, from.saturating_add(1), cart);
            }
            #[cfg(feature = "serial-measurement")]
            let occupied = ready
                .and_then(|(_, _, t)| t.end)
                .or_else(|| self.cart_end());
            let watchdog = self.watchdog_reset(exec, from, wd_before);
            if watchdog != wd_before {
                m_empty_until = 0;
            }
            #[cfg(feature = "x32-bench")]
            if X::STRUCTURAL {
                exec.structural(crate::structural::Record::Count(
                    "md.peer_ready_receipts",
                    u64::from(ready.is_some()) + u64::from(video_ready.is_some()),
                ));
                exec.structural(crate::structural::Record::Count(
                    "md.peer_effect_receipts",
                    u64::from(receipt.is_some()),
                ));
            }
            let mut window = self
                .x
                .serial_window(self.map, self.overlay, self.main_service);
            window.watchdog = watchdog;
            window.command_sample = (from, irq_before.command());
            window.ready = ready;
            window.video_ready = video_ready;
            window.effect = receipt;
            let mut cursor = from;
            loop {
                #[cfg(feature = "serial-measurement")]
                exec.measure(cursor, Mark::Entry { x: false });
                #[cfg(feature = "x32-bench")]
                let structural_start = cursor;
                exec.fault_window(cursor, limit, |exec, start| {
                    let _md_scope = crate::profile::Hooks::scope(
                        exec.exec.hooks(),
                        crate::profile::Stage::Scheduler,
                    );
                    if E::SLICES_TIME {
                        cursor = self.md.run_32xcd::<_, false, PRO>(
                            exec,
                            start,
                            &mut window,
                            cd.as_mut().unwrap(),
                            self.x.pair.cartridge_slot,
                        );
                        return;
                    }
                    // Recheck after the equality group: receipts and pin drives
                    // invalidate an empty M certificate before it is consumed.
                    let (floor, stable) = if m_empty_until > start {
                        #[cfg(any(debug_assertions, feature = "calendar-verify"))]
                        assert_eq!(
                            m_empty_until,
                            self.md.adapter_outward_floor(exec, start),
                            "M empty floor changed in equality group at {start}"
                        );
                        (m_empty_until, true)
                    } else if start == from && edge > from && watchdog == wd_before {
                        (m_local_floor, m_stable)
                    } else {
                        self.md.adapter_outward_prefix(exec, start)
                    };
                    let empty = !window.watchdog
                        && window.ready.is_none()
                        && window.video_ready.is_none()
                        && window.grant.is_none()
                        && window.effect.is_none()
                        && floor >= limit;
                    if empty {
                        m_empty_until = if stable { floor } else { 0 };
                        self.md.skip_empty_adapter::<_, PRO>(exec, limit);
                        cursor = limit;
                        #[cfg(feature = "x32-bench")]
                        if X::STRUCTURAL {
                            exec.structural(crate::structural::Record::Count(
                                "md.certified_empty_entries",
                                1,
                            ));
                        }
                    } else {
                        m_empty_until = 0;
                        cursor = self
                            .md
                            .run_adapter::<_, false, PRO>(exec, start, &mut window);
                    }
                });
                #[cfg(feature = "x32-bench")]
                if X::STRUCTURAL {
                    exec.structural(crate::structural::Record::Window(
                        "md",
                        limit - structural_start,
                        cursor - structural_start,
                    ));
                    exec.structural(crate::structural::Record::Count(
                        "md.posts",
                        u64::from(window.post.is_some()),
                    ));
                    exec.structural(crate::structural::Record::Count(
                        "md.early_returns",
                        u64::from(cursor < limit),
                    ));
                    if let Some((_, cart, _)) = window.post {
                        exec.structural(crate::structural::Record::Count(
                            if cart {
                                "md.cart_posts"
                            } else {
                                "md.other_posts"
                            },
                            1,
                        ));
                    }
                }
                if exec.device_stop.is_some_and(|stop| stop.at.edge <= cursor) {
                    return from;
                }
                let is_cart = match WindowPost::take(&mut window, cd.as_mut()) {
                    None => break,
                    Some(WindowPost::Cd(req, address)) => {
                        // Re-enter at the retained cursor to consume the grant.
                        // Then recompute the CD bound with its new effect.
                        cd.as_mut()
                            .unwrap()
                            .grant_serial(self.md, exec, cursor, (req, address));
                        limit = cursor + 1;
                        bound = limit;
                        continue;
                    }
                    Some(WindowPost::X(req, cart, address)) => {
                        window.grant_post(
                            self.md,
                            self.comm_cycle,
                            cursor,
                            exec,
                            (req, cart, address),
                        );
                        cart
                    }
                };
                #[cfg(feature = "x32-bench")]
                if X::STRUCTURAL {
                    logged_causes |= if is_cart {
                        STOP_MD_CART_POST
                    } else {
                        STOP_MD_OTHER_POST
                    };
                }
                if is_cart {
                    limit = cursor + 1;
                    #[cfg(feature = "serial-measurement")]
                    measure_x_floor!(
                        self,
                        exec,
                        cursor,
                        limit,
                        occupied.filter(|&end| end > cursor).unwrap_or(limit)
                    );
                    continue;
                }
                // The granted MD cycle has an X-owned effect from this edge.
                #[cfg(feature = "serial-measurement")]
                measure_x_floor!(self, exec, cursor, cursor.saturating_add(1), cart);
                limit = cursor + 1;
            }
            assert!(window.effect.is_none() && window.grant.is_none());
            let changes = window.changes;
            #[cfg(feature = "x32-bench")]
            if X::STRUCTURAL {
                logged_causes |= u64::from(changes.timing_changed) * STOP_MD_TIMING_CHANGE;
                logged_causes |= u64::from(changes.map_changed.is_some()) * STOP_MD_MAP_CHANGE;
                logged_causes |= u64::from(changes.reset.is_some()) * STOP_MD_RESET;
            }
            window.rephase_serial::<GRID, _>(self.x, self.md, cursor, exec);
            let reset = changes.reset;
            let irq_edge = changes.map_changed.unwrap_or(from);
            let command_written = changes.command_written;
            let fm_written = changes.fm_written;
            let button = window.map.button;
            if X::OBSERVED && self.x.video.buffered() && window.map.irq.fm != irq_before.fm {
                exec.event(
                    super::MasterSlot::MasterSh2 as u8,
                    &top_bus::Event::Adapter {
                        strict: false,
                        at: irq_edge,
                        addr: 0x4000,
                        observation: top_bus::AdapterObservation::VdpTiming,
                    },
                );
            }
            if let Some(req) = sh_irq_write {
                let addr = req.addr & !0x2000_0000;
                let tied = match addr {
                    0x401a => {
                        changes.command_written == Some(from) || changes.command_read == Some(from)
                    }
                    0x4014 => window.map.vres_at == Some(from),
                    0x401c => pwm_irq || external_irq,
                    0x4016 => raster_irq == Some(8) || external_irq,
                    0x4018 => raster_irq == Some(4) || external_irq,
                    0x4000 | 0x4004 if req.size == top_bus::Size::Byte => false,
                    0x4004 | 0x4005 => raster == from,
                    _ => {
                        raster_irq.is_some()
                            || h_reloaded
                            || (raster == from
                                && window.map.irq.hen != irq_before.hen
                                && self.x.video.blank(from).1)
                            || pwm_irq
                            || external_irq
                    }
                };
                if tied {
                    exec.event(
                        req.master,
                        &top_bus::Event::Adapter {
                            strict: true,
                            observation: top_bus::AdapterObservation::IrqLatch,
                            addr: req.addr,
                            at: from,
                        },
                    );
                }
            }
            if let Some(record) = cart_sample {
                self.observe_vres_cart(exec, from, &record);
            }
            // The MD window retires its own cartridge record. Publish the
            // replacement floor at release, before the next reference tick.
            #[cfg(feature = "serial-measurement")]
            if cart == from {
                measure_x_floor!(
                    self,
                    exec,
                    from,
                    from.saturating_add(1),
                    self.cart_edge(from, exec)
                );
            }
            if GRID {
                if let Some((master, fm, at)) = fm_written {
                    self.x.receiver.ownership_write(master, fm, at);
                    #[cfg(feature = "x32-bench")]
                    if X::STRUCTURAL {
                        exec.structural(crate::structural::Record::LeadOwner(
                            self.x.receiver.sh_owners(),
                        ));
                    }
                }
                if command_written.is_some() {
                    self.x.receiver.command(irq_edge, self.map.irq.command());
                }
                if let Some((released, at)) = reset {
                    if E::SLICES_TIME && !released {
                        self.map.irq.reset_sh_irqs();
                    }
                    self.x.receiver.reset(at, released);
                }
                if button && self.map.vres_at == Some(irq_edge) {
                    if PEER {
                        self.x.pair.turns.vres_due = Some(super::input::boundary(irq_edge));
                    } else {
                        self.x.receiver.raise(super::map::Encoder::VRES);
                        self.x
                            .pair
                            .drive_irq(self.x.receiver.levels(), irq_edge)
                            .expect("receiver schedules a future SH edge");
                    }
                }
            }
            if GRID && self.x.receiver.failed() {
                exec.stop_device(
                    irq_edge,
                    crate::md::VDP_FAULT_SOURCE,
                    crate::RenderError::LegacySchedule,
                );
                return from;
            }
            #[cfg(feature = "serial-measurement")]
            if GRID
                && (fm_written.is_some()
                    || command_written.is_some()
                    || reset.is_some()
                    || changes.timing_changed
                    || (button && self.map.vres_at == Some(irq_edge)))
            {
                measure_x_floor!(
                    self,
                    exec,
                    irq_edge,
                    irq_edge.saturating_add(1),
                    self.cart_edge(irq_edge, exec)
                );
            }
            self.accept_sh_post(exec, from);
            if peer != from {
                self.x.pair.run(exec, cursor);
            }
            if E::SLICES_TIME {
                self.reconcile_open_grants();
            }
            if !GRID && self.map.irq != irq_before && !self.overlay.is_empty() {
                self.x
                    .pair
                    .drive_irq(self.map.irq.levels(), irq_edge)
                    .expect("encoder schedules a future SH edge");
            }
            if !GRID
                && let Some((released, at)) = reset
                && !self.overlay.is_empty()
            {
                self.x
                    .pair
                    .drive_reset(released, at)
                    .expect("scheduled reset reaches the SH receiver");
            }
            assert!(
                cursor > from,
                "adapter window stalled at {from} (limit {limit}, edge {edge}, peer {peer}, M {m_floor}, X {x_floor}, target {}, device {:?}, MD {:?}, SH {:?})",
                exec.target,
                exec.device_stop,
                self.comm_cycle,
                self.pair_comm_cycle
            );
            #[cfg(feature = "x32-bench")]
            if X::STRUCTURAL {
                // Record every window; retain 32 deterministic raw examples
                // alongside aggregate span/empty/tie counts, without huge traces.
                let sample = u8::try_from(from & 31).unwrap();
                exec.structural(crate::structural::Record::InstanceQuery(
                    "certificate.window",
                    sample,
                    [from, m_floor, x_floor, cursor],
                ));
                exec.structural(crate::structural::Record::InstanceQuery(
                    "certificate.stop",
                    sample,
                    [from, offered_limit, logged_causes, cursor],
                ));
                exec.structural(crate::structural::Record::OuterEnd(
                    self.map.irq != irq_before || reset.is_some(),
                ));
            }
            #[cfg(feature = "x32-bench")]
            self.census_cell_records(exec);
            from = cursor;
        }
        from
    }
}

impl XIsland {
    pub(crate) fn begin_serial<X: Exec>(&mut self, exec: &Execution<'_, X>) {
        if self.pair.enter_calendar(exec) {
            self.video.invalidate_calendar();
        }
    }
    pub(crate) fn serial_window<'a>(
        &self,
        map: &'a mut super::map::Map,
        overlay: &'a [u8],
        service: super::cooperative::MainService,
    ) -> crate::md::AdapterWindow<'a> {
        crate::md::AdapterWindow::new(map, overlay, self.pair.comm, service, None)
    }
}

impl crate::md::AdapterWindow<'_, false> {
    pub(crate) fn rephase_serial<const GRID: bool, X: Exec>(
        &self,
        x: &mut XIsland,
        md: &crate::md::MdMachine,
        cursor: u64,
        exec: &Execution<'_, X>,
    ) {
        #[cfg(not(feature = "x32-bench"))]
        let _ = exec;
        if self.changes.timing_changed {
            #[cfg(feature = "x32-bench")]
            if X::STRUCTURAL {
                exec.structural(crate::structural::Record::Count("md.timing_changes", 1));
            }
            let (at, phase) = md.adapter_raster();
            let before = if GRID {
                x.receiver.phase()
            } else {
                x.video.raster_phase()
            };
            let next = before.rephase(at, phase, x.video.lines());
            #[cfg(feature = "x32-bench")]
            if X::STRUCTURAL && before.origin_changed(next) {
                exec.structural(crate::structural::Record::RasterRephase);
            }
            if GRID {
                x.receiver.phase_write(
                    self.changes.map_changed.unwrap_or(cursor.saturating_sub(1)),
                    next,
                );
            } else {
                x.video.capture_until(cursor);
                x.video.adopt_phase(next);
            }
        }
    }

    /// Grant exactly the posted X request. A cart cycle stays open on the
    /// MD bus. Only COMM and video need a separate X effect record.
    pub(crate) fn grant_post<X: Exec>(
        &mut self,
        md: &crate::md::MdMachine,
        record: &mut Transaction,
        at: u64,
        exec: &mut Execution<'_, X>,
        (req, cart, address): (CycleReq, bool, u32),
    ) {
        #[cfg(not(any(test, feature = "x32-bench")))]
        let _ = exec;
        #[cfg(feature = "x32-bench")]
        cell_cycle(exec, &req, open_cart(req, at), cart, address, false);
        let timing = if cart {
            #[cfg(test)]
            exec.path_hit(SchedulerPath::X32LiveCartGrant);
            open_cart(req, at)
        } else {
            #[cfg(test)]
            exec.path_hit(SchedulerPath::X32CommMdGrant);
            if req.master == super::MasterSlot::M68000 as u8 {
                grant_md_comm(record, req, at)
            } else {
                let (timing, charged) = if super::video::selects(address, false) {
                    let (_, charged) = md.cd_timing(&req, at);
                    (open_cart(req, at), charged)
                } else {
                    md.cd_timing(&req, at)
                };
                *record = Transaction::posted(req);
                let target = super::video::storage(address, false)
                    .unwrap_or(crate::Storage::X32AdapterControl);
                assert!(record.grant(target as u16, timing, charged));
                timing
            }
        };
        #[cfg(feature = "x32-bench")]
        if !cart {
            cell_cycle(exec, &req, timing, false, address, false);
        }
        self.grant = Some((req, timing));
        #[cfg(feature = "x32-bench")]
        {
            count_open_grant(exec, &req, timing, address);
            if !cart && X::STRUCTURAL {
                exec.structural(crate::structural::Record::Count(
                    "md.peer_grant_receipts",
                    1,
                ));
            }
        }
    }
}

fn grant_md_comm(record: &mut Transaction, req: CycleReq, grant: u64) -> Timing {
    let clocks = super::video::md_clocks(&req);
    let end = grant.saturating_add(u64::from(clocks) * u64::from(top_time::M68000_TICKS));
    let timing = Timing {
        grant,
        effect: Some(end),
        end: Some(end),
        sample: SampleAt::None,
    };
    let timing = if super::video::selects(req.addr, false) {
        open_cart(req, grant)
    } else {
        timing
    };
    assert_eq!(record.phase(), RecordPhase::Idle);
    *record = Transaction::posted(req);
    assert!(record.grant(
        if super::md_stream_port(&req) || super::map::ren_read(&req) {
            super::video::storage(req.addr, false).unwrap_or(crate::Storage::X32AdapterControl)
        } else {
            crate::Storage::X32Comm
        } as u16,
        timing,
        clocks
    ));
    timing
}

fn open_cart(req: CycleReq, grant: u64) -> Timing {
    Timing {
        grant,
        sample: if req.master == crate::MasterSlot::Z80 as u8 {
            SampleAt::Open
        } else {
            SampleAt::None
        },
        effect: None,
        end: None,
    }
}

#[cfg(test)]
fn split_cart_test_system() -> crate::System<crate::S32x> {
    use crate::{Board, MdOptions, S32xFirmware, cartridge::Image};
    use alloc::boxed::Box;
    let mut rom = alloc::vec![0; 0x400];
    rom[..8].copy_from_slice(&[0, 0xff, 0xff, 0xf0, 0, 0, 2, 0]);
    rom[0x200..0x202].copy_from_slice(&[0x60, 0xfe]);
    let mut master = Box::new([0; 2048]);
    let mut slave = Box::new([0; 1024]);
    master[..20].copy_from_slice(&[
        0, 0, 0, 8, 0x06, 0x03, 0xf0, 0, 0xd1, 0x01, 0x60, 0x12, 0xaf, 0xfe, 0, 9, 0x22, 0, 0, 0,
    ]);
    slave[..12].copy_from_slice(&[0, 0, 0, 8, 0x06, 0x03, 0xf0, 0, 0xaf, 0xfe, 0, 9]);
    let mut system = crate::System::<crate::S32x>::load_cartridge(
        Board::EARLY_NTSC,
        Image::from_raw(rom.into()),
        Box::default(),
        MdOptions::default(),
        S32xFirmware {
            overlay: Box::new([0; 256]),
            master,
            slave,
        },
        core::num::NonZeroU64::MIN,
    )
    .unwrap();
    let m = &mut system.machine.sys;
    m.slot.island.pair.deliver_reset(true, 0).unwrap();
    m.slot.link.map.released = true;
    system
}

#[cfg(test)]
fn first_cart_strobe(
    system: &mut crate::System<crate::S32x>,
    exec: &mut crate::Inspect<crate::exec::Silent>,
) -> u64 {
    let mut slot = system.slot();
    for at in (7..2100).step_by(7) {
        let target = crate::Time::md(at);
        assert_eq!(
            system.run_until(exec, target, &mut slot),
            crate::RunOutcome::Reached(target)
        );
        if let Some(first) = system
            .machine
            .sys
            .slot
            .island
            .cart_read
            .and_then(|read| read.early)
        {
            assert!(first >= at);
            return first;
        }
    }
    panic!("SH did not admit its first cartridge word");
}

#[test]
fn exact_pcb_rv_rise_between_words_only_stalls_the_second_word() {
    // Single-source F, crates/top-cart/src/x32cd/ram_cart.rs and the reference 868 PCB finding.
    use crate::x32::map::CartridgeSlot;
    use crate::x32cd::ram_cart::{PcbCapacity, PcbConfig, PcbRamCart, PcbSlot};
    use crate::{Inspect, RunOutcome, TableKind, Time};
    let mut system = split_cart_test_system();
    let m = &mut system.machine.sys;
    m.slot.island.pair.cartridge_slot = CartridgeSlot::PagedRam;
    let pcb = PcbRamCart::new(
        PcbConfig {
            capacity: PcbCapacity::Mib4,
            slot: PcbSlot::FIRST,
            write_protected: false,
        },
        &[0x12, 0x34, 0x56, 0x78],
    );
    m.md.mount_pcb_ram_cart(pcb);

    let mut exact = Inspect::trace(crate::exec::Silent, TableKind::Exact);
    let first = first_cart_strobe(&mut system, &mut exact);
    let mut slot = system.slot();
    system.machine.sys.slot.link.map.rv = true;
    let held = Time::md(first + 400);
    assert_eq!(
        system.run_until(&mut exact, held, &mut slot),
        RunOutcome::Reached(held)
    );
    let m = &mut system.machine.sys;
    assert_eq!(m.slot.island.cart_read.unwrap().high, Some(0x1234));
    assert!(
        m.slot
            .island
            .pair
            .cart_cycle()
            .unwrap()
            .timing()
            .end
            .is_none()
    );
    let ram = &mut m.md.pcb_ram_cart_mut().unwrap().sram;
    assert!(ram.set16(0, 0xabcd));
    assert!(ram.set16(2, 0x9abc));
    m.slot.link.map.rv = false;
    let released = Time::md(first + 1000);
    assert_eq!(
        system.run_until(&mut exact, released, &mut slot),
        RunOutcome::Reached(released)
    );
    assert_eq!(system.inspect_32x().sh[0].regs.r[0], 0x1234_9abc);
}

#[test]
fn exact_pro_latches_the_invalid_word_before_rv_falls() {
    // Tower's reference 868 invalid word policy, crates/top-cart/src/x32cd/ram_cart.rs.
    use crate::x32::map::CartridgeSlot;
    use crate::{Inspect, RunOutcome, TableKind, Time};
    let mut system = split_cart_test_system();
    let m = &mut system.machine.sys;
    m.slot.island.pair.cartridge_slot = CartridgeSlot::Pro;
    let mut cart =
        crate::x32::pro::Cart::new(crate::ProMount::default(), None, &[], false).unwrap();
    assert!(cart.ram.set16(2, 0x1234));
    m.md.mount_pro(cart);
    m.slot.link.map.rv = true;
    let mut exact = Inspect::trace(crate::exec::Silent, TableKind::Exact);
    let first = first_cart_strobe(&mut system, &mut exact);
    let m = &mut system.machine.sys;
    let grant = m.slot.island.pair.cart_cycle().unwrap().timing().grant;
    let tick = u64::from(top_time::SH2_TICKS);
    assert_eq!(first, super::cart_ready_edge(grant, tick) + 2 * tick);
    m.slot.link.map.rv = false;
    let end = Time::md(first + 1000);
    let mut slot = system.slot();
    assert_eq!(
        system.run_until(&mut exact, end, &mut slot),
        RunOutcome::Reached(end)
    );
    assert_eq!(system.inspect_32x().sh[0].regs.r[0], 0xffff_1234);
}

#[test]
fn pro_cartridge_addresses_never_name_the_native_placeholder() {
    use crate::x32::map::CartridgeSlot;
    use top_bus::observe::{MdCartByte as Byte, mars};
    let cartridge = [(3, 0x0200_0200), (4, 0x2200_0200), (0, 0x200)];
    let mut system = split_cart_test_system();
    for (master, address) in cartridge {
        assert!(matches!(
            system.debug_symbol_byte(master, address),
            Some(Byte::Program { offset: 0x200, .. })
        ));
    }
    let m = &mut system.machine.sys;
    m.slot.island.pair.cartridge_slot = CartridgeSlot::Pro;
    let cart = crate::x32::pro::Cart::new(crate::ProMount::default(), None, &[], false);
    m.md.mount_pro(cart.unwrap());
    for (master, address) in cartridge {
        assert_eq!(system.debug_symbol_byte(master, address), None);
    }
    // The storage of the console and the adapter keeps its names.
    for (master, address, byte) in [
        (3, 0x0600_0000, Byte::Storage(mars::SDRAM, 0)),
        (4, 8, Byte::Storage(mars::BOOT[1], 8)),
        (0, 0xff_0010, Byte::Storage(mars::WORK, 0x10)),
    ] {
        assert_eq!(system.debug_symbol_byte(master, address), Some(byte));
    }
}
