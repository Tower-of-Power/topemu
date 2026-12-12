// SPDX-License-Identifier: MPL-2.0
//! Scheduler.
//!
//! # Ordering argument
//!
//! Each master has one frontier: the effective time of its next non-private
//! action (fast mode), or of its next action of any kind (exact mode). An
//! action on resource R at time t is legal when every other master that can
//! touch R has frontier ≥ t. Ties (frontiers equal under the active timebase)
//! break by a configured master id order. That order is a stand-in for
//! U-0059, not a measurement.
//!
//! The master with the minimum effective time is always legal: every peer
//! frontier is ≥ that minimum. Picking it cannot skip an earlier shared
//! effect. Private actions change no arbiter, line, or device, so fast mode
//! may drain them before the next shared action. Exact mode keeps them as
//! steps on one global resource and logs nothing for them. The shared log
//! (time, master, resource, grant, end, data) is therefore the same in both
//! modes when the private/shared split matches the touch table.
//!
//! Bus grant time is `align(max(request, free_at of each bus the action
//! uses))`. The arbiter answers `(grant, end)`. A DMA lock wins same-time
//! ties on its bus so beats are not split by a lower master id. Refresh and
//! the injected grant error live only in that end calculation.

use crate::arbiter::Arbiter;
use crate::device::LazyEdge;
use crate::ids::*;
use crate::program::{self, Action, Caps, Kind, Program};
use crate::tables::{
    M68K_CLOCK_TICKS, REFRESH_PERIOD_TICKS, REFRESH_STALL_TICKS, SH2_CLOCK_TICKS, Z80_CLOCK_TICKS,
};
use crate::time::{add_clocks_generic, align_const, align_grid, Clock, TimePoint, TimebaseKind};
use std::cmp::Ordering;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mode {
    Fast,
    Exact,
}

impl Mode {
    pub fn name(self) -> &'static str {
        match self {
            Self::Fast => "fast",
            Self::Exact => "exact",
        }
    }

    fn from_u8(v: u8) -> Option<Self> {
        match v {
            0 => Some(Self::Fast),
            1 => Some(Self::Exact),
            _ => None,
        }
    }
}

/// Same-edge winner. Ascending master id is the default stand-in. Descending
/// exists so a test can show the winner moves. Neither is a hardware result.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TieBreak {
    MasterIdAsc,
    MasterIdDesc,
}

impl TieBreak {
    pub fn prefers(self, a: MasterId, b: MasterId) -> bool {
        match self {
            Self::MasterIdAsc => (a as u8) < (b as u8),
            Self::MasterIdDesc => (a as u8) > (b as u8),
        }
    }

    fn from_u8(v: u8) -> Option<Self> {
        match v {
            0 => Some(Self::MasterIdAsc),
            1 => Some(Self::MasterIdDesc),
            _ => None,
        }
    }

