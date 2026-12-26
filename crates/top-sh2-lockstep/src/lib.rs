// SPDX-License-Identifier: MPL-2.0
//! Lockstep harness: the experimental SH7604 fold (`top-sh7604`) against
//! the independent stage reference (`top-sh2-reference`), ADR-0004 §6.3.
//!
//! Both models run the same generated program against the same synthetic
//! board (fixed per-region bus costs, no peer, no DMA). Their traces are
//! aligned at the first body instruction and compared per instruction:
//! registers, the instruction-boundary time, interrupt acceptance, sleep
//! entry and wake, the timed external bus stream and, at the end of the program, the cache
//! image. The harness never changes either model.

#![allow(
    clippy::cast_possible_truncation,
    clippy::cast_possible_wrap,
    clippy::cast_sign_loss,
    clippy::cast_lossless,
    clippy::missing_panics_doc,
    clippy::too_many_lines,
    clippy::module_name_repetitions,
    clippy::match_same_arms,
    clippy::unreadable_literal,
    clippy::many_single_char_names,
    clippy::similar_names,
    clippy::format_push_string,
    clippy::single_match_else
)]

pub mod program;

use std::collections::HashMap;

use program::{BODY, Costs, Image, MAILBOX, PEER_XOR, Program, STACK, VBR};
use std::num::NonZeroU64;
use top_bus::{
    Access, AsyncIn, Bus, Cycle, CycleKind, CycleStatus, Finish, InputKind, Limit, Master,
    ProbeEvent, Received, SampleAt,
};
use top_sh2_reference as r;
use top_sh7604 as f;

use top_state::{Form, MachineIdentity, Scratch, Stateful, Synced, decode, encode, size_bound};

/// Registers compared per instruction.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct CmpRegs {
    /// R0–R15.
    pub r: [u32; 16],
    /// SR & 0x3F3.
    pub sr: u32,
    /// GBR.
    pub gbr: u32,
    /// VBR.
    pub vbr: u32,
    /// MACH.
    pub mach: u32,
    /// MACL.
    pub macl: u32,
    /// PR.
    pub pr: u32,
}

/// One executed instruction.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct InsnRec {
    /// Its address.
    pub pc: u32,
    /// Instruction boundary, SH-2 clocks relative to the first body
    /// instruction.
    pub t: i64,
    /// Registers after it.
    pub regs: CmpRegs,
}

/// One external transaction.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct BusRec {
    /// 'F', 'R' or 'W'.
    pub kind: char,
    /// Address bits 28:0.
    pub addr: u32,
    /// Bytes.
    pub size: u8,
    /// Write data (0 for reads).
    pub data: u32,
    /// Start, relative clocks.
    pub t: i64,
    /// End, relative clocks.
    pub end: i64,
}

/// One accepted interrupt.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct AccRec {
    /// Relative clock of acceptance.
    pub t: i64,
}

/// One entry to or exit from sleep mode.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct StateRec {
    /// [`InputKind::Dormant`] or [`InputKind::Wake`].
    pub kind: InputKind,
    /// Relative clock of the change.
    pub t: i64,
}

/// Cache image in a model-neutral form.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CacheImage {
    /// (valid, address bits 28:10) per set and way.
    pub tags: Vec<(bool, u32)>,
    /// LRU per set.
    pub lru: Vec<u8>,
    /// Line data for valid lines (zeros for invalid ones).
    pub data: Vec<u8>,
}

/// What one model did with one program.
#[derive(Clone, Debug)]
pub struct Trace {
    /// Instructions in execution order (exception entries excluded).
    pub insns: Vec<InsnRec>,
    /// External bus stream.
    pub bus: Vec<BusRec>,
    /// Accepted interrupts.
    pub accepts: Vec<AccRec>,
    /// Sleep entries and exits.
    pub states: Vec<StateRec>,
    /// Cache at the end.
    pub cache: CacheImage,
    /// Reached the END marker.
    pub finished: bool,
    /// Absolute time (own clock) of the first body instruction.
    pub t0: u64,
    /// Behaviour the model reported as unmodelled.
    pub notes: Vec<String>,
    /// Reference only: relative clocks at which FRT compare A matched.
    pub frt_matches: Vec<i64>,
    /// Fold only: on-chip register accesses the fold sent to the bus
    /// (kind, address, relative start). They are not external
    /// transactions and are kept out of `bus`.
    pub io: Vec<(char, u32, i64)>,
    /// Fold only, cut runs: what the savestate cuts hit.
    pub cuts: CutStats,
}

/// Savestate cuts taken in a fold run (ADR-0004 §6.3 "MAC with its two
/// reads, cut and restored between them").
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct CutStats {
    /// Cuts taken (one at every return of `run`).
    pub cuts: u64,
    /// Cuts taken while a MAC.W/MAC.L was in flight.
    pub in_mac: u64,
    /// Of those, cuts after one operand read of the MAC was on the bus and
    /// before the other.
    pub between_reads: u64,
}

/// SH-2 clocks the harness charges for an on-chip register access the
/// fold sends to the bus (the reference's `Config::onchip_io_cycles`
/// default; research §7.3 has 3–11 depending on the module). The fold
/// seen here sends none: it times its own registers.
pub const ONCHIP_IO: u32 = 4;

/// Hypothesis selection shared by both models.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Hyp {
    /// Reference hypotheses; the fold's config is derived from it.
    pub reference: r::Hypotheses,
}

