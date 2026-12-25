// SPDX-License-Identifier: MPL-2.0
//! Synthetic command lists, compared with the software reference renderer.
//!
//! Each group has a number of lists from a fixed pseudo-random sequence. A
//! list sets all attributes, fills texture memory, and draws a few primitives
//! over a pattern. The expected digests cover the colour image, the depth
//! image and their hidden bits, and come from reference 4 of the crate
//! header, run on the same lists on 2026-12-24.
//!
//! Not covered: everything that takes noise, because the generators differ,
//! the hidden bits of 8-bit images, where rejected pixels change the write
//! buffer of the reference (rule 5 of `framebuffer`), and those of 4-bit
//! images.
//!
//! The reference ran with two changes. The fill register of an 8-bit image
//! goes by bytes (rule 8 of `framebuffer`). The shorter span loops, which
//! leave out texels at the end of a line when no selector of the next pixel
//! takes them, are off: a "combined" selector carries their value on.
//!
//! `cargo test -p top-rdp --test reference -- --ignored` writes the lists,
//! the start memory and the results of this crate into the directory that
//! `TOP_RDP_DUMP` names.

#![allow(
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    clippy::cast_possible_wrap,
    reason = "fields of command words are built from pseudo-random numbers"
)]

use top_rdp::capture::{Capture, CaptureError, Record, Records, replay};
use top_rdp::{Dram, Opcode, Pipeline, Prepared, TextureSource};

const WIDTH: u64 = 64;
const HEIGHT: u64 = 48;
/// Colour image; everything below is texture data.
const COLOR: usize = 0x1_0000;
const DEPTH: usize = 0x1_4000;
const END: usize = 0x1_6000;
/// Lists in a group.
const LISTS: u64 = 48;

/// Pseudo-random numbers (xorshift).
struct Random(u64);

impl Random {
    fn next(&mut self) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0.wrapping_mul(0x2545_f491_4f6c_dd1d) >> 16
    }

    fn below(&mut self, limit: u64) -> u64 {
        self.next() % limit
    }

    fn range(&mut self, from: i64, to: i64) -> i64 {
        from + self.below((to - from + 1) as u64) as i64
    }

    fn chance(&mut self, percent: u64) -> bool {
        self.below(100) < percent
    }

    fn pick(&mut self, from: &[u64]) -> u64 {
        from[self.below(from.len() as u64) as usize]
    }

    /// A signed number whose magnitude has a random width up to `bits`.
    fn slope(&mut self, bits: u32) -> i64 {
        let width = self.below(u64::from(bits) + 1) as u32;
        let value = self.next() as i64 & ((1 << width) - 1);
        if self.chance(50) { value } else { -value }
    }
}

struct Ram {
    bytes: Vec<u8>,
    /// Two hidden bits for each halfword.
    hidden: Vec<u8>,
}

impl Ram {
    fn new() -> Self {
        let mut random = Random(0x1234_5678_9abc_def1);
        let bytes: Vec<u8> = (0..END).map(|_| random.next() as u8).collect();
        let hidden = bytes
            .chunks_exact(2)
            .map(|half| 3 * (half[1] & 1))
            .collect();
        Self { bytes, hidden }
    }

    /// The images and their hidden bits.
    fn result(&self, with_hidden: bool) -> Vec<u8> {
        let mut out = self.bytes[COLOR..].to_vec();
        if with_hidden {
            out.extend_from_slice(&self.hidden[COLOR / 2..]);
        } else {
            out.extend((COLOR / 2..DEPTH / 2).map(|_| 0));
            out.extend_from_slice(&self.hidden[DEPTH / 2..]);
        }
        out
    }
}

impl TextureSource for Ram {
    fn read(&mut self, address: u32) -> [u8; 8] {
        std::array::from_fn(|index| {
            let address = address as usize + index;
            self.bytes.get(address).copied().unwrap_or(0)
        })
    }
}

impl Dram for Ram {
    fn read_half(&mut self, address: u32) -> (u16, u8) {
        let at = address as usize;
        if at + 1 >= END {
            return (0, 0);
        }
        let value = u16::from_be_bytes([self.bytes[at], self.bytes[at + 1]]);
        (value, self.hidden[at / 2])
    }

    fn write_half(&mut self, address: u32, value: u16, hidden: u8) {
        let at = address as usize;
        if at + 1 < END {
            self.bytes[at..at + 2].copy_from_slice(&value.to_be_bytes());
            self.hidden[at / 2] = hidden;
        }
    }

