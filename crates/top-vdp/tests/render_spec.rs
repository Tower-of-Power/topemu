// SPDX-License-Identifier: MPL-2.0
//! R3g2: Mode 5 rendering pinned against `crates/top-vdp/src/lib.rs`, § Rendering,
//! § Slot schedule and § Horizontal sections, through the public port and
//! dot interfaces only.
//!
//! The expected picture comes from `Model`, a reference written from the
//! spec's prose for this review. It never reads the renderer or its fetch
//! records. All memory, including the sprite table, goes through the data
//! port so the sprite cache sees every write (§ Sprites, phase 1).
#![allow(
    clippy::cast_possible_truncation,
    clippy::many_single_char_names,
    clippy::similar_names
)]

use top_bus::av::{FrameSink, PixelCode, Span};
use top_state::Stateful;
use top_vdp::{
    Access, Config, Level4Ack, PalInterlace, Ports, Region, RenderError, VideoCursor,
    VideoHackDefaults, VideoHacks,
};

const HACKS: VideoHacks = VideoHacks::DEFAULT;
const BLANK: u32 = 1 << 18;
const SHADOW: u32 = 1 << 16;
const HIGHLIGHT: u32 = 2 << 16;

// Memory map used by every fixture (no overlaps for legal plane sizes).
const PLANE_A: u32 = 0xc000;
const PLANE_B: u32 = 0xe000;
const WINDOW: u32 = 0xb000;
const SAT: u32 = 0xa800;
const HSCROLL: u32 = 0xac00;
/// Tile `SOLID + 16 * c + k` is solid colour `c` for k in 0..16.
const SOLID: u16 = 0x100;

struct Rng(u32);
impl Rng {
    fn next(&mut self) -> u32 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 17;
        self.0 ^= self.0 << 5;
        self.0
    }
    fn below(&mut self, n: u32) -> u32 {
        self.next() % n
    }
}

/// Distinct 9-bit colour per CRAM index; index 0 is black.
fn colour(index: usize) -> u16 {
    let i = u16::try_from(index).unwrap();
    ((i & 7) << 1) | (((i >> 3) & 7) << 5) | (((i >> 5) & 1) << 9)
}

/// Reference picture, written from crates/top-vdp/src/lib.rs § Rendering.
#[derive(Clone)]
struct Model {
    vram: Vec<u8>,
    cram: [u16; 64],
    vsram: [u16; 40],
    reg: [u8; 24],
}

#[derive(Clone, Copy, Default, Debug)]
struct Px {
    nib: u8,
    pal: u8,
    pri: bool,
}
impl Px {
    fn index(self) -> usize {
        usize::from(self.pal * 16 + self.nib)
    }
}

#[derive(Clone, Copy)]
struct SpriteDef {
    y: u16,
    x: u16,
    w: u8,
    h: u8,
    attr: u16,
}

impl Model {
    fn h40(&self) -> bool {
        self.reg[12] & 0x81 == 0x81
    }
    fn width(&self) -> usize {
        if self.h40() { 320 } else { 256 }
    }
    fn word(&self, addr: u32) -> u16 {
        let a = usize::try_from(addr & 0xfffe).unwrap();
        u16::from_be_bytes([self.vram[a], self.vram[a + 1]])
    }
    fn size(&self) -> (u32, u32) {
        let cells = |code: u8| match code {
            0 => 32,
            1 => 64,
            3 => 128,
            _ => unreachable!("illegal plane size in a fixture"),
        };
        (cells(self.reg[16] & 3), cells((self.reg[16] >> 4) & 3))
    }
    /// One pixel of a nametable at plane coordinates (§ Planes and the window).
    fn cell(&self, base: u32, wc: u32, hc: u32, px: u32, py: u32) -> Px {
        let (cx, cy) = ((px / 8) % wc, (py / 8) % hc);
        let entry = self.word(base + 2 * (cy * wc + cx));
        let mut row = py % 8;
        if entry & 0x1000 != 0 {
            row = 7 - row;
        }
        let mut col = px % 8;
        if entry & 0x800 != 0 {
            col = 7 - col;
        }
        let tile = u32::from(entry & 0x7ff);
        let byte = self.vram[usize::try_from((tile * 32 + row * 4 + col / 2) & 0xffff).unwrap()];
        Px {
            nib: if col % 2 == 0 { byte >> 4 } else { byte & 15 },
            pal: u8::try_from((entry >> 13) & 3).unwrap(),
            pri: entry & 0x8000 != 0,
        }
    }
    fn hscroll(&self, line: u32, plane: u32) -> u32 {
        let index = match self.reg[11] & 3 {
            0 => 0,
            1 => line & 7,
            2 => line & !7,
            _ => line,
        };
        let base = u32::from(self.reg[13] & 0x3f) << 10;
        u32::from(self.word(base + index * 4 + plane * 2) & 0x3ff)
    }
    fn vscroll(&self, x: u32, hs: u32, plane: u32) -> u32 {
        if self.reg[11] & 4 == 0 {
            return u32::from(self.vsram[usize::try_from(plane).unwrap()] & 0x3ff);
        }
        // Fetch column k covers screen x in [16k + fine, 16k + 16 + fine).
        let k = (i64::from(x) - i64::from(hs & 15)).div_euclid(16);
        if k < 0 {
            // § Planes: H40 partial column uses column 0's pair, H32 uses 0.
            if self.h40() {
                u32::from(self.vsram[usize::try_from(plane).unwrap()] & 0x3ff)
            } else {
                0
            }
        } else {
            let k = usize::try_from(k).unwrap();
            u32::from(self.vsram[2 * k + usize::try_from(plane).unwrap()] & 0x3ff)
        }
    }
    fn plane(&self, base: u32, line: u32, x: u32, plane: u32) -> Px {
        let (wc, hc) = self.size();
        let hs = self.hscroll(line, plane);
        let px = (i64::from(x) - i64::from(hs)).rem_euclid(i64::from(wc * 8));
        let py = (line + self.vscroll(x, hs, plane)) % (hc * 8);
        self.cell(base, wc, hc, u32::try_from(px).unwrap(), py)
    }
    fn in_window(&self, line: u32, x: u32) -> bool {
        let h = u32::from(self.reg[17] & 0x1f) * 16;
        let v = u32::from(self.reg[18] & 0x1f) * 8;
        let by_x = if self.reg[17] & 0x80 == 0 {
            x < h
        } else {
            x >= h
        };
        let by_y = if self.reg[18] & 0x80 == 0 {
            line < v
        } else {
            line >= v
        };
        by_x || by_y
    }
    fn sprites(&self) -> Vec<SpriteDef> {
        let base = u32::from(self.reg[5] & if self.h40() { 0x7e } else { 0x7f }) << 9;
        (0..80)
            .map(|i| {
                let e = base + i * 8;
                let size = self.word(e + 2);
                SpriteDef {
                    y: self.word(e) & 0x1ff,
                    h: u8::try_from((size >> 8) & 3).unwrap() + 1,
                    w: u8::try_from((size >> 10) & 3).unwrap() + 1,
                    attr: self.word(e + 4),
                    x: self.word(e + 6) & 0x1ff,
                }
            })
            .collect()
    }
    /// Phases 1–3 for one line. Returns the line buffer, SOVR and COL.
    /// `carry_x` is the X of the last pattern slot of the previous line.
    fn sprite_line(&self, line: u32, carry_x: &mut u16) -> (Vec<Option<Px>>, bool, bool) {
        let h40 = self.h40();
        let (population, keep, budget) = if h40 { (80, 20, 40) } else { (64, 16, 32) };
        let sat = self.sprites();
        let mut kept = Vec::new();
        let mut sovr = false;
        let mut index = 0usize;
        for _ in 0..population {
            let s = sat[index];
            let top = i64::from(s.y) - 128;
            let rows = i64::from(s.h) * 8;
            let l = i64::from(line);
            if (top..top + rows).contains(&l) {
                if kept.len() == keep {
                    sovr = true;
                    break;
                }
                kept.push(index);
            }
            let link = usize::from(sat[index].attr_link(self, index));
            if link == 0 || link >= population {
                break;
            }
            index = link;
        }
        let mut buf = vec![None; self.width()];
        let mut col = false;
        let mut used = 0;
        let mut masked = false;
        let mut prev = *carry_x;
        'sprites: for &i in &kept {
            let s = sat[i];
            for t in 0..s.w {
                if used == budget {
                    break 'sprites;
                }
                used += 1;
                if s.x == 0 && prev != 0 {
                    masked = true;
                }
                prev = s.x;
                if masked {
                    continue;
                }
                let row = (line + 128 - u32::from(s.y)) % 32;
                for dx in 0..8u16 {
                    let sx = i32::from(s.x) - 128 + i32::from(t) * 8 + i32::from(dx);
                    if !(0..i32::try_from(self.width()).unwrap()).contains(&sx) {
                        continue;
                    }
                    let p = self.sprite_pixel(s, t, row, dx);
                    if p.nib == 0 {
                        continue;
                    }
                    let slot = &mut buf[usize::try_from(sx).unwrap()];
                    if slot.is_some() {
                        col = true;
                    } else {
                        *slot = Some(p);
                    }
                }
            }
        }
        *carry_x = if used == budget { prev } else { 0 };
        (buf, sovr, col)
    }
    /// Sprites are 1×1 with real patterns or solid (tile order free).
    fn sprite_pixel(&self, s: SpriteDef, t: u8, row: u32, dx: u16) -> Px {
        let entry = s.attr;
        let mut r = row % 8;
        if entry & 0x1000 != 0 {
            r = 7 - r;
        }
        let mut c = u32::from(dx);
        if entry & 0x800 != 0 {
            c = 7 - c;
        }
        let tile = u32::from(entry & 0x7ff) + u32::from(t) * u32::from(s.h) + row / 8;
        let byte = self.vram[usize::try_from((tile * 32 + r * 4 + c / 2) & 0xffff).unwrap()];
        Px {
            nib: if c % 2 == 0 { byte >> 4 } else { byte & 15 },
            pal: u8::try_from((entry >> 13) & 3).unwrap(),
            pri: entry & 0x8000 != 0,
        }
    }
    /// Final code of one active pixel (§ Plane priority, § Shadow and highlight).
    fn pixel(&self, line: u32, x: u32, sprite: Option<Px>) -> u32 {
        let backdrop = usize::from(self.reg[7] & 63);
        if self.reg[1] & 0x40 == 0 || (self.reg[0] & 0x20 != 0 && x < 8) {
            return u32::from(self.cram[backdrop]);
        }
        let a = if self.in_window(line, x) {
            // Window cells are uniform in fixtures: plane coordinates are moot.
            self.cell(WINDOW, 64, 32, x, line)
        } else {
            self.plane(PLANE_A, line, x, 0)
        };
        let b = self.plane(PLANE_B, line, x, 1);
        let opaque = |p: &Px| p.nib != 0;
        let behind = [(a, true), (b, true)]
            .into_iter()
            .filter(|(p, _)| p.pri && opaque(p))
            .chain(
                [(a, true), (b, true)]
                    .into_iter()
                    .filter(|(p, _)| !p.pri && opaque(p)),
            )
            .map(|(p, _)| p)
            .next();
        let sprite_wins =
            sprite.is_some_and(|s| s.nib != 0 && behind.is_none_or(|p| s.pri || !p.pri));
        let behind_index = behind.map_or(backdrop, Px::index);
        if self.reg[12] & 8 == 0 {
            let index = if sprite_wins {
                sprite.unwrap().index()
            } else {
                behind_index
            };
            return u32::from(self.cram[index]);
        }
        let mut gain = if a.pri || b.pri { 0 } else { SHADOW };
        let mut index = behind_index;
        if sprite_wins {
            let s = sprite.unwrap();
            match s.index() {
                0x3f => gain = SHADOW,
                0x3e => gain = if gain == SHADOW { 0 } else { HIGHLIGHT },
                i if s.nib == 14 => {
                    index = i;
                    gain = 0;
                }
                i => {
                    index = i;
                    if s.pri {
                        gain = 0;
                    }
                }
            }
        }
        u32::from(self.cram[index]) | gain
    }
}

