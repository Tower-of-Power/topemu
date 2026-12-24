// SPDX-License-Identifier: MPL-2.0
//! Unit tests: the bit patterns the state tables use, and the rules this crate states.

use crate::client::Client;
use crate::egl;
use crate::limits;
use crate::state::{self, Context, IDENTITY, Light};

#[test]
fn scalar_constants_are_the_nearest_singles() {
    for (bits, value) in [
        (state::F_ZERO, 0.0_f32),
        (state::F_ONE, 1.0),
        (state::F_MINUS_ONE, -1.0),
        (state::F_0_2, 0.2),
        (state::F_0_8, 0.8),
        (state::F_180, 180.0),
    ] {
        assert_eq!(bits, value.to_bits());
    }
}

#[test]
fn identity_has_ones_on_the_diagonal_only() {
    for (i, &entry) in IDENTITY.iter().enumerate() {
        let expected = if i % 5 == 0 {
            state::F_ONE
        } else {
            state::F_ZERO
        };
        assert_eq!(entry, expected, "entry {i}");
    }
}

// Table 2.8 and table 6.10: light 0 differs from the others.
#[test]
fn only_light_zero_is_white() {
    let context = Context::initial();
    assert_eq!(context.lighting.lights[0].diffuse, [state::F_ONE; 4]);
    assert_eq!(context.lighting.lights[0].specular, [state::F_ONE; 4]);
    for light in &context.lighting.lights[1..] {
        assert_eq!(*light, Light::initial(1));
        assert_eq!(light.diffuse[..3], [state::F_ZERO; 3]);
    }
}

// Tables 6.12, 6.16 and 6.17: the enables that start set are the exceptions.
#[test]
fn initial_enables() {
    let context = Context::initial();
    assert!(context.fragment.dither);
    assert!(context.multisample.enabled);
    assert!(context.fragment.depth_mask);
    assert!(!context.fragment.depth_test);
    assert!(!context.raster.cull_enabled);
    assert!(!context.lighting.enabled);
}

#[test]
fn array_sizes_follow_the_tables() {
    let client = Client::initial();
    assert_eq!(client.vertex.size, 4);
    assert_eq!(client.normal.size, 3);
    assert_eq!(client.color.size, 4);
    assert_eq!(client.point_size.size, 1);
    assert!(client.tex_coord.iter().all(|a| a.size == 4 && !a.enabled));
}

#[test]
fn stencil_mask_covers_the_stencil_bits() {
    assert_eq!(limits::STENCIL_MASK, 0xF);
}

#[test]
fn one_context_at_a_time() {
    let mut egl = egl::State::initial();
    assert!(!egl.may_create_context());
    egl.initialized = true;
    assert!(egl.may_create_context());
    egl.context_exists = true;
    assert!(!egl.may_create_context());
}
