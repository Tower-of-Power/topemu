// SPDX-License-Identifier: MPL-2.0
//! Ordering tests. Numbers that name a tick or a sub-edge are consequences of
//! the placeholder tables in `tables.rs`, not measurements.

use crate::program::Action;
use crate::tables::{M68K_BUS_CLOCKS, M68K_CLOCK_TICKS, REFRESH_PERIOD_TICKS, REFRESH_STALL_TICKS};
use crate::time::{TimePoint, TimebaseKind};
use crate::*;

fn run(cfg: Config) -> Vec<Event> {
    World::new(cfg)
        .run()
        .unwrap_or_else(|e| panic!("run failed: {e}"))
}

fn assert_same(left: &[Event], right: &[Event], what: &str) {
    if let Some(m) = first_mismatch(left, right) {
        panic!(
            "{what}: mismatch at {} fields {:?} left {:?} right {:?}",
            m.index, m.fields, m.left, m.right
        );
    }
}

fn lockstep(cfg: Config, what: &str) {
    let fast = run(cfg.clone().with_mode(Mode::Fast));
    let exact = run(cfg.with_mode(Mode::Exact));
    assert_same(&fast, &exact, what);
}

fn scripted_pair(tie: TieBreak, tb: TimebaseKind) -> Config {
    Config::generated(Composition::Md, tb, Mode::Fast, 1, 8, tie)
        .with_script(MasterId::M68k, vec![Action::m68k_bus(0, 0)])
        .with_script(MasterId::Z80, vec![Action::z80_banked(0, 0)])
}

#[test]
fn hash_empty_is_fnv_offset() {
    assert_eq!(hash_events(&[]), 0xcbf2_9ce4_8422_2325);
}

#[test]
fn u0059_same_edge_winner_follows_the_configured_id_order() {
    // Both request the 68000 bus at edge 0. Ascending ids give the cycle to
    // the 68000. Descending ids give it to the Z80. U-0059 is unmeasured;
    // this only proves the tie-break is the thing that moves.
    for tb in [TimebaseKind::Fable, TimebaseKind::Astra] {
        let asc = run(scripted_pair(TieBreak::MasterIdAsc, tb));
        let desc = run(scripted_pair(TieBreak::MasterIdDesc, tb));
        assert_eq!(asc.len(), 2, "{tb:?}");
        assert_eq!(desc.len(), 2, "{tb:?}");
        assert_eq!(asc[0].master, MasterId::M68k);
        assert_eq!(asc[0].grant, TimePoint::md(0));
        assert_eq!(asc[0].end, TimePoint::md(4 * M68K_CLOCK_TICKS));
        assert_eq!(asc[1].master, MasterId::Z80);
        assert_eq!(asc[1].grant, TimePoint::md(90));
        assert_eq!(asc[1].end, TimePoint::md(90 + 8 * 45));

        assert_eq!(desc[0].master, MasterId::Z80);
        assert_eq!(desc[0].grant, TimePoint::md(0));
        assert_eq!(desc[0].end, TimePoint::md(8 * 45));
        assert_eq!(desc[1].master, MasterId::M68k);
        assert_eq!(desc[1].grant, TimePoint::md(378));
        assert_eq!(desc[1].end, TimePoint::md(378 + 4 * M68K_CLOCK_TICKS));

        lockstep(scripted_pair(TieBreak::MasterIdAsc, tb), "u0059 asc");
        lockstep(scripted_pair(TieBreak::MasterIdDesc, tb), "u0059 desc");
    }
    let f = run(scripted_pair(TieBreak::MasterIdAsc, TimebaseKind::Fable));
    let a = run(scripted_pair(TieBreak::MasterIdAsc, TimebaseKind::Astra));
    assert_same(&f, &a, "md-only timebases");
}

