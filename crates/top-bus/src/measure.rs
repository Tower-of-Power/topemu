// SPDX-License-Identifier: MPL-2.0
//! Measurement only, never merged: what the processors of a field do.
//!
//! A pass of a loop is idle when the program comes back to the same
//! backward target with the same registers and made no store in between.
//! It is a counted wait when exactly one register changed and no store was
//! made, with or without reads. Everything else is work.
extern crate std;
use alloc::collections::BTreeMap;
use alloc::{format, string::String, vec::Vec};
use std::sync::Mutex;

pub const REGS: usize = 24;
pub const UNITS: usize = 16;
pub type Regs = [u32; REGS];

#[derive(Clone, Copy)]
struct Head {
    pc: u32,
    regs: Regs,
    stores: u64,
    steps: u64,
    loads: u64,
    at: u64,
}

#[derive(Clone, Copy, Default)]
struct LoopRow {
    passes: u64,
    steps: u64,
    ticks: u64,
    read: u32,
    last: u32,
}

#[derive(Default)]
struct Unit {
    heads: [Option<Head>; 4],
    next: usize,
    steps: u64,
    loads: u64,
    stores: u64,
    last_load: u32,
    settled: u64,
    settled_at: u64,
    // Per class: 0 idle without reads, 1 idle with reads, 2 counted without
    // reads, 3 counted with reads.
    class: [(u64, u64); 4],
    loops: BTreeMap<(u32, u8), LoopRow>,
    regions: BTreeMap<(u32, bool), u64>,
}

struct State {
    units: [Unit; UNITS],
    counts: BTreeMap<&'static str, u64>,
    spans: BTreeMap<(&'static str, u64), u64>,
}

static STATE: Mutex<Option<State>> = Mutex::new(None);

fn with(f: impl FnOnce(&mut State)) {
    let mut guard = STATE.lock().unwrap();
    f(guard.get_or_insert_with(|| State {
        units: core::array::from_fn(|_| Unit::default()),
        counts: BTreeMap::new(),
        spans: BTreeMap::new(),
    }));
}

/// A named counter.
pub fn count(name: &'static str, n: u64) {
    with(|s| *s.counts.entry(name).or_default() += n);
}

/// A named histogram.
pub fn span(name: &'static str, n: u64) {
    with(|s| *s.spans.entry((name, n)).or_default() += 1);
}

/// A data read of a program. Literals of the program itself are left out.
pub fn load(unit: u8, address: u32, region: u32) {
    with(|s| {
        let u = &mut s.units[usize::from(unit)];
        u.loads += 1;
        u.last_load = address;
        *u.regions.entry((region, false)).or_default() += 1;
    });
}

pub fn store(unit: u8, _address: u32, region: u32) {
    with(|s| {
        let u = &mut s.units[usize::from(unit)];
        u.stores += 1;
        *u.regions.entry((region, true)).or_default() += 1;
    });
}

/// One instruction retired, and the program goes on at `to`.
pub fn step(unit: u8, from: u32, to: u32, at: u64, regs: impl FnOnce() -> Regs) {
    with(|s| {
        let u = &mut s.units[usize::from(unit)];
        u.steps += 1;
        if to > from {
            return;
        }
        let head = Head {
            pc: to,
            regs: regs(),
            stores: u.stores,
            steps: u.steps,
            loads: u.loads,
            at,
        };
        let Some(slot) = u
            .heads
            .iter()
            .position(|h| h.is_some_and(|h| h.pc == to))
        else {
            u.heads[u.next] = Some(head);
            u.next = (u.next + 1) % 4;
            return;
        };
        let old = u.heads[slot].replace(head).unwrap();
        let changed = old.regs.iter().zip(&head.regs).filter(|(a, b)| a != b);
        let changed = changed.count();
        if old.stores != head.stores || changed > 1 {
            return;
        }
        let read = old.loads != head.loads;
        let class = 2 * u8::from(changed == 1) + u8::from(read);
        let steps = head.steps - old.steps.max(u.settled);
        let ticks = at.saturating_sub(old.at.max(u.settled_at));
        u.settled = head.steps;
        u.settled_at = at;
        u.class[usize::from(class)].0 += steps;
        u.class[usize::from(class)].1 += ticks;
        let row = u.loops.entry((to, class)).or_default();
        row.passes += 1;
        row.steps += steps;
        row.ticks += ticks;
        row.last = from;
        if read {
            row.read = u.last_load;
        }
    });
}

/// Print what was counted since the last call, and start again.
#[must_use]
pub fn take(label: &str) -> String {
    let mut out = String::new();
    with(|s| {
        for (i, u) in s.units.iter_mut().enumerate() {
            if u.steps == 0 {
                continue;
            }
            out += &format!("{label} unit={i} steps={}", u.steps);
            for (name, (steps, ticks)) in ["idle", "poll", "delay", "scan"].iter().zip(u.class) {
                out += &format!(" {name}={steps}/{ticks}t");
            }
            out += "\n";
            let mut rows: Vec<_> = core::mem::take(&mut u.loops).into_iter().collect();
            rows.sort_by_key(|(_, r)| core::cmp::Reverse(r.steps));
            for ((pc, class), r) in rows.into_iter().take(10) {
                out += &format!(
                    "{label} unit={i} loop={pc:08x}..{:08x} class={class} passes={} steps={} ticks={} read={:08x}\n",
                    r.last, r.passes, r.steps, r.ticks, r.read
                );
            }
            for ((region, write), n) in core::mem::take(&mut u.regions) {
                out += &format!(
                    "{label} unit={i} {} region={region:08x} n={n}\n",
                    if write { "store" } else { "load" }
                );
            }
            // The heads stay valid: only their counters start again.
            for head in u.heads.iter_mut().flatten() {
                head.steps = 0;
            }
            u.steps = 0;
            u.settled = 0;
            u.class = Default::default();
        }
        for (name, n) in core::mem::take(&mut s.counts) {
            out += &format!("{label} count {name}={n}\n");
        }
        for ((name, n), times) in core::mem::take(&mut s.spans) {
            out += &format!("{label} span {name}[{n}]={times}\n");
        }
    });
    out
}