impl Hyp {
    /// The fold's configuration for the same reading.
    #[must_use]
    pub fn fold_config(&self) -> f::Config {
        let h = &self.reference;
        f::Config {
            divide_floor: false,
            divide_partial: [0; 2],
            stopped_mac_reads: true,
            master: 0,
            io_bus_wait: false,
            frt_access_clocks: [11; 4],
            standby_wake_clocks: [0; 8],
            load_source_stalls: h.u0026_load_use == r::LoadUse::AnyUse,
            early_mac: h.u0045_mac_result == r::MacResult::EarlyForwarding,
            rte_id_stall: h.u0027_rte_slot == r::RteSlot::ExtraIdStall,
            isa: f::isa::IsaHypotheses {
                macw_overflow_flag: h.u0182_macw_saturation == r::MacwSaturation::MachLsbSet,
                reverse_mac_bus: false,
                untaken_slot: h.u0183_untaken_slash == r::UntakenSlash::Slot,
            },
            purge_resets_lru: h.u0034_purge_lru == r::PurgeLru::Reset,
            purge_read: Some(h.u0033_purge_read),
            array_mirrors: h.u0035_partitions == r::Partitions100And101::Mirror,
            prefetch: h.u0180_fetch_ahead == r::FetchAhead::OneFurther,
            rte_overrun: h.u0180_branch_overrun == r::BranchOverrun::RteOverrunOne,
            no_branch_overrun: h.u0180_branch_overrun == r::BranchOverrun::NoBranchOverrun,
            split_slot: h.u0028_slot_acceptance == r::SlotAcceptance::SplitNegativeControl,
            squash_redirect_fetch: h.u0181_discarded_fetch == r::DiscardedFetch::SquashUngranted,
            external_vectors: false,
            odd_vectors: [64, 65, 66, 67, 68, 69, 70, 71],
            manual_reset: false,
            warm_restart_vectors: false,
            watchdog_pin: false,
            external_break: false,
            serial_link: false,
            resample_vector: false,
            irl_samples: core::num::NonZeroU8::new(h.u0048_irl_samples.max(1))
                .unwrap_or(core::num::NonZeroU8::MIN),
        }
    }
}

// ---------------------------------------------------------------------
// The synthetic board.

#[derive(Clone)]
struct Board {
    mem: HashMap<u32, u8>,
    costs: Costs,
    /// Peer writes not yet applied: (due clock, address, data).
    peer: Vec<(u64, u32, u32)>,
    peer_delay: u64,
}

impl Board {
    fn new(img: &Image, p: &Program) -> Self {
        let mut mem = HashMap::new();
        for (base, bytes) in &img.segments {
            for (i, b) in bytes.iter().enumerate() {
                mem.insert((base + i as u32) & 0x1FFF_FFFF, *b);
            }
        }
        Self {
            mem,
            costs: p.costs,
            peer: Vec::new(),
            peer_delay: p.peer_delay,
        }
    }
    fn cost(&self, addr: u32, write: bool) -> u32 {
        if addr & 0x1FFF_FFFF < 0x100 {
            self.costs.boot
        } else if write {
            self.costs.write
        } else {
            self.costs.read
        }
    }
    fn read(&self, addr: u32, size: u8) -> u32 {
        (0..u32::from(size)).fold(0, |acc, i| {
            (acc << 8) | u32::from(*self.mem.get(&((addr + i) & 0x1FFF_FFFF)).unwrap_or(&0))
        })
    }
    fn write(&mut self, addr: u32, size: u8, data: u32) {
        for i in 0..u32::from(size) {
            let sh = 8 * (u32::from(size) - 1 - i);
            self.mem
                .insert((addr + i) & 0x1FFF_FFFF, (data >> sh) as u8);
        }
    }
    /// One CPU access starting at `at` (the CPU's own clock). Peer writes
    /// due by then land first. Returns (read data, cost).
    fn access(&mut self, addr: u32, size: u8, write: bool, data: u32, at: u64) -> (u32, u32) {
        let mut i = 0;
        while i < self.peer.len() {
            if self.peer[i].0 <= at {
                let (_, a, d) = self.peer.remove(i);
                self.write(a, 4, d);
            } else {
                i += 1;
            }
        }
        let c = self.cost(addr, write);
        if write {
            self.write(addr, size, data);
            if addr & 0x1FFF_FFFF == MAILBOX & 0x1FFF_FFFF && size == 4 {
                let target = data & 0x1FFF_FFFC;
                self.peer.push((
                    at + u64::from(c) + self.peer_delay,
                    target,
                    target ^ PEER_XOR,
                ));
            }
            (0, c)
        } else {
            (self.read(addr, size), c)
        }
    }
}

// ---------------------------------------------------------------------
// Reference.

struct RefEnv {
    board: Board,
    log: Vec<(char, u32, u8, u32, u64, u64)>,
    irl: Option<(u64, u8)>,
    /// The pins go idle at this clock: [`IRL_RESPONSE`] clocks before END's
    /// EX, as in the fold's run.
    irl_end: Option<u64>,
    acked: bool,
}

impl r::Env for RefEnv {
    fn bus(&mut self, q: &r::BusRequest) -> r::BusResponse {
        let w = q.kind == r::BusKind::Write;
        let (data, c) = self.board.access(q.addr, q.size, w, q.data, q.start);
        let k = match q.kind {
            r::BusKind::Fetch => 'F',
            r::BusKind::Read => 'R',
            r::BusKind::Write => 'W',
        };
        self.log.push((
            k,
            q.addr & 0x1FFF_FFFF,
            q.size,
            if w { q.data } else { 0 },
            q.start,
            q.start + u64::from(c),
        ));
        r::BusResponse { data, cycles: c }
    }
    fn irl(&mut self, clock: u64) -> u8 {
        match self.irl {
            Some((at, l))
                if clock >= at && !self.acked && self.irl_end.is_none_or(|e| clock < e) =>
            {
                l
            }
            _ => 0,
        }
    }
    fn acknowledge(&mut self, _level: u8, _clock: u64) {
        self.acked = true;
    }
}

