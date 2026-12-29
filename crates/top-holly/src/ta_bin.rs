// SPDX-License-Identifier: MPL-2.0
//! # Tile accelerator output: parameters and object lists
//!
//! ## Overview
//!
//! [`TileAccelerator`] joins the input stage (`ta.rs`) with the stage that
//! writes the display list into texture memory. For every strip, sprite and
//! modifier volume triangle it stores one parameter block (three header words,
//! or five with two volumes, then the vertices) and adds an entry to the
//! object list of each tile that the bounding box touches. All addresses are
//! on the 32-bit path (`05000000`). (measured, \[1]; the program side \[2]
//! uses the same path; confidence high)
//!
//! Each list type has one block of object entries per tile, in row order, one
//! list type after the other from `TA_OL_BASE` on. The last word of a full
//! block links to a new block, taken from the area at `TA_NEXT_OPB`.
//!
//! ## Register map
//!
//! Read: `TA_OL_BASE`, `TA_ISP_BASE`, `TA_OL_LIMIT`, `TA_ISP_LIMIT`,
//! `TA_GLOB_TILE_CLIP`, `TA_ALLOC_CTRL`, `TA_NEXT_OPB_INIT`. Updated:
//! `TA_ITP_CURRENT` (bytes) and `TA_NEXT_OPB` (32-bit words, \[2]).
//!
//! ## Behaviour and quirks
//!
//! "Measured" means that a public hardware test program \[1] expects it.
//!
//! 1. Opening a list writes the end mark `F0000000` as the first word of every
//!    tile's block. When `TA_OL_LIMIT` equals `TA_OL_BASE`, or lies on the side
//!    away from the growth direction, no entries are written, and in the
//!    second case no end marks either. Parameters are still stored. A list
//!    without a block size behaves the same way. (measured)
//! 2. A strip is cut at the strip length of the last control word that set
//!    the group bit; it is one triangle after `TA_LIST_INIT`. A cut single
//!    triangle hands over the two vertices that keep the winding: vertex 2
//!    replaces vertex 0 and vertex 1 in turn. Longer pieces hand over their
//!    last two. (measured)
//! 3. A piece of one triangle becomes a triangle array entry, a sprite a quad
//!    array entry. When the same tile got the previous piece too and the kind,
//!    shadow bit and vertex size agree, the count of the entry grows instead,
//!    up to 16. (measured)
//! 4. Bit 21 of the stored ISP/TSP word is set when the bounding box, cut to
//!    the tile grid, is one tile. (measured)
//! 5. Coordinates: a negative one is left of or above the grid; the NaN and
//!    infinity encodings count as far outside on the side of their sign.
//!    (measured)
//! 6. Colours are stored packed. A floating component `c` becomes
//!    `256 * c - 1`, an intensity scales the face colour by `256 * i / 256`,
//!    both cut to 0..1 first and rounded down. The face alpha is not scaled.
//!    The face colours survive `TA_LIST_INIT`. (measured)
//! 7. The user clip field of every global parameter applies, with or without
//!    the group bit; the reserved value acts like "inside". A piece without a
//!    visible tile stores nothing. (measured from the stored parameters. The
//!    measured tile lists miss some entries when a list mixes clip modes,
//!    which is not modelled, U-5234)
//! 8. The parameter area ends exactly at `TA_ISP_LIMIT`: the words before it
//!    are written, the overflow interrupt is raised, and the entries for a
//!    piece that was cut short are still written. Words above the end of
//!    texture memory are lost and do not wrap. (measured)
//! 9. Blocks: when the next free block starts at the limit, the link is
//!    written and the block receives an end mark only. When the block ends at
//!    the limit it is used but not taken, so the next block is the same one
//!    again and links to itself. When one block remains after it, the overflow
//!    interrupt is raised. After a failed allocation the tile takes no more
//!    entries in this list. (measured, but only with blocks of 8 words)
//! 10. With downward growth `TA_NEXT_OPB` starts one block below
//!     `TA_NEXT_OPB_INIT`; the size of that block is the size of the opaque
//!     list. (measured) The distance to the next block is the block size of
//!     the open list, which is an assumption (U-5233).
//! 11. An end of list inside a strip raises the illegal parameter interrupt
//!     and stops the tile accelerator until `TA_LIST_INIT`. A strip of fewer
//!     than three vertices raises it and is dropped. A user tile clip or object
//!     list set inside a strip raises it. (measured)
//! 12. A global parameter inside a strip raises it too. The strip is filled up
//!     with copies of its last vertex and stored, and everything up to the end
//!     of the list is ignored. (measured for polygons with two or more
//!     vertices; one sequence with three such errors stores more, U-5224)
//! 13. `TA_LIST_CONT` starts a further pass of the same frame. It resets what
//!     `TA_LIST_INIT` resets, but leaves `TA_NEXT_OPB` and `TA_ITP_CURRENT`
//!     alone, so new blocks and parameters follow those of the pass before.
//!     The program must have moved `TA_OL_BASE`. (official \[3] §3.7.3.4,
//!     §8.4.2, confidence high)
//!
//! ## Known unknowns
//!
//! U-5224 (errors), U-5233 (blocks of different sizes), U-5234 (mixed clip
//! modes), and U-5841 (16 MiB NAOMI narrow-view page/bank layout). Object list
//! set parameters are ignored. The contents of `TA_OL_POINTERS` are not
//! implemented. Tiles past the 600 pointers of the chip get no list.
//!
//! ## References
//!
//! 1. Nathan Keynes, *lxdream*, tile accelerator test cases for the console:
//!    `test/testta.c`, `test/testta*.data`. <https://github.com/lxdream/lxdream>
//! 2. `KallistiOS`, `pvr_misc.c` and `pvr_buffers.c`.
//!    <https://github.com/KallistiOS/KallistiOS>
//! 3. Sega Enterprises, *Dreamcast / `Dev.Box` System Architecture*.
//! 4. `docs/research/naomi/README.md` §§1, 3, `docs/research/naomi/plan.md`
//!    §2.2, and `docs/unknowns/U-5841-naomi-vram-banks.md` (16 MiB CLX2 VRAM
//!    geometry, citing MAME `src/mame/sega/naomi.cpp:1313–1320,1532–1537` and
//!    Flycast `core/hw/pvr/pvr_mem.h:21–34`).