trait Link {
    fn attr_link(&self, model: &Model, index: usize) -> u8;
}
impl Link for SpriteDef {
    fn attr_link(&self, model: &Model, index: usize) -> u8 {
        let base = u32::from(model.reg[5] & if model.h40() { 0x7e } else { 0x7f }) << 9;
        let i = u32::try_from(index).unwrap();
        u8::try_from(model.word(base + i * 8 + 2) & 0x7f).unwrap()
    }
}

/// Device plus a mirror of everything written through the ports.
struct Rig {
    p: Ports,
    m: Model,
}

struct Frame {
    map: Vec<u32>,
    left: usize,
}
impl Frame {
    fn at(&self, line: usize, x: usize) -> u32 {
        self.map[line * 512 + self.left + x]
    }
    fn raw(&self, line: usize, h: usize) -> u32 {
        self.map[line * 512 + h]
    }
}

impl Rig {
    fn new(region: Region, h40: bool) -> Self {
        let mut p = Ports::new(
            Config {
                region,
                pal_interlace: PalInterlace::Alternate312And313,
                level4_ack: Level4Ack::Horizontal,
            },
            0x5eed,
        );
        p.blocks_mut(|b| assert!(b.fill(0, b.bytes().len(), 0)));
        let mut rig = Self {
            p,
            m: Model {
                vram: vec![0; 0x10000],
                cram: [0; 64],
                vsram: [0; 40],
                reg: [0; 24],
            },
        };
        for (r, v) in [
            (0, 0x00),
            (1, 0x44),
            (2, 0x30),
            (3, 0x2c),
            (4, 0x07),
            (5, 0x54),
            (7, 0x01),
            (11, 0),
            (12, if h40 { 0x81 } else { 0 }),
            (13, 0x2b),
            (15, 0x02),
            (16, 0x01),
            (17, 0),
            (18, 0),
        ] {
            rig.reg(r, v);
        }
        for i in 0..64 {
            rig.cram(i, colour(i));
        }
        // Initialise the whole SAT, and with it the cache, to "one sprite,
        // off screen, link 0".
        rig.vram(SAT, &[0; 320]);
        for c in 0..16u8 {
            rig.vram(
                u32::from(SOLID + 16 * u16::from(c)) * 32,
                &[u16::from_be_bytes([c * 17, c * 17]); 256],
            );
        }
        rig
    }
    fn reg(&mut self, r: u8, v: u8) {
        self.p
            .write_control(0x8000 | u16::from(r) << 8 | u16::from(v));
        self.m.reg[usize::from(r)] = v;
    }
    fn command(&mut self, cd: u16, addr: u32) {
        self.p
            .write_control(((cd & 3) << 14) | u16::try_from(addr & 0x3fff).unwrap());
        self.p
            .write_control(((cd >> 2) << 4) | u16::try_from(addr >> 14).unwrap());
    }
    fn push(&mut self, words: &[u16]) {
        for &w in words {
            while !self.p.write_data(w) {
                self.p.service_slot(Access::External);
            }
        }
        for _ in 0..12 {
            self.p.service_slot(Access::External);
        }
    }
    fn vram(&mut self, addr: u32, words: &[u16]) {
        self.command(1, addr);
        self.push(words);
        for (i, w) in words.iter().enumerate() {
            let a = usize::try_from(addr).unwrap() + 2 * i;
            self.m.vram[a..a + 2].copy_from_slice(&w.to_be_bytes());
        }
    }
    fn cram(&mut self, index: usize, value: u16) {
        self.command(3, u32::try_from(index * 2).unwrap());
        self.push(&[value]);
        self.m.cram[index] = value & 0xeee;
    }
    fn vsram(&mut self, index: usize, value: u16) {
        self.command(5, u32::try_from(index * 2).unwrap());
        self.push(&[value]);
        self.m.vsram[index] = value & 0x3ff;
    }
    fn sprite(&mut self, i: u32, s: SpriteDef, link: u8) {
        self.vram(
            SAT + i * 8,
            &[
                s.y,
                (u16::from(s.w - 1) << 10) | (u16::from(s.h - 1) << 8) | u16::from(link),
                s.attr,
                s.x,
            ],
        );
    }
    fn h40(&self) -> bool {
        self.m.h40()
    }
    /// Run to the field edge, then capture one whole field. `hook` runs
    /// before each dot with the previous dot's line and the next internal H.
    fn field_with(&mut self, mut hook: impl FnMut(&mut Self, u16, u16)) -> Frame {
        let mut guard = 0;
        while !self.p.raster().at_field_edge() {
            self.p.step_video(HACKS, &mut (), |_| None).unwrap();
            guard += 1;
            assert!(guard < 2_000_000);
        }
        let h40 = self.h40();
        let mut h: u16 = if h40 { 0x14a } else { 0x10a };
        let mut last = 0xffff;
        let mut map = vec![u32::MAX; 512 * 512];
        loop {
            hook(self, last, h);
            let d = self.p.step_video(HACKS, &mut (), |_| None).unwrap();
            map[usize::from(d.line) * 512 + usize::from(h)] = d.code.0;
            last = d.line;
            h = match (h40, h) {
                (true, 0x16c) => 0x1c9,
                (false, 0x127) => 0x1d2,
                _ => (h + 1) & 511,
            };
            if self.p.raster().at_field_edge() {
                break;
            }
        }
        Frame { map, left: 0x1a }
    }
    fn field(&mut self) -> Frame {
        self.field_with(|_, _, _| ())
    }
    fn active_lines(&self) -> usize {
        if self.m.reg[1] & 8 != 0 { 240 } else { 224 }
    }
    /// Compare every active pixel against the model. Returns SOVR/COL seen
    /// by the model over the field.
    fn check(&self, f: &Frame, what: &str) -> (bool, bool) {
        let mut carry = 0;
        let (mut sovr, mut col) = (false, false);
        for line in 0..self.active_lines() {
            let l = u32::try_from(line).unwrap();
            let (sprites, s, c) = self.m.sprite_line(l, &mut carry);
            sovr |= s;
            col |= c;
            for x in 0..self.m.width() {
                let expected = self.m.pixel(l, u32::try_from(x).unwrap(), sprites[x]);
                if f.at(line, x) != expected && std::env::var("R3G2_DEBUG").is_ok() {
                    // Diagnostics for a failing fixture; never prints on success.
                    eprintln!(
                        "sprite {:?} a {:?} b {:?}",
                        sprites[x],
                        self.m.plane(PLANE_A, l, u32::try_from(x).unwrap(), 0),
                        self.m.plane(PLANE_B, l, u32::try_from(x).unwrap(), 1)
                    );
                    let bad: Vec<(usize, u32, u32)> = (0..self.m.width())
                        .filter_map(|x| {
                            let e = self.m.pixel(l, u32::try_from(x).unwrap(), sprites[x]);
                            (f.at(line, x) != e).then_some((x, f.at(line, x), e))
                        })
                        .collect();
                    eprintln!("bad {bad:x?}");
                    let mut i = 0usize;
                    let mut chain = vec![];
                    for _ in 0..80 {
                        chain.push(i);
                        let n = usize::from(self.m.sprites()[i].attr_link(&self.m, i));
                        if n == 0 || n >= 80 {
                            break;
                        }
                        i = n;
                    }
                    eprintln!("chain {chain:?}");
                    for (i, s) in self.m.sprites().iter().enumerate() {
                        if s.y < 140 && s.y + u16::from(s.h) * 8 > 128 {
                            eprintln!("{i} y{} x{} w{} h{} attr{:#x}", s.y, s.x, s.w, s.h, s.attr);
                        }
                    }
                }
                assert_eq!(
                    f.at(line, x),
                    expected,
                    "{what}: line {line} x {x}: got {:#x} want {expected:#x}",
                    f.at(line, x)
                );
            }
        }
        (sovr, col)
    }
}

