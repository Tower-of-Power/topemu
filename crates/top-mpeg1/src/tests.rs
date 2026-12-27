// SPDX-License-Identifier: MPL-2.0
//! The encoder and the model decoder below are independent of the decoder: they
//! share only the code tables and the inverse transform, which have their own
//! tests. All streams are synthetic.
#![expect(
    clippy::float_arithmetic,
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    clippy::cast_precision_loss,
    clippy::cast_possible_wrap,
    reason = "reference transform and stream generator, test code only"
)]

extern crate std;

use std::vec;
use std::vec::Vec;

use top_state::{Pod, Put, Stateful, file, xxh64};

use crate::idct::{BASIS, inverse};
use crate::system::{Demultiplexer, Event};
use crate::tables::{
    ADDRESS, BACKWARD, COEFFICIENT_LONG, COEFFICIENT_SHORT, Code, DC_SIZE, DEFAULT_INTER,
    DEFAULT_INTRA, FORWARD, INTRA, MOTION, PATTERN, PATTERNS, QUANT, TYPES, ZIGZAG,
};
use crate::{CODED_BYTES, PictureAction, PictureKind, Reference, Skip, Step, Video, VideoState};

// ---- inverse transform -------------------------------------------------

/// `[u][x]`, orthonormal.
fn cosines() -> [[f64; 8]; 8] {
    core::array::from_fn(|u| {
        core::array::from_fn(|x| {
            let scale = if u == 0 { 0.5_f64.sqrt() } else { 1.0 };
            let angle = (2 * x + 1) as f64 * u as f64 * std::f64::consts::PI / 16.0;
            scale / 2.0 * angle.cos()
        })
    })
}

/// Separable transform. `forward` maps samples to coefficients.
fn exact(input: &[f64; 64], cosines: &[[f64; 8]; 8], forward: bool) -> [f64; 64] {
    let basis = |out: usize, k: usize| {
        if forward {
            cosines[out][k]
        } else {
            cosines[k][out]
        }
    };
    let mut rows = [0.0; 64];
    let mut out = [0.0; 64];
    for i in 0..64 {
        rows[i] = (0..8).map(|k| input[i / 8 * 8 + k] * basis(i % 8, k)).sum();
    }
    for i in 0..64 {
        out[i] = (0..8).map(|k| rows[k * 8 + i % 8] * basis(i / 8, k)).sum();
    }
    out
}

/// The procedure of ITU-T H.261 Annex A, which is the one of IEEE 1180.
fn check_accuracy(low: i32, high: i32, sign: i32) {
    const BLOCKS: i32 = 10_000;
    let cosines = cosines();
    let mut seed = 1_u32;
    let mut random = || {
        seed = seed.wrapping_mul(1_103_515_245).wrapping_add(12345);
        let unit = f64::from(seed & 0x7fff_fffe) / f64::from(0x7fff_ffff);
        (unit * f64::from(low + high + 1)) as i32 - low
    };
    let mut sum = [0_i32; 64];
    let mut squares = [0_i32; 64];
    for _ in 0..BLOCKS {
        let samples = core::array::from_fn(|_| f64::from(random() * sign));
        let coefficients =
            exact(&samples, &cosines, true).map(|c| c.round().clamp(-2048.0, 2047.0));
        let expected = exact(&coefficients, &cosines, false);
        let actual = inverse(&coefficients.map(|c| c as i32));
        for i in 0..64 {
            let error =
                actual[i].clamp(-256, 255) - expected[i].round().clamp(-256.0, 255.0) as i32;
            assert!(error.abs() <= 1, "peak error");
            sum[i] += error;
            squares[i] += error * error;
        }
    }
    let blocks = f64::from(BLOCKS);
    for i in 0..64 {
        assert!(f64::from(squares[i]) / blocks <= 0.06);
        assert!(f64::from(sum[i]).abs() / blocks <= 0.015);
    }
    assert!(f64::from(squares.iter().sum::<i32>()) / blocks / 64.0 <= 0.02);
    assert!(f64::from(sum.iter().sum::<i32>()).abs() / blocks / 64.0 <= 0.0015);
}

#[test]
fn transform_accuracy_full_range() {
    check_accuracy(256, 255, 1);
    check_accuracy(256, 255, -1);
}

#[test]
fn transform_accuracy_small_range() {
    check_accuracy(5, 5, 1);
    check_accuracy(5, 5, -1);
}

#[test]
fn transform_accuracy_extended_range() {
    check_accuracy(300, 300, 1);
    check_accuracy(300, 300, -1);
}

#[test]
fn transform_constants_and_extremes() {
    let cosines = cosines();
    for (row, exact) in BASIS.iter().zip(cosines) {
        for (value, exact) in row.iter().zip(exact) {
            assert_eq!(*value, (exact * 8192.0).round() as i32);
        }
    }
    assert_eq!(inverse(&[0; 64]), [0; 64]);
    // The worst input for each output sample must not overflow. Debug builds
    // check the arithmetic.
    for at in 0..64 {
        let block = core::array::from_fn(|i| {
            let weight = cosines[i % 8][at % 8] * cosines[i / 8][at / 8];
            if weight < 0.0 { -2048 } else { 2047 }
        });
        let _ = inverse(&block);
        let _ = inverse(&block.map(|v: i32| -v - 1));
    }
}

/// The digest was computed by a separate program from the formula in the crate
/// header. A change here is a change of emulated output.
#[test]
fn transform_output_is_pinned() {
    let mut seed = 1_u32;
    let mut digest = 0_u64;
    for _ in 0..1000 {
        let block = core::array::from_fn(|_| {
            seed = seed.wrapping_mul(1_103_515_245).wrapping_add(12345);
            ((seed >> 16) % 4096) as i32 - 2048
        });
        for sample in inverse(&block) {
            digest = digest
                .wrapping_mul(31)
                .wrapping_add((sample + 65536) as u64);
        }
    }
    assert_eq!(digest, TRANSFORM_DIGEST);
}
const TRANSFORM_DIGEST: u64 = 0x1824_dccd_31ab_58ad;

// ---- encoder -----------------------------------------------------------

struct Random(u32);
impl Random {
    fn below(&mut self, limit: u32) -> u32 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 17;
        self.0 ^= self.0 << 5;
        (self.0 >> 8) % limit
    }
    fn between(&mut self, low: i32, high: i32) -> i32 {
        low + self.below((high - low + 1) as u32) as i32
    }
    fn one_in(&mut self, n: u32) -> bool {
        self.below(n) == 0
    }
}

#[derive(Default)]
struct Writer {
    bytes: Vec<u8>,
    /// Bits used in the last byte, 0 when aligned.
    used: u32,
}
impl Writer {
    fn put(&mut self, value: u32, count: u32) {
        for bit in (0..count).rev() {
            if self.used == 0 {
                self.bytes.push(0);
            }
            let last = self.bytes.last_mut().unwrap();
            *last |= ((value >> bit & 1) as u8) << (7 - self.used);
            self.used = (self.used + 1) % 8;
        }
    }
    fn start(&mut self, code: u8) {
        self.used = 0;
        self.bytes.extend_from_slice(&[0, 0, 1, code]);
    }
    /// Finds a code word in a table indexed by the next `bits` bits.
    fn find(table: &[Code], bits: u32, first: u8, second: u8) -> Option<(u32, u32)> {
        let at = table
            .iter()
            .position(|c| c.length != 0 && (c.first, c.second) == (first, second))?;
        let length = u32::from(table[at].length);
        Some((at as u32 >> (bits - length), length))
    }
    fn code(&mut self, table: &[Code], first: u8) {
        let (value, count) =
            Self::find(table, table.len().ilog2(), first, 0).expect("symbol has a code");
        self.put(value, count);
    }
}