use top_pvr2_format::param::{
    Colour, ListType, ModifierTriangle, Pcw, PolygonGlobal, PolygonKind, SpriteGlobal,
    SpriteVertex, TileRect, UserClip, Vertex, VertexKind,
};
use top_state::Pod;

use crate::core_regs::{
    CoreRegs, TA_ALLOC_CTRL, TA_GLOB_TILE_CLIP, TA_ISP_BASE, TA_ISP_LIMIT, TA_ITP_CURRENT,
    TA_NEXT_OPB, TA_NEXT_OPB_INIT, TA_OL_BASE, TA_OL_LIMIT, TA_OL_POINTERS_LEN, TaAllocCtrl,
    TaGlobTileClip,
};
use crate::sb::{Interrupts, error};
use crate::ta::{InputState, Parameter, UNIT_WORDS};
use crate::vram::{self, Path, TextureMemory, VramGeometry};

/// End of an object list.
const END_MARK: u32 = 0xF000_0000;
/// Link to another block; the address is in bits 23:2.
const LINK: u32 = 0xE000_0000;
const TRIANGLE_ARRAY: u32 = 0x8000_0000;
const QUAD_ARRAY: u32 = 0xA000_0000;
/// Strip entry: the bit of the first triangle.
const FIRST_TRIANGLE: u32 = 0x4000_0000;
/// What two entries must share to be counted in one: kind, shadow and skip.
const SAME_ARRAY: u32 = 0xE1E0_0000;
/// The count of an array entry, bits 28:25.
const COUNT: u32 = 0x1E00_0000;
const ONE_MORE: u32 = 0x0200_0000;
/// Stored ISP/TSP word: bits that come from the program.
const ISP_KEPT: u32 = 0xFC1F_FFFF;
/// Stored ISP/TSP word: the piece lies in one tile.
const ONE_TILE: u32 = 1 << 21;

/// Address bits of the parameter area and of object lists.
const WORD_ADDRESS: u32 = 0x00FF_FFFC;
/// Address bits of the object list base and limit.
const BLOCK_ADDRESS: u32 = 0x00FF_FFE0;
/// Parameter offsets count from this part of `TA_ISP_BASE`.
const PARAMETER_BANK: u32 = 0x00F0_0000;

/// Words of a stored vertex: X, Y, Z and up to eight more.
const VERTEX_WORDS: usize = 11;
/// Vertices of the longest piece.
const MAX_VERTICES: usize = 8;
/// Slot of a tile whose list takes no more entries.
const CLOSED: u32 = u32::MAX;

/// What the last global parameter describes.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Pod)]
#[repr(u8)]
pub enum Shape {
    /// Triangle strips.
    #[default]
    Strip = 0,
    /// Modifier volume triangles.
    Volume = 1,
    /// Sprites.
    Quad = 2,
}

/// Which tiles the user tile clip leaves.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Pod)]
#[repr(u8)]
pub enum Clip {
    #[default]
    Off = 0,
    Inside = 1,
    Outside = 2,
}

