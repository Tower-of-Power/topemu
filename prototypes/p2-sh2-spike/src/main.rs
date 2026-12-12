// SPDX-License-Identifier: MPL-2.0

mod arena;
mod kernels;
mod pair;
mod sh2;

use std::hint::black_box;
use std::time::Instant;

use arena::{Arena, BLOCK_BYTES};
use pair::{EXACT, FAST};

const RUNS: usize = 9;
const CLOCKS: u64 = 2_301_136;
const FRAMES: usize = 512;

fn nanos(start: Instant) -> u64 {
    start.elapsed().as_nanos().try_into().unwrap()
}

fn bench_pair() {
    println!("pair\tmode\tkernel\trun\tclocks\thost_ns\tinsns\tsh2_bus\tstub_bus");
    for (kernel, name) in kernels::NAMES.iter().enumerate() {
        let mut expected = None;
        // Alternate tables within each workload to spread clock/thermal drift.
        for run in 0..=RUNS {
            for (mode, table) in [("exact", &EXACT), ("fast", &FAST)] {
                let mut pair = kernels::build(kernel);
                let begin = Instant::now();
                pair.run::<false>(black_box(table), black_box(CLOCKS));
                let elapsed = nanos(begin);
                let counts = black_box(&pair).counts();
                assert_eq!(counts, *expected.get_or_insert(counts));
                if run > 0 {
                    println!(
                        "pair\t{mode}\t{name}\t{run}\t{CLOCKS}\t{elapsed}\t{}\t{}\t{}",
                        counts.insns, counts.sh2_bus, counts.stub_bus
                    );
                }
            }
        }
    }
}

#[derive(Clone, Copy)]
enum Dirty {
    Hot,
    Sparse(usize),
    Stream,
    Framebuffer,
    Bulk,
}

const PATTERNS: [(&str, Dirty); 7] = [
    ("hot-word", Dirty::Hot),
    ("sparse-1pct", Dirty::Sparse(4)),
    ("sparse-10pct", Dirty::Sparse(38)),
    ("sparse-25pct", Dirty::Sparse(94)),
    ("sdram-64k", Dirty::Stream),
    ("framebuffer-128k", Dirty::Framebuffer),
    ("bulk-512k", Dirty::Bulk),
];

impl Dirty {
    fn write<const PAGE: usize, const STAMP: bool>(self, arena: &mut Arena<PAGE>, frame: usize) {
        let value = (frame as u8).wrapping_add(1);
        arena.write_scalar(frame);
        match self {
            Self::Hot => arena.write::<STAMP>(64 * 1024 + 16, 4, value),
            Self::Sparse(n) => {
                for i in 0..n {
                    // Permutation of the 376 4 KiB buckets. Both page sizes
                    // see identical word addresses, with rotating ring coverage.
                    let bucket = ((frame * n + i) * 137) % (BLOCK_BYTES / 4096);
                    arena.write::<STAMP>(bucket * 4096 + 1024, 4, value);
                }
            }
            Self::Stream => {
                let start = (frame & 3) * 64 * 1024;
                // Word stores exercise the per-store barrier.
                for i in (start..start + 64 * 1024).step_by(4) {
                    arena.write::<STAMP>(i, 4, value);
                }
            }
            Self::Framebuffer => {
                let start = (256 + (frame & 1) * 128) * 1024;
                arena.write::<STAMP>(start, 128 * 1024, value);
            }
            Self::Bulk => arena.write::<STAMP>(512 * 1024, 512 * 1024, value),
        }
    }
}

#[derive(Default)]
struct Samples {
    ns: Vec<u64>,
    bytes: usize,
}

impl Samples {
    fn record(&mut self, elapsed: u64, bytes: usize) {
        self.ns.push(elapsed);
        self.bytes += bytes;
    }