fn reference_init(p: &Program, img: &Image, frt_phase: u64) -> r::Init {
    let mut regs = r::Regs::default();
    regs.r[..15].copy_from_slice(&p.regs);
    regs.r[15] = STACK;
    regs.sr = p.sr & 0x303;
    regs.gbr = p.gbr;
    regs.vbr = VBR;
    regs.mach = p.mach;
    regs.macl = p.macl;
    regs.pr = p.pr;
    // The fold reads its reset vectors through the cache it was handed
    // with CE set: line 0 lands in way 3 (first victim after purge) and
    // is touched twice. Reproduce that image so both start equal.
    let mut cache = r::cache::Cache {
        ccr: r::cache::CCR_CE,
        ..r::cache::Cache::default()
    };
    cache.tag[0][3] = 0;
    cache.valid[0][3] = true;
    cache.touch(0, 3);
    let reset = &img.segments[0].1;
    for (i, b) in reset.iter().enumerate().take(16) {
        cache.data[0][3][i] = *b;
    }
    r::Init {
        regs,
        pc: BODY,
        cache,
        frt_phase,
    }
}

/// Run the reference. `irl_abs` is an absolute clock; `frt_phase` is the
/// fold's clock at the reference's clock 0 (FRT prescaler alignment).
#[must_use]
pub fn run_reference(
    p: &Program,
    img: &Image,
    hyp: &Hyp,
    irl_abs: Option<(u64, u8)>,
    budget: u64,
    frt_phase: u64,
) -> Trace {
    run_reference_window(p, img, hyp, irl_abs, None, budget, frt_phase)
}

/// As [`run_reference`], with the IRL pins idle from `irl_end` on.
fn run_reference_window(
    p: &Program,
    img: &Image,
    hyp: &Hyp,
    irl_abs: Option<(u64, u8)>,
    irl_end: Option<u64>,
    budget: u64,
    frt_phase: u64,
) -> Trace {
    let mut env = RefEnv {
        board: Board::new(img, p),
        log: Vec::new(),
        irl: irl_abs,
        irl_end,
        acked: false,
    };
    let mut cpu = r::Sh2Ref::new(
        hyp.reference,
        r::Config {
            onchip_io_cycles: ONCHIP_IO,
            ..r::Config::default()
        },
        &reference_init(p, img, frt_phase),
    );
    // Debugging aid: one line per reference slot on stderr.
    cpu.trace = std::env::var_os("REF_TRACE").is_some();
    let mut insns = Vec::new();
    let mut accepts = Vec::new();
    let mut states = Vec::new();
    let mut finished = false;
    let mut stop_at = budget;
    while cpu.clock() < stop_at {
        cpu.step_slot(&mut env);
        if finished {
            let _ = cpu.drain_retired();
            let _ = cpu.drain_accepted();
            let _ = cpu.drain_run_states();
            continue;
        }
        for s in cpu.drain_run_states() {
            let kind = if s.asleep {
                InputKind::Dormant
            } else {
                InputKind::Wake
            };
            states.push((kind, s.clock));
        }
        for a in cpu.drain_accepted() {
            accepts.push(a.clock);
        }
        for x in cpu.drain_retired() {
            // The fold reports an instruction that a synchronous exception
            // (illegal, slot illegal) replaced as an instruction whose end
            // includes the exception; an interrupt entry is not reported.
            if let r::RetireKind::Exception { vector } = x.kind {
                if vector != 4 && vector != 6 {
                    continue;
                }
            }
            if finished {
                continue;
            }
            insns.push((x.pc, x.ex_clock, x.regs));
            if x.pc == img.end {
                finished = true;
                stop_at = cpu.clock() + AFTER;
                // No interrupt is delivered once END is reached.
                env.acked = true;
            }
        }
        if !cpu.unmodelled().is_empty() {
            break;
        }
    }

    let t0 = env
        .log
        .iter()
        .find(|x| x.0 == 'F' && x.1 >= BODY)
        .map_or(0, |x| x.4);
    let rel = |c: u64| c as i64 - t0 as i64;
    let c = cpu.cache();
    let mut tags = Vec::new();
    let mut data = Vec::new();
    for s in 0..64 {
        for w in 0..4 {
            tags.push((c.valid[s][w], c.tag[s][w]));
        }
    }
    for w in 0..4 {
        for s in 0..64 {
            if c.valid[s][w] {
                data.extend_from_slice(&c.data[s][w]);
            } else {
                data.extend_from_slice(&[0; 16]);
            }
        }
    }
    let frt_matches = cpu.frt().matches_a.iter().map(|&c| rel(c)).collect();
    Trace {
        frt_matches,
        io: Vec::new(),
        cuts: CutStats::default(),
        insns: insns
            .into_iter()
            .map(|(pc, t, g)| InsnRec {
                pc,
                t: rel(t),
                regs: CmpRegs {
                    r: g.r,
                    sr: g.sr & 0x3F3,
                    gbr: g.gbr,
                    vbr: g.vbr,
                    mach: g.mach,
                    macl: g.macl,
                    pr: g.pr,
                },
            })
            .collect(),
        bus: env
            .log
            .iter()
            .map(|&(kind, addr, size, data, s, e)| BusRec {
                kind,
                addr,
                size,
                data,
                t: rel(s),
                end: rel(e),
            })
            .collect(),
        accepts: accepts.into_iter().map(|t| AccRec { t: rel(t) }).collect(),
        states: states
            .into_iter()
            .map(|(kind, t)| StateRec { kind, t: rel(t) })
            .collect(),
        cache: CacheImage {
            tags,
            lru: c.lru.to_vec(),
            data,
        },
        finished,
        t0,
        notes: cpu.unmodelled().to_vec(),
    }
}