impl Clip {
    const fn new(pcw: Pcw) -> Self {
        match pcw.user_clip() {
            UserClip::Disabled => Self::Off,
            UserClip::Reserved | UserClip::Inside => Self::Inside,
            UserClip::Outside => Self::Outside,
        }
    }
}

/// What the output stage accepts.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Pod)]
#[repr(u8)]
pub enum Gate {
    #[default]
    Open = 0,
    /// Nothing until the end of the list.
    NextList = 1,
    /// Nothing until `TA_LIST_INIT`.
    NextFrame = 2,
}

/// State of the output stage.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Pod)]
struct Output {
    #[id(1)]
    gate: Gate,
    /// The list whose tiles are set up.
    #[id(3)]
    list: Option<ListType>,
    /// Words per block of the open list; 0 stores no entries.
    #[id(4)]
    block_words: u32,
    /// Place of the end mark of each tile: byte address, and in bits 31:24 the
    /// index of that word in its block. [`CLOSED`] when the list is full.
    #[id(5)]
    slots: [u32; TA_OL_POINTERS_LEN],
    /// Tiles of the previous piece if it was a triangle or a quad.
    #[id(6)]
    previous: Option<TileRect>,
    /// Vertices per piece, set by the group bit.
    #[id(7)]
    #[range(3..9)]
    group_vertices: u32,
    #[id(8)]
    shape: Shape,
    #[id(9)]
    clip: Clip,
    #[id(10)]
    header: [u32; 5],
    #[id(11)]
    #[range(0..6)]
    header_words: u32,
    /// Words after X, Y and Z of a stored vertex.
    #[id(12)]
    #[range(0..9)]
    extra_words: u32,
    /// Shadow and skip fields of the object entries.
    #[id(13)]
    entry_fields: u32,
    /// Packed face colours for intensity vertices.
    #[id(14)]
    faces: [u32; 2],
    #[id(15)]
    vertices: [[u32; VERTEX_WORDS]; MAX_VERTICES],
    #[id(16)]
    count: u32,
    /// The next cut replaces vertex 1 instead of vertex 0.
    #[id(17)]
    odd: bool,
    /// The last vertex did not end its strip.
    #[id(18)]
    in_strip: bool,
}

impl Output {
    const START: Self = Self {
        gate: Gate::Open,
        list: None,
        block_words: 0,
        slots: [CLOSED; TA_OL_POINTERS_LEN],
        previous: None,
        group_vertices: 3,
        shape: Shape::Strip,
        clip: Clip::Off,
        header: [0; 5],
        header_words: 3,
        extra_words: 0,
        entry_fields: 0,
        faces: [0; 2],
        vertices: [[0; VERTEX_WORDS]; MAX_VERTICES],
        count: 0,
        odd: false,
        in_strip: false,
    };
}

/// The parts of the chip that the tile accelerator writes to.
struct Target<'a, M: TextureMemory + ?Sized> {
    regs: &'a mut CoreRegs,
    memory: &'a mut M,
    irq: &'a mut Interrupts,
    geometry: VramGeometry,
}

impl<M: TextureMemory + ?Sized> Target<'_, M> {
    fn load(&self, address: u32) -> u32 {
        u32::from_le_bytes(vram::read_with(
            self.memory.bytes(),
            Path::Narrow,
            address,
            self.geometry,
        ))
    }

    fn store(&mut self, address: u32, word: u32) {
        vram::write_with(
            self.memory,
            Path::Narrow,
            address,
            &word.to_le_bytes(),
            self.geometry,
        );
    }

    fn columns(&self) -> u32 {
        TaGlobTileClip(self.regs.read(TA_GLOB_TILE_CLIP)).tile_x_num() + 1
    }

    fn rows(&self) -> u32 {
        TaGlobTileClip(self.regs.read(TA_GLOB_TILE_CLIP)).tile_y_num() + 1
    }

    fn alloc(&self) -> TaAllocCtrl {
        TaAllocCtrl(self.regs.read(TA_ALLOC_CTRL))
    }

    /// Appends words to the parameter area. False when the limit cut them.
    fn parameters(&mut self, words: &[u32]) -> bool {
        let mut at = self.regs.read(TA_ITP_CURRENT);
        let limit = self.regs.read(TA_ISP_LIMIT) & WORD_ADDRESS;
        let mut complete = true;
        for &word in words {
            if at == limit {
                self.irq.raise_error(error::TA_PARAMETER_OVERFLOW);
                complete = false;
                break;
            }
            if self.geometry.contains(at) {
                self.store(at, word);
            }
            at = at.wrapping_add(4) & WORD_ADDRESS;
        }
        self.regs.set_status(TA_ITP_CURRENT, at);
        complete
    }

    /// Takes a block of `words` for a list and writes the link to it at
    /// `link` (quirk 9). Returns its address, `None` when nothing is left.
    fn block(&mut self, words: u32, link: u32) -> Option<u32> {
        let down = self.alloc().grow_downward();
        let next = i64::from(self.regs.read(TA_NEXT_OPB));
        let limit = i64::from((self.regs.read(TA_OL_LIMIT) & BLOCK_ADDRESS) / 4);
        let size = i64::from(words);
        // Going down, `next` lies one opaque block below the free area.
        let lead = i64::from(self.alloc().block_words(0));
        let (start, after, room, left) = if down {
            let start = next + lead - size;
            (start, start - lead, start - limit, start - lead - limit)
        } else {
            (next, next + size, limit - next, limit - next - size)
        };
        let wrap = i64::from(WORD_ADDRESS / 4);
        let address = u32::try_from(start & wrap).unwrap_or(0) * 4;
        self.store(link, LINK | address);
        if room <= 0 {
            if room == 0 {
                self.store(address, END_MARK);
            }
            return None;
        }
        if left > 0 {
            let after = u32::try_from(after & wrap).unwrap_or(0);
            self.regs.set_status(TA_NEXT_OPB, after);
            if left <= size {
                self.irq.raise_error(error::TA_OBJECT_LIST_OVERFLOW);
            }
        }
        Some(address)
    }
}