    fn to_u8(self) -> u8 {
        match self {
            Self::MasterIdAsc => 0,
            Self::MasterIdDesc => 1,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Perturb {
    pub bus: BusId,
    /// 0-based grant index on that bus.
    pub nth: u64,
    /// Added to the grant's end, in the end timestamp's edge unit.
    pub extra_edges: u64,
}

#[derive(Clone, Debug)]
pub struct MasterInit {
    pub present: bool,
    pub start_edge: u64,
    pub program: Program,
}

impl MasterInit {
    fn absent() -> Self {
        Self {
            present: false,
            start_edge: 0,
            program: Program::Idle,
        }
    }
}

#[derive(Clone, Debug)]
pub struct Config {
    pub composition: Composition,
    pub timebase: TimebaseKind,
    pub mode: Mode,
    pub tie: TieBreak,
    pub max_shared: u64,
    pub cd_phase_ticks: u64,
    /// Astra rebases once the slack in MD ticks reaches this. `u64::MAX` disables it.
    pub rebase_threshold: u64,
    pub perturb: Option<Perturb>,
    pub masters: [MasterInit; N_MASTER],
    /// Global seed recorded for generated masters. Scripts ignore it.
    pub seed: u64,
}

impl Config {
    pub fn generated(
        composition: Composition,
        timebase: TimebaseKind,
        mode: Mode,
        seed: u64,
        max_shared: u64,
        tie: TieBreak,
    ) -> Self {
        let mut masters = std::array::from_fn(|_| MasterInit::absent());
        let len = max_shared.saturating_mul(8).max(64);
        for id in MasterId::ALL {
            if !composition.master_present(id) {
                continue;
            }
            let program = if id == MasterId::Dma {
                Program::Idle
            } else {
                Program::Generated {
                    seed: program::master_seed(seed, id),
                    len,
                }
            };
            masters[id.ix()] = MasterInit {
                present: true,
                start_edge: 0,
                program,
            };
        }
        Self {
            composition,
            timebase,
            mode,
            tie,
            max_shared,
            cd_phase_ticks: 0,
            rebase_threshold: u64::MAX,
            perturb: None,
            masters,
            seed,
        }
    }

    pub fn with_mode(mut self, mode: Mode) -> Self {
        self.mode = mode;
        self
    }

    pub fn with_tie(mut self, tie: TieBreak) -> Self {
        self.tie = tie;
        self
    }

    pub fn with_start(mut self, id: MasterId, edge: u64) -> Self {
        self.masters[id.ix()].start_edge = edge;
        self.masters[id.ix()].present = true;
        self
    }

    pub fn with_cd_phase(mut self, ticks: u64) -> Self {
        self.cd_phase_ticks = ticks;
        self
    }

    pub fn with_threshold(mut self, threshold: u64) -> Self {
        self.rebase_threshold = threshold;
        self
    }

    pub fn with_perturb(mut self, perturb: Perturb) -> Self {
        self.perturb = Some(perturb);
        self
    }

    pub fn with_script(mut self, id: MasterId, actions: Vec<Action>) -> Self {
        self.masters[id.ix()].present = true;
        self.masters[id.ix()].program = Program::Script(actions);
        self
    }

    pub fn with_max(mut self, max_shared: u64) -> Self {
        self.max_shared = max_shared;
        self
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Event {
    pub time: TimePoint,
    pub master: MasterId,
    pub resource: ResourceId,
    pub grant: TimePoint,
    pub end: TimePoint,
    pub data: u32,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Mismatch {
    pub index: usize,
    pub left: Event,
    pub right: Event,
    pub fields: Vec<&'static str>,
}

pub fn first_mismatch(left: &[Event], right: &[Event]) -> Option<Mismatch> {
    let n = left.len().min(right.len());
    for i in 0..n {
        if left[i] != right[i] {
            return Some(Mismatch {
                index: i,
                left: left[i],
                right: right[i],
                fields: diff_fields(&left[i], &right[i]),
            });
        }
    }
    if left.len() != right.len() {
        let index = n;
        let (l, r) = if left.len() > right.len() {
            (left[index], stub_event())
        } else {
            (stub_event(), right[index])
        };
        return Some(Mismatch {
            index,
            left: l,
            right: r,
            fields: vec!["len"],
        });
    }
    None
}

fn stub_event() -> Event {
    Event {
        time: TimePoint::md(0),
        master: MasterId::M68k,
        resource: ResourceId::Global,
        grant: TimePoint::md(0),
        end: TimePoint::md(0),
        data: 0,
    }
}

fn diff_fields(a: &Event, b: &Event) -> Vec<&'static str> {
    let mut f = Vec::new();
    if a.time != b.time {
        f.push("time");
    }
    if a.master != b.master {
        f.push("master");
    }
    if a.resource != b.resource {
        f.push("resource");
    }
    if a.grant != b.grant {
        f.push("grant");
    }
    if a.end != b.end {
        f.push("end");
    }
    if a.data != b.data {
        f.push("data");
    }
    f
}

pub fn hash_events(events: &[Event]) -> u64 {
    let mut h = 0xcbf2_9ce4_8422_2325u64;
    for e in events {
        h = fnv(h, e.master as u8);
        h = fnv(h, e.resource as u8);
        h = fnv(h, e.time.domain as u8);
        h = fnv_u64(h, e.time.edge);
        h = fnv(h, e.grant.domain as u8);
        h = fnv_u64(h, e.grant.edge);
        h = fnv(h, e.end.domain as u8);
        h = fnv_u64(h, e.end.edge);
        h = fnv_u64(h, e.data as u64);
    }
    h
}

fn fnv(mut h: u64, b: u8) -> u64 {
    h ^= b as u64;
    h.wrapping_mul(0x100_0000_01b3)
}

fn fnv_u64(mut h: u64, v: u64) -> u64 {
    for i in 0..8 {
        h = fnv(h, ((v >> (8 * i)) & 0xff) as u8);
    }
    h
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RunStats {
    pub shared: u64,
    pub bus_actions: u64,
    pub private_actions: u64,
    pub last_md_tick: u64,
    pub hash: u64,
    pub rebases: u64,
    /// Fast-mode shared steps that used the general commit. Exact mode counts
    /// every step here. Done does not count.
    pub general_steps: u64,
}

#[derive(Debug)]
pub enum Error {
    Rule {
        master: MasterId,
        peer: MasterId,
        resource: ResourceId,
    },
    Deadlock,
    Runaway,
    Snap(String),
    GrantWentBackwards,
}

impl std::fmt::Display for Error {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Error::Rule {
                master,
                peer,
                resource,
            } => write!(
                f,
                "frontier rule violated: {master:?} acting on {resource:?} while {peer:?} is behind"
            ),
            Error::Deadlock => write!(f, "scheduler deadlock"),
            Error::Runaway => write!(f, "step cap exceeded"),
            Error::Snap(s) => write!(f, "snapshot: {s}"),
            Error::GrantWentBackwards => write!(f, "grant earlier than request"),
        }
    }
}

impl std::error::Error for Error {}

pub enum Step {
    Logged(Event),
    Silent,
    Done,
}

#[derive(Clone, Debug)]
struct Master {
    /// Effective time of `current`. Equals `plan().grant` when the action
    /// uses a bus, otherwise `now`. Recomputed when the action, `now`, or a
    /// used bus's `free_at` changes. Pick compares these and does not replan.
    frontier: TimePoint,
    /// `can_touch` bits for `current`'s resources, including this master.
    peer_mask: u8,
    uses_bus: bool,
    /// `now` is on this master's phase/quantum grid, so an uncontended grant
    /// is `now` with no division.
    on_grid: bool,
    present: bool,
    halted: bool,
    id: MasterId,
    domain: Domain,
    phase: u64,
    quantum: u64,
    clock_ticks: u64,
    now: TimePoint,
    ip: u64,
    rng: u64,
    current: Action,
    cycle_in_insn: u8,
    insn_len: u8,
    z80_br_next: bool,
    sub_br_next: bool,
    beats_left: u16,
}

#[derive(Clone, Debug)]
struct Lines {
    z80_busreq: bool,
    sub_busreq: bool,
    sh2m_irq: bool,
    sh2s_irq: bool,
}

struct Plan {
    grant: TimePoint,
    end: TimePoint,
    next: TimePoint,
}

pub struct World {
    cfg: Config,
    caps: Caps,
    clock: Clock,
    masters: [Master; N_MASTER],
    arb: [Arbiter; N_BUS],
    lines: Lines,
    vdp: LazyEdge,
    private_actions: u64,
    present_mask: u8,
    /// Masters whose current action is private. Fast drain checks this
    /// instead of walking every master.
    private_hint: u8,
    /// See [`RunStats::general_steps`]. Not part of the snapshot.
    general_steps: u64,
    /// When false, shared steps skip observation and the lazy VDP edge.
    /// Scheduling does not read either unless Astra rebase is enabled, in
    /// which case the VDP tick is still advanced.
    observe: bool,
}

impl World {
    pub fn new(cfg: Config) -> Self {
        let caps = Caps {
            sh2: cfg.composition.has_sh2(),
            cd: cfg.composition.has_cd(),
            dma: true,
        };
        let clock = Clock::new(cfg.timebase, cfg.cd_phase_ticks);
        let mut masters: [Master; N_MASTER] = std::array::from_fn(|i| {
            let id = MasterId::from_ix(i).unwrap();
            let init = &cfg.masters[i];
            let domain = master_domain(id);
            let quantum = master_quantum(id);
            let start = init.start_edge;
            let now = match domain {
                Domain::Md => TimePoint::md(start),
                Domain::Cd => TimePoint::cd(start),
            };
            let rng = match &init.program {
                Program::Generated { seed, .. } => {
                    if *seed == 0 {
                        1
                    } else {
                        *seed
                    }
                }
                _ => 1,
            };
            Master {
                frontier: now,
                peer_mask: 0,
                uses_bus: false,
                on_grid: true,
                present: init.present,
                halted: id == MasterId::Dma,
                id,
                domain,
                phase: start,
                quantum,
                clock_ticks: master_clock_ticks(id),
                now,
                ip: 0,
                rng,
                current: Action::done(),
                cycle_in_insn: 0,
                insn_len: 4,
                z80_br_next: true,
                sub_br_next: true,
                beats_left: 0,
            }
        });
        // DMA shares the 68000 grid so a burst can start on the cycle that armed it.
        if masters[MasterId::M68k.ix()].present {
            let phase = masters[MasterId::M68k.ix()].phase;
            masters[MasterId::Dma.ix()].phase = phase;
        }
        let mut world = Self {
            cfg,
            caps,
            clock,
            masters,
            arb: std::array::from_fn(|_| Arbiter::new()),
            lines: Lines {
                z80_busreq: false,
                sub_busreq: false,
                sh2m_irq: false,
                sh2s_irq: false,
            },
            vdp: LazyEdge::vdp(),
            private_actions: 0,
            present_mask: 0,
            private_hint: 0,
            general_steps: 0,
            observe: true,
        };
        for id in MasterId::ALL {
            if world.masters[id.ix()].present && id != MasterId::Dma {
                world.init_current(id);
            }
        }
        world.recompute_present();
        world
    }

    pub fn rebase_count(&self) -> u64 {
        self.clock.as_tb().rebase_count()
    }

    pub fn dma_inflight(&self) -> bool {
        self.masters[MasterId::Dma.ix()].beats_left > 0 && !self.masters[MasterId::Dma.ix()].halted
    }

    pub fn dma_beats_left(&self) -> u16 {
        self.masters[MasterId::Dma.ix()].beats_left
    }

    pub fn master_ip(&self, id: MasterId) -> u64 {
        self.masters[id.ix()].ip
    }

    pub fn cycle_in_insn(&self, id: MasterId) -> u8 {
        self.masters[id.ix()].cycle_in_insn
    }

    pub fn run(&mut self) -> Result<Vec<Event>, Error> {
        let mut log = Vec::new();
        let cap = self
            .cfg
            .max_shared
            .saturating_mul(64)
            .saturating_add(20_000);
        let mut guard = 0u64;
        while (log.len() as u64) < self.cfg.max_shared {
            guard += 1;
            if guard > cap {
                return Err(Error::Runaway);
            }
            match self.step()? {
                Step::Logged(ev) => log.push(ev),
                Step::Silent => {}
                Step::Done => break,
            }
        }
        Ok(log)
    }

    pub fn run_stats(&mut self) -> Result<RunStats, Error> {
        self.drive(true)
    }

    /// Same schedule as [`Self::run_stats`] with no per-event hash and no
    /// observation. The returned hash is the FNV offset basis.
    pub fn run_bare(&mut self) -> Result<RunStats, Error> {
        let prev = self.observe;
        self.observe = false;
        let result = self.drive(false);
        self.observe = prev;
        result
    }

    fn drive(&mut self, hash_events: bool) -> Result<RunStats, Error> {
        let mut hash = 0xcbf2_9ce4_8422_2325u64;
        let mut shared = 0u64;
        let mut bus_actions = 0u64;
        let mut last_md_tick = 0u64;
        let cap = self
            .cfg
            .max_shared
            .saturating_mul(64)
            .saturating_add(20_000);
        let mut guard = 0u64;
        while shared < self.cfg.max_shared {
            guard += 1;
            if guard > cap {
                return Err(Error::Runaway);
            }
            match self.step()? {
                Step::Logged(ev) => {
                    if hash_events {
                        hash = hash_one(hash, &ev);
                    }
                    if ev.resource == ResourceId::MdBus
                        || ev.resource == ResourceId::SdramBus
                        || ev.resource == ResourceId::WordRam
                    {
                        bus_actions += 1;
                    }
                    last_md_tick = self.clock.md_tick_floor(ev.end).max(last_md_tick);
                    shared += 1;
                }
                Step::Silent => {}
                Step::Done => break,
            }
        }
        Ok(RunStats {
            shared,
            bus_actions,
            private_actions: self.private_actions,
            last_md_tick,
            hash,
            rebases: self.rebase_count(),
            general_steps: self.general_steps,
        })
    }

    pub fn step(&mut self) -> Result<Step, Error> {
        if self.cfg.mode == Mode::Fast {
            self.drain_private();
            if self.fast_gate() {
                if let Some(ev) = self.try_commit_fast()? {
                    return Ok(Step::Logged(ev));
                }
            }
        }
        let step = self.step_slow()?;
        if !matches!(step, Step::Done) {
            self.general_steps += 1;
        }
        Ok(step)
    }

    /// General step. Fast mode has already drained private work.
    #[inline(never)]
    fn step_slow(&mut self) -> Result<Step, Error> {
        let Some(id) = self.pick() else {
            if self.any_pending() {
                return Err(Error::Deadlock);
            }
            return Ok(Step::Done);
        };
        if self.line_blocks(id) && !self.masters[id.ix()].current.is_private() {
            return self.enter_halt(id);
        }
        if self.masters[id.ix()].current.is_private() {
            self.ensure_rule(id)?;
            self.commit_private(id);
            self.maybe_rebase();
            return Ok(Step::Silent);
        }
        self.ensure_rule(id)?;
        let ev = self.commit_shared(id)?;
        self.maybe_rebase();
        Ok(Step::Logged(ev))
    }

    /// Rebase is off and nothing is perturbing grant ends. DMA locks, halts,
    /// and cross-domain grants still take [`Self::step_slow`].
    #[inline(always)]
    fn fast_gate(&self) -> bool {
        self.cfg.perturb.is_none() && self.cfg.rebase_threshold == u64::MAX
    }

    /// Commit the minimum-frontier master when the action is a same-domain
    /// single-bus (or no-bus) step with no line side effects.
    ///
    /// That master is legal without walking peers: every other frontier is
    /// already ≥ this one. Debug builds still run `ensure_rule`.
    #[inline(always)]
    fn try_commit_fast(&mut self) -> Result<Option<Event>, Error> {
        let Some(id) = self.pick() else {
            return Ok(None);
        };
        if self.line_blocks(id) {
            return Ok(None);
        }
        let ix = id.ix();
        let action = self.masters[ix].current;
        if !self.simple_action(id, &action) || !self.fast_waiters_ok(id, &action) {
            return Ok(None);
        }
        #[cfg(debug_assertions)]
        self.ensure_rule(id)?;

        let m = &self.masters[ix];
        let grant = m.frontier;
        let request = m.now;
        if grant.domain != request.domain || grant.edge < request.edge {
            return Err(Error::GrantWentBackwards);
        }
        let domain = m.domain;
        let phase = m.phase;
        let mut end_edge = grant.edge + u64::from(action.clocks) * m.clock_ticks;
        let refresh = if action.bus_md {
            let stretched = stretch_edge(grant.edge, end_edge);
            let hit = stretched != end_edge;
            end_edge = stretched;
            hit
        } else {
            false
        };
        let next_edge = if refresh {
            align_master(id, phase, end_edge)
        } else {
            end_edge
        };
        let end = TimePoint {
            domain,
            edge: end_edge,
        };
        let next = TimePoint {
            domain,
            edge: next_edge,
        };
        #[cfg(debug_assertions)]
        {
            let plan = self.plan_for_check(id);
            assert_eq!(plan.grant, grant, "{id:?}");
            assert_eq!(plan.end, end, "{id:?}");
            assert_eq!(plan.next, next, "{id:?}");
        }
        let data = self.observe_grant(&action, grant);
        let touch_md = action.bus_md;
        let touch_sdram = action.bus_sdram;
        let touch_cd = action.bus_cd;
        if touch_md {
            let arb = &mut self.arb[BusId::Md.ix()];
            arb.free_at = Some(end);
            arb.grants += 1;
        }
        if touch_sdram {
            let arb = &mut self.arb[BusId::Sdram.ix()];
            arb.free_at = Some(end);
            arb.grants += 1;
        }
        if touch_cd {
            let arb = &mut self.arb[BusId::Cd.ix()];
            arb.free_at = Some(end);
            arb.grants += 1;
        }
        if action.busreq_z80 >= 0 || action.busreq_sub >= 0 {
            self.apply_side_effects(&action, end);
        }
        if id == MasterId::Dma {
            self.finish_dma_beat(next);
        } else {
            {
                let m = &mut self.masters[ix];
                m.now = next;
                m.on_grid = true;
            }
            self.roll_no_frontier(id);
            self.set_frontier(id);
        }
        if touch_md || touch_sdram || touch_cd {
            self.bump_simple_waiters(id, end, touch_md, touch_sdram, touch_cd);
        }
        Ok(Some(Event {
            time: request,
            master: id,
            resource: action.primary(),
            grant,
            end,
            data,
        }))
    }

    #[inline(always)]
    fn simple_action(&self, id: MasterId, action: &Action) -> bool {
        if action.is_private()
            || action.arm_dma != 0
            || action.sh2m_irq >= 0
            || action.sh2s_irq >= 0
        {
            return false;
        }
        let n = u8::from(action.bus_md) + u8::from(action.bus_sdram) + u8::from(action.bus_cd);
        if n > 1 {
            return false;
        }
        let m = &self.masters[id.ix()];
        // `on_grid` is not required. The cached frontier is the grant, including
        // the first DMA beat after an arm (that beat is marked off-grid even
        // when the arming end already sits on the 68000 grid).
        if m.now.domain != m.domain || m.frontier.domain != m.domain {
            return false;
        }
        if m.quantum != master_quantum(id) || m.clock_ticks != m.quantum {
            return false;
        }
        if action.bus_cd && m.domain != Domain::Cd {
            return false;
        }
        if (action.bus_md || action.bus_sdram) && m.domain != Domain::Md {
            return false;
        }
        true
    }

    /// Waiters updated by this grant must be single-bus and same-domain, so
    /// the frontier refresh is an integer align. Anything else uses the
    /// general commit, which can cross domains.
    #[inline(always)]
    fn fast_waiters_ok(&self, id: MasterId, action: &Action) -> bool {
        if !action.bus_md && !action.bus_sdram && !action.bus_cd {
            return true;
        }
        let domain = self.masters[id.ix()].domain;
        let mut mask = self.present_mask & !(1 << id.ix());
        while mask != 0 {
            let bit = mask.trailing_zeros() as usize;
            mask &= mask - 1;
            let m = &self.masters[bit];
            if m.halted || m.current.kind == Kind::Done {
                continue;
            }
            let hit = (action.bus_md && m.current.bus_md)
                || (action.bus_sdram && m.current.bus_sdram)
                || (action.bus_cd && m.current.bus_cd);
            if !hit {
                continue;
            }
            let n = u8::from(m.current.bus_md)
                + u8::from(m.current.bus_sdram)
                + u8::from(m.current.bus_cd);
            if n != 1
                || m.domain != domain
                || m.now.domain != domain
                || !m.on_grid
                || m.quantum != master_quantum(MasterId::ALL[bit])
            {
                return false;
            }
        }
        true
    }

    /// `fast_waiters_ok` already proved each hit waiter is one same-domain bus.
    #[inline(always)]
    fn bump_simple_waiters(
        &mut self,
        skip: MasterId,
        end: TimePoint,
        md: bool,
        sdram: bool,
        cd: bool,
    ) {
        let mut mask = self.present_mask & !(1 << skip.ix());
        while mask != 0 {
            let bit = mask.trailing_zeros() as usize;
            mask &= mask - 1;
            let id = MasterId::ALL[bit];
            let apply = {
                let m = &self.masters[bit];
                !m.halted
                    && m.current.kind != Kind::Done
                    && ((md && m.current.bus_md)
                        || (sdram && m.current.bus_sdram)
                        || (cd && m.current.bus_cd))
            };
            if !apply {
                continue;
            }
            let now_edge = self.masters[bit].now.edge;
            let phase = self.masters[bit].phase;
            let domain = self.masters[bit].domain;
            let edge = if end.edge > now_edge {
                align_master(id, phase, end.edge)
            } else {
                now_edge
            };
            let frontier = TimePoint { domain, edge };
            #[cfg(debug_assertions)]
            assert_eq!(frontier, self.frontier_of(id), "waiter {id:?}");
            self.masters[bit].frontier = frontier;
        }
    }

    #[inline(always)]
    fn drain_private(&mut self) {
        if self.private_hint == 0 {
            return;
        }
        let mut mask = self.private_hint;
        while mask != 0 {
            let bit = mask.trailing_zeros() as usize;
            mask &= mask - 1;
            let id = MasterId::ALL[bit];
            if !self.masters[bit].present
                || self.masters[bit].halted
                || !self.masters[bit].current.is_private()
            {
                self.private_hint &= !(1 << bit);
                continue;
            }
            self.drain_master(id);
        }
    }

    /// Drain leading private actions. Uncontended hits advance with one add
    /// and one generator step; the frontier is published once, when the next
    /// action is shared. A bus-using "private" or a perturbed run falls back
    /// to the single-step commit.
    #[inline(never)]
    fn drain_master(&mut self, id: MasterId) {
        if self.cfg.perturb.is_some() {
            let mut guard = 0u32;
            while self.masters[id.ix()].current.is_private() {
                guard += 1;
                assert!(guard < 1_000_000, "private drain runaway");
                self.commit_private(id);
            }
            return;
        }
        let mut ran = false;
        let mut guard = 0u32;
        loop {
            let fast = {
                let action = self.masters[id.ix()].current;
                action.is_private() && !action.bus_md && !action.bus_sdram && !action.bus_cd
            };
            if !fast {
                break;
            }
            guard += 1;
            assert!(guard < 1_000_000, "private drain runaway");
            let next = self.uncontended_next(&self.masters[id.ix()]);
            let m = &mut self.masters[id.ix()];
            m.now = next;
            m.on_grid = true;
            self.private_actions += 1;
            self.roll_no_frontier(id);
            ran = true;
        }
        if ran {
            self.set_frontier(id);
        }
        while self.masters[id.ix()].current.is_private() {
            self.commit_private(id);
        }
    }

    fn any_pending(&self) -> bool {
        self.masters
            .iter()
            .any(|m| m.present && !m.halted && m.current.kind != Kind::Done)
    }

    #[inline(always)]
    fn pick(&self) -> Option<MasterId> {
        let mut best: Option<MasterId> = None;
        for id in MasterId::ALL {
            if !self.runnable(id) {
                continue;
            }
            if self.cfg.mode == Mode::Fast && self.masters[id.ix()].current.is_private() {
                continue;
            }
            best = Some(match best {
                None => id,
                Some(other) => {
                    if self.prefer(id, other) {
                        id
                    } else {
                        other
                    }
                }
            });
        }
        #[cfg(debug_assertions)]
        if let Some(id) = best {
            self.debug_frontier(id);
        }
        best
    }

    #[cfg(debug_assertions)]
    fn debug_frontier(&self, id: MasterId) {
        let m = &self.masters[id.ix()];
        let expect = if m.uses_bus {
            self.plan(id).grant
        } else {
            m.now
        };
        assert_eq!(m.frontier, expect, "stale frontier for {id:?}");
    }

    fn runnable(&self, id: MasterId) -> bool {
        let m = &self.masters[id.ix()];
        m.present && !m.halted && m.current.kind != Kind::Done
    }

    #[inline(always)]
    fn prefer(&self, a: MasterId, b: MasterId) -> bool {
        let ta = self.masters[a.ix()].frontier;
        let tb = self.masters[b.ix()].frontier;
        match self.clock.cmp_points(ta, tb) {
            Ordering::Less => true,
            Ordering::Greater => false,
            Ordering::Equal => {
                let a_locks_b = self.holds_lock_against(a, b);
                let b_locks_a = self.holds_lock_against(b, a);
                if a_locks_b && !b_locks_a {
                    return true;
                }
                if b_locks_a && !a_locks_b {
                    return false;
                }
                self.cfg.tie.prefers(a, b)
            }
        }
    }

    #[inline(always)]
    fn holds_lock_against(&self, holder: MasterId, other: MasterId) -> bool {
        let action = self.masters[other.ix()].current;
        (action.bus_md && self.arb[BusId::Md.ix()].lock == Some(holder))
            || (action.bus_sdram && self.arb[BusId::Sdram.ix()].lock == Some(holder))
            || (action.bus_cd && self.arb[BusId::Cd.ix()].lock == Some(holder))
    }

    fn ensure_rule(&self, id: MasterId) -> Result<(), Error> {
        let ix = id.ix();
        let when = self.masters[ix].frontier;
        let mut mask = if self.cfg.mode == Mode::Exact {
            self.present_mask
        } else {
            self.masters[ix].peer_mask & self.present_mask
        };
        mask &= !(1 << ix);
        while mask != 0 {
            let bit = mask.trailing_zeros() as usize;
            mask &= mask - 1;
            let peer = MasterId::ALL[bit];
            if !self.runnable(peer) {
                continue;
            }
            if self.clock.cmp_points(self.masters[bit].frontier, when) == Ordering::Less {
                return Err(Error::Rule {
                    master: id,
                    peer,
                    resource: self.masters[ix].current.primary(),
                });
            }
        }
        Ok(())
    }

    /// Same-domain single-bus frontier. Cross-domain and multi-bus grants
    /// stay in [`Self::grant_bound`], which is the checked definition.
    #[inline(always)]
    fn frontier_of(&self, id: MasterId) -> TimePoint {
        let m = &self.masters[id.ix()];
        let action = m.current;
        let n = u8::from(action.bus_md) + u8::from(action.bus_sdram) + u8::from(action.bus_cd);
        if n != 1
            || !m.on_grid
            || m.now.domain != m.domain
            || m.quantum != master_quantum(id)
            || m.clock_ticks != m.quantum
        {
            return self.grant_bound_slow(id);
        }
        if action.bus_cd && m.domain != Domain::Cd {
            return self.grant_bound_slow(id);
        }
        if (action.bus_md || action.bus_sdram) && m.domain != Domain::Md {
            return self.grant_bound_slow(id);
        }
        let bus = if action.bus_md {
            BusId::Md
        } else if action.bus_sdram {
            BusId::Sdram
        } else {
            BusId::Cd
        };
        let now_edge = m.now.edge;
        let phase = m.phase;
        let domain = m.domain;
        match self.arb[bus.ix()].free_at {
            Some(t) if t.domain != domain => self.grant_bound_slow(id),
            Some(t) if t.edge > now_edge => TimePoint {
                domain,
                edge: align_master(id, phase, t.edge),
            },
            _ => m.now,
        }
    }

    #[inline(never)]
    fn grant_bound_slow(&self, id: MasterId) -> TimePoint {
        self.grant_bound(id)
    }

    #[inline(always)]
    fn grant_bound(&self, id: MasterId) -> TimePoint {
        let m = &self.masters[id.ix()];
        let mut bound = m.now;
        let mut pushed = false;
        if m.current.bus_md {
            if let Some(free) = self.arb[BusId::Md.ix()].free_at {
                if self.clock.cmp_points(bound, free) == Ordering::Less {
                    bound = free;
                    pushed = true;
                }
            }
        }
        if m.current.bus_sdram {
            if let Some(free) = self.arb[BusId::Sdram.ix()].free_at {
                if self.clock.cmp_points(bound, free) == Ordering::Less {
                    bound = free;
                    pushed = true;
                }
            }
        }
        if m.current.bus_cd {
            if let Some(free) = self.arb[BusId::Cd.ix()].free_at {
                if self.clock.cmp_points(bound, free) == Ordering::Less {
                    bound = free;
                    pushed = true;
                }
            }
        }
        if !pushed && m.on_grid {
            return bound;
        }
        self.clock.align_points(m.phase, m.quantum, m.domain, bound)
    }

    #[cfg(debug_assertions)]
    #[inline(never)]
    fn plan_for_check(&self, id: MasterId) -> Plan {
        self.plan(id)
    }

    #[inline(always)]
    fn plan(&self, id: MasterId) -> Plan {
        let grant = self.grant_bound(id);
        let m = &self.masters[id.ix()];
        let action = m.current;
        let mut end = add_clocks_generic(grant, action.clocks as u64, m.clock_ticks);
        let mut refresh_hit = false;
        if action.bus_md {
            let stretched = stretch_refresh(grant, end);
            refresh_hit = stretched.edge != end.edge;
            end = stretched;
        }
        let mut perturbed = false;
        if let Some(p) = &self.cfg.perturb {
            let uses = match p.bus {
                BusId::Md => action.bus_md,
                BusId::Sdram => action.bus_sdram,
                BusId::Cd => action.bus_cd,
            };
            if uses && self.arb[p.bus.ix()].grants == p.nth {
                end.edge += p.extra_edges;
                perturbed = true;
            }
        }
        let stays = !refresh_hit
            && !perturbed
            && end.domain == m.domain
            && ((m.domain == Domain::Md && m.clock_ticks == m.quantum && m.quantum != 0)
                || (m.domain == Domain::Cd && m.quantum == 1));
        let next = if stays {
            end
        } else {
            self.clock.align_points(m.phase, m.quantum, m.domain, end)
        };
        Plan { grant, end, next }
    }

    #[inline(always)]
    fn uncontended_next(&self, m: &Master) -> TimePoint {
        let grant_edge = if m.on_grid {
            m.now.edge
        } else {
            align_grid(m.phase, m.quantum, m.now.edge)
        };
        let clocks = m.current.clocks as u64;
        let end_edge = match m.domain {
            Domain::Md => grant_edge + clocks * m.clock_ticks,
            Domain::Cd => grant_edge + clocks,
        };
        let stays = (m.domain == Domain::Md && m.on_grid && m.clock_ticks == m.quantum)
            || (m.domain == Domain::Cd && m.quantum == 1);
        let next_edge = if stays {
            end_edge
        } else {
            align_grid(m.phase, m.quantum, end_edge)
        };
        TimePoint {
            domain: m.domain,
            edge: next_edge,
        }
    }

    #[inline(never)]
    fn commit_private(&mut self, id: MasterId) {
        let contending = self.masters[id.ix()].uses_bus || self.cfg.perturb.is_some();
        let next = if contending {
            self.plan(id).next
        } else {
            let next = self.uncontended_next(&self.masters[id.ix()]);
            debug_assert_eq!(next, self.plan(id).next, "{id:?}");
            next
        };
        let m = &mut self.masters[id.ix()];
        m.now = next;
        m.on_grid = true;
        self.private_actions += 1;
        self.roll(id);
    }

    #[inline(never)]
    fn commit_shared(&mut self, id: MasterId) -> Result<Event, Error> {
        let plan = self.plan(id);
        debug_assert_eq!(plan.grant, self.masters[id.ix()].frontier);
        let request = self.masters[id.ix()].now;
        if self.clock.cmp_points(plan.grant, request) == Ordering::Less {
            return Err(Error::GrantWentBackwards);
        }
        let action = self.masters[id.ix()].current;
        let data = self.observe_grant(&action, plan.grant);
        let touch_md = action.bus_md;
        let touch_sdram = action.bus_sdram;
        let touch_cd = action.bus_cd;
        if touch_md {
            let arb = &mut self.arb[BusId::Md.ix()];
            arb.free_at = Some(plan.end);
            arb.grants += 1;
        }
        if touch_sdram {
            let arb = &mut self.arb[BusId::Sdram.ix()];
            arb.free_at = Some(plan.end);
            arb.grants += 1;
        }
        if touch_cd {
            let arb = &mut self.arb[BusId::Cd.ix()];
            arb.free_at = Some(plan.end);
            arb.grants += 1;
        }
        self.apply_side_effects(&action, plan.end);
        if id == MasterId::Dma {
            self.finish_dma_beat(plan.next);
        } else {
            let m = &mut self.masters[id.ix()];
            m.now = plan.next;
            m.on_grid = true;
            self.roll(id);
        }
        self.refresh_waiters(id, touch_md, touch_sdram, touch_cd);
        Ok(Event {
            time: request,
            master: id,
            resource: action.primary(),
            grant: plan.grant,
            end: plan.end,
            data,
        })
    }

    fn finish_dma_beat(&mut self, next: TimePoint) {
        let done = {
            let m = &mut self.masters[MasterId::Dma.ix()];
            m.beats_left = m.beats_left.saturating_sub(1);
            let done = m.beats_left == 0;
            m.now = next;
            m.on_grid = true;
            if done {
                m.halted = true;
                m.current = Action::done();
            } else {
                m.current = Action::dma_beat();
            }
            done
        };
        if done {
            self.arb[BusId::Md.ix()].lock = None;
        }
        self.set_frontier(MasterId::Dma);
    }

    #[inline(never)]
    fn apply_side_effects(&mut self, action: &Action, at: TimePoint) {
        if action.busreq_z80 >= 0 {
            let v = action.busreq_z80 == 1;
            self.lines.z80_busreq = v;
            if !v {
                self.release(MasterId::Z80, at);
            }
        }
        if action.busreq_sub >= 0 {
            let v = action.busreq_sub == 1;
            self.lines.sub_busreq = v;
            if !v {
                self.release(MasterId::Sub, at);
            }
        }
        if action.sh2m_irq >= 0 {
            self.lines.sh2m_irq = action.sh2m_irq == 1;
        }
        if action.sh2s_irq >= 0 {
            self.lines.sh2s_irq = action.sh2s_irq == 1;
        }
        if action.arm_dma > 0 && self.masters[MasterId::Dma.ix()].beats_left == 0 {
            {
                let dma = &mut self.masters[MasterId::Dma.ix()];
                dma.halted = false;
                dma.now = at;
                dma.on_grid = false;
                dma.current = Action::dma_beat();
                dma.beats_left = action.arm_dma;
                dma.present = true;
                self.arb[BusId::Md.ix()].lock = Some(MasterId::Dma);
            }
            self.present_mask |= 1 << MasterId::Dma.ix();
            self.set_frontier(MasterId::Dma);
        }
    }

    fn release(&mut self, id: MasterId, at: TimePoint) {
        let phase = self.masters[id.ix()].phase;
        let quantum = self.masters[id.ix()].quantum;
        let domain = self.masters[id.ix()].domain;
        let now = self.masters[id.ix()].now;
        let halted = self.masters[id.ix()].halted;
        let aligned = self.clock.align_points(phase, quantum, domain, at);
        if halted {
            let move_now = self.clock.cmp_points(now, aligned) == Ordering::Less;
            let m = &mut self.masters[id.ix()];
            m.halted = false;
            if move_now {
                m.now = aligned;
                m.on_grid = true;
            }
        }
        self.set_frontier(id);
    }

    fn line_blocks(&self, id: MasterId) -> bool {
        match id {
            MasterId::Z80 => self.lines.z80_busreq,
            MasterId::Sub => self.lines.sub_busreq,
            _ => false,
        }
    }

    #[inline(never)]
    fn enter_halt(&mut self, id: MasterId) -> Result<Step, Error> {
        let when = self.masters[id.ix()].frontier;
        self.ensure_rule(id)?;
        let resource = match id {
            MasterId::Z80 => ResourceId::Z80Lines,
            MasterId::Sub => ResourceId::SubLines,
            _ => return Err(Error::Deadlock),
        };
        let action = self.masters[id.ix()].current;
        let data = self.observe_grant(&action, when);
        let m = &mut self.masters[id.ix()];
        m.now = when;
        m.on_grid = true;
        m.halted = true;
        m.frontier = when;
        Ok(Step::Logged(Event {
            time: when,
            master: id,
            resource,
            grant: when,
            end: when,
            data,
        }))
    }

    #[inline(always)]
    fn observe_grant(&mut self, action: &Action, grant: TimePoint) -> u32 {
        if !self.observe && self.cfg.rebase_threshold == u64::MAX {
            return 0;
        }
        self.observe_grant_cold(action, grant)
    }

    #[inline(never)]
    fn observe_grant_cold(&mut self, action: &Action, grant: TimePoint) -> u32 {
        let tick = self.clock.md_tick_floor(grant);
        self.vdp.advance_to(tick);
        if !self.observe {
            return 0;
        }
        self.observe(action, tick)
    }

    fn observe(&self, action: &Action, tick: u64) -> u32 {
        let mut d = action.data;
        if LazyEdge::irq_high(tick) {
            d |= 1 << 31;
        }
        if self.lines.z80_busreq {
            d |= 1 << 30;
        }
        if self.lines.sub_busreq {
            d |= 1 << 29;
        }
        if self.lines.sh2m_irq {
            d |= 1 << 28;
        }
        if self.lines.sh2s_irq {
            d |= 1 << 27;
        }
        d ^= action.addr.wrapping_mul(0x0100_0193);
        d
    }

    #[inline(always)]
    fn maybe_rebase(&mut self) {
        if self.cfg.rebase_threshold == u64::MAX {
            return;
        }
        self.maybe_rebase_cold();
    }

    #[inline(never)]
    fn maybe_rebase_cold(&mut self) {
        let (min_md, min_cd) = self.live_min();
        let Some(min_md) = min_md else {
            return;
        };
        let threshold = self.cfg.rebase_threshold;
        self.clock
            .as_tb_mut()
            .maybe_rebase(min_md, min_cd, threshold);
    }

    fn live_min(&self) -> (Option<u64>, Option<u64>) {
        let mut min_md: Option<u64> = None;
        let mut min_cd: Option<u64> = None;
        let mut consider = |t: TimePoint| match t.domain {
            Domain::Md => min_md = Some(min_md.map_or(t.edge, |m| m.min(t.edge))),
            Domain::Cd => min_cd = Some(min_cd.map_or(t.edge, |m| m.min(t.edge))),
        };
        for m in &self.masters {
            if !m.present {
                continue;
            }
            if m.id == MasterId::Dma && m.beats_left == 0 {
                continue;
            }
            if m.current.kind == Kind::Done {
                continue;
            }
            consider(m.now);
        }
        for a in &self.arb {
            if let Some(t) = a.free_at {
                consider(t);
            }
        }
        consider(TimePoint::md(self.vdp.now));
        (min_md, min_cd)
    }

    fn init_current(&mut self, id: MasterId) {
        let ix = id.ix();
        self.masters[ix].ip = 0;
        self.masters[ix].cycle_in_insn = 0;
        let decision = self.decide(id, 0);
        self.apply_decision(id, decision);
        self.set_frontier(id);
    }

    fn roll(&mut self, id: MasterId) {
        self.roll_no_frontier(id);
        self.set_frontier(id);
    }

    fn roll_no_frontier(&mut self, id: MasterId) {
        let ix = id.ix();
        self.masters[ix].ip += 1;
        let ip = self.masters[ix].ip;
        let insn = self.masters[ix].insn_len;
        self.masters[ix].cycle_in_insn = if insn == 4 {
            (ip as u8) & 3
        } else if insn == 0 {
            0
        } else {
            (ip % insn as u64) as u8
        };
        let decision = self.decide(id, ip);
        self.apply_decision(id, decision);
    }

    fn decide(&self, id: MasterId, ip: u64) -> Decision {
        match &self.cfg.masters[id.ix()].program {
            Program::Idle => Decision::Done,
            Program::Script(s) if ip as usize >= s.len() => Decision::Done,
            Program::Script(s) => Decision::Use(s[ip as usize]),
            Program::Generated { len, .. } if ip >= *len => Decision::Done,
            Program::Generated { .. } => Decision::Gen,
        }
    }

    fn apply_decision(&mut self, id: MasterId, decision: Decision) {
        match decision {
            Decision::Done => self.masters[id.ix()].current = Action::done(),
            Decision::Use(a) => self.masters[id.ix()].current = a,
            Decision::Gen => {
                let caps = self.caps;
                let m = &mut self.masters[id.ix()];
                m.current =
                    program::roll(id, &mut m.rng, caps, &mut m.z80_br_next, &mut m.sub_br_next);
            }
        }
    }

    fn recompute_present(&mut self) {
        let mut mask = 0u8;
        for id in MasterId::ALL {
            if self.masters[id.ix()].present {
                mask |= 1 << id.ix();
            }
        }
        self.present_mask = mask;
    }

    #[inline(always)]
    fn set_frontier(&mut self, id: MasterId) {
        let ix = id.ix();
        let action = self.masters[ix].current;
        let uses_bus = action.bus_md || action.bus_sdram || action.bus_cd;
        let peer_mask = action.peer_mask();
        let frontier = if self.runnable(id) && uses_bus {
            self.frontier_of(id)
        } else {
            self.masters[ix].now
        };
        #[cfg(debug_assertions)]
        if self.runnable(id) && uses_bus {
            let slow = self.grant_bound(id);
            assert_eq!(frontier, slow, "frontier {id:?}");
        }
        let private_now = self.masters[ix].present
            && !self.masters[ix].halted
            && self.masters[ix].current.is_private();
        let m = &mut self.masters[ix];
        m.uses_bus = uses_bus;
        m.peer_mask = peer_mask;
        m.frontier = frontier;
        let bit = 1u8 << ix;
        if private_now {
            self.private_hint |= bit;
        } else {
            self.private_hint &= !bit;
        }
    }

    fn refresh_waiters(&mut self, skip: MasterId, md: bool, sdram: bool, cd: bool) {
        if !md && !sdram && !cd {
            return;
        }
        for id in MasterId::ALL {
            if id == skip {
                continue;
            }
            let m = &self.masters[id.ix()];
            if !m.present || m.halted || m.current.kind == Kind::Done {
                continue;
            }
            let hit = (md && m.current.bus_md)
                || (sdram && m.current.bus_sdram)
                || (cd && m.current.bus_cd);
            if hit {
                self.set_frontier(id);
            }
        }
    }
}

enum Decision {
    Done,
    Use(Action),
    Gen,
}

#[inline(always)]
fn edge_on_grid(phase: u64, quantum: u64, edge: u64) -> bool {
    if quantum == 0 || edge < phase {
        return quantum == 0;
    }
    (edge - phase) % quantum == 0
}

#[inline(always)]
fn align_master(id: MasterId, phase: u64, target: u64) -> u64 {
    match id {
        MasterId::M68k | MasterId::Dma => align_const::<M68K_CLOCK_TICKS>(phase, target),
        MasterId::Z80 => align_const::<Z80_CLOCK_TICKS>(phase, target),
        MasterId::Sh2M | MasterId::Sh2S => align_const::<SH2_CLOCK_TICKS>(phase, target),
        MasterId::Sub => align_const::<1>(phase, target),
    }
}

#[inline(always)]
fn stretch_edge(grant: u64, end: u64) -> u64 {
    const PERIOD: u64 = REFRESH_PERIOD_TICKS;
    if PERIOD == 0 || end <= grant {
        return end;
    }
    let buckets = end / PERIOD - grant / PERIOD;
    if buckets == 0 {
        end
    } else {
        end + REFRESH_STALL_TICKS * buckets
    }
}

#[inline(always)]
fn stretch_refresh(grant: TimePoint, end: TimePoint) -> TimePoint {
    if grant.domain != Domain::Md || end.domain != Domain::Md {
        return end;
    }
    TimePoint::md(stretch_edge(grant.edge, end.edge))
}

fn hash_one(mut h: u64, e: &Event) -> u64 {
    h = fnv(h, e.master as u8);
    h = fnv(h, e.resource as u8);
    h = fnv(h, e.time.domain as u8);
    h = fnv_u64(h, e.time.edge);
    h = fnv(h, e.grant.domain as u8);
    h = fnv_u64(h, e.grant.edge);
    h = fnv(h, e.end.domain as u8);
    h = fnv_u64(h, e.end.edge);
    fnv_u64(h, e.data as u64)
}

/// Byte snapshot. The program text lives in [`Config`]; this is the dynamic state.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Snap {
    pub bytes: Vec<u8>,
}

impl World {
    pub fn snap(&self) -> Snap {
        let mut b = Vec::with_capacity(512);
        b.extend_from_slice(b"P1SC");
        push_u32(&mut b, 1);
        b.push(match self.cfg.mode {
            Mode::Fast => 0,
            Mode::Exact => 1,
        });
        b.push(self.cfg.tie.to_u8());
        push_u64(&mut b, self.cfg.cd_phase_ticks);
        let (md_o, cd_o) = self.clock.as_tb().origins();
        push_u64(&mut b, md_o);
        push_u64(&mut b, cd_o);
        push_u64(&mut b, self.clock.as_tb().rebase_count());
        push_u64(&mut b, self.private_actions);
        b.push(self.lines.z80_busreq as u8);
        b.push(self.lines.sub_busreq as u8);
        b.push(self.lines.sh2m_irq as u8);
        b.push(self.lines.sh2s_irq as u8);
        push_u64(&mut b, self.vdp.now);
        push_u64(&mut b, self.vdp.edges);
        for arb in &self.arb {
            match arb.free_at {
                None => b.push(0),
                Some(t) => {
                    b.push(1);
                    b.push(t.domain as u8);
                    push_u64(&mut b, t.edge);
                }
            }
            b.push(arb.lock.map(|m| m as u8 + 1).unwrap_or(0));
            push_u64(&mut b, arb.grants);
        }
        for m in &self.masters {
            b.push(m.present as u8);
            b.push(m.halted as u8);
            b.push(m.domain as u8);
            push_u64(&mut b, m.phase);
            push_u64(&mut b, m.quantum);
            push_u64(&mut b, m.clock_ticks);
            b.push(m.now.domain as u8);
            push_u64(&mut b, m.now.edge);
            push_u64(&mut b, m.ip);
            push_u64(&mut b, m.rng);
            b.push(m.cycle_in_insn);
            b.push(m.insn_len);
            b.push(m.z80_br_next as u8);
            b.push(m.sub_br_next as u8);
            push_u16(&mut b, m.beats_left);
            program::write_action(&mut b, m.current);
        }
        Snap { bytes: b }
    }

    pub fn restore(cfg: &Config, snap: &Snap) -> Result<Self, Error> {
        let mut w = World::new(cfg.clone());
        w.load_snap(snap)?;
        Ok(w)
    }

    fn load_snap(&mut self, snap: &Snap) -> Result<(), Error> {
        let b = &snap.bytes;
        let mut i = 0;
        let take = |i: &mut usize, n: usize| -> Result<&[u8], Error> {
            if *i + n > b.len() {
                return Err(Error::Snap("truncated".into()));
            }
            let s = &b[*i..*i + n];
            *i += n;
            Ok(s)
        };
        let magic = take(&mut i, 4)?;
        if magic != b"P1SC" {
            return Err(Error::Snap("magic".into()));
        }
        let ver = u32::from_le_bytes(take(&mut i, 4)?.try_into().unwrap());
        if ver != 1 {
            return Err(Error::Snap("version".into()));
        }
        let mode = Mode::from_u8(take(&mut i, 1)?[0]).ok_or_else(|| Error::Snap("mode".into()))?;
        let tie =
            TieBreak::from_u8(take(&mut i, 1)?[0]).ok_or_else(|| Error::Snap("tie".into()))?;
        if mode != self.cfg.mode || tie != self.cfg.tie {
            return Err(Error::Snap("config mismatch".into()));
        }
        let cd_phase = u64::from_le_bytes(take(&mut i, 8)?.try_into().unwrap());
        if cd_phase != self.cfg.cd_phase_ticks {
            return Err(Error::Snap("phase mismatch".into()));
        }
        let md_o = u64::from_le_bytes(take(&mut i, 8)?.try_into().unwrap());
        let cd_o = u64::from_le_bytes(take(&mut i, 8)?.try_into().unwrap());
        let rebases = u64::from_le_bytes(take(&mut i, 8)?.try_into().unwrap());
        self.private_actions = u64::from_le_bytes(take(&mut i, 8)?.try_into().unwrap());
        self.lines.z80_busreq = take(&mut i, 1)?[0] != 0;
        self.lines.sub_busreq = take(&mut i, 1)?[0] != 0;
        self.lines.sh2m_irq = take(&mut i, 1)?[0] != 0;
        self.lines.sh2s_irq = take(&mut i, 1)?[0] != 0;
        self.vdp.now = u64::from_le_bytes(take(&mut i, 8)?.try_into().unwrap());
        self.vdp.edges = u64::from_le_bytes(take(&mut i, 8)?.try_into().unwrap());
        for arb in &mut self.arb {
            let tag = take(&mut i, 1)?[0];
            arb.free_at = if tag == 0 {
                None
            } else {
                let domain = Domain::from_u8(take(&mut i, 1)?[0])
                    .ok_or_else(|| Error::Snap("domain".into()))?;
                let edge = u64::from_le_bytes(take(&mut i, 8)?.try_into().unwrap());
                Some(TimePoint { domain, edge })
            };
            let lock = take(&mut i, 1)?[0];
            arb.lock = if lock == 0 {
                None
            } else {
                MasterId::from_ix((lock - 1) as usize)
            };
            arb.grants = u64::from_le_bytes(take(&mut i, 8)?.try_into().unwrap());
        }
        for m in &mut self.masters {
            m.present = take(&mut i, 1)?[0] != 0;
            m.halted = take(&mut i, 1)?[0] != 0;
            m.domain =
                Domain::from_u8(take(&mut i, 1)?[0]).ok_or_else(|| Error::Snap("mdom".into()))?;
            m.phase = u64::from_le_bytes(take(&mut i, 8)?.try_into().unwrap());
            m.quantum = u64::from_le_bytes(take(&mut i, 8)?.try_into().unwrap());
            m.clock_ticks = u64::from_le_bytes(take(&mut i, 8)?.try_into().unwrap());
            let nd =
                Domain::from_u8(take(&mut i, 1)?[0]).ok_or_else(|| Error::Snap("now".into()))?;
            let ne = u64::from_le_bytes(take(&mut i, 8)?.try_into().unwrap());
            m.now = TimePoint {
                domain: nd,
                edge: ne,
            };
            m.ip = u64::from_le_bytes(take(&mut i, 8)?.try_into().unwrap());
            m.rng = u64::from_le_bytes(take(&mut i, 8)?.try_into().unwrap());
            m.cycle_in_insn = take(&mut i, 1)?[0];
            m.insn_len = take(&mut i, 1)?[0];
            m.z80_br_next = take(&mut i, 1)?[0] != 0;
            m.sub_br_next = take(&mut i, 1)?[0] != 0;
            m.beats_left = u16::from_le_bytes(take(&mut i, 2)?.try_into().unwrap());
            let raw = take(&mut i, 26)?;
            m.current = program::read_action(raw).map_err(Error::Snap)?;
        }
        if i != b.len() {
            return Err(Error::Snap("trailing".into()));
        }
        self.clock.as_tb_mut().set_origins(md_o, cd_o);
        // Fable ignores origins. Astra must also restore the rebase counter or a
        // later compare is still correct (origins are what matter) — keep the
        // counter so two snaps compare equal. The trait has no setter; stash it
        // by replaying nothing. The counter is observational. See `force_rebases`.
        self.force_rebases(rebases);
        self.recompute_present();
        self.private_hint = 0;
        self.general_steps = 0;
        for id in MasterId::ALL {
            let on_grid = {
                let m = &self.masters[id.ix()];
                edge_on_grid(m.phase, m.quantum, m.now.edge) && m.now.domain == m.domain
            };
            self.masters[id.ix()].on_grid = on_grid;
            self.set_frontier(id);
        }
        Ok(())
    }

    fn force_rebases(&mut self, n: u64) {
        if let Clock::Astra(c) = &mut self.clock {
            c.set_rebase_count(n);
        }
    }
}

fn push_u32(buf: &mut Vec<u8>, v: u32) {
    buf.extend_from_slice(&v.to_le_bytes());
}
fn push_u64(buf: &mut Vec<u8>, v: u64) {
    buf.extend_from_slice(&v.to_le_bytes());
}
fn push_u16(buf: &mut Vec<u8>, v: u16) {
    buf.extend_from_slice(&v.to_le_bytes());
}