    fn write_byte(&mut self, address: u32, value: u8, hidden: bool) {
        let at = address as usize;
        if at < END {
            self.bytes[at] = value;
            let bit = 2 >> (at & 1);
            self.hidden[at / 2] = self.hidden[at / 2] & !bit | if hidden { bit } else { 0 };
        }
    }
}

/// What the lists of a group have in common.
#[allow(
    clippy::struct_excessive_bools,
    reason = "independent switches of a test table"
)]
struct Group {
    name: &'static str,
    cycles: &'static [u64],
    /// Size codes of the colour image.
    sizes: &'static [u64],
    texture: bool,
    depth: bool,
    lod: bool,
    /// Chroma key and texel conversion.
    special: bool,
    /// Slopes and coordinates over their whole range.
    wild: bool,
    /// Digest of the reference.
    digest: u64,
}

const PLAIN: Group = Group {
    name: "",
    cycles: &[0],
    sizes: &[2, 3],
    texture: false,
    depth: false,
    lod: false,
    special: false,
    wild: false,
    digest: 0,
};

const GROUPS: [Group; 14] = [
    Group {
        name: "fill",
        cycles: &[3],
        sizes: &[1, 2, 3],
        digest: 0x7f1b_50f8_67e2_d637,
        ..PLAIN
    },
    Group {
        name: "copy",
        cycles: &[2],
        sizes: &[1, 2],
        texture: true,
        digest: 0x7796_8114_4b48_2f97,
        ..PLAIN
    },
    Group {
        name: "copy-lod",
        cycles: &[2],
        sizes: &[0, 1, 2],
        texture: true,
        lod: true,
        digest: 0x877a_3876_ba9b_73ee,
        ..PLAIN
    },
    Group {
        name: "one-shade",
        digest: 0x6eba_f7d0_74a2_c077,
        ..PLAIN
    },
    Group {
        name: "one-depth",
        depth: true,
        digest: 0x0501_eca0_cfdb_a0c1,
        ..PLAIN
    },
    Group {
        name: "one-texture",
        texture: true,
        digest: 0x9605_8f3a_43de_d9fd,
        ..PLAIN
    },
    Group {
        name: "one-lod",
        texture: true,
        lod: true,
        digest: 0xa927_5b92_b329_b6fb,
        ..PLAIN
    },
    Group {
        name: "one-special",
        texture: true,
        special: true,
        digest: 0xb4c5_5b67_bbf3_15dc,
        ..PLAIN
    },
    Group {
        name: "two-shade",
        cycles: &[1],
        digest: 0x097f_f4de_5226_deb7,
        ..PLAIN
    },
    Group {
        name: "two-depth",
        cycles: &[1],
        depth: true,
        digest: 0x2491_1c90_7ea0_d065,
        ..PLAIN
    },
    Group {
        name: "two-texture",
        cycles: &[1],
        texture: true,
        digest: 0xf5fa_6992_b31d_c756,
        ..PLAIN
    },
    Group {
        name: "two-lod",
        cycles: &[1],
        texture: true,
        lod: true,
        digest: 0x3165_488f_c1b0_1ab1,
        ..PLAIN
    },
    Group {
        name: "two-special",
        cycles: &[1],
        texture: true,
        special: true,
        digest: 0xabb5_398d_1d98_137e,
        ..PLAIN
    },
    Group {
        name: "wild",
        cycles: &[0, 1],
        sizes: &[0, 1, 2, 3],
        texture: true,
        depth: true,
        lod: true,
        special: true,
        wild: true,
        digest: 0x7bf8_34f0_8c23_ccad,
    },
];

/// Four 32-bit values as the word of upper halves and the word of lower ones.
fn split(values: [i64; 4]) -> [u64; 2] {
    let half = |shift: u32| {
        values.iter().fold(0, |word, value| {
            word << 16 | (*value as u64 >> shift) & 0xffff
        })
    };
    [half(16), half(0)]
}

