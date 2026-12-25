// SPDX-License-Identifier: MPL-2.0
use super::*;
use crate::consts::fog;
use crate::state::{F_MINUS_ONE, F_ONE, F_ZERO};

fn f(x: f32) -> F {
    x.to_bits()
}

#[test]
fn fixed_point_range() {
    for (value, want) in [
        (0, 0.0),
        (1, 1.0 / 65536.0),
        (-1, -1.0 / 65536.0),
        (0x0001_8000, 1.5),
        (-0x0001_0000, -1.0),
        (i32::MIN, -32768.0),
        // 31 significant bits round up to the next power of two.
        (i32::MAX, 32768.0),
        // 25 bits, a tie: to the even neighbour below.
        (0x0100_0001, 256.0),
    ] {
        assert_eq!(fixed(value), f(want), "{value:#x}");
    }
    // The even neighbour above, and 24 bits, which fit.
    assert_eq!(fixed(0x0100_0003), 0x4380_0002);
    assert_eq!(fixed(0x00FF_FFFF), 0x437F_FFFF);
}

#[test]
fn colour_octets() {
    // 51 / 255 = 1 / 5 and 128 / 255, nearest single.
    assert_eq!(
        color_ub([0, 51, 128, 255]),
        [F_ZERO, 0x3E4C_CCCD, 0x3F00_8081, F_ONE]
    );
}

#[test]
fn both_forms_store_the_same() {
    let mut x = Context::initial();
    let mut y = Context::initial();
    // An enumerant is not scaled in the fixed form, and is a number in the other.
    x.fog(fog_name::MODE, Values::Fixed(&[0x2601]));
    y.fog(fog_name::MODE, Values::Float(&[f(9729.0)]));
    assert_eq!(x.fog.mode, fog::LINEAR);
    for (name, fixed_value, float) in [
        (fog_name::DENSITY, 0x8000, 0.5),
        (fog_name::START, -0x0001_0000, -1.0),
        (fog_name::END, 0x0014_0000, 20.0),
    ] {
        x.fog(name, Values::Fixed(&[fixed_value]));
        y.fog(name, Values::Float(&[f(float)]));
    }
    assert_eq!(x.fog.start, F_MINUS_ONE);
    x.fog(
        fog_name::COLOR,
        Values::Fixed(&[0x8000, 0, 0x0002_0000, -5]),
    );
    y.fog(
        fog_name::COLOR,
        Values::Float(&[0.5, 0.0, 2.0, -5.0].map(f)),
    );
    assert_eq!(x.fog.color, [f(0.5), F_ZERO, F_ONE, F_ZERO]);
    x.point_parameter(point_name::SIZE_MIN, Values::Fixed(&[0x0002_0000]));
    y.point_parameter(point_name::SIZE_MIN, Values::Float(&[f(2.0)]));
    x.point_parameter(point_name::SIZE_MAX, Values::Fixed(&[0x0003_0000]));
    y.point_parameter(point_name::SIZE_MAX, Values::Float(&[f(3.0)]));
    x.point_parameter(point_name::FADE_THRESHOLD_SIZE, Values::Fixed(&[0x4000]));
    y.point_parameter(point_name::FADE_THRESHOLD_SIZE, Values::Float(&[f(0.25)]));
    let name = point_name::DISTANCE_ATTENUATION;
    x.point_parameter(name, Values::Fixed(&[0, 0x0001_0000, 0x8000]));
    y.point_parameter(name, Values::Float(&[0.0, 1.0, 0.5].map(f)));
    assert_eq!(x.raster.point_attenuation, [F_ZERO, F_ONE, f(0.5)]);
    assert_eq!(x.get_error(), error::NO_ERROR);
    assert_eq!(x, y);
}

#[test]
fn wrong_names_and_forms() {
    let calls: [fn(&mut Context); 7] = [
        |c| c.fog(0, Values::Fixed(&[0])),
        |c| c.fog(fog_name::COLOR, Values::Fixed(&[0])),
        |c| c.fog(fog_name::MODE, Values::Fixed(&[0])),
        |c| c.fog(fog_name::MODE, Values::Float(&[0x7F80_0000])),
        |c| c.point_parameter(0, Values::Float(&[F_ONE])),
        |c| c.point_parameter(point_name::DISTANCE_ATTENUATION, Values::Float(&[F_ONE])),
        |c| c.point_parameter(fog_name::COLOR, Values::Float(&[F_ONE; 4])),
    ];
    for (i, call) in calls.iter().enumerate() {
        let mut context = Context::initial();
        call(&mut context);
        assert_eq!(context.get_error(), error::INVALID_ENUM, "call {i}");
        assert_eq!(context, Context::initial(), "call {i}");
    }
    let mut context = Context::initial();
    context.fog(fog_name::DENSITY, Values::Fixed(&[-1]));
    assert_eq!(context.get_error(), error::INVALID_VALUE);
}

#[test]
fn lengths_match_what_the_commands_take() {
    for name in 0x0B60..0x0B70 {
        let length = fog_length(name);
        assert_eq!(length.is_some(), (0x0B62..=0x0B66).contains(&name));
        let mut context = Context::initial();
        // 0x0800 is GL_EXP.
        context.fog(name, Values::Fixed(&[0x0800; 4][..length.unwrap_or(0)]));
        assert_eq!(context.get_error() == error::NO_ERROR, length.is_some());
    }
    for name in 0x8120..0x8130 {
        let length = point_length(name);
        assert_eq!(length.is_some(), (0x8126..=0x8129).contains(&name));
        let mut context = Context::initial();
        context.point_parameter(name, Values::Fixed(&[1; 3][..length.unwrap_or(0)]));
        assert_eq!(context.get_error() == error::NO_ERROR, length.is_some());
    }
}