type Coefficients = Vec<(u8, i32)>;

#[derive(Clone, Default)]
struct Block {
    /// Intra DC level, 0 to 255.
    dc: i32,
    pairs: Coefficients,
}

#[derive(Clone, Default)]
struct Macroblock {
    skipped: bool,
    /// Starts a slice, with this scale.
    slice: Option<u8>,
    scale: Option<u8>,
    intra: bool,
    forward: Option<[i32; 2]>,
    backward: Option<[i32; 2]>,
    blocks: [Option<Block>; 6],
}

struct Coded {
    kind: PictureKind,
    temporal: u16,
    /// Full-sample flag and `f_code - 1`.
    vectors: [(bool, u8); 2],
    macroblocks: Vec<Macroblock>,
}

fn kind_index(kind: PictureKind) -> usize {
    kind as usize - 1
}

fn write_sequence(w: &mut Writer, width: u32, height: u32, matrices: [Option<&[u8; 64]>; 2]) {
    w.start(0xb3);
    w.put(width, 12);
    w.put(height, 12);
    w.put(1, 4);
    w.put(3, 4);
    w.put(0x3ffff, 18);
    w.put(1, 1);
    w.put(20, 10);
    w.put(1, 1);
    for matrix in matrices {
        w.put(u32::from(matrix.is_some()), 1);
        for value in matrix.into_iter().flatten() {
            w.put(u32::from(*value), 8);
        }
    }
}

fn write_group(w: &mut Writer, closed: bool, broken: bool) {
    w.start(0xb8);
    w.put(0x1000, 25);
    w.put(u32::from(closed), 1);
    w.put(u32::from(broken), 1);
}

fn write_pairs(w: &mut Writer, pairs: &Coefficients, intra: bool) {
    for (i, &(run, level)) in pairs.iter().enumerate() {
        let sign = u32::from(level < 0);
        let size = level.unsigned_abs();
        if i == 0 && !intra && run == 0 && size == 1 {
            w.put(2 | sign, 2);
            continue;
        }
        let small = u8::try_from(size).ok();
        let code = small.and_then(|size| {
            Writer::find(&COEFFICIENT_SHORT, 8, run, size)
                .or_else(|| Writer::find(&COEFFICIENT_LONG, 16, run, size))
        });
        if let Some((value, count)) = code {
            w.put(value, count);
            w.put(sign, 1);
        } else {
            w.put(1, 6);
            w.put(u32::from(run), 6);
            match level {
                128.. => w.put(level as u32, 16),
                -127..=127 => w.put(level as u32 & 0xff, 8),
                _ => w.put(0x8000 | (level + 256) as u32, 16),
            }
        }
    }
    w.put(2, 2);
}

fn write_picture_header(w: &mut Writer, picture: &Coded, random: &mut Random) {
    w.start(0);
    w.put(u32::from(picture.temporal), 10);
    w.put(picture.kind as u32, 3);
    w.put(0xffff, 16);
    let used = kind_index(picture.kind);
    for (full, size) in &picture.vectors[..used] {
        w.put(u32::from(*full), 1);
        w.put(u32::from(*size) + 1, 3);
    }
    if random.one_in(2) {
        w.put(0x1a5, 9);
    }
    w.put(0, 1);
    if random.one_in(2) {
        w.start(0xb2);
        w.bytes.extend_from_slice(b"user data");
    }
}

fn write_picture(w: &mut Writer, picture: &Coded, columns: usize, random: &mut Random) {
    write_picture_header(w, picture, random);
    let mut dc = [128; 3];
    let mut motion = [[0; 2]; 2];
    let mut pending = 0;
    for (address, mb) in picture.macroblocks.iter().enumerate() {
        if let Some(scale) = mb.slice {
            w.start((address / columns) as u8 + 1);
            w.put(u32::from(scale), 5);
            if random.one_in(4) {
                w.put(0x155, 9);
            }
            w.put(0, 1);
            dc = [128; 3];
            motion = [[0; 2]; 2];
            pending = address % columns;
        }
        pending += 1;
        if mb.skipped {
            dc = [128; 3];
            if picture.kind == PictureKind::Predicted {
                motion = [[0; 2]; 2];
            }
            continue;
        }
        while random.one_in(8) {
            w.put(0x00f, 11);
        }
        while pending > 33 {
            w.put(0x008, 11);
            pending -= 33;
        }
        w.code(&ADDRESS, pending as u8);
        pending = 0;
        let mut flags = if mb.scale.is_some() { QUANT } else { 0 };
        let mut pattern = 0;
        if mb.intra {
            flags |= INTRA;
        } else {
            for (i, block) in mb.blocks.iter().enumerate() {
                pattern |= u8::from(block.is_some()) << (5 - i);
            }
            flags |= if pattern != 0 { PATTERN } else { 0 };
            flags |= if mb.forward.is_some() { FORWARD } else { 0 };
            flags |= if mb.backward.is_some() { BACKWARD } else { 0 };
        }
        w.code(&TYPES[kind_index(picture.kind)], flags);
        if let Some(scale) = mb.scale {
            w.put(u32::from(scale), 5);
        }
        for (direction, vector) in [mb.forward, mb.backward].into_iter().enumerate() {
            let size = u32::from(picture.vectors[direction].1);
            let range = 16_i32 << size;
            for axis in 0..2 {
                let Some(vector) = vector else { continue };
                let mut delta = vector[axis] - motion[direction][axis];
                delta = (delta + range).rem_euclid(2 * range) - range;
                motion[direction][axis] = vector[axis];
                if delta == 0 {
                    w.put(1, 1);
                    continue;
                }
                let rest = delta.unsigned_abs() - 1;
                w.code(&MOTION, (rest >> size) as u8 + 1);
                w.put(u32::from(delta < 0), 1);
                w.put(rest & ((1 << size) - 1), size);
            }
        }
        if mb.intra {
            motion = [[0; 2]; 2];
        } else {
            dc = [128; 3];
            if mb.forward.is_none() && picture.kind == PictureKind::Predicted {
                motion = [[0; 2]; 2];
            }
        }
        if pattern != 0 {
            w.code(&PATTERNS, pattern);
        }
        for (i, block) in mb.blocks.iter().enumerate() {
            let Some(block) = block else { continue };
            if mb.intra {
                let component = i.saturating_sub(3);
                let delta: i32 = block.dc - dc[component];
                dc[component] = block.dc;
                let size = 32 - delta.unsigned_abs().leading_zeros();
                w.code(&DC_SIZE[usize::from(component != 0)], size as u8);
                let value = if delta < 0 {
                    delta + (1 << size) - 1
                } else {
                    delta
                };
                w.put(value as u32, size);
            }
            write_pairs(w, &block.pairs, mb.intra);
        }
    }
}

fn random_pairs(random: &mut Random, start: i32) -> Coefficients {
    let mut pairs = Vec::new();
    let mut at = start;
    for _ in 0..=random.below(12) {
        let run = if random.one_in(6) {
            random.between(0, 40)
        } else {
            random.between(0, 3)
        };
        at += run + 1;
        if at > 64 {
            break;
        }
        let limit = [1, 3, 40, 255][random.below(4) as usize];
        let level = random.between(1, limit) * if random.one_in(2) { -1 } else { 1 };
        pairs.push((run as u8, level));
    }
    pairs
}

