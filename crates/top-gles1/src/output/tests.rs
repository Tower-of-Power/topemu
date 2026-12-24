// SPDX-License-Identifier: MPL-2.0
use alloc::vec::Vec;

use super::*;
use crate::fixed;
use crate::framebuffer::{DEPTH_MAX, Pixel};
use crate::real::ratio;
use crate::state::{F_ONE, F_ZERO};

/// The eight functions with their results for an incoming value below, equal to and above
/// the reference.
const FUNCTIONS: [(u32, [bool; 3]); 8] = [
    (func::NEVER, [false, false, false]),
    (func::LESS, [true, false, false]),
    (func::EQUAL, [false, true, false]),
    (func::LEQUAL, [true, true, false]),
    (func::GREATER, [false, false, true]),
    (func::NOTEQUAL, [true, false, true]),
    (func::GEQUAL, [false, true, true]),
    (func::ALWAYS, [true, true, true]),
];

const WHITE: [F; 4] = [F_ONE; 4];

/// `n` 255ths.
fn part(n: i32) -> F {
    ratio(n, 255)
}

fn write(context: &Context, target: &mut Framebuffer, at: [i32; 2], depth: F, color: [F; 4]) {
    let color = color.map(fixed::unit);
    context
        .output()
        .write(target, at, fixed::depth(depth), color);
}

/// What one fragment leaves in a pixel that held `stored`.
fn written(context: &Context, stored: Pixel, depth: F, color: [F; 4]) -> Pixel {
    let mut target = Framebuffer::new(1, 1);
    *target.pixel_mut(0, 0).unwrap() = stored;
    write(&context, &mut target, [0, 0], depth, color);
    target.pixels()[0]
}

#[test]
fn plain_fragment() {
    let context = Context::initial();
    let stored = Pixel {
        color: 0,
        depth: 7,
        stencil: 3,
    };
    let result = written(&context, stored, F_ZERO, WHITE);
    let color = 0xFFFF;
    assert_eq!(result, Pixel { color, ..stored });
    // Outside the surface nothing happens.
    let mut target = Framebuffer::new(1, 1);
    write(&context, &mut target, [1, 0], F_ZERO, WHITE);
    write(&context, &mut target, [0, -1], F_ZERO, WHITE);
    assert_eq!(target.pixels(), [Pixel::default()]);
}

#[test]
fn alpha_functions() {
    let mut context = Context::initial();
    context.fragment.alpha_test = true;
    for (function, results) in FUNCTIONS {
        context.alpha_func(function, part(100));
        for (alpha, passes) in [99, 100, 101].into_iter().zip(results) {
            let color = [F_ONE, F_ONE, F_ONE, part(alpha)];
            let result = written(&context, Pixel::default(), F_ZERO, color);
            assert_eq!(result.color == 0xFFFF, passes, "{function:#x} {alpha}");
        }
    }
    // Both sides are rounded to 8 bits: 25502 / 65025 is 100.007 of 255.
    context.alpha_func(func::EQUAL, part(100));
    let color = [F_ONE, F_ONE, F_ONE, ratio(25502, 65025)];
    let result = written(&context, Pixel::default(), F_ZERO, color);
    assert_eq!(result.color, 0xFFFF);
}

#[test]
fn a_failed_alpha_test_changes_nothing() {
    let mut context = Context::initial();
    context.fragment.alpha_test = true;
    context.fragment.stencil_test = true;
    context.fragment.depth_test = true;
    context.alpha_func(func::NEVER, F_ZERO);
    context.depth_func(func::ALWAYS);
    context.stencil_op(stencil_op::INCR, stencil_op::INCR, stencil_op::INCR);
    let stored = Pixel {
        color: 0x1234,
        depth: 9,
        stencil: 2,
    };
    assert_eq!(written(&context, stored, F_ONE, WHITE), stored);
}

