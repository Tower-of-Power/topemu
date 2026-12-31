// SPDX-License-Identifier: MPL-2.0
//! Generated `PowerVR2` scenes.

#![allow(dead_code)] // Each test crate uses a part of this module.
#![allow(clippy::cast_precision_loss)] // Small whole numbers.

use top_pvr2::scene::{Registers, Snapshot};
use top_pvr2_format::texture::{SIZE, view32_to_view64};

const PARAMETERS: u32 = 0x0010_0000;
const REGIONS: u32 = 0x0000_1000;
const LISTS: u32 = 0x0004_0000;
const FRAME: u32 = 0x0030_0000;
const EMPTY: u32 = 0x8000_0000;

/// A fixed pseudo-random sequence.
pub struct Rng(u64);

impl Rng {
    pub fn new(seed: u32) -> Self {
        Self(u64::from(seed).wrapping_mul(0x9E37_79B9_7F4A_7C15) | 1)
    }

    pub fn word(&mut self) -> u32 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        (self.0 >> 32) as u32
    }

    pub fn below(&mut self, limit: u32) -> u32 {
        self.word() % limit
    }

    fn chance(&mut self, percent: u32) -> bool {
        self.below(100) < percent
    }

    /// A number from `low` up to `high`, sometimes a whole one.
    fn number(&mut self, low: f32, high: f32) -> f32 {
        let value = low + (high - low) * (self.below(1 << 20) as f32 / (1 << 20) as f32);
        if self.chance(40) {
            value.round()
        } else {
            value
        }
    }

    /// The depth of a flat primitive. Few values, so that many are equal.
    fn flat_depth(&mut self) -> f32 {
        [0.25, 0.5, 0.75, 1.0][self.below(4) as usize]
    }
}

/// Memory and registers of one frame.
pub struct Scene {
    pub memory: Vec<u8>,
    pub palette: Box<[u32; 1024]>,
    pub fog_table: Box<[u32; 128]>,
    pub registers: Registers,
    parameters: u32,
    lists: u32,
}

