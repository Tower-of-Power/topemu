// SPDX-License-Identifier: MPL-2.0
use alloc::vec;
use alloc::vec::Vec;

use super::*;
use crate::client::Client;
use crate::consts::{buffer as buffer_const, data_type, error, format, palette, tex_param_name};
use crate::framebuffer::{Pixel, claim};
use crate::heap::{RECORD, Record, SLOTS};
use crate::limits::GRAPHICS_BYTES;
use crate::parameter::Values;
use crate::state::Context;
use crate::texture::{Compressed, Pixels, TEXTURE_2D};

const PATH: [u8; 4] = [2, 0, 0, 0];
/// The memory of the tests: less than the machine's, but with room for its largest image and more.
pub(crate) const CAPACITY: usize = 5 << 20;

pub(crate) fn objects() -> Objects {
    Objects::new(PATH, CAPACITY)
}

impl Clone for Objects {
    fn clone(&self) -> Self {
        let mut copy = Self::new(PATH, self.blocks()[0].len());
        for (to, from) in copy.blocks_mut().into_iter().zip(self.blocks()) {
            assert!(to.write(0, from.bytes()));
        }
        copy.reload().unwrap();
        copy
    }
}

impl PartialEq for Objects {
    fn eq(&self, other: &Self) -> bool {
        let bytes = |objects: &Self| objects.blocks().map(|block| block.bytes().to_vec());
        let same = bytes(self) == bytes(other);
        same && self.textures == other.textures && self.buffers == other.buffers
    }
}

impl core::fmt::Debug for Objects {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.debug_list().entries(self.heap.table().records()).finish()
    }
}

impl Objects {
    /// The memory is a valid one, and the decoded objects are those it holds.
    pub(crate) fn assert_stored(&self) {
        assert_eq!(self.checked(), Ok(()));
        let table = self.heap.table();
        let mut textures = Textures::load(table).unwrap();
        textures.decode(&self.heap);
        assert!(textures == self.textures, "the textures differ");
        assert_eq!(Buffers::load(table).unwrap(), self.buffers);
    }

    fn checked(&self) -> Result<(), StateError> {
        let [memory, table] = self.blocks();
        Self::check(table.bytes(), memory.len())
    }
}

/// Numbers that look random and are the same in every run (xorshift).
struct Numbers(u32);

impl Numbers {
    fn below(&mut self, limit: u32) -> u32 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 17;
        self.0 ^= self.0 << 5;
        (self.0 >> 8) % limit
    }

    fn pick<T: Copy>(&mut self, all: &[T]) -> T {
        all[self.below(u32::try_from(all.len()).unwrap()) as usize]
    }

    fn signed(&mut self, limit: u32) -> i32 {
        i32::try_from(self.below(limit)).unwrap()
    }
}

/// A machine that gets commands at random, in a memory that is often full.
struct Gl {
    context: Context,
    client: Client,
    objects: Objects,
    numbers: Numbers,
}

impl Gl {
    fn new(seed: u32) -> Self {
        Self {
            context: Context::initial(),
            client: Client::initial(),
            objects: Objects::new(PATH, 1 << 13),
            numbers: Numbers(seed),
        }
    }

    fn texture_command(&mut self) {
        let numbers = &mut self.numbers;
        let context = &mut self.context;
        let mut commands = self.objects.edit_textures();
        let data: Vec<u8> = (0..4096).map(|_| numbers.pick(&[0, 1, 90, 255])).collect();
        let (format, kind) = numbers.pick(&[
            (format::ALPHA, data_type::UNSIGNED_BYTE),
            (format::LUMINANCE, data_type::UNSIGNED_BYTE),
            (format::LUMINANCE_ALPHA, data_type::UNSIGNED_BYTE),
            (format::RGB, data_type::UNSIGNED_BYTE),
            (format::RGBA, data_type::UNSIGNED_BYTE),
            (format::RGB, data_type::UNSIGNED_SHORT_5_6_5),
            (format::RGBA, data_type::UNSIGNED_SHORT_4_4_4_4),
            (format::RGBA, data_type::UNSIGNED_SHORT_5_5_5_1),
        ]);
        let pixels = Pixels {
            level: numbers.signed(3),
            width: numbers.pick(&[0, 1, 2, 8, 32]),
            height: numbers.pick(&[1, 4, 16]),
            format,
            kind,
            data: Some(&data),
        };
        match numbers.below(8) {
            0 | 1 => commands.image(context, TEXTURE_2D, format, 0, &pixels),
            2 => {
                let offset = [numbers.signed(8), numbers.signed(4)];
                commands.sub_image(context, TEXTURE_2D, offset, &pixels);
            }
            3 => {
                // Blocks of 8 bytes, 4 × 4 texels each.
                let blocks = (pixels.width + 3) / 4 * ((pixels.height + 3) / 4);
                let image = Compressed {
                    level: pixels.level,
                    width: pixels.width,
                    height: pixels.height,
                    format: 0x8C92,
                    data: &data[..usize::try_from(blocks * 8).unwrap()],
                };
                commands.compressed_image(context, TEXTURE_2D, 0, &image);
                commands.compressed_sub_image(context, TEXTURE_2D, [0, 0], &image);
            }
            4 => {
                // 16 entries of two bytes, then 8 × 4, 4 × 2 and 2 × 1 texels.
                let image = Compressed {
                    level: -2,
                    width: 8,
                    height: 4,
                    format: palette::PALETTE4_RGB5_A1,
                    data: &data[..53],
                };
                commands.compressed_image(context, TEXTURE_2D, 0, &image);
            }
            5 => {
                let crop = [-1, 2, 3, numbers.signed(100)];
                let name = tex_param_name::CROP_RECT_OES;
                commands.parameter(context, TEXTURE_2D, name, Values::Fixed(&crop));
            }
            6 => commands.delete(context, &[numbers.below(6)]),
            _ => commands.bind(context, TEXTURE_2D, numbers.below(6)),
        }
    }

