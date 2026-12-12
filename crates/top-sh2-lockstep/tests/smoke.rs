// SPDX-License-Identifier: MPL-2.0
//! CI check: on programs whose outcome does not depend on timing (no
//! interrupt, no FRT compare, no self-modifying code), the fold and the stage reference
//! must agree on control flow and on every register after every
//! instruction. Timing, bus and cache divergences are reported by the
//! `campaign` test, not asserted here (ADR-0004 §6.3: the fold stays
//! experimental until they are resolved).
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
use top_sh2_lockstep::{Hyp, compare_all, lockstep, program};

#[test]
fn functional_agreement_on_timing_independent_programs() {
    let hyp = Hyp {
        reference: top_sh2_reference::Hypotheses::default(),
    };
    let mut checked = 0;
    for seed in 0..400 {
        let p = program::generate(seed, 16);
        if p.irl.is_some()
            || p.items.iter().any(|i| {
                matches!(
                    i,
                    program::Item::SelfModify { .. } | program::Item::FrtCompare { .. }
                )
            })
        {
            continue;
        }
        let (img, a, b) = lockstep(&p, &hyp);
        assert!(a.finished && b.finished, "seed {seed} did not finish");
        let rep = compare_all(&img, &a, &b);
        assert!(
            rep.functional.is_none(),
            "seed {seed}: {:?}\n{}",
            rep.functional,
            p.listing()
        );
        checked += 1;
    }
    assert!(checked > 150);
}

#[test]
fn reference_is_deterministic() {
    let hyp = Hyp {
        reference: top_sh2_reference::Hypotheses::default(),
    };
    for seed in 0..50 {
        let p = program::generate(seed, 16);
        let img = p.assemble();
        let a = top_sh2_lockstep::run_reference(&p, &img, &hyp, None, 20_000, 0);
        let b = top_sh2_lockstep::run_reference(&p, &img, &hyp, None, 20_000, 0);
        assert_eq!(a.insns, b.insns);
        assert_eq!(a.bus, b.bus);
    }
}
