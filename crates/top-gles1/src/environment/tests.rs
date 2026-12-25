// SPDX-License-Identifier: MPL-2.0
//! Expected values are tables 3.15 to 3.17 worked out by hand, in eighths so that they are
//! exact.

#![allow(
    clippy::float_arithmetic,
    reason = "expected values are written as decimals, exact in binary"
)]

use super::*;
use crate::consts::tex_env::*;
use crate::state::F_ZERO;

fn f(x: f32) -> F {
    x.to_bits()
}

const PREVIOUS_COLOR: [f32; 4] = [0.5, 0.25, 1.0, 0.75];
const SOURCE: [f32; 4] = [0.25, 0.5, 0.75, 0.5];
const CONSTANT_COLOR: [f32; 4] = [1.0, 0.0, 0.5, 0.25];

fn sample(format: u32, color: [f32; 4]) -> Sample {
    Sample {
        format,
        color: color.map(part),
    }
}

/// A component in the format of a fragment; eighths are exact.
fn part(x: f32) -> i64 {
    crate::fixed::unit(f(x))
}

/// `values` for a name, on the active unit.
fn set(c: &mut Context, name: u32, value: u32) -> u32 {
    let value = [i32::try_from(value).unwrap()];
    c.texture_environment(name::TEXTURE_ENV, name, Values::Fixed(&value));
    c.get_error()
}

fn context() -> Context {
    let mut c = Context::initial();
    let color = CONSTANT_COLOR.map(f);
    c.texture_environment(name::TEXTURE_ENV, name::COLOR, Values::Float(&color));
    c
}

/// Unit 0 alone, on [`PREVIOUS_COLOR`].
fn result(c: &Context, sample: Sample) -> [f32; 4] {
    let color = PREVIOUS_COLOR.map(part);
    run(c, color, [Some(sample), None])
}

fn run(c: &Context, color: [i64; 4], samples: [Option<Sample>; 2]) -> [f32; 4] {
    c.combiners()
        .color(color, &samples)
        .map(|x| f32::from(u16::try_from(x / 2).unwrap()) / 32_768.0)
}

#[test]
fn classic_functions_by_format() {
    let p = PREVIOUS_COLOR;
    // The samples as the sampler gives them: luminance three times, absent alpha 1.
    let alpha = sample(format::ALPHA, [0.0, 0.0, 0.0, 0.5]);
    let luminance = sample(format::LUMINANCE, [0.5, 0.5, 0.5, 1.0]);
    let both = sample(format::LUMINANCE_ALPHA, [0.5, 0.5, 0.5, 0.5]);
    let rgb = sample(format::RGB, [0.25, 0.5, 0.75, 1.0]);
    let rgba = sample(format::RGBA, SOURCE);
    for (mode, rows) in [
        (
            REPLACE,
            [
                (alpha, [p[0], p[1], p[2], 0.5]),
                (luminance, [0.5, 0.5, 0.5, 0.75]),
                (both, [0.5, 0.5, 0.5, 0.5]),
                (rgb, [0.25, 0.5, 0.75, 0.75]),
                (rgba, SOURCE),
            ],
        ),
        (
            MODULATE,
            [
                (alpha, [p[0], p[1], p[2], 0.375]),
                (luminance, [0.25, 0.125, 0.5, 0.75]),
                (both, [0.25, 0.125, 0.5, 0.375]),
                (rgb, [0.125, 0.125, 0.75, 0.75]),
                (rgba, [0.125, 0.125, 0.75, 0.375]),
            ],
        ),
        (
            DECAL,
            [
                // Undefined for the first three: passed through.
                (alpha, p),
                (luminance, p),
                (both, p),
                (rgb, [0.25, 0.5, 0.75, 0.75]),
                // Half of each.
                (rgba, [0.375, 0.375, 0.875, 0.75]),
            ],
        ),
        (
            BLEND,
            [
                (alpha, [p[0], p[1], p[2], 0.375]),
                (luminance, [0.75, 0.125, 0.75, 0.75]),
                (both, [0.75, 0.125, 0.75, 0.375]),
                // p (1 - s) + c s.
                (rgb, [0.625, 0.125, 0.625, 0.75]),
                (rgba, [0.625, 0.125, 0.625, 0.375]),
            ],
        ),
        (
            ADD,
            [
                (alpha, [p[0], p[1], p[2], 0.375]),
                // Clamped at 1.
                (luminance, [1.0, 0.75, 1.0, 0.75]),
                (both, [1.0, 0.75, 1.0, 0.375]),
                (rgb, [0.75, 0.75, 1.0, 0.75]),
                (rgba, [0.75, 0.75, 1.0, 0.375]),
            ],
        ),
    ] {
        let mut c = context();
        assert_eq!(set(&mut c, name::MODE, mode), 0);
        for (sample, want) in rows {
            let got = result(&c, sample);
            assert_eq!(got.map(f), want.map(f), "{mode:#x} {:#x}", sample.format);
        }
    }
}

