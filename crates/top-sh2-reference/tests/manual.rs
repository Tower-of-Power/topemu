// SPDX-License-Identifier: MPL-2.0
//! The reference against the spec's hand vectors and the pipeline figures
//! of programming manual §7.
#![allow(
    clippy::cast_possible_truncation,
    clippy::cast_possible_wrap,
    clippy::cast_sign_loss,
    clippy::field_reassign_with_default,
    clippy::assigning_clones,
    clippy::too_many_lines,
    clippy::format_push_string,
    clippy::unreadable_literal,
    clippy::many_single_char_names,
    clippy::similar_names,
    clippy::uninlined_format_args
)]

use std::collections::HashMap;

use top_sh2_reference::cache::{CCR_CE, Cache};
use top_sh2_reference::decode::{K, decode};
use top_sh2_reference::{
    BranchOverrun, BusKind, BusRequest, BusResponse, Config, Env, Hypotheses, Init, LoadUse, Regs,
    Retire, RetireKind, Sh2Ref,
};

/// Flat big-endian memory; every external access costs `cost` states.
struct Mem {
    bytes: HashMap<u32, u8>,
    cost: u32,
    log: Vec<BusRequest>,
    irl: Vec<(u64, u8)>,
}

impl Mem {
    fn new(cost: u32) -> Self {
        Self {
            bytes: HashMap::new(),
            cost,
            log: Vec::new(),
            irl: Vec::new(),
        }
    }
    fn put16(&mut self, a: u32, v: u16) {
        self.bytes.insert(a & 0x1FFF_FFFF, (v >> 8) as u8);
        self.bytes.insert((a + 1) & 0x1FFF_FFFF, v as u8);
    }
    fn put32(&mut self, a: u32, v: u32) {
        self.put16(a, (v >> 16) as u16);
        self.put16(a + 2, v as u16);
    }
    fn get(&self, a: u32, size: u8) -> u32 {
        (0..u32::from(size)).fold(0, |acc, i| {
            (acc << 8) | u32::from(*self.bytes.get(&((a + i) & 0x1FFF_FFFF)).unwrap_or(&0))
        })
    }
    fn code(&mut self, base: u32, words: &[u16]) {
        for (i, w) in words.iter().enumerate() {
            self.put16(base + 2 * i as u32, *w);
        }
    }
}

impl Env for Mem {
    fn bus(&mut self, r: &BusRequest) -> BusResponse {
        self.log.push(*r);
        let data = if r.kind == BusKind::Write {
            for i in 0..u32::from(r.size) {
                let sh = 8 * (u32::from(r.size) - 1 - i);
                self.bytes
                    .insert((r.addr + i) & 0x1FFF_FFFF, (r.data >> sh) as u8);
            }
            0
        } else {
            self.get(r.addr, r.size)
        };
        BusResponse {
            data,
            cycles: self.cost,
        }
    }
    fn irl(&mut self, clock: u64) -> u8 {
        self.irl
            .iter()
            .rev()
            .find(|&&(c, _)| c <= clock)
            .map_or(0, |&(_, l)| l)
    }
    fn acknowledge(&mut self, _level: u8, _clock: u64) {
        // The source deasserts once acknowledged.
        self.irl = vec![(0, 0)];
    }
}

const CODE: u32 = 0x0000_1000;

fn run(mem: &mut Mem, regs: Regs, cache_on: bool, hyp: Hypotheses, until_pc: u32) -> Vec<Retire> {
    let mut cache = Cache::default();
    if cache_on {
        cache.ccr = CCR_CE;
    }
    let mut cpu = Sh2Ref::new(
        hyp,
        Config::default(),
        &Init {
            regs,
            pc: CODE,
            cache,
            frt_phase: 0,
        },
    );
    cpu.trace = std::env::var_os("SH2REF_TRACE").is_some();
    let mut out = Vec::new();
    for _ in 0..10_000 {
        cpu.step_slot(mem);
        let r = cpu.drain_retired();
        let done = r.iter().any(|x| x.pc == until_pc);
        out.extend(r);
        if done {
            break;
        }
    }
    assert!(cpu.unmodelled().is_empty(), "{:?}", cpu.unmodelled());
    out
}

