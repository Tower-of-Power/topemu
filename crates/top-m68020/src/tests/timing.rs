// SPDX-License-Identifier: MPL-2.0
//! Overlap of the cached examples of the user's manual, table 8-1.

use crate::timing::{
    ADD_DN_DN, MOVE_DN_POSTINC, MOVE_IND_PREDEC, Overlap, Shape, TAIL_MOVE_DN_POSTINC,
    TAIL_MOVE_IND_PREDEC,
};

fn shapes() -> [Shape; 4] {
    [
        Shape::from_row(MOVE_DN_POSTINC, TAIL_MOVE_DN_POSTINC),
        Shape::from_row(ADD_DN_DN, 0),
        Shape::from_row(MOVE_IND_PREDEC, TAIL_MOVE_IND_PREDEC),
        Shape::from_row(ADD_DN_DN, 0),
    ]
}

fn run(waits: [u8; 4]) -> [u8; 4] {
    let mut overlap = Overlap::default();
    let mut times = [0; 4];
    for ((slot, shape), wait) in times.iter_mut().zip(shapes()).zip(waits) {
        let step = overlap.apply(shape, wait);
        *slot = step.time;
        overlap = step.overlap;
    }
    times
}

#[test]
fn example_3_cached_stream() {
    assert_eq!(run([0, 0, 0, 0]), [4, 0, 7, 1]);
}

#[test]
fn example_4_cached_stream_with_one_wait() {
    // One extra clock on each transfer: one write, then a read and a write.
    assert_eq!(run([1, 0, 2, 0]), [5, 0, 8, 0]);
}

#[test]
fn nop_head_is_zero_when_best_equals_cache() {
    let shape = Shape::from_row(MOVE_DN_POSTINC, TAIL_MOVE_DN_POSTINC);
    assert_eq!(shape.head, 0);
}