// ---------------------------------------------------------------------
// Fold.

struct FoldBus {
    board: Board,
    log: Vec<(char, u32, u8, u32, u64, u64)>,
    io: Vec<(char, u32, u64)>,
    probes: Vec<ProbeEvent>,
}

const TICKS: u64 = 7;

/// Clocks both models keep running after reaching END before the cache
/// image is taken (each stops at END at a different pipeline point).
const AFTER: u64 = 120;

/// H table 5.8: clocks from an IRL pin change to the first ID sample that
/// sees it. The harness idles the pins this long before END's EX so that
/// no interrupt is taken at or after END in either model, while every ID
/// before END sees the same pins as without the cut.
const IRL_RESPONSE: u64 = 5;

impl Bus<f::ProcessorTime> for FoldBus {
    const OBSERVED: bool = true;

    fn cycle(&mut self, req: &f::ProcessorRequest) -> Access {
        let size = req.size as u8;
        let (k, w) = match req.kind {
            CycleKind::Fetch => ('F', false),
            CycleKind::Read | CycleKind::RmwRead | CycleKind::IoRead | CycleKind::Iack => {
                ('R', false)
            }
            _ => ('W', true),
        };
        if req.addr >= 0xFFFF_FE00 || matches!(req.kind, CycleKind::IoRead | CycleKind::IoWrite) {
            // On-chip register: not an external transaction.
            self.io.push((k, req.addr, req.request.edge));
            let end = req.request.edge + u64::from(ONCHIP_IO) * TICKS;
            return Access::Done(Cycle {
                grant: req.request.edge,
                sample: SampleAt::None,
                effect: end,
                end,
                data: 0,
                status: CycleStatus::Ok,
            });
        }
        let (data, c) = self
            .board
            .access(req.addr, size, w, req.data, req.request.edge / TICKS);
        let end = req.request.edge + u64::from(c) * TICKS;
        self.log.push((
            k,
            req.addr & 0x1FFF_FFFF,
            size,
            if w { req.data } else { 0 },
            req.request.edge,
            end,
        ));
        Access::Done(Cycle {
            grant: req.request.edge,
            sample: SampleAt::None,
            effect: end,
            end,
            data,
            status: CycleStatus::Ok,
        })
    }
    fn finish(&mut self, _master: u8, _seq: u32) -> Finish {
        Finish::Pending
    }
    fn abandon(&mut self, _master: u8, at: u64) -> u64 {
        at
    }
    fn dismiss(&mut self, _master: u8, _at: u64) {}
    fn granted(&self, _master: u8, _seq: u32) -> bool {
        false
    }
    fn until(&self) -> u64 {
        u64::MAX
    }
    fn charge(&mut self, nominal: u16) -> u32 {
        u32::from(nominal)
    }
    fn probe(&mut self, event: &ProbeEvent) {
        self.probes.push(*event);
    }
}

fn fold_regs(g: &f::isa::Registers) -> CmpRegs {
    CmpRegs {
        r: g.r,
        sr: g.sr & 0x3F3,
        gbr: g.gbr,
        vbr: g.vbr,
        mach: g.mach,
        macl: g.macl,
        pr: g.pr,
    }
}

/// The fold inside a `Synced` wrapper, so that a run can be cut through
/// the savestate codec (`top_state::encode`/`decode`).
fn fold_machine(cfg: f::Config, regs: f::isa::Registers, instance: u64) -> Synced<f::Sh7604> {
    Synced::new(
        f::Sh7604::new(cfg, *b"sh2m", regs),
        NonZeroU64::new(instance).expect("nonzero"),
        &MachineIdentity {
            fingerprint: [0; 16],
            behaviour_epoch: 0,
            tables: 0,
            continuations: &[],
            host_event_capacity: 0,
        },
    )
    .expect("the fold's state layout")
}

/// Save the fold, encode it, decode it into a newly constructed fold and
/// continue from that one.
fn cut_and_restore(m: &mut Synced<f::Sh7604>, cfg: f::Config, regs: f::isa::Registers) {
    let mut scratch = Scratch::<f::Sh7604>::new(*m.sys.state());
    let mut bytes = vec![0u8; size_bound(m)];
    encode(m, Form::Positional, &mut bytes, &mut scratch).expect("encode");
    let mut fresh = fold_machine(cfg, regs, 2);
    decode(&mut fresh, Form::Positional, &bytes, &mut scratch).expect("decode");
    *m = fresh;
}

const fn is_mac(word: u16) -> bool {
    word & 0xB00F == 0x000F
}

