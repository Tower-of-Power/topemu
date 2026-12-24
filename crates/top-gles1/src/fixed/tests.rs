// SPDX-License-Identifier: MPL-2.0
use super::*;
use crate::real::ratio;
use crate::state::{F_ONE, F_ZERO};

#[test]
fn shifts_round_and_stop_at_the_limit() {
    for (value, power, want) in [
        (5, 0, 5),
        (5, 3, 40),
        (-5, 3, -40),
        // Halves go up.
        (5, -1, 3),
        (-5, -1, -2),
        (7, -2, 2),
        (9, -80, 0),
        (1, 61, 1 << 61),
        (1, 62, LIMIT),
        (-1, 200, -LIMIT),
        (0, 200, 0),
        (i64::MAX, 0, LIMIT),
        (i64::MIN, -62, -1),
    ] {
        assert_eq!(scaled(value, power), want, "{value} {power}");
    }
}

#[test]
fn numbers_of_the_vertex_stage() {
    assert_eq!([F_ZERO, F_ONE, ratio(3, 8)].map(unit), [0, ONE, 3 << 13]);
    assert_eq!([ratio(-1, 2), ratio(5, 2)].map(unit), [0, ONE]);
    assert_eq!([F_ZERO, F_ONE].map(depth), [0, DEPTH_ONE]);
    assert_eq!(rounded(depth(ratio(1, 3)), DEPTH_BITS), 21_845);
    let quarter = Wide::from(ratio(-1, 4));
    assert_eq!(coord(quarter), -(1 << 30));
    assert_eq!(coord(quarter.scaled(100)), -LIMIT);
}

#[test]
fn logarithms() {
    for power in 0..63 {
        assert_eq!(log2(1 << power), power << LOG_BITS);
    }
    assert_eq!(log2(0), 0);
    // log2(3) is 1.584962, and 0.584962 · 4096 is 2396.006.
    assert_eq!(log2(3), (1 << LOG_BITS) + 2396);
    assert_eq!(log2(-3 << 40), (41 << LOG_BITS) + 2396);
}
