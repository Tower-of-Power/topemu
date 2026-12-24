// SPDX-License-Identifier: MPL-2.0
//! The lighting equation term by term. Every scene is black except for the term under test,
//! and distances and angles are chosen so that the result can be worked out by hand.

#![allow(
    clippy::float_arithmetic,
    clippy::float_cmp,
    reason = "expected values are written as decimals and must match exactly"
)]

use super::*;
use crate::state::{F_MINUS_ONE, F_ONE};

const EYE: [f32; 4] = [0.0, 0.0, 0.0, 1.0];
const Z: [f32; 3] = [0.0, 0.0, 1.0];
/// Three different components, to catch one that is mixed up; exact in binary.
const HUE: [f32; 4] = [1.0, 0.5, 0.25, 1.0];
const WHITE: [f32; 4] = [1.0; 4];
const BLACK: [f32; 4] = [0.0, 0.0, 0.0, 1.0];

fn f(x: f32) -> F {
    x.to_bits()
}

/// Lighting on; one black light on the z axis at infinity; black materials.
fn scene() -> Lighting {
    let mut lighting = Lighting::initial();
    lighting.enabled = true;
    for color in [
        &mut lighting.model_ambient,
        &mut lighting.material_ambient,
        &mut lighting.material_diffuse,
    ] {
        *color = BLACK.map(f);
    }
    lighting.lights[0].enabled = true;
    lighting.lights[0].diffuse = BLACK.map(f);
    lighting.lights[0].specular = BLACK.map(f);
    lighting
}

/// A scene whose only term is white diffuse light on a surface of colour [`HUE`].
fn diffuse() -> Lighting {
    let mut lighting = scene();
    lighting.lights[0].diffuse = WHITE.map(f);
    lighting.material_diffuse = HUE.map(f);
    lighting
}

/// The same for specular light.
fn specular(shininess: f32) -> Lighting {
    let mut lighting = scene();
    lighting.lights[0].specular = WHITE.map(f);
    lighting.material_specular = HUE.map(f);
    lighting.material_shininess = f(shininess);
    lighting
}

fn sides(lighting: &Lighting, normal: [f32; 3]) -> [[f32; 4]; 2] {
    let normal = normal.map(|a| Wide::from(f(a)));
    lighting
        .colors(&EYE.map(f), Some(normal), &WHITE.map(f))
        .map(|color| color.map(f32::from_bits))
}

fn front(lighting: &Lighting, normal: [f32; 3]) -> [f32; 4] {
    sides(lighting, normal)[0]
}

/// [`HUE`] at this strength; alpha is the material's.
fn hue(strength: f32) -> [f32; 4] {
    let [r, g, b, a] = HUE;
    [r * strength, g * strength, b * strength, a]
}

#[test]
fn emission_and_scene_ambient() {
    let mut lighting = scene();
    lighting.material_emission = [0.25, 0.0, 0.0, 0.0].map(f);
    lighting.material_ambient = HUE.map(f);
    lighting.model_ambient = [0.5, 0.5, 1.0, 0.0].map(f);
    assert_eq!(front(&lighting, Z), [0.75, 0.25, 0.25, 1.0]);
}

#[test]
fn alpha_is_the_diffuse_alpha() {
    let mut lighting = diffuse();
    lighting.material_diffuse[3] = f(0.5);
    lighting.lights[0].diffuse[3] = f(0.25);
    assert_eq!(front(&lighting, Z)[3], 0.5);
}

#[test]
fn light_ambient_ignores_the_normal() {
    let mut lighting = scene();
    lighting.material_ambient = HUE.map(f);
    lighting.lights[0].ambient = [0.5; 4].map(f);
    assert_eq!(front(&lighting, [0.0, 0.0, -1.0]), hue(0.5));
}

#[test]
fn diffuse_follows_the_cosine() {
    let lighting = diffuse();
    assert_eq!(front(&lighting, Z), hue(1.0));
    // The normal is used as given, not made unit length.
    assert_eq!(front(&lighting, [0.0, 0.0, 0.5]), hue(0.5));
    assert_eq!(front(&lighting, [0.75, 0.0, 0.25]), hue(0.25));
    assert_eq!(front(&lighting, [0.0, 0.0, -1.0]), BLACK);
}