/// Run the fold. `irl_abs` is an absolute SH-2 clock. With `cut`, the fold
/// is saved and restored into a new instance at every return of `run`.
#[must_use]
pub fn run_fold(
    p: &Program,
    img: &Image,
    hyp: &Hyp,
    irl_abs: Option<(u64, u8)>,
    budget: u64,
    cut: bool,
) -> Trace {
    let mut bus = FoldBus {
        board: Board::new(img, p),
        log: Vec::new(),
        io: Vec::new(),
        probes: Vec::new(),
    };
    let regs0 = f::isa::Registers {
        r: [0; 16],
        pc: 0,
        sr: 0,
        pr: 0,
        gbr: 0,
        vbr: 0,
        mach: 0,
        macl: 0,
    };
    let mut regs = regs0;
    regs.r[..15].copy_from_slice(&p.regs);
    let cfg = hyp.fold_config();
    let mut m = fold_machine(cfg, regs, 1);
    // Registers and CCR as the reference starts them; PC and R15 come from
    // the reset vectors the fold reads next.
    let mut s = *m.sys.state();
    s.regs.r[..15].copy_from_slice(&p.regs);
    s.regs.sr = (p.sr & 0x303) | (s.regs.sr & 0xF0);
    s.regs.sr &= !0xF0;
    s.regs.gbr = p.gbr;
    s.regs.vbr = VBR;
    s.regs.mach = p.mach;
    s.regs.macl = p.macl;
    s.regs.pr = p.pr;
    s.cache.ccr = 1;
    m.sys.load_scalars(&s);
    let idle = Received {
        level: 15,
        since: 0,
        edge_id: 0,
    };
    let mut inputs = f::Inputs {
        reset: AsyncIn {
            level: 0,
            edge_id: 0,
            since: 0,
            released: None,
        },
        nmi: f::Inputs::NMI_HIGH,
        irl: idle,
        external_break: f::Inputs::BREAK_LOW,
    };
    let mut insns: Vec<InsnRec> = Vec::new();
    let mut open: Option<usize> = None;
    let mut accepts = Vec::new();
    let mut states = Vec::new();
    let mut finished = false;
    let mut asserted = false;
    let mut acked = false;
    let mut notes = Vec::new();
    let mut steps = 0u64;
    let mut stop_at = budget;
    let mut cuts = CutStats::default();
    // The instruction in flight (pc) and the bus log length at its start.
    let mut in_flight: Option<(u32, usize)> = None;
    loop {
        let now = m.sys.now();
        if now / TICKS >= stop_at || steps > 4_000_000 {
            break;
        }
        steps += 1;
        let until = match irl_abs {
            Some((at, _)) if !asserted => at * TICKS,
            _ => u64::MAX,
        };
        if let Some((at, lvl)) = irl_abs {
            if !asserted && now >= at * TICKS {
                asserted = true;
                inputs.irl = Received {
                    level: !lvl & 15,
                    since: at * TICKS,
                    edge_id: 1,
                };
            }
        }
        let until = if asserted { u64::MAX } else { until };
        let stop = m.sys.run(&mut bus, &inputs, Limit { until, steps: 1 });
        let mut ended = false;
        for ev in std::mem::take(&mut bus.probes) {
            match ev {
                ProbeEvent::Insn { pc, .. } => in_flight = Some((pc, bus.log.len())),
                ProbeEvent::InsnEnd { .. } => in_flight = None,
                _ => {}
            }
            match ev {
                _ if finished => {}
                ProbeEvent::Insn { pc, at, .. } => {
                    insns.push(InsnRec {
                        pc,
                        t: (at / TICKS) as i64,
                        regs: fold_regs(&m.sys.state().regs),
                    });
                    open = Some(insns.len() - 1);
                    if pc == img.end {
                        finished = true;
                        stop_at = at / TICKS + AFTER;
                        acked = true;
                        asserted = true;
                        // Idle from IRL_RESPONSE clocks before END's EX, so
                        // that no ID at or after END can see the request
                        // and none before it is affected.
                        inputs.irl = Received {
                            level: 15,
                            since: at.saturating_sub(IRL_RESPONSE * TICKS),
                            edge_id: 3,
                        };
                    }
                }
                ProbeEvent::InsnEnd { .. } => ended = true,
                ProbeEvent::Accept {
                    kind: InputKind::Interrupt,
                    at,
                    ..
                } => {
                    accepts.push(at / TICKS);
                    if !acked {
                        acked = true;
                        inputs.irl = Received {
                            level: 15,
                            since: at,
                            edge_id: 2,
                        };
                    }
                }
                ProbeEvent::Accept {
                    kind: kind @ (InputKind::Dormant | InputKind::Wake),
                    at,
                    ..
                } => states.push((kind, at / TICKS)),
                _ => {}
            }
        }
        if ended {
            if let Some(i) = open.take() {
                insns[i].regs = fold_regs(&m.sys.state().regs);
            }
        }
        if stop == top_bus::Stop::Dormant {
            // Asleep. Go to the assertion, then clock by clock while the
            // request passes the noise canceller.
            let next = match irl_abs {
                Some((at, _)) if !asserted => at * TICKS,
                Some(_) if !acked => m.sys.now() + TICKS,
                _ => {
                    notes.push("fold went dormant".to_string());
                    break;
                }
            };
            m.sys.skip_to(next);
        }
        if cut {
            cuts.cuts += 1;
            if let Some((pc, from)) = in_flight {
                if is_mac(word_at(img, pc)) {
                    cuts.in_mac += 1;
                    // Operand reads of this MAC so far (fills count once
                    // per four beats).
                    let reads = bus.log[from..].iter().filter(|x| x.0 == 'R').count();
                    if reads > 0 {
                        cuts.between_reads += 1;
                    }
                }
            }
            cut_and_restore(&mut m, cfg, regs0);
        }
    }
    let cpu = &m.sys;
    let t0 = bus
        .log
        .iter()
        .find(|x| x.0 == 'F' && x.1 >= BODY)
        .map_or(0, |x| x.4 / TICKS);
    let rel = |c: u64| c as i64 - t0 as i64;
    let st = cpu.state();
    let mut tags = Vec::new();
    for s in 0..64 {
        for w in 0..4 {
            let t = st.cache.tags[w][s];
            tags.push((t & 4 != 0, (t & 0x1FFF_FC00) >> 10));
        }
    }
    let raw = cpu.cache_data();
    let mut data = Vec::new();
    for w in 0..4 {
        for s in 0..64 {
            let valid = st.cache.tags[w][s] & 4 != 0;
            let base = (w << 10) | (s << 4);
            if valid {
                data.extend_from_slice(&raw[base..base + 16]);
            } else {
                data.extend_from_slice(&[0; 16]);
            }
        }
    }
    // Drop the reset-vector reads and anything before the first body fetch.
    let first_body = bus.log.iter().position(|x| x.0 == 'F' && x.1 >= BODY);
    let log: Vec<_> = match first_body {
        Some(i) => bus.log[i..].to_vec(),
        None => Vec::new(),
    };
    Trace {
        insns: insns
            .into_iter()
            .map(|x| InsnRec {
                t: x.t - t0 as i64,
                ..x
            })
            .collect(),
        bus: log
            .iter()
            .map(|&(kind, addr, size, data, s, e)| BusRec {
                kind,
                addr,
                size,
                data,
                t: rel(s / TICKS),
                end: rel(e / TICKS),
            })
            .collect(),
        accepts: accepts.into_iter().map(|t| AccRec { t: rel(t) }).collect(),
        states: states
            .into_iter()
            .map(|(kind, t)| StateRec { kind, t: rel(t) })
            .collect(),
        cache: CacheImage {
            tags,
            lru: st.cache.lru.to_vec(),
            data,
        },
        finished,
        t0,
        notes,
        frt_matches: Vec::new(),
        io: bus
            .io
            .iter()
            .map(|&(k, a, at)| (k, a, rel(at / TICKS)))
            .collect(),
        cuts,
    }
}