/// A mode word without noise.
fn modes(group: &Group, cycle: u64, random: &mut Random) -> u64 {
    let mut word = 0x2f << 56 | cycle << 52;
    let mut flag = |bit: u32, percent: u64| {
        if random.chance(percent) {
            word |= 1 << bit;
        }
    };
    if group.texture {
        // Perspective, palette, palette type, filter, mid texel.
        for (bit, percent) in [(51, 60), (47, 40), (46, 40), (45, 60), (44, 30)] {
            flag(bit, percent);
        }
        // Without these the texels go through the conversion.
        let plain = if group.special { 40 } else { 100 };
        flag(43, plain);
        flag(42, plain);
    }
    if group.lod {
        for (bit, percent) in [(50, 35), (49, 35), (48, 80)] {
            flag(bit, percent);
        }
    }
    if group.special {
        flag(41, 50);
        flag(40, 40);
    }
    // Force blend, alpha from coverage, coverage times alpha, colour on
    // coverage, alpha comparison.
    for (bit, percent) in [(14, 40), (13, 25), (12, 25), (7, 20), (0, 25)] {
        flag(bit, percent);
    }
    if cycle < 2 {
        flag(6, 75);
        flag(3, 70);
    }
    if group.depth {
        for (bit, percent) in [(5, 70), (4, 80), (2, 20)] {
            flag(bit, percent);
        }
    }
    word |= random.pick(&[0, 1, 3]) << 38 | random.pick(&[0, 1, 3]) << 36;
    word |= random.below(1 << 16) << 16;
    word | random.below(16) << 8
}

/// A combiner word that does not use the noise input.
fn combine(random: &mut Random) -> u64 {
    loop {
        let word = random.next() & 0xffff_ffff | (random.next() & 0xff_ffff) << 32;
        // Few selector values above 7 mean something; make them rarer.
        let word = if random.chance(60) {
            word & !(8 << 52 | 8 << 37 | 8 << 28 | 8 << 24)
        } else {
            word
        };
        if word >> 52 & 15 != 7 && word >> 37 & 15 != 7 {
            return 0x3c << 56 | word;
        }
    }
}

fn attributes(group: &Group, cycle: u64, size: u64, random: &mut Random) -> Vec<u64> {
    let mut list = vec![modes(group, cycle, random), combine(random)];
    let format = if size == 2 {
        random.pick(&[0, 0, 3])
    } else {
        0
    };
    let image = format << 53 | size << 51 | (WIDTH - 1) << 32;
    list.push(0x3f << 56 | image | COLOR as u64);
    list.push(0x3e << 56 | DEPTH as u64);
    let (left, top) = if random.chance(50) {
        (random.below(60), random.below(60))
    } else {
        (0, 0)
    };
    let right = random.pick(&[4 * WIDTH, 4 * WIDTH, 201, 150]);
    let bottom = random.pick(&[4 * HEIGHT, 4 * HEIGHT, 161, 122]);
    let field = random.pick(&[0, 0, 0, 2, 3]) << 24;
    list.push(0x2d << 56 | left << 44 | top << 32 | field | right << 12 | bottom);
    for opcode in [0x37, 0x38, 0x39, 0x3b] {
        list.push(opcode << 56 | random.next() & 0xffff_ffff);
    }
    // Primitive colour and depth, keys, conversion.
    list.push(0x3a << 56 | random.next() & 0x1fff_ffff_ffff);
    let delta = if random.chance(80) {
        1 << random.below(16)
    } else {
        random.below(1 << 16)
    };
    list.push(0x2e << 56 | random.below(1 << 16) << 16 | delta);
    list.push(0x2a << 56 | random.next() & 0xffff_ffff_ffff);
    list.push(0x2b << 56 | random.next() & 0xffff_ffff);
    list.push(0x2c << 56 | random.next() & 0xffff_ffff_ffff);
    list
}