#[test]
fn a_position_with_w_is_a_place() {
    let mut lighting = diffuse();
    // (0, 0, 4) seen from the origin, and from (0, 3, 0): (0, -3, 4) / 5.
    lighting.lights[0].position = [0.0, 0.0, 8.0, 2.0].map(f);
    assert_eq!(front(&lighting, Z), hue(1.0));
    let normal = Z.map(|a| Wide::from(f(a)));
    let vertex = [0.0, 3.0, 0.0, 1.0].map(f);
    let [side, _] = lighting.colors(&vertex, Some(normal), &WHITE.map(f));
    assert_eq!(side[0], f(0.8));
}

#[test]
fn attenuation() {
    let mut lighting = diffuse();
    lighting.lights[0].attenuation = [1.0, 0.5, 0.25].map(f);
    // At infinity it does not count.
    assert_eq!(front(&lighting, Z), hue(1.0));
    // At distance 2: 1 + 1 + 1. At distance 4, without the constant: 2 + 4 and 4.
    lighting.lights[0].position = [0.0, 0.0, 2.0, 1.0].map(f);
    assert_eq!(front(&lighting, Z)[0], 1.0 / 3.0);
    lighting.lights[0].position = [0.0, 0.0, 4.0, 1.0].map(f);
    lighting.lights[0].attenuation = [0.0, 0.0, 0.25].map(f);
    assert_eq!(front(&lighting, Z), hue(0.25));
    lighting.lights[0].attenuation = [0.0, 1.0, 0.0].map(f);
    assert_eq!(front(&lighting, Z), hue(0.25));
}

#[test]
fn specular_uses_the_half_vector() {
    // Light and viewer both on the z axis: the half vector is the axis.
    assert_eq!(front(&specular(0.0), Z), hue(1.0));
    assert_eq!(front(&specular(1.0), [0.0, 0.0, 0.5]), hue(0.5));
    assert_eq!(front(&specular(3.0), [0.0, 0.0, 0.5]), hue(0.125));
    // Light on the x axis: the half vector is (1, 0, 1) / √2.
    let mut lighting = specular(2.0);
    lighting.lights[0].position = [1.0, 0.0, 0.0, 0.0].map(f);
    assert_eq!(front(&lighting, [1.0, 0.0, 0.0]), hue(0.5));
    // Facing away from the light there is none, though the half vector is in front.
    assert_eq!(front(&lighting, [-0.5, 0.0, 1.0]), BLACK);
    assert_eq!(front(&lighting, Z), BLACK);
}

#[test]
fn spotlight() {
    let mut lighting = diffuse();
    let light = &mut lighting.lights[0];
    // The light at (3, 0, 4) shines along -z; the vertex is at cosine 4 / 5.
    light.position = [3.0, 0.0, 4.0, 1.0].map(f);
    light.spot_direction = [0.0, 0.0, -2.0].map(f);
    // cos 30° = 0.87, cos 45° = 0.71.
    light.spot_cutoff = f(30.0);
    let normal = [0.6, 0.0, 0.8];
    assert_eq!(front(&lighting, normal), BLACK);
    lighting.lights[0].spot_cutoff = f(45.0);
    let lit = front(&lighting, normal);
    assert!((lit[0] - 1.0).abs() < 1.0e-6, "{lit:?}");
    lighting.lights[0].spot_exponent = f(2.0);
    let lit = front(&lighting, normal);
    assert!((lit[0] - 0.64).abs() < 1.0e-6, "{lit:?}");
    // Pointing the other way the vertex is outside any cone but the uniform one.
    lighting.lights[0].spot_direction = Z.map(f);
    assert_eq!(front(&lighting, normal), BLACK);
    lighting.lights[0].spot_cutoff = F_180;
    let lit = front(&lighting, normal);
    assert!((lit[0] - 1.0).abs() < 1.0e-6, "{lit:?}");
}

#[test]
fn lights_add_up_and_disabled_ones_do_not() {
    let mut lighting = diffuse();
    lighting.lights[0].diffuse = [0.25; 4].map(f);
    lighting.lights[7] = lighting.lights[0];
    lighting.lights[3] = lighting.lights[0];
    lighting.lights[3].enabled = false;
    assert_eq!(front(&lighting, Z), hue(0.5));
    // The sum is clamped at the end, not on the way.
    lighting.lights[0].diffuse = [4.0; 4].map(f);
    lighting.lights[7].diffuse = [-3.5; 4].map(f);
    assert_eq!(front(&lighting, Z), hue(0.5));
}