// ---------------------------------------------------------------------
// Comparison.

/// The channel a divergence was first seen on.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Channel {
    /// Control flow: a different instruction executed.
    Flow,
    /// Same instruction, different registers after it.
    Registers,
    /// Same instructions and registers, different instruction-boundary time.
    Timing,
    /// Interrupt accepted at a different boundary or time.
    Acceptance,
    /// Sleep entered or left in a different order or at a different time.
    RunState,
    /// External stream differs (kind, address, size, data or order).
    BusStream,
    /// External stream equal in content, different times.
    BusTiming,
    /// Final cache image differs.
    Cache,
    /// One model did not finish.
    Unfinished,
}

/// First divergence of one program.
#[derive(Clone, Debug)]
pub struct Divergence {
    /// Channel.
    pub channel: Channel,
    /// Class signature (channel plus what was involved).
    pub class: String,
    /// Human-readable detail.
    pub detail: String,
}

fn mnemonic(word: u16) -> String {
    format!("{:?}", r::decode::decode(word).k)
}

fn word_at(img: &Image, pc: u32) -> u16 {
    for (base, bytes) in &img.segments {
        let b = *base & 0x1FFF_FFFF;
        let a = pc & 0x1FFF_FFFF;
        if a >= b && a + 1 < b + bytes.len() as u32 {
            let i = (a - b) as usize;
            return u16::from_be_bytes([bytes[i], bytes[i + 1]]);
        }
    }
    0
}

/// First divergence per channel group.
#[derive(Clone, Debug, Default)]
pub struct Report {
    /// Control flow or registers (in execution order).
    pub functional: Option<Divergence>,
    /// Interrupt acceptance.
    pub acceptance: Option<Divergence>,
    /// Sleep entry and wake.
    pub run_state: Option<Divergence>,
    /// Bus stream content, times ignored.
    pub stream: Option<Divergence>,
    /// First timed difference: bus record times, then instruction state
    /// counts.
    pub timing: Option<Divergence>,
    /// Final cache image.
    pub cache: Option<Divergence>,
    /// Finished / unfinished mismatch.
    pub unfinished: Option<Divergence>,
}

impl Report {
    /// Whether every channel agrees.
    #[must_use]
    pub fn agrees(&self) -> bool {
        self.first().is_none()
    }
    /// The first divergence in channel priority order.
    #[must_use]
    pub fn first(&self) -> Option<&Divergence> {
        self.functional
            .as_ref()
            .or(self.acceptance.as_ref())
            .or(self.run_state.as_ref())
            .or(self.stream.as_ref())
            .or(self.timing.as_ref())
            .or(self.cache.as_ref())
            .or(self.unfinished.as_ref())
    }
}

/// Compare two traces; `None` means full agreement.
#[must_use]
pub fn compare(img: &Image, a: &Trace, b: &Trace) -> Option<Divergence> {
    compare_all(img, a, b).first().cloned()
}

