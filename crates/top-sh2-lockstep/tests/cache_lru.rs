// SPDX-License-Identifier: MPL-2.0
//! Directed cache-LRU cases (prior discussion) and a cache-heavy fuzz that runs
//! in the ordinary test suite.
//!
//! The rule under test is H §8.4.5: "the LRU information is rewritten when
//! a cache hit occurs during a read, when a cache hit occurs during a
//! write, and when replacement occurs after a cache miss". TAS.B reads
//! around the cache and then writes with a tag compare (H §8.4.4, fig.
//! 8.7), so its write hit is an ordinary write hit and moves the way to
//! most recently used. MAC.W and MAC.L operand reads are ordinary reads
//! (P §6, MAC; H §8 names no exception). See S-SH2 § "Unified cache and
//! aliases".
//!
//! `CACHE_LRU_SEEDS=n` widens the fuzz (default 4,000 programs in a
//! release build, 500 in a debug build).
#![allow(
    clippy::cast_possible_truncation,
    clippy::many_single_char_names,
    clippy::unreadable_literal,
    clippy::uninlined_format_args
)]

use top_sh2_lockstep::program::{self, DATA, Item, Program, Rng};
use top_sh2_lockstep::{Hyp, Trace, compare_all, lockstep};

fn hyp() -> Hyp {
    Hyp {
        reference: top_sh2_reference::Hypotheses::default(),
    }
}

fn set_of(addr: u32) -> usize {
    ((addr >> 4) & 0x3F) as usize
}

fn tag_of(addr: u32) -> u32 {
    (addr >> 10) & 0x7FFFF
}

/// H table 8.3: the bits a hit or allocation of `way` writes (mask,
/// value). Afterwards `lru & mask == value`, which is how a test reads
/// "`way` is the most recently used way of its set".
fn mru(way: usize) -> (u8, u8) {
    match way {
        0 => (0b111000, 0b000000),
        1 => (0b100110, 0b100000),
        2 => (0b010101, 0b010100),
        _ => (0b001011, 0b001011),
    }
}

/// The way of `addr`'s set whose valid tag matches, in a model's final
/// cache image.
fn way_of(t: &Trace, addr: u32) -> Option<usize> {
    let s = set_of(addr);
    (0..4).find(|&w| t.cache.tags[s * 4 + w] == (true, tag_of(addr)))
}

fn valid_ways(t: &Trace, addr: u32) -> usize {
    let s = set_of(addr);
    (0..4).filter(|&w| t.cache.tags[s * 4 + w].0).count()
}

fn run(p: &Program) -> (Trace, Trace) {
    let (img, a, b) = lockstep(p, &hyp());
    assert!(a.finished && b.finished, "seed {}: unfinished", p.seed);
    assert!(a.notes.is_empty(), "seed {}: {:?}", p.seed, a.notes);
    let rep = compare_all(&img, &a, &b);
    assert!(
        rep.agrees(),
        "seed {}:\n{}{:?}",
        p.seed,
        p.listing(),
        rep.first()
    );
    (a, b)
}

/// A program with the registers and data of `generate(seed, 16)` and the
/// given items, no interrupt.
fn with_items(seed: u64, items: Vec<Item>) -> Program {
    let mut p = program::generate(seed, 16);
    p.items = items;
    p.irl = None;
    p
}

fn words(w: &[u16], what: &'static str) -> Item {
    Item::Words(w.to_vec(), what)
}

