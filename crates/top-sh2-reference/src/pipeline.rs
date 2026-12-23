// SPDX-License-Identifier: MPL-2.0
//! The five-stage pipeline, slot by slot.
//!
//! Rules, each from P §7 unless marked:
//!
//! * §7.2.1–7.2.2: one stage per instruction per slot; one instruction per
//!   stage kind per slot. MA and WB of one instruction share a slot
//!   (`MaWb`).
//! * §7.2.3, §7.4.1: a slot lasts as long as its longest stage; when an MA
//!   and a real IF fall in one slot the slot splits, MA first, and lasts
//!   MA + IF states.
//! * §7.4.2–7.4.3: fetches from cache/on-chip memory are 32 bits; the
//!   upper half of a fetched longword is a silent `if` (one state, no port
//!   use, no split). A redirect to a word boundary fetches only that word.
//! * §7.5: load-use split (selected by U-0026).
//! * §7.7: per-instruction stage lists and ID stalls of the next
//!   instruction; multiplier `mm` clocks; branch overrun fetches; exception
//!   sequences (figs. 7.95–7.97).
//!
//! An instruction that cannot start its next stage holds the unit of the
//! stage it last occupied, so everything younger waits behind it.

use std::collections::VecDeque;

use crate::cache::{CCR_CE, CCR_CP, CCR_ID, CCR_OD, Cache, set_of};
use crate::decode::{K, Op, decode, reg, reg_use};
use crate::frt::Frt;
use crate::{
    Acceptance, BranchOverrun, BusKind, BusRequest, Config, DiscardedFetch, Env, FetchAhead,
    Hypotheses, Init, LoadUse, MacResult, MacwSaturation, Partitions100And101, PurgeLru, Regs,
    Retire, RetireKind, RteSlot, RunStateChange, SlotAcceptance, UntakenSlash, sr,
};

/// Stage kinds after IF.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum St {
    Id,
    Ex,
    Ma,
    MaWb,
    /// A slot in which the instruction does nothing but still counts
    /// (the slot ID stall of delayed branches, P figs. 7.80, 7.82, 7.92).
    Bubble,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Unit {
    Id,
    Ex,
    Ma,
}

