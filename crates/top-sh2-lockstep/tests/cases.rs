// SPDX-License-Identifier: MPL-2.0
//! The three ADR-0004 §6.3 cases the random campaign reaches only by
//! chance, as directed programs: a peer SH-2 writing a cached line, an
//! FRT compare match inside a cache miss, and the fold cut and restored
//! through the savestate codec between a MAC's two reads.
//!
//! `CASES_VERBOSE=1` prints one line per program.
#![allow(
    clippy::cast_possible_truncation,
    clippy::cast_possible_wrap,
    clippy::cast_sign_loss,
    clippy::too_many_lines,
    clippy::unreadable_literal,
    clippy::uninlined_format_args
)]

use top_bus::InputKind;
use top_sh2_lockstep::program::{self, Item, PEER_XOR};
use top_sh2_lockstep::{Hyp, Trace, compare_all, lockstep, lockstep_with, run_fold};

fn hyp() -> Hyp {
    Hyp {
        reference: top_sh2_reference::Hypotheses::default(),
    }
}

fn verbose() -> bool {
    std::env::var_os("CASES_VERBOSE").is_some()
}

fn base(seed: u64, items: Vec<Item>) -> program::Program {
    let mut p = program::generate(seed, 1);
    p.items = items;
    p.irl = None;
    p
}

fn last_regs(t: &Trace) -> [u32; 16] {
    t.insns.last().expect("ran").regs.r
}

#[test]
fn peer_write_to_a_cached_line_is_not_snooped() {
    for seed in 0..40 {
        let p = base(seed, vec![Item::PeerWrite { wait: 8 }]);
        let (img, a, b) = lockstep(&p, &hyp());
        assert!(a.finished && b.finished, "seed {seed}");
        let r8 = p.regs[8];
        let old = u32::from_be_bytes(
            p.data[(r8 - program::DATA) as usize..][..4]
                .try_into()
                .unwrap(),
        );
        let new = (r8 & 0x1FFF_FFFC) ^ PEER_XOR;
        // The reference: the cached read is stale, the cache-through read
        // sees the peer (H §8: no snooping).
        let ra = last_regs(&a);
        assert_eq!((ra[2], ra[3], ra[4]), (old, old, new), "seed {seed}");
        let rep = compare_all(&img, &a, &b);
        assert!(
            rep.functional.is_none(),
            "seed {seed}: {:?}",
            rep.functional
        );
    }
}

/// FRT compare A inside the line fill of `MOV.L @R3,R4`: sweep the compare
/// value and the NOP padding so the match lands before, inside and after
/// the miss. Reports agreement; asserts only what the reference must do.
#[test]
fn frt_compare_inside_a_cache_miss() {
    let (mut inside, mut total, mut agree_acc, mut agree_fun) = (0, 0, 0, 0);
    for ocr in 1..13u8 {
        for pad in 0..13u8 {
            let mut p = base(7, vec![Item::FrtCompare { ocr, pad }]);
            p.costs.read = 6;
            let (img, a, b) = lockstep(&p, &hyp());
            assert!(a.notes.is_empty(), "{:?}", a.notes);
            assert!(a.finished, "ocr {ocr} pad {pad}");
            assert_eq!(a.accepts.len(), 1, "ocr {ocr} pad {pad}: one FRT entry");
            let m = *a.frt_matches.first().expect("a compare match");
            // The miss: the four fill beats of the last data read.
            let fill: Vec<_> = a.bus.iter().filter(|x| x.kind == 'R').collect();
            let in_miss = fill
                .iter()
                .any(|x| x.t <= m && m < x.end && x.addr & 0xFFF0 == p.regs[14] & 0xFFF0);
            total += 1;
            inside += u32::from(in_miss);
            let rep = compare_all(&img, &a, &b);
            agree_acc += u32::from(rep.acceptance.is_none());
            agree_fun += u32::from(rep.functional.is_none());
            if verbose() {
                println!(
                    "ocr {ocr} pad {pad}: match {m} inside miss {in_miss}; ref accepts {:?}, fold {:?}; fold io {}; {:?} {:?}",
                    a.accepts,
                    b.accepts,
                    b.io.len(),
                    rep.functional.map(|d| d.detail),
                    rep.acceptance.map(|d| d.detail)
                );
            }
        }
    }
    println!(
        "FRT: {inside}/{total} programs match inside the miss; acceptance agrees in {agree_acc}, registers in {agree_fun}"
    );
    assert!(inside > 0, "the sweep never put the match inside the miss");
}