/// The 16 programs of the 200,000-seed sweep that diverged in final LRU
/// before reference 325, each reduced by the campaign minimiser with the old
/// reference. Every one is the same mechanism: a load fills line A of a
/// set (way 3), MAC.W fills line B of that set (way 2, now most recent),
/// and `TAS.B @R10` hits line A on its write. The reference left way 2
/// most recent; the fold, following H §8.4.5, makes way 3 most recent.
/// The first items differ only in how line A gets loaded: a plain load, a
/// load in a BSR subroutine body, or a load in a JMP delay slot.
/// Each item sits at the base it was reduced at, so the words are the
/// minimiser's output verbatim.
fn issue_325_programs() -> Vec<(u64, Vec<Item>)> {
    let tas = || words(&[0x4A1B], "tas");
    let macw = || words(&[0x4DDF], "mac.w");
    let pair = || words(&[0x4DDF, 0x4DDF], "mac.w pair");
    let load = |w: u16| words(&[w], "mem");
    vec![
        (42831, vec![load(0x66A0), macw(), tas()]),
        (51299, vec![load(0x64A0), macw(), tas()]),
        (56813, vec![load(0x61A0), macw(), tas()]),
        (59401, vec![load(0x63A0), macw(), tas()]),
        (61919, vec![load(0x65A0), macw(), tas()]),
        (67449, vec![load(0x62A0), macw(), tas()]),
        (
            79064,
            vec![
                words(&[0xB002, 0x2A60, 0xA002, 0x0009, 0x000B, 0x65A0], "BSR"),
                pair(),
                tas(),
            ],
        ),
        (91151, vec![load(0x61A0), macw(), tas()]),
        (103285, vec![load(0x62A0), macw(), tas()]),
        (
            119459,
            vec![
                words(&[0xB002, 0x0019, 0xA002, 0x0009, 0x000B, 0x65A0], "BSR"),
                pair(),
                tas(),
            ],
        ),
        (
            150991,
            vec![
                words(&[0xC702, 0x402B, 0x67A0, 0x3604, 0x2629, 0x0009], "JMP"),
                macw(),
                tas(),
            ],
        ),
        (152324, vec![load(0x62A0), pair(), tas()]),
        (152520, vec![load(0x63A0), macw(), tas()]),
        (192000, vec![load(0x66A0), macw(), tas()]),
        (192110, vec![load(0x63A0), macw(), tas()]),
        (
            193168,
            vec![
                words(
                    &[
                        0xB002, 0x66A0, 0xA004, 0x0009, 0x612A, 0x4405, 0x000B, 0x0637,
                    ],
                    "BSR",
                ),
                pair(),
                tas(),
            ],
        ),
    ]
}

/// prior discussion: the 16 reduced programs agree on every channel, and in the
/// reference the line TAS wrote is the most recent way of its set.
#[test]
fn issue_325_tas_write_hit_updates_lru() {
    for (seed, items) in issue_325_programs() {
        let p = with_items(seed, items);
        let (a, b) = run(&p);
        let target = p.regs[10];
        let way = way_of(&a, target).expect("TAS line cached");
        assert!(valid_ways(&a, target) >= 2, "seed {seed}: order observable");
        let (mask, value) = mru(way);
        let lru = a.cache.lru[set_of(target)];
        assert_eq!(lru & mask, value, "seed {seed}: way {way}, lru {lru:06b}");
        assert_eq!(a.cache, b.cache, "seed {seed}");
    }
}

/// Registers for the hand-written cases: line A at `DATA + 0xA00 + 16k`,
/// line B at `DATA + 0xE00 + 16k` and line C at `DATA + 0x600 + 16k`, all
/// in one set. R10 is a byte pointer into A, R13 a word pointer into B,
/// R9 a word pointer into C, R14 the cache-through alias of R10.
fn same_set(seed: u64, items: Vec<Item>) -> Program {
    let mut r = Rng::new(seed ^ 0x325);
    let k = r.below(4);
    let mut p = with_items(seed, items);
    p.regs[10] = DATA + 0xA00 + 16 * k + r.below(16);
    p.regs[13] = DATA + 0xE00 + 16 * k + 2 * r.below(4);
    p.regs[9] = DATA + 0x600 + 16 * k + 2 * r.below(8);
    p.regs[14] = p.regs[10] | 0x2000_0000;
    p
}

fn lru_after(seed: u64, items: Vec<Item>) -> (Program, u8) {
    let p = same_set(seed, items);
    let (a, _) = run(&p);
    let lru = a.cache.lru[set_of(p.regs[10])];
    (p, lru)
}

