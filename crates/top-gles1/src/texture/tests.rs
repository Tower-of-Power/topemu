// SPDX-License-Identifier: MPL-2.0
//! Expected values are worked out by hand from tables 3.4, 3.6, 3.11 and 3.12.

use super::*;
use crate::objects::Objects;
use crate::objects::tests::objects;
use crate::state::F_ONE;

const ATC_RGB: u32 = 0x8C92;

struct Gl {
    context: Context,
    objects: Objects,
}

impl Gl {
    fn new() -> Self {
        Self {
            context: Context::initial(),
            objects: objects(),
        }
    }

    fn bind(&mut self, name: u32) {
        self.objects
            .edit_textures()
            .bind(&mut self.context, TEXTURE_2D, name);
    }

    /// `glTexImage2D` with matching formats.
    fn image(&mut self, pixels: &Pixels) -> u32 {
        self.objects
            .edit_textures()
            .image(&mut self.context, TEXTURE_2D, pixels.format, 0, pixels);
        self.error()
    }

    fn sub_image(&mut self, offset: [i32; 2], pixels: &Pixels) -> u32 {
        self.objects
            .edit_textures()
            .sub_image(&mut self.context, TEXTURE_2D, offset, pixels);
        self.error()
    }

    fn compressed(&mut self, image: &Compressed) -> u32 {
        self.objects
            .edit_textures()
            .compressed_image(&mut self.context, TEXTURE_2D, 0, image);
        self.error()
    }

    fn parameter(&mut self, name: u32, value: u32) -> u32 {
        let value = [i32::try_from(value).unwrap()];
        let values = Values::Fixed(&value);
        self.objects
            .edit_textures()
            .parameter(&mut self.context, TEXTURE_2D, name, values);
        self.error()
    }

    fn error(&mut self) -> u32 {
        self.objects.assert_stored();
        self.context.get_error()
    }

    /// The object bound to the active unit.
    fn texture(&self) -> &Texture {
        let name = self.context.units[active_unit(&self.context)].binding;
        self.objects.textures().get(name).unwrap()
    }

    fn texels(&self) -> &[Texel] {
        &self.texture().base().unwrap().texels
    }
}

fn pixels(format: u32, kind: u32, size: [i32; 2], data: &[u8]) -> Pixels<'_> {
    Pixels {
        level: 0,
        width: size[0],
        height: size[1],
        format,
        kind,
        data: Some(data),
    }
}

/// An RGBA image without data.
fn blank(level: i32, width: i32, height: i32) -> Pixels<'static> {
    Pixels {
        level,
        width,
        height,
        format: format::RGBA,
        kind: data_type::UNSIGNED_BYTE,
        data: None,
    }
}

