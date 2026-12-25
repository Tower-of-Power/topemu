// SPDX-License-Identifier: MPL-2.0
use super::*;
use crate::state::{F_ONE, F_ZERO};

const HALF: u32 = 0x3F00_0000;

/// The places whose pixels are not all zeros.
fn drawn(framebuffer: &Framebuffer) -> Vec<[usize; 2]> {
    let width = usize::try_from(framebuffer.size()[0]).unwrap();
    let pixels = framebuffer.pixels().iter().enumerate();
    pixels
        .filter(|(_, pixel)| **pixel != Pixel::default())
        .map(|(i, _)| [i % width, i / width])
        .collect()
}

#[test]
fn places_outside_have_no_pixel() {
    let mut buffers = Framebuffer::new(3, 2);
    assert_eq!(buffers.pixels().len(), 6);
    for (x, y) in [(-1, 0), (0, -1), (3, 0), (0, 2), (i32::MAX, i32::MAX)] {
        assert_eq!(buffers.pixel_mut(x, y), None);
    }
    buffers.pixel_mut(2, 1).unwrap().color = 1;
    assert_eq!(drawn(&buffers), [[2, 1]]);
}

#[test]
fn scissor_limits_the_bounds() {
    let mut context = Context::initial();
    let buffers = Framebuffer::new(8, 6);
    context.scissor(1, 2, 3, 4);
    let all = Bounds { x: 0..8, y: 0..6 };
    assert_eq!(context.bounds(&buffers), all);
    context.fragment.scissor_enabled = true;
    for (rectangle, x, y) in [
        ([1, 2, 3, 4], 1..4, 2..6),
        ([-2, -3, 5, 4], 0..3, 0..1),
        ([6, 5, i32::MAX, i32::MAX], 6..8, 5..6),
    ] {
        let [left, bottom, width, height] = rectangle;
        context.scissor(left, bottom, width, height);
        assert_eq!(context.bounds(&buffers), Bounds { x, y });
    }
    for [left, bottom, width, height] in [[0, 0, 0, 6], [9, 0, 2, 6], [-4, 0, 3, 6]] {
        context.scissor(left, bottom, width, height);
        assert!(context.bounds(&buffers).x.is_empty());
    }
}

#[test]
fn clear_writes_the_named_buffers() {
    let mut context = Context::initial();
    context.clear_color([F_ONE, F_ZERO, F_ONE, F_ZERO]);
    context.clear_depth(HALF);
    context.clear_stencil(0x15);
    // 0.5 · 65535 lies halfway between two values and goes to the even one.
    let full = Pixel {
        color: 0xF81F,
        depth: 0x8000,
        stencil: 5,
    };
    for buffers in 0..8 {
        let bits = [clear_bit::COLOR, clear_bit::DEPTH, clear_bit::STENCIL];
        let on = [0, 1, 2].map(|i| buffers >> i & 1 == 1);
        let mask = (0..3).filter(|&i| on[i]).map(|i| bits[i]).sum();
        let mut target = Framebuffer::new(2, 2);
        context.clear(&mut target, mask);
        let want = Pixel {
            color: if on[0] { full.color } else { 0 },
            depth: if on[1] { full.depth } else { 0 },
            stencil: if on[2] { full.stencil } else { 0 },
        };
        assert_eq!(target.pixels(), [want; 4]);
    }
    assert_eq!(context.get_error(), error::NO_ERROR);
}

#[test]
fn clear_with_an_unknown_bit_is_an_error() {
    let mut context = Context::initial();
    context.clear_color([F_ONE; 4]);
    let mut target = Framebuffer::new(2, 2);
    context.clear(&mut target, clear_bit::COLOR | 1);
    assert_eq!(context.get_error(), error::INVALID_VALUE);
    assert!(drawn(&target).is_empty());
}

#[test]
fn clear_obeys_scissor_and_masks() {
    let mut context = Context::initial();
    let all = clear_bit::COLOR | clear_bit::DEPTH | clear_bit::STENCIL;
    context.clear_color([F_ONE; 4]);
    context.clear_stencil(0xF);
    context.fragment.scissor_enabled = true;
    context.scissor(1, 0, 1, 2);
    let mut target = Framebuffer::new(3, 3);
    context.clear(&mut target, all);
    assert_eq!(drawn(&target), [[1, 0], [1, 1]]);

    context.fragment.scissor_enabled = false;
    context.color_mask([false, true, false, true]);
    context.depth_mask(false);
    context.stencil_mask(0x36);
    let mut target = Framebuffer::new(1, 1);
    context.clear(&mut target, all);
    let want = Pixel {
        color: 0x07E0,
        depth: 0,
        stencil: 6,
    };
    assert_eq!(target.pixels(), [want]);
}

/// The tests that a fragment passes do not hold a clear back.
#[test]
fn clear_skips_the_fragment_tests() {
    let mut context = Context::initial();
    context.clear_color([F_ONE; 4]);
    context.alpha_func(crate::consts::func::NEVER, F_ONE);
    context.stencil_func(crate::consts::func::NEVER, 0, 0);
    context.depth_func(crate::consts::func::NEVER);
    context.fragment.alpha_test = true;
    context.fragment.stencil_test = true;
    context.fragment.depth_test = true;
    let mut target = Framebuffer::new(1, 1);
    context.clear(&mut target, clear_bit::COLOR);
    assert_eq!(target.pixels()[0].color, 0xFFFF);
}

#[test]
fn clear_dithers() {
    let mut context = Context::initial();
    // 4 of 255 is 0.486 of 31.
    context.clear_color([crate::real::ratio(4, 255), F_ZERO, F_ZERO, F_ZERO]);
    let mut target = Framebuffer::new(2, 2);
    context.clear(&mut target, clear_bit::COLOR);
    let reds: Vec<_> = target.pixels().iter().map(|p| p.color >> 11).collect();
    assert_eq!(reds, [0, 1, 1, 0]);
    context.fragment.dither = false;
    context.clear(&mut target, clear_bit::COLOR);
    assert!(drawn(&target).is_empty());
}