fn unit_of(s: St) -> Option<Unit> {
    match s {
        St::Id => Some(Unit::Id),
        St::Ex => Some(Unit::Ex),
        St::Ma | St::MaWb => Some(Unit::Ma),
        St::Bubble => None,
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Reg {
    R(usize),
    Sr,
    Gbr,
    Vbr,
    Mach,
    Macl,
    Pr,
}

fn get(r: &Regs, x: Reg) -> u32 {
    match x {
        Reg::R(i) => r.r[i],
        Reg::Sr => r.sr,
        Reg::Gbr => r.gbr,
        Reg::Vbr => r.vbr,
        Reg::Mach => r.mach,
        Reg::Macl => r.macl,
        Reg::Pr => r.pr,
    }
}

fn set(r: &mut Regs, x: Reg, v: u32) {
    match x {
        Reg::R(i) => r.r[i] = v,
        Reg::Sr => r.sr = v & sr::MASK,
        Reg::Gbr => r.gbr = v,
        Reg::Vbr => r.vbr = v,
        Reg::Mach => r.mach = v,
        Reg::Macl => r.macl = v,
        Reg::Pr => r.pr = v,
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Role {
    Normal,
    /// Exception sequence. `stack_pc` is resolved lazily for slot-illegal
    /// (the delayed branch's destination).
    Exception {
        vector: u8,
        level: Option<u8>,
        illegal: bool,
    },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum SlotOf {
    None,
    /// Delay slot of a taken delayed branch (seq of the branch).
    Taken(u64),
    /// Successor of an untaken BT/S or BF/S (U-0183 `Slot` only).
    Untaken,
}

#[derive(Clone, Debug)]
struct Inst {
    seq: u64,
    pc: u32,
    word: u16,
    op: Op,
    /// Fetch done (`started == 0` means "waiting in the IF latch").
    stages: Vec<St>,
    started: usize,
    /// Body index (0 = first stage after ID) the next instruction's ID may
    /// coincide with.
    gate: usize,
    role: Role,
    slot: SlotOf,
    /// Destination of the branch this slot belongs to (B base), filled by
    /// the branch.
    slot_target: Option<u32>,
    squashed: bool,
    /// Redirect this instruction owns: stage index at whose start the
    /// target IF happens, and the target once known.
    redirect_at: Option<usize>,
    target: Option<u32>,
    delayed: bool,
    /// Stage index of a multiplier-accessing MA that must wait for the
    /// unit, and the `mm` clocks it starts (0 = it only reads/writes).
    mult_ma: Option<(usize, u64)>,
    /// Destination register set of a load, for the load-use split.
    load_dest: u32,
    // latches
    a1: u32,
    a2: u32,
    v1: u32,
    v2: u32,
    saved_pc: u32,
    saved_sr: u32,
    writes: Vec<(Reg, u32)>,
    ex_clock: Option<u64>,
}

impl Inst {
    fn fetched(seq: u64, pc: u32, word: u16) -> Self {
        Self {
            seq,
            pc,
            word,
            op: decode(word),
            stages: vec![St::Id],
            started: 0,
            gate: 0,
            role: Role::Normal,
            slot: SlotOf::None,
            slot_target: None,
            squashed: false,
            redirect_at: None,
            target: None,
            delayed: false,
            mult_ma: None,
            load_dest: 0,
            a1: 0,
            a2: 0,
            v1: 0,
            v2: 0,
            saved_pc: 0,
            saved_sr: 0,
            writes: Vec::new(),
            ex_clock: None,
        }
    }
}

/// Memory access class as the core issues it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Acc {
    Fetch,
    Read,
    Write,
    TasRead,
}

/// The stage-level SH7604 core.
#[derive(Debug)]
pub struct Sh2Ref {
    hyp: Hypotheses,
    cfg: Config,
    clock: u64,
    live: Regs,
    arch: Regs,
    cache: Cache,
    frt: Frt,
    insts: VecDeque<Inst>,
    next_seq: u64,
    fetch_pc: u32,
    /// The longword the last real IF read: (aligned address, data).
    pair: Option<(u32, u32)>,
    /// Fetch may not go at or past this address until the redirect fires.
    fetch_limit: Option<u32>,
    /// Slots (this one included) in which no IF may run: a slot-illegal
    /// instruction decoded here has its drawn ID later (the delay slot's
    /// ID stalls, P figs. 7.80, 7.82, 7.92), and fig. 7.97 puts the
    /// exception's next IF in the slot of that ID.
    if_hold: u8,
    /// Under U-0181 `SquashUngranted`: overrun fetches at or past this
    /// address that need the external bus are not issued.
    needed_until: Option<u32>,
    /// Seq of the instruction whose redirect is pending.
    redirect_owner: Option<u64>,
    /// Its target, once computed (it can retire before the redirect).
    redirect_target: Option<u32>,
    mult_busy_until: u64,
    last_decoded: Option<K>,
    // IRL noise canceller (U-0048)
    irl_sampled_to: Option<u64>,
    irl_cand: u8,
    irl_run: u32,
    irl_qualified: u8,
    retire_count: u64,
    retired: Vec<Retire>,
    accepted: Vec<Acceptance>,
    /// Asleep, with the address the exception that ends it stacks.
    asleep: Option<u32>,
    run_states: Vec<RunStateChange>,
    /// Behaviour the model does not cover was reached (address error, ...). The run is not a valid comparison past this point.
    unmodelled: Vec<String>,
    /// Print one line per slot to stderr (debugging aid).
    pub trace: bool,
}

/// H table 5.8 and fig. 5.7: states from a clean IRL level change to the
/// ID sample that accepts it.
const IRL_RESPONSE_STATES: u64 = 5;

const fn sext8(v: u32) -> u32 {
    v as u8 as i8 as i32 as u32
}

const fn sext12(v: u32) -> u32 {
    (((v << 20) as i32) >> 20) as u32
}

const fn sext16(v: u32) -> u32 {
    v as u16 as i16 as i32 as u32
}

fn size_of_k(k: K) -> u32 {
    match k {
        K::MovBS0
        | K::MovBL0
        | K::MovBS
        | K::MovBM
        | K::MovBL
        | K::MovBP
        | K::MovBS4
        | K::MovBL4
        | K::MovBSG
        | K::MovBLG => 1,
        K::MovWS0
        | K::MovWL0
        | K::MovWS
        | K::MovWM
        | K::MovWL
        | K::MovWP
        | K::MovWS4
        | K::MovWL4
        | K::MovWSG
        | K::MovWLG
        | K::MovWI
        | K::MacW => 2,
        _ => 4,
    }
}

fn sext_size(v: u32, size: u32) -> u32 {
    match size {
        1 => sext8(v),
        2 => sext16(v),
        _ => v,
    }
}

impl Sh2Ref {
    /// A core about to fetch `init.pc`.
    #[must_use]
    pub fn new(hyp: Hypotheses, cfg: Config, init: &Init) -> Self {
        let mut regs = init.regs;
        regs.sr &= sr::MASK;
        Self {
            hyp,
            cfg,
            clock: 0,
            live: regs,
            arch: regs,
            cache: init.cache.clone(),
            frt: Frt::new(init.frt_phase),
            insts: VecDeque::new(),
            next_seq: 0,
            fetch_pc: init.pc,
            pair: None,
            fetch_limit: None,
            if_hold: 0,
            needed_until: None,
            redirect_owner: None,
            redirect_target: None,
            mult_busy_until: 0,
            last_decoded: None,
            irl_sampled_to: None,
            irl_cand: 0,
            irl_run: 0,
            irl_qualified: 0,
            retire_count: 0,
            retired: Vec::new(),
            accepted: Vec::new(),
            asleep: None,
            run_states: Vec::new(),
            unmodelled: Vec::new(),
            trace: false,
        }
    }

    /// Current clock (start of the next slot).
    #[must_use]
    pub fn clock(&self) -> u64 {
        self.clock
    }

    /// Registers as of the last retirement.
    #[must_use]
    pub fn regs(&self) -> &Regs {
        &self.arch
    }

    /// The cache image now.
    #[must_use]
    pub fn cache(&self) -> &Cache {
        &self.cache
    }

    /// The FRT and its INTC registers now.
    #[must_use]
    pub fn frt(&self) -> &Frt {
        &self.frt
    }

    /// Take the retirement records produced so far.
    pub fn drain_retired(&mut self) -> Vec<Retire> {
        std::mem::take(&mut self.retired)
    }

    /// Take the acceptance records produced so far.
    pub fn drain_accepted(&mut self) -> Vec<Acceptance> {
        std::mem::take(&mut self.accepted)
    }

    /// Take the sleep entries and exits produced so far.
    pub fn drain_run_states(&mut self) -> Vec<RunStateChange> {
        std::mem::take(&mut self.run_states)
    }

    /// Notes about behaviour the model does not cover that a run reached.
    #[must_use]
    pub fn unmodelled(&self) -> &[String] {
        &self.unmodelled
    }

    // ------------------------------------------------------------------
    // Register writes, logged per instruction for in-order retirement.

    fn w(&mut self, i: usize, r: Reg, v: u32) {
        set(&mut self.live, r, v);
        let v = get(&self.live, r);
        self.insts[i].writes.push((r, v));
    }

    fn t(&self) -> u32 {
        self.live.sr & sr::T
    }

    fn set_t(&mut self, i: usize, t: bool) {
        let v = (self.live.sr & !sr::T) | u32::from(t);
        self.w(i, Reg::Sr, v);
    }

    fn rn(&self, i: usize) -> u32 {
        self.live.r[self.insts[i].op.n]
    }

    fn rm(&self, i: usize) -> u32 {
        self.live.r[self.insts[i].op.m]
    }

    // ------------------------------------------------------------------
    // IRL noise canceller: one sample per clock (U-0048).

    /// The level an ID sample at clock `at` sees. H fig. 5.7 and table 5.8
    /// ("Compare identified interrupt priority with SR mask level", IRL 5
    /// states): a clean level change on the pins at clock p reaches the
    /// first ID sample at p + 5. The noise canceller's U-0048 samples are
    /// part of those 5 states, so the canceller output is seen
    /// `6 − samples` clocks later.
    fn sample_irl<E: Env>(&mut self, env: &mut E, at: u64) {
        let n = u64::from(self.hyp.u0048_irl_samples.max(1));
        let lag = IRL_RESPONSE_STATES.saturating_sub(n - 1);
        let Some(upto) = at.checked_sub(lag) else {
            return;
        };
        // The canceller samples every clock from reset, whether or not an
        // ID has looked at its output yet (H fig. 5.9 shows it running
        // continuously), so the first ID sees the full history.
        let from = self.irl_sampled_to.map_or(0, |c| c + 1);
        for c in from..=upto {
            let l = env.irl(c) & 0xF;
            if l == self.irl_cand {
                self.irl_run = self.irl_run.saturating_add(1);
            } else {
                self.irl_cand = l;
                self.irl_run = 1;
            }
            if self.irl_run >= u32::from(self.hyp.u0048_irl_samples.max(1)) {
                self.irl_qualified = l;
            }
        }
        self.irl_sampled_to = Some(upto);
    }

    // ------------------------------------------------------------------
    // Memory system (H §8 via S-SH2 "Unified cache and aliases").

    #[allow(clippy::too_many_arguments)]
    fn ext<E: Env>(
        env: &mut E,
        start: u64,
        kind: BusKind,
        addr: u32,
        size: u32,
        data: u32,
        beat: Option<u8>,
        locked: bool,
    ) -> (u32, u64) {
        let resp = env.bus(&BusRequest {
            start,
            kind,
            addr,
            size: size as u8,
            data,
            fill_beat: beat,
            locked,
        });
        (resp.data, u64::from(resp.cycles.max(1)))
    }

    /// One access through the cache/partition logic. Returns the read
    /// data and the states it took.
    #[allow(clippy::too_many_lines)]
    fn mem<E: Env>(
        &mut self,
        env: &mut E,
        acc: Acc,
        addr: u32,
        size: u32,
        data: u32,
        start: u64,
    ) -> (u32, u64) {
        let part = addr >> 29;
        let bk = match acc {
            Acc::Fetch => BusKind::Fetch,
            Acc::Read | Acc::TasRead => BusKind::Read,
            Acc::Write => BusKind::Write,
        };
        let is_write = acc == Acc::Write;
        let locked = acc == Acc::TasRead;
        if size > 1 && addr & (size - 1) != 0 {
            self.unmodelled.push(format!(
                "address error (misaligned {size}-byte access at {addr:08X})"
            ));
        }
        match part {
            0 if self.cache.ccr & CCR_CE != 0 && acc != Acc::TasRead => {
                let hit = self.cache.lookup(addr);
                let s = set_of(addr);
                let off = (addr & 0xF) as usize;
                if is_write {
                    let (_, c) = Self::ext(env, start, bk, addr, size, data, None, locked);
                    if let Some(way) = hit {
                        self.cache.write_line(s, way, off, size as usize, data);
                        self.cache.touch(s, way);
                    }
                    return (0, c);
                }
                if let Some(way) = hit {
                    self.cache.touch(s, way);
                    return (self.cache.read_line(s, way, off, size as usize), 1);
                }
                let inhibit = if acc == Acc::Fetch {
                    self.cache.ccr & CCR_ID != 0
                } else {
                    self.cache.ccr & CCR_OD != 0
                };
                let victim = if inhibit { None } else { self.cache.victim(s) };
                let Some(way) = victim else {
                    // Replacement disabled (or an LRU pattern with no
                    // victim): read only the requested operand.
                    return Self::ext(env, start, bk, addr, size, 0, None, false);
                };
                // Allocating miss: tag/valid written, four longwords from
                // A+4, A+8, A+12, A (H fig. 8.4, requested longword last).
                self.cache.tag[s][way] = crate::cache::tag_of(addr);
                self.cache.valid[s][way] = true;
                let base = addr & !0xF;
                let a = addr & 0xC;
                let mut t = start;
                for beat in 0..4u32 {
                    let o = (a + 4 * (beat + 1)) & 0xC;
                    let (d, c) = Self::ext(env, t, bk, base | o, 4, 0, Some(beat as u8), false);
                    self.cache.write_line(s, way, o as usize, 4, d);
                    t += c;
                }
                self.cache.touch(s, way);
                (self.cache.read_line(s, way, off, size as usize), t - start)
            }
            0 | 1 => {
                // Cache disabled, cache-through, or TAS's read.
                Self::ext(env, start, bk, addr, size, data, None, locked)
            }
            2 => {
                if is_write {
                    // Associative purge: every way compared, valid cleared
                    // on a match, two states, no external beat.
                    let s = set_of(addr);
                    let t = crate::cache::tag_of(addr);
                    for w in 0..4 {
                        if self.cache.valid[s][w] && self.cache.tag[s][w] == t {
                            self.cache.valid[s][w] = false;
                            if self.hyp.u0034_purge_lru == PurgeLru::Reset {
                                self.cache.lru[s] = 0;
                            }
                        }
                    }
                    (0, 2)
                } else {
                    (self.hyp.u0033_purge_read, 1)
                }
            }
            3 => {
                let s = set_of(addr);
                let way = usize::from(self.cache.ccr >> 6) & 3;
                if is_write {
                    self.cache.address_array_write(addr, data);
                    (0, 1)
                } else {
                    (self.cache.address_array_read(s, way), 1)
                }
            }
            4 | 5 => match self.hyp.u0035_partitions {
                Partitions100And101::Reserved => (0, 1),
                Partitions100And101::Mirror => {
                    let alias = if part == 4 {
                        (addr & 0x1FFF_FFFF) | 0xC000_0000
                    } else {
                        (addr & 0x1FFF_FFFF) | 0x2000_0000
                    };
                    self.mem(env, acc, alias, size, data, start)
                }
            },
            6 => {
                // Direct data array: C0000000 + way×0x400 + set×16 + offset.
                let way = ((addr >> 10) & 3) as usize;
                let s = set_of(addr);
                let off = (addr & 0xF) as usize;
                if is_write {
                    self.cache.write_line(s, way, off, size as usize, data);
                    (0, 1)
                } else {
                    (self.cache.read_line(s, way, off, size as usize), 1)
                }
            }
            _ => {
                // On-chip I/O. Only CCR is modelled.
                let c = u64::from(self.cfg.onchip_io_cycles.max(1));
                if addr == 0xFFFF_FE92 && size == 1 {
                    if is_write {
                        let v = data as u8;
                        if v & CCR_CP != 0 {
                            self.cache.purge_all();
                        }
                        self.cache.ccr = v & !(CCR_CP | 0x20);
                        (0, c)
                    } else {
                        (u32::from(self.cache.ccr), c)
                    }
                } else if Frt::owns(addr, size) {
                    let c = if (0xFFFF_FE10..=0xFFFF_FE19).contains(&addr) {
                        u64::from(self.cfg.frt_io_cycles.max(1))
                    } else {
                        c
                    };
                    if is_write {
                        if !self.frt.write(addr, data, start, start + c) {
                            self.unmodelled.push("FRT external clock".into());
                        }
                        (0, c)
                    } else {
                        (self.frt.read(addr, start), c)
                    }
                } else {
                    self.unmodelled
                        .push(format!("on-chip register access at {addr:08X}"));
                    (0, c)
                }
            }
        }
    }

    /// The TAS write: external, and it updates a matching line in the
    /// cacheable partition (H fig. 8.7, §8.4.4). That match is a write hit,
    /// so it rewrites the LRU like any other write hit (H §8.4.5: "the LRU
    /// information is rewritten when a cache hit occurs during a read, when
    /// a cache hit occurs during a write, and when replacement occurs").
    /// Only the TAS read skips the tags. prior discussion.
    fn tas_write<E: Env>(&mut self, env: &mut E, addr: u32, v: u32, start: u64) -> u64 {
        let (_, c) = Self::ext(env, start, BusKind::Write, addr, 1, v, None, true);
        if addr >> 29 == 0 && self.cache.ccr & CCR_CE != 0 {
            if let Some(way) = self.cache.lookup(addr) {
                let s = set_of(addr);
                self.cache.write_line(s, way, (addr & 0xF) as usize, 1, v);
                self.cache.touch(s, way);
            }
        }
        c
    }

    // ------------------------------------------------------------------
    // Decode into a stage list (P §7.7, table 7.2).

    #[allow(clippy::too_many_lines)]
    fn plan(&mut self, i: usize) {
        let k = self.insts[i].op.k;
        let t = self.t() != 0;
        let mut stages = vec![St::Id];
        let mut gate = 0;
        let mut mult: Option<(usize, u64)> = None;
        let mut redirect_at = None;
        let mut delayed = false;
        let mut load_dest = 0;
        let op = self.insts[i].op;
        match k {
            // Loads: IF ID EX MA WB (fig. 7.11).
            K::MovBL0
            | K::MovWL0
            | K::MovLL0
            | K::MovBL
            | K::MovWL
            | K::MovLL
            | K::MovBP
            | K::MovWP
            | K::MovLP
            | K::MovLL4
            | K::MovWI
            | K::MovLI => {
                stages.extend([St::Ex, St::MaWb]);
                load_dest = reg::r(op.n);
            }
            K::MovBL4 | K::MovWL4 | K::MovBLG | K::MovWLG | K::MovLLG => {
                stages.extend([St::Ex, St::MaWb]);
                load_dest = reg::r(0);
            }
            K::LdsPPr => {
                stages.extend([St::Ex, St::MaWb]);
                load_dest = reg::PR;
            }
            // Stores: IF ID EX MA (fig. 7.12, 7.87).
            K::MovBS0
            | K::MovWS0
            | K::MovLS0
            | K::MovLS4
            | K::MovBS
            | K::MovWS
            | K::MovLS
            | K::MovBM
            | K::MovWM
            | K::MovLM
            | K::MovBS4
            | K::MovWS4
            | K::MovBSG
            | K::MovWSG
            | K::MovLSG
            | K::StsMPr => stages.extend([St::Ex, St::Ma]),
            // Memory logic: IF ID EX MA EX MA, next ID stalls 2 (fig. 7.75).
            K::TstB | K::AndB | K::XorB | K::OrB => {
                stages.extend([St::Ex, St::Ma, St::Ex, St::Ma]);
                gate = 2;
            }
            // TAS: same stages, next ID stalls 3 (fig. 7.76).
            K::Tas => {
                stages.extend([St::Ex, St::Ma, St::Ex, St::Ma]);
                gate = 3;
            }
            // LDC.L: IF ID EX MA EX, next ID stalls 2 (fig. 7.84).
            K::LdcPSr | K::LdcPGbr | K::LdcPVbr => {
                stages.extend([St::Ex, St::Ma, St::Ex]);
                gate = 2;
            }
            // STC.L: IF ID EX MA, next ID stalls 1 (fig. 7.85).
            K::StcMSr | K::StcMGbr | K::StcMVbr => {
                stages.extend([St::Ex, St::Ma]);
                gate = 1;
            }
            // MULS.W/MULU.W: IF ID EX MA mm mm (fig. 7.53).
            K::MulsW | K::MuluW => {
                stages.extend([St::Ex, St::Ma]);
                mult = Some((2, 2));
            }
            // MUL.L/DMULx.L: IF ID EX MA MA mm×4, next ID stalls 1 (fig. 7.63).
            K::MulL | K::Dmuls | K::Dmulu => {
                stages.extend([St::Ex, St::Ma, St::Ma]);
                gate = 1;
                mult = Some((3, 4));
            }
            // MAC.W: IF ID EX MA MA mm mm; MAC.L: mm×4 (figs. 7.23, 7.34).
            K::MacW => {
                stages.extend([St::Ex, St::Ma, St::Ma]);
                gate = 1;
                mult = Some((3, 2));
            }
            K::MacL => {
                stages.extend([St::Ex, St::Ma, St::Ma]);
                gate = 1;
                mult = Some((3, 4));
            }
            // Register/memory → MAC and MAC → memory: IF ID EX MA, the MA
            // accesses the multiplier (figs. 7.88, 7.89, 7.91).
            K::Clrmac
            | K::LdsMach
            | K::LdsMacl
            | K::LdsPMach
            | K::LdsPMacl
            | K::StsMMach
            | K::StsMMacl => {
                stages.extend([St::Ex, St::Ma]);
                mult = Some((2, 0));
            }
            // MAC → register: IF ID EX MA WB (fig. 7.90), load-like.
            K::StsMach | K::StsMacl => {
                stages.extend([St::Ex, St::MaWb]);
                mult = Some((2, 0));
                load_dest = reg::r(op.n);
            }
            // Delayed unconditional branches: slot ID stalls one slot
            // (fig. 7.82); target IF in the slot after EX.
            K::Bra | K::Bsr | K::Braf | K::Bsrf | K::Jmp | K::Jsr | K::Rts => {
                stages.extend([St::Ex, St::Bubble]);
                redirect_at = Some(2);
                delayed = true;
            }
            // RTE: IF ID EX MA MA, slot ID stalls 3 slots, target IF in the
            // slot after the second MA (fig. 7.92); U-0027 may add one.
            K::Rte => {
                stages.extend([St::Ex, St::Ma, St::Ma, St::Bubble]);
                if self.hyp.u0027_rte_slot == RteSlot::ExtraIdStall {
                    stages.push(St::Bubble);
                }
                redirect_at = Some(4);
                delayed = true;
            }
            // Conditional branches: condition at ID (figs. 7.78–7.81).
            K::Bt | K::Bf => {
                stages.push(St::Ex);
                let taken = (k == K::Bt) == t;
                if taken {
                    redirect_at = Some(2);
                    let tgt = self.insts[i]
                        .pc
                        .wrapping_add(4)
                        .wrapping_add(sext8(op.d) << 1);
                    self.insts[i].target = Some(tgt);
                }
            }
            K::Bts | K::Bfs => {
                let taken = (k == K::Bts) == t;
                if taken {
                    stages.extend([St::Ex, St::Bubble]);
                    redirect_at = Some(2);
                    delayed = true;
                    let tgt = self.insts[i]
                        .pc
                        .wrapping_add(4)
                        .wrapping_add(sext8(op.d) << 1);
                    self.insts[i].target = Some(tgt);
                } else {
                    stages.push(St::Ex);
                }
            }
            // TRAPA: IF ID EX EX MA MA MA EX EX, target IF at the ninth
            // stage (fig. 7.93).
            K::Trapa => {
                stages.extend([St::Ex, St::Ex, St::Ma, St::Ma, St::Ma, St::Ex, St::Ex]);
                redirect_at = Some(7);
            }
            K::Sleep => {
                // Three states (P §5). The CPU stops after them (H
                // §14.3.1). Only sleep mode is modelled, not standby.
                stages.extend([St::Ex, St::Ex, St::Ex]);
            }
            _ => stages.push(St::Ex),
        }
        let inst = &mut self.insts[i];
        inst.stages = stages;
        inst.gate = gate;
        inst.mult_ma = mult;
        inst.redirect_at = redirect_at;
        inst.delayed = delayed;
        inst.load_dest = load_dest;
    }

    /// Overrun words after a redirect decoded at ID (words past the
    /// redirecting instruction at A fetched before the target), per S-SH2
    /// "Fetch past a redirect" (U-0180 `u0180_branch_overrun`): taken
    /// BT/BF and BT/S/BF/S 2 (A+2, A+4; figs. 7.78, 7.80), BRA family 1
    /// (the slot, fig. 7.82), RTE 1 (fig. 7.92). Exceptions are outside
    /// that table: TRAPA 2 (fig. 7.93), interrupt / illegal 1 (figs.
    /// 7.95–7.97).
    fn overrun_words(&self, k: K) -> u32 {
        let h = self.hyp.u0180_branch_overrun;
        match k {
            K::Bt | K::Bf | K::Bts | K::Bfs => {
                if h == BranchOverrun::NoBranchOverrun {
                    1
                } else {
                    2
                }
            }
            K::Rte => {
                if h == BranchOverrun::RteOverrunOne {
                    2
                } else {
                    1
                }
            }
            K::Trapa => 2,
            _ => 1,
        }
    }

    /// Arm the redirect of the instruction at `i` with `overrun` words.
    fn arm_redirect(&mut self, i: usize, overrun: u32) {
        let inst = &self.insts[i];
        self.redirect_owner = Some(inst.seq);
        self.redirect_target = inst.target;
        self.fetch_limit = Some(inst.pc.wrapping_add(2 + 2 * overrun));
        self.needed_until = Some(if inst.delayed {
            inst.pc.wrapping_add(4)
        } else {
            inst.pc.wrapping_add(2)
        });
    }

    /// Turn the instruction in ID into an exception sequence.
    fn make_exception(&mut self, i: usize, vector: u8, level: Option<u8>, illegal: bool) {
        let inst = &mut self.insts[i];
        inst.role = Role::Exception {
            vector,
            level,
            illegal,
        };
        inst.stages = if illegal {
            // IF ID EX EX MA MA MA EX EX (fig. 7.97).
            vec![
                St::Id,
                St::Ex,
                St::Ex,
                St::Ma,
                St::Ma,
                St::Ma,
                St::Ex,
                St::Ex,
            ]
        } else {
            // IF ID EX EX MA MA EX MA EX EX (fig. 7.95).
            vec![
                St::Id,
                St::Ex,
                St::Ex,
                St::Ma,
                St::Ma,
                St::Ex,
                St::Ma,
                St::Ex,
                St::Ex,
            ]
        };
        inst.redirect_at = Some(inst.stages.len() - 1);
        inst.gate = 0;
        inst.mult_ma = None;
        inst.load_dest = 0;
        inst.delayed = false;
        inst.target = None;
        inst.saved_sr = self.live.sr;
    }

    // ------------------------------------------------------------------
    // One slot.

    /// Run one pipeline slot. Returns the clock after it.
    #[allow(clippy::too_many_lines)]
    pub fn step_slot<E: Env>(&mut self, env: &mut E) -> u64 {
        if let Some(pc) = self.asleep {
            return self.sleep_clock(env, pc);
        }
        let start = self.clock;
        self.sample_irl(env, start);

        // 1. Which stages start this slot, oldest first.
        let mut claimed: Vec<Unit> = Vec::new();
        let mut starts: Vec<(usize, St)> = Vec::new();
        let n = self.insts.len();
        for i in 0..n {
            let inst = &self.insts[i];
            if inst.started == 0 || inst.squashed || inst.started == inst.stages.len() {
                continue;
            }
            let next = inst.stages[inst.started];
            let unit = unit_of(next);
            let mut ok = unit.is_none_or(|u| !claimed.contains(&u));
            if ok && next == St::Ex && inst.started == 1 {
                if let SlotOf::Taken(b) = inst.slot {
                    // The slot's EX waits until its branch has finished
                    // (figs. 7.80, 7.82, 7.92).
                    ok = !self
                        .insts
                        .iter()
                        .any(|x| x.seq == b && x.started < x.stages.len());
                }
            }
            if ok {
                if let Some(u) = unit {
                    claimed.push(u);
                }
                starts.push((i, next));
            } else if let Some(u) = unit_of(inst.stages[inst.started - 1]) {
                claimed.push(u);
            }
        }

        // 2. Redirect: the target IF happens in the slot where the owner
        //    starts stage `redirect_at` (or the slot after it finished).
        if let Some(owner) = self.redirect_owner {
            let fire = match self.insts.iter().position(|x| x.seq == owner) {
                None => true,
                Some(idx) => {
                    let x = &self.insts[idx];
                    let at = x.redirect_at.unwrap_or(x.stages.len());
                    starts.iter().any(|&(j, _)| j == idx && x.started == at)
                        || (at >= x.stages.len() && x.started == x.stages.len())
                }
            };
            if fire {
                if let Some(tgt) = self.redirect_target {
                    // Discard everything still waiting in the IF latch
                    // (always the youngest entries, so `starts` indices
                    // stay valid), except a delay slot that has not
                    // reached ID yet.
                    let keep = self
                        .insts
                        .iter()
                        .find(|x| x.seq == owner && x.delayed)
                        .map(|x| x.pc.wrapping_add(2));
                    let mut kept = false;
                    self.insts.retain(|x| {
                        if x.started > 0 {
                            return true;
                        }
                        if !kept && Some(x.pc) == keep {
                            kept = true;
                            return true;
                        }
                        false
                    });
                    self.fetch_pc = tgt;
                    self.pair = None;
                    self.fetch_limit = None;
                    self.needed_until = None;
                    self.redirect_owner = None;
                    self.redirect_target = None;
                }
            }
        }

        // ID entry from the latch: the oldest fetched instruction.
        let latch_head = self.insts.iter().position(|x| x.started == 0);
        let mut id_enter: Option<usize> = None;
        if let Some(j) = latch_head {
            if !claimed.contains(&Unit::Id) && self.id_gate_ok(j, &starts) {
                id_enter = Some(j);
                claimed.push(Unit::Id);
            }
        }

        // 3. MA phase: the port serves MA first.
        let mut ma_cycles: Option<u64> = None;
        let mut ma_owner: Option<usize> = None;
        for &(i, s) in &starts {
            if matches!(s, St::Ma | St::MaWb) {
                let idx = self.insts[i].started;
                let c = self.do_ma(env, i, idx, start);
                ma_cycles = Some(c);
                ma_owner = Some(i);
            }
        }

        // Load-use split (§7.5, U-0026): the load's MA and the very next
        // instruction's first EX in this slot.
        let mut lu_split = false;
        if let Some(l) = ma_owner {
            let ld = self.insts[l].load_dest;
            if ld != 0 && matches!(self.insts[l].stages[self.insts[l].started], St::MaWb) {
                if let Some(&(e, _)) = starts.iter().find(|&&(e, s)| {
                    s == St::Ex && e > l && self.insts[e].started == 1 && !self.insts[e].squashed
                }) {
                    let next_live = (l + 1..e).all(|x| self.insts[x].squashed);
                    if next_live && self.insts[e].role == Role::Normal {
                        lu_split = self.load_use(ld, self.insts[e].op);
                    }
                }
            }
        }

        // 4. Phase B: EX stages then ID. Their clock is after the MA when
        //    the slot splits; whether it splits depends on the IF, which is
        //    decided after ID, so record EX/ID at the slot start + MA when
        //    an MA is present and the IF turns out real (fixed up below).
        let ex_list: Vec<usize> = starts
            .iter()
            .filter(|&&(_, s)| s == St::Ex)
            .map(|&(i, _)| i)
            .collect();
        for &i in &ex_list {
            let idx = self.insts[i].started;
            self.do_ex(i, idx);
        }
        // The ID of a split slot runs in its latter half, after the MA (P
        // §7.4.1 and fig. 7.6: "the EX, ID, and IF are executed
        // simultaneously in the latter half"; fig. 7.9 for the load-use
        // split). In a slot that does not split, every stage starts with
        // the slot (fig. 7.4). The interrupt is received during the ID
        // stage (§7.7.7), so that is the sample clock. Whether the slot
        // splits depends on the IF, which depends on what ID decides; the
        // sample uses the IF an accepted interrupt would leave (its
        // overrun IF, `arm_redirect(j, 1)`). If the interrupt is not
        // visible then, it is not visible at any consistent clock either.
        let accepted_before = self.accepted.len();
        let predicted_real_if = id_enter.is_some_and(|j| {
            let pc = self.insts[j].pc;
            self.predict_real_if(id_enter, pc.wrapping_add(4), pc.wrapping_add(2))
        });
        let id_clock = match ma_cycles {
            Some(m) if lu_split || predicted_real_if => start + m,
            _ => start,
        };
        if let Some(j) = id_enter {
            self.sample_irl(env, id_clock);
            self.do_id(env, j, id_clock);
        }

        // 5. IF.
        let latch_after = self
            .insts
            .iter()
            .enumerate()
            .filter(|&(x, inst)| inst.started == 0 && Some(x) != id_enter)
            .count();
        let cap = match self.hyp.u0180_fetch_ahead {
            FetchAhead::LatestPairOnly => 1,
            FetchAhead::OneFurther => 2,
        };
        let mut if_real: Option<u64> = None;
        let under_limit = self.fetch_limit.is_none_or(|l| self.fetch_pc < l);
        let held = self.if_hold > 0;
        self.if_hold = self.if_hold.saturating_sub(1);
        if latch_after < cap && under_limit && !held {
            let if_start = start + ma_cycles.unwrap_or(0);
            if let Some(real) = self.do_if(env, if_start) {
                if_real = real;
            }
        }

        // 6. Slot length.
        let split = ma_cycles.is_some() && (if_real.is_some() || lu_split);
        debug_assert!(
            self.accepted.len() == accepted_before
                || ma_cycles.is_none()
                || lu_split
                || predicted_real_if == if_real.is_some(),
            "an accepted interrupt's ID clock assumed the wrong split at {start}"
        );
        let dur = match (ma_cycles, if_real) {
            (Some(m), Some(f)) => m + f,
            (Some(m), None) => {
                if lu_split {
                    m + 1
                } else {
                    m.max(1)
                }
            }
            (None, Some(f)) => f.max(1),
            (None, None) => 1,
        };
        let phase_b = if split {
            start + ma_cycles.unwrap_or(0)
        } else {
            start
        };
        for &i in &ex_list {
            if self.insts[i].ex_clock.is_none() {
                self.insts[i].ex_clock = Some(phase_b);
            }
        }

        // Multiplier: an MA that issues a multiply starts mm clocks after
        // it ends (§7.7.2: "regardless of slot").
        if let Some(l) = ma_owner {
            let idx = self.insts[l].started;
            if let Some((at, mm)) = self.insts[l].mult_ma {
                if at == idx && mm > 0 {
                    self.mult_busy_until = start + ma_cycles.unwrap_or(1) + mm;
                }
            }
        }

        if self.trace {
            let mut line = format!("@{start:>5} +{dur}");
            for &(i, st) in &starts {
                let x = &self.insts[i];
                line += &format!(" {:?}[{:04X}@{:X}]", st, x.word, x.pc);
            }
            if let Some(j) = id_enter {
                let x = &self.insts[j];
                line += &format!(
                    " Id[{:04X}@{:X}{}]",
                    x.word,
                    x.pc,
                    if x.squashed { " squash" } else { "" }
                );
            }
            line += &format!(
                " IF={if_real:?}/{latch_after} ma={ma_cycles:?} lu={lu_split} fpc={:X}",
                self.fetch_pc
            );
            eprintln!("{line}");
        }
        self.clock = start + dur;
        for &(i, _) in &starts {
            self.insts[i].started += 1;
        }
        if let Some(j) = id_enter {
            if !self.insts[j].squashed {
                self.insts[j].started = 1;
            }
        }
        self.insts.retain(|x| !x.squashed);
        self.retire();
        self.clock
    }

    fn load_use(&self, ld: u32, next: Op) -> bool {
        let (rd, wr) = reg_use(next);
        // Exemptions (§7.5): a following load to the same destination;
        // MAC @Rm+,@Rn+ with the load's destination among its operands.
        let next_is_load = matches!(
            next.k,
            K::MovBL0
                | K::MovWL0
                | K::MovLL0
                | K::MovBL
                | K::MovWL
                | K::MovLL
                | K::MovBP
                | K::MovWP
                | K::MovLP
                | K::MovLL4
                | K::MovWI
                | K::MovLI
                | K::MovBL4
                | K::MovWL4
                | K::MovBLG
                | K::MovWLG
                | K::MovLLG
                | K::LdsPPr
                // P fig. 7.90: STS MACH/MACL,Rn is "the same as ordinary
                // load instructions" (MA, then WB).
                | K::StsMach
                | K::StsMacl
        );
        if next_is_load {
            let next_dest = match next.k {
                K::MovBL4 | K::MovWL4 | K::MovBLG | K::MovWLG | K::MovLLG => reg::r(0),
                K::LdsPPr => reg::PR,
                _ => reg::r(next.n),
            };
            if next_dest == ld {
                return false;
            }
        }
        if matches!(next.k, K::MacW | K::MacL) && (reg::r(next.n) | reg::r(next.m)) & ld != 0 {
            return false;
        }
        match self.hyp.u0026_load_use {
            LoadUse::DestinationOnly => wr & ld != 0,
            LoadUse::AnyUse => (rd | wr) & ld != 0,
        }
    }

    /// May the latch instruction `j` be in ID this slot?
    fn id_gate_ok(&self, j: usize, starts: &[(usize, St)]) -> bool {
        // The previous live instruction in program order.
        let Some(p) = (0..j).rev().find(|&x| !self.insts[x].squashed) else {
            return true;
        };
        let prev = &self.insts[p];
        if prev.started == 0 {
            return false;
        }
        if prev.started == prev.stages.len() {
            return true;
        }
        let now = if starts.iter().any(|&(x, _)| x == p) {
            prev.started
        } else {
            prev.started - 1
        };
        now > prev.gate
    }

    /// Slots between the branch's EX slot, where this model decodes its
    /// delay slot, and the slot's drawn ID: one for BT/S, BF/S and the BRA
    /// family (figs. 7.80, 7.82), three for RTE (fig. 7.92), plus one
    /// under U-0027 `ExtraIdStall`. No IF runs in them.
    fn slot_id_stall(&self, branch: u64) -> u8 {
        if self
            .insts
            .iter()
            .any(|x| x.seq == branch && x.op.k == K::Rte)
        {
            3 + u8::from(self.hyp.u0027_rte_slot == RteSlot::ExtraIdStall)
        } else {
            1
        }
    }

    /// The request an acceptance point at `clock` takes: the qualified IRL
    /// level and the FRT request; the higher level wins, IRL first at equal
    /// levels (H table 5.4). Returns (level, vector, from IRL).
    fn interrupt_request(&mut self, clock: u64) -> Option<(u8, u8, bool)> {
        self.frt.sync(clock);
        let irl = self.irl_qualified;
        let (level, vector, from_irl) = match self.frt.request_at(clock) {
            Some((l, v)) if l > irl => (l, v, false),
            _ => (irl, 64 + (irl >> 1), true),
        };
        let mask = (self.live.sr & sr::I) >> 4;
        (level > 0 && u32::from(level) > mask).then_some((level, vector, from_irl))
    }

    /// Replace the instruction at `j` with the interrupt's exception
    /// sequence, which leaves `overrun` words fetched past it.
    fn accept_interrupt<E: Env>(
        &mut self,
        env: &mut E,
        j: usize,
        clock: u64,
        (level, vector, from_irl): (u8, u8, bool),
        overrun: u32,
    ) {
        self.make_exception(j, vector, Some(level), false);
        let saved_pc = self.insts[j].pc;
        self.insts[j].saved_pc = saved_pc;
        let new_sr = (self.live.sr & !sr::I) | (u32::from(level) << 4);
        self.w(j, Reg::Sr, new_sr);
        self.arm_redirect(j, overrun);
        if from_irl {
            env.acknowledge(level, clock);
        }
        let retire_index =
            self.retire_count + self.insts.iter().take(j).filter(|x| !x.squashed).count() as u64;
        self.accepted.push(Acceptance {
            clock,
            level,
            vector,
            saved_pc,
            retire_index,
        });
        self.last_decoded = None;
    }

    /// One clock of sleep mode. The CPU does nothing but wait for an
    /// interrupt above the SR mask (H §14.3.2); the FRT keeps counting. Every
    /// clock is an acceptance point, and an accepted request takes the place
    /// of an ID stage, as at any other boundary. The words fetched past SLEEP
    /// are not used, so the sequence fetches nothing before its target.
    fn sleep_clock<E: Env>(&mut self, env: &mut E, pc: u32) -> u64 {
        let clock = self.clock;
        self.sample_irl(env, clock);
        if let Some(request) = self.interrupt_request(clock) {
            self.asleep = None;
            self.run_states.push(RunStateChange {
                clock,
                asleep: false,
            });
            let mut inst = Inst::fetched(self.next_seq, pc, 0x0009);
            inst.started = 1;
            self.next_seq += 1;
            self.insts.push_back(inst);
            self.fetch_pc = pc.wrapping_add(2);
            self.pair = None;
            self.accept_interrupt(env, 0, clock, request, 0);
        }
        self.clock = clock + 1;
        self.clock
    }

    /// ID: interrupt sample, slot checks, decode (§7.7.7, H §4.6.1).
    fn do_id<E: Env>(&mut self, env: &mut E, j: usize, clock: u64) {
        // Squash wrong-path instructions after a pending redirect.
        if let Some(owner) = self.redirect_owner {
            let owner_idx = self.insts.iter().position(|x| x.seq == owner);
            let is_slot = owner_idx.is_some_and(|o| {
                self.insts[o].delayed
                    && !(o + 1..j).any(|x| !self.insts[x].squashed)
                    && self.insts[j].pc == self.insts[o].pc.wrapping_add(2)
            });
            if !is_slot {
                self.insts[j].squashed = true;
                return;
            }
        }
        // Slot status of this instruction.
        let prev = (0..j).rev().find(|&x| !self.insts[x].squashed);
        if let Some(p) = prev {
            let (role, delayed, seq, target, pk) = {
                let pi = &self.insts[p];
                (pi.role, pi.delayed, pi.seq, pi.target, pi.op.k)
            };
            if role == Role::Normal && delayed && self.redirect_owner == Some(seq) {
                self.insts[j].slot = SlotOf::Taken(seq);
                self.insts[j].slot_target = target;
            } else if role == Role::Normal
                && matches!(pk, K::Bts | K::Bfs)
                && !delayed
                && self.hyp.u0183_untaken_slash == UntakenSlash::Slot
            {
                self.insts[j].slot = SlotOf::Untaken;
            }
        }
        let in_slot = self.insts[j].slot != SlotOf::None;
        let after_blocking = self.last_decoded.is_some_and(K::blocks_interrupt_after);

        let slot_ok =
            !in_slot || self.hyp.u0028_slot_acceptance == SlotAcceptance::SplitNegativeControl;
        if slot_ok && !after_blocking {
            if let Some(request) = self.interrupt_request(clock) {
                if let SlotOf::Taken(b) = self.insts[j].slot {
                    // Negative control only: the branch's redirect is dropped.
                    if self.redirect_owner == Some(b) {
                        self.redirect_owner = None;
                    }
                }
                self.accept_interrupt(env, j, clock, request, 1);
                return;
            }
        }

        let k = self.insts[j].op.k;
        if in_slot && k.slot_illegal() {
            // Slot illegal: vector 6, stacked PC = the delayed branch's
            // destination (resolved when the PC store happens).
            let slot = self.insts[j].slot;
            if let SlotOf::Taken(b) = slot {
                if self.redirect_owner == Some(b) {
                    self.redirect_owner = None;
                    self.fetch_limit = None;
                    self.if_hold = self.slot_id_stall(b);
                }
            }
            self.make_exception(j, 6, None, true);
            if slot == SlotOf::Untaken {
                // Interpretation: the "destination" of an untaken branch is
                // its fall-through, the slot + 2.
                self.insts[j].slot_target = Some(self.insts[j].pc.wrapping_add(2));
            }
            self.arm_redirect(j, 1);
            self.last_decoded = None;
            return;
        }
        if k == K::Illegal {
            self.make_exception(j, 4, None, true);
            let pc = self.insts[j].pc;
            self.insts[j].saved_pc = pc;
            self.arm_redirect(j, 1);
            self.last_decoded = None;
            return;
        }
        self.plan(j);
        self.last_decoded = Some(k);
        if self.insts[j].redirect_at.is_some() {
            let n = self.overrun_words(k);
            self.arm_redirect(j, n);
        } else if k == K::Sleep {
            // Nothing past SLEEP runs: a redirect whose target only the
            // waking exception supplies.
            self.arm_redirect(j, 1);
        }
    }

    /// IF stage. Returns `None` if nothing was fetched, `Some(None)` for a
    /// silent `if`, `Some(Some(states))` for a real IF.
    fn do_if<E: Env>(&mut self, env: &mut E, start: u64) -> Option<Option<u64>> {
        let pc = self.fetch_pc;
        if pc & 1 != 0 {
            self.unmodelled
                .push(format!("address error (odd instruction fetch at {pc:08X})"));
            return None;
        }
        let long = pc & !3;
        let (word, real) = match self.pair {
            Some((a, d)) if a == long => {
                let w = if pc & 2 == 0 { d >> 16 } else { d & 0xFFFF };
                (w as u16, None)
            }
            _ => {
                // U-0181 SquashUngranted: an unneeded overrun fetch that
                // would need the bus is not issued.
                if self.hyp.u0181_discarded_fetch == DiscardedFetch::SquashUngranted
                    && self.needed_until.is_some_and(|nu| pc >= nu)
                    && self.fetch_needs_bus(pc)
                {
                    self.fetch_limit = Some(pc);
                    return None;
                }
                if pc & 2 != 0 {
                    // Entry at a word boundary: only that word (§7.4.2).
                    let (d, c) = self.mem(env, Acc::Fetch, pc, 2, 0, start);
                    self.pair = None;
                    (d as u16, Some(c))
                } else {
                    let (d, c) = self.mem(env, Acc::Fetch, long, 4, 0, start);
                    self.pair = Some((long, d));
                    ((d >> 16) as u16, Some(c))
                }
            }
        };
        let seq = self.next_seq;
        self.next_seq += 1;
        self.insts.push_back(Inst::fetched(seq, pc, word));
        self.fetch_pc = pc.wrapping_add(2);
        Some(real)
    }

    /// Whether this slot's IF will be a real fetch (it splits against an
    /// MA) if ID leaves the fetch limit at `limit` and the needed range at
    /// `needed`; mirrors the gating of step 5 and `do_if`.
    fn predict_real_if(&self, id_enter: Option<usize>, limit: u32, needed: u32) -> bool {
        let latch_after = self
            .insts
            .iter()
            .enumerate()
            .filter(|&(x, inst)| inst.started == 0 && Some(x) != id_enter)
            .count();
        let cap = match self.hyp.u0180_fetch_ahead {
            FetchAhead::LatestPairOnly => 1,
            FetchAhead::OneFurther => 2,
        };
        let pc = self.fetch_pc;
        if latch_after >= cap || pc >= limit || pc & 1 != 0 {
            return false;
        }
        if matches!(self.pair, Some((a, _)) if a == pc & !3) {
            return false;
        }
        !(self.hyp.u0181_discarded_fetch == DiscardedFetch::SquashUngranted
            && pc >= needed
            && self.fetch_needs_bus(pc))
    }

    fn fetch_needs_bus(&self, pc: u32) -> bool {
        match pc >> 29 {
            0 => self.cache.ccr & CCR_CE == 0 || self.cache.lookup(pc).is_none(),
            1 => true,
            _ => false,
        }
    }

    // ------------------------------------------------------------------
    // EX stages.

    #[allow(clippy::too_many_lines)]
    fn do_ex(&mut self, i: usize, idx: usize) {
        if let Role::Exception { .. } = self.insts[i].role {
            self.exc_ex(i, idx);
            return;
        }
        let op = self.insts[i].op;
        let pc = self.insts[i].pc;
        let first = idx == 1;
        let rn = self.rn(i);
        let rm = self.rm(i);
        let (n, m) = (op.n, op.m);
        let r0 = self.live.r[0];
        let t = self.t();
        let b = self.insts[i]
            .slot_target
            .map_or(pc.wrapping_add(4), |x| x.wrapping_add(2));
        let size = size_of_k(op.k);
        let d = op.d;
        let sh = self.live.sr;
        match op.k {
            // ----- transfers
            K::MovI => self.w(i, Reg::R(n), sext8(d)),
            K::MovR => self.w(i, Reg::R(n), rm),
            K::Mova => self.w(i, Reg::R(0), (b & !3).wrapping_add(d << 2)),
            K::Movt => self.w(i, Reg::R(n), t),
            K::SwapB => self.w(
                i,
                Reg::R(n),
                (rm & 0xFFFF_0000) | ((rm & 0xFF) << 8) | ((rm >> 8) & 0xFF),
            ),
            K::SwapW => self.w(i, Reg::R(n), rm.rotate_left(16)),
            K::Xtrct => self.w(i, Reg::R(n), (rm << 16) | (rn >> 16)),
            K::MovWI => self.insts[i].a1 = b.wrapping_add(d << 1),
            K::MovLI => self.insts[i].a1 = (b & !3).wrapping_add(d << 2),
            K::MovBS | K::MovWS | K::MovLS => {
                self.insts[i].a1 = rn;
                self.insts[i].v1 = rm;
            }
            K::MovBM | K::MovWM | K::MovLM => {
                let a = rn.wrapping_sub(size);
                self.insts[i].a1 = a;
                self.insts[i].v1 = rm;
                self.w(i, Reg::R(n), a);
            }
            K::MovBL | K::MovWL | K::MovLL => self.insts[i].a1 = rm,
            K::MovBP | K::MovWP | K::MovLP => {
                self.insts[i].a1 = rm;
                if m != n {
                    self.w(i, Reg::R(m), rm.wrapping_add(size));
                }
            }
            K::MovBS0 | K::MovWS0 | K::MovLS0 => {
                self.insts[i].a1 = r0.wrapping_add(rn);
                self.insts[i].v1 = rm;
            }
            K::MovBL0 | K::MovWL0 | K::MovLL0 => self.insts[i].a1 = r0.wrapping_add(rm),
            K::MovLS4 => {
                self.insts[i].a1 = rn.wrapping_add(d << 2);
                self.insts[i].v1 = rm;
            }
            K::MovLL4 => self.insts[i].a1 = rm.wrapping_add(d << 2),
            K::MovBS4 | K::MovWS4 => {
                // 80nd / 81nd: base register in bits 7:4.
                self.insts[i].a1 = rm.wrapping_add(d * size);
                self.insts[i].v1 = r0;
            }
            K::MovBL4 | K::MovWL4 => self.insts[i].a1 = rm.wrapping_add(d * size),
            K::MovBSG | K::MovWSG | K::MovLSG => {
                self.insts[i].a1 = self.live.gbr.wrapping_add(d * size);
                self.insts[i].v1 = r0;
            }
            K::MovBLG | K::MovWLG | K::MovLLG => {
                self.insts[i].a1 = self.live.gbr.wrapping_add(d * size);
            }
            // ----- arithmetic
            K::Add => self.w(i, Reg::R(n), rn.wrapping_add(rm)),
            K::AddI => self.w(i, Reg::R(n), rn.wrapping_add(sext8(d))),
            K::Sub => self.w(i, Reg::R(n), rn.wrapping_sub(rm)),
            K::Addc => {
                let r = u64::from(rn) + u64::from(rm) + u64::from(t);
                self.w(i, Reg::R(n), r as u32);
                self.set_t(i, r >> 32 != 0);
            }
            K::Subc => {
                let r = u64::from(rn)
                    .wrapping_sub(u64::from(rm))
                    .wrapping_sub(u64::from(t));
                self.w(i, Reg::R(n), r as u32);
                self.set_t(i, (r >> 32) & 1 != 0);
            }
            K::Negc => {
                let r = 0u64.wrapping_sub(u64::from(rm)).wrapping_sub(u64::from(t));
                self.w(i, Reg::R(n), r as u32);
                self.set_t(i, (r >> 32) & 1 != 0);
            }
            K::Addv => {
                let (r, o) = (rn as i32).overflowing_add(rm as i32);
                self.w(i, Reg::R(n), r as u32);
                self.set_t(i, o);
            }
            K::Subv => {
                let (r, o) = (rn as i32).overflowing_sub(rm as i32);
                self.w(i, Reg::R(n), r as u32);
                self.set_t(i, o);
            }
            K::Neg => self.w(i, Reg::R(n), 0u32.wrapping_sub(rm)),
            K::CmpEq => self.set_t(i, rn == rm),
            K::CmpEqI => self.set_t(i, r0 == sext8(d)),
            K::CmpHs => self.set_t(i, rn >= rm),
            K::CmpHi => self.set_t(i, rn > rm),
            K::CmpGe => self.set_t(i, (rn as i32) >= (rm as i32)),
            K::CmpGt => self.set_t(i, (rn as i32) > (rm as i32)),
            K::CmpPz => self.set_t(i, (rn as i32) >= 0),
            K::CmpPl => self.set_t(i, (rn as i32) > 0),
            K::CmpStr => {
                let x = rn ^ rm;
                let any = (0..4).any(|k| (x >> (8 * k)) & 0xFF == 0);
                self.set_t(i, any);
            }
            K::Dt => {
                let r = rn.wrapping_sub(1);
                self.w(i, Reg::R(n), r);
                self.set_t(i, r == 0);
            }
            K::ExtuB => self.w(i, Reg::R(n), rm & 0xFF),
            K::ExtuW => self.w(i, Reg::R(n), rm & 0xFFFF),
            K::ExtsB => self.w(i, Reg::R(n), sext8(rm)),
            K::ExtsW => self.w(i, Reg::R(n), sext16(rm)),
            K::Div0u => self.w(i, Reg::Sr, sh & !(sr::M | sr::Q | sr::T)),
            K::Div0s => {
                let q = rn >> 31;
                let mm = rm >> 31;
                let v = (sh & !(sr::M | sr::Q | sr::T)) | (q << 8) | (mm << 9) | (q ^ mm);
                self.w(i, Reg::Sr, v);
            }
            K::Div1 => {
                let old_q = (sh >> 8) & 1;
                let mm = (sh >> 9) & 1;
                let msb = rn >> 31;
                let shifted = (rn << 1) | t;
                // P §6.19: the divisor is read after the shift when m = n.
                let divisor = if m == n { shifted } else { rm };
                let (res, e) = if old_q == mm {
                    let (r, borrow) = shifted.overflowing_sub(divisor);
                    (r, u32::from(borrow))
                } else {
                    let (r, carry) = shifted.overflowing_add(divisor);
                    (r, u32::from(carry))
                };
                let q = msb ^ e ^ mm;
                let tt = u32::from(q == mm);
                self.w(i, Reg::R(n), res);
                self.w(i, Reg::Sr, (sh & !(sr::Q | sr::T)) | (q << 8) | tt);
            }
            K::MulsW | K::MuluW | K::MulL | K::Dmuls | K::Dmulu => {
                self.insts[i].v1 = rn;
                self.insts[i].v2 = rm;
            }
            K::MacW | K::MacL => {
                // Read at Rn, add size to Rn, read at Rm, add size to Rm
                // (P §§6.29, 6.31); with n = m both adds apply.
                let sz = if op.k == K::MacW { 2 } else { 4 };
                let a1 = self.live.r[n];
                self.w(i, Reg::R(n), a1.wrapping_add(sz));
                let a2 = self.live.r[m];
                self.w(i, Reg::R(m), a2.wrapping_add(sz));
                self.insts[i].a1 = a1;
                self.insts[i].a2 = a2;
            }
            // ----- logic
            K::Tst => self.set_t(i, rn & rm == 0),
            K::And => self.w(i, Reg::R(n), rn & rm),
            K::Xor => self.w(i, Reg::R(n), rn ^ rm),
            K::Or => self.w(i, Reg::R(n), rn | rm),
            K::Not => self.w(i, Reg::R(n), !rm),
            K::TstI => self.set_t(i, r0 & d == 0),
            K::AndI => self.w(i, Reg::R(0), r0 & d),
            K::XorI => self.w(i, Reg::R(0), r0 ^ d),
            K::OrI => self.w(i, Reg::R(0), r0 | d),
            K::TstB | K::AndB | K::XorB | K::OrB => {
                if first {
                    self.insts[i].a1 = self.live.gbr.wrapping_add(r0);
                } else {
                    let v = self.insts[i].v1;
                    let r = match op.k {
                        K::TstB => {
                            self.set_t(i, v & d == 0);
                            v
                        }
                        K::AndB => v & d,
                        K::XorB => v ^ d,
                        _ => v | d,
                    };
                    self.insts[i].v2 = r & 0xFF;
                }
            }
            K::Tas => {
                if first {
                    self.insts[i].a1 = rn;
                } else {
                    let v = self.insts[i].v1 & 0xFF;
                    self.set_t(i, v == 0);
                    self.insts[i].v2 = v | 0x80;
                }
            }
            // ----- shifts
            K::Shll | K::Shal => {
                self.w(i, Reg::R(n), rn << 1);
                self.set_t(i, rn >> 31 != 0);
            }
            K::Shlr => {
                self.w(i, Reg::R(n), rn >> 1);
                self.set_t(i, rn & 1 != 0);
            }
            K::Shar => {
                self.w(i, Reg::R(n), ((rn as i32) >> 1) as u32);
                self.set_t(i, rn & 1 != 0);
            }
            K::Rotl => {
                self.w(i, Reg::R(n), rn.rotate_left(1));
                self.set_t(i, rn >> 31 != 0);
            }
            K::Rotr => {
                self.w(i, Reg::R(n), rn.rotate_right(1));
                self.set_t(i, rn & 1 != 0);
            }
            K::Rotcl => {
                self.w(i, Reg::R(n), (rn << 1) | t);
                self.set_t(i, rn >> 31 != 0);
            }
            K::Rotcr => {
                self.w(i, Reg::R(n), (rn >> 1) | (t << 31));
                self.set_t(i, rn & 1 != 0);
            }
            K::Shll2 => self.w(i, Reg::R(n), rn << 2),
            K::Shlr2 => self.w(i, Reg::R(n), rn >> 2),
            K::Shll8 => self.w(i, Reg::R(n), rn << 8),
            K::Shlr8 => self.w(i, Reg::R(n), rn >> 8),
            K::Shll16 => self.w(i, Reg::R(n), rn << 16),
            K::Shlr16 => self.w(i, Reg::R(n), rn >> 16),
            // ----- branches: targets latched at EX, before the slot runs.
            K::Bt | K::Bf | K::Bts | K::Bfs => {}
            K::Bra => self.branch(i, pc.wrapping_add(4).wrapping_add(sext12(d) << 1)),
            K::Bsr => {
                self.w(i, Reg::Pr, pc.wrapping_add(4));
                self.branch(i, pc.wrapping_add(4).wrapping_add(sext12(d) << 1));
            }
            K::Braf => self.branch(i, pc.wrapping_add(4).wrapping_add(rn)),
            K::Bsrf => {
                self.w(i, Reg::Pr, pc.wrapping_add(4));
                self.branch(i, pc.wrapping_add(4).wrapping_add(rn));
            }
            K::Jmp => self.branch(i, rn),
            K::Jsr => {
                self.w(i, Reg::Pr, pc.wrapping_add(4));
                self.branch(i, rn);
            }
            K::Rts => {
                let pr = self.live.pr;
                self.branch(i, pr);
            }
            K::Rte => self.insts[i].a1 = self.live.r[15],
            K::Trapa => {
                if first {
                    self.insts[i].saved_sr = self.live.sr;
                    self.insts[i].a1 = self.live.r[15];
                }
            }
            // ----- system
            K::Clrt => self.set_t(i, false),
            K::Sett => self.set_t(i, true),
            K::Nop | K::Sleep | K::Illegal => {}
            K::LdcSr => self.w(i, Reg::Sr, rn),
            K::LdcGbr => self.w(i, Reg::Gbr, rn),
            K::LdcVbr => self.w(i, Reg::Vbr, rn),
            K::LdsPr => self.w(i, Reg::Pr, rn),
            K::StcSr => self.w(i, Reg::R(n), sh),
            K::StcGbr => self.w(i, Reg::R(n), self.live.gbr),
            K::StcVbr => self.w(i, Reg::R(n), self.live.vbr),
            K::StsPr => self.w(i, Reg::R(n), self.live.pr),
            K::LdcPSr | K::LdcPGbr | K::LdcPVbr => {
                if first {
                    self.insts[i].a1 = rn;
                    self.w(i, Reg::R(n), rn.wrapping_add(4));
                } else {
                    let v = self.insts[i].v1;
                    let r = match op.k {
                        K::LdcPSr => Reg::Sr,
                        K::LdcPGbr => Reg::Gbr,
                        _ => Reg::Vbr,
                    };
                    self.w(i, r, v);
                }
            }
            K::LdsPPr | K::LdsPMach | K::LdsPMacl => {
                self.insts[i].a1 = rn;
                self.w(i, Reg::R(n), rn.wrapping_add(4));
            }
            K::StcMSr | K::StcMGbr | K::StcMVbr | K::StsMPr => {
                let a = rn.wrapping_sub(4);
                self.insts[i].a1 = a;
                self.insts[i].v1 = match op.k {
                    K::StcMSr => sh,
                    K::StcMGbr => self.live.gbr,
                    K::StcMVbr => self.live.vbr,
                    _ => self.live.pr,
                };
                self.w(i, Reg::R(n), a);
            }
            K::StsMMach | K::StsMMacl => {
                let a = rn.wrapping_sub(4);
                self.insts[i].a1 = a;
                self.w(i, Reg::R(n), a);
            }
            K::LdsMach | K::LdsMacl => self.insts[i].v1 = rn,
            K::Clrmac | K::StsMach | K::StsMacl => {}
        }
    }

    fn set_target(&mut self, i: usize, target: u32) {
        self.insts[i].target = Some(target);
        if self.redirect_owner == Some(self.insts[i].seq) {
            self.redirect_target = Some(target);
        }
    }

    fn branch(&mut self, i: usize, target: u32) {
        self.set_target(i, target);
        let seq = self.insts[i].seq;
        // Tell the slot (already in ID) its destination: B base and the
        // stacked PC of a slot-illegal exception.
        if let Some(s) = self.insts.iter_mut().find(|x| x.slot == SlotOf::Taken(seq)) {
            s.slot_target = Some(target);
        }
    }

    fn exc_ex(&mut self, i: usize, idx: usize) {
        if idx == 1 {
            self.insts[i].a1 = self.live.r[15];
        }
    }

    // ------------------------------------------------------------------
    // MA stages. Returns the states the stage lasts.

    #[allow(clippy::too_many_lines)]
    fn do_ma<E: Env>(&mut self, env: &mut E, i: usize, idx: usize, start: u64) -> u64 {
        // Multiplier interlock: an MA that accesses the multiplier is
        // extended until the running mm ends (§7.7.2).
        let mut wait = 0;
        if let Some((at, mm)) = self.insts[i].mult_ma {
            let interlocks = mm > 0 || self.hyp.u0045_mac_result == MacResult::FullInterlock;
            if at == idx && interlocks {
                wait = self.mult_busy_until.saturating_sub(start);
            }
        }
        if let Role::Exception {
            vector, illegal, ..
        } = self.insts[i].role
        {
            let c = self.exc_ma(env, i, idx, start, vector, illegal);
            return c.max(wait).max(1);
        }
        let op = self.insts[i].op;
        let size = size_of_k(op.k);
        let a1 = self.insts[i].a1;
        let v1 = self.insts[i].v1;
        let c = match op.k {
            K::MovBL0
            | K::MovWL0
            | K::MovLL0
            | K::MovBL
            | K::MovWL
            | K::MovLL
            | K::MovBP
            | K::MovWP
            | K::MovLP
            | K::MovLL4
            | K::MovWI
            | K::MovLI => {
                let (d, c) = self.mem(env, Acc::Read, a1, size, 0, start);
                self.w(i, Reg::R(op.n), sext_size(d, size));
                c
            }
            K::MovBL4 | K::MovWL4 | K::MovBLG | K::MovWLG | K::MovLLG => {
                let (d, c) = self.mem(env, Acc::Read, a1, size, 0, start);
                self.w(i, Reg::R(0), sext_size(d, size));
                c
            }
            K::MovBS0
            | K::MovWS0
            | K::MovLS0
            | K::MovLS4
            | K::MovBS
            | K::MovWS
            | K::MovLS
            | K::MovBM
            | K::MovWM
            | K::MovLM
            | K::MovBS4
            | K::MovWS4
            | K::MovBSG
            | K::MovWSG
            | K::MovLSG => {
                let mask = if size == 4 {
                    u32::MAX
                } else {
                    (1 << (8 * size)) - 1
                };
                self.mem(env, Acc::Write, a1, size, v1 & mask, start).1
            }
            K::StcMSr | K::StcMGbr | K::StcMVbr | K::StsMPr => {
                self.mem(env, Acc::Write, a1, 4, v1, start).1
            }
            K::StsMMach | K::StsMMacl => {
                let v = if op.k == K::StsMMach {
                    self.live.mach
                } else {
                    self.live.macl
                };
                self.mem(env, Acc::Write, a1, 4, v, start).1
            }
            K::LdsPPr => {
                let (d, c) = self.mem(env, Acc::Read, a1, 4, 0, start);
                self.w(i, Reg::Pr, d);
                c
            }
            K::LdsPMach | K::LdsPMacl => {
                let (d, c) = self.mem(env, Acc::Read, a1, 4, 0, start);
                let r = if op.k == K::LdsPMach {
                    Reg::Mach
                } else {
                    Reg::Macl
                };
                self.w(i, r, d);
                c
            }
            K::LdcPSr | K::LdcPGbr | K::LdcPVbr => {
                let (d, c) = self.mem(env, Acc::Read, a1, 4, 0, start);
                self.insts[i].v1 = d;
                c
            }
            K::TstB | K::AndB | K::XorB | K::OrB => {
                if idx == 2 {
                    let (d, c) = self.mem(env, Acc::Read, a1, 1, 0, start);
                    self.insts[i].v1 = d & 0xFF;
                    c
                } else if op.k == K::TstB {
                    1
                } else {
                    let v = self.insts[i].v2;
                    self.mem(env, Acc::Write, a1, 1, v, start).1
                }
            }
            K::Tas => {
                if idx == 2 {
                    let (d, c) = self.mem(env, Acc::TasRead, a1, 1, 0, start);
                    self.insts[i].v1 = d & 0xFF;
                    c
                } else {
                    let v = self.insts[i].v2;
                    self.tas_write(env, a1, v, start)
                }
            }
            K::MulsW => {
                let p = i32::from(v1 as u16 as i16) * i32::from(self.insts[i].v2 as u16 as i16);
                self.w(i, Reg::Macl, p as u32);
                1
            }
            K::MuluW => {
                let p = (v1 & 0xFFFF) * (self.insts[i].v2 & 0xFFFF);
                self.w(i, Reg::Macl, p);
                1
            }
            K::MulL | K::Dmuls | K::Dmulu => {
                if idx == 3 {
                    let (x, y) = (v1, self.insts[i].v2);
                    match op.k {
                        K::MulL => self.w(i, Reg::Macl, x.wrapping_mul(y)),
                        K::Dmuls => {
                            let p = i64::from(x as i32) * i64::from(y as i32);
                            self.w(i, Reg::Mach, (p >> 32) as u32);
                            self.w(i, Reg::Macl, p as u32);
                        }
                        _ => {
                            let p = u64::from(x) * u64::from(y);
                            self.w(i, Reg::Mach, (p >> 32) as u32);
                            self.w(i, Reg::Macl, p as u32);
                        }
                    }
                }
                1
            }
            K::MacW | K::MacL => {
                let sz = if op.k == K::MacW { 2 } else { 4 };
                if idx == 2 {
                    let (d, c) = self.mem(env, Acc::Read, a1, sz, 0, start);
                    self.insts[i].v1 = d;
                    c
                } else {
                    let a2 = self.insts[i].a2;
                    let (d, c) = self.mem(env, Acc::Read, a2, sz, 0, start);
                    self.mac(i, op.k, self.insts[i].v1, d);
                    c
                }
            }
            K::Clrmac => {
                self.w(i, Reg::Mach, 0);
                self.w(i, Reg::Macl, 0);
                1
            }
            K::LdsMach => {
                self.w(i, Reg::Mach, v1);
                1
            }
            K::LdsMacl => {
                self.w(i, Reg::Macl, v1);
                1
            }
            K::StsMach => {
                let v = self.live.mach;
                self.w(i, Reg::R(op.n), v);
                1
            }
            K::StsMacl => {
                let v = self.live.macl;
                self.w(i, Reg::R(op.n), v);
                1
            }
            K::Rte => {
                if idx == 2 {
                    let (d, c) = self.mem(env, Acc::Read, a1, 4, 0, start);
                    self.set_target(i, d);
                    let seq = self.insts[i].seq;
                    if let Some(s) = self.insts.iter_mut().find(|x| x.slot == SlotOf::Taken(seq)) {
                        s.slot_target = Some(d);
                    }
                    c
                } else {
                    let (d, c) = self.mem(env, Acc::Read, a1.wrapping_add(4), 4, 0, start);
                    self.w(i, Reg::Sr, d);
                    self.w(i, Reg::R(15), a1.wrapping_add(8));
                    c
                }
            }
            K::Trapa => {
                let sp = self.insts[i].a1;
                match idx {
                    3 => {
                        let s = self.insts[i].saved_sr;
                        let c = self.mem(env, Acc::Write, sp.wrapping_sub(4), 4, s, start).1;
                        self.w(i, Reg::R(15), sp.wrapping_sub(4));
                        c
                    }
                    4 => {
                        let p = self.insts[i].pc.wrapping_add(2);
                        let c = self.mem(env, Acc::Write, sp.wrapping_sub(8), 4, p, start).1;
                        self.w(i, Reg::R(15), sp.wrapping_sub(8));
                        c
                    }
                    _ => {
                        let va = self.live.vbr.wrapping_add(op.d << 2);
                        let (d, c) = self.mem(env, Acc::Read, va, 4, 0, start);
                        self.set_target(i, d);
                        c
                    }
                }
            }
            _ => 1,
        };
        c.max(wait).max(1)
    }

    fn mac(&mut self, i: usize, k: K, x: u32, y: u32) {
        let s = self.live.sr & sr::S != 0;
        let acc = (u64::from(self.live.mach) << 32 | u64::from(self.live.macl)) as i64;
        if k == K::MacW {
            let p = i64::from(x as u16 as i16) * i64::from(y as u16 as i16);
            if s {
                let sum = i64::from(self.live.macl as i32) + p;
                let (v, ovf) = if sum > i64::from(i32::MAX) {
                    (0x7FFF_FFFF, true)
                } else if sum < i64::from(i32::MIN) {
                    (0x8000_0000, true)
                } else {
                    (sum as u32, false)
                };
                self.w(i, Reg::Macl, v);
                if ovf && self.hyp.u0182_macw_saturation == MacwSaturation::MachLsbSet {
                    let mh = self.live.mach | 1;
                    self.w(i, Reg::Mach, mh);
                }
            } else {
                let r = acc.wrapping_add(p) as u64;
                self.w(i, Reg::Mach, (r >> 32) as u32);
                self.w(i, Reg::Macl, r as u32);
            }
        } else {
            let p = i64::from(x as i32) * i64::from(y as i32);
            let r = if s {
                let sum = i128::from(acc) + i128::from(p);
                let lo = -(1i128 << 47);
                let hi = (1i128 << 47) - 1;
                sum.clamp(lo, hi) as i64 as u64
            } else {
                acc.wrapping_add(p) as u64
            };
            self.w(i, Reg::Mach, (r >> 32) as u32);
            self.w(i, Reg::Macl, r as u32);
        }
    }

    /// Exception sequence MAs: SR store, PC store, vector read.
    fn exc_ma<E: Env>(
        &mut self,
        env: &mut E,
        i: usize,
        idx: usize,
        start: u64,
        vector: u8,
        illegal: bool,
    ) -> u64 {
        let sp = self.insts[i].a1;
        let (sr_at, pc_at, vec_at) = if illegal { (3, 4, 5) } else { (3, 4, 6) };
        if idx == sr_at {
            let s = self.insts[i].saved_sr;
            let c = self.mem(env, Acc::Write, sp.wrapping_sub(4), 4, s, start).1;
            self.w(i, Reg::R(15), sp.wrapping_sub(4));
            c
        } else if idx == pc_at {
            let p = if vector == 6 {
                self.insts[i].slot_target.unwrap_or(self.insts[i].pc)
            } else {
                self.insts[i].saved_pc
            };
            self.insts[i].saved_pc = p;
            let c = self.mem(env, Acc::Write, sp.wrapping_sub(8), 4, p, start).1;
            self.w(i, Reg::R(15), sp.wrapping_sub(8));
            c
        } else if idx == vec_at {
            let va = self.live.vbr.wrapping_add(u32::from(vector) << 2);
            let (d, c) = self.mem(env, Acc::Read, va, 4, 0, start);
            self.set_target(i, d);
            c
        } else {
            1
        }
    }

    // ------------------------------------------------------------------
    // In-order retirement.

    fn retire(&mut self) {
        while let Some(front) = self.insts.front() {
            if front.squashed {
                self.insts.pop_front();
                continue;
            }
            if front.started == 0 || front.started < front.stages.len() {
                break;
            }
            let inst = self.insts.pop_front().unwrap_or_else(|| unreachable!());
            for &(r, v) in &inst.writes {
                set(&mut self.arch, r, v);
            }
            let kind = match inst.role {
                Role::Normal => RetireKind::Instruction,
                Role::Exception { vector, .. } => RetireKind::Exception { vector },
            };
            self.retired.push(Retire {
                index: self.retire_count,
                pc: inst.pc,
                word: inst.word,
                kind,
                ex_clock: inst.ex_clock.unwrap_or(self.clock),
                end_clock: self.clock,
                regs: self.arch,
            });
            self.retire_count += 1;
            if inst.role == Role::Normal && inst.op.k == K::Sleep {
                self.insts.clear();
                self.asleep = Some(inst.pc.wrapping_add(2));
                self.run_states.push(RunStateChange {
                    clock: self.clock,
                    asleep: true,
                });
            }
        }
    }
}