/// H tables 8.3 and 8.4 from the post-purge 000000: A allocates way 3
/// (001011), B way 2 (011110). A TAS write hit then moves its way to the
/// front, whichever way it is.
#[test]
fn tas_write_hit_moves_either_way_to_front() {
    let a = || words(&[0x66A0], "MOV.B @R10,R6");
    let b = || words(&[0x61D1], "MOV.W @R13,R1");
    for seed in 0..48 {
        // TAS on A, the older line: way 3 becomes most recent.
        let (_, lru) = lru_after(seed, vec![a(), b(), words(&[0x4A1B], "TAS.B @R10")]);
        assert_eq!(lru, 0b011111, "seed {seed}");
        // A touched again, then TAS on B, now the older line: way 2.
        let (_, lru) = lru_after(seed, vec![a(), b(), a(), words(&[0x4D1B], "TAS.B @R13")]);
        assert_eq!(lru, 0b011110, "seed {seed}");
        // MAC.W fills B instead of a load: the issue's shape.
        let (_, lru) = lru_after(
            seed,
            vec![
                a(),
                words(&[0x4DDF], "MAC.W"),
                words(&[0x4A1B], "TAS.B @R10"),
            ],
        );
        assert_eq!(lru, 0b011111, "seed {seed}");
    }
}

/// TAS reads around the cache and its write never allocates (H §8.4.4,
/// §8.4.2): on a line that is not cached, nothing in the set changes.
#[test]
fn tas_miss_neither_allocates_nor_touches() {
    for seed in 0..48 {
        let p = same_set(seed, vec![words(&[0x4A1B], "TAS.B @R10")]);
        let (a, _) = run(&p);
        assert_eq!(valid_ways(&a, p.regs[10]), 0, "seed {seed}");
        assert_eq!(a.cache.lru[set_of(p.regs[10])], 0, "seed {seed}");
        // B cached alone, TAS on A: B stays the only line, LRU as B left it.
        let p = same_set(
            seed,
            vec![
                words(&[0x61D1], "MOV.W @R13,R1"),
                words(&[0x4A1B], "TAS.B @R10"),
            ],
        );
        let (a, _) = run(&p);
        assert_eq!(valid_ways(&a, p.regs[10]), 1, "seed {seed}");
        assert_eq!(way_of(&a, p.regs[10]), None, "seed {seed}");
        assert_eq!(a.cache.lru[set_of(p.regs[10])], 0b001011, "seed {seed}");
    }
}

/// MAC.W's two operand reads are ordinary reads: a hit moves its way to
/// the front exactly as a load would.
#[test]
fn mac_reads_update_lru_like_loads() {
    for seed in 0..48 {
        // B (way 3) via R13, C (way 2) via R9, then MAC.W reads B twice.
        let p = same_set(
            seed,
            vec![
                words(&[0x61D1], "MOV.W @R13,R1"),
                words(&[0x6191], "MOV.W @R9,R1"),
                words(&[0x4DDF], "MAC.W @R13+,@R13+"),
            ],
        );
        let (a, _) = run(&p);
        let s = set_of(p.regs[13]);
        assert_eq!(a.cache.lru[s], 0b011111, "seed {seed}");
    }
}

/// Interim for U-0336: a TAS through the cache-through alias of a cached
/// line leaves the LRU and the line data as they were. Both models do
/// this; the manual does not say whether the tag compare of a
/// cache-through write counts as a write hit for H §8.4.5.
#[test]
fn tas_through_alias_leaves_lru_u0336_interim() {
    for seed in 0..48 {
        let p = same_set(
            seed,
            vec![
                words(&[0x66A0], "MOV.B @R10,R6"),
                words(&[0x61D1], "MOV.W @R13,R1"),
                words(&[0x4E1B], "TAS.B @R14"),
            ],
        );
        let (a, _) = run(&p);
        assert_eq!(a.cache.lru[set_of(p.regs[10])], 0b011110, "seed {seed}");
    }
}

// One-word items that touch only R1–R7, the pointers and MAC. R0 is the
// byte index from GBR and is restored after every purge.
const POOL: &[(u16, &str)] = &[
    (0x61A0, "MOV.B @R10,R1"),
    (0x62D1, "MOV.W @R13,R2"),
    (0x6391, "MOV.W @R9,R3"),
    (0x6482, "MOV.L @R8,R4"),
    (0x2A40, "MOV.B R4,@R10"),
    (0x2D51, "MOV.W R5,@R13"),
    (0x2862, "MOV.L R6,@R8"),
    (0x4DDF, "MAC.W @R13+,@R13+"),
    (0x0CBF, "MAC.L @R11+,@R12+"),
    (0x4A1B, "TAS.B @R10"),
    (0x4D1B, "TAS.B @R13"),
    (0x491B, "TAS.B @R9"),
    (0x4E1B, "TAS.B @R14"),
    (0x67E0, "MOV.B @R14,R7"),
    (0xCF5A, "OR.B #H'5A,@(R0,GBR)"),
    (0xCC01, "TST.B #1,@(R0,GBR)"),
    (0x0009, "NOP"),
];

