// SPDX-License-Identifier: MPL-2.0
use super::*;
use crate::consts::data_type;
use crate::objects::Objects;
use crate::objects::tests::objects;
use crate::texture::{Pixels, TEXTURE_2D};

const RED: u16 = 0xF800;
const MIXED: u16 = (10 << 11) + (20 << 5) + 30;

struct Gl {
    context: Context,
    objects: Objects,
    surface: Framebuffer,
}

impl Gl {
    /// A surface of 4 × 4 pixels with two that are not black.
    fn new() -> Self {
        let mut surface = Framebuffer::new(4, 4);
        surface.pixel_mut(1, 2).unwrap().color = RED;
        surface.pixel_mut(3, 3).unwrap().color = MIXED;
        Self {
            context: Context::initial(),
            objects: objects(),
            surface,
        }
    }

    fn copy(&mut self, internal: u32, region: Region) -> u32 {
        self.objects.edit_textures().copy_image(
            &mut self.context,
            &self.surface,
            TEXTURE_2D,
            internal,
            0,
            &region,
        );
        self.objects.assert_stored();
        self.context.get_error()
    }

    fn copy_sub(&mut self, offset: [i32; 2], region: Region) -> u32 {
        self.objects.edit_textures().copy_sub_image(
            &mut self.context,
            &self.surface,
            TEXTURE_2D,
            offset,
            &region,
        );
        self.objects.assert_stored();
        self.context.get_error()
    }

    fn image(&self) -> &Image {
        self.objects.textures().get(0).unwrap().base().unwrap()
    }
}

fn region(x: i32, y: i32, width: i32, height: i32) -> Region {
    Region {
        level: 0,
        x,
        y,
        width,
        height,
    }
}

#[test]
fn an_image_keeps_the_bits_of_the_framebuffer() {
    let mut gl = Gl::new();
    // The right half of it is outside the surface.
    assert_eq!(gl.copy(format::RGB, region(3, 2, 2, 2)), 0);
    let image = gl.image();
    assert_eq!((image.width, image.height), (2, 2));
    assert_eq!((image.base, image.bits), (format::RGB, [5, 6, 5, 8]));
    let black = [0, 0, 0, 255];
    assert_eq!(image.texels, [black, black, [10, 20, 30, 255], black]);
}

#[test]
fn luminance_is_red() {
    let mut gl = Gl::new();
    assert_eq!(gl.copy(format::LUMINANCE, region(3, 3, 1, 1)), 0);
    assert_eq!(gl.image().texels, [[10, 10, 10, 255]]);
    assert_eq!(gl.image().bits, [5, 5, 5, 8]);
}

// Table 3.9 and the constraints of `glTexImage2D`.
#[test]
fn errors_of_the_whole_image() {
    let mut gl = Gl::new();
    let area = region(0, 0, 2, 2);
    for internal in [format::ALPHA, format::RGBA, format::LUMINANCE_ALPHA] {
        assert_eq!(gl.copy(internal, area), error::INVALID_OPERATION);
    }
    assert_eq!(gl.copy(0, area), error::INVALID_VALUE);
    assert_eq!(
        gl.copy(format::RGB, region(0, 0, 3, 2)),
        error::INVALID_VALUE
    );
    assert_eq!(
        gl.copy(format::RGB, Region { level: -1, ..area }),
        error::INVALID_VALUE
    );
    assert!(gl.objects.textures().get(0).unwrap().base().is_none());
}

#[test]
fn a_part_is_replaced_at_the_resolution_of_the_image() {
    let mut gl = Gl::new();
    let area = region(1, 2, 1, 1);
    assert_eq!(gl.copy_sub([0, 0], area), error::INVALID_OPERATION);
    let pixels = Pixels {
        level: 0,
        width: 2,
        height: 2,
        format: format::RGB,
        kind: data_type::UNSIGNED_BYTE,
        data: None,
    };
    let (context, objects) = (&mut gl.context, &mut gl.objects);
    objects
        .edit_textures()
        .image(context, TEXTURE_2D, format::RGB, 0, &pixels);
    assert_eq!(gl.copy_sub([1, 0], area), 0);
    assert_eq!(gl.copy_sub([0, 1], region(3, 3, 1, 1)), 0);
    let texels = &gl.image().texels;
    assert_eq!(texels[1], [255, 0, 0, 255]);
    // 10 of 31, 20 of 63 and 30 of 31.
    assert_eq!(texels[2], [82, 81, 247, 255]);
    assert_eq!(texels[3], [0, 0, 0, 255]);
    assert_eq!(gl.copy_sub([2, 0], area), error::INVALID_VALUE);
    assert_eq!(gl.copy_sub([-1, 0], area), error::INVALID_VALUE);
}

#[test]
fn a_part_needs_a_format_without_alpha() {
    let mut gl = Gl::new();
    let pixels = Pixels {
        level: 0,
        width: 1,
        height: 1,
        format: format::RGBA,
        kind: data_type::UNSIGNED_BYTE,
        data: None,
    };
    let (context, objects) = (&mut gl.context, &mut gl.objects);
    objects
        .edit_textures()
        .image(context, TEXTURE_2D, format::RGBA, 0, &pixels);
    assert_eq!(
        gl.copy_sub([0, 0], region(0, 0, 1, 1)),
        error::INVALID_OPERATION
    );
}