#[test]
fn two_sided_lighting_turns_the_normal() {
    let mut lighting = diffuse();
    assert_eq!(sides(&lighting, Z), [hue(1.0); 2]);
    lighting.two_side = true;
    assert_eq!(sides(&lighting, Z), [hue(1.0), BLACK]);
    assert_eq!(sides(&lighting, [0.0, 0.0, -1.0]), [BLACK, hue(1.0)]);
}

#[test]
fn colour_material_takes_the_colour_of_the_vertex() {
    let mut lighting = scene();
    lighting.color_material = true;
    lighting.lights[0].ambient = [0.25; 4].map(f);
    lighting.lights[0].diffuse = [0.5; 4].map(f);
    let normal = Z.map(|a| Wide::from(f(a)));
    let color = [1.0, 0.5, 0.25, 0.75].map(f);
    let [side, _] = lighting.colors(&EYE.map(f), Some(normal), &color);
    assert_eq!(side, [0.75, 0.375, 0.1875, 0.75].map(f));
}

#[test]
fn colour_material_is_permanent() {
    let mut c = Context::initial();
    c.color(HUE.map(f));
    assert_ne!(c.lighting.material_diffuse, HUE.map(f));
    // From the moment it is enabled.
    c.set_enabled(capability::COLOR_MATERIAL, true);
    assert_eq!(c.lighting.material_ambient, HUE.map(f));
    c.color(WHITE.map(f));
    assert_eq!(c.lighting.material_diffuse, WHITE.map(f));
    // A material of its own only counts for what is not tracked.
    let blue = [0.0, 0.0, 1.0, 1.0].map(f);
    for name in [material_name::AMBIENT_AND_DIFFUSE, material_name::EMISSION] {
        c.material(face::FRONT_AND_BACK, name, Values::Float(&blue));
    }
    assert_eq!(c.lighting.material_diffuse, WHITE.map(f));
    assert_eq!(c.lighting.material_emission, blue);
    c.set_enabled(capability::COLOR_MATERIAL, false);
    c.color(HUE.map(f));
    assert_eq!(c.lighting.material_ambient, WHITE.map(f));
    c.material(
        face::FRONT_AND_BACK,
        material_name::AMBIENT_AND_DIFFUSE,
        Values::Float(&blue),
    );
    assert_eq!(c.lighting.material_ambient, blue);
    assert_eq!(c.lighting.material_diffuse, blue);
    assert_eq!(c.get_error(), error::NO_ERROR);
}

#[test]
fn positions_and_directions_are_transformed_when_set() {
    let mut c = Context::initial();
    c.translate([1.0, 2.0, 3.0].map(f));
    c.scale([2.0, 2.0, 2.0].map(f));
    let light = capability::LIGHT0 + 2;
    let one = 0x0001_0000;
    c.light(light, light_name::POSITION, Values::Fixed(&[one; 4]));
    c.light(
        light,
        light_name::SPOT_DIRECTION,
        Values::Fixed(&[one, 0, -one]),
    );
    c.load_identity();
    let light = &c.lighting.lights[2];
    assert_eq!(light.position, [3.0, 4.0, 5.0, 1.0].map(f));
    assert_eq!(light.spot_direction, [2.0, 0.0, -2.0].map(f));
}

#[test]
fn every_name_has_its_slot() {
    let mut c = Context::initial();
    let color = HUE.map(f);
    let light = capability::LIGHT0;
    for name in [
        light_name::AMBIENT,
        light_name::DIFFUSE,
        light_name::SPECULAR,
    ] {
        c.light(light, name, Values::Float(&color));
    }
    for (name, value) in [
        (light_name::SPOT_EXPONENT, 128.0),
        (light_name::SPOT_CUTOFF, 90.0),
        (light_name::CONSTANT_ATTENUATION, 2.0),
        (light_name::LINEAR_ATTENUATION, 3.0),
        (light_name::QUADRATIC_ATTENUATION, 4.0),
    ] {
        c.light(light, name, Values::Float(&[f(value)]));
    }
    let set = c.lighting.lights[0];
    assert_eq!([set.ambient, set.diffuse, set.specular], [color; 3]);
    assert_eq!(set.spot_exponent, f(128.0));
    assert_eq!(set.spot_cutoff, f(90.0));
    assert_eq!(set.attenuation, [2.0, 3.0, 4.0].map(f));

    let both = face::FRONT_AND_BACK;
    c.material(both, material_name::SPECULAR, Values::Float(&color));
    c.material(both, material_name::SHININESS, Values::Fixed(&[0x8000]));
    assert_eq!(c.lighting.material_specular, color);
    assert_eq!(c.lighting.material_shininess, f(0.5));

    c.light_model(light_model_name::AMBIENT, Values::Float(&color));
    c.light_model(light_model_name::TWO_SIDE, Values::Float(&[F_ONE]));
    assert_eq!(c.lighting.model_ambient, color);
    assert!(c.lighting.two_side);
    c.light_model(light_model_name::TWO_SIDE, Values::Fixed(&[0]));
    assert!(!c.lighting.two_side);
    assert_eq!(c.get_error(), error::NO_ERROR);
}

