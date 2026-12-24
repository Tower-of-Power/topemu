// SPDX-License-Identifier: MPL-2.0
//! Expected values come from the matrices printed in §2.10.2, worked out apart from this crate.

use super::*;
use crate::state::F_180;

const NAN: F = 0x7FC0_0000;
const INFINITY: F = 0x7F80_0000;

fn f(x: f32) -> F {
    x.to_bits()
}

fn matrix(elements: [f32; 16]) -> Matrix {
    elements.map(f32::to_bits)
}

/// Column-major 1 to 16.
fn counting() -> Matrix {
    core::array::from_fn(|i| f(f32::from(u8::try_from(i + 1).unwrap())))
}

fn after(call: impl FnOnce(&mut Context)) -> Matrix {
    let mut context = Context::initial();
    call(&mut context);
    assert_eq!(context.get_error(), error::NO_ERROR);
    *context.current_matrix()
}

fn rejects(code: u32, call: impl FnOnce(&mut Context)) {
    let mut context = Context::initial();
    call(&mut context);
    assert_eq!(context.get_error(), code);
    assert_eq!(context, Context::initial());
}

#[test]
fn the_product_is_current_times_new() {
    // Scale then translate: the offset is scaled.
    let m = after(|c| {
        c.scale([2.0, 3.0, 4.0].map(f));
        c.translate([10.0, 20.0, 30.0].map(f));
    });
    let mut want = matrix([
        2.0, 0.0, 0.0, 0.0, 0.0, 3.0, 0.0, 0.0, 0.0, 0.0, 4.0, 0.0, 20.0, 60.0, 120.0, 1.0,
    ]);
    assert_eq!(m, want);
    // The other order does not scale it.
    let m = after(|c| {
        c.translate([10.0, 20.0, 30.0].map(f));
        c.scale([2.0, 3.0, 4.0].map(f));
    });
    want[12..15].copy_from_slice(&[10.0, 20.0, 30.0].map(f));
    assert_eq!(m, want);
}

#[test]
fn a_full_product() {
    let square = matrix([
        90.0, 100.0, 110.0, 120.0, 202.0, 228.0, 254.0, 280.0, 314.0, 356.0, 398.0, 440.0, 426.0,
        484.0, 542.0, 600.0,
    ]);
    assert_eq!(product(&counting(), &counting()), square);
    assert_eq!(product(&counting(), &IDENTITY), counting());
    assert_eq!(product(&IDENTITY, &counting()), counting());
}

#[test]
fn each_mode_has_its_own_stack() {
    let mut c = Context::initial();
    c.matrix_mode(matrix_mode::PROJECTION);
    c.load_matrix(&counting());
    c.matrix_mode(matrix_mode::TEXTURE);
    c.active_texture(TEXTURE0 + 1);
    c.scale([F_180; 3]);
    assert_eq!(c.get_error(), error::NO_ERROR);
    assert_eq!(c.matrices.projection[0], counting());
    assert_eq!(c.matrices.texture[1][0][0], F_180);
    assert_eq!(c.matrices.texture[0][0], IDENTITY);
    assert_eq!(c.matrices.modelview[0], IDENTITY);
    c.matrix_mode(matrix_mode::PROJECTION);
    c.load_identity();
    assert_eq!(c.matrices.projection[0], IDENTITY);
}

#[test]
fn unknown_modes_are_rejected() {
    rejects(error::INVALID_ENUM, |c| c.matrix_mode(0));
    rejects(error::INVALID_ENUM, |c| {
        c.matrix_mode(matrix_mode::MATRIX_PALETTE_OES);
    });
}

#[test]
fn push_copies_and_pop_restores() {
    let mut c = Context::initial();
    c.load_matrix(&counting());
    c.push_matrix();
    assert_eq!(*c.current_matrix(), counting());
    c.load_identity();
    c.pop_matrix();
    assert_eq!(*c.current_matrix(), counting());
    assert_eq!(c.get_error(), error::NO_ERROR);
}

#[test]
fn stacks_report_both_ends() {
    for (mode, depth) in [
        (matrix_mode::MODELVIEW, MODELVIEW_STACK_DEPTH),
        (matrix_mode::PROJECTION, PROJECTION_STACK_DEPTH),
        (matrix_mode::TEXTURE, TEXTURE_STACK_DEPTH),
    ] {
        let mut c = Context::initial();
        c.matrix_mode(mode);
        c.pop_matrix();
        assert_eq!(c.get_error(), error::STACK_UNDERFLOW);
        for _ in 1..depth {
            c.push_matrix();
        }
        assert_eq!(c.get_error(), error::NO_ERROR);
        let full = c;
        c.push_matrix();
        assert_eq!(c.get_error(), error::STACK_OVERFLOW);
        assert_eq!(c, full);
        for _ in 1..depth {
            c.pop_matrix();
        }
        assert_eq!(c.get_error(), error::NO_ERROR);
        c.pop_matrix();
        assert_eq!(c.get_error(), error::STACK_UNDERFLOW);
    }
}

#[test]
fn quarter_turns_are_exact() {
    // Counter-clockwise about +z: x goes to y, y to -x.
    let m = after(|c| c.rotate(f(90.0), [0.0, 0.0, 5.0].map(f)));
    let want = [
        0.0, 1.0, 0.0, 0.0, -1.0, 0.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 1.0_f32,
    ];
    for (i, (&got, want)) in m.iter().zip(want).enumerate() {
        assert!(equal(got, f(want)), "element {i}: {got:08x}");
    }
}

