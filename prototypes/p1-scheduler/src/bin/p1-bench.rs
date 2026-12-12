// SPDX-License-Identifier: MPL-2.0
//! Host cost of the prototype scheduler. Not a hardware timing measurement.
//! Wall time is used only to time this process.
//!
//! Two observation modes:
//! * `hash` — streaming FNV-1a, no event log (`World::run_stats`)
//! * `bare` — no hash and no observation (`World::run_bare`)
//!
//! The production target is bare / fast.

#![forbid(unsafe_code)]

use p1_scheduler::program::{self, Action, Caps};
use p1_scheduler::tables::{TICKS_PER_SECOND_DEN, TICKS_PER_SECOND_NUM};
use p1_scheduler::{Composition, Config, MasterId, Mode, TieBreak, TimebaseKind, World};
use std::hint::black_box;
use std::time::Instant;

const SHARED: u64 = 40_000;

fn cpu_model() -> String {
    let text = std::fs::read_to_string("/proc/cpuinfo").unwrap_or_default();
    for line in text.lines() {
        if let Some(rest) = line.strip_prefix("model name") {
            return rest.trim_start_matches([' ', '\t', ':']).to_string();
        }
    }
    "unknown".into()
}

fn median(mut v: Vec<u128>) -> u128 {
    v.sort_unstable();
    v[v.len() / 2]
}

struct Sample {
    per_bus: u128,
    per_sec: u128,
    host_ns: u128,
    bus_actions: u64,
    private_actions: u64,
    shared: u64,
    general_steps: u64,
}

fn one(comp: Composition, tb: TimebaseKind, mode: Mode, bare: bool) -> Sample {
    let cfg = Config::generated(comp, tb, mode, 11, SHARED, TieBreak::MasterIdAsc);
    let start = Instant::now();
    let stats = if bare {
        World::new(cfg).run_bare().expect("bench run")
    } else {
        World::new(cfg).run_stats().expect("bench run")
    };
    let host_ns = start.elapsed().as_nanos();
    black_box(stats.hash);
    let per_bus = if stats.bus_actions == 0 {
        0
    } else {
        host_ns / stats.bus_actions as u128
    };
    let per_sec = if stats.last_md_tick == 0 {
        0
    } else {
        host_ns * TICKS_PER_SECOND_NUM / (stats.last_md_tick as u128 * TICKS_PER_SECOND_DEN)
    };
    Sample {
        per_bus,
        per_sec,
        host_ns,
        bus_actions: stats.bus_actions,
        private_actions: stats.private_actions,
        shared: stats.shared,
        general_steps: stats.general_steps,
    }
}

fn timed(comp: Composition, tb: TimebaseKind, mode: Mode, bare: bool) -> Sample {
    let _ = one(comp, tb, mode, bare);
    let mut runs = Vec::with_capacity(5);
    for _ in 0..5 {
        runs.push(one(comp, tb, mode, bare));
    }
    runs.sort_by_key(|s| s.host_ns);
    runs.swap_remove(2)
}

fn script_private(n: usize) -> u128 {
    let actions = vec![Action::sh2_hit(); n];
    let cfg = Config::generated(
        Composition::Md32x,
        TimebaseKind::Astra,
        Mode::Fast,
        1,
        1,
        TieBreak::MasterIdAsc,
    )
    .with_script(MasterId::M68k, vec![])
    .with_script(MasterId::Z80, vec![])
    .with_script(MasterId::Sh2M, actions)
    .with_script(MasterId::Sh2S, vec![]);
    let mut samples = Vec::new();
    for _ in 0..5 {
        let mut world = World::new(cfg.clone());
        let start = Instant::now();
        let stats = world.run_bare().expect("private");
        let ns = start.elapsed().as_nanos();
        black_box(stats.private_actions);
        samples.push(ns / stats.private_actions.max(1) as u128);
    }
    median(samples)
}

fn script_bus(n: u32) -> (u128, u64) {
    let m68k: Vec<_> = (0..n).map(|i| Action::m68k_bus(i, i)).collect();
    let z80: Vec<_> = (0..n).map(|i| Action::z80_banked(i, i)).collect();
    let cfg = Config::generated(
        Composition::Md,
        TimebaseKind::Astra,
        Mode::Fast,
        1,
        n as u64 * 2,
        TieBreak::MasterIdAsc,
    )
    .with_script(MasterId::M68k, m68k)
    .with_script(MasterId::Z80, z80);
    let mut samples = Vec::new();
    let mut buses = 0u64;
    for _ in 0..5 {
        let mut world = World::new(cfg.clone());
        let start = Instant::now();
        let stats = world.run_bare().expect("bus");
        let ns = start.elapsed().as_nanos();
        buses = stats.bus_actions;
        black_box(stats.shared);
        samples.push(if buses == 0 { 0 } else { ns / buses as u128 });
    }
    (median(samples), buses)
}