/// EX-to-EX intervals of consecutive retired records (P §7.3).
fn states(r: &[Retire]) -> Vec<u64> {
    r.windows(2)
        .map(|w| w[1].ex_clock - w[0].ex_clock)
        .collect()
}

const NOP: u16 = 0x0009;

#[test]
fn decode_partition_matches_spec_count() {
    let legal = (0..=u16::MAX)
        .filter(|&w| decode(w).k != K::Illegal)
        .count();
    assert_eq!(legal, 53_752);
}

#[test]
fn hand_vectors_from_spec_test_plan() {
    // ADDC FFFFFFFF+0+1 = 0, T=1: SETT; ADDC R1,R0.
    let mut m = Mem::new(1);
    m.code(CODE, &[0x0018, 0x301E, NOP, NOP, NOP]);
    let mut regs = Regs::default();
    regs.r[0] = 0xFFFF_FFFF;
    let r = run(&mut m, regs, false, Hypotheses::default(), CODE + 4);
    let after = r.iter().find(|x| x.pc == CODE + 2).unwrap().regs;
    assert_eq!((after.r[0], after.sr & 1), (0, 1));

    // SUBC 0-0-1 = FFFFFFFF, T=1.
    let mut m = Mem::new(1);
    m.code(CODE, &[0x0018, 0x301A, NOP, NOP]);
    let r = run(
        &mut m,
        Regs::default(),
        false,
        Hypotheses::default(),
        CODE + 4,
    );
    let after = r.iter().find(|x| x.pc == CODE + 2).unwrap().regs;
    assert_eq!((after.r[0], after.sr & 1), (0xFFFF_FFFF, 1));

    // DIV0U; DIV1 R1,R0 with R0=0, R1=1: R0=FFFFFFFF, Q=1, T=0.
    let mut m = Mem::new(1);
    m.code(CODE, &[0x0019, 0x3014, NOP, NOP]);
    let mut regs = Regs::default();
    regs.r[1] = 1;
    let r = run(&mut m, regs, false, Hypotheses::default(), CODE + 4);
    let after = r.iter().find(|x| x.pc == CODE + 2).unwrap().regs;
    assert_eq!(
        (after.r[0], (after.sr >> 8) & 1, after.sr & 1),
        (0xFFFF_FFFF, 1, 0)
    );

    // MOV.B @R1+,R1 reading 0x80 yields FFFFFF80 (no increment, m = n).
    let mut m = Mem::new(1);
    m.code(CODE, &[0x6114, NOP, NOP, NOP]);
    m.put16(0x2000, 0x8000);
    let mut regs = Regs::default();
    regs.r[1] = 0x2000;
    let r = run(&mut m, regs, false, Hypotheses::default(), CODE + 2);
    assert_eq!(r[0].regs.r[1], 0xFFFF_FF80);

    // MAC.L with S=1 clamps to 00007FFF_FFFFFFFF.
    let mut m = Mem::new(1);
    m.code(CODE, &[0x011F, NOP, NOP, NOP, NOP]);
    m.put32(0x2000, 0x7FFF_FFFF);
    m.put32(0x2004, 0x7FFF_FFFF);
    let mut regs = Regs::default();
    regs.r[1] = 0x2000;
    regs.sr = 2;
    regs.mach = 0x0000_7FFF;
    regs.macl = 0xFFFF_0000;
    let r = run(&mut m, regs, false, Hypotheses::default(), CODE + 2);
    assert_eq!((r[0].regs.mach, r[0].regs.macl), (0x0000_7FFF, 0xFFFF_FFFF));
    assert_eq!(r[0].regs.r[1], 0x2008, "n = m: both increments apply");
}