#[test]
fn fable_false_tie_orders_sub_ahead_of_an_earlier_md_tick() {
    // MD tick 12 and sub-edge 1. Fable floors both to tick 12 and the
    // descending id order lets the sub-CPU go first. Astra sees tick 12 as
    // earlier (12*44 = 528 < 567) and runs the 68000 first.
    for tb in [TimebaseKind::Fable, TimebaseKind::Astra] {
        let cfg = Config::generated(
            Composition::MdMcd,
            tb,
            Mode::Fast,
            1,
            4,
            TieBreak::MasterIdDesc,
        )
        .with_script(MasterId::M68k, vec![Action::m68k_ga(0, 0)])
        .with_script(MasterId::Z80, vec![])
        .with_script(MasterId::Sub, vec![Action::sub_ga()])
        .with_start(MasterId::M68k, 12)
        .with_start(MasterId::Sub, 1);
        lockstep(cfg.clone(), "false tie");
        let log = run(cfg);
        let expect = if tb == TimebaseKind::Fable {
            MasterId::Sub
        } else {
            MasterId::M68k
        };
        assert_eq!(log[0].master, expect, "{tb:?} log {log:?}");
    }
}

#[test]
fn fable_grants_an_md_cycle_one_tick_early_while_astra_ceil_waits() {
    // Sub Word RAM occupancy ends on sub-edge 1 (exact 12 + 39/44 ticks).
    // The 68000, phase 12 quantum 21, may take the bus at tick 12 under
    // Fable and at tick 33 under Astra.
    for tb in [TimebaseKind::Fable, TimebaseKind::Astra] {
        let cfg = Config::generated(
            Composition::MdMcd,
            tb,
            Mode::Fast,
            1,
            4,
            TieBreak::MasterIdAsc,
        )
        .with_script(MasterId::M68k, vec![Action::m68k_word(0x10, 1)])
        .with_script(MasterId::Z80, vec![])
        .with_script(
            MasterId::Sub,
            vec![Action::sub_word(0x20, 2).with_clocks(1)],
        )
        .with_start(MasterId::M68k, 12);
        lockstep(cfg.clone(), "grant early");
        let log = run(cfg);
        assert_eq!(log[0].master, MasterId::Sub, "{tb:?}");
        let m68k = log.iter().find(|e| e.master == MasterId::M68k).unwrap();
        let grant = if tb == TimebaseKind::Fable { 12 } else { 33 };
        assert_eq!(m68k.grant, TimePoint::md(grant), "{tb:?} {m68k:?}");
    }
}

#[test]
fn refresh_placeholder_stalls_when_an_md_interval_crosses_the_period() {
    let start = REFRESH_PERIOD_TICKS - M68K_CLOCK_TICKS;
    let bare = start + M68K_BUS_CLOCKS as u64 * M68K_CLOCK_TICKS;
    let stalled = bare + REFRESH_STALL_TICKS;
    for tb in [TimebaseKind::Fable, TimebaseKind::Astra] {
        let cfg = Config::generated(Composition::Md, tb, Mode::Fast, 1, 2, TieBreak::MasterIdAsc)
            .with_script(MasterId::M68k, vec![Action::m68k_bus(0, 0)])
            .with_script(MasterId::Z80, vec![])
            .with_start(MasterId::M68k, start);
        let log = run(cfg);
        assert_eq!(log[0].grant, TimePoint::md(start));
        assert_eq!(log[0].end, TimePoint::md(stalled), "{tb:?}");
    }
}

#[test]
fn private_hits_do_not_occupy_the_sdram_bus_or_delay_the_68000() {
    let mut hits = vec![Action::sh2_hit(); 30];
    hits.push(Action::sh2_sample(MasterId::Sh2M));
    let mut slave = vec![Action::sh2_hit(); 30];
    slave.push(Action::sh2_sample(MasterId::Sh2S));
    for tb in [TimebaseKind::Fable, TimebaseKind::Astra] {
        let cfg = Config::generated(
            Composition::Md32x,
            tb,
            Mode::Fast,
            3,
            20,
            TieBreak::MasterIdAsc,
        )
        .with_script(
            MasterId::M68k,
            (0..6).map(|i| Action::m68k_bus(i, i)).collect(),
        )
        .with_script(MasterId::Z80, vec![])
        .with_script(MasterId::Sh2M, hits.clone())
        .with_script(MasterId::Sh2S, slave.clone());
        lockstep(cfg.clone(), "private hits");
        let log = run(cfg.clone());
        assert!(
            log.iter().all(|e| e.resource != ResourceId::SdramBus),
            "{log:?}"
        );
        assert_eq!(log[0].master, MasterId::M68k);
        assert_eq!(log[0].grant, TimePoint::md(0));
        let mut stats = World::new(cfg);
        let s = stats.run_stats().unwrap();
        assert!(s.private_actions >= 60, "{}", s.private_actions);
    }
}