/// Whole part of a float times a power of two, for a value that is not
/// negative and below 2^24. `one` is the exponent field of the float whose
/// result is 1.
const fn scaled(bits: u32, one: u32) -> u32 {
    let exponent = (bits >> 23) & 0xFF;
    if exponent < one {
        0
    } else {
        ((bits & 0x007F_FFFF) | 0x0080_0000) >> (23 - (exponent - one))
    }
}

/// Tile column or row of a float coordinate (quirk 5).
fn tile(bits: u32) -> i64 {
    /// Farther than any grid.
    const FAR: u32 = 1 << 16;
    /// Exponent field of 32.0.
    const TILE: u32 = 127 + 5;
    if bits >> 31 != 0 {
        // Minus zero is still in the first tile.
        return if bits << 1 == 0 { 0 } else { -1 };
    }
    let tile = if bits >> 23 >= TILE + 16 {
        FAR
    } else {
        scaled(bits, TILE)
    };
    i64::from(tile)
}

/// `256 * c`, with `c` cut to 0..1 and rounded down (quirk 6).
const fn unit_256(bits: u32) -> u32 {
    if bits >> 31 != 0 {
        0
    } else if bits >> 23 >= 127 {
        256
    } else {
        scaled(bits, 127 - 8)
    }
}

/// Packs a floating ARGB colour (quirk 6).
fn pack(argb: [u32; 4]) -> u32 {
    argb.iter().fold(0, |packed, &component| {
        (packed << 8) | unit_256(component).saturating_sub(1)
    })
}

/// Scales the packed `face` colour, without its alpha (quirk 6).
const fn scale(face: u32, intensity: u32) -> u32 {
    let i = unit_256(intensity);
    let red_blue = (((face & 0x00FF_00FF) * i) >> 8) & 0x00FF_00FF;
    let green = (((face & 0x0000_FF00) * i) >> 8) & 0x0000_FF00;
    (face & 0xFF00_0000) | red_blue | green
}

fn stored_colour(colour: Colour, face: u32) -> u32 {
    match colour {
        Colour::Absent => 0,
        Colour::Packed(argb) => argb,
        Colour::Floating(argb) => pack(argb),
        Colour::Intensity(i) => scale(face, i),
    }
}

/// A bounding box in tiles that may leave the grid.
#[derive(Clone, Copy)]
struct Bounds {
    left: i64,
    top: i64,
    right: i64,
    bottom: i64,
}

impl Bounds {
    /// Box around some vertices.
    fn around(vertices: &[[u32; VERTEX_WORDS]]) -> Self {
        let mut bounds = Self {
            left: i64::MAX,
            top: i64::MAX,
            right: i64::MIN,
            bottom: i64::MIN,
        };
        for vertex in vertices {
            let (x, y) = (tile(vertex[0]), tile(vertex[1]));
            bounds.left = bounds.left.min(x);
            bounds.right = bounds.right.max(x);
            bounds.top = bounds.top.min(y);
            bounds.bottom = bounds.bottom.max(y);
        }
        bounds
    }

    fn contains(self, x: u32, y: u32) -> bool {
        let (x, y) = (i64::from(x), i64::from(y));
        (self.left..=self.right).contains(&x) && (self.top..=self.bottom).contains(&y)
    }