#[test]
fn nop_stream_is_one_state_each_from_cache() {
    let mut m = Mem::new(1);
    m.code(CODE, &[NOP; 16]);
    let r = run(
        &mut m,
        Regs::default(),
        true,
        Hypotheses::default(),
        CODE + 28,
    );
    // First line misses; once inside a line every instruction is 1 state,
    // except where a real IF misses the cache.
    let s = states(&r);
    assert!(s.iter().all(|&x| x >= 1));
    assert_eq!(s[1], 1);
}

/// Warm the cache by running the program once, then measure a second
/// pass over the same code (all hits, 1-state accesses).
fn warm_states(words: &[u16], regs: Regs, hyp: Hypotheses, data: &[(u32, u32)]) -> Vec<Retire> {
    let mut m = Mem::new(1);
    let mut prog = words.to_vec();
    prog.extend([NOP; 8]);
    m.code(CODE, &prog);
    for &(a, v) in data {
        m.put32(a, v);
    }
    let mut cache = Cache::default();
    cache.ccr = CCR_CE;
    // Pass 1 to fill the cache.
    let mut cpu = Sh2Ref::new(
        hyp,
        Config::default(),
        &Init {
            regs,
            pc: CODE,
            cache,
            frt_phase: 0,
        },
    );
    let end = CODE + 2 * words.len() as u32 + 4;
    for _ in 0..2000 {
        cpu.step_slot(&mut m);
        if cpu.drain_retired().iter().any(|x| x.pc == end) {
            break;
        }
    }
    let warm = cpu.cache().clone();
    let mut m2 = Mem::new(1);
    m2.bytes = m.bytes.clone();
    let mut cpu = Sh2Ref::new(
        hyp,
        Config::default(),
        &Init {
            regs,
            pc: CODE,
            cache: warm,
            frt_phase: 0,
        },
    );
    cpu.trace = std::env::var_os("SH2REF_TRACE").is_some();
    let mut out = Vec::new();
    for _ in 0..2000 {
        cpu.step_slot(&mut m2);
        let r = cpu.drain_retired();
        let done = r.iter().any(|x| x.pc == end);
        out.extend(r);
        if done {
            break;
        }
    }
    out
}

#[test]
fn branch_state_counts_table_5_8() {
    // BRA +0 (to CODE+4) ; NOP slot.
    let r = warm_states(
        &[0xA000, NOP, NOP, NOP],
        Regs::default(),
        Hypotheses::default(),
        &[],
    );
    assert_eq!(r[0].pc, CODE);
    assert_eq!(r[1].ex_clock - r[0].ex_clock, 2, "BRA is 2 states");

    // BT taken (T=1): SETT; BT +0 → 3 states; BT not taken → 1.
    let r = warm_states(
        &[0x0018, 0x8900, NOP, NOP, NOP],
        Regs::default(),
        Hypotheses::default(),
        &[],
    );
    let bt = r.iter().position(|x| x.pc == CODE + 2).unwrap();
    assert_eq!(r[bt + 1].pc, CODE + 6);
    assert_eq!(
        r[bt + 1].ex_clock - r[bt].ex_clock,
        3,
        "BT taken is 3 states"
    );
    let r = warm_states(
        &[0x0008, 0x8900, NOP, NOP],
        Regs::default(),
        Hypotheses::default(),
        &[],
    );
    assert_eq!(r[2].ex_clock - r[1].ex_clock, 1, "BT not taken is 1 state");

    // BT/S taken: 2 states to the slot.
    let r = warm_states(
        &[0x0018, 0x8D00, NOP, NOP, NOP],
        Regs::default(),
        Hypotheses::default(),
        &[],
    );
    assert_eq!(r[2].ex_clock - r[1].ex_clock, 2, "BT/S taken is 2 states");
}

/// States of the instruction `word` (EX to next EX) in a warm run.
fn states_of(r: &[Retire], word: u16) -> u64 {
    let i = r.iter().position(|x| x.word == word).unwrap();
    r[i + 1].ex_clock - r[i].ex_clock
}