/// Cache-heavy fuzz with loads, stores, MAC.W, MAC.L, TAS, GBR operations,
/// associative purges and cache-through accesses. Each program starts with
/// two to four lines in one set warmed in a random order. The 200,000-seed general
/// campaign met the reference 325 class 16 times. With the old reference this fuzz
/// fails 972 of its 4,000 programs (120 of the 500 debug-build ones), the
/// first at seed 3. It runs in
/// the default suite, so `tools/local-gate.sh` runs it (500 programs in
/// the debug build, 13 to 22 s on the loaded bench host; 4,000 in a
/// release build, 4 to 9 s).
#[test]
fn cache_lru_fuzz() {
    let n: u64 = std::env::var("CACHE_LRU_SEEDS")
        .ok()
        .and_then(|s| s.parse().ok())
        .unwrap_or(if cfg!(debug_assertions) { 500 } else { 4_000 });
    let mut full_sets = 0u64;
    for seed in 0..n {
        let mut r = Rng::new(seed.wrapping_mul(0x325) ^ 0x51);
        // Four lines of set 0x20 + k: A (R10, GBR), B (R13), C (R9, R11)
        // and D (R8, R12). R14 is the cache-through alias of A or B.
        let k = r.below(4);
        let line = [0xA00, 0xE00, 0x600, 0x200].map(|o| DATA + o + 16 * k);
        let index = r.below(16);
        // Warm the set: two to four of its lines in a random order, so
        // that the LRU order the body starts from varies.
        let mut warm = vec![0x61A0u16, 0x62D1, 0x6391, 0x6482];
        for i in (1..warm.len()).rev() {
            warm.swap(i, r.below(i as u32 + 1) as usize);
        }
        warm.truncate(2 + r.below(3) as usize);
        let len = 3 + r.below(10) as usize;
        let items = std::iter::once(words(&warm, "warm"))
            .chain((0..len).map(|_| {
                let pick = r.below(POOL.len() as u32 + 1) as usize;
                if let Some(&(w, what)) = POOL.get(pick) {
                    return words(&[w], what);
                }
                Item::Literal {
                    value: 0x4000_0000 | line[r.below(4) as usize],
                    // MOV.L R1,@R0 (purge); MOV #index,R0
                    words: vec![0x2012, 0xE000 | index as u16],
                    what: "purge",
                }
            }))
            .collect();
        let mut p = with_items(seed, items);
        // Every MAC.W consumes four bytes of R13, so B starts at its line.
        p.regs[0] = index;
        p.gbr = line[0];
        p.regs[10] = line[0] + r.below(16);
        p.regs[13] = line[1];
        p.regs[9] = line[2] + 2 * r.below(8);
        p.regs[11] = line[2] + 4 * r.below(4);
        p.regs[8] = line[3] + 4 * r.below(4);
        p.regs[12] = line[3] + 4 * r.below(4);
        p.regs[14] = if r.pct(50) { line[0] } else { line[1] } | 0x2000_0000;
        let (img, a, b) = lockstep(&p, &hyp());
        assert!(
            a.finished && b.finished,
            "cache-LRU fuzz seed {seed}: unfinished"
        );
        let rep = compare_all(&img, &a, &b);
        assert!(
            rep.agrees(),
            "cache-LRU fuzz seed {seed}:\n{}{:?}",
            p.listing(),
            rep.first()
        );
        assert!(a.notes.is_empty(), "seed {seed}: {:?}", a.notes);
        full_sets += u64::from(valid_ways(&a, line[0]) == 4);
    }
    println!("cache-LRU fuzz: {n} programs agree; all four ways valid at the end in {full_sets}");
    assert!(full_sets > n / 4, "the fuzz rarely fills its set");
}