/// Fills texture memory and sets the tiles.
fn textures(group: &Group, cycle: u64, size: u64, random: &mut Random) -> Vec<u64> {
    let load = 2 << 51;
    let mut list = vec![
        0x3d << 56 | load | 63 << 32 | random.below(0x2000) << 1,
        0x35 << 56 | load,
        0x33 << 56 | 2047 << 12 | random.below(0x800),
    ];
    if random.chance(50) {
        // A palette into the upper half.
        list.push(0x3d << 56 | load | random.below(0x4000) << 1);
        list.push(0x35 << 56 | 0x100 << 32);
        list.push(0x30 << 56 | 255 << 14);
    }
    let format = random.below(5);
    let texel = if cycle == 2 { size } else { random.below(4) };
    for tile in 0..8 {
        let (format, texel) = if random.chance(80) {
            (format, texel)
        } else {
            (random.below(5), random.below(4))
        };
        let place = random.below(16) << 41 | random.below(0x200) << 32 | random.below(16) << 20;
        let axis = |random: &mut Random| {
            let shift = if random.chance(70) {
                0
            } else {
                random.below(16)
            };
            random.below(4) << 8 | random.pick(&[0, 2, 3, 4, 5, 6, 10, 12]) << 4 | shift
        };
        let wrap = axis(random) << 10 | axis(random);
        list.push(0x35 << 56 | format << 53 | texel << 51 | place | tile << 24 | wrap);
        let (s, t) = (random.below(40), random.below(40));
        let (width, height) = (random.below(300), random.below(300));
        let corners = s << 44 | t << 32 | (s + width) << 12 | (t + height);
        list.push(0x32 << 56 | tile << 24 | corners);
    }
    if group.wild {
        // A rectangle of texels of the format of tile 0.
        list.push(0x3d << 56 | format << 53 | texel << 51 | 63 << 32 | random.below(0x800) << 3);
        let (s, t) = (random.below(8), random.below(8));
        let corner = (s + random.below(20)) << 14 | (t + random.below(8)) << 2;
        list.push(0x34 << 56 | s << 46 | t << 34 | corner);
    }
    list
}

fn rectangle(group: &Group, cycle: u64, random: &mut Random) -> Vec<u64> {
    let (x, y) = (random.below(4 * WIDTH), random.below(4 * HEIGHT));
    let (width, height) = (random.below(160), random.below(100));
    let area = (x + width) << 44 | (y + height) << 32 | x << 12 | y;
    if !group.texture || cycle == 3 {
        return vec![0x36 << 56 | area];
    }
    let opcode = 0x24 + random.below(2);
    let across = if cycle == 2 { 12 } else { 11 };
    let mut field = |bits| random.slope(bits) as u64 & 0xffff;
    let step = field(12) << 48 | field(12) << 32 | field(across) << 16 | field(11);
    vec![opcode << 56 | area | random.below(8) << 24, step]
}

fn triangle(group: &Group, random: &mut Random) -> Vec<u64> {
    let kind = 8
        | if random.chance(80) { 4 } else { 0 }
        | if group.texture { 2 } else { 0 }
        | u64::from(group.depth);
    // Three corners in quarter pixels, from top to bottom.
    let mut corners: [(i64, i64); 3] = std::array::from_fn(|_| {
        let far = if random.chance(20) { 200 } else { 0 };
        (
            random.range(-20, 4 * HEIGHT as i64 + 20),
            random.range(-40 - far, 4 * WIDTH as i64 + 40 + far),
        )
    });
    corners.sort_unstable();
    let [(yh, x0), (ym, x1), (yl, x2)] = corners;
    let slope = |(y0, x0): (i64, i64), (y1, x1): (i64, i64)| {
        (((x1 - x0) << 16) / (y1 - y0).max(1)).clamp(-(1 << 29), (1 << 29) - 1)
    };
    let mut slopes = [
        slope(corners[1], corners[2]),
        slope(corners[0], corners[2]),
        slope(corners[0], corners[1]),
    ];
    let mut left = (x0 << 16) + slopes[1] * (ym - yh) < x1 << 16;
    if group.wild && random.chance(30) {
        slopes = slopes.map(|slope| slope + random.slope(20));
        left = random.chance(50);
    }
    let _ = (x2, yl);
    let top = |slope: i64| (x0 << 14) - (slope >> 2) * (yh & 3);
    let edge = |x: i64, slope: i64| (x as u64 & 0xfff_ffff) << 32 | slope as u64 & 0xffff_ffff;
    let height = |y: i64| y as u64 & 0x3fff;
    let mut list = vec![
        kind << 56
            | u64::from(left) << 55
            | random.below(8) << 51
            | random.below(8) << 48
            | height(yl) << 32
            | height(ym) << 16
            | height(yh),
        edge(x1 << 14, slopes[0]),
        edge(top(slopes[1]), slopes[1]),
        edge(top(slopes[2]), slopes[2]),
    ];
    // Gradients along the edge follow from the ones in X and Y.
    let along = |dx: i64, dy: i64| dy + ((dx * slopes[1]) >> 16);
    let mut group_of = |start: [i64; 4], bits: [u32; 4]| {
        let dx = bits.map(|bits| random.slope(bits));
        let dy = bits.map(|bits| random.slope(bits));
        let de = std::array::from_fn(|index| along(dx[index], dy[index]));
        let [start, dx, de, dy] = [start, dx, de, dy].map(split);
        [start[0], dx[0], start[1], dx[1], de[0], dy[0], de[1], dy[1]]
    };
    if kind & 4 != 0 {
        let start = [0x40, 0x80, 0xc0, 0xff].map(|value| value << 16);
        let bits = if group.wild { [28; 4] } else { [20; 4] };
        list.extend(group_of(start, bits));
    }
    if kind & 2 != 0 {
        let start = [0x0123, 0x0345, 0x4000, 0].map(|value| value << 16);
        let bits = if group.wild {
            [31, 31, 31, 0]
        } else {
            [22, 22, 23, 0]
        };
        list.extend(group_of(start, bits));
    }
    if kind & 1 != 0 {
        let bits = if group.wild { 31 } else { 26 };
        let (dx, dy) = (random.slope(bits), random.slope(bits));
        let start = random.below(1 << 31);
        list.push(start << 32 | dx as u64 & 0xffff_ffff);
        list.push((along(dx, dy) as u64 & 0xffff_ffff) << 32 | dy as u64 & 0xffff_ffff);
    }
    list
}