/// The fold cut and restored at every return of `run` behaves exactly as
/// the uncut fold, and some cuts fall between a MAC's two reads.
#[test]
fn fold_cut_between_mac_reads_is_transparent() {
    let mac = [
        Item::Words(vec![0x0CBF], "mac.l"),
        Item::Words(vec![0x4DDF], "mac.w"),
        Item::Words(vec![0x4DDF, 0x4DDF], "mac.w pair"),
        Item::Words(vec![0x0CBF, 0x011A], "mac.l+sts"),
    ];
    let (mut between, mut differ) = (0, 0);
    for seed in 0..24u64 {
        let p = base(seed, vec![mac[(seed % 4) as usize].clone()]);
        let img = p.assemble();
        let plain = run_fold(&p, &img, &hyp(), None, 20_000, false);
        let cut = run_fold(&p, &img, &hyp(), None, 20_000, true);
        between += cut.cuts.between_reads;
        let same = plain.insns == cut.insns
            && plain.bus == cut.bus
            && plain.accepts == cut.accepts
            && plain.states == cut.states
            && plain.cache == cut.cache;
        differ += u32::from(!same);
        if verbose() {
            println!("seed {seed}: {:?} identical {same}", cut.cuts);
        }
        let (img, a, b) = lockstep_with(&p, &hyp(), true);
        let rep = compare_all(&img, &a, &b);
        assert!(
            rep.functional.is_none(),
            "seed {seed}: {:?}",
            rep.functional
        );
    }
    println!("MAC cuts between reads: {between}; programs where a cut changed the fold: {differ}");
    assert!(between > 0, "no cut fell between a MAC's reads");
    assert_eq!(differ, 0, "a savestate cut changed the fold's behaviour");
}

/// SLEEP, then an IRL that wakes it. The core reports one sleep entry and
/// one wake, the wake is the acceptance, and execution continues after the
/// SLEEP. The fold agrees with the reference on all of it, cut or uncut.
#[test]
fn sleep_and_wake_agree_with_the_reference() {
    for pad in 0..4usize {
        for offset in 200..216u64 {
            let mut words = vec![0x0009; pad];
            words.extend([0x001B, 0x7101]); // SLEEP; ADD #1,R1
            let mut p = base(3, vec![Item::Words(words, "sleep")]);
            p.irl = Some((offset, 10));
            let (img, a, b) = lockstep(&p, &hyp());
            let at = format!("pad {pad} offset {offset}");
            assert!(
                a.finished && b.finished,
                "{at}: {:?} {:?}",
                a.notes,
                b.notes
            );
            let kinds: Vec<_> = a.states.iter().map(|s| s.kind).collect();
            assert_eq!(kinds, [InputKind::Dormant, InputKind::Wake], "{at}");
            assert!(a.states[0].t < offset as i64, "{at}: asleep first");
            // H table 5.8: five states from the pins to the acceptance.
            assert_eq!(a.states[1].t, offset as i64 + 5, "{at}");
            assert_eq!(a.accepts.len(), 1, "{at}");
            assert_eq!(a.accepts[0].t, a.states[1].t, "{at}");
            assert_eq!(last_regs(&a)[1], p.regs[1].wrapping_add(1), "{at}");
            let rep = compare_all(&img, &a, &b);
            assert!(rep.functional.is_none(), "{at}: {:?}", rep.functional);
            assert!(rep.acceptance.is_none(), "{at}: {:?}", rep.acceptance);
            assert!(rep.run_state.is_none(), "{at}: {:?}", rep.run_state);
            let (_, _, cut) = lockstep_with(&p, &hyp(), true);
            assert_eq!(b.states, cut.states, "{at}: a cut moved the sleep");
            assert_eq!(b.insns, cut.insns, "{at}");
        }
    }
}

/// Without a wake source both models stay asleep, and say so once.
#[test]
fn sleep_without_a_wake_source_stays_dormant() {
    let p = base(3, vec![Item::Words(vec![0x001B], "sleep")]);
    let (img, a, b) = lockstep(&p, &hyp());
    assert!(!a.finished && !b.finished);
    for t in [&a, &b] {
        let kinds: Vec<_> = t.states.iter().map(|s| s.kind).collect();
        assert_eq!(kinds, [InputKind::Dormant]);
    }
    assert!(compare_all(&img, &a, &b).run_state.is_none());
}