#[test]
fn z80_bus_request_stalls_then_resumes() {
    // Internal cycles do not need the 68000 bus, so the Z80 is eligible while
    // BUSREQ is held. A banked stream can miss the window entirely: the 68000
    // keeps the bus until after it has already released BUSREQ.
    // The stall is one log event (grant == end, line resource) and does not
    // consume the pending op. Line writes become visible to later-ordered
    // actions at the writer's grant edge.
    let m68k = vec![
        Action::m68k_bus(1, 1).busreq_z80(true),
        Action::m68k_bus(2, 2),
        Action::m68k_bus(3, 3),
        Action::m68k_bus(4, 4).busreq_z80(false),
        Action::m68k_bus(5, 5),
    ];
    let z80: Vec<_> = (0..6u32).map(Action::z80_internal).collect();
    for tb in [TimebaseKind::Fable, TimebaseKind::Astra] {
        let cfg = Config::generated(
            Composition::Md,
            tb,
            Mode::Fast,
            1,
            40,
            TieBreak::MasterIdAsc,
        )
        .with_script(MasterId::M68k, m68k.clone())
        .with_script(MasterId::Z80, z80.clone());
        lockstep(cfg.clone(), "busreq");
        let log = run(cfg);
        let z80_events: Vec<_> = log.iter().filter(|e| e.master == MasterId::Z80).collect();
        assert!(z80_events.len() > 1, "{log:?}");
        let stall = z80_events.iter().find(|e| {
            e.resource == ResourceId::Z80Lines && e.grant == e.end && e.data & (1 << 30) != 0
        });
        assert!(stall.is_some(), "no stall event in {z80_events:?}");
        let resumed = z80_events
            .iter()
            .any(|e| e.grant != e.end && e.data & (1 << 30) == 0);
        assert!(
            resumed,
            "Z80 did not resume after BUSREQ cleared {z80_events:?}"
        );
    }
}

#[test]
fn phase_sweep_md_bus_contention() {
    // lcm(21, 45) = 315. Phases 0..314 are one full relative period.
    let m68k: Vec<_> = (0..24).map(|i| Action::m68k_bus(i, i)).collect();
    let z80: Vec<_> = (0..24).map(|i| Action::z80_banked(i, i)).collect();
    let mut grants = Vec::new();
    for phase in 0..315u64 {
        let base = Config::generated(
            Composition::Md,
            TimebaseKind::Fable,
            Mode::Fast,
            1,
            48,
            TieBreak::MasterIdAsc,
        )
        .with_script(MasterId::M68k, m68k.clone())
        .with_script(MasterId::Z80, z80.clone())
        .with_start(MasterId::Z80, phase);
        let f_fast = run(base.clone());
        let f_exact = run(base.with_mode(Mode::Exact));
        let a_cfg = Config::generated(
            Composition::Md,
            TimebaseKind::Astra,
            Mode::Fast,
            1,
            48,
            TieBreak::MasterIdAsc,
        )
        .with_script(MasterId::M68k, m68k.clone())
        .with_script(MasterId::Z80, z80.clone())
        .with_start(MasterId::Z80, phase);
        let a_fast = run(a_cfg.clone());
        let a_exact = run(a_cfg.with_mode(Mode::Exact));
        assert_same(&f_fast, &f_exact, &format!("phase {phase} fable"));
        assert_same(&a_fast, &a_exact, &format!("phase {phase} astra"));
        assert_same(&f_fast, &a_fast, &format!("phase {phase} timebase"));
        let g = f_fast
            .iter()
            .find(|e| e.master == MasterId::Z80)
            .unwrap()
            .grant
            .edge;
        grants.push(g);
    }
    let mut uniq = grants.clone();
    uniq.sort_unstable();
    uniq.dedup();
    assert!(
        uniq.len() > 1,
        "Z80 grant did not move across the sweep: {uniq:?}"
    );
}

