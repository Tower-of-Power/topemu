// SPDX-License-Identifier: MPL-2.0
//! `SEED=n cargo test -p top-sh2-lockstep --test inspect -- --ignored --nocapture`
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
use top_sh2_lockstep::{Hyp, lockstep, program};

#[test]
#[ignore = "debugging aid"]
fn inspect() {
    let seed: u64 = std::env::var("SEED")
        .ok()
        .and_then(|s| s.parse().ok())
        .unwrap_or(0);
    let items: u32 = std::env::var("ITEMS")
        .ok()
        .and_then(|s| s.parse().ok())
        .unwrap_or(12);
    let hyp = Hyp {
        reference: top_sh2_reference::Hypotheses::default(),
    };
    let p = program::generate(seed, items);
    let (img, a, b) = lockstep(&p, &hyp);
    println!("{}", p.listing());
    println!("irl {:?} costs {:?}", p.irl, p.costs);
    let n = a.insns.len().max(b.insns.len()).min(60);
    for i in 0..n {
        let x = a
            .insns
            .get(i)
            .map(|x| format!("{:08X} t={:>4}", x.pc, x.t))
            .unwrap_or_default();
        let y = b
            .insns
            .get(i)
            .map(|x| format!("{:08X} t={:>4}", x.pc, x.t))
            .unwrap_or_default();
        println!("{i:>3} ref {x:<20} fold {y}");
    }
    let n = a.bus.len().max(b.bus.len()).min(60);
    for i in 0..n {
        let f = |t: Option<&top_sh2_lockstep::BusRec>| {
            t.map(|x| {
                format!(
                    "{} {:08X}/{} {:08X} {:>4}-{:<4}",
                    x.kind, x.addr, x.size, x.data, x.t, x.end
                )
            })
            .unwrap_or_default()
        };
        println!(
            "{i:>3} ref {:<40} fold {}",
            f(a.bus.get(i)),
            f(b.bus.get(i))
        );
    }
    println!("acc ref {:?} fold {:?}", a.accepts, b.accepts);
    let rep = top_sh2_lockstep::compare_all(&img, &a, &b);
    println!("{rep:#?}");
}

/// Steady state: per-iteration state counts of a cached loop body, after
/// the first iteration has filled the cache.
#[test]
#[ignore = "debugging aid"]
fn warm_loop() {
    use program::Item;
    let hyp = Hyp {
        reference: top_sh2_reference::Hypotheses::default(),
    };
    let bodies: Vec<(&str, Vec<u16>)> = vec![
        ("alu", vec![0x312C, 0x3238, 0x2319]),
        ("load+use", vec![0x6182, 0x321C, 0x0009]),
        ("load+store", vec![0x6182, 0x1831, 0x0009]),
        ("store pair", vec![0x2832, 0x1831, 0x0009]),
        ("mac.w", vec![0x4DDF, 0x0009, 0x011A]),
        ("mul.l+sts", vec![0x0127, 0x021A, 0x0009]),
        ("bra over", vec![0xA000, 0x0009, 0x0009]),
        ("bt/s", vec![0x8D00, 0x0009, 0x0009]),
        ("ldc.l", vec![0x2F02, 0x4F17, 0x0009]),
        ("tas", vec![0x4A1B, 0x0009, 0x0009]),
        ("and.b", vec![0xE004, 0xCD0F, 0x0009]),
    ];
    for (name, body) in bodies {
        let mut p = program::generate(1, 1);
        p.irl = None;
        p.items = vec![
            Item::Words(vec![0x0009], "pad"),
            Item::Loop {
                n: 6,
                body: body.clone(),
            },
        ];
        let (img, a, b) = lockstep(&p, &hyp);
        let st = |t: &top_sh2_lockstep::Trace| -> Vec<i64> {
            // EX-to-EX counts over the last loop iteration (excluding END).
            let n = t.insns.len();
            let k = body.len() + 2;
            t.insns[n - 1 - k..n]
                .windows(2)
                .map(|w| w[1].t - w[0].t)
                .collect()
        };
        let _ = &img;
        // Data-side bus records of the last two iterations, as spacing
        // relative to the previous record.
        let tail = |t: &top_sh2_lockstep::Trace| -> Vec<(char, i64, i64)> {
            let end = t.insns.last().map_or(0, |x| x.t);
            let recs: Vec<_> = t
                .bus
                .iter()
                .filter(|x| x.t < end && x.addr >= 0x0600_4000)
                .collect();
            let k = recs.len().saturating_sub(4);
            recs[k..]
                .windows(2)
                .map(|w| (w[1].kind, w[1].t - w[0].t, w[1].end - w[1].t))
                .collect()
        };
        println!(
            "{name:<12} states ref {:?} fold {:?}  data-bus spacing ref {:?} fold {:?}",
            st(&a),
            st(&b),
            tail(&a),
            tail(&b)
        );
    }
}