    fn print(mut self, page: usize, pattern: &str, case: &str, run: usize, op: &str) {
        self.ns.sort_unstable();
        let n = self.ns.len();
        let p50 = self.ns[n / 2];
        let p99 = self.ns[(n * 99).div_ceil(100) - 1];
        let max = self.ns[n - 1];
        let total: u64 = self.ns.iter().sum();
        println!(
            "arena\t{page}\t{pattern}\t{case}\t{op}\t{run}\t{n}\t{total}\t{p50}\t{p99}\t{max}\t{}",
            self.bytes
        );
    }
}

fn snapshots<const PAGE: usize, const SLOTS: usize>(
    name: &str,
    pattern: Dirty,
    full: bool,
    run: usize,
) {
    let mut arena = Arena::<PAGE>::new(SLOTS);
    arena.write::<true>(0, BLOCK_BYTES, 0xa5);
    for id in 0..SLOTS {
        arena.save(id, true);
    }
    // Warm the rotation before sampling, with all nine slots resident.
    for frame in 0..SLOTS {
        pattern.write::<PAGE, true>(&mut arena, frame);
        arena.save(frame, full);
    }
    let mut save = Samples::default();
    let mut load = Samples::default();
    let mut round_trip = Samples::default();
    for frame in SLOTS..FRAMES + SLOTS {
        let id = frame % SLOTS;
        pattern.write::<PAGE, true>(&mut arena, frame);
        let begin = Instant::now();
        let bytes = arena.save(id, full);
        let saved_ns = nanos(begin);
        save.record(saved_ns, bytes);
        if SLOTS == 1 {
            // Speculative writes before restoring the retained state.
            pattern.write::<PAGE, true>(&mut arena, frame + 1);
            let begin = Instant::now();
            let restored = arena.load(id, full);
            let elapsed = nanos(begin);
            load.record(elapsed, restored);
            round_trip.record(elapsed + saved_ns, bytes + restored);
        }
        black_box(&arena);
    }
    if run > 0 {
        let case = match (full, SLOTS) {
            (true, 1) => "full",
            (true, _) => "full-ring9",
            (false, 1) => "single",
            (false, _) => "ring9",
        };
        save.print(PAGE, name, case, run, "save");
        if SLOTS == 1 {
            load.print(PAGE, name, case, run, "load");
            round_trip.print(PAGE, name, case, run, "sum");
        }
    }
}

fn barrier<const PAGE: usize, const STAMP: bool>(run: usize) {
    let mut arena = Arena::<PAGE>::new(0);
    let mut sample = Samples::default();
    for frame in 0..FRAMES {
        let begin = Instant::now();
        Dirty::Stream.write::<PAGE, STAMP>(&mut arena, black_box(frame));
        black_box(&arena);
        sample.record(nanos(begin), 64 * 1024);
    }
    if run > 0 {
        sample.print(
            PAGE,
            "sdram-64k",
            if STAMP { "stamped" } else { "unstamped" },
            run,
            "write",
        );
    }
}

fn arena_run<const PAGE: usize>(run: usize) {
    snapshots::<PAGE, 1>("full", Dirty::Hot, true, run);
    snapshots::<PAGE, 9>("full", Dirty::Hot, true, run);
    for (name, pattern) in PATTERNS {
        snapshots::<PAGE, 1>(name, pattern, false, run);
        snapshots::<PAGE, 9>(name, pattern, false, run);
    }
    barrier::<PAGE, false>(run);
    barrier::<PAGE, true>(run);
}

fn bench_arena() {
    println!(
        "arena\tpage\tpattern\tcase\top\trun\tframes\ttotal_ns\tp50_ns\tp99_ns\tmax_ns\tbytes"
    );
    for run in 0..=RUNS {
        arena_run::<1024>(run);
        arena_run::<4096>(run);
    }
}

fn main() {
    match std::env::args().nth(1).as_deref() {
        None => {
            bench_pair();
            bench_arena();
        }
        Some("p2") => bench_pair(),
        Some("p3") => bench_arena(),
        _ => {
            eprintln!("usage: p2-sh2-spike [p2|p3]");
            std::process::exit(2);
        }
    }
}