fn random_picture(
    random: &mut Random,
    kind: PictureKind,
    temporal: u16,
    columns: usize,
    count: usize,
) -> Coded {
    let vectors = [(); 2].map(|()| (random.one_in(3), random.below(4) as u8));
    let mut macroblocks: Vec<Macroblock> = Vec::new();
    let mut run = 0;
    for address in 0..count {
        let mut mb = Macroblock::default();
        // Slices start anywhere and can span rows.
        if address == 0 || random.one_in(columns as u32) {
            mb.slice = Some(random.between(1, 31) as u8);
            if let Some(last) = macroblocks.last_mut() {
                // The last macroblock of a slice cannot be skipped.
                if last.skipped {
                    mb.slice = None;
                }
            }
        }
        let after_intra = macroblocks.last().is_none_or(|last| last.intra);
        let allowed = match kind {
            PictureKind::Intra => false,
            PictureKind::Predicted => true,
            PictureKind::Bidirectional => !after_intra,
        };
        if run == 0 && random.one_in(8) {
            run = random.below(70);
        }
        if allowed && mb.slice.is_none() && run > 0 && address + 1 < count {
            run -= 1;
            mb.skipped = true;
            macroblocks.push(mb);
            continue;
        }
        run = 0;
        mb.intra = kind == PictureKind::Intra || random.one_in(6);
        if !mb.intra {
            let mut vector = |direction: usize| {
                let range = 16 << vectors[direction].1;
                Some([(); 2].map(|()| random.between(-range, range - 1)))
            };
            let (forward, backward) = (vector(0), vector(1));
            let choice = random.below(3);
            if kind == PictureKind::Predicted {
                mb.forward = forward.filter(|_| choice != 0);
            } else {
                mb.forward = forward.filter(|_| choice != 0);
                mb.backward = backward.filter(|_| choice != 1);
            }
        }
        for block in &mut mb.blocks {
            if mb.intra || random.one_in(2) {
                let mut pairs = random_pairs(random, i32::from(mb.intra));
                if !mb.intra && pairs.is_empty() {
                    pairs.push((0, 1));
                }
                *block = Some(Block {
                    dc: random.between(0, 255),
                    pairs,
                });
            }
        }
        // A macroblock without a vector and without coefficients has no type.
        if kind == PictureKind::Predicted && !mb.intra && mb.forward.is_none() {
            mb.blocks[0].get_or_insert_with(|| Block {
                dc: 0,
                pairs: vec![(0, 1)],
            });
        }
        let coded = mb.intra || mb.blocks.iter().any(Option::is_some);
        if coded && random.one_in(3) {
            mb.scale = Some(random.between(1, 31) as u8);
        }
        macroblocks.push(mb);
    }
    Coded {
        kind,
        temporal,
        vectors,
        macroblocks,
    }
}

// ---- model decoder -----------------------------------------------------

/// Three planes of whole macroblocks.
#[derive(Clone, PartialEq, Eq)]
struct Planes {
    columns: usize,
    planes: [Vec<u8>; 3],
}

impl Planes {
    fn new(columns: usize, count: usize) -> Self {
        Self {
            columns,
            planes: [
                vec![0; count * 256],
                vec![0; count * 64],
                vec![0; count * 64],
            ],
        }
    }
    fn stride(&self, plane: usize) -> usize {
        self.columns * if plane == 0 { 16 } else { 8 }
    }
    fn sample(&self, plane: usize, x: i32, y: i32) -> i32 {
        let stride = self.stride(plane) as i32;
        let height = self.planes[plane].len() as i32 / stride;
        let at = y.clamp(0, height - 1) * stride + x.clamp(0, stride - 1);
        i32::from(self.planes[plane][at as usize])
    }
    /// Half-sample interpolation written directly from the standard.
    fn half(&self, plane: usize, x: i32, y: i32) -> i32 {
        let (left, top) = (x.div_euclid(2), y.div_euclid(2));
        let at = |dx, dy| self.sample(plane, left + dx, top + dy);
        match (x.rem_euclid(2), y.rem_euclid(2)) {
            (0, 0) => at(0, 0),
            (0, _) => (at(0, 0) + at(0, 1) + 1) / 2,
            (_, 0) => (at(0, 0) + at(1, 0) + 1) / 2,
            _ => (at(0, 0) + at(1, 0) + at(0, 1) + at(1, 1) + 2) / 4,
        }
    }
}

struct Model {
    matrices: [[u8; 64]; 2],
}

impl Model {
    fn residual(&self, block: &Block, intra: bool, scale: u8) -> [i32; 64] {
        let mut out = [0; 64];
        let mut at = 0;
        if intra {
            out[0] = block.dc * 8;
            at = 1;
        }
        for &(run, level) in &block.pairs {
            at += usize::from(run);
            let weight = i32::from(scale) * i32::from(self.matrices[usize::from(!intra)][at]);
            let doubled = 2 * level + if intra { 0 } else { level.signum() };
            let mut value = doubled * weight / 16;
            if value % 2 == 0 {
                value -= value.signum();
            }
            out[usize::from(ZIGZAG[at])] = value.clamp(-2048, 2047);
            at += 1;
        }
        inverse(&out)
    }

    fn decode(&self, picture: &Coded, references: [&Planes; 2]) -> Planes {
        let columns = references[0].columns;
        let mut out = Planes::new(columns, picture.macroblocks.len());
        let mut scale = 0;
        let mut last: [Option<[i32; 2]>; 2] = [None; 2];
        for (address, mb) in picture.macroblocks.iter().enumerate() {
            scale = mb.scale.or(mb.slice).unwrap_or(scale);
            let vectors = match (picture.kind, mb.skipped) {
                (PictureKind::Predicted, true) => [Some([0; 2]), None],
                (_, true) => last,
                (PictureKind::Predicted, false) => [mb.forward.or(Some([0; 2])), None],
                _ => [mb.forward, mb.backward],
            };
            last = vectors;
            for index in 0..6_usize {
                let plane = index.saturating_sub(3);
                let (dx, dy, size) = if plane == 0 {
                    (index % 2 * 8, index / 2 * 8, 16)
                } else {
                    (0, 0, 8)
                };
                let residual = mb.blocks[index]
                    .as_ref()
                    .map_or([0; 64], |b| self.residual(b, mb.intra, scale));
                for (i, residual) in residual.into_iter().enumerate() {
                    let x = address % columns * size + dx + i % 8;
                    let y = address / columns * size + dy + i / 8;
                    let mut predictions = Vec::new();
                    for (direction, vector) in vectors.into_iter().enumerate() {
                        let Some(vector) = vector.filter(|_| !mb.intra) else {
                            continue;
                        };
                        let mut v = vector;
                        if picture.vectors[direction].0 {
                            v = v.map(|v| v * 2);
                        }
                        if plane != 0 {
                            v = v.map(|v| v / 2);
                        }
                        predictions.push(references[direction].half(
                            plane,
                            x as i32 * 2 + v[0],
                            y as i32 * 2 + v[1],
                        ));
                    }
                    let prediction = match predictions[..] {
                        [] => 0,
                        [one] => one,
                        [a, b, ..] => (a + b + 1) / 2,
                    };
                    let stride = out.stride(plane);
                    out.planes[plane][y * stride + x] = (prediction + residual).clamp(0, 255) as u8;
                }
            }
        }
        out
    }
}

struct Stream {
    bytes: Vec<u8>,
    /// Pictures in display order.
    expected: Vec<(PictureKind, u16, Planes)>,
}