#[test]
fn stencil_functions() {
    let mut context = Context::initial();
    context.fragment.stencil_test = true;
    let stored = |stencil| Pixel {
        stencil,
        ..Pixel::default()
    };
    for (function, results) in FUNCTIONS {
        // The reference is the left side of the comparison.
        for (reference, passes) in [4, 5, 6].into_iter().zip(results) {
            context.stencil_func(function, reference, u32::MAX);
            let result = written(&context, stored(5), F_ZERO, WHITE);
            assert_eq!(result.color == 0xFFFF, passes, "{function:#x} {reference}");
        }
    }
    // The mask covers both sides.
    context.stencil_func(func::EQUAL, 0b1101, 0b0101);
    assert_eq!(
        written(&context, stored(0b0111), F_ZERO, WHITE).color,
        0xFFFF
    );
    assert_eq!(written(&context, stored(0b1001), F_ZERO, WHITE).color, 0);
}

#[test]
fn stencil_operations() {
    let mut context = Context::initial();
    context.fragment.stencil_test = true;
    for (operation, results) in [
        (stencil_op::KEEP, [0, 6, 15]),
        (stencil_op::ZERO, [0, 0, 0]),
        (stencil_op::REPLACE, [9, 9, 9]),
        (stencil_op::INCR, [1, 7, 15]),
        (stencil_op::DECR, [0, 5, 14]),
        (stencil_op::INVERT, [15, 9, 0]),
    ] {
        // The operation in each of its three places, with the tests that lead there.
        for (place, stencil, depth) in [
            (0, func::NEVER, func::ALWAYS),
            (1, func::ALWAYS, func::NEVER),
            (2, func::ALWAYS, func::ALWAYS),
        ] {
            let mut ops = [stencil_op::KEEP; 3];
            ops[place] = operation;
            context.stencil_op(ops[0], ops[1], ops[2]);
            context.stencil_func(stencil, 9, 0);
            context.depth_func(depth);
            context.fragment.depth_test = true;
            for (stencil, want) in [0, 6, 15].into_iter().zip(results) {
                let stored = Pixel {
                    stencil,
                    ..Pixel::default()
                };
                let result = written(&context, stored, F_ZERO, WHITE);
                assert_eq!(result.stencil, want, "{operation:#x} {place} {stencil}");
                assert_eq!(result.color == 0xFFFF, place == 2);
            }
        }
    }
    assert_eq!(context.get_error(), 0);
}

#[test]
fn stencil_without_depth_test_and_with_a_mask() {
    let mut context = Context::initial();
    context.fragment.stencil_test = true;
    context.depth_func(func::NEVER);
    context.stencil_func(func::ALWAYS, 0b1010, 0);
    context.stencil_op(stencil_op::ZERO, stencil_op::ZERO, stencil_op::REPLACE);
    context.stencil_mask(0b0110);
    let stored = Pixel {
        stencil: 0b0101,
        ..Pixel::default()
    };
    // Without a depth test it counts as passed.
    assert_eq!(written(&context, stored, F_ZERO, WHITE).stencil, 0b0011);
    context.fragment.stencil_test = false;
    assert_eq!(written(&context, stored, F_ZERO, WHITE).stencil, 0b0101);
}

#[test]
fn depth_functions() {
    let mut context = Context::initial();
    context.fragment.depth_test = true;
    for (function, results) in FUNCTIONS {
        context.depth_func(function);
        for (depth, passes) in [299_u16, 300, 301].into_iter().zip(results) {
            let stored = Pixel {
                depth: 300,
                ..Pixel::default()
            };
            let result = written(&context, stored, ratio(depth.into(), 65535), WHITE);
            let want = if passes {
                Pixel {
                    color: 0xFFFF,
                    depth,
                    stencil: 0,
                }
            } else {
                stored
            };
            assert_eq!(result, want, "{function:#x} {depth}");
        }
    }
}

#[test]
fn depth_is_written_only_by_the_test_and_the_mask() {
    let mut context = Context::initial();
    context.depth_func(func::ALWAYS);
    assert_eq!(written(&context, Pixel::default(), F_ONE, WHITE).depth, 0);
    context.fragment.depth_test = true;
    let result = written(&context, Pixel::default(), F_ONE, WHITE);
    assert_eq!(result.depth, 0xFFFF);
    context.depth_mask(false);
    let result = written(&context, Pixel::default(), F_ONE, WHITE);
    assert_eq!((result.depth, result.color), (0, 0xFFFF));
}