fn random_tiles(rig: &mut Rig, rng: &mut Rng) {
    let words: Vec<u16> = (0..64 * 16)
        .map(|_| u16::try_from(rng.next() & 0xffff).unwrap())
        .collect();
    rig.vram(0, &words);
}

fn random_plane(rig: &mut Rig, rng: &mut Rng, base: u32, transparent_one_in: u32) {
    let (wc, hc) = rig.m.size();
    let words: Vec<u16> = (0..wc * hc)
        .map(|_| {
            let tile = if rng.below(transparent_one_in) == 0 {
                SOLID // solid colour 0: transparent
            } else {
                u16::try_from(rng.below(64)).unwrap()
            };
            tile | u16::try_from(rng.next() & 0xf800).unwrap()
        })
        .collect();
    rig.vram(base, &words);
}

/// Planes: nametable decode, flips, palettes, plane priority, every H-scroll
/// mode, both V-scroll modes (including the partial column), every legal
/// plane size, both widths. § Planes and the window.
#[test]
fn random_planes_match_the_spec_model_in_every_scroll_mode_and_size() {
    let mut rng = Rng(0x1234_5678);
    for h40 in [true, false] {
        for (case, (size, hmode, vmode)) in [
            (0x01, 0, 0),
            (0x00, 1, 4),
            (0x03, 2, 0),
            (0x10, 3, 4),
            (0x11, 3, 0),
            (0x30, 2, 4),
            (0x01, 3, 4),
        ]
        .into_iter()
        .enumerate()
        {
            let mut rig = Rig::new(
                if case % 2 == 0 {
                    Region::Ntsc
                } else {
                    Region::Pal
                },
                h40,
            );
            rig.reg(16, size);
            rig.reg(11, hmode | vmode);
            random_tiles(&mut rig, &mut rng);
            random_plane(&mut rig, &mut rng, PLANE_A, 3);
            random_plane(&mut rig, &mut rng, PLANE_B, 4);
            let hs: Vec<u16> = (0..480)
                .map(|_| u16::try_from(rng.next() & 0xffff).unwrap())
                .collect();
            rig.vram(HSCROLL, &hs);
            for i in 0..40 {
                let v = u16::try_from(rng.next() & 0xffff).unwrap();
                rig.vsram(i, v);
            }
            let f = rig.field();
            rig.check(
                &f,
                &format!("h40={h40} size={size:#x} mode={hmode}/{vmode}"),
            );
        }
    }
}

/// Plane priority list (seven levels) and the shadow/highlight decisions,
/// with real sprites, exhaustively over the plane/sprite priority and
/// opacity combinations and every sprite colour. § Plane priority, § Shadow
/// and highlight.
#[test]
fn priority_and_shadow_highlight_through_the_pipeline() {
    for h40 in [true, false] {
        for sh in [false, true] {
            let mut rig = Rig::new(Region::Ntsc, h40);
            rig.reg(12, rig.m.reg[12] | if sh { 8 } else { 0 });
            // A: palette 1, B: palette 2. Columns encode A/B priority and
            // opacity; each line band selects a sprite colour/priority.
            let mut a = vec![0u16; 64 * 32];
            let mut b = vec![0u16; 64 * 32];
            for cy in 0..32 {
                for cx in 0..64 {
                    let combo = cx % 16;
                    let at =
                        |opaque: bool, colour: u16| SOLID + if opaque { 16 * colour } else { 0 };
                    a[cy * 64 + cx] = at(combo & 1 != 0, 5) | 0x2000 | (combo as u16 & 2) << 14;
                    b[cy * 64 + cx] = at(combo & 4 != 0, 6) | 0x4000 | (combo as u16 & 8) << 12;
                }
            }
            rig.vram(PLANE_A, &a);
            rig.vram(PLANE_B, &b);
            // Sprites: one 4×1 (32 px) strip per 8-line band; four per band
            // span 128 px = 16 cells, i.e. all 16 column combos. Band n uses
            // sprite colour n (palette (n / 16)), priority from band parity.
            let bands = 14;
            let mut i = 0u32;
            for band in 0..bands {
                let colour = (band * 7 + 3) % 64;
                let pri = band % 2 == 1;
                for strip in 0..4 {
                    let tile = SOLID + 16 * (colour % 16);
                    let attr = tile | (colour / 16) << 13 | u16::from(pri) << 15;
                    rig.sprite(
                        i,
                        SpriteDef {
                            y: 128 + band * 8,
                            x: 128 + strip * 32,
                            w: 4,
                            h: 1,
                            attr,
                        },
                        u8::try_from(i + 1).unwrap(),
                    );
                    i += 1;
                }
            }
            // Bands 0..28 also with colours 0x3e, 0x3f, 0x0e, 0x1e, 0x2e.
            for (k, colour) in [0x3eu16, 0x3f, 0x0e, 0x1e, 0x2e, 0x3e, 0x3f]
                .iter()
                .enumerate()
            {
                let band = u16::try_from(k).unwrap() * 4;
                let tile = SOLID + 16 * (colour % 16);
                let attr = tile | (colour / 16) << 13 | u16::from(k % 2 == 1) << 15;
                rig.sprite(
                    i,
                    SpriteDef {
                        y: 128 + band * 8,
                        x: 128 + 128,
                        w: 4,
                        h: 4,
                        attr,
                    },
                    u8::try_from(i + 1).unwrap(),
                );
                i += 1;
                rig.sprite(
                    i,
                    SpriteDef {
                        y: 128 + band * 8,
                        x: 128 + 160,
                        w: 4,
                        h: 4,
                        attr,
                    },
                    if i + 1 < 80 {
                        u8::try_from(i + 1).unwrap()
                    } else {
                        0
                    },
                );
                i += 1;
            }
            assert!(i <= 80, "{i}");
            let f = rig.field();
            rig.check(&f, &format!("h40={h40} sh={sh}"));
        }
    }
}

/// Every one of the 64 sprite colours against a shadowed and a normal
/// background, both sprite priorities. § Shadow and highlight.
#[test]
fn every_sprite_colour_under_shadow_highlight() {
    for h40 in [true, false] {
        let mut rig = Rig::new(Region::Pal, h40);
        rig.reg(12, rig.m.reg[12] | 8);
        // Plane A: left half priority 1 colour 4, right half priority 0.
        let a: Vec<u16> = (0..64 * 32)
            .map(|i| {
                if i % 64 < 16 {
                    0x8000 | (SOLID + 64)
                } else {
                    SOLID + 64
                }
            })
            .collect();
        rig.vram(PLANE_A, &a);
        // 64 colours = 8 bands × 8 sprites; one 1×1 sprite per colour, two
        // copies: x in the priority-1 half and the priority-0 half.
        let mut i = 0u32;
        for colour in 0..64u16 {
            let band = colour / 8;
            let col = colour % 8;
            for half in [0u16, 128] {
                let attr = (SOLID + 16 * (colour % 16))
                    | (colour / 16) << 13
                    | u16::from(band % 2 == 1) << 15;
                let link = if i + 1 < 80 {
                    u8::try_from(i + 1).unwrap()
                } else {
                    0
                };
                if i < 80 {
                    rig.sprite(
                        i,
                        SpriteDef {
                            y: 128 + band * 8,
                            x: 128 + half + col * 8,
                            w: 1,
                            h: 1,
                            attr,
                        },
                        link,
                    );
                }
                i += 1;
            }
        }
        // 128 > 80 sprites: the second batch goes on a second field.
        let f = rig.field();
        rig.check(&f, &format!("h40={h40} colours 0..40"));
        let mut i = 0u32;
        for colour in 40..64u16 {
            let band = (colour - 40) / 8;
            let col = colour % 8;
            for half in [0u16, 128] {
                let attr = (SOLID + 16 * (colour % 16))
                    | (colour / 16) << 13
                    | u16::from(band % 2 == 0) << 15;
                rig.sprite(
                    i,
                    SpriteDef {
                        y: 128 + band * 8,
                        x: 128 + half + col * 8,
                        w: 1,
                        h: 1,
                        attr,
                    },
                    u8::try_from(i + 1).unwrap(),
                );
                i += 1;
            }
        }
        rig.sprite(
            i - 1,
            SpriteDef {
                y: 0,
                x: 0,
                w: 1,
                h: 1,
                attr: 0,
            },
            0,
        );
        let f = rig.field();
        rig.check(&f, &format!("h40={h40} colours 40..64"));
    }
}