/// Random pictures in the given coding order.
fn random_stream(seed: u32, width: u32, height: u32, kinds: &[PictureKind]) -> Stream {
    let random = &mut Random(seed);
    let columns = width.div_ceil(16) as usize;
    let count = columns * height.div_ceil(16) as usize;
    let mut matrices = [DEFAULT_INTRA, DEFAULT_INTER];
    let loaded = [random.one_in(2), random.one_in(2)];
    for (matrix, loaded) in matrices.iter_mut().zip(loaded) {
        if loaded {
            *matrix = core::array::from_fn(|_| random.between(1, 255) as u8);
        }
    }
    let mut w = Writer::default();
    let headers = [0, 1].map(|i| loaded[i].then_some(&matrices[i]));
    write_sequence(&mut w, width, height, headers);
    write_group(&mut w, false, false);
    let model = Model { matrices };
    let mut older = Planes::new(columns, count);
    let mut newer = older.clone();
    let mut expected = Vec::new();
    let mut waiting = None;
    for (temporal, &kind) in kinds.iter().enumerate() {
        let picture = random_picture(random, kind, temporal as u16, columns, count);
        write_picture(&mut w, &picture, columns, random);
        if kind == PictureKind::Bidirectional {
            let planes = model.decode(&picture, [&older, &newer]);
            expected.push((kind, picture.temporal, planes));
        } else {
            let planes = model.decode(&picture, [&newer, &newer]);
            older = core::mem::replace(&mut newer, planes.clone());
            expected.extend(waiting.replace((kind, picture.temporal, planes)));
        }
    }
    expected.extend(waiting);
    w.start(0xb7);
    Stream {
        bytes: w.bytes,
        expected,
    }
}

// ---- decoder harness ---------------------------------------------------

struct Bytes(Vec<u8>);
impl Put for Bytes {
    fn put(&mut self, bytes: &[u8]) {
        self.0.extend_from_slice(bytes);
    }
}

fn state_of(video: &Video) -> VideoState {
    let mut state = VideoState::COLD;
    video.save_scalars(&mut state);
    state
}

fn restore(video: &Video) -> Video {
    let mut bytes = Bytes(Vec::new());
    state_of(video).put_file(&mut bytes);
    let mut state = VideoState::COLD;
    let mut input = bytes.0.as_slice();
    state.get_file(&mut input).unwrap();
    assert!(input.is_empty());
    Video::validate(&state, &()).unwrap();
    let mut restored = Video::new();
    restored.load_scalars(&state);
    video.blocks(|from| {
        restored
            .validate_block_wire(from.id(), from.bytes(), &state, top_time::Time::default())
            .unwrap();
        restored.blocks_mut(|to| {
            if to.id() == from.id() {
                assert!(to.write(0, from.bytes()));
            }
        });
    });
    restored
}

fn same_state(a: &Video, b: &Video) -> bool {
    let mut blocks = Vec::new();
    a.blocks(|block| blocks.push(xxh64(0, block.bytes())));
    let mut others = blocks.iter();
    let mut same = state_of(a) == state_of(b);
    b.blocks(|block| same &= others.next() == Some(&xxh64(0, block.bytes())));
    same
}

fn shown(video: &Video) -> (PictureKind, u16, Planes) {
    let frame = video.shown().unwrap();
    assert_eq!(frame.info.concealed, 0);
    let planes = Planes {
        columns: frame.stride / 16,
        planes: [frame.luma.to_vec(), frame.cb.to_vec(), frame.cr.to_vec()],
    };
    (frame.info.kind, frame.info.temporal_reference, planes)
}

/// Feeds `chunk` bytes at a time and checks every shown picture.
fn check(stream: &Stream, chunk: usize, restoring: bool) -> Video {
    let mut video = Video::new();
    let mut expected = stream.expected.iter();
    let mut input = stream.bytes.as_slice();
    loop {
        let step = video.step();
        if restoring {
            let copy = restore(&video);
            assert!(same_state(&copy, &video));
            video = copy;
        }
        match step {
            Step::NeedInput => {
                assert!(!input.is_empty(), "stream ended early");
                let count = video.push(&input[..chunk.min(input.len())]);
                assert_ne!(count, 0);
                input = &input[count..];
            }
            Step::Flush | Step::Picture { shows: true, .. } => {
                assert!(
                    shown(&video) == *expected.next().unwrap(),
                    "picture differs"
                );
            }
            Step::Picture { decoded, .. } => assert_eq!(decoded.concealed, 0),
            Step::Sequence => {}
            Step::End => break,
            Step::Deferred { .. } => panic!("ordinary decoding cannot defer a picture"),
            Step::Skipped { reason, .. } => panic!("{reason:?}"),
        }
    }
    assert!(expected.next().is_none());
    assert!(input.is_empty() && video.buffered() == 0);
    video
}

const I: PictureKind = PictureKind::Intra;
const P: PictureKind = PictureKind::Predicted;
const B: PictureKind = PictureKind::Bidirectional;

// ---- video tests -------------------------------------------------------

#[test]
fn random_pictures_match_the_model() {
    for seed in 1..=12 {
        let stream = random_stream(seed, 40, 35, &[I, P, B, B, P, B, I, B, P]);
        check(&stream, usize::MAX, false);
    }
}

#[test]
fn full_size_pictures_match_the_model() {
    // Long skipped runs need the address escape code.
    for (seed, width, height) in [(100, 352, 288), (101, 176, 576), (102, 768, 128)] {
        let stream = random_stream(seed, width, height, &[I, P, B]);
        check(&stream, usize::MAX, false);
    }
}

#[test]
fn input_splits_and_restores_do_not_change_anything() {
    let stream = random_stream(77, 48, 32, &[I, P, B, P]);
    let whole = check(&stream, usize::MAX, false);
    assert!(same_state(&whole, &check(&stream, 1, false)));
    assert!(same_state(&whole, &check(&stream, 97, true)));
}

fn drain(video: &mut Video) -> Vec<Step> {
    drain_with(video, Video::step)
}

fn drain_with(video: &mut Video, decode: fn(&mut Video) -> Step) -> Vec<Step> {
    let mut steps = Vec::new();
    loop {
        let step = decode(video);
        if step == Step::NeedInput {
            return steps;
        }
        steps.push(step);
    }
}

fn reasons(steps: &[Step]) -> Vec<Skip> {
    steps
        .iter()
        .filter_map(|step| match step {
            Step::Skipped { reason, .. } => Some(*reason),
            _ => None,
        })
        .collect()
}

/// One picture whose every macroblock is flat.
fn flat(kind: PictureKind, dc: i32, count: usize) -> Coded {
    let block = Some(Block {
        dc,
        pairs: Vec::new(),
    });
    let mut macroblocks = vec![
        Macroblock {
            intra: true,
            blocks: core::array::from_fn(|_| block.clone()),
            ..Macroblock::default()
        };
        count
    ];
    macroblocks[0].slice = Some(1);
    Coded {
        kind,
        temporal: 0,
        vectors: [(false, 0); 2],
        macroblocks,
    }
}

