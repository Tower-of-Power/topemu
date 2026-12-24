// SPDX-License-Identifier: MPL-2.0
#![allow(
    clippy::float_arithmetic,
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    reason = "the expected colours are computed a second time, in floating point"
)]

use super::*;
use crate::consts::blend::{
    DST_ALPHA, DST_COLOR, ONE, ONE_MINUS_DST_ALPHA, ONE_MINUS_DST_COLOR, ONE_MINUS_SRC_ALPHA,
    ONE_MINUS_SRC_COLOR, SRC_ALPHA, SRC_ALPHA_SATURATE, SRC_COLOR, ZERO,
};
use crate::state::Context;

const SOURCE: [u32; 4] = [200, 30, 255, 90];
/// 20 of 31, 9 of 63 and 0 of 31.
const STORED: u16 = 20 << 11 | 9 << 5;

fn state(source: u32, destination: u32) -> Fragment {
    let mut context = Context::initial();
    context.blend_func(source, destination);
    assert_eq!(context.get_error(), 0);
    context.fragment.blend = true;
    context.fragment
}

/// Table 4.1 for one component, in floating point.
fn factor(function: u32, source: f64, alpha: f64, stored: f64) -> f64 {
    match function {
        ZERO | ONE_MINUS_DST_ALPHA | SRC_ALPHA_SATURATE => 0.0,
        ONE | DST_ALPHA => 1.0,
        SRC_COLOR => source,
        ONE_MINUS_SRC_COLOR => 1.0 - source,
        DST_COLOR => stored,
        ONE_MINUS_DST_COLOR => 1.0 - stored,
        SRC_ALPHA => alpha,
        ONE_MINUS_SRC_ALPHA => 1.0 - alpha,
        _ => unreachable!(),
    }
}

#[test]
fn every_pair_of_factors() {
    const BOTH: [u32; 6] = [
        ZERO,
        ONE,
        SRC_ALPHA,
        ONE_MINUS_SRC_ALPHA,
        DST_ALPHA,
        ONE_MINUS_DST_ALPHA,
    ];
    let sources = [DST_COLOR, ONE_MINUS_DST_COLOR, SRC_ALPHA_SATURATE];
    let destinations = [SRC_COLOR, ONE_MINUS_SRC_COLOR];
    let alpha = f64::from(SOURCE[3]) / 255.0;
    for s_factor in BOTH.into_iter().chain(sources) {
        for d_factor in BOTH.into_iter().chain(destinations) {
            let got = state(s_factor, d_factor).blended(SOURCE, STORED);
            for i in 0..3 {
                let source = f64::from(SOURCE[i]) / 255.0;
                let stored = f64::from(unpack(STORED)[i]) / f64::from(COLOR_MAX[i]);
                let sum = source * factor(s_factor, source, alpha, stored)
                    + stored * factor(d_factor, source, alpha, stored);
                let want = (sum.min(1.0) * 255.0).round() as u32;
                assert_eq!(got[i], want, "{s_factor:#x} {d_factor:#x} {i}");
            }
        }
    }
}

#[test]
fn known_blends() {
    // Half and half of white over black, and of black over white.
    let mix = state(SRC_ALPHA, ONE_MINUS_SRC_ALPHA);
    assert_eq!(mix.blended([255, 255, 255, 128], 0), [128; 3]);
    assert_eq!(mix.blended([0, 0, 0, 128], 0xFFFF), [127; 3]);
    // A sum above one saturates.
    assert_eq!(state(ONE, ONE).blended([255, 1, 0, 0], 0xFFFF), [255; 3]);
    // The stored colour alone comes back as the nearest 8-bit value.
    let keep = state(ZERO, ONE);
    assert_eq!(keep.blended(SOURCE, STORED), [165, 36, 0]);
}

#[test]
fn off_and_under_a_logical_operation() {
    let mut state = state(ZERO, ZERO);
    assert_eq!(state.blended(SOURCE, STORED), [0; 3]);
    state.logic_op_enabled = true;
    assert_eq!(state.blended(SOURCE, STORED), SOURCE[..3]);
    state.logic_op_enabled = false;
    state.blend = false;
    assert_eq!(state.blended(SOURCE, STORED), SOURCE[..3]);
}