#[test]
fn system_instruction_state_counts() {
    // Each instruction under test sits at 4n+2 (after one NOP) so that its
    // MA meets a silent `if`, the contention-free case the minimum state
    // counts of table 5.8 describe (P §7.6 programming guide).
    let hyp = Hypotheses::default();
    let mut regs = Regs::default();
    regs.r[1] = 0x2000;
    regs.r[15] = 0x3000;
    let data = [(0x2000, 0x0000_00F0), (0x2FF8, CODE + 10), (0x2FFC, 0)];
    // LDC.L @R1+,GBR = 3 states (fig. 7.84).
    let r = warm_states(&[NOP, 0x4117, NOP, NOP], regs, hyp, &data);
    assert_eq!(states_of(&r, 0x4117), 3);
    // STC.L GBR,@-R15 = 2 states (fig. 7.85).
    let r = warm_states(&[NOP, 0x4F13, NOP, NOP], regs, hyp, &data);
    assert_eq!(states_of(&r, 0x4F13), 2);
    // RTE = 4 states to its slot (fig. 7.92) with SP pointing at PC/SR.
    let mut rr = regs;
    rr.r[15] = 0x2FF8;
    let r = warm_states(&[NOP, 0x002B, NOP, NOP, NOP, NOP], rr, hyp, &data);
    assert_eq!(states_of(&r, 0x002B), 4);
    let rte = r.iter().position(|x| x.word == 0x002B).unwrap();
    assert_eq!(r[rte + 2].pc, CODE + 10);
    // TRAPA = 8 states to the handler's first instruction (fig. 7.93).
    let mut tr = regs;
    tr.vbr = 0x2100;
    let prog = [NOP, 0xC320u16, NOP, NOP, NOP, NOP, NOP, NOP];
    let data2 = [(0x2100 + 0x80, CODE + 10)];
    let r = warm_states(&prog, tr, hyp, &data2);
    let t = r.iter().position(|x| x.word == 0xC320).unwrap();
    assert_eq!(r[t + 1].pc, CODE + 10);
    assert_eq!(r[t + 1].ex_clock - r[t].ex_clock, 8);
    // AND.B #imm,@(R0,GBR) = 3 states (fig. 7.75); TAS.B = 4 (fig. 7.76).
    // AND.B's next-ID stall puts the third instruction's IF beside its
    // second EX, so the contention-free alignment for it is 4n.
    let mut g = regs;
    g.gbr = 0x2000;
    let r = warm_states(&[0xCD0F, NOP, NOP, NOP], g, hyp, &data);
    assert_eq!(states_of(&r, 0xCD0F), 3);
    let r = warm_states(&[NOP, 0x411B, NOP, NOP], regs, hyp, &data);
    assert_eq!(states_of(&r, 0x411B), 4);
    // MAC.W = 3 states, and 2 with a multiplier-free successor at 4n+2
    // (table 7.2 "3/(2)").
    let mut mr = regs;
    mr.r[2] = 0x2000;
    let r = warm_states(&[NOP, 0x412F, NOP, NOP], mr, hyp, &data);
    assert!((2..=3).contains(&states_of(&r, 0x412F)));
}

#[test]
fn load_use_hypothesis_changes_timing_fig_7_9() {
    let mut regs = Regs::default();
    regs.r[0] = 0x2000;
    // MOV.W @R0,R1 ; ADD R1,R2 (R1 is a source of ADD).
    let words = [0x6101, 0x321C, NOP, NOP];
    let dest = warm_states(
        &words,
        regs,
        Hypotheses::default(),
        &[(0x2000, 0x0001_0000)],
    );
    let any = warm_states(
        &words,
        regs,
        Hypotheses {
            u0026_load_use: LoadUse::AnyUse,
            ..Hypotheses::default()
        },
        &[(0x2000, 0x0001_0000)],
    );
    assert_eq!(
        states(&dest)[0] + 1,
        states(&any)[0],
        "fig. 7.9 split costs one state"
    );
    assert_eq!(dest[1].regs.r[2], 1);
    assert_eq!(any[1].regs.r[2], 1);
}

