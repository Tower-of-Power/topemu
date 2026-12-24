// SPDX-License-Identifier: MPL-2.0
//! One valid and one invalid use of every setter, with the errors of the OpenGL ES 1.1.12
//! specification section each setter names.

use crate::consts::{TEXTURE0, blend, capability, face, fog, func, hint, hint_target};
use crate::consts::{error, logic_op, pixel_store, shade, stencil_op};
use crate::state::{Context, F, F_MINUS_ONE, F_ONE, F_ZERO};

/// An enumerant no command takes.
const BAD: u32 = 0xDEAD;
const TWO: F = 0x4000_0000;
const HALF: F = 0x3F00_0000;
const NAN: F = 0x7FC0_0000;

/// `call` must record nothing, and must change the state as `expected` does.
fn accepts(call: impl FnOnce(&mut Context), expected: impl FnOnce(&mut Context)) {
    let mut got = Context::initial();
    call(&mut got);
    let mut want = Context::initial();
    expected(&mut want);
    assert_eq!(got, want);
}

/// `call` must record `code` and change nothing else.
fn rejects(code: u32, call: impl FnOnce(&mut Context)) {
    let mut context = Context::initial();
    call(&mut context);
    assert_eq!(context.get_error(), code);
    assert_eq!(context, Context::initial());
}

#[test]
fn the_first_error_stays_until_it_is_read() {
    let mut context = Context::initial();
    assert_eq!(context.get_error(), error::NO_ERROR);
    context.depth_func(BAD);
    context.line_width(F_ZERO);
    assert_eq!(context.get_error(), error::INVALID_ENUM);
    assert_eq!(context.get_error(), error::NO_ERROR);
    context.line_width(F_ZERO);
    context.depth_func(func::ALWAYS);
    assert_eq!(context.get_error(), error::INVALID_VALUE);
    assert_eq!(context.fragment.depth_func, func::ALWAYS);
}

#[test]
fn every_capability_has_its_own_flag() {
    let names = [
        capability::POINT_SMOOTH,
        capability::POINT_SPRITE_OES,
        capability::LINE_SMOOTH,
        capability::CULL_FACE,
        capability::POLYGON_OFFSET_FILL,
        capability::LIGHTING,
        capability::COLOR_MATERIAL,
        capability::NORMALIZE,
        capability::RESCALE_NORMAL,
        capability::FOG,
        capability::SCISSOR_TEST,
        capability::ALPHA_TEST,
        capability::STENCIL_TEST,
        capability::DEPTH_TEST,
        capability::BLEND,
        capability::DITHER,
        capability::COLOR_LOGIC_OP,
        capability::MULTISAMPLE,
        capability::SAMPLE_ALPHA_TO_COVERAGE,
        capability::SAMPLE_ALPHA_TO_ONE,
        capability::SAMPLE_COVERAGE,
        capability::TEXTURE_2D,
        capability::CLIP_PLANE0,
        capability::LIGHT0,
        capability::LIGHT0 + 7,
    ];
    let mut context = Context::initial();
    for name in names {
        // Dithering and multisampling are the two that start set (tables 6.12, 6.17).
        let starts_set = name == capability::DITHER || name == capability::MULTISAMPLE;
        assert_eq!(context.is_enabled(name), starts_set, "{name:04x}");
        context.set_enabled(name, false);
    }
    for name in names {
        context.set_enabled(name, true);
        for other in names {
            assert_eq!(context.is_enabled(other), other == name, "{other:04x}");
        }
        context.set_enabled(name, false);
    }
    assert_eq!(context.get_error(), error::NO_ERROR);
}

#[test]
fn enables_reach_the_state_they_name() {
    accepts(
        |c| c.set_enabled(capability::DEPTH_TEST, true),
        |c| c.fragment.depth_test = true,
    );
    accepts(
        |c| c.set_enabled(capability::LIGHT0 + 3, true),
        |c| c.lighting.lights[3].enabled = true,
    );
    accepts(
        |c| {
            c.active_texture(TEXTURE0 + 1);
            c.set_enabled(capability::TEXTURE_2D, true);
        },
        |c| {
            c.misc.active_texture = TEXTURE0 + 1;
            c.units[1].enabled = true;
        },
    );
    // Past the last light, past the only clip plane, a vertex array, nonsense.
    for name in [
        capability::LIGHT0 + 8,
        capability::CLIP_PLANE0 + 1,
        0x8074,
        BAD,
    ] {
        rejects(error::INVALID_ENUM, |c| c.set_enabled(name, true));
        rejects(error::INVALID_ENUM, |c| assert!(!c.is_enabled(name)));
    }
}