#[test]
fn a_hand_assembled_intra_picture_decodes() {
    // 16 by 16 samples, one macroblock. Luminance DC +8 (size 4, code 110,
    // bits 1000) then three zero differences, chrominance zero differences.
    let mut w = Writer::default();
    write_sequence(&mut w, 16, 16, [None; 2]);
    w.start(0);
    w.put(0b0000_0000_0000_1000, 13 + 3);
    w.put(0, 13 + 1);
    w.start(1);
    for (value, count) in [
        (0b00001, 5),
        (0, 1),
        (1, 1),
        (1, 1),
        (0b110, 3),
        (0b1000, 4),
        (0b10, 2),
        (0b10010, 5),
        (0b10010, 5),
        (0b10010, 5),
        (0b0010, 4),
        (0b0010, 4),
    ] {
        w.put(value, count);
    }
    w.start(0xb7);
    let mut video = Video::new();
    assert_eq!(video.push(&w.bytes), w.bytes.len());
    assert_eq!(video.step(), Step::Sequence);
    let Step::Picture { decoded, shows } = video.step() else {
        panic!("no picture");
    };
    assert_eq!(
        (decoded.concealed, decoded.stream_offset, shows),
        (0, 12, false)
    );
    assert_eq!(video.step(), Step::Flush);
    let frame = video.shown().unwrap();
    assert!(frame.luma.iter().all(|&s| s == 136));
    assert!(frame.cb.iter().chain(frame.cr).all(|&s| s == 128));
    assert_eq!(video.step(), Step::End);
    let sequence = video.sequence().unwrap();
    assert_eq!(sequence.picture_rate(), Some((25, 1)));
    assert!(sequence.constrained);
}

#[test]
fn pictures_without_their_references_are_skipped() {
    let random = &mut Random(5);
    let mut w = Writer::default();
    write_picture(&mut w, &flat(I, 10, 1), 1, random);
    write_sequence(&mut w, 16, 16, [None; 2]);
    write_picture(&mut w, &flat(P, 10, 1), 1, random);
    write_picture(&mut w, &flat(I, 20, 1), 1, random);
    // Leading B pictures of an open group.
    write_picture(&mut w, &flat(B, 30, 1), 1, random);
    write_picture(&mut w, &flat(P, 40, 1), 1, random);
    // After an edit.
    write_group(&mut w, false, true);
    write_picture(&mut w, &flat(I, 50, 1), 1, random);
    write_picture(&mut w, &flat(B, 60, 1), 1, random);
    write_picture(&mut w, &flat(P, 70, 1), 1, random);
    write_picture(&mut w, &flat(B, 80, 1), 1, random);
    // Closed group at the start of a new sequence.
    w.start(0xb7);
    write_sequence(&mut w, 16, 16, [None; 2]);
    write_group(&mut w, true, false);
    write_picture(&mut w, &flat(I, 90, 1), 1, random);
    write_picture(&mut w, &flat(B, 100, 1), 1, random);
    // Not decoded: type 4, then a forbidden vector range.
    w.start(0);
    w.put(4 << 16, 29);
    w.start(0);
    w.put(2 << 16, 29);
    w.put(0, 5);
    // The closed group ends with its sequence, and so does its flag.
    w.start(0xb7);
    write_picture(&mut w, &flat(B, 110, 1), 1, random);
    write_picture(&mut w, &flat(I, 120, 1), 1, random);
    write_picture(&mut w, &flat(B, 130, 1), 1, random);
    // A change of size does the same.
    write_group(&mut w, true, false);
    write_picture(&mut w, &flat(I, 140, 1), 1, random);
    write_sequence(&mut w, 32, 16, [None; 2]);
    write_picture(&mut w, &flat(B, 150, 2), 2, random);
    w.start(0xb7);
    let mut video = Video::new();
    video.push(&w.bytes);
    let mut order = Vec::new();
    let mut skips = Vec::new();
    loop {
        match video.step() {
            Step::NeedInput => break,
            Step::Flush | Step::Picture { shows: true, .. } => {
                order.push(video.shown().unwrap().luma[0]);
            }
            Step::Skipped { reason, .. } => skips.push(reason),
            _ => {}
        }
    }
    assert_eq!(order, [20, 40, 50, 80, 70, 100, 90, 120, 140]);
    assert_eq!(
        skips,
        [
            Skip::NoSequence,
            Skip::MissingReference,
            Skip::MissingReference,
            Skip::BrokenLink,
            Skip::UnsupportedPicture,
            Skip::UnsupportedPicture,
            Skip::MissingReference,
            Skip::MissingReference,
            Skip::MissingReference,
        ]
    );
}

#[test]
fn sizes_outside_the_frame_stores_are_refused() {
    for (width, height, accepted) in [
        (352, 288, true),
        (768, 128, true),
        (784, 16, false),
        (352, 304, false),
        (0, 16, false),
        (16, 0, false),
    ] {
        let mut w = Writer::default();
        write_sequence(&mut w, width, height, [None; 2]);
        w.start(0xb7);
        let mut video = Video::new();
        video.push(&w.bytes);
        let steps = drain(&mut video);
        assert_eq!(steps[0] == Step::Sequence, accepted, "{width}x{height}");
        assert_eq!(reasons(&steps).is_empty(), accepted);
        assert_eq!(video.sequence().is_some(), accepted);
    }
}

#[test]
fn invalid_out_of_band_formats_leave_the_prediction_chain_untouched() {
    let mut w = Writer::default();
    write_sequence(&mut w, 16, 16, [None; 2]);
    write_picture(&mut w, &flat(I, 100, 1), 1, &mut Random(42));
    w.start(0xb7);
    let mut video = Video::new();
    video.push(&w.bytes);
    assert_eq!(video.step(), Step::Sequence);
    assert!(matches!(video.step(), Step::Picture { shows: false, .. }));
    let before = restore(&video);
    for (width, height, rate) in [
        (0, 16, 5),
        (16, 0, 5),
        (784, 16, 5),
        (352, 304, 5),
        (16, 16, 0),
        (16, 16, 9),
    ] {
        assert!(!video.begin_sequence(width, height, rate));
        assert!(same_state(&video, &before));
    }
    assert_eq!(video.step(), Step::Flush);
    assert_eq!(video.shown().unwrap().luma, [100; 256]);
}

#[test]
fn out_of_band_format_replaces_matrices_and_survives_restore_mid_picture() {
    let random = &mut Random(43);
    let mut w = Writer::default();
    write_sequence(&mut w, 16, 16, [Some(&[29; 64]), Some(&[30; 64])]);
    write_group(&mut w, true, false);
    write_picture(&mut w, &flat(I, 10, 1), 1, random);
    write_picture(&mut w, &flat(P, 20, 1), 1, random);
    let restart = w.bytes.len();
    write_picture(&mut w, &flat(P, 30, 1), 1, random);
    let intra = w.bytes.len();
    write_picture(&mut w, &flat(I, 40, 1), 1, random);
    let split = w.bytes.len();
    w.start(0xb7);

    let mut video = Video::new();
    video.push(&w.bytes[..split]);
    assert_eq!(video.step(), Step::Sequence);
    assert_eq!(video.sequence().unwrap().intra_matrix, [29; 64]);
    assert_eq!(video.sequence().unwrap().inter_matrix, [30; 64]);
    assert!(matches!(video.step(), Step::Picture { shows: false, .. }));
    assert!(matches!(video.step(), Step::Picture { shows: true, .. }));
    assert!(video.group().closed);
    assert!(video.shown().is_some());
    assert!(video.begin_sequence(16, 16, 5));
    assert_eq!(video.stream_offset(), restart as u64);
    assert_eq!(video.buffered(), split - restart);
    assert!(video.shown().is_none());
    assert!(!video.group().closed);
    let sequence = video.sequence().unwrap();
    assert_eq!(sequence.intra_matrix, DEFAULT_INTRA);
    assert_eq!(sequence.inter_matrix, DEFAULT_INTER);
    assert_eq!(sequence.picture_rate(), Some((30, 1)));
    assert_eq!(reasons(&[video.step()]), [Skip::MissingReference]);
    assert_eq!(video.step(), Step::NeedInput);
    let mut copy = restore(&video);
    for v in [&mut video, &mut copy] {
        v.push(&w.bytes[split..]);
        let Step::Picture {
            decoded,
            shows: false,
        } = v.step()
        else {
            panic!("expected a fresh reference");
        };
        assert_eq!(decoded.stream_offset, intra as u64);
        assert_eq!(v.step(), Step::Flush);
        assert_eq!(v.shown().unwrap().luma, [40; 256]);
        assert_eq!(v.step(), Step::End);
    }
    assert!(same_state(&video, &copy));
}