    /// The part inside `rect`, `None` when there is none.
    fn within(self, rect: TileRect) -> Option<TileRect> {
        let low = |value: i64, limit: u32| value.max(i64::from(limit));
        let high = |value: i64, limit: u32| value.min(i64::from(limit));
        let part = TileRect {
            x_min: u32::try_from(low(self.left, rect.x_min)).ok()?,
            y_min: u32::try_from(low(self.top, rect.y_min)).ok()?,
            x_max: u32::try_from(high(self.right, rect.x_max)).ok()?,
            y_max: u32::try_from(high(self.bottom, rect.y_max)).ok()?,
        };
        (part.x_min <= part.x_max && part.y_min <= part.y_max).then_some(part)
    }
}

fn inside(rect: TileRect, x: u32, y: u32) -> bool {
    (rect.x_min..=rect.x_max).contains(&x) && (rect.y_min..=rect.y_max).contains(&y)
}

impl Output {
    /// Raises the illegal parameter interrupt and forgets the strip.
    fn illegal(&mut self, to: &mut Target<'_, impl TextureMemory + ?Sized>) {
        to.irq.raise_error(error::TA_ILLEGAL_PARAMETER);
        self.count = 0;
        self.odd = false;
        self.in_strip = false;
    }

    fn take(
        &mut self,
        parameter: Parameter,
        input: &InputState,
        to: &mut Target<'_, impl TextureMemory + ?Sized>,
    ) {
        match parameter {
            Parameter::EndOfList(_) => {
                if self.in_strip {
                    self.illegal(to);
                    self.gate = Gate::NextFrame;
                } else {
                    self.gate = Gate::Open;
                }
                self.list = None;
            }
            _ if self.gate != Gate::Open => {}
            Parameter::UserTileClip(_) | Parameter::ObjectListSet { .. } => {
                if self.in_strip {
                    to.irq.raise_error(error::TA_ILLEGAL_PARAMETER);
                }
            }
            Parameter::Polygon(kind, words) => {
                if self.global(input, to) {
                    self.polygon(kind, &words);
                }
            }
            Parameter::ModifierVolume(words) => {
                if self.global(input, to) {
                    let isp = stored_isp(Pcw(words[0]), words[1]);
                    self.describe(Shape::Volume, Pcw(words[0]), [isp, 0, 0, 0, 0], 3);
                }
            }
            Parameter::Sprite(words) => {
                if self.global(input, to) {
                    self.sprite(&words);
                }
            }
            Parameter::Vertex(kind, words) => self.vertex(kind, &words, input, to),
        }
    }

    /// Common part of the global parameters. False when the parameter comes
    /// inside a strip (quirk 12).
    fn global(
        &mut self,
        input: &InputState,
        to: &mut Target<'_, impl TextureMemory + ?Sized>,
    ) -> bool {
        if self.in_strip {
            if self.count >= 2 {
                let last = self.vertices[self.count as usize - 1];
                self.vertices[self.count as usize..].fill(last);
                self.count = self.group_vertices;
                self.finish(input.user_clip, to);
            }
            self.illegal(to);
            self.gate = Gate::NextList;
            return false;
        }
        if let (None, Some(list)) = (self.list, input.list) {
            self.open(list, to);
        }
        true
    }

    /// Sets up the tiles of a list (quirk 1).
    fn open(&mut self, list: ListType, to: &mut Target<'_, impl TextureMemory + ?Sized>) {
        let (columns, rows, alloc) = (to.columns(), to.rows(), to.alloc());
        let first = to.regs.read(TA_OL_BASE) & BLOCK_ADDRESS;
        let limit = to.regs.read(TA_OL_LIMIT) & BLOCK_ADDRESS;
        let tiles = columns * rows;
        let index = list as usize;
        let words = alloc.block_words(index);
        let before: u32 = (0..index).map(|earlier| alloc.block_words(earlier)).sum();
        let wrong_side = if alloc.grow_downward() {
            limit > first
        } else {
            limit < first
        };
        self.list = Some(list);
        self.previous = None;
        self.slots = [CLOSED; TA_OL_POINTERS_LEN];
        self.block_words = 0;
        if words == 0 || wrong_side {
            return;
        }
        let mut address = first + 4 * tiles * before;
        for tile in 0..tiles as usize {
            address &= WORD_ADDRESS;
            to.store(address, END_MARK);
            if let Some(slot) = self.slots.get_mut(tile) {
                *slot = address;
            }
            address += 4 * words;
        }
        if limit != first {
            self.block_words = words;
        }
    }

    /// Stores what the vertices after a global parameter share.
    fn describe(&mut self, shape: Shape, pcw: Pcw, header: [u32; 5], header_words: u32) {
        self.shape = shape;
        self.clip = Clip::new(pcw);
        self.header = header;
        self.header_words = header_words;
        self.extra_words = 0;
        self.entry_fields = 0;
    }

