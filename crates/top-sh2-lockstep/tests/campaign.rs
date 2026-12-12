// SPDX-License-Identifier: MPL-2.0
//! The full comparison campaign. Prints a markdown report.
//!
//! `N=2000 cargo test --release -p top-sh2-lockstep --test campaign -- --ignored --nocapture`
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
use std::collections::BTreeMap;

use top_sh2_lockstep::{Hyp, compare_all, keys, lockstep, lockstep_with, minimize, program};
use top_sh2_reference as r;

fn sets() -> Vec<(&'static str, r::Hypotheses)> {
    let d = r::Hypotheses::default();
    vec![
        ("default", d),
        (
            "U-0026 AnyUse",
            r::Hypotheses {
                u0026_load_use: r::LoadUse::AnyUse,
                ..d
            },
        ),
        (
            "U-0027 ExtraIdStall",
            r::Hypotheses {
                u0027_rte_slot: r::RteSlot::ExtraIdStall,
                ..d
            },
        ),
        (
            "U-0028 SplitNegativeControl",
            r::Hypotheses {
                u0028_slot_acceptance: r::SlotAcceptance::SplitNegativeControl,
                ..d
            },
        ),
        (
            "U-0045 EarlyForwarding",
            r::Hypotheses {
                u0045_mac_result: r::MacResult::EarlyForwarding,
                ..d
            },
        ),
        (
            "U-0180 OneFurther",
            r::Hypotheses {
                u0180_fetch_ahead: r::FetchAhead::OneFurther,
                ..d
            },
        ),
        (
            "U-0180 RteOverrunOne",
            r::Hypotheses {
                u0180_branch_overrun: r::BranchOverrun::RteOverrunOne,
                ..d
            },
        ),
        (
            "U-0180 NoBranchOverrun",
            r::Hypotheses {
                u0180_branch_overrun: r::BranchOverrun::NoBranchOverrun,
                ..d
            },
        ),
        (
            "U-0181 SquashUngranted",
            r::Hypotheses {
                u0181_discarded_fetch: r::DiscardedFetch::SquashUngranted,
                ..d
            },
        ),
        (
            "U-0182 MachLsbSet",
            r::Hypotheses {
                u0182_macw_saturation: r::MacwSaturation::MachLsbSet,
                ..d
            },
        ),
        (
            "U-0183 Slot",
            r::Hypotheses {
                u0183_untaken_slash: r::UntakenSlash::Slot,
                ..d
            },
        ),
        (
            "U-0034 Reset",
            r::Hypotheses {
                u0034_purge_lru: r::PurgeLru::Reset,
                ..d
            },
        ),
    ]
}