#[test]
fn phase_sweep_cd_fast_matches_exact() {
    let m68k: Vec<_> = (0..12).map(|i| Action::m68k_word(i, i)).collect();
    let z80: Vec<_> = (0..8).map(|i| Action::z80_internal(i)).collect();
    let sub: Vec<_> = (0..12).map(|i| Action::sub_word(i, i)).collect();
    for phase in 0..44u64 {
        for cd_phase in [0u64, 1, 21, 43] {
            for tb in [TimebaseKind::Fable, TimebaseKind::Astra] {
                let cfg = Config::generated(
                    Composition::MdMcd,
                    tb,
                    Mode::Fast,
                    2,
                    30,
                    TieBreak::MasterIdAsc,
                )
                .with_script(MasterId::M68k, m68k.clone())
                .with_script(MasterId::Z80, z80.clone())
                .with_script(MasterId::Sub, sub.clone())
                .with_start(MasterId::Sub, phase)
                .with_cd_phase(cd_phase);
                lockstep(cfg, &format!("cd phase {phase} shift {cd_phase} {tb:?}"));
            }
        }
    }
}

#[test]
fn lockstep_fuzz_and_md_timebases_agree() {
    for seed in 0..12u64 {
        for comp in Composition::ALL {
            for tb in [TimebaseKind::Fable, TimebaseKind::Astra] {
                let cfg = Config::generated(comp, tb, Mode::Fast, seed, 200, TieBreak::MasterIdAsc);
                lockstep(cfg, &format!("fuzz {comp:?} {tb:?} seed {seed}"));
            }
            if !comp.has_cd() {
                let f = run(Config::generated(
                    comp,
                    TimebaseKind::Fable,
                    Mode::Fast,
                    seed,
                    200,
                    TieBreak::MasterIdAsc,
                ));
                let a = run(Config::generated(
                    comp,
                    TimebaseKind::Astra,
                    Mode::Fast,
                    seed,
                    200,
                    TieBreak::MasterIdAsc,
                ));
                assert_same(&f, &a, &format!("md crystal {comp:?} seed {seed}"));
            }
        }
    }
}

fn dma_script(comp: Composition, tb: TimebaseKind, mode: Mode) -> Config {
    let mut m68k = vec![Action::m68k_bus(1, 1), Action::m68k_bus(2, 2).arm_dma(10)];
    for i in 0..16u32 {
        m68k.push(Action::m68k_bus(0x100 + i, i));
    }
    let z80: Vec<_> = (0..16u32).map(|i| Action::z80_banked(i, i)).collect();
    let mut cfg = Config::generated(comp, tb, mode, 9, 10_000, TieBreak::MasterIdAsc)
        .with_script(MasterId::M68k, m68k)
        .with_script(MasterId::Z80, z80);
    if comp.has_sh2() {
        let mut sh_m = vec![Action::sh2_hit(); 8];
        sh_m.push(Action::sh2_miss(MasterId::Sh2M, 0x40));
        sh_m.push(Action::sh2_sample(MasterId::Sh2M));
        sh_m.push(Action::sh2_write(MasterId::Sh2M, 0x44, 7));
        let mut sh_s = vec![Action::sh2_hit(); 8];
        sh_s.push(Action::sh2_miss(MasterId::Sh2S, 0x80));
        sh_s.push(Action::sh2_sample(MasterId::Sh2S));
        cfg = cfg
            .with_script(MasterId::Sh2M, sh_m)
            .with_script(MasterId::Sh2S, sh_s);
    }
    if comp.has_cd() {
        let sub = vec![
            Action::sub_local(),
            Action::sub_word(1, 1),
            Action::sub_sample(),
            Action::sub_local(),
            Action::sub_word(2, 2),
            Action::sub_ga(),
        ];
        cfg = cfg.with_script(MasterId::Sub, sub);
    }
    cfg
}

fn resume_matches(cfg: &Config, mut pred: impl FnMut(&World, &[Event]) -> bool, label: &str) {
    let full = run(cfg.clone());
    let mut w = World::new(cfg.clone());
    let mut pre = Vec::new();
    let snap = loop {
        if pred(&w, &pre) {
            break w.snap();
        }
        match w.step().unwrap_or_else(|e| panic!("{label}: {e}")) {
            Step::Logged(e) => pre.push(e),
            Step::Silent => {}
            Step::Done => panic!(
                "{label}: stream ended before the cut ({} events)",
                pre.len()
            ),
        }
    };
    let mut restored = World::restore(cfg, &snap).unwrap_or_else(|e| panic!("{label}: {e}"));
    assert_eq!(
        restored.snap().bytes,
        snap.bytes,
        "{label}: snap round trip"
    );
    let rest = restored.run().unwrap_or_else(|e| panic!("{label}: {e}"));
    let mut got = pre;
    got.extend(rest);
    assert_same(&full, &got, label);
}