    fn buffer_command(&mut self) {
        let numbers = &mut self.numbers;
        let (context, client) = (&mut self.context, &mut self.client);
        let mut commands = self.objects.edit_buffers();
        let target = buffer_const::ARRAY_BUFFER;
        let data = vec![u8::try_from(numbers.below(256)).unwrap(); 5000];
        match numbers.below(5) {
            0 => {
                let usage = numbers.pick(&[buffer_const::STATIC_DRAW, buffer_const::DYNAMIC_DRAW]);
                let size = numbers.signed(6000);
                commands.data(context, client, target, size, Some(&data), usage);
            }
            1 => {
                let part = &data[..numbers.below(64) as usize];
                commands.sub_data(context, client, target, numbers.signed(100), part);
            }
            2 => commands.delete(client, &[numbers.below(6)]),
            3 => commands.generate(context, &mut [0; 2]),
            _ => commands.bind(context, client, target, numbers.below(6)),
        }
    }
}

/// After any commands the memory alone gives the objects back.
#[test]
fn the_memory_holds_every_object() {
    let mut refused = 0;
    for seed in 1..=8 {
        let mut gl = Gl::new(seed);
        for _ in 0..60 {
            if gl.numbers.below(3) == 0 {
                gl.buffer_command();
            } else {
                gl.texture_command();
            }
            refused += u32::from(gl.context.get_error() == error::OUT_OF_MEMORY);
            gl.objects.assert_stored();
        }
        gl.objects.clear();
        assert_eq!(gl.objects, Objects::new(PATH, 1 << 13));
    }
    assert!(refused > 0, "the memory was never full");
}

#[test]
fn names_need_records() {
    let mut context = Context::initial();
    let mut objects = Objects::new(PATH, 0);
    // The texture called zero has one of them.
    let mut names = vec![0; SLOTS - 2];
    objects.edit_textures().generate(&mut context, &mut names);
    assert_eq!(context.get_error(), 0);
    let mut two = [0; 2];
    objects.edit_buffers().generate(&mut context, &mut two);
    assert_eq!((context.get_error(), two), (error::OUT_OF_MEMORY, [0; 2]));
    objects.edit_buffers().generate(&mut context, &mut two[..1]);
    assert_eq!((context.get_error(), two), (0, [1, 0]));
    let mut client = Client::initial();
    let target = buffer_const::ARRAY_BUFFER;
    let mut commands = objects.edit_buffers();
    commands.bind(&mut context, &mut client, target, 2);
    assert_eq!(context.get_error(), error::OUT_OF_MEMORY);
    assert_eq!(client.array_buffer, 0);
    commands.bind(&mut context, &mut client, target, 1);
    let mut commands = objects.edit_textures();
    commands.bind(&mut context, TEXTURE_2D, 1);
    assert_eq!(context.get_error(), 0);
    commands.bind(&mut context, TEXTURE_2D, u32::MAX);
    assert_eq!(context.get_error(), error::OUT_OF_MEMORY);
    assert_eq!(context.units[0].binding, 1);
    objects.assert_stored();
}

/// Records of a texture with an image of two texels, of a buffer and of a surface.
fn samples() -> Objects {
    let (mut context, mut client) = (Context::initial(), Client::initial());
    let mut objects = Objects::new(PATH, 4096);
    let mut commands = objects.edit_textures();
    commands.bind(&mut context, TEXTURE_2D, 5);
    let pixels = Pixels {
        level: 0,
        width: 2,
        height: 1,
        format: format::LUMINANCE,
        kind: data_type::UNSIGNED_BYTE,
        data: Some(&[1, 40]),
    };
    commands.image(&mut context, TEXTURE_2D, format::LUMINANCE, 0, &pixels);
    let mut commands = objects.edit_buffers();
    commands.generate(&mut context, &mut [0; 1]);
    let target = buffer_const::ARRAY_BUFFER;
    commands.bind(&mut context, &mut client, target, 7);
    assert_eq!(context.get_error(), 0);
    claim(&mut objects.heap, Some([2, 1])).unwrap();
    objects.assert_stored();
    objects
}

type Change = fn(&mut Record);