#[test]
fn interrupt_is_not_accepted_between_branch_and_slot() {
    let mut m = Mem::new(1);
    // handler at 0x1800: RTE; NOP
    m.code(0x1800, &[0x002B, NOP]);
    // vector 70 (level 12) at VBR+0x118
    m.put32(0x118, 0x1800);
    let mut prog = vec![NOP; 4];
    prog.extend([0xA000, NOP]); // BRA +0 at CODE+8; slot at CODE+10
    prog.extend([NOP; 20]);
    m.code(CODE, &prog);
    let mut regs = Regs::default();
    regs.r[15] = 0x3000;
    regs.sr = 0;
    // Sweep the assertion time across the branch/slot pair.
    for t in 0..14 {
        let mut mm = Mem::new(1);
        mm.bytes = m.bytes.clone();
        mm.irl = vec![(t, 12)];
        let mut cpu = Sh2Ref::new(
            Hypotheses::default(),
            Config::default(),
            &Init {
                regs,
                pc: CODE,
                cache: Cache::default(),
                frt_phase: 0,
            },
        );
        let mut acc = Vec::new();
        for _ in 0..300 {
            cpu.step_slot(&mut mm);
            acc.extend(cpu.drain_accepted());
            if !acc.is_empty() {
                break;
            }
        }
        let a = acc.first().expect("accepted");
        assert_ne!(a.saved_pc, CODE + 10, "never at the slot (t={t})");
        let _ = cpu.drain_retired();
    }
}

/// Run until the first acceptance; returns it with the retirements so far
/// and the bus log.
fn run_to_accept(m: &mut Mem, regs: Regs) -> (top_sh2_reference::Acceptance, Vec<Retire>) {
    let mut cpu = Sh2Ref::new(
        Hypotheses::default(),
        Config::default(),
        &Init {
            regs,
            pc: CODE,
            cache: Cache::default(),
            frt_phase: 0,
        },
    );
    let mut ret = Vec::new();
    for _ in 0..2000 {
        cpu.step_slot(m);
        ret.extend(cpu.drain_retired());
        if let Some(a) = cpu.drain_accepted().first() {
            // Let the sequence reach its handler fetch.
            for _ in 0..40 {
                cpu.step_slot(m);
            }
            ret.extend(cpu.drain_retired());
            return (*a, ret);
        }
    }
    panic!("no acceptance");
}

#[test]
fn irl_response_time_table_5_8() {
    // H fig. 5.7 / table 5.8: with m1 = m2 = m3 = 1 and nothing to wait
    // for, 13 states from the IRL change to the handler's first fetch.
    for t in [10u64, 11, 12, 13] {
        let mut m = Mem::new(1);
        m.code(CODE, &[NOP; 64]);
        m.code(0x1800, &[NOP; 8]);
        m.put32(4 * 69, 0x1800); // level 10: autovector 64 + 5
        m.irl = vec![(t, 10)];
        let mut regs = Regs::default();
        regs.r[15] = 0x3000;
        let _ = run_to_accept(&mut m, regs);
        let f = m
            .log
            .iter()
            .find(|r| r.kind == BusKind::Fetch && r.addr == 0x1800)
            .expect("handler fetched");
        assert_eq!(f.start - t, 13, "t={t}");
    }
}