#[test]
fn a_change_of_size_flushes_the_old_picture_first() {
    let random = &mut Random(6);
    let mut w = Writer::default();
    write_sequence(&mut w, 16, 16, [None; 2]);
    write_picture(&mut w, &flat(I, 10, 1), 1, random);
    write_sequence(&mut w, 32, 16, [None; 2]);
    write_picture(&mut w, &flat(P, 20, 2), 2, random);
    write_picture(&mut w, &flat(I, 30, 2), 2, random);
    w.start(0xb7);
    let mut video = Video::new();
    video.push(&w.bytes);
    assert_eq!(video.step(), Step::Sequence);
    assert!(matches!(video.step(), Step::Picture { .. }));
    assert_eq!(video.step(), Step::Flush);
    assert_eq!(video.shown().unwrap().luma, [10; 256]);
    assert_eq!(video.step(), Step::Sequence);
    assert!(video.shown().is_none());
    assert_eq!(reasons(&[video.step()]), [Skip::MissingReference]);
    assert!(matches!(video.step(), Step::Picture { shows: false, .. }));
    assert_eq!(video.step(), Step::Flush);
    assert_eq!(video.shown().unwrap().luma, [30; 512]);
}

#[test]
fn lost_macroblocks_are_concealed() {
    let random = &mut Random(8);
    let mut w = Writer::default();
    write_sequence(&mut w, 32, 32, [None; 2]);
    let mut first = flat(I, 200, 4);
    // Only the first slice, two macroblocks, is sent.
    first.macroblocks.truncate(2);
    write_picture(&mut w, &first, 2, random);
    let mut second = flat(P, 90, 4);
    second.macroblocks.truncate(1);
    write_picture(&mut w, &second, 2, random);
    w.start(0xb7);
    let mut video = Video::new();
    video.push(&w.bytes);
    assert_eq!(video.step(), Step::Sequence);
    assert!(matches!(video.step(), Step::Picture { decoded, .. } if decoded.concealed == 2));
    assert!(matches!(
        video.step(),
        Step::Picture { decoded, shows: true } if decoded.concealed == 3
    ));
    let frame = video.shown().unwrap();
    assert_eq!(
        (frame.luma[0], frame.luma[16 * 32], frame.cb[8 * 16]),
        (200, 16, 128)
    );
    assert_eq!(video.step(), Step::Flush);
    let frame = video.shown().unwrap();
    assert_eq!(
        (frame.luma[0], frame.luma[16], frame.luma[16 * 32]),
        (90, 200, 16)
    );
}

#[test]
fn recovery_after_a_damaged_reference_survives_restore_until_the_next_intra() {
    let random = &mut Random(38);
    for kind in [I, P] {
        let mut w = Writer::default();
        write_sequence(&mut w, 32, 16, [None; 2]);
        write_picture(&mut w, &flat(I, 10, 2), 2, random);
        write_picture(&mut w, &flat(P, 30, 2), 2, random);
        let offset = w.bytes.len() as u64;
        // Only half of the new reference arrives. Its first macroblock
        // overwrites part of the store that held the first I picture.
        write_picture(&mut w, &flat(kind, 90, 1), 2, random);
        write_picture(&mut w, &flat(P, 40, 2), 2, random);
        write_picture(&mut w, &flat(B, 50, 2), 2, random);
        write_picture(&mut w, &flat(I, 60, 2), 2, random);
        write_picture(&mut w, &flat(B, 70, 2), 2, random);
        write_picture(&mut w, &flat(P, 80, 2), 2, random);
        w.start(0xb7);

        let step = |v: &mut Video| v.step_or_hold(Reference::Earlier);
        let mut video = Video::new();
        video.push(&w.bytes);
        assert_eq!(step(&mut video), Step::Sequence);
        assert!(matches!(
            step(&mut video),
            Step::Picture { shows: false, .. }
        ));
        assert!(matches!(
            step(&mut video),
            Step::Picture { shows: true, .. }
        ));
        assert_eq!(video.shown().unwrap().luma, [10; 512]);
        assert_eq!(
            step(&mut video),
            Step::Skipped {
                reason: Skip::DamagedPicture(kind),
                stream_offset: offset,
            }
        );
        let mut copy = restore(&video);
        assert!(same_state(&video, &copy));
        for v in [&mut video, &mut copy] {
            for _ in 0..2 {
                assert_eq!(reasons(&[step(v)]), [Skip::MissingReference]);
                assert_eq!(v.shown().unwrap().luma, [30; 512]);
            }
            assert!(matches!(step(v), Step::Picture { shows: false, .. }));
            assert_eq!(reasons(&[step(v)]), [Skip::MissingReference]);
            assert!(matches!(step(v), Step::Picture { shows: true, .. }));
            assert_eq!(v.shown().unwrap().luma, [60; 512]);
            assert_eq!(step(v), Step::Flush);
            assert_eq!(v.shown().unwrap().luma, [80; 512]);
            assert_eq!(step(v), Step::End);
        }
        assert!(same_state(&video, &copy));
    }
}

fn write_average_b(w: &mut Writer, random: &mut Random) {
    let mut predicted = flat(B, 0, 1);
    predicted.macroblocks[0] = Macroblock {
        slice: Some(1),
        forward: Some([0; 2]),
        backward: Some([0; 2]),
        ..Macroblock::default()
    };
    write_picture(w, &predicted, 1, random);
}

#[test]
fn damaged_b_holds_either_reference_and_preserves_both_predictions() {
    let random = &mut Random(39);
    let mut w = Writer::default();
    write_sequence(&mut w, 16, 16, [None; 2]);
    write_picture(&mut w, &flat(I, 20, 1), 1, random);
    write_picture(&mut w, &flat(P, 80, 1), 1, random);
    write_picture(&mut w, &flat(B, 90, 1), 1, random);
    write_picture(&mut w, &flat(B, 100, 1), 1, random);
    // Scale zero is illegal even though the previous slice filled the frame.
    w.start(1);
    w.put(0, 8);
    write_average_b(&mut w, random);
    w.start(0xb7);
    for (nearest, sample) in [(Reference::Earlier, 20), (Reference::Later, 80)] {
        let mut video = Video::new();
        video.push(&w.bytes);
        assert_eq!(video.step_or_hold(nearest), Step::Sequence);
        for _ in 0..3 {
            assert!(matches!(video.step_or_hold(nearest), Step::Picture { .. }));
        }
        assert_eq!(video.shown().unwrap().luma, [90; 256]);
        assert_eq!(
            reasons(&[video.step_or_hold(nearest)]),
            [Skip::DamagedPicture(B)]
        );
        assert_eq!(video.shown().unwrap().luma, [sample; 256]);
        assert!(matches!(
            video.step_or_hold(nearest),
            Step::Picture { shows: true, .. }
        ));
        assert_eq!(video.shown().unwrap().luma, [50; 256]);
        assert_eq!(video.step_or_hold(nearest), Step::Flush);
        assert_eq!(video.shown().unwrap().luma, [80; 256]);
        assert_eq!(video.step_or_hold(nearest), Step::End);
    }
}