    fn polygon(&mut self, kind: PolygonKind, words: &[u32; 16]) {
        let global = PolygonGlobal::parse(kind, words);
        let pcw = global.pcw;
        if pcw.group_enable() {
            self.group_vertices = pcw.strip_len() + 2;
        }
        let texture = |volume: usize| {
            if pcw.texture() {
                global.texture[volume].0
            } else {
                0
            }
        };
        let header = [
            stored_isp(pcw, global.isp_tsp.0),
            global.tsp[0].0,
            texture(0),
            global.tsp[1].0,
            texture(1),
        ];
        let volumes = 1 + u32::from(pcw.volume());
        self.describe(Shape::Strip, pcw, header, 1 + 2 * volumes);
        let skip = match (pcw.texture(), pcw.uv16()) {
            (false, _) => 1,
            (true, uv16) => 3 - u32::from(uv16) + u32::from(pcw.offset()),
        };
        self.extra_words = skip * volumes;
        self.entry_fields = (skip << 21) | (u32::from(pcw.shadow()) << 24);
        let faces = [
            global.face_base[0],
            global.face_base[1].or(global.face_offset),
        ];
        for (stored, face) in self.faces.iter_mut().zip(faces) {
            if let Some(face) = face {
                *stored = pack(face);
            }
        }
    }

    fn sprite(&mut self, words: &[u32; 16]) {
        let mut unit = [0; UNIT_WORDS];
        unit.copy_from_slice(&words[..UNIT_WORDS]);
        let global = SpriteGlobal::parse(&unit);
        let pcw = global.pcw;
        // Sprites always have 16-bit U and V.
        let isp = stored_isp(pcw, global.isp_tsp.0) | (1 << 22);
        let header = [isp, global.tsp.0, global.texture.0, 0, 0];
        self.describe(Shape::Quad, pcw, header, 3);
        self.extra_words = if pcw.texture() {
            2 + u32::from(pcw.offset())
        } else {
            1
        };
        self.entry_fields = self.extra_words << 21;
        self.faces = [global.base, global.offset];
    }

    fn vertex(
        &mut self,
        kind: VertexKind,
        words: &[u32; 16],
        input: &InputState,
        to: &mut Target<'_, impl TextureMemory + ?Sized>,
    ) {
        let last = Pcw(words[0]).end_of_strip();
        self.in_strip = !last;
        match self.shape {
            Shape::Strip => {
                let Some(vertex) = Vertex::parse(kind, words) else {
                    return;
                };
                self.vertices[self.count as usize] = self.stored_vertex(kind, &vertex);
                self.count += 1;
                if last && self.count < 3 {
                    self.illegal(to);
                } else if last || self.count == self.group_vertices {
                    self.finish(input.user_clip, to);
                    self.cut(last);
                }
            }
            Shape::Volume => {
                for (stored, xyz) in self
                    .vertices
                    .iter_mut()
                    .zip(ModifierTriangle::parse(words).abc)
                {
                    stored[..3].copy_from_slice(&xyz);
                }
                self.count = 3;
                self.finish(input.user_clip, to);
                self.count = 0;
            }
            Shape::Quad => {
                self.quad(kind, words);
                self.count = 4;
                self.finish(input.user_clip, to);
                self.count = 0;
            }
        }
    }

    /// Lays out a strip vertex the way it is stored: X, Y, Z, then for each
    /// volume the texture coordinates, the base and the offset colour.
    fn stored_vertex(&self, kind: VertexKind, vertex: &Vertex) -> [u32; VERTEX_WORDS] {
        let mut stored = [0; VERTEX_WORDS];
        stored[..3].copy_from_slice(&vertex.xyz);
        let two = match vertex.base[1] {
            Colour::Absent => 1,
            _ => 2,
        };
        let skip = (self.extra_words as usize / two).min(4);
        for volume in 0..two {
            let [u, v] = vertex.uv[volume];
            let (base_face, offset_face) = if two == 2 {
                (self.faces[volume], self.faces[volume])
            } else {
                (self.faces[0], self.faces[1])
            };
            let base = stored_colour(vertex.base[volume], base_face);
            let offset = stored_colour(vertex.offset[volume], offset_face);
            let words = match kind {
                VertexKind::P0
                | VertexKind::P1
                | VertexKind::P2
                | VertexKind::P9
                | VertexKind::P10 => [base, 0, 0, 0],
                VertexKind::P4
                | VertexKind::P6
                | VertexKind::P8
                | VertexKind::P12
                | VertexKind::P14 => [(u & 0xFFFF_0000) | (v >> 16), base, offset, 0],
                _ => [u, v, base, offset],
            };
            let start = 3 + volume * skip;
            stored[start..start + skip].copy_from_slice(&words[..skip]);
        }
        stored
    }