/// Combine mode with this function for both parts; argument 0 is the texture, 1 the incoming
/// colour and 2 the constant's alpha.
fn combiner(function: u32) -> Context {
    let mut c = context();
    assert_eq!(set(&mut c, name::MODE, COMBINE), 0);
    assert_eq!(set(&mut c, name::COMBINE_RGB, function), 0);
    assert_eq!(set(&mut c, name::COMBINE_ALPHA, function), 0);
    c
}

#[test]
fn combiner_functions() {
    let rgba = sample(format::RGBA, SOURCE);
    for (function, want) in [
        (REPLACE, SOURCE),
        (MODULATE, [0.125, 0.125, 0.75, 0.375]),
        (ADD, [0.75, 0.75, 1.0, 1.0]),
        (ADD_SIGNED, [0.25, 0.25, 1.0, 0.75]),
        // A quarter of the texture.
        (INTERPOLATE, [0.4375, 0.3125, 0.9375, 0.6875]),
        (SUBTRACT, [0.0, 0.25, 0.0, 0.0]),
    ] {
        let got = result(&combiner(function), rgba);
        assert_eq!(got.map(f), want.map(f), "{function:#x}");
    }
}

#[test]
fn dot_products() {
    // Texture minus half: (-1/4, 0, 1/4); incoming: (0, -1/4, 1/2). Four times 1/8.
    let rgba = sample(format::RGBA, SOURCE);
    let mut c = combiner(MODULATE);
    set(&mut c, name::COMBINE_RGB, DOT3_RGB);
    assert_eq!(result(&c, rgba).map(f), [0.5, 0.5, 0.5, 0.375].map(f));
    set(&mut c, name::COMBINE_RGB, DOT3_RGBA);
    assert_eq!(result(&c, rgba).map(f), [0.5; 4].map(f));
    // The alpha of the second form is scaled as alpha.
    c.units[0].scale_alpha = f(2.0);
    assert_eq!(result(&c, rgba).map(f), [0.5, 0.5, 0.5, 1.0].map(f));
}

#[test]
fn scales_come_before_the_clamp() {
    let rgba = sample(format::RGBA, SOURCE);
    let mut c = combiner(MODULATE);
    for (name, value) in [(name::RGB_SCALE, 4.0), (name::ALPHA_SCALE, 2.0)] {
        c.texture_environment(name::TEXTURE_ENV, name, Values::Float(&[f(value)]));
    }
    assert_eq!(result(&c, rgba).map(f), [0.5, 0.5, 1.0, 0.75].map(f));
    // The classic functions have none.
    set(&mut c, name::MODE, MODULATE);
    assert_eq!(result(&c, rgba).map(f), [0.125, 0.125, 0.75, 0.375].map(f));
}

#[test]
fn sources_and_operands() {
    let rgba = sample(format::RGBA, SOURCE);
    let mut c = combiner(REPLACE);
    for (source, color) in [
        (TEXTURE, SOURCE),
        (CONSTANT, CONSTANT_COLOR),
        (PRIMARY_COLOR, PREVIOUS_COLOR),
        (PREVIOUS, PREVIOUS_COLOR),
        (TEXTURE0, SOURCE),
    ] {
        assert_eq!(set(&mut c, name::SRC0_RGB, source), 0);
        assert_eq!(set(&mut c, name::SRC0_ALPHA, source), 0);
        let [red, green, blue, alpha] = color;
        let not = |x: f32| f(1.0 - x);
        for (operand, want) in [
            (blend::SRC_COLOR, [red, green, blue].map(f)),
            (blend::ONE_MINUS_SRC_COLOR, [red, green, blue].map(not)),
            (blend::SRC_ALPHA, [f(alpha); 3]),
            (blend::ONE_MINUS_SRC_ALPHA, [not(alpha); 3]),
        ] {
            assert_eq!(set(&mut c, name::OPERAND0_RGB, operand), 0);
            let got = result(&c, rgba).map(f);
            assert_eq!(got[..3], want, "{source:#x} {operand:#x}");
            assert_eq!(got[3], f(alpha));
        }
        set(&mut c, name::OPERAND0_ALPHA, blend::ONE_MINUS_SRC_ALPHA);
        assert_eq!(f(result(&c, rgba)[3]), not(alpha));
        set(&mut c, name::OPERAND0_ALPHA, blend::SRC_ALPHA);
    }
}