/// Random sprites over random planes, with S/H on and off. Covers link
/// order, earlier-sprite-wins, transparency, sizes, X/Y bias, clipping,
/// both caps and the X = 0 mask with its padding rule. § Sprites.
#[test]
fn random_sprites_over_planes_match_the_model() {
    let mut rng = Rng(0xdead_beef);
    for round in 0..8 {
        let h40 = round % 2 == 0;
        let mut rig = Rig::new(if round < 4 { Region::Ntsc } else { Region::Pal }, h40);
        if round % 4 >= 2 {
            rig.reg(12, rig.m.reg[12] | 8);
        }
        if round == 5 {
            rig.reg(1, 0x4c); // PAL V30
        }
        random_tiles(&mut rig, &mut rng);
        random_plane(&mut rig, &mut rng, PLANE_A, 2);
        random_plane(&mut rig, &mut rng, PLANE_B, 2);
        let population = if h40 { 80 } else { 64 };
        let n = 30 + rng.below(population - 30);
        // A random permutation-ish link order starting at 0.
        let mut order: Vec<u32> = (1..population).collect();
        for k in (1..order.len()).rev() {
            let j = usize::try_from(rng.below(u32::try_from(k).unwrap() + 1)).unwrap();
            order.swap(k, j);
        }
        let mut chain = vec![0u32];
        chain.extend(order.into_iter().take(usize::try_from(n).unwrap() - 1));
        for (k, &i) in chain.iter().enumerate() {
            let link = chain.get(k + 1).map_or(0, |&n| u8::try_from(n).unwrap());
            let one = rng.below(3) == 0;
            let (w, h) = if one {
                (1, 1)
            } else {
                (1 + rng.below(4) as u8, 1 + rng.below(4) as u8)
            };
            let tile = if one {
                u16::try_from(rng.below(64)).unwrap()
            } else {
                SOLID + 16 * u16::try_from(rng.below(16)).unwrap()
            };
            // X = 0 is the mask trigger; keep it rare but present.
            let x = if rng.below(12) == 0 {
                0
            } else {
                64 + rng.below(400)
            } as u16;
            rig.sprite(
                i,
                SpriteDef {
                    y: 100 + u16::try_from(rng.below(280)).unwrap(),
                    x,
                    w,
                    h,
                    attr: tile | u16::try_from(rng.next() & 0xf800).unwrap(),
                },
                link,
            );
        }
        let f = rig.field();
        rig.check(&f, &format!("round {round}"));
    }
}

/// Count cap sets SOVR, the 21st (17th) sprite is dropped, and the pixel
/// cap drops tiles without SOVR (the spec leaves pixel-cap SOVR unknown,
/// so this only pins that the count cap sets it). COL is set by overlap and
/// both clear on a status read. § Sprites, § Status register.
#[test]
fn caps_overflow_and_collision_flags() {
    for h40 in [true, false] {
        let keep: u16 = if h40 { 20 } else { 16 };
        // keep + 1 1×1 sprites on line 10, no overlap.
        let mut rig = Rig::new(Region::Ntsc, h40);
        for i in 0..=keep {
            rig.sprite(
                u32::from(i),
                SpriteDef {
                    y: 138,
                    x: 128 + 8 * i,
                    w: 1,
                    h: 1,
                    attr: SOLID + 16 * (1 + i % 15),
                },
                if i < keep {
                    u8::try_from(i + 1).unwrap()
                } else {
                    0
                },
            );
        }
        rig.p.read_status(0, false);
        let f = rig.field();
        let (sovr, col) = rig.check(&f, "count cap");
        assert!(sovr && !col);
        let s = rig.p.read_status(0, false);
        assert_eq!(s & 0x60, 0x40, "SOVR only");
        assert_eq!(rig.p.read_status(0, false) & 0x60, 0, "cleared by read");
        // Exactly `keep` sprites: no SOVR.
        rig.sprite(
            u32::from(keep - 1),
            SpriteDef {
                y: 138,
                x: 300,
                w: 1,
                h: 1,
                attr: SOLID + 16,
            },
            0,
        );
        let f = rig.field();
        assert_eq!(rig.check(&f, "at cap"), (false, false));
        assert_eq!(rig.p.read_status(0, false) & 0x60, 0);
        // Two overlapping opaque sprites: COL.
        rig.sprite(
            1,
            SpriteDef {
                y: 138,
                x: 132,
                w: 1,
                h: 1,
                attr: SOLID + 32,
            },
            2,
        );
        let f = rig.field();
        assert_eq!(rig.check(&f, "overlap"), (false, true));
        assert_eq!(rig.p.read_status(0, false) & 0x60, 0x20);
        assert_eq!(rig.p.read_status(0, false) & 0x60, 0);
        // Overlap where one is transparent is not a collision.
        rig.sprite(
            1,
            SpriteDef {
                y: 138,
                x: 132,
                w: 1,
                h: 1,
                attr: SOLID,
            },
            2,
        );
        let f = rig.field();
        assert_eq!(rig.check(&f, "transparent overlap"), (false, false));
        assert_eq!(rig.p.read_status(0, false) & 0x60, 0);
    }
}

/// Pixel cap: 4-wide sprites, 11 (9) of them = 44 (36) tile rows. The last
/// sprite keeps only the tiles that fit, and SOVR stays clear.
#[test]
fn pixel_cap_truncates_without_setting_sovr() {
    for h40 in [true, false] {
        let mut rig = Rig::new(Region::Pal, h40);
        let n: u16 = if h40 { 11 } else { 9 };
        for i in 0..n {
            rig.sprite(
                u32::from(i),
                SpriteDef {
                    y: 160,
                    x: 128 + (i % 8) * 32,
                    w: 4,
                    h: 1,
                    attr: SOLID + 16 * (1 + i),
                },
                if i + 1 < n {
                    u8::try_from(i + 1).unwrap()
                } else {
                    0
                },
            );
        }
        rig.p.read_status(0, false);
        let f = rig.field();
        // H40: sprites 8 and 9 overlap 0 and 1 (COL); the 11th gets no
        // slot. H32: the 9th gets no slot, so nothing overlaps.
        assert_eq!(rig.check(&f, "pixel cap"), (false, h40));
        assert_eq!(rig.p.read_status(0, false) & 0x40, 0);
    }
}

/// X = 0 masking: mid-line, the first-sprite exemption, and the carry from
/// a full previous line. § Sprites, sprite mask (H32 and H40).
#[test]
fn x_zero_mask_rules() {
    for h40 in [true, false] {
        let mut rig = Rig::new(Region::Ntsc, h40);
        let solid = |c: u16| SOLID + 16 * c;
        // Lines 0–7: [X=200, X=0, X=240] → the third is masked.
        // Lines 16–23: [X=0, X=240] → nothing before it, not masked.
        // Lines 32–39: ten 4-wide sprites = 40 slots, last X != 0 (full line);
        // lines 40–47 then start with X = 0 followed by X = 240 → masked.
        // Lines 48–55: same pair but the previous line (47) was not full.
        let mut list = vec![
            SpriteDef {
                y: 128,
                x: 200,
                w: 1,
                h: 1,
                attr: solid(1),
            },
            SpriteDef {
                y: 128,
                x: 0,
                w: 1,
                h: 1,
                attr: solid(2),
            },
            SpriteDef {
                y: 128,
                x: 240,
                w: 1,
                h: 1,
                attr: solid(3),
            },
            SpriteDef {
                y: 144,
                x: 0,
                w: 1,
                h: 1,
                attr: solid(2),
            },
            SpriteDef {
                y: 144,
                x: 240,
                w: 1,
                h: 1,
                attr: solid(3),
            },
        ];
        for k in 0..if h40 { 10 } else { 8 } {
            list.push(SpriteDef {
                y: 160,
                x: 130 + k * 30,
                w: 4,
                h: 1,
                attr: solid(4),
            });
        }
        list.push(SpriteDef {
            y: 168,
            x: 0,
            w: 1,
            h: 2,
            attr: solid(5),
        });
        list.push(SpriteDef {
            y: 168,
            x: 240,
            w: 1,
            h: 2,
            attr: solid(6),
        });
        for (i, s) in list.iter().enumerate() {
            let link = if i + 1 < list.len() {
                u8::try_from(i + 1).unwrap()
            } else {
                0
            };
            rig.sprite(u32::try_from(i).unwrap(), *s, link);
        }
        let f = rig.field();
        rig.check(&f, "mask");
        let x = 240 - 128;
        assert_eq!(
            f.at(4, x),
            u32::from(colour(1)),
            "masked: plane B tile 0 → backdrop"
        );
        assert_eq!(f.at(20, x), u32::from(colour(3)));
        assert_eq!(
            f.at(40, x),
            u32::from(colour(1)),
            "carry from a full line masks"
        );
        assert_eq!(f.at(41, x), u32::from(colour(6)), "line 40 was not full");
        assert_eq!(f.at(52, x), u32::from(colour(6)));
    }
}