impl Scene {
    pub fn snapshot(&self) -> Snapshot<'_> {
        Snapshot {
            memory: &self.memory,
            palette: &self.palette,
            fog_table: &self.fog_table,
            registers: self.registers,
        }
    }

    fn put(&mut self, address: u32, word: u32) {
        let place = view32_to_view64(address) as usize;
        self.memory[place..place + 4].copy_from_slice(&word.to_le_bytes());
    }

    fn new(rng: &mut Rng, columns: u32, rows: u32) -> Self {
        // Every texture address has something in it.
        let mut memory = vec![0; SIZE as usize];
        for bytes in memory.chunks_exact_mut(4) {
            bytes.copy_from_slice(&rng.word().to_le_bytes());
        }
        let mut palette = Box::new([0; 1024]);
        palette.fill_with(|| rng.word());
        let mut fog_table = Box::new([0; 128]);
        fog_table.fill_with(|| rng.word());
        let limits = |size: u32| (32 * size - 1) << 16;
        let registers = Registers {
            param_base: PARAMETERS,
            region_base: REGIONS,
            shadow_scale: rng.below(512),
            cull: rng.number(0.0, 4.0).to_bits(),
            param_config: 1 << 21,
            half_offset: rng.below(8),
            background_depth: rng.number(0.0, 0.3).to_bits(),
            background_tag: 1 << 24,
            texture_control: rng.below(32),
            palette_control: rng.below(4),
            fog_table_colour: rng.word(),
            fog_vertex_colour: rng.word(),
            fog_density: rng.below(256) << 8 | rng.below(12).wrapping_sub(4) & 0xFF,
            clamp_max: rng.word() | 0x8080_8080,
            clamp_min: rng.word() & 0x7F7F_7F7F,
            alpha_reference: rng.below(256),
            write_control: 6,
            write_stride: 4 * columns * 32 / 8,
            write_start: [FRAME, FRAME],
            clip_x: limits(columns),
            clip_y: limits(rows),
            scaler: 0x400,
            ..Registers::default()
        };
        Self {
            memory,
            palette,
            fog_table,
            registers,
            // The first block is the background.
            parameters: 0,
            lists: LISTS,
        }
    }

    /// Stores a block of parameters and returns its object list entry without
    /// the kind and the count.
    fn block(&mut self, words: &[u32], skip: u32, shadow: bool) -> u32 {
        let start = self.parameters;
        for &word in words {
            self.put(PARAMETERS + 4 * self.parameters, word);
            self.parameters += 1;
        }
        u32::from(shadow) << 24 | skip << 21 | start
    }

    /// Stores object lists and returns the pointer for a region entry.
    fn list(&mut self, entries: &[u32]) -> u32 {
        if entries.is_empty() {
            return EMPTY;
        }
        let start = self.lists;
        for &entry in entries.iter().chain([&0xF000_0000]) {
            self.put(self.lists, entry);
            self.lists += 4;
        }
        start
    }

    /// Scenes of the kind that a game sends, with every mode at random.
    pub fn ordinary(rng: &mut Rng) -> Self {
        let mut scene = Self::new(rng, 3, 2);
        let background = scene.polygon(rng, Kind::Strip, [0.0, 96.0], false, ALWAYS);
        assert_eq!(background & 0x001F_FFFF, 0);
        scene.registers.background_tag = (background >> 21 & 7) << 24;
        let tiles = [0, 1, 2, 3, 4, 5].map(|n| [n % 3, n / 3]);
        let mut regions = Vec::new();
        for (n, [x, y]) in tiles.into_iter().enumerate() {
            let passes = if rng.chance(25) { 2 } else { 1 };
            for pass in 0..passes {
                let mut lists = [EMPTY; 5];
                for (list, most) in [(0, 6), (2, 14), (4, 6)] {
                    let entries: Vec<u32> = (0..rng.below(most))
                        .map(|_| {
                            let kind = rng.kind();
                            let shadow = rng.chance(40);
                            scene.polygon(rng, kind, [-20.0, 116.0], shadow, 0)
                        })
                        .collect();
                    lists[list] = scene.list(&entries);
                }
                for list in [1, 3] {
                    let entries: Vec<u32> = (0..rng.below(3)).map(|_| scene.volume(rng)).collect();
                    lists[list] = scene.list(&entries);
                }
                let mut control = y << 8 | x << 2;
                if n == tiles.len() - 1 && pass == passes - 1 {
                    control |= 1 << 31;
                }
                if pass == 1 {
                    control |= 1 << 30;
                }
                if rng.chance(30) {
                    control |= 1 << 29;
                }
                if passes == 2 && pass == 0 && rng.chance(70) {
                    control |= 1 << 28;
                }
                regions.push(control);
                regions.extend(lists);
            }
        }
        for (n, word) in (0..).zip(regions) {
            scene.put(REGIONS + 4 * n, word);
        }
        scene
    }

    /// Fills the memory from the region array on with entries that each write a
    /// picture of the first tile. None of them is the last.
    pub fn flood(&mut self) {
        for entry in 0..(SIZE - REGIONS) / 24 {
            for (n, word) in [0, EMPTY, EMPTY, EMPTY, EMPTY, EMPTY]
                .into_iter()
                .enumerate()
            {
                self.put(REGIONS + 24 * entry + 4 * n as u32, word);
            }
        }
    }

    /// Like [`Self::ordinary`], then with random words over a part of the
    /// parameters and the registers.
    pub fn hostile(rng: &mut Rng) -> Self {
        let mut scene = Self::ordinary(rng);
        for word in 0..scene.parameters {
            if rng.chance(12) {
                let value = match rng.below(5) {
                    0 => rng.word(),
                    1 => rng.word() & 0x80FF_FFFF,
                    2 => 0x7F80_0000 | rng.word() & 0x8000_0001,
                    3 => rng.word() & 0x8000_0000,
                    _ => rng.word() & 0x83FF_FFFF | 0x3C00_0000,
                };
                scene.put(PARAMETERS + 4 * word, value);
            }
        }
        scene.registers.fog_density = rng.word();
        scene.registers.cull = rng.word();
        if rng.chance(30) {
            scene.registers.background_depth = rng.word() | 0x0080_0000;
        }
        scene.registers.background_tag = rng.word() & 0x0F00_0007;
        scene.registers.palette_control = 3;
        scene
    }

    fn polygon(
        &mut self,
        rng: &mut Rng,
        kind: Kind,
        [low, high]: [f32; 2],
        shadow: bool,
        fixed: u32,
    ) -> u32 {
        let mut isp = rng.word() & 0x01D0_0000 | fixed;
        if rng.chance(75) {
            isp |= 1 << 25;
        }
        if fixed == 0 {
            // Greater or equal and always are the usual tests.
            let compare = [6, 6, 6, 7, 4, rng.below(8)][rng.below(6) as usize];
            isp |= compare << 29 | rng.below(4) << 27;
            isp |= u32::from(rng.chance(20)) << 26;
        }
        let textured = isp >> 25 & 1;
        let skip = if textured == 0 {
            1
        } else {
            3 - (isp >> 22 & 1) + (isp >> 24 & 1)
        };
        let both = shadow && self.registers.two_volumes();
        let sets = if both { 2 } else { 1 };
        let mut words = vec![isp];
        for _ in 0..sets {
            // Sides up to 128 texels.
            words.push(rng.word() & 0xFFFF_FFDB & !(1 << 12));
            words.push(rng.word() & 0xFFF8_FFFF);
        }
        let blocks = if matches!(kind, Kind::Strip) {
            1
        } else {
            kind.count()
        };
        let vertices = match kind {
            Kind::Strip => 8,
            Kind::Triangles(_) => 3,
            Kind::Quads(_) => 4,
        };
        let header = words.clone();
        for block in 0..blocks {
            if block > 0 {
                words.extend(&header);
            }
            let flat = rng.chance(50).then(|| rng.flat_depth());
            let start = [rng.number(low, high), rng.number(low, high)];
            for vertex in 0..vertices {
                let [mut x, mut y] = [0; 2].map(|_: u32| rng.number(low, high));
                if matches!(kind, Kind::Quads(_)) {
                    // A rectangle, so that the fourth corner fits.
                    let size = [40.0, 24.0];
                    x = start[0]
                        + if vertex == 1 || vertex == 2 {
                            size[0]
                        } else {
                            0.0
                        };
                    y = start[1] + if vertex >= 2 { size[1] } else { 0.0 };
                }
                let depth = flat.unwrap_or_else(|| rng.number(0.05, 1.5).max(0.01));
                words.extend([x, y, depth].map(f32::to_bits));
                for _ in 0..sets {
                    if textured == 1 {
                        let uv = [0; 2].map(|_: u32| rng.number(-2.0, 3.0).to_bits());
                        if isp >> 22 & 1 == 1 {
                            words.push(uv[0] & 0xFFFF_0000 | uv[1] >> 16);
                        } else {
                            words.extend(uv);
                        }
                    }
                    words.push(rng.word());
                    if textured & isp >> 24 & 1 == 1 {
                        words.push(rng.word());
                    }
                }
            }
        }
        self.block(&words, skip, shadow) | kind.bits(rng)
    }

    /// A closed volume of a few triangles whose last one ends it.
    fn volume(&mut self, rng: &mut Rng) -> u32 {
        let count = 1 + rng.below(4);
        let mut words = Vec::new();
        for n in 0..count {
            let instruction = if n + 1 == count { 1 + rng.below(2) } else { 0 };
            words.extend([instruction << 29 | rng.below(4) << 27, 0, 0]);
            let flat = rng.chance(40).then(|| rng.flat_depth());
            for _ in 0..3 {
                words.push(rng.number(-20.0, 116.0).to_bits());
                words.push(rng.number(-20.0, 90.0).to_bits());
                let depth = flat.unwrap_or_else(|| rng.number(0.05, 1.5));
                words.push(depth.to_bits());
            }
        }
        self.block(&words, 0, false) | 4 << 29 | (count - 1) << 25
    }

    /// A 640 by 480 frame with `layers` translucent and as many opaque
    /// textured rectangles over each part of the screen.
    pub fn crowded(rng: &mut Rng, layers: u32) -> Self {
        let mut scene = Self::new(rng, 20, 15);
        scene.registers.background_tag = 1 << 24;
        scene.registers.shadow_scale = 0x180;
        scene.registers.cull = 0;
        scene.block(&[7 << 29, 1 << 29 | 2 << 22, 0], 1, false);
        for corner in [[0.0, 0.0], [640.0, 0.0], [0.0, 480.0_f32]] {
            let [x, y] = corner.map(f32::to_bits);
            scene.block(&[x, y, 0.01_f32.to_bits(), 0xFF20_3040], 1, false);
        }
        let mut tiles = vec![[Vec::new(), Vec::new()]; 300];
        for list in [0, 1] {
            for n in 0..layers * 40 {
                let [column, row] = [n % 8, n / 8 % 5];
                let x = (80 * column) as f32 + rng.number(-8.0, 8.0);
                let y = (96 * row) as f32 + rng.number(-8.0, 8.0);
                let depth = rng.number(0.1, 1.0).max(0.05).to_bits();
                // Bilinear, modulated, and source alpha for the second list.
                let tsp = 1 << 13 | 3 << 6 | 2 << 22 | 1 << 20 | 3 << 3 | 3;
                let factors = if list == 1 {
                    4 << 29 | 5 << 26
                } else {
                    1 << 29
                };
                let texture = 1 << 27 | rng.below(256) << 12;
                let mut words = vec![6 << 29 | 1 << 25 | 1 << 23, tsp | factors, texture];
                for [right, down] in [[0.0, 0.0], [1.0, 0.0], [1.0, 1.0], [0.0, 1.0_f32]] {
                    let place = [x + 84.0 * right, y + 100.0 * down].map(f32::to_bits);
                    words.extend(place);
                    words.extend([depth, right.to_bits(), down.to_bits(), rng.word()]);
                }
                let entry = scene.block(&words, 3, false) | 5 << 29;
                for (tile, lists) in (0..).zip(&mut tiles) {
                    let left = (32 * (tile % 20)) as f32;
                    let top = (32 * (tile / 20)) as f32;
                    if x < left + 32.0 && x + 84.0 > left && y < top + 32.0 && y + 100.0 > top {
                        lists[list].push(entry);
                    }
                }
            }
        }
        for (tile, [opaque, translucent]) in (0..).zip(tiles) {
            let last = if tile == 299 { 1 << 31 } else { 0 };
            let words = [
                last | (tile / 20) << 8 | (tile % 20) << 2,
                scene.list(&opaque),
                EMPTY,
                scene.list(&translucent),
                EMPTY,
                EMPTY,
            ];
            for (n, word) in (0..).zip(words) {
                scene.put(REGIONS + 24 * tile + 4 * n, word);
            }
        }
        scene
    }
}

#[derive(Clone, Copy)]
enum Kind {
    Strip,
    Triangles(u32),
    Quads(u32),
}

impl Kind {
    fn count(self) -> u32 {
        match self {
            Self::Strip => 1,
            Self::Triangles(count) | Self::Quads(count) => count,
        }
    }

    fn bits(self, rng: &mut Rng) -> u32 {
        match self {
            Self::Strip => rng.below(64) << 25,
            Self::Triangles(count) => 4 << 29 | (count - 1) << 25,
            Self::Quads(count) => 5 << 29 | (count - 1) << 25,
        }
    }
}

impl Rng {
    fn kind(&mut self) -> Kind {
        match self.below(3) {
            0 => Kind::Strip,
            1 => Kind::Triangles(1 + self.below(4)),
            _ => Kind::Quads(1 + self.below(4)),
        }
    }
}

/// The depth test of the background.
const ALWAYS: u32 = 7 << 29;