/// Every record of [`samples`] with a value that no command gives it.
#[test]
fn records_of_impossible_objects_are_refused() {
    let kinds = |objects: &Objects| -> Vec<Kind> {
        let records = objects.heap.table().records();
        records.map(|(_, record)| record.kind).collect()
    };
    let [zero, texture, image, name, buffer, surface] = [0, 1, 2, 3, 4, 5];
    let want = [
        Kind::Texture,
        Kind::Texture,
        Kind::Image,
        Kind::BufferName,
        Kind::Buffer,
        Kind::Surface,
    ];
    assert_eq!(kinds(&samples()), want);
    let changes: &[(usize, Change)] = &[
        // No texture is called zero, or two are called five.
        (zero, |r| r.name = 1),
        (zero, |r| r.name = 5),
        (zero, |r| (r.kind, r.info) = (Kind::TextureName, [0; 8])),
        (texture, |r| r.level = 1),
        (texture, |r| r.info[0] = 1),
        (texture, |r| r.info[1] = 0x2700),
        (texture, |r| r.info[3] = 0),
        // An image of no texture, of no level, and of another size or format.
        (texture, |r| r.name = 6),
        (image, |r| r.name = 6),
        (image, |r| r.level = 11),
        (image, |r| r.info[0] = format::RGBA),
        (image, |r| r.info[0] = 0),
        (image, |r| r.info[1] = data_type::UNSIGNED_SHORT_5_6_5),
        (image, |r| r.info[2] = 1),
        (image, |r| r.info[2] = 0),
        (image, |r| r.info[4] = 1),
        (name, |r| r.name = 0),
        (name, |r| r.name = 7),
        (name, |r| r.info[0] = 1),
        (buffer, |r| r.info[0] = 0),
        (buffer, |r| r.info[1] = 1),
        (buffer, |r| r.name = 0),
        (surface, |r| r.name = 1),
        (surface, |r| r.info[0] = 3),
        (surface, |r| r.info = [u32::MAX, u32::MAX, 0, 0, 0, 0, 0, 0]),
    ];
    for (index, &(slot, change)) in changes.iter().enumerate() {
        let mut objects = samples();
        objects.heap.edit(slot, change);
        let refused = Err(StateError::InvalidScalar);
        assert_eq!(objects.checked(), refused, "change {index}");
    }
    let mut objects = samples();
    let record = objects.heap.record(surface);
    objects.heap.insert(record).unwrap();
    assert!(objects.checked().is_err(), "a second surface");
    assert_eq!(Objects::check(&[0; RECORD], 0), Err(StateError::Layout));
}

/// Bytes that no command stores: they lose the bits that their format does not have.
#[test]
fn all_contents_of_the_memory_can_be_loaded() {
    let mut objects = samples();
    // The image as a copied luminance.
    objects.heap.edit(2, |record| record.info[1] = 1);
    objects.heap.store(5, 0, &[255; 10]);
    assert_eq!(objects.checked(), Ok(()));
    objects.reload().unwrap();
    let texture = objects.textures().get(5).unwrap();
    let want = [[1, 1, 1, 255], [8, 8, 8, 255]];
    assert_eq!(texture.base().unwrap().texels, want);
    let pixel = Pixel {
        color: u16::MAX,
        depth: u16::MAX,
        stencil: 15,
    };
    let surface = Framebuffer::load(&objects.heap).unwrap();
    assert_eq!(surface.pixels(), [pixel; 2]);
}

#[test]
fn a_refused_memory_leaves_the_objects() {
    let mut objects = samples();
    let before = objects.textures().clone();
    objects.heap.edit(0, |record| record.name = 5);
    assert_eq!(objects.reload(), Err(StateError::InvalidScalar));
    assert_eq!(*objects.textures(), before);
}

#[test]
fn the_surface_settles() {
    let mut objects = objects();
    let mut surface = Framebuffer::new(3, 2);
    assert!(!surface.settle(&mut objects.heap));
    assert_eq!(Framebuffer::load(&objects.heap), None);
    claim(&mut objects.heap, Some([3, 2])).unwrap();
    assert_eq!(Framebuffer::load(&objects.heap).as_ref(), Some(&surface));
    let places = (0..2).flat_map(|y| (0..3).map(move |x| (x, y)));
    for (n, (x, y)) in (1_u8..).zip(places) {
        *surface.pixel_mut(x, y).unwrap() = Pixel {
            color: 0x1234 * u16::from(n),
            depth: 0x0F1E * u16::from(n),
            stencil: n,
        };
    }
    assert!(surface.settle(&mut objects.heap));
    assert_eq!(Framebuffer::load(&objects.heap).as_ref(), Some(&surface));
    objects.assert_stored();
    assert!(!Framebuffer::new(2, 3).settle(&mut objects.heap));
    claim(&mut objects.heap, None).unwrap();
    assert_eq!(Framebuffer::load(&objects.heap), None);
}

#[test]
fn the_machine_has_room_for_its_display() {
    let mut objects = Objects::new(PATH, GRAPHICS_BYTES);
    assert_eq!(claim(&mut objects.heap, Some([640, 480])), Ok(()));
}