/// Compare two traces channel by channel.
#[must_use]
pub fn compare_all(img: &Image, a: &Trace, b: &Trace) -> Report {
    let mut rep = Report::default();
    if a.finished != b.finished {
        rep.unfinished = Some(Divergence {
            channel: Channel::Unfinished,
            class: format!("unfinished ref={} fold={}", a.finished, b.finished),
            detail: format!("ref notes {:?}, fold notes {:?}", a.notes, b.notes),
        });
    }
    // Functional and per-instruction timing.
    let n = a.insns.len().min(b.insns.len());
    let mut insn_timing: Option<Divergence> = None;
    for i in 0..n {
        let (x, y) = (&a.insns[i], &b.insns[i]);
        if x.pc != y.pc {
            let prev = if i > 0 {
                mnemonic(word_at(img, a.insns[i - 1].pc))
            } else {
                "-".into()
            };
            rep.functional = Some(Divergence {
                channel: Channel::Flow,
                class: format!("flow after {prev}"),
                detail: format!("insn #{i}: ref pc {:08X}, fold pc {:08X}", x.pc, y.pc),
            });
            break;
        }
        if x.regs != y.regs {
            let m = mnemonic(word_at(img, x.pc));
            let what = reg_diff(&x.regs, &y.regs);
            rep.functional = Some(Divergence {
                channel: Channel::Registers,
                class: format!("regs {m} {}", what.split(' ').next().unwrap_or("")),
                detail: format!("insn #{i} {m} at {:08X}: {what}", x.pc),
            });
            break;
        }
        // Boundary times are compared as state counts from the second
        // instruction on: the fold's boundary of an instruction that had to
        // wait for its own fetch includes that fetch, the reference's (EX
        // start, P §7.3) does not, so the first count differs by
        // definition.
        if insn_timing.is_none() && i > 1 {
            let dx = x.t - a.insns[i - 1].t;
            let dy = y.t - b.insns[i - 1].t;
            if dx != dy {
                let pm = mnemonic(word_at(img, a.insns[i - 1].pc));
                insn_timing = Some(Divergence {
                    channel: Channel::Timing,
                    class: format!("states {pm}"),
                    detail: format!(
                        "insn #{} {pm} at {:08X} (next {}): ref {dx} states, fold {dy}",
                        i - 1,
                        a.insns[i - 1].pc,
                        mnemonic(word_at(img, x.pc))
                    ),
                });
            }
        }
    }
    if rep.functional.is_none() && a.finished && b.finished && a.insns.len() != b.insns.len() {
        rep.functional = Some(Divergence {
            channel: Channel::Flow,
            class: "flow length".into(),
            detail: format!("ref {} insns, fold {}", a.insns.len(), b.insns.len()),
        });
    }
    if a.accepts.len() != b.accepts.len() || a.accepts != b.accepts {
        rep.acceptance = Some(Divergence {
            channel: Channel::Acceptance,
            class: if a.accepts.len() == b.accepts.len() {
                "acceptance time".into()
            } else {
                "acceptance count".into()
            },
            detail: format!("ref {:?}, fold {:?}", a.accepts, b.accepts),
        });
    }
    if a.states != b.states {
        let kinds = |t: &Trace| t.states.iter().map(|s| s.kind).collect::<Vec<_>>();
        rep.run_state = Some(Divergence {
            channel: Channel::RunState,
            class: if kinds(a) == kinds(b) {
                "sleep time".into()
            } else {
                "sleep order".into()
            },
            detail: format!("ref {:?}, fold {:?}", a.states, b.states),
        });
    }
    // Bus stream: content first (times ignored), then times; records up to
    // each model's own END boundary.
    let ea = a.insns.last().map_or(i64::MAX, |x| x.t);
    let eb = b.insns.last().map_or(i64::MAX, |x| x.t);
    let ca = a.bus.iter().filter(|x| x.t < ea).count();
    let cb = b.bus.iter().filter(|x| x.t < eb).count();
    let m = ca.min(cb);
    for i in 0..m {
        let (x, y) = (&a.bus[i], &b.bus[i]);
        if (x.kind, x.addr, x.size, x.data) != (y.kind, y.addr, y.size, y.data) {
            let near = near_insn(a, x.t);
            rep.stream = Some(Divergence {
                channel: Channel::BusStream,
                class: format!(
                    "bus {}{} near {}",
                    x.kind,
                    y.kind,
                    mnemonic(word_at(img, near))
                ),
                detail: format!("#{i}: ref {x:?} / fold {y:?}"),
            });
            break;
        }
    }
    for i in 0..m {
        let (x, y) = (&a.bus[i], &b.bus[i]);
        if (x.kind, x.addr, x.size, x.data) != (y.kind, y.addr, y.size, y.data) {
            break;
        }
        if (x.t, x.end) != (y.t, y.end) {
            let prev = if i > 0 { Some(a.bus[i - 1]) } else { None };
            rep.timing = Some(Divergence {
                channel: Channel::BusTiming,
                class: timing_class(img, a, x, y, prev.as_ref()),
                detail: format!("#{i}: ref {x:?} / fold {y:?} (prev ref {prev:?})"),
            });
            break;
        }
    }
    if rep.timing.is_none() {
        rep.timing = insn_timing;
    }
    if a.cache != b.cache && a.finished && b.finished {
        let what = if a.cache.tags != b.cache.tags {
            "tags"
        } else if a.cache.lru != b.cache.lru {
            "lru"
        } else {
            "data"
        };
        let set = (0..64).find(|&s| {
            a.cache.tags[4 * s..4 * s + 4] != b.cache.tags[4 * s..4 * s + 4]
                || a.cache.lru[s] != b.cache.lru[s]
        });
        rep.cache = Some(Divergence {
            channel: Channel::Cache,
            class: format!("cache {what}"),
            detail: match set {
                Some(s) => format!(
                    "set {s}: ref {:?} lru {:06b}, fold {:?} lru {:06b}",
                    &a.cache.tags[4 * s..4 * s + 4],
                    a.cache.lru[s],
                    &b.cache.tags[4 * s..4 * s + 4],
                    b.cache.lru[s]
                ),
                None => {
                    let i = (0..a.cache.data.len())
                        .find(|&i| a.cache.data[i] != b.cache.data[i])
                        .unwrap_or(0);
                    let (w, s, o) = (i / 1024, (i / 16) % 64, i % 16);
                    let line = |c: &CacheImage| c.data[i - o..i - o + 16].to_vec();
                    format!(
                        "way {w} set {s} tag {:05X}: ref {:02X?} fold {:02X?}",
                        a.cache.tags[4 * s + w].1,
                        line(&a.cache),
                        line(&b.cache)
                    )
                }
            },
        });
    }
    rep
}

/// A coarse cause for the first timed bus difference, from its context.
fn timing_class(img: &Image, a: &Trace, x: &BusRec, y: &BusRec, prev: Option<&BusRec>) -> String {
    let d = y.t - x.t;
    let near = mnemonic(word_at(img, near_insn(a, x.t)));
    let after = match prev {
        Some(p) if p.kind == 'F' && p.end <= x.t => {
            if x.addr >= gen_handlers() && x.kind == 'F' && p.addr < gen_handlers() {
                "handler fetch".to_string()
            } else {
                format!("{} after fetch", x.kind)
            }
        }
        Some(p) if p.kind == 'R' && x.kind == 'F' && x.addr >= gen_handlers() && x.addr < VBR => {
            "handler fetch after vector".to_string()
        }
        Some(p) => format!("{} after {}", x.kind, p.kind),
        None => format!("{} first", x.kind),
    };
    format!("bus-time {after} (fold {d:+}) near {near}")
}