    /// Lays out a sprite. Only corner C carries the colours, and corner D has
    /// no depth.
    fn quad(&mut self, kind: VertexKind, words: &[u32; 16]) {
        let sprite = SpriteVertex::parse(kind, words);
        self.vertices = [[0; VERTEX_WORDS]; MAX_VERTICES];
        let textured = matches!(kind, VertexKind::Sprite1);
        for (corner, stored) in self.vertices.iter_mut().take(3).enumerate() {
            stored[..3].copy_from_slice(&sprite.abc[corner]);
            if textured {
                stored[3] = sprite.uv[corner];
            }
        }
        self.vertices[3][..2].copy_from_slice(&sprite.d);
        let colours = 3 + usize::from(textured);
        self.vertices[2][colours] = self.faces[0];
        if self.extra_words == 3 {
            self.vertices[2][colours + 1] = self.faces[1];
        }
    }

    /// Keeps the vertices that the next piece of the strip starts with
    /// (quirk 2), or none after the end of the strip.
    fn cut(&mut self, end: bool) {
        if end {
            self.count = 0;
            self.odd = false;
            return;
        }
        if self.count == 3 {
            self.vertices[usize::from(self.odd)] = self.vertices[2];
            self.odd = !self.odd;
        } else {
            let last = self.count as usize;
            self.vertices.copy_within(last - 2..last, 0);
        }
        self.count = 2;
    }

    /// Stores one piece and enters it into the lists of its tiles.
    fn finish(&mut self, user_clip: TileRect, to: &mut Target<'_, impl TextureMemory + ?Sized>) {
        let count = self.count as usize;
        let grid = TileRect {
            x_min: 0,
            y_min: 0,
            x_max: to.columns() - 1,
            y_max: to.rows() - 1,
        };
        let bounds = Bounds::around(&self.vertices[..count]);
        let Some(on_grid) = bounds.within(grid) else {
            return;
        };
        let mut area = on_grid;
        match self.clip {
            Clip::Off => {}
            Clip::Inside => match bounds.within(TileRect {
                x_max: user_clip.x_max.min(grid.x_max),
                y_max: user_clip.y_max.min(grid.y_max),
                ..user_clip
            }) {
                Some(part) => area = part,
                None => return,
            },
            Clip::Outside => {
                if inside(user_clip, area.x_min, area.y_min)
                    && inside(user_clip, area.x_max, area.y_max)
                {
                    return;
                }
            }
        }

        let mut header = self.header;
        if on_grid.x_min == on_grid.x_max && on_grid.y_min == on_grid.y_max {
            header[0] |= ONE_TILE;
        }
        let bank = to.regs.read(TA_ISP_BASE) & PARAMETER_BANK;
        let start = to.regs.read(TA_ITP_CURRENT);
        let mut entry = ((start.wrapping_sub(bank) >> 2) & 0x001F_FFFF) | self.entry_fields;
        let mut complete = to.parameters(&header[..self.header_words as usize]);
        if to.regs.read(TA_ITP_CURRENT) == start {
            return;
        }
        let words = 3 + self.extra_words as usize;
        for vertex in &self.vertices[..count] {
            complete = complete && to.parameters(&vertex[..words]);
        }

        let array = count == 3 || self.shape == Shape::Quad;
        if array {
            entry |= if count == 3 {
                TRIANGLE_ARRAY
            } else {
                QUAD_ARRAY
            };
        }
        if self.block_words != 0 {
            for y in area.y_min..=area.y_max {
                for x in area.x_min..=area.x_max {
                    if self.clip == Clip::Outside && inside(user_clip, x, y) {
                        continue;
                    }
                    let mut entry = entry;
                    if !array {
                        for (n, triangle) in self.vertices[..count].windows(3).enumerate() {
                            if Bounds::around(triangle).contains(x, y) {
                                entry |= FIRST_TRIANGLE >> n;
                            }
                        }
                    }
                    let grow = array && self.previous.is_some_and(|last| inside(last, x, y));
                    self.enter(y * to.columns() + x, entry, grow, to);
                }
            }
        }
        self.previous = array.then_some(area);
    }