/// List `number` of a group.
fn list(group: &Group, number: u64) -> Vec<u64> {
    let seed = group.name.bytes().fold(number + 1, |seed, byte| {
        seed.wrapping_mul(131).wrapping_add(u64::from(byte))
    });
    let mut random = Random(seed.wrapping_mul(0x9e37_79b9_7f4a_7c15) | 1);
    let cycle = random.pick(group.cycles);
    let size = random.pick(group.sizes);
    let mut out = attributes(group, cycle, size, &mut random);
    if group.texture {
        out.extend(textures(group, cycle, size, &mut random));
    }
    for _ in 0..6 {
        let shape = if random.chance(35) {
            rectangle(group, cycle, &mut random)
        } else {
            triangle(group, &mut random)
        };
        out.extend(shape);
        if random.chance(30) {
            out.push(combine(&mut random));
        }
        if random.chance(30) {
            out.push(modes(group, cycle, &mut random));
        }
    }
    out
}

/// The hidden bits are compared for 16-bit and 32-bit images.
fn has_hidden(list: &[u64]) -> bool {
    list.iter()
        .all(|word| word >> 56 != 0x3f || word >> 51 & 3 > 1)
}

fn render(list: &[u64]) -> Vec<u8> {
    let mut ram = Ram::new();
    Pipeline::default().run(list, &mut ram);
    ram.result(has_hidden(list))
}

/// FNV-1a, 64 bits.
fn digest(hash: u64, bytes: &[u8]) -> u64 {
    bytes.iter().fold(hash, |hash, byte| {
        (hash ^ u64::from(*byte)).wrapping_mul(0x100_0000_01b3)
    })
}

#[test]
fn lists_match_the_reference() {
    let mut wrong = Vec::new();
    for group in &GROUPS {
        let found = (0..LISTS).fold(0xcbf2_9ce4_8422_2325, |hash, number| {
            digest(hash, &render(&list(group, number)))
        });
        if found != group.digest {
            wrong.push(format!(
                "{}: {found:#018x}, reference {:#018x}",
                group.name, group.digest
            ));
        }
    }
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
}

/// The commands of a list.
fn commands(mut list: &[u64]) -> Vec<&[u64]> {
    let mut out = Vec::new();
    while let Some(&word) = list.first() {
        let (command, rest) = list.split_at(Opcode::decode(word).words());
        out.push(command);
        list = rest;
    }
    out
}

