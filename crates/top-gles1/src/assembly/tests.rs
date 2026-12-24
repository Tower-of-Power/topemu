// SPDX-License-Identifier: MPL-2.0
use super::*;
use crate::consts::primitive::*;
use alloc::vec::Vec;

fn lines(mode: u32, count: u32) -> Vec<[u32; 2]> {
    primitives(mode, count)
        .map(|p| match p {
            Primitive::Line(ends) => ends,
            other => panic!("{other:?}"),
        })
        .collect()
}

fn triangles(mode: u32, count: u32) -> Vec<[u32; 3]> {
    primitives(mode, count)
        .map(|p| match p {
            Primitive::Triangle(corners) => corners,
            other => panic!("{other:?}"),
        })
        .collect()
}

#[test]
fn points_and_lines() {
    assert!(primitives(POINTS, 2).eq([Primitive::Point(0), Primitive::Point(1)]));
    // The odd vertex at the end is ignored.
    assert_eq!(lines(LINES, 5), [[0, 1], [2, 3]]);
    assert_eq!(lines(LINE_STRIP, 4), [[0, 1], [1, 2], [2, 3]]);
    assert_eq!(lines(LINE_LOOP, 3), [[0, 1], [1, 2], [2, 0]]);
    assert_eq!(lines(LINE_LOOP, 2), [[0, 1], [1, 0]]);
}

#[test]
fn triangles_keep_the_order_of_figure_2_4() {
    assert_eq!(triangles(TRIANGLES, 8), [[0, 1, 2], [3, 4, 5]]);
    assert_eq!(
        triangles(TRIANGLE_STRIP, 6),
        [[0, 1, 2], [2, 1, 3], [2, 3, 4], [4, 3, 5]]
    );
    assert_eq!(
        triangles(TRIANGLE_FAN, 5),
        [[0, 1, 2], [0, 2, 3], [0, 3, 4]]
    );
}

#[test]
fn a_strip_winds_one_way() {
    // The zigzag of figure 2.4 (a): even vertices below, odd ones above.
    let at = |n: u32| [i64::from(n), i64::from(n % 2)];
    for [a, b, c] in triangles(TRIANGLE_STRIP, 9) {
        let (a, b, c) = (at(a), at(b), at(c));
        let doubled = (b[0] - a[0]) * (c[1] - a[1]) - (c[0] - a[0]) * (b[1] - a[1]);
        assert!(doubled < 0, "{a:?} {b:?} {c:?}");
    }
}

#[test]
fn too_few_vertices_make_nothing() {
    for (mode, enough) in [
        (POINTS, 1),
        (LINES, 2),
        (LINE_STRIP, 2),
        (LINE_LOOP, 2),
        (TRIANGLES, 3),
        (TRIANGLE_STRIP, 3),
        (TRIANGLE_FAN, 3),
    ] {
        for count in 0..enough {
            assert_eq!(primitives(mode, count).count(), 0, "mode {mode}, {count}");
        }
        assert_ne!(primitives(mode, enough).count(), 0, "mode {mode}");
    }
    assert_eq!(primitives(7, 9).count(), 0);
}

#[test]
fn the_flat_colour_is_the_last_vertex() {
    // Table 2.10, counting from 1 there: i + 2, i + 2 and 3i.
    for (mode, want) in [
        (POINTS, [0, 1]),
        (LINES, [1, 3]),
        (LINE_STRIP, [1, 2]),
        (TRIANGLES, [2, 5]),
        (TRIANGLE_STRIP, [2, 3]),
        (TRIANGLE_FAN, [2, 3]),
    ] {
        let flat = primitives(mode, 6).take(2).map(Primitive::flat_vertex);
        assert!(flat.eq(want), "mode {mode}");
    }
    let closing = primitives(LINE_LOOP, 4).last();
    assert_eq!(closing.map(Primitive::flat_vertex), Some(0));
}