    /// Adds one entry to the list of a tile. With `grow` the count of the last
    /// entry may go up instead (quirk 3).
    fn enter(
        &mut self,
        tile: u32,
        entry: u32,
        grow: bool,
        to: &mut Target<'_, impl TextureMemory + ?Sized>,
    ) {
        let Some(slot) = self.slots.get_mut(tile as usize) else {
            return;
        };
        if *slot == CLOSED {
            return;
        }
        let (mut address, mut index) = (*slot & WORD_ADDRESS, *slot >> 24);
        if grow && index > 0 {
            let before = address.wrapping_sub(4) & WORD_ADDRESS;
            let last = to.load(before);
            if (last ^ entry) & SAME_ARRAY == 0 && last & COUNT != COUNT {
                to.store(before, last + ONE_MORE);
                return;
            }
        }
        if index == self.block_words - 1 {
            let Some(block) = to.block(self.block_words, address) else {
                *slot = CLOSED;
                return;
            };
            address = block;
            index = 0;
        }
        to.store(address, entry);
        address = (address + 4) & WORD_ADDRESS;
        to.store(address, END_MARK);
        *slot = address | ((index + 1) << 24);
    }
}

/// The ISP/TSP word as it is stored: bits 25:22 repeat the texture, offset,
/// Gouraud and 16-bit U/V bits of the control word. The offset bit counts only
/// with a texture.
fn stored_isp(pcw: Pcw, word: u32) -> u32 {
    (word & ISP_KEPT)
        | (u32::from(pcw.texture()) << 25)
        | (u32::from(pcw.texture() && pcw.offset()) << 24)
        | (u32::from(pcw.gouraud()) << 23)
        | (u32::from(pcw.uv16()) << 22)
}

/// The polygon path of the tile accelerator, from the input units to the
/// display list in texture memory.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Pod)]
pub struct TileAccelerator {
    #[id(1)]
    input: InputState,
    #[id(2)]
    output: Output,
}

impl Default for TileAccelerator {
    fn default() -> Self {
        Self::new()
    }
}

impl TileAccelerator {
    /// After power-on: nothing is accepted before `TA_LIST_INIT`.
    #[must_use]
    pub fn new() -> Self {
        Self {
            input: InputState::default(),
            output: Output {
                gate: Gate::NextFrame,
                ..Output::START
            },
        }
    }

    /// Whether the strip has room for its next vertex. A saved state is checked
    /// with it.
    #[must_use]
    pub const fn is_valid(&self) -> bool {
        self.output.count < self.output.group_vertices
    }

    /// The input stage.
    #[must_use]
    pub const fn input(&self) -> &InputState {
        &self.input
    }

    /// `TA_LIST_INIT`: starts a frame (quirk 10).
    pub fn list_init(&mut self, regs: &mut CoreRegs) {
        self.list_continue();
        regs.set_status(TA_ITP_CURRENT, regs.read(TA_ISP_BASE) & WORD_ADDRESS);
        let alloc = TaAllocCtrl(regs.read(TA_ALLOC_CTRL));
        let mut next = (regs.read(TA_NEXT_OPB_INIT) & BLOCK_ADDRESS) / 4;
        if alloc.grow_downward() {
            next = next.wrapping_sub(alloc.block_words(0)) & (WORD_ADDRESS / 4);
        }
        regs.set_status(TA_NEXT_OPB, next);
    }

    /// `TA_LIST_CONT`: starts a further pass of the frame (quirk 13).
    pub fn list_continue(&mut self) {
        self.input.start();
        self.output = Output {
            faces: self.output.faces,
            ..Output::START
        };
    }

    /// Takes one unit of the polygon path using Dreamcast 8 MiB VRAM geometry.
    /// `memory` is the texture memory in the order that `vram.rs` describes.
    ///
    /// # Panics
    ///
    /// When `memory` is shorter than [`vram::SIZE`].
    pub fn feed<M: TextureMemory + ?Sized>(
        &mut self,
        unit: &[u32; UNIT_WORDS],
        regs: &mut CoreRegs,
        memory: &mut M,
        irq: &mut Interrupts,
    ) {
        self.feed_with(unit, regs, memory, irq, VramGeometry::DREAMCAST);
    }

    /// Takes one unit of the polygon path for `geometry` (`8 MiB` Dreamcast or
    /// `16 MiB` NAOMI). `memory` is the texture memory in the order that
    /// `vram.rs` describes.
    ///
    /// # Panics
    ///
    /// When `memory` is shorter than `geometry.bytes()`.
    pub fn feed_with<M: TextureMemory + ?Sized>(
        &mut self,
        unit: &[u32; UNIT_WORDS],
        regs: &mut CoreRegs,
        memory: &mut M,
        irq: &mut Interrupts,
        geometry: VramGeometry,
    ) {
        if self.output.gate == Gate::NextFrame {
            return;
        }
        if let Some(parameter) = self.input.feed(unit, irq) {
            let mut target = Target {
                regs,
                memory,
                irq,
                geometry,
            };
            self.output.take(parameter, &self.input, &mut target);
        }
    }
}