#[test]
fn current_values_and_texture_selectors() {
    let v = [TWO, F_MINUS_ONE, HALF, F_ONE];
    accepts(|c| c.color(v), |c| c.current.color = v);
    accepts(
        |c| c.normal([TWO, HALF, F_ONE]),
        |c| c.current.normal = [TWO, HALF, F_ONE],
    );
    accepts(
        |c| c.multi_tex_coord(TEXTURE0 + 1, v),
        |c| c.current.tex_coord[1] = v,
    );
    accepts(
        |c| c.client_active_texture(TEXTURE0 + 1),
        |c| c.misc.client_active_texture = TEXTURE0 + 1,
    );
    for texture in [TEXTURE0 + 2, TEXTURE0 - 1, 0] {
        rejects(error::INVALID_ENUM, |c| c.multi_tex_coord(texture, v));
        rejects(error::INVALID_ENUM, |c| c.active_texture(texture));
        rejects(error::INVALID_ENUM, |c| c.client_active_texture(texture));
    }
}

#[test]
fn viewport_and_rasterisation() {
    accepts(
        |c| c.viewport(-5, 7, 0, 4096),
        |c| c.raster.viewport = [-5, 7, 0, 4096],
    );
    accepts(
        |c| c.viewport(1, 2, 4097, 100_000),
        |c| c.raster.viewport = [1, 2, 4096, 4096],
    );
    rejects(error::INVALID_VALUE, |c| c.viewport(0, 0, -1, 1));
    rejects(error::INVALID_VALUE, |c| c.viewport(0, 0, 1, -1));
    accepts(
        |c| c.depth_range(TWO, F_MINUS_ONE),
        |c| c.raster.depth_range = [F_ONE, F_ZERO],
    );
    accepts(
        |c| c.shade_model(shade::FLAT),
        |c| c.lighting.shade_model = shade::FLAT,
    );
    rejects(error::INVALID_ENUM, |c| c.shade_model(BAD));
    accepts(
        |c| c.front_face(face::CW),
        |c| c.raster.front_face = face::CW,
    );
    rejects(error::INVALID_ENUM, |c| c.front_face(face::FRONT));
    accepts(
        |c| c.cull_face(face::FRONT_AND_BACK),
        |c| c.raster.cull_face = face::FRONT_AND_BACK,
    );
    rejects(error::INVALID_ENUM, |c| c.cull_face(face::CCW));
    accepts(
        |c| c.polygon_offset(F_MINUS_ONE, TWO),
        |c| {
            c.raster.polygon_offset_factor = F_MINUS_ONE;
            c.raster.polygon_offset_units = TWO;
        },
    );
}

#[test]
fn point_and_line_sizes() {
    accepts(|c| c.point_size(TWO), |c| c.raster.point_size = TWO);
    accepts(|c| c.line_width(HALF), |c| c.raster.line_width = HALF);
    for bad in [F_ZERO, F_MINUS_ONE, NAN] {
        rejects(error::INVALID_VALUE, |c| c.point_size(bad));
        rejects(error::INVALID_VALUE, |c| c.line_width(bad));
    }
    accepts(|c| c.point_size_min(TWO), |c| c.raster.point_size_min = TWO);
    accepts(
        |c| c.point_size_max(F_ZERO),
        |c| c.raster.point_size_max = F_ZERO,
    );
    accepts(
        |c| c.point_fade_threshold(TWO),
        |c| c.raster.point_fade_threshold = TWO,
    );
    for bad in [F_MINUS_ONE, NAN] {
        rejects(error::INVALID_VALUE, |c| c.point_size_min(bad));
        rejects(error::INVALID_VALUE, |c| c.point_size_max(bad));
        rejects(error::INVALID_VALUE, |c| c.point_fade_threshold(bad));
    }
    accepts(
        |c| c.point_attenuation([HALF, F_MINUS_ONE, TWO]),
        |c| c.raster.point_attenuation = [HALF, F_MINUS_ONE, TWO],
    );
}

#[test]
fn fog() {
    accepts(|c| c.fog_mode(fog::LINEAR), |c| c.fog.mode = fog::LINEAR);
    rejects(error::INVALID_ENUM, |c| c.fog_mode(BAD));
    accepts(|c| c.fog_density(F_ZERO), |c| c.fog.density = F_ZERO);
    rejects(error::INVALID_VALUE, |c| c.fog_density(F_MINUS_ONE));
    accepts(|c| c.fog_start(F_MINUS_ONE), |c| c.fog.start = F_MINUS_ONE);
    accepts(|c| c.fog_end(TWO), |c| c.fog.end = TWO);
    accepts(
        |c| c.fog_color([TWO, F_MINUS_ONE, HALF, NAN]),
        |c| c.fog.color = [F_ONE, F_ZERO, HALF, F_ZERO],
    );
}