#[test]
fn deferred_pictures_resume_identically_after_restore() {
    let stream = random_stream(46, 48, 32, &[I, P, B, P, B]);
    let mut video = Video::new();
    video.push(&stream.bytes);
    assert_eq!(video.step(), Step::Sequence);
    let mut normal = restore(&video);
    for kind in [I, P, B, P, B] {
        let expected = normal.step_or_hold(Reference::Later);
        let Step::Picture { decoded, .. } = expected else {
            panic!("expected {kind:?}, got {expected:?}");
        };
        assert_eq!(decoded.kind, kind);
        // The first picture follows a group header. A retry must find
        // the picture's own offset even after consuming that header.
        let deferred = Step::Deferred {
            stream_offset: decoded.stream_offset,
        };
        let defer = |v: &mut Video| {
            v.step_or_hold_with(Reference::Later, |info| {
                assert_eq!(*info, decoded);
                PictureAction::Defer
            })
        };
        assert_eq!(defer(&mut video), deferred);
        assert_eq!(video.stream_offset(), decoded.stream_offset);
        let mut copy = restore(&video);
        assert_eq!(defer(&mut copy), deferred);
        assert!(same_state(&video, &copy));
        video = copy;
        assert_eq!(video.step_or_hold(Reference::Later), expected);
        assert!(same_state(&video, &normal));
    }
    assert_eq!(video.step(), Step::Flush);
    assert_eq!(video.step(), Step::End);
}

#[test]
fn discarding_a_b_preserves_the_shown_b_and_both_predictors() {
    let random = &mut Random(47);
    let mut w = Writer::default();
    write_sequence(&mut w, 16, 16, [None; 2]);
    write_picture(&mut w, &flat(I, 20, 1), 1, random);
    write_picture(&mut w, &flat(P, 80, 1), 1, random);
    write_picture(&mut w, &flat(B, 90, 1), 1, random);
    let offset = w.bytes.len() as u64;
    write_picture(&mut w, &flat(B, 100, 1), 1, random);
    let next = w.bytes.len() as u64;
    write_average_b(&mut w, random);
    w.start(0xb7);

    let mut video = Video::new();
    video.push(&w.bytes);
    let skip_b = |v: &mut Video| v.step_or_hold_with(Reference::Later, |_| PictureAction::SkipB);
    assert_eq!(skip_b(&mut video), Step::Sequence);
    for kind in [I, P] {
        assert!(
            matches!(skip_b(&mut video), Step::Picture { decoded, .. } if decoded.kind == kind)
        );
    }
    assert!(matches!(video.step(), Step::Picture { .. }));
    assert_eq!(video.shown().unwrap().luma, [90; 256]);
    assert_eq!(
        skip_b(&mut video),
        Step::Skipped {
            reason: Skip::DiscardedB,
            stream_offset: offset,
        }
    );
    assert_eq!(video.stream_offset(), next);
    assert_eq!(video.shown().unwrap().luma, [90; 256]);
    assert!(matches!(
        video.step_or_hold(Reference::Later),
        Step::Picture { .. }
    ));
    assert_eq!(video.shown().unwrap().luma, [50; 256]);
    assert_eq!(video.step(), Step::Flush);
    assert_eq!(video.shown().unwrap().luma, [80; 256]);
    assert_eq!(video.step(), Step::End);
}

#[test]
fn malformed_picture_headers_preserve_the_known_prediction_role() {
    let random = &mut Random(40);
    let mut w = Writer::default();
    write_sequence(&mut w, 16, 16, [None; 2]);
    write_group(&mut w, true, false);
    write_picture(&mut w, &flat(I, 55, 1), 1, random);
    w.start(0);
    w.start(0xb4); // No coding type to identify a reference or a B picture.
    for kind in [B, P] {
        w.start(0);
        w.put(kind as u32, 13); // No vbv_delay or vector fields.
    }
    write_picture(&mut w, &flat(P, 99, 1), 1, random);
    w.start(0xb7);
    let mut video = Video::new();
    video.push(&w.bytes);
    let mut step = || video.step_or_hold(Reference::Earlier);
    assert_eq!(step(), Step::Sequence);
    assert!(matches!(step(), Step::Picture { .. }));
    assert_eq!(reasons(&[step()]), [Skip::UnsupportedPicture]);
    assert_eq!(reasons(&[step()]), [Skip::DamagedPicture(B)]);
    assert_eq!(reasons(&[step()]), [Skip::DamagedPicture(P)]);
    assert_eq!(reasons(&[step()]), [Skip::MissingReference]);
    assert_eq!(step(), Step::End);
    assert_eq!(video.shown().unwrap().luma, [55; 256]);
}

#[test]
fn sequence_error_rejection_is_opt_in_and_independent_of_chunking() {
    let random = &mut Random(41);
    let mut w = Writer::default();
    write_sequence(&mut w, 16, 16, [None; 2]);
    write_picture(&mut w, &flat(I, 90, 1), 1, random);
    w.start(0xb4);
    let next = w.bytes.len();
    write_picture(&mut w, &flat(I, 40, 1), 1, random);
    w.start(0xb7);
    let mut ordinary = Video::new();
    ordinary.push(&w.bytes);
    assert_eq!(ordinary.step(), Step::Sequence);
    assert!(matches!(
        ordinary.step(),
        Step::Picture { shows: false, .. }
    ));
    assert!(matches!(ordinary.step(), Step::Picture { shows: true, .. }));
    assert_eq!(ordinary.shown().unwrap().luma, [90; 256]);

    let decode = |split| {
        let mut video = Video::new();
        let mut steps = Vec::new();
        for part in w.bytes.chunks(split) {
            video.push(part);
            loop {
                let step = video.step_or_hold(Reference::Later);
                if step == Step::NeedInput {
                    break;
                }
                if matches!(step, Step::Skipped { .. }) {
                    assert!(video.shown().is_none());
                }
                steps.push(step);
            }
        }
        (video, steps)
    };
    let (a, steps) = decode(1);
    let (b, whole) = decode(w.bytes.len());
    assert_eq!(steps, whole);
    assert!(same_state(&a, &b));
    assert!(matches!(
        steps.as_slice(),
        [
            Step::Sequence,
            Step::Skipped { reason: Skip::DamagedPicture(I), stream_offset: 12 },
            Step::Picture { decoded, shows: false },
            Step::Flush,
            Step::End,
        ] if decoded.stream_offset == next as u64
    ));
    assert_eq!(a.shown().unwrap().luma, [40; 256]);
}

#[test]
fn an_endless_picture_is_dropped() {
    let random = &mut Random(9);
    let mut w = Writer::default();
    write_sequence(&mut w, 16, 16, [None; 2]);
    w.start(0);
    w.bytes.resize(3 * CODED_BYTES, 0x55);
    write_picture(&mut w, &flat(I, 10, 1), 1, random);
    w.start(0xb7);
    let mut video = Video::new();
    let mut input = w.bytes.as_slice();
    let mut steps = Vec::new();
    while !input.is_empty() {
        input = &input[video.push(input)..];
        steps.extend(drain(&mut video));
    }
    assert_eq!(reasons(&steps), [Skip::TooLarge]);
    assert_eq!(steps.last(), Some(&Step::End));
    assert_eq!(video.shown().unwrap().luma, [10; 256]);
}

fn check_damaged_streams(decode: fn(&mut Video) -> Step) {
    let clean = random_stream(55, 48, 48, &[I, P, B, P, B]).bytes;
    let random = &mut Random(1234);
    for _ in 0..60 {
        let mut bytes = clean.clone();
        for _ in 0..=random.below(20) {
            let at = random.below(bytes.len() as u32) as usize;
            bytes[at] ^= 1 << random.below(8);
        }
        let run = |chunk: usize| {
            let mut video = Video::new();
            let mut steps = Vec::new();
            for part in bytes.chunks(chunk) {
                assert_eq!(video.push(part), part.len());
                steps.extend(drain_with(&mut video, decode));
                Video::validate(&state_of(&video), &()).unwrap();
            }
            (video, steps)
        };
        let (a, steps) = run(4096);
        let (b, others) = run(333);
        assert_eq!(steps, others);
        assert!(same_state(&a, &b));
    }
}