/// Sprite pattern rows: flips on a 1×1 sprite and the biased coordinates,
/// including partial clipping at both edges. § Sprites.
#[test]
fn sprite_flips_bias_and_clipping() {
    for h40 in [true, false] {
        let mut rig = Rig::new(Region::Ntsc, h40);
        // Tile 2: pixel (x, y) = 1 + (x + 2y) % 15.
        let mut words = Vec::new();
        for y in 0..8u16 {
            for half in 0..2u16 {
                let mut w = 0;
                for k in 0..4u16 {
                    w = (w << 4) | (1 + (half * 4 + k + 2 * y) % 15);
                }
                words.push(w);
            }
        }
        rig.vram(64, &words);
        let width = if h40 { 320 } else { 256 };
        let defs = [
            SpriteDef {
                y: 128,
                x: 128,
                w: 1,
                h: 1,
                attr: 2,
            },
            SpriteDef {
                y: 136,
                x: 140,
                w: 1,
                h: 1,
                attr: 2 | 0x800,
            },
            SpriteDef {
                y: 144,
                x: 150,
                w: 1,
                h: 1,
                attr: 2 | 0x1000 | 0x2000,
            },
            SpriteDef {
                y: 152,
                x: 160,
                w: 1,
                h: 1,
                attr: 2 | 0x1800 | 0x6000,
            },
            SpriteDef {
                y: 160,
                x: 124,
                w: 1,
                h: 1,
                attr: 2,
            },
            SpriteDef {
                y: 168,
                x: 128 + width - 3,
                w: 1,
                h: 1,
                attr: 2,
            },
            SpriteDef {
                y: 125,
                x: 200,
                w: 1,
                h: 1,
                attr: 2,
            },
        ];
        for (i, s) in defs.iter().enumerate() {
            let link = if i + 1 < defs.len() {
                u8::try_from(i + 1).unwrap()
            } else {
                0
            };
            rig.sprite(u32::try_from(i).unwrap(), *s, link);
        }
        let f = rig.field();
        rig.check(&f, "flips");
        // Hand-derived spot checks independent of the model.
        assert_eq!(f.at(0, 0), u32::from(colour(1)), "(0,0) of tile 2");
        assert_eq!(f.at(0, 7), u32::from(colour(8)));
        assert_eq!(
            f.at(8, 12),
            u32::from(colour(8)),
            "h-flip: x=0 shows pixel 7"
        );
        assert_eq!(
            f.at(16 + 7, 22),
            u32::from(colour(16 + 1)),
            "v-flip row 7 shows row 0"
        );
        assert_eq!(f.at(4, 72), u32::from(colour(15)), "Y=125: row 7 on line 4");
    }
}

/// The window replaces plane A only, per cell, against $11 (16-pixel
/// units, left/right) and $12 (8-line units, above/below), and keeps
/// its own priority bit. § Planes and the window, § $11, § $12.
#[test]
fn window_splits_replace_plane_a_only() {
    for h40 in [true, false] {
        for (r17, r18) in [
            (0x05, 0x03),
            (0x85, 0x83),
            (0x05, 0x00),
            (0x85, 0x00),
            (0x00, 0x03),
            (0x00, 0x83),
            (0x9f, 0x00),
            (0x14, 0x00),
            (0x00, 0x1f),
        ] {
            let mut rig = Rig::new(Region::Ntsc, h40);
            let a = vec![SOLID + 16 * 2; 64 * 32];
            rig.vram(PLANE_A, &a);
            let b = vec![0x8000 | (SOLID + 16 * 3) | 0x2000; 64 * 32];
            rig.vram(PLANE_B, &b);
            // Window: high priority colour 4 (beats B's high priority).
            rig.vram(WINDOW, &vec![0x8000 | (SOLID + 16 * 4) | 0x4000; 64 * 32]);
            // Fine scroll on plane A is 0 here; the window is not scrolled
            // vertically by A's VSRAM word either way (uniform cells).
            rig.reg(17, r17);
            rig.reg(18, r18);
            let f = rig.field();
            rig.check(&f, &format!("h40={h40} $11={r17:#x} $12={r18:#x}"));
        }
    }
}

/// Backdrop index (palette 0–3, any colour) and the left-column blank.
/// § $07, § Blanking. Borders show the backdrop; outside them the code is
/// blank; display off shows the backdrop over the whole picture area.
#[test]
fn backdrop_borders_blank_and_display_off() {
    for h40 in [true, false] {
        for region in [Region::Ntsc, Region::Pal] {
            let mut rig = Rig::new(region, h40);
            rig.reg(7, 0x3a);
            rig.reg(0, 0x20);
            let mut rng = Rng(77);
            random_tiles(&mut rig, &mut rng);
            random_plane(&mut rig, &mut rng, PLANE_A, 2);
            let f = rig.field();
            rig.check(&f, "lcb");
            let (left, active, right) = if h40 {
                (0x00d..0x01a, 0x01a..0x15a, 0x15a..0x168)
            } else {
                (0x00c..0x01a, 0x01a..0x11a, 0x11a..0x128)
            };
            let back = u32::from(colour(0x3a));
            for line in [0usize, 100, 223] {
                for h in 0..512 {
                    let code = f.raw(line, h);
                    if code == u32::MAX {
                        continue;
                    }
                    if left.contains(&h) || right.contains(&h) {
                        assert_eq!(code, back, "border line {line} h {h:#x}");
                    } else if !active.contains(&h) {
                        assert_eq!(code, BLANK, "blank line {line} h {h:#x}");
                    }
                }
            }
            // Display off: whole picture is backdrop, no sprite.
            rig.sprite(
                0,
                SpriteDef {
                    y: 140,
                    x: 140,
                    w: 2,
                    h: 2,
                    attr: SOLID + 16,
                },
                0,
            );
            rig.reg(1, 0x04);
            let f = rig.field();
            for line in 0..224 {
                for x in 0..rig.m.width() {
                    assert_eq!(f.at(line, x), back, "display off {line} {x}");
                }
            }
            rig.p.read_status(0, false);
        }
    }
}

/// An H40 CRAM write popped on external slot Ek appears at display X from
/// the anchor table; E0 and E17 are invisible. § Slot schedule (X column),
/// § Blanking, the left column and CRAM dots.
#[test]
fn cram_dots_follow_the_h40_external_slot_column() {
    let column: [(u16, i32); 18] = [
        (14, -19),
        (22, -3),
        (30, 13),
        (46, 45),
        (54, 61),
        (62, 77),
        (78, 109),
        (86, 125),
        (94, 141),
        (110, 173),
        (118, 189),
        (126, 205),
        (142, 237),
        (150, 253),
        (158, 269),
        (173, 299),
        (174, 301),
        (198, 349),
    ];
    // Every derived X is 2 × slot − 47.
    for (slot, x) in column {
        assert_eq!(2 * i32::from(slot) - 47, x);
    }
    let mut rig = Rig::new(Region::Ntsc, true);
    rig.reg(7, 0); // backdrop black; CRAM 9 is not shown by anything
    rig.vram(PLANE_A, &vec![0; 64 * 32]);
    // Queue a CRAM write to index 9 whenever the FIFO is empty on line 50.
    let mut seen = Vec::new();
    let f = rig.field_with(|r, line, _| {
        if line == 50 {
            r.p.write_control(0xc012);
            r.p.write_control(0);
            let _ = r.p.write_data(0x0ea0);
        }
    });
    for h in 0..512 {
        let code = f.raw(50, h);
        if code == 0x0ea0 {
            seen.push(h);
        }
    }
    // The FIFO always holds a further CRAM word here, so each dot stretches
    // to a second pixel.
    let left = 0x1a_i32;
    let mut expected: Vec<usize> = column
        .iter()
        .flat_map(|&(_, x)| [x + left, x + left + 1])
        .filter(|&h| (0x00d..0x168).contains(&h))
        .map(|h| usize::try_from(h).unwrap())
        .collect();
    expected.sort_unstable();
    // Line 50's dots span the line; its H wraps, so sort.
    seen.sort_unstable();
    assert_eq!(seen, expected);
    // The dot of a single write in the picture lasts one pixel; two
    // queued CRAM words stretch it to two (§ CRAM dots).
    let mut rig = Rig::new(Region::Ntsc, true);
    rig.reg(7, 0);
    let mut armed = true;
    let f = rig.field_with(|r, line, h| {
        if line == 60 && h == 0x1a + 290 && armed {
            armed = false;
            r.p.write_control(0xc012);
            r.p.write_control(0);
            assert!(r.p.write_data(0x0ea0));
            assert!(r.p.write_data(0x0444));
        }
    });
    // Adjacent slots E15/E16: the second pop coincides with the first
    // word reaching the DAC. Both pixels of the stretched dot keep its colour.
    let dots: Vec<_> = (290..310)
        .filter_map(|x| {
            let code = f.at(60, x);
            matches!(code, 0x0ea0 | 0x0444).then_some((x, code))
        })
        .collect();
    assert_eq!(dots, [(299, 0x0ea0), (300, 0x0ea0), (301, 0x0444)]);
}

/// Mid-line changes at exact positions. § Mid-line register writes.
#[test]
fn mid_line_writes_take_effect_at_their_slot() {
    // Backdrop is read per pixel: change at x = 100 on line 30.
    let mut rig = Rig::new(Region::Ntsc, true);
    let f = rig.field_with(|r, line, h| {
        if line == 30 && h == 0x1a + 100 {
            r.reg(7, 0x22);
        }
        if line == 31 && h == 0x1a {
            r.reg(7, 0x01);
        }
    });
    for x in 0..320 {
        let want = if x < 100 { colour(1) } else { colour(0x22) };
        assert_eq!(f.at(30, x), u32::from(want), "x {x}");
        assert_eq!(f.at(31, x), u32::from(colour(1)));
    }
    // H-scroll value and mode are read at the H slot of the line: a change
    // of the table in the middle of line 40 shows from line 41.
    let mut rig = Rig::new(Region::Ntsc, true);
    rig.reg(11, 3);
    let words: Vec<u16> = (0..64 * 32)
        .map(|c| SOLID + 16 * (1 + (c % 64) % 15))
        .collect();
    rig.vram(PLANE_A, &words);
    let f = rig.field_with(|r, line, h| {
        if line == 40 && h == 0x1a + 160 {
            let words = [24u16; 2 * 240];
            r.vram(HSCROLL, &words);
        }
    });
    assert_eq!(f.at(40, 0), u32::from(colour(1)));
    assert_eq!(f.at(40, 319), u32::from(colour(1 + 39 % 15)));
    // Scroll 24: screen x 0 shows plane x 488, cell 61.
    assert_eq!(
        f.at(41, 0),
        u32::from(colour(1 + 61 % 15)),
        "scroll 24 = three cells"
    );
    // A palette write mid-line changes the following pixels (after its dot).
    let mut rig = Rig::new(Region::Ntsc, true);
    let words: Vec<u16> = vec![SOLID + 16 * 7; 64 * 32];
    rig.vram(PLANE_A, &words);
    let f = rig.field_with(|r, line, h| {
        if line == 70 && h == 0x1a + 100 {
            r.p.write_control(0xc00e);
            r.p.write_control(0);
            assert!(r.p.write_data(0x0444));
        }
    });
    let first = (0..320)
        .find(|&x| f.at(70, x) != u32::from(colour(7)))
        .unwrap();
    assert_eq!(
        first, 109,
        "E6 at X = 109 is the first external slot after 100"
    );
    assert!((first..320).all(|x| f.at(70, x) == 0x444));
    assert!((0..320).all(|x| f.at(71, x) == 0x444));
}