#[test]
fn savestate_mid_dma_and_later_cut() {
    for comp in Composition::ALL {
        for tb in [TimebaseKind::Fable, TimebaseKind::Astra] {
            for mode in [Mode::Fast, Mode::Exact] {
                let cfg = dma_script(comp, tb, mode);
                let label = format!("savestate {comp:?} {tb:?} {mode:?}");
                resume_matches(
                    &cfg,
                    |w, _| {
                        w.cycle_in_insn(MasterId::M68k) == 2
                            && w.dma_inflight()
                            && w.dma_beats_left() > 0
                            && w.dma_beats_left() < 10
                    },
                    &format!("{label} mid-dma"),
                );
                resume_matches(&cfg, |_, pre| pre.len() == 12, &format!("{label} later"));
            }
        }
    }
}

#[test]
fn determinism_two_runs_share_a_hash() {
    for seed in [0u64, 1, 99] {
        for comp in Composition::ALL {
            for tb in [TimebaseKind::Fable, TimebaseKind::Astra] {
                let cfg = Config::generated(comp, tb, Mode::Fast, seed, 180, TieBreak::MasterIdAsc);
                let mut a = World::new(cfg.clone());
                let mut b = World::new(cfg);
                let sa = a.run_stats().unwrap();
                let sb = b.run_stats().unwrap();
                assert_eq!(sa.hash, sb.hash, "{comp:?} {tb:?} {seed}");
                let log = World::new(Config::generated(
                    comp,
                    tb,
                    Mode::Fast,
                    seed,
                    180,
                    TieBreak::MasterIdAsc,
                ))
                .run()
                .unwrap();
                assert_eq!(sa.hash, hash_events(&log));
                assert_eq!(sa.shared, sb.shared);
            }
        }
    }
}

#[test]
fn injected_grant_is_detected_and_localised() {
    for comp in Composition::ALL {
        for tb in [TimebaseKind::Fable, TimebaseKind::Astra] {
            let clean = Config::generated(comp, tb, Mode::Fast, 5, 120, TieBreak::MasterIdAsc);
            let zero = clean.clone().with_perturb(Perturb {
                bus: BusId::Md,
                nth: 5,
                extra_edges: 0,
            });
            assert_same(&run(clean.clone()), &run(zero), "zero extra");
            let dirty = clean.clone().with_mode(Mode::Exact).with_perturb(Perturb {
                bus: BusId::Md,
                nth: 5,
                extra_edges: 21,
            });
            let left = run(clean);
            let right = run(dirty);
            let mm = first_mismatch(&left, &right)
                .unwrap_or_else(|| panic!("grant error was not detected {comp:?} {tb:?}"));
            assert!(
                mm.fields.contains(&"end"),
                "{comp:?} {tb:?} fields {:?} at {}",
                mm.fields,
                mm.index
            );
            assert_eq!(mm.left.master, mm.right.master, "{comp:?} {tb:?}");
            assert_eq!(mm.left.grant, mm.right.grant, "{comp:?} {tb:?}");
            assert_eq!(mm.left.resource, ResourceId::MdBus);
            let prior = left[..mm.index]
                .iter()
                .filter(|e| e.resource == ResourceId::MdBus)
                .count();
            assert_eq!(prior, 5, "{comp:?} {tb:?} prior md grants");
        }
    }
}

#[test]
fn astra_rebase_does_not_change_the_log() {
    let plain_cfg = Config::generated(
        Composition::Md32xMcd,
        TimebaseKind::Astra,
        Mode::Fast,
        7,
        1500,
        TieBreak::MasterIdAsc,
    );
    let plain = run(plain_cfg.clone());
    let low = plain_cfg.clone().with_threshold(2_000);
    let rebasing = run(low.clone());
    assert_same(&plain, &rebasing, "rebase invariance");
    let stats = World::new(low).run_stats().unwrap();
    assert!(stats.rebases > 0, "expected a rebase, got {stats:?}");
    let exact = plain_cfg.with_mode(Mode::Exact).with_threshold(2_000);
    lockstep(exact, "rebase lockstep");
}