fn rejects(code: u32, call: impl FnOnce(&mut Context)) {
    let mut c = Context::initial();
    call(&mut c);
    assert_eq!(c.get_error(), code);
    assert_eq!(c, Context::initial());
}

#[test]
fn wrong_names_change_nothing() {
    let four = [F_ONE; 4];
    let four = Values::Float(&four);
    let light = capability::LIGHT0;
    let both = face::FRONT_AND_BACK;
    rejects(error::INVALID_ENUM, |c| {
        c.light(light + 8, light_name::AMBIENT, four);
    });
    rejects(error::INVALID_ENUM, |c| c.light(light, 0x120A, four));
    rejects(error::INVALID_ENUM, |c| {
        c.material(face::FRONT, material_name::AMBIENT, four);
    });
    rejects(error::INVALID_ENUM, |c| c.material(both, 0x1603, four));
    rejects(error::INVALID_ENUM, |c| c.light_model(0x0B51, four));
    // A single value for a parameter that has more.
    let single = [F_ONE];
    let single = Values::Float(&single);
    rejects(error::INVALID_ENUM, |c| {
        c.light(light, light_name::POSITION, single);
    });
    rejects(error::INVALID_ENUM, |c| {
        c.material(both, material_name::DIFFUSE, single);
    });
    rejects(error::INVALID_ENUM, |c| {
        c.light_model(light_model_name::AMBIENT, single);
    });
}

#[test]
fn values_outside_table_2_8_change_nothing() {
    let light = capability::LIGHT0;
    for (name, value) in [
        (light_name::SPOT_EXPONENT, 128.5),
        (light_name::SPOT_EXPONENT, -1.0),
        (light_name::SPOT_CUTOFF, 90.5),
        (light_name::SPOT_CUTOFF, 179.0),
        (light_name::SPOT_CUTOFF, f32::NAN),
        (light_name::CONSTANT_ATTENUATION, -0.5),
        (light_name::LINEAR_ATTENUATION, -0.5),
        (light_name::QUADRATIC_ATTENUATION, -0.5),
    ] {
        rejects(error::INVALID_VALUE, |c| {
            c.light(light, name, Values::Float(&[f(value)]));
        });
    }
    for value in [F_MINUS_ONE, f(129.0)] {
        rejects(error::INVALID_VALUE, |c| {
            let value = [value];
            let value = Values::Float(&value);
            c.material(face::FRONT_AND_BACK, material_name::SHININESS, value);
        });
    }
}

#[test]
fn lengths_match_the_commands() {
    type Command<'a> = &'a dyn Fn(&mut Context, Values);
    // One value short of the length is refused, the length itself is not.
    let ones = [F_ONE; 4];
    let accepted = |call: Command, count: usize| {
        let mut c = Context::initial();
        call(&mut c, Values::Float(&ones[..count]));
        c.get_error() == error::NO_ERROR
    };
    for name in 0..0x2000 {
        let calls: [(Option<usize>, Command); 3] = [
            (light_length(name), &|c, v| {
                c.light(capability::LIGHT0, name, v);
            }),
            (material_length(name), &|c, v| {
                c.material(face::FRONT_AND_BACK, name, v);
            }),
            (light_model_length(name), &|c, v| c.light_model(name, v)),
        ];
        for (length, call) in calls {
            match length {
                Some(n) => assert!(accepted(call, n) && !accepted(call, n - 1), "{name:#x}"),
                None => assert!(!accepted(call, 4), "{name:#x}"),
            }
        }
    }
}