/// Display enable is sampled per slot for the schedule: with the display
/// off on an active line every former fetch slot is external, so a full
/// FIFO drains within a few pixels instead of waiting for the sparse
/// active-line `~` slots. § Slot schedule, row 3, § Display disabled.
#[test]
fn display_off_line_uses_the_inactive_column() {
    let drain = |display: u8| {
        let mut rig = Rig::new(Region::Ntsc, true);
        rig.reg(1, display);
        let mut start = None;
        let mut empty_at = None;
        let mut dot = 0u32;
        let _ = rig.field_with(|r, line, h| {
            dot += 1;
            if line == 20 && h == 0x1a + 60 && start.is_none() {
                r.command(3, 0x40);
                for w in 0..4 {
                    assert!(r.p.write_data(w));
                }
                start = Some(dot);
            }
            if let (Some(t), None) = (start, empty_at)
                && r.p.read_status(0, false) & 0x200 != 0
            {
                empty_at = Some(dot - t);
            }
        });
        empty_at.unwrap()
    };
    let on = drain(0x44);
    let off = drain(0x04);
    // Active line from x = 60 (slot ~53): four pops need E4..E7 = slot 86,
    // about 66 pixels. Display off: four consecutive external slots plus
    // the 3-slot latency, under 20 pixels.
    assert!(on > 50, "on {on}");
    assert!(off < 20, "off {off}");
}

/// V28/V30 picture height in both regions and interlace modes, and the
/// first and last picture lines are drawn. § Vertical counter.
#[test]
fn picture_height_by_region_and_mode() {
    for region in [Region::Ntsc, Region::Pal] {
        for v30 in [false, true] {
            for lsm in [0u8, 2] {
                let mut rig = Rig::new(region, true);
                rig.reg(1, if v30 { 0x4c } else { 0x44 });
                rig.reg(12, 0x81 | lsm);
                rig.vram(PLANE_A, &vec![SOLID + 16 * 9; 64 * 32]);
                let f = rig.field();
                let lines = if v30 { 240 } else { 224 };
                for line in [0, lines - 1] {
                    assert_eq!(
                        f.at(line, 5),
                        u32::from(colour(9)),
                        "{region:?} {v30} {lsm} {line}"
                    );
                }
                // The first line after the picture is border (backdrop).
                assert_eq!(f.at(lines, 5), u32::from(colour(1)));
                if region == Region::Ntsc && v30 {
                    for line in 240..512 {
                        assert_eq!(f.at(line, 5), u32::from(colour(1)));
                    }
                    assert_eq!(
                        rig.p
                            .step_video(VideoHacks::STRICT, &mut (), |_| None)
                            .unwrap()
                            .hack,
                        VideoHacks::STRICT
                    );
                }
            }
        }
    }
}

/// Phase 3 for line N runs in the horizontal blank after line N − 1
/// (§ Sprites, phase 3) into a buffer that phase 4 of line N − 1 has
/// already cleared. Line N's sprites never appear on line N − 1, at
/// either edge.
#[test]
fn next_line_sprites_never_show_on_the_current_line() {
    for h40 in [true, false] {
        let width: u16 = if h40 { 320 } else { 256 };
        for x in [0, 100, width - 16, width - 8, width - 2] {
            let mut rig = Rig::new(Region::Ntsc, h40);
            rig.sprite(
                0,
                SpriteDef {
                    y: 168,
                    x: 128 + x,
                    w: 2,
                    h: 1,
                    attr: SOLID + 16 * 5,
                },
                0,
            );
            let f = rig.field();
            rig.check(&f, &format!("h40={h40} x={x}"));
        }
    }
}

#[test]
fn collision_from_late_sprites_in_a_full_line() {
    let mut rig = Rig::new(Region::Ntsc, true);
    for i in 0..10u16 {
        rig.sprite(
            u32::from(i),
            SpriteDef {
                y: 160,
                x: 128 + (i % 8) * 32,
                w: 4,
                h: 1,
                attr: SOLID + 16 * (1 + i),
            },
            if i < 9 {
                u8::try_from(i + 1).unwrap()
            } else {
                0
            },
        );
    }
    rig.p.read_status(0, false);
    let f = rig.field();
    assert_eq!(rig.check(&f, "late overlap"), (false, true));
    assert_eq!(rig.p.read_status(0, false) & 0x20, 0x20);
}
/// A sprite row composited for the first blank line is never displayed:
/// line 511 is outside vertical blank (V blank clears on 0x1FE→0x1FF), so
/// its phase 4 clears the buffer behind the border before line 0's phase 3
/// (§ Sprites, phase 4; § Vertical counter, V blank flag).
#[test]
fn sprites_crossing_the_bottom_edge_leave_nothing_on_line_zero() {
    for (region, v30) in [
        (Region::Ntsc, false),
        (Region::Pal, false),
        (Region::Pal, true),
    ] {
        for h40 in [true, false] {
            let mut rig = Rig::new(region, h40);
            if v30 {
                rig.reg(1, 0x4c);
            }
            let bottom = if v30 { 240 } else { 224 };
            for k in 0..3u16 {
                rig.sprite(
                    u32::from(k),
                    SpriteDef {
                        y: 128 + bottom - 4,
                        x: 140 + 40 * k,
                        w: 4,
                        h: 2,
                        attr: SOLID + 16 * 14,
                    },
                    u8::try_from(k + 1).unwrap() % 3,
                );
            }
            for _ in 0..2 {
                let f = rig.field();
                rig.check(&f, &format!("{region:?} v30={v30} h40={h40}"));
            }
        }
    }
}

/// Sprite Y is 9 bits outside interlace mode 2 (§ Sprites, word 0: "bits
/// 9–0: Y. In interlace mode 2, Y is 10 bits"), so bit 9 is ignored there.
#[test]
fn sprite_y_bit9_is_ignored_outside_double_interlace() {
    for h40 in [true, false] {
        let mut rig = Rig::new(Region::Ntsc, h40);
        rig.sprite(
            0,
            SpriteDef {
                y: 0x200 | 0xa0,
                x: 160,
                w: 2,
                h: 1,
                attr: SOLID + 16 * 9,
            },
            0,
        );
        rig.m.vram[usize::try_from(SAT).unwrap()] &= 1; // the model reads 9 bits
        let f = rig.field();
        rig.check(&f, &format!("h40={h40}"));
        assert_eq!(f.at(32, 32), u32::from(colour(9)));
    }
}

/// A cycle in the link list ends after 80 (64) links, may select a sprite
/// twice (count cap and SOVR included), and a link at or past 80 ends the
/// scan. § Sprites.
#[test]
fn link_cycles_and_out_of_range_links_end_the_walk() {
    for h40 in [true, false] {
        let mut rig = Rig::new(Region::Pal, h40);
        rig.sprite(
            0,
            SpriteDef {
                y: 0,
                x: 0,
                w: 1,
                h: 1,
                attr: 0,
            },
            1,
        );
        rig.sprite(
            1,
            SpriteDef {
                y: 140,
                x: 150,
                w: 1,
                h: 1,
                attr: SOLID + 16 * 3,
            },
            2,
        );
        rig.sprite(
            2,
            SpriteDef {
                y: 140,
                x: 200,
                w: 1,
                h: 1,
                attr: SOLID + 16 * 4,
            },
            1,
        );
        rig.p.read_status(0, false);
        let f = rig.field();
        let (sovr, _) = rig.check(&f, "cycle");
        assert!(sovr, "the repeated selections fill the count cap");
        assert_eq!(rig.p.read_status(0, false) & 0x40, 0x40);
        rig.sprite(
            2,
            SpriteDef {
                y: 140,
                x: 200,
                w: 1,
                h: 1,
                attr: SOLID + 16 * 4,
            },
            100,
        );
        rig.sprite(
            3,
            SpriteDef {
                y: 140,
                x: 250,
                w: 1,
                h: 1,
                attr: SOLID + 16 * 5,
            },
            0,
        );
        let f = rig.field();
        rig.check(&f, "link 100");
        assert_eq!(rig.p.read_status(0, false) & 0x40, 0);
    }
}

/// A write immediately before the latch changes the next row. A write
/// immediately after it must wait one more row, in either width.
#[test]
fn window_registers_latch_at_the_counter_edge() {
    for (h40, edge, width) in [(true, 0x148, 320), (false, 0x108, 256)] {
        for reg in [17, 18] {
            let mut rig = Rig::new(Region::Ntsc, h40);
            rig.vram(PLANE_A, &vec![SOLID + 16 * 2; 64 * 32]);
            rig.vram(WINDOW, &vec![SOLID + 16 * 4; 64 * 32]);
            let f = rig.field_with(|r, line, h| {
                if line == 50 && h == edge - 1 {
                    r.reg(reg, 0x80);
                }
                if line == 50 && h == edge {
                    r.reg(reg, 0);
                }
            });
            for (line, index) in [(50, 2), (51, 4), (52, 2)] {
                for x in 0..width {
                    assert_eq!(f.at(line, x), u32::from(colour(index)));
                }
            }
        }
    }
}