#[test]
fn color_mask_keeps_components() {
    let mut context = Context::initial();
    let stored = Pixel {
        color: 0x2945,
        ..Pixel::default()
    };
    for (mask, bits) in [
        ([true, false, false, false], 0xF800),
        ([false, true, false, true], 0x07E0),
        ([false, false, true, false], 0x001F),
    ] {
        context.color_mask(mask);
        let color = written(&context, stored, F_ZERO, WHITE).color;
        assert_eq!(color, stored.color | bits);
    }
}

#[test]
fn logic_operations() {
    let mut context = Context::initial();
    context.fragment.logic_op_enabled = true;
    // It turns blending off.
    context.fragment.blend = true;
    context.blend_func(crate::consts::blend::ZERO, crate::consts::blend::ZERO);
    // Source bits 1100 and stored bits 1010 in the green component show every pair.
    let source = [F_ZERO, ratio(0b1100, 63), F_ZERO, F_ONE];
    let stored = Pixel {
        color: 0b1010 << 5,
        ..Pixel::default()
    };
    // In the order of the names in `gl.h`, from `GL_CLEAR` to `GL_SET`.
    let results = [
        0b0000, 0b1000, 0b0100, 0b1100, 0b0010, 0b1010, 0b0110, 0b1110, 0b0001, 0b1001, 0b0101,
        0b1101, 0b0011, 0b1011, 0b0111, 0b1111,
    ];
    for (op, want) in (logic_op::CLEAR..).zip(results) {
        context.logic_op(op);
        let color = written(&context, stored, F_ZERO, source).color;
        assert_eq!(color >> 5 & 0xF, want, "{op:#x}");
        // Red and blue have zeros on both sides, and so do the upper bits of green.
        let rest = if want & 1 == 1 { 0xFE1F } else { 0 };
        assert_eq!(color & 0xFE1F, rest, "{op:#x}");
    }
}

/// Rule 28: each neighbour is taken as often as the fraction asks, and never another value.
#[test]
fn dithering_picks_a_neighbour() {
    for max in [31, 63] {
        for value in 0..=255 {
            let exact = value * max;
            let all = [(0, 0), (1, 0), (0, 1), (1, 1)].map(|(x, y)| dither(value, max, x, y));
            for result in all {
                let up = exact.div_ceil(255);
                assert!(result == up || result + 1 == up, "{value} {max}");
            }
            // Within an eighth of the exact value on average.
            let off = (all.iter().sum::<u32>() * 255).abs_diff(exact * 4);
            assert!(off * 2 <= 255, "{value} {max}");
        }
    }
}

/// An image in the format of the framebuffer goes through unchanged, dithered or not.
#[test]
fn five_six_five_is_kept() {
    let mut context = Context::initial();
    for dither in [true, false] {
        context.fragment.dither = dither;
        let mut target = Framebuffer::new(2, 2);
        for level in 0..64_u16 {
            let color = [level / 2, level, 31 - level / 2];
            let values = [0, 1, 2].map(|i| ratio(color[i].into(), COLOR_MAX[i] as i32));
            let packed = pack(color.map(u32::from));
            assert_eq!(unpack(packed), color.map(u32::from));
            for at in [[0, 0], [1, 0], [0, 1], [1, 1]] {
                let [red, green, blue] = values;
                write(&context, &mut target, at, F_ZERO, [red, green, blue, F_ONE]);
            }
            let colors: Vec<_> = target.pixels().iter().map(|p| p.color).collect();
            assert_eq!(colors, [packed; 4]);
        }
    }
}

#[test]
fn without_dithering_components_are_truncated() {
    let mut state = Context::initial().fragment;
    state.dither = false;
    assert_eq!(
        state.narrow([0x17, 0x17, 0xFF], 0, 0),
        2 << 11 | 5 << 5 | 31
    );
}

#[test]
fn fixed_point_conversion() {
    for (value, max, want) in [
        (F_ZERO, 255, 0),
        (F_ONE, 255, 255),
        (F_ONE, DEPTH_MAX, 0xFFFF),
        // Out of range and not a number.
        (0x4000_0000, 255, 255),
        (0xBF80_0000, 255, 0),
        (0x7FC0_0000, 255, 0),
        // 1/3 of 65535 is 21845 exactly.
        (ratio(1, 3), DEPTH_MAX, 21845),
    ] {
        assert_eq!(to_fixed(value, max), want);
    }
    for k in 0..=255 {
        assert_eq!(to_fixed(part(k), 255), u32::try_from(k).unwrap());
    }
}