#[test]
fn split_slot_samples_in_its_latter_half() {
    // NOP; MOV.L @R1,R2 at 4n+2: its MA meets the real IF of CODE+8, the
    // slot splits, and the ID of CODE+6 runs after the MA (P §7.4.1).
    // An interrupt that replaces CODE+6 is received at that ID, the same
    // clock as the EX of CODE+4 beside it.
    let mut prog = vec![NOP, 0x6212];
    prog.extend([NOP; 30]);
    let mut late = 0;
    for t in 0..40u64 {
        let mut m = Mem::new(8);
        m.code(CODE, &prog);
        m.code(0x1800, &[NOP; 8]);
        m.put32(4 * 69, 0x1800);
        m.irl = vec![(t, 10)];
        let mut regs = Regs::default();
        regs.r[1] = 0x2000;
        regs.r[15] = 0x3000;
        let (a, r) = run_to_accept(&mut m, regs);
        if a.saved_pc != CODE + 6 {
            continue;
        }
        let beside = r.iter().find(|x| x.pc == CODE + 4).expect("CODE+4 retired");
        assert_eq!(a.clock, beside.ex_clock, "t={t}");
        let load = r.iter().find(|x| x.pc == CODE + 2).expect("load retired");
        // The slot starts the clock after the load's EX.
        if t + 5 > load.ex_clock + 1 {
            late += 1;
        }
    }
    assert!(
        late > 0,
        "an interrupt after the slot start still replaced CODE+6"
    );
}

#[test]
fn exception_record_and_stack() {
    let mut m = Mem::new(1);
    m.code(CODE, &[0xFFFF, NOP, NOP]);
    m.code(0x1800, &[NOP, NOP, NOP]);
    m.put32(0x10, 0x1800); // vector 4
    let mut regs = Regs::default();
    regs.r[15] = 0x3000;
    regs.sr = 0xF0;
    let r = run(&mut m, regs, false, Hypotheses::default(), 0x1800);
    let e = r
        .iter()
        .find(|x| matches!(x.kind, RetireKind::Exception { vector: 4 }))
        .unwrap();
    assert_eq!(e.regs.r[15], 0x2FF8);
    assert_eq!(m.get(0x2FF8, 4), CODE, "illegal stacks its own address");
    assert_eq!(m.get(0x2FFC, 4), 0xF0, "then the old SR above it");
}

/// Highest fetch address issued past a redirect, before the target IF,
/// with the cache off (every real IF is one longword read). `at2` places
/// the branch at A = 4n + 2.
fn last_overrun_fetch(word: u16, at2: bool, hyp: Hypotheses) -> u32 {
    let target = CODE + 0x40;
    let mut m = Mem::new(1);
    let a = CODE + if at2 { 2 } else { 0 };
    let w = match word {
        // BRA: displacement to `target`.
        0xA000 => 0xA000 | ((target - (a + 4)) / 2) as u16,
        // BT, BT/S: 8-bit displacement.
        0x8900 | 0x8D00 => word | ((target - (a + 4)) / 2) as u16,
        _ => word,
    };
    m.code(CODE, &[NOP; 16]);
    m.code(a, &[w, NOP]);
    m.code(target, &[0xAFFE, NOP]);
    // RTE pops PC then SR from R15.
    m.put32(0x2000, target);
    m.put32(0x2004, 0);
    let mut regs = Regs::default();
    regs.r[15] = 0x2000;
    regs.pr = target; // RTS
    regs.sr = 1; // T set: BT and BT/S are taken.
    let _ = run(&mut m, regs, false, hyp, target);
    m.log
        .iter()
        .take_while(|q| q.addr != target)
        .filter(|q| q.kind == BusKind::Fetch)
        .map(|q| q.addr + u32::from(q.size) - 2)
        .max()
        .unwrap()
        - a
}