/// Per-column vertical scroll is read at each column's name fetch: a VSRAM
/// write that pops on E6 (X = 109) reaches column 9 (fetched at X = 123)
/// on the same line, and column 8 (X = 107) only on the next line.
#[test]
fn column_vscroll_is_read_at_the_name_slot() {
    for (word, column, same_line) in [(18, 9, true), (16, 8, false)] {
        let mut rig = Rig::new(Region::Ntsc, true);
        rig.reg(11, 4);
        // Plane A cell rows alternate colour 2 / colour 3.
        let a: Vec<u16> = (0..64 * 32)
            .map(|i| SOLID + 16 * if (i / 64) % 2 == 0 { 2 } else { 3 })
            .collect();
        rig.vram(PLANE_A, &a);
        let mut armed = true;
        let f = rig.field_with(|r, line, h| {
            // Between E5 (X = 77) and E6 (X = 109), with the FIFO empty.
            if line == 60 && h == 0x1a + 90 && armed {
                armed = false;
                r.command(5, word * 2);
                assert!(r.p.write_data(8));
            }
        });
        let x = column * 16 + 4;
        let row = |line: usize, vs: usize| if ((line + vs) / 8) % 2 == 0 { 2 } else { 3 };
        assert_eq!(
            f.at(60, x),
            u32::from(colour(row(60, if same_line { 8 } else { 0 }))),
            "column {column}"
        );
        assert_eq!(f.at(61, x), u32::from(colour(row(61, 8))));
        assert_eq!(f.at(60, x - 16), u32::from(colour(row(60, 0))));
    }
}

/// Interlace: progressive fields report no parity; interlace modes
/// alternate even/odd. Mode 2 shows the field's own rows of 8×16 cells and
/// a one-tile sprite covers eight lines of each field. § Vertical counter,
/// § Planes and the window, § Sprites.
#[test]
fn interlace_parity_rows_and_double_height_sprites() {
    use top_bus::av::Parity;
    for lsm in [0u8, 2, 6] {
        let mut rig = Rig::new(Region::Ntsc, true);
        rig.reg(12, 0x81 | lsm);
        // Tile 2 is bytes 64–95 (8×8) or 128–191 (8×16). Row r has colour
        // 5 when r is even and 6 when odd, in both layouts.
        let rows = |n: usize| -> Vec<u16> {
            (0..2 * n)
                .map(|w| if (w / 2) % 2 == 0 { 0x5555 } else { 0x6666 })
                .collect()
        };
        rig.vram(64, &rows(8));
        rig.vram(128, &rows(16));
        rig.vram(PLANE_A, &vec![2; 64 * 32]);
        let mut parities = Vec::new();
        for _ in 0..4 {
            let _ = rig.field();
            parities.push(rig.p.raster().parity());
        }
        if lsm == 0 {
            assert!(parities.iter().all(|&p| p == Parity::Progressive));
        } else {
            assert_ne!(parities[0], parities[1]);
            assert_ne!(parities[0], Parity::Progressive);
        }
        // Mode 2: one field shows rows 2l (colour 5 on every line), the other
        // rows 2l + 1 (colour 6). Modes 0 and 1: row l of the 8-row tile.
        let mut seen = Vec::new();
        for _ in 0..2 {
            let f = rig.field();
            let column: Vec<u32> = (0..16).map(|line| f.at(line, 3)).collect();
            if lsm == 6 {
                let first = column[0];
                assert!(column.iter().all(|&c| c == first), "lsm=6 {column:x?}");
                seen.push(first);
            } else {
                for (line, &c) in column.iter().enumerate() {
                    assert_eq!(c, u32::from(colour(if line % 2 == 0 { 5 } else { 6 })));
                }
            }
        }
        if lsm == 6 {
            seen.sort_unstable();
            assert_eq!(seen, [u32::from(colour(5)), u32::from(colour(6))]);
            // A one-tile sprite spans 16 double-height rows: 8 lines of a field.
            // 64-byte cells: tile (SOLID + 144) / 2 is the solid colour 9 pair.
            rig.sprite(
                0,
                SpriteDef {
                    y: 0x100 + 64,
                    x: 200,
                    w: 1,
                    h: 1,
                    attr: (SOLID >> 1) + 72,
                },
                0,
            );
            let f = rig.field();
            let lines = (0..224)
                .filter(|&l| f.at(l, 72) == u32::from(colour(9)))
                .count();
            assert_eq!(lines, 8);
            assert_eq!(f.at(32, 72), u32::from(colour(9)));
        }
    }
}

/// Unused R10 bits remain outside the address table (U-0105).
#[test]
fn undecided_modes_return_errors_without_side_effects() {
    for size in [0x04u8, 0x40, 0xff] {
        let mut rig = Rig::new(Region::Ntsc, true);
        rig.reg(16, size);
        let mut result = Ok(());
        for _ in 0..2000 {
            if let Err(e) = rig.p.step_video(HACKS, &mut (), |_| None) {
                result = Err(e);
                break;
            }
        }
        assert_eq!(result, Err(RenderError::UnsupportedPlaneSize), "{size:#x}");
        let before = rig.p.scalars();
        assert_eq!(
            rig.p.step_video(HACKS, &mut (), |_| None),
            Err(RenderError::UnsupportedPlaneSize)
        );
        assert_eq!(rig.p.scalars(), before);
    }
}

/// Only the nine colour bits of a CRAM word reach the DAC code, whatever
/// the CPU wrote in the other bits. § Address map (CRAM is 9-bit colour),
/// ADR-0005 § 3.1 (bits 0–14 are the colour the DAC receives).
#[test]
fn cram_words_reach_the_dac_as_nine_bits() {
    let mut rig = Rig::new(Region::Ntsc, true);
    rig.vram(PLANE_A, &vec![SOLID + 16 * 5; 64 * 32]);
    rig.cram(5, 0xffff);
    rig.cram(1, 0x1111);
    let f = rig.field();
    assert_eq!(f.at(10, 10), 0xeee);
    assert_eq!(f.raw(10, 0x1a - 5), 0x000, "border backdrop index 1");
}

/// The window table is $1000-aligned in H40 and $800-aligned in H32
/// (§ $03), i.e. 32 rows of 64 or 32 cells. Window cells are not moved by
/// plane A's scroll: row = line / 8, column = x / 8.
#[test]
fn window_table_layout_and_no_scroll() {
    for h40 in [true, false] {
        let mut rig = Rig::new(Region::Pal, h40);
        let stride = if h40 { 64 } else { 32 };
        let table: Vec<u16> = (0..stride * 32)
            .map(|i| SOLID + 16 * u16::try_from(1 + (i % stride + 3 * (i / stride)) % 15).unwrap())
            .collect();
        rig.vram(WINDOW, &table);
        rig.vram(HSCROLL, &[37, 0]);
        rig.vsram(0, 21);
        rig.reg(17, 0x80); // window over the whole line
        let f = rig.field();
        for line in [0usize, 9, 100, 223] {
            for x in [0usize, 9, 100, 255] {
                let want = 1 + (x / 8 + 3 * (line / 8)) % 15;
                assert_eq!(
                    f.at(line, x),
                    u32::from(colour(want)),
                    "h40={h40} {line} {x}"
                );
            }
        }
    }
}

/// Phase 3 uses the previous row's tail and six early slots. At the
/// vertical transitions the schedule changes four slots into the burst.
#[test]
fn phase_three_fetches_at_both_vertical_transitions() {
    use top_bus::av::{Fetch, Layer, LayerSink};
    struct Slots(Vec<(u16, u16)>);
    impl LayerSink for Slots {
        const ENABLED: bool = true;
        fn fetch(&mut self, f: Fetch, _: &[u8]) {
            if matches!(f.layer, Layer::Sprite(_)) {
                self.0.push((f.line, f.slot));
            }
        }
    }
    for (h40, tail, hole, end, period) in [(true, 175, 198, 209, 420), (false, 143, 157, 169, 342)]
    {
        let mut rig = Rig::new(Region::Ntsc, h40);
        // Ten 4-wide sprites on line 224: 40 tile rows, 34 in the tail of 223.
        for i in 0..10u16 {
            rig.sprite(
                u32::from(i),
                SpriteDef {
                    y: 128 + 220,
                    x: 128 + i * 32,
                    w: 4,
                    h: 1,
                    attr: SOLID + 16,
                },
                if i < 9 {
                    u8::try_from(i + 1).unwrap()
                } else {
                    0
                },
            );
        }
        let _ = rig.field();
        let mut tap = Slots(Vec::new());
        for _ in 0..(262 * period) {
            rig.p
                .step_video(VideoHacks::STRICT, &mut tap, |_| None)
                .unwrap();
        }
        for (line, start, last, head) in [
            (223, tail, end, true),
            (224, tail, tail + 3, false),
            (511, tail + 4, end, true),
        ] {
            let mut observed: Vec<_> = tap
                .0
                .iter()
                .filter(|&&(l, _)| l == line)
                .map(|&(_, s)| s)
                .collect();
            observed.sort_unstable();
            let mut expected = if head {
                vec![1, 2, 3, 4, 6, 10]
            } else {
                vec![]
            };
            expected.extend((start..=last).filter(|&s| s != hole));
            assert_eq!(observed, expected, "line {line}, H40={h40}");
        }
    }
}