#[test]
fn damaged_streams_stay_deterministic_and_valid() {
    check_damaged_streams(Video::step);
}

#[test]
fn damaged_stream_recovery_is_deterministic_and_valid() {
    check_damaged_streams(|video| video.step_or_hold(Reference::Earlier));
    check_damaged_streams(|video| video.step_or_hold(Reference::Later));
}

#[test]
fn reset_returns_to_the_cold_state() {
    let mut video = check(&random_stream(3, 32, 32, &[I, P]), usize::MAX, false);
    assert!(!same_state(&video, &Video::new()));
    video.reset();
    assert!(same_state(&video, &Video::new()));
}

#[test]
fn state_layouts_are_locked() {
    file::assert_locked_layout(Video::CHUNK, Video::VERSION, file::layout::<VideoState>());
}

// ---- system stream -----------------------------------------------------

fn stamp(w: &mut Writer, tag: u32, value: u64) {
    w.put(tag, 4);
    w.put((value >> 30) as u32, 3);
    w.put(1, 1);
    w.put((value >> 15 & 0x7fff) as u32, 15);
    w.put(1, 1);
    w.put((value & 0x7fff) as u32, 15);
    w.put(1, 1);
}

fn packet(w: &mut Writer, stream: u8, header: &[u8], data: &[u8]) {
    w.start(stream);
    w.put((header.len() + data.len()) as u32, 16);
    w.bytes.extend_from_slice(header);
    w.bytes.extend_from_slice(data);
}

#[derive(Debug, PartialEq, Eq)]
enum Seen {
    Pack(u64, u32),
    Packet(u8, Option<u64>, Option<u64>),
    Data(u8, Vec<u8>),
    End,
    Malformed,
}

fn demultiplex(input: &[u8], chunk: usize) -> Vec<Seen> {
    let mut demultiplexer = Demultiplexer::new();
    let mut seen = Vec::new();
    for mut part in input.chunks(chunk) {
        while !part.is_empty() {
            let (count, event) = demultiplexer.next(part);
            part = &part[count..];
            // The state survives a round trip after every event.
            let mut bytes = Bytes(Vec::new());
            demultiplexer.put_file(&mut bytes);
            demultiplexer = Demultiplexer::new();
            demultiplexer.get_file(&mut bytes.0.as_slice()).unwrap();
            demultiplexer.validate().unwrap();
            match event {
                None => assert!(part.is_empty()),
                Some(Event::Pack {
                    clock_reference,
                    mux_rate,
                }) => seen.push(Seen::Pack(clock_reference, mux_rate)),
                Some(Event::Packet {
                    stream,
                    presentation,
                    decoding,
                }) => seen.push(Seen::Packet(stream, presentation, decoding)),
                Some(Event::Payload { stream, data }) => match seen.last_mut() {
                    Some(Seen::Data(last, all)) if *last == stream => all.extend(data),
                    _ => seen.push(Seen::Data(stream, data.to_vec())),
                },
                Some(Event::End) => seen.push(Seen::End),
                Some(Event::Malformed) => seen.push(Seen::Malformed),
            }
        }
    }
    seen
}

#[test]
fn system_stream_is_split_into_packets() {
    const CLOCK: u64 = 0x1_2345_6789;
    let mut w = Writer::default();
    w.start(0xba);
    stamp(&mut w, 0b0010, CLOCK);
    w.put(1, 1);
    w.put(3528, 22);
    w.put(1, 1);
    // A system header can contain anything but a start code.
    packet(&mut w, 0xbb, &[], &[0x80, 1, 2, 3, 4, 5]);
    packet(
        &mut w,
        0xe0,
        &[0xff, 0xff, 0x60, 0x2e, 0x0f],
        &[0, 0, 1, 0xb3],
    );
    let mut one = Writer::default();
    stamp(&mut one, 0b0010, 90_000);
    packet(&mut w, 0xc0, &one.bytes, b"audio");
    let mut both = Writer::default();
    stamp(&mut both, 0b0011, 0x1_ffff_ffff);
    stamp(&mut both, 0b0001, 1);
    packet(&mut w, 0xe0, &both.bytes, b"video");
    packet(&mut w, 0xbf, &[], b"\xffprivate");
    packet(&mut w, 0xbe, &[0x0f], b"");
    w.start(0xb9);
    let expected = [
        Seen::Pack(CLOCK, 3528),
        Seen::Packet(0xe0, None, None),
        Seen::Data(0xe0, vec![0, 0, 1, 0xb3]),
        Seen::Packet(0xc0, Some(90_000), None),
        Seen::Data(0xc0, b"audio".to_vec()),
        Seen::Packet(0xe0, Some(0x1_ffff_ffff), Some(1)),
        Seen::Data(0xe0, b"video".to_vec()),
        Seen::Packet(0xbf, None, None),
        Seen::Data(0xbf, b"\xffprivate".to_vec()),
        Seen::Packet(0xbe, None, None),
        Seen::End,
    ];
    for chunk in [1, 2, 7, usize::MAX] {
        assert_eq!(demultiplex(&w.bytes, chunk), expected);
    }
}

#[test]
fn malformed_system_headers_are_reported_and_passed_over() {
    let good = |w: &mut Writer| packet(w, 0xe0, &[0x0f], b"ok");
    let bad: [&dyn Fn(&mut Writer); 6] = [
        // Program stream pack header of ISO/IEC 13818-1.
        &|w| {
            w.start(0xba);
            w.bytes.extend_from_slice(&[0x44, 0, 4, 0, 4, 1, 1, 0x89]);
        },
        &|w| packet(w, 0xe0, &[0xff; 17], &[0x0f]),
        &|w| packet(w, 0xe0, &[0x80, 0x80], &[]),
        &|w| packet(w, 0xe0, &[], &[]),
        // Shorter than its own time stamp.
        &|w| packet(w, 0xe0, &[0x21, 0, 1], &[]),
        // A marker bit is 0.
        &|w| packet(w, 0xe0, &[0x20, 0, 1, 0, 1], &[]),
    ];
    for bad in bad {
        let mut w = Writer::default();
        bad(&mut w);
        good(&mut w);
        assert_eq!(
            demultiplex(&w.bytes, 3),
            [
                Seen::Malformed,
                Seen::Packet(0xe0, None, None),
                Seen::Data(0xe0, b"ok".to_vec()),
            ]
        );
    }
}

#[test]
fn a_multiplexed_video_stream_decodes() {
    let stream = random_stream(21, 48, 32, &[I, P, B]);
    let mut w = Writer::default();
    for part in stream.bytes.chunks(500) {
        packet(&mut w, 0xe0, &[0x0f], part);
        packet(&mut w, 0xc0, &[0x0f], &[0xaa; 40]);
    }
    let mut demultiplexer = Demultiplexer::new();
    let mut video = Vec::new();
    let mut input = w.bytes.as_slice();
    while !input.is_empty() {
        let (count, event) = demultiplexer.next(input);
        input = &input[count..];
        if let Some(Event::Payload { stream: 0xe0, data }) = event {
            video.extend_from_slice(data);
        }
    }
    check(
        &Stream {
            bytes: video,
            expected: stream.expected,
        },
        2324,
        false,
    );
}