const fn gen_handlers() -> u32 {
    program::HANDLERS
}

fn near_insn(t: &Trace, at: i64) -> u32 {
    t.insns
        .iter()
        .rev()
        .find(|x| x.t <= at)
        .map_or(BODY, |x| x.pc)
}

fn reg_diff(a: &CmpRegs, b: &CmpRegs) -> String {
    let mut out = Vec::new();
    for i in 0..16 {
        if a.r[i] != b.r[i] {
            out.push(format!("R{i} {:08X}/{:08X}", a.r[i], b.r[i]));
        }
    }
    for (n, x, y) in [
        ("SR", a.sr, b.sr),
        ("GBR", a.gbr, b.gbr),
        ("VBR", a.vbr, b.vbr),
        ("MACH", a.mach, b.mach),
        ("MACL", a.macl, b.macl),
        ("PR", a.pr, b.pr),
    ] {
        if x != y {
            out.push(format!("{n} {x:08X}/{y:08X}"));
        }
    }
    out.join(" ")
}

/// Run one program on both models (two phases when an interrupt is
/// scheduled, so that the assertion is placed at the same clock after the
/// first body instruction in each model's own timeline). The reference's
/// FRT prescaler is aligned to the fold's: both count from the fold's
/// power-on.
#[must_use]
pub fn lockstep(p: &Program, hyp: &Hyp) -> (Image, Trace, Trace) {
    lockstep_with(p, hyp, false)
}

/// As [`lockstep`]; with `cut`, the fold is cut and restored through the
/// savestate codec at every return of `run`.
#[must_use]
pub fn lockstep_with(p: &Program, hyp: &Hyp, cut: bool) -> (Image, Trace, Trace) {
    let img = p.assemble();
    let budget = 20_000;
    let mut b = run_fold(p, &img, hyp, None, budget, cut);
    let a0 = run_reference(p, &img, hyp, None, budget, 0);
    // Reference clock c is fold clock c - a.t0 + b.t0; keep the phase
    // positive modulo the largest prescaler divider.
    let phase = if b.t0 >= a0.t0 {
        b.t0 - a0.t0
    } else {
        b.t0 + 128 * ((a0.t0 - b.t0) / 128 + 1) - a0.t0
    };
    let mut a = run_reference(p, &img, hyp, None, budget, phase);
    if let Some((off, lvl)) = p.irl {
        let ia = Some((a.t0 + off, lvl));
        let ib = Some((b.t0 + off, lvl));
        a = run_reference(p, &img, hyp, ia, budget, phase);
        // The fold idles the pins just before END's EX clock. The reference learns
        // END only when it retires, after later ID samples may have seen
        // the pins, so rerun it with the same window.
        if a.finished {
            if let Some(end) = a.insns.last() {
                let e = ((a.t0 as i64 + end.t) as u64).saturating_sub(IRL_RESPONSE);
                a = run_reference_window(p, &img, hyp, ia, Some(e), budget, phase);
            }
        }
        b = run_fold(p, &img, hyp, ib, budget, cut);
    }
    (img, a, b)
}

/// A coarse, context-free key for a divergence, used to group programs.
#[must_use]
pub fn class_key(d: &Divergence) -> String {
    let c = d.class.split(" near ").next().unwrap_or("").to_string();
    match d.channel {
        Channel::BusTiming => {
            if c.contains("handler fetch") {
                format!("timing: {c}")
            } else if c.contains("after fetch (fold -") {
                "timing: MA (or IF) after a fetch the pipeline waited on starts earlier in the fold"
                    .into()
            } else if c.contains("after fetch (fold +") {
                "timing: MA after a fetch starts later in the fold".into()
            } else {
                format!("timing: {c}")
            }
        }
        Channel::BusStream => {
            if c == "bus FW" || c == "bus FR" {
                "stream: reference fetches before the fold's data access".into()
            } else if c == "bus WF" || c == "bus RF" {
                "stream: fold fetches before the reference's data access".into()
            } else {
                format!("stream: {c}")
            }
        }
        Channel::Timing => "timing: instruction state count".into(),
        Channel::Flow => "functional: control flow".into(),
        Channel::Registers => format!("functional: {c}"),
        Channel::Acceptance => format!("acceptance: {c}"),
        Channel::RunState => format!("run state: {c}"),
        Channel::Cache => format!("cache: {c}"),
        Channel::Unfinished => format!("finish: {c}"),
    }
}

/// All class keys a program shows (one per channel group).
#[must_use]
pub fn keys(rep: &Report) -> Vec<String> {
    [
        &rep.functional,
        &rep.acceptance,
        &rep.run_state,
        &rep.stream,
        &rep.timing,
        &rep.cache,
        &rep.unfinished,
    ]
    .into_iter()
    .flatten()
    .map(class_key)
    .collect()
}

/// Greedily drop items while the program still shows `key`.
#[must_use]
pub fn minimize(p: &Program, hyp: &Hyp, key: &str) -> Program {
    let shows = |q: &Program| {
        let (img, a, b) = lockstep(q, hyp);
        keys(&compare_all(&img, &a, &b)).iter().any(|k| k == key)
    };
    let mut best = p.clone();
    let mut i = 0;
    while i < best.items.len() {
        let mut q = best.clone();
        q.items.remove(i);
        if !q.items.is_empty() && shows(&q) {
            best = q;
        } else {
            i += 1;
        }
    }
    // Drop the interrupt if the class survives without it.
    if best.irl.is_some() {
        let mut q = best.clone();
        q.irl = None;
        if shows(&q) {
            best = q;
        }
    }
    best
}