#[test]
fn a_capture_replays_into_empty_memory() {
    for group in &GROUPS {
        let list = list(group, 0);
        let (mut ram, mut pipeline) = (Ram::new(), Pipeline::default());
        // The capture starts in the middle of the list, with registers and
        // texture memory in use.
        let commands = commands(&list);
        let (before, after) = commands.split_at(commands.len() - 5);
        for words in before {
            pipeline.execute(words, &mut ram);
        }
        pipeline.rasterizer = top_rdp::Rasterizer::default();
        let mut capture = Capture::new(&pipeline);
        for words in after {
            // The time since the command before.
            pipeline.rasterizer.noise.pass(1000);
            capture.execute(&mut pipeline, words, &mut ram);
        }
        let bytes = capture.into_bytes();

        let mut found = Vec::new();
        let mut touched = Vec::new();
        for record in Records::new(&bytes).expect("a capture") {
            match record.expect("a whole record") {
                Record::Command { words, length } => found.push(words[..length].to_vec()),
                Record::Block { address, .. } => touched.push(address as usize),
                Record::TextureMemory(_) | Record::Noise(_) => {}
            }
        }
        assert_eq!(found[found.len() - after.len()..], *after);

        let mut other = Ram {
            bytes: vec![0; END],
            hidden: vec![0; END / 2],
        };
        let mut again = Pipeline::default();
        replay(&bytes, &mut again, &mut other).expect("a capture");
        assert_eq!(again.tmem, pipeline.tmem, "{}", group.name);
        assert_eq!(again.rasterizer, pipeline.rasterizer, "{}", group.name);
        for at in touched.into_iter().filter(|at| *at < END) {
            assert_eq!(other.bytes[at..at + 8], ram.bytes[at..at + 8]);
            assert_eq!(
                other.hidden[at / 2..at / 2 + 4],
                ram.hidden[at / 2..at / 2 + 4]
            );
        }
    }
}

#[test]
fn a_damaged_capture_is_refused() {
    let bytes = Capture::new(&Pipeline::default()).into_bytes();
    let error = |bytes: &[u8]| {
        replay(bytes, &mut Pipeline::default(), &mut Ram::new()).expect_err("damaged")
    };
    assert_eq!(error(b"NOPE\x01"), CaptureError::NotACapture);
    assert_eq!(error(b"TRDP"), CaptureError::Short);
    assert_eq!(error(b"TRDP\x01"), CaptureError::Version(1));
    assert_eq!(error(b"TRDP\x02\x09"), CaptureError::Kind(9));
    assert_eq!(error(&bytes[..bytes.len() - 1]), CaptureError::Short);
}

#[test]
fn a_primitive_can_stop_after_each_line() {
    // One for all lists, so it has to notice each change.
    let mut prepared = Prepared::default();
    for group in &GROUPS {
        for number in 0..4 {
            let list = list(group, number);
            let (mut ram, mut whole) = (Ram::new(), Pipeline::default());
            let expected = whole.run(&list, &mut ram);
            let (mut other, mut parts) = (Ram::new(), Pipeline::default());
            let mut clocks = 0;
            for words in commands(&list) {
                let Pipeline {
                    attributes,
                    tmem,
                    rasterizer,
                } = &mut parts;
                if !rasterizer.start(attributes, words) {
                    clocks += parts.execute(words, &mut other);
                    continue;
                }
                let cost = top_rdp::cost::command(Opcode::decode(words[0]));
                rasterizer.noise.pass(u64::from(cost));
                clocks += cost;
                while let Some(line) = rasterizer.step(attributes, tmem, &mut other, &mut prepared)
                {
                    clocks += line;
                    // What a saved state keeps.
                    let saved = *rasterizer;
                    *rasterizer = top_rdp::Rasterizer::default();
                    *rasterizer = saved;
                }
            }
            assert_eq!(clocks, expected, "{} {number}", group.name);
            assert_eq!(other.bytes, ram.bytes, "{} {number}", group.name);
            assert_eq!(parts, whole, "{} {number}", group.name);
        }
    }
}

#[test]
#[ignore = "writes files for the reference renderer"]
fn dump() {
    let folder = std::path::PathBuf::from(std::env::var("TOP_RDP_DUMP").expect("a directory"));
    let write = |name: &str, bytes: &[u8]| {
        std::fs::write(folder.join(name), bytes).expect("a writable directory");
    };
    write("memory", &Ram::new().bytes);
    for group in &GROUPS {
        // For each list: whether hidden bits count, the length, the words.
        let (mut lists, mut results) = (Vec::new(), Vec::new());
        for number in 0..LISTS {
            let list = list(group, number);
            let head = [u64::from(has_hidden(&list)), list.len() as u64];
            for word in head.iter().chain(&list) {
                lists.extend(word.to_be_bytes());
            }
            // A list that panics gives zeros, so that one run shows all.
            let result = std::panic::catch_unwind(|| render(&list));
            results.extend(result.unwrap_or_else(|_| vec![0; (END - COLOR) / 2 * 3]));
        }
        write(&format!("{}.lists", group.name), &lists);
        write(&format!("{}.ours", group.name), &results);
    }
}