#[test]
#[ignore = "long campaign; prints the report"]
fn campaign() {
    let n: u64 = std::env::var("N")
        .ok()
        .and_then(|s| s.parse().ok())
        .unwrap_or(1000);
    let max_items: u32 = std::env::var("ITEMS")
        .ok()
        .and_then(|s| s.parse().ok())
        .unwrap_or(16);
    let only: Option<String> = std::env::var("ONLY").ok();
    println!(
        "| hypothesis set | programs | instructions compared | all channels agree | functional | acceptance | bus stream | timing | cache |"
    );
    println!("|---|---|---|---|---|---|---|---|---|");
    let mut detail = String::new();
    let mut default_keys: Vec<String> = Vec::new();
    for (name, h) in sets() {
        if only.as_deref().is_some_and(|o| !name.starts_with(o)) {
            continue;
        }
        let hyp = Hyp { reference: h };
        // Report and skip hypotheses the fold cannot implement.
        if !hyp.fold_config().supports_hypotheses() {
            println!("| {name} | — | — | unsupported by the fold | | | | | |");
            continue;
        }
        let (mut all, mut fun, mut acc, mut st, mut ti, mut ca, mut insns) =
            (0, 0, 0, 0, 0, 0, 0usize);
        let mut classes: BTreeMap<String, (u64, u64, usize)> = BTreeMap::new();
        let (mut plain, mut plain_fun, mut plain_insns) = (0u64, 0u64, 0usize);
        // ADR-0004 §6.3 cases (default set only).
        let mut peer = (0u64, 0u64);
        let mut frt = (0u64, 0u64, 0u64, 0u64, 0u64);
        let mut mac = (0u64, 0u64, 0u64, 0u64, 0u64);
        let mut plain_classes: BTreeMap<String, (u64, u64)> = BTreeMap::new();
        for seed in 0..n {
            let p = program::generate(seed, max_items);
            let (img, a, b) = lockstep(&p, &hyp);
            insns += a.insns.len().min(b.insns.len());
            let rep = compare_all(&img, &a, &b);
            all += u64::from(rep.agrees());
            fun += u64::from(rep.functional.is_none() && rep.unfinished.is_none());
            acc += u64::from(rep.acceptance.is_none());
            st += u64::from(rep.stream.is_none());
            ti += u64::from(rep.timing.is_none());
            ca += u64::from(rep.cache.is_none());
            let timing_coupled = p.irl.is_some()
                || p.items.iter().any(|i| {
                    matches!(
                        i,
                        program::Item::SelfModify { .. } | program::Item::FrtCompare { .. }
                    )
                });
            if name == "default" {
                let has = |f: fn(&program::Item) -> bool| p.items.iter().any(f);
                let ok_fun = rep.functional.is_none() && rep.unfinished.is_none();
                if has(|i| matches!(i, program::Item::PeerWrite { .. })) {
                    peer.0 += 1;
                    peer.1 += u64::from(ok_fun);
                }
                if has(|i| matches!(i, program::Item::FrtCompare { .. })) {
                    frt.0 += 1;
                    frt.1 += u64::from(ok_fun);
                    frt.2 += u64::from(rep.acceptance.is_none());
                    // A compare match inside an external data read of the
                    // reference (the line fill of the item's miss).
                    let inside = a
                        .frt_matches
                        .iter()
                        .any(|&m| a.bus.iter().any(|x| x.kind == 'R' && x.t <= m && m < x.end));
                    frt.3 += u64::from(inside);
                    frt.4 += u64::from(inside && rep.acceptance.is_none());
                }
                if has(|i| match i {
                    program::Item::Words(w, _) => w.iter().any(|&x| x & 0xB00F == 0x000F),
                    _ => false,
                }) {
                    let (_, _, bc) = lockstep_with(&p, &hyp, true);
                    mac.0 += 1;
                    mac.1 += u64::from(
                        bc.insns == b.insns
                            && bc.bus == b.bus
                            && bc.accepts == b.accepts
                            && bc.cache == b.cache
                            && bc.finished == b.finished,
                    );
                    mac.2 += bc.cuts.cuts;
                    mac.3 += bc.cuts.between_reads;
                    let rc = compare_all(&img, &a, &bc);
                    mac.4 += u64::from(rc.functional.is_none() && rc.unfinished.is_none());
                }
            }
            if !timing_coupled {
                plain += 1;
                plain_insns += a.insns.len().min(b.insns.len());
                let ok = rep.functional.is_none() && rep.unfinished.is_none();
                plain_fun += u64::from(ok);
                if let Some(d) = rep.functional.as_ref().or(rep.unfinished.as_ref()) {
                    plain_classes
                        .entry(top_sh2_lockstep::class_key(d))
                        .or_insert((0, seed))
                        .0 += 1;
                }
            }
            for k in keys(&rep) {
                let e = classes.entry(k).or_insert((0, seed, usize::MAX));
                e.0 += 1;
                if p.items.len() < e.2 {
                    e.1 = seed;
                    e.2 = p.items.len();
                }
            }
        }
        println!("| {name} | {n} | {insns} | {all} | {fun} | {acc} | {st} | {ti} | {ca} |");
        detail += &format!(
            "\n`{name}`: without interrupts or self-modifying code, {plain_fun}/{plain} programs ({plain_insns} instructions) agree on control flow and registers; functional classes there: {plain_classes:?}\n"
        );
        if name == "default" {
            default_keys = classes.keys().cloned().collect();
            detail += &format!(
                "\nADR-0004 §6.3 cases under `default`:\n\n\
                 - peer write to a cached line: {} programs, {} agree on control flow and registers\n\
                 - FRT compare: {} programs, {} agree functionally, {} on acceptance; the match falls inside an external read in {} (acceptance agrees in {} of those)\n\
                 - MAC with savestate cuts at every return of the fold: {} programs, the cut fold equals the uncut fold in {}; {} cuts, {} of them inside a MAC after its first operand read; the cut fold agrees functionally with the reference in {}\n",
                peer.0,
                peer.1,
                frt.0,
                frt.1,
                frt.2,
                frt.3,
                frt.4,
                mac.0,
                mac.1,
                mac.2,
                mac.3,
                mac.4
            );
        }
        let new: Vec<_> = classes
            .keys()
            .filter(|k| !default_keys.contains(k))
            .cloned()
            .collect();
        if name != "default" && !new.is_empty() {
            detail += &format!("\nClasses under `{name}` not seen under default: {new:?}\n");
        }
        if name == "default" || std::env::var_os("ALLCLASSES").is_some() {
            let mut v: Vec<_> = classes.into_iter().collect();
            v.sort_by_key(|e| std::cmp::Reverse(e.1.0));
            detail += &format!("\n### Classes under `{name}`\n\n");
            for (k, (c, seed, _)) in v {
                let p = program::generate(seed, max_items);
                let m = minimize(&p, &hyp, &k);
                let (img, a, b) = lockstep(&m, &hyp);
                let rep = compare_all(&img, &a, &b);
                let d = [
                    &rep.functional,
                    &rep.acceptance,
                    &rep.stream,
                    &rep.timing,
                    &rep.cache,
                    &rep.unfinished,
                ]
                .into_iter()
                .flatten()
                .find(|d| top_sh2_lockstep::class_key(d) == k)
                .map(|d| d.detail.clone())
                .unwrap_or_default();
                detail += &format!(
                    "- **{k}** — {c} programs. Minimal (seed {seed}, irl {:?}, costs r{}/w{}):\n\n```\n{}```\n  {d}\n\n",
                    m.irl,
                    m.costs.read,
                    m.costs.write,
                    m.listing()
                );
            }
        }
    }
    println!("{detail}");
}