#[test]
fn fetch_past_redirect_table() {
    // S-SH2 "Fetch past a redirect": last word fetched, relative to A.
    let d = Hypotheses::default();
    for (word, name, at0, at2) in [
        (0x8900u16, "BT", 6, 4),
        (0x8D00, "BT/S", 6, 4),
        (0xA000, "BRA", 2, 4),
        (0x000B, "RTS", 2, 4),
        (0x002B, "RTE", 2, 4),
    ] {
        assert_eq!(last_overrun_fetch(word, false, d), at0, "{name} at 4n");
        assert_eq!(last_overrun_fetch(word, true, d), at2, "{name} at 4n+2");
    }
    let rte1 = Hypotheses {
        u0180_branch_overrun: BranchOverrun::RteOverrunOne,
        ..d
    };
    assert_eq!(last_overrun_fetch(0x002B, false, rte1), 6);
    assert_eq!(last_overrun_fetch(0x002B, true, rte1), 4);
    assert_eq!(last_overrun_fetch(0xA000, false, rte1), 2);
    let none = Hypotheses {
        u0180_branch_overrun: BranchOverrun::NoBranchOverrun,
        ..d
    };
    for word in [0x8900u16, 0x8D00] {
        assert_eq!(last_overrun_fetch(word, false, none), 2);
        assert_eq!(last_overrun_fetch(word, true, none), 4);
    }
}

#[test]
fn irl_before_the_first_id_is_seen_by_it() {
    // The noise canceller samples every clock from reset (H fig. 5.9), so
    // a level asserted during the cold first fetch is qualified by the
    // first ID: with the fetch ending at 8 and IRL at 1 (visible at 6),
    // the first instruction is the one replaced (lockstep round 2, R6).
    let mut m = Mem::new(8);
    m.code(CODE, &[NOP; 16]);
    m.code(0x1800, &[NOP; 8]);
    m.put32(4 * 69, 0x1800);
    m.irl = vec![(1, 10)];
    let mut regs = Regs::default();
    regs.r[15] = 0x3000;
    let (a, _) = run_to_accept(&mut m, regs);
    assert_eq!((a.saved_pc, a.clock), (CODE, 8));
}

#[test]
fn slot_illegal_waits_for_the_drawn_slot_id() {
    // NOP; MOV.L @R1,R4; BRA; BRA (slot illegal). The load's MA is in the
    // first BRA's EX slot. That slot has no IF (fig. 7.82: the slot's ID
    // stalls there), so it does not split. The slot's ID and the
    // exception's next IF are in the following slot (fig. 7.97), and the
    // exception's first EX starts when that IF ends (round 2, R7).
    let cost = 6;
    let mut m = Mem::new(cost);
    m.code(CODE, &[NOP, 0x6412, 0xA000, 0xA000, NOP, NOP, NOP, NOP]);
    m.code(0x1800, &[NOP; 8]);
    m.put32(4 * 6, 0x1800);
    let mut regs = Regs::default();
    regs.r[1] = 0x2000;
    regs.r[15] = 0x3000;
    let r = run(&mut m, regs, false, Hypotheses::default(), 0x1800);
    let read = m
        .log
        .iter()
        .find(|q| q.kind == BusKind::Read && q.addr == 0x2000)
        .expect("load read");
    let read_end = read.start + u64::from(cost);
    let e = r
        .iter()
        .find(|x| matches!(x.kind, RetireKind::Exception { vector: 6 }))
        .expect("slot illegal");
    assert_eq!(e.ex_clock, read_end + u64::from(cost));
    let bra = r.iter().find(|x| x.pc == CODE + 4).expect("BRA retired");
    assert_eq!(
        bra.ex_clock, read.start,
        "the BRA's EX starts with the MA slot"
    );
}

#[test]
fn sts_mac_to_the_same_register_is_a_load_load_pair() {
    // P fig. 7.90: STS MACH/MACL,Rn is "the same as ordinary load
    // instructions", so §7.5's same-destination load/load exemption covers
    // STS MACH,R3; STS MACL,R3 (round 2, R8).
    let regs = Regs::default();
    let same = warm_states(
        &[NOP, NOP, 0x030A, 0x031A],
        regs,
        Hypotheses::default(),
        &[],
    );
    let other = warm_states(
        &[NOP, NOP, 0x030A, 0x041A],
        regs,
        Hypotheses::default(),
        &[],
    );
    assert_eq!(states(&same), states(&other));
}