#[test]
fn a_general_rotation() {
    let m = after(|c| c.rotate(f(30.0), [1.0, 2.0, 3.0].map(f)));
    let want: Matrix = [
        0x3F60_26FF,
        0x3ED7_0E51,
        0xBE74_4715,
        0,
        0xBEC3_7515,
        0x3F67_8075,
        0x3E43_A22B,
        0,
        0x3E97_8964,
        0xBD9C_1587,
        0x3F73_C03B,
        0,
        0,
        0,
        0,
        0x3F80_0000,
    ];
    assert_eq!(m, want);
}

#[test]
fn an_axis_without_length_changes_nothing() {
    let m = after(|c| {
        c.load_matrix(&counting());
        c.rotate(f(30.0), [0.0, -0.0, 0.0].map(f));
    });
    assert_eq!(m, counting());
}

/// Angle, sine, cosine, each the nearest binary32 of the value worked out with 60 digits.
#[test]
fn sines_and_cosines() {
    for (angle, sin, cos) in [
        (0x0001_16C2, 0x0000_04DE, 0x3F80_0000), // subnormal
        (0x38D1_B717, 0x35EA_410E, 0x3F80_0000), // 0.0001
        (0x3980_0000, 0x368E_FA35, 0x3F80_0000), // 2^-12
        (0x3F80_0000, 0x3C8E_F859, 0x3F7F_F605), // 1
        (0x41F0_0000, 0x3F00_0000, 0x3F5D_B3D7), // 30
        (0x4234_0000, 0x3F35_04F3, 0x3F35_04F3), // 45
        (0x4238_0000, 0x3F38_26A7, 0x3F31_D522), // 46
        (0x4270_0000, 0x3F5D_B3D7, 0x3F00_0000), // 60
        (0x42B3_FFFF, 0x3F80_0000, 0x340E_FA35), // just below 90
        (0x42B4_0000, 0x3F80_0000, 0x0000_0000), // 90
        (0x4307_0000, 0x3F35_04F3, 0xBF35_04F3), // 135
        (0x4334_0001, 0xB48E_FA35, 0xBF80_0000), // just above 180
        (0x4348_0000, 0xBEAF_1D44, 0xBF70_8FB2), // 200
        (0x4387_0000, 0xBF80_0000, 0x0000_0000), // 270
        (0x4396_0000, 0xBF5D_B3D7, 0x3F00_0000), // 300
        (0x43B3_FFFF, 0xB50E_FA35, 0x3F80_0000), // just below 360
        (0x43B4_0000, 0x0000_0000, 0x3F80_0000), // 360
        (0x43C3_0000, 0x3F00_0000, 0x3F5D_B3D7), // 390
        (0xC1F0_0000, 0xBF00_0000, 0x3F5D_B3D7), // -30
        (0xC2B4_0000, 0xBF80_0000, 0x0000_0000), // -90
        (0x5015_02F9, 0xBF7C_1C5C, 0x3E31_D0D4), // 1e10
        (0x7F7F_C99E, 0xBF31_D522, 0xBF38_26A7), // 3.4e38
    ] {
        let (s, c) = sin_cos_degrees(angle);
        assert_eq!((s.round(), c.round()), (sin, cos), "angle {angle:08x}");
    }
    for angle in [INFINITY, NAN] {
        let (s, c) = sin_cos_degrees(angle);
        assert_eq!((s.round(), c.round()), (NAN, NAN));
    }
}

#[test]
fn view_volumes() {
    // Left, right, bottom, top, near, far.
    let planes = [-1.0, 3.0, -2.0, 6.0, 1.0, 5.0].map(f);
    let m = after(|c| c.frustum(planes));
    // 2n/(r-l), 2n/(t-b), (r+l)/(r-l), (t+b)/(t-b), -(f+n)/(f-n), -2fn/(f-n)
    let want = [
        0.5, 0.0, 0.0, 0.0, 0.0, 0.25, 0.0, 0.0, 0.5, 0.5, -1.5, -1.0, 0.0, 0.0, -2.5, 0.0,
    ];
    for (i, (&got, want)) in m.iter().zip(want).enumerate() {
        assert!(equal(got, f(want)), "frustum element {i}: {got:08x}");
    }
    let m = after(|c| c.ortho(planes));
    let want = [
        0.5, 0.0, 0.0, 0.0, 0.0, 0.25, 0.0, 0.0, 0.0, 0.0, -0.5, 0.0, -0.5, -0.5, -1.5, 1.0,
    ];
    for (i, (&got, want)) in m.iter().zip(want).enumerate() {
        assert!(equal(got, f(want)), "ortho element {i}: {got:08x}");
    }
}

#[test]
fn degenerate_volumes_are_rejected() {
    let good = [-1.0, 1.0, -1.0, 1.0, 1.0, 2.0];
    for (i, value) in [(1, -1.0), (3, -1.0), (5, 1.0)] {
        let mut planes = good;
        planes[i] = value;
        rejects(error::INVALID_VALUE, |c| c.frustum(planes.map(f)));
        rejects(error::INVALID_VALUE, |c| c.ortho(planes.map(f)));
    }
    for (i, value) in [(4, 0.0), (4, -1.0), (5, 0.0), (5, -2.0), (5, f32::NAN)] {
        let mut planes = good;
        planes[i] = value;
        rejects(error::INVALID_VALUE, |c| c.frustum(planes.map(f)));
    }
    // An orthographic volume may start behind the eye.
    after(|c| c.ortho([-1.0, 1.0, -1.0, 1.0, -1.0, 1.0].map(f)));
}