#[test]
fn every_pair_of_format_and_type() {
    use data_type::{
        UNSIGNED_BYTE, UNSIGNED_SHORT_4_4_4_4, UNSIGNED_SHORT_5_5_5_1, UNSIGNED_SHORT_5_6_5,
    };
    use format::{ALPHA, LUMINANCE, LUMINANCE_ALPHA, RGB, RGBA};
    /// Format, type, one pixel, its texel and the widths.
    type Row = (u32, u32, &'static [u8], Texel, [u8; 4]);
    let valid: [Row; 8] = [
        (RGBA, UNSIGNED_BYTE, &[1, 2, 3, 4], [1, 2, 3, 4], OCTETS),
        (RGB, UNSIGNED_BYTE, &[1, 2, 3], [1, 2, 3, 255], OCTETS),
        (
            LUMINANCE_ALPHA,
            UNSIGNED_BYTE,
            &[7, 9],
            [7, 7, 7, 9],
            OCTETS,
        ),
        (LUMINANCE, UNSIGNED_BYTE, &[7], [7, 7, 7, 255], OCTETS),
        (ALPHA, UNSIGNED_BYTE, &[7], [0, 0, 0, 7], OCTETS),
        // 0x1234, low octet first.
        (
            RGBA,
            UNSIGNED_SHORT_4_4_4_4,
            &[0x34, 0x12],
            [1, 2, 3, 4],
            [4; 4],
        ),
        // 10001 000010 00011.
        (
            RGB,
            UNSIGNED_SHORT_5_6_5,
            &[0x43, 0x88],
            [17, 2, 3, 255],
            [5, 6, 5, 8],
        ),
        // 10001 00010 00011 1.
        (
            RGBA,
            UNSIGNED_SHORT_5_5_5_1,
            &[0x87, 0x88],
            [17, 2, 3, 1],
            [5, 5, 5, 1],
        ),
    ];
    for (format, kind, data, texel, bits) in valid {
        let mut gl = Gl::new();
        let length = gl.context.unpacked_length(format, kind, 1, 1);
        assert_eq!(length, Some(data.len()));
        let error = gl.image(&pixels(format, kind, [1, 1], data));
        assert_eq!(error, error::NO_ERROR, "{format:#x} {kind:#x}");
        let image = gl.texture().base().unwrap();
        assert_eq!((image.base, image.bits), (format, bits));
        assert_eq!(image.texels, [texel], "{format:#x} {kind:#x}");
    }
    // The other pairs of table 3.4 do not exist.
    for format in [RGBA, RGB, LUMINANCE_ALPHA, LUMINANCE, ALPHA] {
        for kind in [
            UNSIGNED_BYTE,
            UNSIGNED_SHORT_4_4_4_4,
            UNSIGNED_SHORT_5_5_5_1,
            UNSIGNED_SHORT_5_6_5,
        ] {
            if valid.iter().any(|v| (v.0, v.1) == (format, kind)) {
                continue;
            }
            let mut gl = Gl::new();
            let error = gl.image(&pixels(format, kind, [1, 1], &[0; 4]));
            assert_eq!(error, error::INVALID_OPERATION);
            assert_eq!(gl.context.unpacked_length(format, kind, 1, 1), None);
            assert!(gl.texture().base().is_none());
        }
    }
}

#[test]
fn rows_are_filled_up_to_the_alignment() {
    let (format, kind) = (format::RGB, data_type::UNSIGNED_BYTE);
    let data: Vec<u8> = (0..32).collect();
    // Two pixels are 6 octets.
    for (alignment, stride) in [(1, 6), (2, 6), (4, 8), (8, 8)] {
        let mut gl = Gl::new();
        gl.context.misc.unpack_alignment = alignment;
        let length = gl.context.unpacked_length(format, kind, 2, 2);
        assert_eq!(length, Some(usize::from(stride) + 6));
        gl.image(&pixels(format, kind, [2, 2], &data));
        let second = [stride, stride + 1, stride + 2, 255];
        assert_eq!(gl.texels()[..2], [[0, 1, 2, 255], [3, 4, 5, 255]]);
        assert_eq!(gl.texels()[2], second);
    }
}

#[test]
fn short_and_missing_data_read_as_zero() {
    let mut gl = Gl::new();
    let kind = data_type::UNSIGNED_BYTE;
    gl.image(&pixels(format::LUMINANCE, kind, [4, 1], &[5, 6]));
    let texels = [
        [5, 5, 5, 255],
        [6, 6, 6, 255],
        [0, 0, 0, 255],
        [0, 0, 0, 255],
    ];
    assert_eq!(gl.texels(), texels);
    gl.image(&blank(0, 2, 1));
    assert_eq!(gl.texels(), [[0; 4]; 2]);
}

#[test]
fn wrong_images_change_nothing() {
    let mut gl = Gl::new();
    assert_eq!(gl.image(&blank(0, 4, 4)), error::NO_ERROR);
    let before = gl.objects.textures().clone();
    let mut check = |target: u32, internal: u32, border: i32, pixels: &Pixels, code: u32| {
        gl.objects
            .edit_textures()
            .image(&mut gl.context, target, internal, border, pixels);
        assert_eq!(gl.context.get_error(), code, "{pixels:?}");
        assert_eq!(*gl.objects.textures(), before);
    };
    let good = blank(0, 4, 4);
    check(0x0DE0, format::RGBA, 0, &good, error::INVALID_ENUM);
    check(TEXTURE_2D, 4, 0, &good, error::INVALID_VALUE);
    check(TEXTURE_2D, format::RGBA, 1, &good, error::INVALID_VALUE);
    check(TEXTURE_2D, format::RGB, 0, &good, error::INVALID_OPERATION);
    for pixels in [
        blank(-1, 4, 4),
        blank(11, 1, 1),
        blank(0, 3, 4),
        blank(0, 4, 5),
        blank(0, -4, 4),
        blank(0, 2048, 1),
        // The level has room for 512 only.
        blank(1, 1024, 1),
    ] {
        check(TEXTURE_2D, format::RGBA, 0, &pixels, error::INVALID_VALUE);
    }
    let kind = Pixels {
        kind: data_type::FLOAT,
        ..good
    };
    check(TEXTURE_2D, format::RGBA, 0, &kind, error::INVALID_ENUM);
}

#[test]
fn the_largest_sizes() {
    let mut gl = Gl::new();
    assert_eq!(gl.image(&blank(0, 1024, 1024)), error::NO_ERROR);
    assert_eq!(gl.image(&blank(10, 1, 1)), error::NO_ERROR);
    // Without a side there is no image left.
    assert_eq!(gl.image(&blank(0, 0, 4)), error::NO_ERROR);
    assert!(gl.texture().base().is_none());
    assert!(!gl.texture().is_usable());
}

#[test]
fn sub_images() {
    let mut gl = Gl::new();
    gl.context.misc.unpack_alignment = 1;
    let kind = data_type::UNSIGNED_BYTE;
    let count: Vec<u8> = (1..=16).collect();
    gl.image(&pixels(format::ALPHA, kind, [4, 4], &count));
    let patch = pixels(format::ALPHA, kind, [2, 2], &[101, 102, 103, 104]);
    assert_eq!(gl.sub_image([1, 2], &patch), error::NO_ERROR);
    let alphas: Vec<u8> = gl.texels().iter().map(|texel| texel[3]).collect();
    let want = [1, 2, 3, 4, 5, 6, 7, 8, 9, 101, 102, 12, 13, 103, 104, 16];
    assert_eq!(alphas, want);

    let before = gl.objects.textures().clone();
    for offset in [[-1, 0], [0, -1], [3, 0], [0, 3]] {
        assert_eq!(gl.sub_image(offset, &patch), error::INVALID_VALUE);
    }
    let negative = pixels(format::ALPHA, kind, [-1, 1], &[]);
    assert_eq!(gl.sub_image([1, 1], &negative), error::INVALID_VALUE);
    let other = pixels(format::LUMINANCE, kind, [1, 1], &[1]);
    assert_eq!(gl.sub_image([0, 0], &other), error::INVALID_OPERATION);
    // A level that has no image.
    let level = Pixels { level: 1, ..patch };
    assert_eq!(gl.sub_image([0, 0], &level), error::INVALID_OPERATION);
    let level = Pixels { level: 11, ..patch };
    assert_eq!(gl.sub_image([0, 0], &level), error::INVALID_VALUE);
    let empty = pixels(format::ALPHA, kind, [0, 2], &[]);
    assert_eq!(gl.sub_image([4, 0], &empty), error::NO_ERROR);
    assert_eq!(*gl.objects.textures(), before);
}

#[test]
fn a_sub_image_takes_the_resolution_of_its_image() {
    let mut gl = Gl::new();
    let kind = data_type::UNSIGNED_SHORT_5_6_5;
    gl.image(&pixels(format::RGB, kind, [1, 1], &[0, 0]));
    let kind = data_type::UNSIGNED_BYTE;
    // 128 · 31 / 255 = 15.56, 130 · 63 / 255 = 32.1, 4 · 31 / 255 = 0.49.
    let patch = pixels(format::RGB, kind, [1, 1], &[128, 130, 4]);
    assert_eq!(gl.sub_image([0, 0], &patch), error::NO_ERROR);
    assert_eq!(gl.texels(), [[16, 32, 0, 255]]);
    // The ends stay the ends in both directions.
    for (from, to) in [(8, 5), (5, 8), (8, 1), (1, 8), (6, 4)] {
        let full = |bits: u8| u8::MAX >> (8 - bits);
        assert_eq!(resize(0, from, to), 0);
        assert_eq!(resize(full(from), from, to), full(to));
    }
}

#[test]
fn paletted_images() {
    let mut gl = Gl::new();
    // Entry n of 16 is (n, 0, 2n); then 4 × 2, 2 × 1 and 1 × 1 texels, upper half first.
    let mut data: Vec<u8> = (0..16).flat_map(|n| [n, 0, 2 * n]).collect();
    data.extend([0x12, 0x34, 0x56, 0x78, 0x9A, 0xB0]);
    let image = Compressed {
        level: -2,
        width: 4,
        height: 2,
        format: palette::PALETTE4_RGB8,
        data: &data,
    };
    assert_eq!(gl.compressed(&image), error::NO_ERROR);
    let reds = |level: usize| -> Vec<u8> {
        let image = gl.texture().levels[level].as_ref().unwrap();
        assert!(image.texels.iter().all(|t| *t == [t[0], 0, 2 * t[0], 255]));
        image.texels.iter().map(|t| t[0]).collect()
    };
    assert_eq!(reds(0), [1, 2, 3, 4, 5, 6, 7, 8]);
    assert_eq!(reds(1), [9, 10]);
    assert_eq!(reds(2), [11]);
    assert_eq!(gl.texture().base().unwrap().base, format::RGB);
    assert!(gl.texture().is_complete());

    // Too long, too short, too deep, and a positive level.
    let before = gl.objects.textures().clone();
    for wrong in [
        Compressed { level: -1, ..image },
        Compressed {
            data: &data[..53],
            ..image
        },
        Compressed { level: -3, ..image },
        Compressed { level: 1, ..image },
        Compressed {
            level: i32::MIN,
            ..image
        },
        Compressed { width: 3, ..image },
    ] {
        assert_eq!(gl.compressed(&wrong), error::INVALID_VALUE);
    }
    // No part of it can be replaced.
    gl.objects
        .edit_textures()
        .compressed_sub_image(&mut gl.context, TEXTURE_2D, [0, 0], &image);
    assert_eq!(gl.context.get_error(), error::INVALID_OPERATION);
    assert_eq!(*gl.objects.textures(), before);
}

#[test]
fn palette_formats() {
    // The first two octets of the entries give the texel; the index is 0 everywhere.
    for (offset, entry, texel, bits, base) in [
        (0, 3, [0x43, 0x88, 1, 255], OCTETS, format::RGB),
        (1, 4, [0x43, 0x88, 1, 1], OCTETS, format::RGBA),
        (2, 2, [17, 2, 3, 255], [5, 6, 5, 8], format::RGB),
        (3, 2, [8, 8, 4, 3], [4; 4], format::RGBA),
        (4, 2, [17, 1, 1, 1], [5, 5, 5, 1], format::RGBA),
    ] {
        for (first, entries, indices) in [
            (palette::PALETTE4_RGB8, 16, 2),
            (palette::PALETTE8_RGB8, 256, 4),
        ] {
            let mut data = vec![1; entry * entries];
            data[..2].copy_from_slice(&[0x43, 0x88]);
            data.extend(vec![0; indices]);
            let mut gl = Gl::new();
            let error = gl.compressed(&Compressed {
                level: 0,
                width: 2,
                height: 2,
                format: first + offset,
                data: &data,
            });
            assert_eq!(error, error::NO_ERROR, "{:#x}", first + offset);
            let image = gl.texture().base().unwrap();
            assert_eq!(image.texels, [texel; 4], "{:#x}", first + offset);
            assert_eq!((image.bits, image.base), (bits, base));
        }
    }
}

/// A block of one colour, 5:5:5: every index is 0, which is the first colour.
fn solid(color: u16) -> [u8; 8] {
    let [low, high] = color.to_le_bytes();
    [low, high, 0, 0, 0, 0, 0, 0]
}

#[test]
fn block_images() {
    let mut gl = Gl::new();
    // 8 × 8: the four blocks run along the rows. Red, green, blue and black.
    let data = [0x7C00, 0x03E0, 0x001F, 0].map(solid).concat();
    let image = Compressed {
        level: 0,
        width: 8,
        height: 8,
        format: ATC_RGB,
        data: &data,
    };
    assert_eq!(gl.compressed(&image), error::NO_ERROR);
    let at = |x: usize, y: usize| gl.texels()[y * 8 + x];
    assert_eq!(at(3, 3), [255, 0, 0, 255]);
    assert_eq!(at(4, 0), [0, 255, 0, 255]);
    assert_eq!(at(0, 4), [0, 0, 255, 255]);
    assert_eq!(at(7, 7), [0, 0, 0, 255]);

    // A level smaller than a block still takes one.
    let data = solid(0x7FFF);
    let small = Compressed {
        level: 2,
        width: 2,
        height: 1,
        format: ATC_RGB,
        data: &data,
    };
    assert_eq!(gl.compressed(&small), error::NO_ERROR);
    let level = gl.texture().levels[2].as_ref().unwrap();
    assert_eq!(level.texels, [[255; 4]; 2]);

    for data in [&data[..7], &[0; 16]] {
        let wrong = Compressed { data, ..small };
        assert_eq!(gl.compressed(&wrong), error::INVALID_VALUE);
    }
    let unknown = Compressed {
        format: format::RGB,
        ..small
    };
    assert_eq!(gl.compressed(&unknown), error::INVALID_ENUM);
}

#[test]
fn block_images_are_replaced_whole() {
    let mut gl = Gl::new();
    let [old, new] = [solid(0), solid(0x7FFF)];
    let image = |data, width| Compressed {
        level: 0,
        width,
        height: 4,
        format: ATC_RGB,
        data,
    };
    gl.compressed(&image(&old, 4));
    let mut replace = |offset, image: &Compressed| {
        gl.objects
            .edit_textures()
            .compressed_sub_image(&mut gl.context, TEXTURE_2D, offset, image);
        (
            gl.context.get_error(),
            gl.objects.textures().get(0).unwrap().base().unwrap().texels[0],
        )
    };
    let refused = (error::INVALID_OPERATION, [0, 0, 0, 255]);
    assert_eq!(replace([4, 0], &image(&new, 4)), refused);
    assert_eq!(replace([0, 0], &image(&new, 2)), refused);
    let done = (error::NO_ERROR, [255; 4]);
    assert_eq!(replace([0, 0], &image(&new, 4)), done);
    // Nor can plain pixels go into it.
    let plain = pixels(format::RGB, data_type::UNSIGNED_BYTE, [1, 1], &[0; 3]);
    assert_eq!(gl.sub_image([0, 0], &plain), error::INVALID_OPERATION);
}

#[test]
fn completeness() {
    let mut gl = Gl::new();
    assert!(!gl.texture().is_usable());
    gl.image(&blank(0, 4, 2));
    // The first filter wants mipmaps, and there are none.
    assert!(!gl.texture().is_usable());
    gl.parameter(tex_param_name::MIN_FILTER, tex_param::LINEAR);
    assert!(gl.texture().is_usable());
    gl.parameter(
        tex_param_name::MIN_FILTER,
        tex_param::NEAREST_MIPMAP_NEAREST,
    );
    gl.image(&blank(1, 2, 1));
    assert!(!gl.texture().is_usable());
    gl.image(&blank(2, 1, 1));
    assert_eq!(gl.texture().last_level(), 2);
    assert!(gl.texture().is_usable());
    // A wrong size, then another format, in the last level.
    gl.image(&blank(2, 2, 1));
    assert!(!gl.texture().is_complete());
    let rgb = Pixels {
        format: format::RGB,
        ..blank(2, 1, 1)
    };
    gl.image(&rgb);
    assert!(!gl.texture().is_complete());
}

#[test]
fn parameters() {
    use tex_param::*;
    let mut gl = Gl::new();
    let mipmaps = [
        NEAREST_MIPMAP_NEAREST,
        LINEAR_MIPMAP_NEAREST,
        NEAREST_MIPMAP_LINEAR,
        LINEAR_MIPMAP_LINEAR,
    ];
    let every = [NEAREST, LINEAR, REPEAT, CLAMP_TO_EDGE];
    for (name, valid) in [
        (tex_param_name::MIN_FILTER, [NEAREST, LINEAR]),
        (tex_param_name::MAG_FILTER, [NEAREST, LINEAR]),
        (tex_param_name::WRAP_S, [REPEAT, CLAMP_TO_EDGE]),
        (tex_param_name::WRAP_T, [REPEAT, CLAMP_TO_EDGE]),
    ] {
        for value in every.into_iter().chain(mipmaps) {
            let min = name == tex_param_name::MIN_FILTER;
            let ok = valid.contains(&value) || (min && mipmaps.contains(&value));
            let want = if ok {
                error::NO_ERROR
            } else {
                error::INVALID_ENUM
            };
            assert_eq!(gl.parameter(name, value), want, "{name:#x} {value:#x}");
        }
    }
    // The last valid value of each, in its own place.
    let want = TextureParams {
        min_filter: LINEAR_MIPMAP_LINEAR,
        mag_filter: LINEAR,
        wrap_s: CLAMP_TO_EDGE,
        wrap_t: CLAMP_TO_EDGE,
        generate_mipmap: false,
        crop: [0; 4],
    };
    assert_eq!(gl.texture().params, want);
    // GL_GENERATE_MIPMAP, which this console does not have.
    assert_eq!(gl.parameter(0x8191, 1), error::INVALID_ENUM);
    gl.objects.edit_textures().parameter(
        &mut gl.context,
        TEXTURE_2D,
        tex_param_name::WRAP_S,
        Values::Float(&[F_ONE]),
    );
    assert_eq!(gl.context.get_error(), error::INVALID_ENUM);
    assert_eq!(gl.texture().params, want);
}

#[test]
fn objects_and_units() {
    let mut gl = Gl::new();
    let mut names = [0; 2];
    gl.objects
        .edit_textures()
        .generate(&mut gl.context, &mut names);
    assert_eq!(names, [1, 2]);
    // A name becomes an object when it is bound.
    assert!(!gl.objects.textures().is_texture(1));
    gl.bind(1);
    assert!(gl.objects.textures().is_texture(1) && !gl.objects.textures().is_texture(0));
    gl.image(&blank(0, 8, 8));
    gl.context.active_texture(TEXTURE0 + 1);
    // Zero is an object too, and another one.
    assert!(gl.texture().base().is_none());
    gl.bind(1);
    assert_eq!(gl.texture().base().unwrap().width, 8);
    gl.bind(9);
    assert_eq!(gl.context.units[0].binding, 1);
    assert_eq!(gl.context.units[1].binding, 9);
    gl.bind(1);

    gl.objects
        .edit_textures()
        .delete(&mut gl.context, &[0, 1, 77]);
    assert_eq!(gl.context.units.each_ref().map(|unit| unit.binding), [0, 0]);
    assert!(!gl.objects.textures().is_texture(1));
    assert!(gl.texture().base().is_none());
    gl.objects
        .edit_textures()
        .generate(&mut gl.context, &mut names);
    assert_eq!(names, [1, 3]);
    assert_eq!(gl.error(), error::NO_ERROR);

    gl.objects.edit_textures().bind(&mut gl.context, 0x806F, 9);
    assert_eq!(gl.error(), error::INVALID_ENUM);
    assert_eq!(gl.context.units[1].binding, 0);
}

#[test]
fn images_share_the_memory_of_the_driver() {
    let mut gl = Gl::new();
    // The memory of the tests has room for 64 images of this size.
    let big = blank(0, 256, 64);
    for name in 0..64 {
        gl.bind(name);
        assert_eq!(gl.image(&big), error::NO_ERROR, "{name}");
    }
    gl.bind(64);
    assert_eq!(gl.image(&blank(0, 1, 1)), error::OUT_OF_MEMORY);
    assert!(gl.texture().base().is_none());
    // An image that takes the place of another needs no more room, and one that does not fit
    // leaves the other as it was.
    gl.bind(0);
    assert_eq!(gl.image(&big), error::NO_ERROR);
    let filled = [7; 16];
    let small = pixels(format::RGBA, data_type::UNSIGNED_BYTE, [2, 2], &filled);
    assert_eq!(gl.image(&small), error::NO_ERROR);
    assert_eq!(gl.image(&blank(0, 256, 128)), error::OUT_OF_MEMORY);
    assert_eq!(gl.texels(), [[7; 4]; 4]);
    gl.bind(64);
    assert_eq!(gl.image(&big), error::OUT_OF_MEMORY);
    assert_eq!(gl.image(&blank(0, 128, 64)), error::NO_ERROR);
}