#[test]
fn fragment_tests() {
    accepts(
        |c| c.scissor(-1, 2, 0, 3),
        |c| c.fragment.scissor = [-1, 2, 0, 3],
    );
    rejects(error::INVALID_VALUE, |c| c.scissor(0, 0, -1, 0));
    rejects(error::INVALID_VALUE, |c| c.scissor(0, 0, 0, -1));
    accepts(
        |c| c.sample_coverage(TWO, true),
        |c| c.multisample.coverage_invert = true,
    );
    accepts(
        |c| c.alpha_func(func::GREATER, TWO),
        |c| {
            c.fragment.alpha_func = func::GREATER;
            c.fragment.alpha_ref = F_ONE;
        },
    );
    accepts(
        |c| c.stencil_func(func::NEVER, 99, 0xF0F0),
        |c| {
            c.fragment.stencil_func = func::NEVER;
            c.fragment.stencil_ref = 15;
            c.fragment.stencil_value_mask = 0xF0F0;
        },
    );
    accepts(
        |c| c.stencil_func(func::ALWAYS, -3, u32::MAX),
        |c| c.fragment.stencil_ref = 0,
    );
    accepts(
        |c| c.stencil_op(stencil_op::ZERO, stencil_op::INVERT, stencil_op::INCR),
        |c| {
            c.fragment.stencil_ops = [stencil_op::ZERO, stencil_op::INVERT, stencil_op::INCR];
        },
    );
    accepts(
        |c| c.depth_func(func::NEVER),
        |c| c.fragment.depth_func = func::NEVER,
    );
    for bad in [func::NEVER - 1, func::ALWAYS + 1] {
        rejects(error::INVALID_ENUM, |c| c.alpha_func(bad, F_ONE));
        rejects(error::INVALID_ENUM, |c| c.stencil_func(bad, 1, 1));
        rejects(error::INVALID_ENUM, |c| c.depth_func(bad));
    }
    let keep = stencil_op::KEEP;
    let zero = stencil_op::ZERO;
    rejects(error::INVALID_ENUM, |c| c.stencil_op(BAD, zero, zero));
    rejects(error::INVALID_ENUM, |c| c.stencil_op(zero, BAD, keep));
    rejects(error::INVALID_ENUM, |c| c.stencil_op(zero, zero, BAD));
}

#[test]
fn blending_and_logic_operations() {
    accepts(
        |c| c.blend_func(blend::DST_COLOR, blend::SRC_COLOR),
        |c| {
            c.fragment.blend_src = blend::DST_COLOR;
            c.fragment.blend_dst = blend::SRC_COLOR;
        },
    );
    // Factors allowed on one side only (section 4.1.7).
    for source in [blend::SRC_COLOR, blend::ONE_MINUS_SRC_COLOR, BAD] {
        rejects(error::INVALID_ENUM, |c| c.blend_func(source, blend::ONE));
    }
    for destination in [
        blend::DST_COLOR,
        blend::ONE_MINUS_DST_COLOR,
        blend::SRC_ALPHA_SATURATE,
        BAD,
    ] {
        rejects(error::INVALID_ENUM, |c| {
            c.blend_func(blend::ZERO, destination);
        });
    }
    accepts(
        |c| c.logic_op(logic_op::SET),
        |c| c.fragment.logic_op = logic_op::SET,
    );
    rejects(error::INVALID_ENUM, |c| c.logic_op(logic_op::CLEAR - 1));
    rejects(error::INVALID_ENUM, |c| c.logic_op(logic_op::SET + 1));
}

#[test]
fn write_masks_and_clear_values() {
    let mask = [true, false, true, false];
    accepts(|c| c.color_mask(mask), |c| c.fragment.color_mask = mask);
    accepts(|c| c.depth_mask(false), |c| c.fragment.depth_mask = false);
    accepts(
        |c| c.stencil_mask(0x5),
        |c| c.fragment.stencil_write_mask = 0x5,
    );
    accepts(
        |c| c.clear_color([F_MINUS_ONE, HALF, TWO, F_ONE]),
        |c| c.fragment.clear_color = [F_ZERO, HALF, F_ONE, F_ONE],
    );
    accepts(|c| c.clear_depth(HALF), |c| c.fragment.clear_depth = HALF);
    accepts(|c| c.clear_stencil(-2), |c| c.fragment.clear_stencil = 14);
}

#[test]
fn pixel_storage_and_hints() {
    accepts(
        |c| c.pixel_store(pixel_store::UNPACK_ALIGNMENT, 1),
        |c| c.misc.unpack_alignment = 1,
    );
    accepts(
        |c| c.pixel_store(pixel_store::PACK_ALIGNMENT, 8),
        |c| c.misc.pack_alignment = 8,
    );
    for value in [0, 3, 16, -4] {
        rejects(error::INVALID_VALUE, |c| {
            c.pixel_store(pixel_store::PACK_ALIGNMENT, value);
        });
    }
    rejects(error::INVALID_ENUM, |c| c.pixel_store(BAD, 3));
    let targets = [
        hint_target::PERSPECTIVE_CORRECTION_HINT,
        hint_target::POINT_SMOOTH_HINT,
        hint_target::LINE_SMOOTH_HINT,
        hint_target::FOG_HINT,
        hint_target::GENERATE_MIPMAP_HINT,
    ];
    for (slot, target) in targets.into_iter().enumerate() {
        accepts(
            |c| c.hint(target, hint::NICEST),
            |c| c.misc.hints[slot] = hint::NICEST,
        );
        rejects(error::INVALID_ENUM, |c| c.hint(target, BAD));
    }
    rejects(error::INVALID_ENUM, |c| c.hint(BAD, hint::NICEST));
}