fn roll_ns(id: MasterId, caps: Caps, n: u64) -> u128 {
    let mut rng = program::master_seed(11, id);
    let mut z80 = true;
    let mut sub = true;
    let _ = program::roll(id, &mut rng, caps, &mut z80, &mut sub);
    let start = Instant::now();
    for _ in 0..n {
        black_box(program::roll(id, &mut rng, caps, &mut z80, &mut sub));
    }
    start.elapsed().as_nanos() / n as u128
}

fn main() {
    let quick = std::env::args().any(|a| a == "quick");
    println!("cpu: {}", cpu_model());
    println!(
        "threads: {}",
        std::thread::available_parallelism()
            .map(|n| n.get())
            .unwrap_or(0)
    );
    println!("shared events per run: {SHARED}");
    println!("astra rebase: off (threshold u64::MAX)");
    println!("repeats: 1 warmup + median of 5");
    if quick {
        println!("mode: quick (md astra fast bare + isolated)");
    }
    println!();
    if !quick {
        for (bare, label) in [(false, "hash"), (true, "bare")] {
            println!("## {label}");
            println!(
            "| composition | timebase | mode | ns/bus action | ns/emulated s | host ns | bus actions | private | shared | general |"
        );
            println!("|---|---|---|---:|---:|---:|---:|---:|---:|---:|");
            for comp in Composition::ALL {
                for tb in [TimebaseKind::Fable, TimebaseKind::Astra] {
                    for mode in [Mode::Fast, Mode::Exact] {
                        let s = timed(comp, tb, mode, bare);
                        println!(
                            "| {} | {} | {} | {} | {} | {} | {} | {} | {} | {} |",
                            comp.name(),
                            tb.name(),
                            mode.name(),
                            s.per_bus,
                            s.per_sec,
                            s.host_ns,
                            s.bus_actions,
                            s.private_actions,
                            s.shared,
                            s.general_steps
                        );
                    }
                }
            }
            println!();
        }
    } else {
        let s = timed(Composition::Md, TimebaseKind::Astra, Mode::Fast, true);
        println!(
            "md astra fast bare: {} ns/bus  host {}  bus {}  private {}  general {}",
            s.per_bus, s.host_ns, s.bus_actions, s.private_actions, s.general_steps
        );
    }

    let priv_n = 100_000usize;
    let priv_ns = script_private(priv_n);
    let (bus_ns, bus_count) = script_bus(20_000);
    println!("## isolated (astra, fast, bare, no generator)");
    println!("| workload | ns/step | steps |");
    println!("|---|---:|---:|");
    println!("| scripted SH-2 hits | {priv_ns} | {priv_n} |");
    println!("| scripted 68000+Z80 bus | {bus_ns} | {bus_count} |");
    println!();

    let n = 200_000u64;
    let md = Caps {
        sh2: false,
        cd: false,
        dma: true,
    };
    let full = Caps {
        sh2: true,
        cd: true,
        dma: true,
    };
    println!("## generator only (roll, median-of-one after warmup)");
    println!("| master | caps | ns/roll |");
    println!("|---|---|---:|");
    for (id, caps, name) in [
        (MasterId::M68k, md, "md"),
        (MasterId::Z80, md, "md"),
        (MasterId::Sh2M, full, "full"),
        (MasterId::Sub, full, "full"),
        (MasterId::M68k, full, "full"),
    ] {
        // Median of 5 so a hiccup does not land in the table.
        let mut v = Vec::new();
        for _ in 0..5 {
            v.push(roll_ns(id, caps, n));
        }
        println!("| {} | {name} | {} |", id_name(id), median(v));
    }
}

fn id_name(id: MasterId) -> &'static str {
    match id {
        MasterId::M68k => "68000",
        MasterId::Z80 => "z80",
        MasterId::Sub => "sub",
        MasterId::Sh2M => "sh2",
        MasterId::Sh2S => "sh2s",
        MasterId::Dma => "dma",
    }
}
