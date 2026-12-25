// SPDX-License-Identifier: MPL-2.0
//! Expected values are worked out by hand from §2.10.

#![allow(
    clippy::float_arithmetic,
    clippy::float_cmp,
    reason = "expected values are written as decimals and must match exactly"
)]

use super::*;
use crate::consts::{TEXTURE0, capability, matrix_mode};
use crate::state::{F_ONE, F_ZERO, IDENTITY};

fn f(x: f32) -> F {
    x.to_bits()
}

fn vertex() -> Vertex {
    Vertex {
        position: [1.0, 2.0, 3.0, 1.0].map(f),
        normal: [0.0, 0.0, 1.0].map(f),
        color: [0.25, 0.5, 2.0, -1.0].map(f),
        tex_coord: [[1.0, 2.0, 0.0, 1.0].map(f); TEXTURE_UNITS],
        point_size: f(3.0),
    }
}

/// `normal` through the normal matrix of `modelview`, rounded.
fn normal(modelview: &Matrix, rescale: bool, normalize: bool, normal: [f32; 3]) -> [f32; 3] {
    NormalMatrix::new(modelview, rescale, normalize)
        .apply(&normal.map(f))
        .map(|a| f32::from_bits(a.round()))
}

fn scale(x: f32, y: f32, z: f32) -> Matrix {
    let mut m = IDENTITY;
    (m[0], m[5], m[10]) = (f(x), f(y), f(z));
    m
}

#[test]
fn the_initial_state_changes_nothing() {
    let context = Context::initial();
    let v = vertex();
    let out = context.process(&context.transform(), &v);
    assert_eq!(out.eye, v.position);
    assert_eq!(out.clip, v.position);
    assert_eq!(out.tex_coord, v.tex_coord);
    assert_eq!(out.fog, F_ONE);
    assert_eq!(out.point_size, f(3.0));
    // The colour is clamped whether lighting is on or not (§2.12.5).
    assert_eq!(out.front, [0.25, 0.5, 1.0, 0.0].map(f));
    assert_eq!(out.back, out.front);
}

#[test]
fn position_goes_through_both_matrices() {
    let mut context = Context::initial();
    context.translate([1.0, 1.0, -8.0].map(f));
    context.scale([2.0, 2.0, 2.0].map(f));
    context.matrix_mode(matrix_mode::PROJECTION);
    context.frustum([-1.0, 1.0, -1.0, 1.0, 1.0, 3.0].map(f));
    let out = context.process(&context.transform(), &vertex());
    // Scaled to (2, 4, 6), then moved.
    assert_eq!(out.eye, [3.0, 5.0, -2.0, 1.0].map(f));
    // Rows: x, y, -2z - 3w, -z.
    assert_eq!(out.clip, [3.0, 5.0, 1.0, 2.0].map(f));
}

#[test]
fn each_unit_has_its_texture_matrix() {
    let mut context = Context::initial();
    context.matrix_mode(matrix_mode::TEXTURE);
    context.active_texture(TEXTURE0 + 1);
    context.translate([0.5, 0.25, 0.0].map(f));
    context.push_matrix();
    context.scale([4.0, 4.0, 1.0].map(f));
    let out = context.process(&context.transform(), &vertex());
    assert_eq!(out.tex_coord[0], vertex().tex_coord[0]);
    // The top of the stack: 4 · (1, 2) + (0.5, 0.25).
    assert_eq!(out.tex_coord[1], [4.5, 8.25, 0.0, 1.0].map(f));
}

#[test]
fn normals_take_the_inverse_transpose() {
    // A plane stretched along x: its normal leans away from x.
    let m = scale(2.0, 1.0, 1.0);
    assert_eq!(normal(&m, false, false, [1.0, 1.0, 0.0]), [0.5, 1.0, 0.0]);
    // A shear x += 2y keeps the normal perpendicular: x stays, y loses 2x.
    let mut shear = IDENTITY;
    shear[4] = f(2.0);
    assert_eq!(
        normal(&shear, false, false, [1.0, 1.0, 0.0]),
        [1.0, -1.0, 0.0]
    );
    // A mirror flips the normal with the surface, and a translation does nothing.
    let mut mirror = scale(-1.0, 1.0, 1.0);
    mirror[12] = f(100.0);
    assert_eq!(
        normal(&mirror, false, false, [1.0, 2.0, 3.0]),
        [-1.0, 2.0, 3.0]
    );
}

#[test]
fn rescale_undoes_a_uniform_scale() {
    let m = scale(4.0, 4.0, 4.0);
    assert_eq!(normal(&m, false, false, [0.0, 0.0, 1.0]), [0.0, 0.0, 0.25]);
    assert_eq!(normal(&m, true, false, [0.0, 0.0, 1.0]), [0.0, 0.0, 1.0]);
    // It does not make a normal unit length that was not one before.
    assert_eq!(normal(&m, true, false, [0.0, 3.0, 4.0]), [0.0, 3.0, 4.0]);
    // Only the third row of the inverse counts: 1 / z scale.
    let m = scale(1.0, 2.0, 8.0);
    assert_eq!(normal(&m, true, false, [1.0, 1.0, 1.0]), [8.0, 4.0, 1.0]);
}

#[test]
fn normalize_makes_unit_length() {
    let m = scale(4.0, 4.0, 4.0);
    for rescale in [false, true] {
        assert_eq!(normal(&m, rescale, true, [0.0, 3.0, 4.0]), [0.0, 0.6, 0.8]);
    }
    assert_eq!(normal(&m, false, true, [0.0; 3]), [0.0; 3]);
}

#[test]
fn a_flattened_surface_keeps_its_normal() {
    // Everything on the plane z = 0: the cofactors leave only the z axis.
    let m = scale(1.0, 1.0, 0.0);
    assert_eq!(normal(&m, true, true, [0.6, 0.0, 0.8]), [0.0, 0.0, 1.0]);
    // A matrix of rank 1 leaves no direction at all.
    assert_eq!(
        normal(&scale(1.0, 0.0, 0.0), true, true, [0.0, 0.0, 1.0]),
        [0.0; 3]
    );
}

#[test]
fn normals_matter_only_to_lighting() {
    let mut context = Context::initial();
    assert!(context.transform().normal.is_none());
    context.set_enabled(capability::LIGHTING, true);
    context.set_enabled(capability::LIGHT0, true);
    context.scale([2.0, 2.0, 2.0].map(f));
    // Ambient 0.2 · 0.2, and light 0 along the z axis: diffuse 0.8 · 0.5 for the halved
    // normal. 0.04 + 0.4 = 0.44.
    let out = context.process(&context.transform(), &vertex());
    assert_eq!(out.front, [0.44, 0.44, 0.44, 1.0].map(f));
    context.set_enabled(capability::NORMALIZE, true);
    let out = context.process(&context.transform(), &vertex());
    let red = f32::from_bits(out.front[0]);
    assert!((red - 0.84).abs() < 1.0e-7, "{red}");
    assert_eq!(out.eye[3], F_ONE);
    assert_ne!(out.eye[2], F_ZERO);
}