/// Colour 0 of any sprite palette is transparent for the line buffer and
/// for COL (§ Sprites, phase 3: "Nibble 0 does not overwrite"; § Status:
/// "Two non-zero sprite pixels overlapped").
#[test]
fn transparent_sprite_pixels_of_any_palette_never_collide() {
    for palette in 1..4u16 {
        let mut rig = Rig::new(Region::Ntsc, true);
        rig.sprite(
            0,
            SpriteDef {
                y: 140,
                x: 150,
                w: 2,
                h: 1,
                attr: SOLID + 16 * 3,
            },
            1,
        );
        rig.sprite(
            1,
            SpriteDef {
                y: 140,
                x: 154,
                w: 2,
                h: 1,
                attr: SOLID | palette << 13,
            },
            2,
        );
        rig.sprite(
            2,
            SpriteDef {
                y: 140,
                x: 158,
                w: 1,
                h: 1,
                attr: SOLID + 16 * 4,
            },
            0,
        );
        rig.p.read_status(0, false);
        let f = rig.field();
        rig.check(&f, &format!("palette {palette}"));
        // Sprite 2 overlaps sprite 0 only (x 158–165 against 150–165): COL.
        assert_eq!(rig.p.read_status(0, false) & 0x20, 0x20);
        rig.sprite(
            2,
            SpriteDef {
                y: 140,
                x: 300,
                w: 1,
                h: 1,
                attr: SOLID + 16 * 4,
            },
            0,
        );
        let f = rig.field();
        rig.check(&f, "apart");
        assert_eq!(
            rig.p.read_status(0, false) & 0x20,
            0,
            "palette {palette}: transparent overlap"
        );
    }
}

/// In H40 the window base ignores register $03 bit 1 (A11). § $03.
#[test]
fn h40_window_base_ignores_a11() {
    let mut rig = Rig::new(Region::Ntsc, true);
    rig.vram(WINDOW, &vec![SOLID + 16 * 6; 64 * 32]);
    rig.vram(WINDOW + 0x800, &vec![SOLID + 16 * 7; 32 * 32]);
    rig.reg(3, 0x2e);
    rig.reg(17, 0x80);
    let f = rig.field();
    assert_eq!(f.at(5, 5), u32::from(colour(6)));
    let mut rig = Rig::new(Region::Ntsc, false);
    rig.vram(WINDOW, &vec![SOLID + 16 * 6; 32 * 32]);
    rig.vram(WINDOW + 0x800, &vec![SOLID + 16 * 7; 32 * 32]);
    rig.reg(3, 0x2e);
    rig.reg(17, 0x80);
    let f = rig.field();
    assert_eq!(f.at(5, 5), u32::from(colour(7)), "H32 uses A11");
}

/// The field interval names the parity of the field it covers: it matches
/// the raster's odd flag during that field and alternates in interlace
/// (ADR-0005 § 3.1 `FieldInfo::parity`; crates/top-vdp/src/lib.rs § Vertical counter, odd
/// flag toggle just after the field edge).
#[test]
fn predicted_field_parity_matches_the_raster() {
    use top_bus::av::Parity;
    struct Discard;
    impl FrameSink for Discard {
        fn span(&mut self, _: Span, _: &[PixelCode]) {}
    }
    for lsm in [0u8, 2, 6] {
        let mut rig = Rig::new(Region::Pal, true);
        rig.reg(12, 0x81 | lsm);
        let mut cursor = VideoCursor { next_dot: 0 };
        let mut now = 0;
        let mut seen = Vec::new();
        for _ in 0..5 {
            let field = rig.p.raster().predict_field(now, cursor.next_dot).unwrap();
            rig.p
                .render_until(&mut cursor, field.end, HACKS, &mut (), &mut Discard, |_| {
                    None
                })
                .unwrap();
            now = field.end;
            let info = field.info(0, rig.p.raster(), cursor);
            if seen.len() > 1 {
                assert_eq!(info.parity, rig.p.raster().parity(), "lsm={lsm}");
            }
            seen.push(info.parity);
        }
        if lsm == 0 {
            assert!(seen.iter().all(|&p| p == Parity::Progressive));
        } else {
            assert!(
                seen[2..].windows(2).all(|w| w[0] != w[1]),
                "lsm={lsm} {seen:?}"
            );
        }
    }
}

/// Model 1 128 KiB map on the retail 64 KiB board. The sprite cache
/// snoops the full Y word; attribute and pattern fetches see one DRAM lane.
#[test]
fn wide_sprite_reaches_the_dac_through_upper_sat_and_pattern_banks() {
    let mut rig = Rig::new(Region::Ntsc, true);
    rig.p.blocks_mut(|b| assert!(b.fill(0, b.bytes().len(), 0)));
    rig.cram(3, colour(3));
    rig.reg(1, 0xc4);
    rig.reg(5, 0xd4);
    rig.reg(6, 0x20);
    rig.command(1, 0x1_a800);
    // Y = 160, one cell, tile 0, X = 144 (biased screen X = 16).
    rig.push(&[160, 0, 0, 144]);
    rig.command(1, 0x1_0000);
    rig.push(&[0xee33; 16]);
    let field = rig.field();
    for line in 32..40 {
        assert_eq!(field.at(line, 15), 0);
        for x in 16..24 {
            assert_eq!(field.at(line, x), u32::from(colour(3)));
        }
        assert_eq!(field.at(line, 24), 0);
    }
}

#[test]
fn multi_tile_sprite_mirrors_the_full_rectangle() {
    let mut rig = Rig::new(Region::Ntsc, true);
    for tile in 0..12u16 {
        let mut words = [(tile + 1) * 0x1111; 16];
        words[0] = (words[0] & 0xfff) | 0xf000;
        rig.vram(32 * (32 + u32::from(tile)), &words);
    }
    for (i, flip) in [0u16, 0x800, 0x1000, 0x1800].into_iter().enumerate() {
        rig.sprite(
            i as u32,
            SpriteDef {
                y: 148,
                x: 128 + 40 * i as u16,
                w: 4,
                h: 3,
                attr: 32 | flip,
            },
            if i == 3 { 0 } else { i as u8 + 1 },
        );
    }
    let f = rig.field();
    for i in 0..4 {
        for y in 0..24 {
            for x in 0..32 {
                let sx = if i & 1 == 0 { x } else { 31 - x };
                let sy = if i & 2 == 0 { y } else { 23 - y };
                let pixel = if sx % 8 == 0 && sy % 8 == 0 {
                    15
                } else {
                    1 + 3 * (sx / 8) + sy / 8
                };
                assert_eq!(f.at(20 + y, 40 * i + x), u32::from(colour(pixel)));
            }
        }
    }
}

#[test]
fn fine_scroll_at_left_and_right_window_edges() {
    for h40 in [true, false] {
        let mut rig = Rig::new(Region::Ntsc, h40);
        let names: Vec<_> = (0..64).map(|i| SOLID + 16 * (1 + i % 14)).collect();
        rig.vram(PLANE_A, &names);
        rig.vram(WINDOW, &[SOLID + 16 * 15; 64]);
        for right in [false, true] {
            rig.reg(17, 5 | if right { 128 } else { 0 });
            for scroll in [16usize, 19, 31] {
                rig.vram(HSCROLL, &[scroll as u16, 0]);
                let f = rig.field();
                for x in 48..112 {
                    let plane_x = x + if !right && (80..80 + scroll % 16).contains(&x) {
                        16
                    } else {
                        0
                    } - scroll;
                    let nib = if (x >= 80) == right {
                        15
                    } else {
                        1 + (plane_x / 8) % 14
                    };
                    assert_eq!(
                        f.at(1, x),
                        u32::from(colour(nib)),
                        "x={x} scroll={scroll} right={right}"
                    );
                }
            }
        }
    }
}

#[test]
fn h32_cram_dots_match_the_visible_x_column() {
    let mut rig = Rig::new(Region::Ntsc, false);
    let f = rig.field_with(|r, line, _| {
        if line == 50 {
            r.p.write_control(0xc012);
            r.p.write_control(0);
            let _ = r.p.write_data(0x0ea0);
        }
    });
    let dots: Vec<_> = (0..512)
        .filter(|&h| f.raw(50, h) == 0x0ea0)
        .map(|h| i32::try_from(h).unwrap() - 0x1a)
        .collect();
    let expected: Vec<_> = [
        -3, 13, 45, 61, 77, 109, 125, 141, 173, 189, 205, 235, 237, 267,
    ]
    .into_iter()
    .flat_map(|x| [x, x + 1])
    .collect();
    assert_eq!(dots, expected);
}

#[test]
fn interlace_sprite_uses_ten_bit_y_and_field_parity() {
    let mut rig = Rig::new(Region::Ntsc, true);
    rig.reg(12, 0x87);
    // Y=513 puts the first sprite row on doubled line 257.
    rig.sprite(
        0,
        SpriteDef {
            y: 513,
            x: 168,
            w: 1,
            h: 1,
            attr: 32,
        },
        0,
    );
    rig.vram(32 * 64, &[0x5555; 32]);
    let mut starts = Vec::new();
    for _ in 0..2 {
        let f = rig.field();
        let rows: Vec<_> = (0..224)
            .filter(|&l| f.at(l, 40) == u32::from(colour(5)))
            .collect();
        let start = if rig.p.raster().parity() == top_bus::av::Parity::Odd {
            128
        } else {
            129
        };
        assert_eq!(rows, (start..start + 8).collect::<Vec<_>>());
        starts.push(start);
    }
    assert_ne!(starts[0], starts[1]);
}