#[test]
fn two_units_in_a_row() {
    let mut c = context();
    let first = sample(format::RGBA, [0.5, 1.0, 0.5, 1.0]);
    let second = sample(format::RGBA, [0.5, 0.5, 0.25, 0.5]);
    let color = PREVIOUS_COLOR.map(part);
    let run = |c: &Context, samples| run(c, color, samples).map(f);
    // Modulate twice.
    let want = [0.125, 0.125, 0.125, 0.375].map(f);
    assert_eq!(run(&c, [Some(first), Some(second)]), want);
    // A unit without a texture is not there.
    assert_eq!(run(&c, [None, None]), PREVIOUS_COLOR.map(f));
    let want = [0.25, 0.125, 0.25, 0.375].map(f);
    assert_eq!(run(&c, [None, Some(second)]), want);
    // The second unit still sees the colour that came in, and through the crossbar the
    // texture of the first.
    c.active_texture(TEXTURE0 + 1);
    set(&mut c, name::MODE, COMBINE);
    set(&mut c, name::COMBINE_RGB, REPLACE);
    set(&mut c, name::COMBINE_ALPHA, REPLACE);
    set(&mut c, name::SRC0_RGB, PRIMARY_COLOR);
    set(&mut c, name::SRC0_ALPHA, TEXTURE0);
    let want = [0.5, 0.25, 1.0, 1.0].map(f);
    assert_eq!(run(&c, [Some(first), Some(second)]), want);
    // When that one has none, the unit passes the colour through.
    assert_eq!(run(&c, [None, Some(second)]), PREVIOUS_COLOR.map(f));
    // An argument that the function does not use does not matter.
    set(&mut c, name::SRC0_ALPHA, TEXTURE);
    set(&mut c, name::SRC0_ALPHA + 1, TEXTURE0);
    let want = [0.5, 0.25, 1.0, 0.5].map(f);
    assert_eq!(run(&c, [None, Some(second)]), want);
}

#[test]
fn every_name_has_its_place() {
    let mut c = Context::initial();
    c.active_texture(TEXTURE0 + 1);
    for n in 0..3 {
        let place = usize::try_from(n).unwrap();
        for (name, value) in [
            (name::SRC0_RGB, CONSTANT),
            (name::SRC0_ALPHA, PRIMARY_COLOR),
            (name::OPERAND0_RGB, blend::ONE_MINUS_SRC_COLOR),
            (name::OPERAND0_ALPHA, blend::ONE_MINUS_SRC_ALPHA),
        ] {
            assert_eq!(set(&mut c, name + n, value), 0);
        }
        let unit = &c.units[1];
        assert_eq!(unit.source_rgb[place], CONSTANT);
        assert_eq!(unit.source_alpha[place], PRIMARY_COLOR);
        assert_eq!(unit.operand_rgb[place], blend::ONE_MINUS_SRC_COLOR);
        assert_eq!(unit.operand_alpha[place], blend::ONE_MINUS_SRC_ALPHA);
    }
    let color = [2.0, -1.0, 0.5, 1.0].map(f);
    c.texture_environment(name::TEXTURE_ENV, name::COLOR, Values::Float(&color));
    assert_eq!(c.units[1].env_color, [1.0, 0.0, 0.5, 1.0].map(f));
    let on = Values::Fixed(&[1]);
    c.texture_environment(name::POINT_SPRITE_OES, name::COORD_REPLACE_OES, on);
    assert!(c.units[1].coord_replace);
    let off = Values::Float(&[F_ZERO]);
    c.texture_environment(name::POINT_SPRITE_OES, name::COORD_REPLACE_OES, off);
    assert!(!c.units[1].coord_replace);
    assert_eq!(c.get_error(), 0);
    assert_eq!(c.units[0], Context::initial().units[0]);
}

#[test]
fn wrong_values_change_nothing() {
    let initial = Context::initial();
    for (name, value) in [
        (name::MODE, DOT3_RGB),
        (name::COMBINE_RGB, DECAL),
        (name::COMBINE_RGB, BLEND),
        // The dot products are for the colour only.
        (name::COMBINE_ALPHA, DOT3_RGB),
        (name::COMBINE_ALPHA, DOT3_RGBA),
        (name::SRC0_RGB, TEXTURE0 + 2),
        (name::SRC0_ALPHA, REPLACE),
        (name::OPERAND0_RGB, blend::DST_COLOR),
        (name::OPERAND0_ALPHA, blend::SRC_COLOR),
        (name::SRC0_RGB + 3, TEXTURE),
        (name::COLOR, 1),
        (name::COORD_REPLACE_OES, 1),
        (0x2202, 1),
    ] {
        let mut c = initial;
        assert_eq!(set(&mut c, name, value), error::INVALID_ENUM, "{name:#x}");
        assert_eq!(c, initial);
    }
    let mut c = initial;
    for scale in [0.0, 3.0, -1.0, 8.0] {
        for name in [name::RGB_SCALE, name::ALPHA_SCALE] {
            c.texture_environment(name::TEXTURE_ENV, name, Values::Float(&[f(scale)]));
            assert_eq!(c.get_error(), error::INVALID_VALUE);
        }
    }
    let mode = Values::Fixed(&[0x2100]);
    for target in [name::POINT_SPRITE_OES, 0x2301] {
        c.texture_environment(target, name::MODE, mode);
        assert_eq!(c.get_error(), error::INVALID_ENUM);
    }
    assert_eq!(c, initial);
}

#[test]
fn lengths() {
    assert_eq!(environment_length(name::COLOR), Some(4));
    for name in [
        name::MODE,
        name::ALPHA_SCALE,
        name::SRC0_RGB + 2,
        name::OPERAND0_ALPHA,
        name::COORD_REPLACE_OES,
    ] {
        assert_eq!(environment_length(name), Some(1));
    }
    assert_eq!(environment_length(name::SRC0_RGB + 3), None);
}
