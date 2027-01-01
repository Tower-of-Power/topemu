// SPDX-License-Identifier: MPL-2.0
//! Picture of the PS6406B, one line at a time.
//!
//! # Overview
//! A line starts as one colour. Objects, four background layers and an
//! overlay of the line cover it in the order of eight priorities.
//! Single-source \[1].
//!
//! # Register map
//! Longs of the control block, the big-endian block at V+5FFE0.
//! ```text
//! 00, 04  eight opacity bytes for objects
//! 08      31-16 four priorities of 4 bits for the object classes
//!         3-0   priority of the overlay
//! 18      one byte per layer. Bit 7 line control, bits 6-0 control bank
//! 1C      31-24 bank of the fill and the overlay. From bit 15 down, four
//!         bits per layer: 8 enabled, 4 eight-bit pixels, 1 double height
//! ```
//! A control bank has one long per line at 000 (scrolls) and at 400
//! (priority, zoom, opacity, tile bank). Without line control layer n reads
//! slot 252 + n of both. An object has four longs: position, shape, tile
//! and an unused one \[1].
//!
//! # Behaviour and quirks
//! 1. At equal priority objects come first, then layers 0 to 3, then the
//!    overlay. Priorities above 7 never show.
//! 2. A dot keeps the list position of the last object on it. An object
//!    that comes earlier in the list never covers it again, even at a
//!    higher priority. The comparison source exempts the first entry of
//!    the list. Here it follows the rule (model, U-6512).
//! 3. Pen 0 is transparent. With eight-bit pixels a palette still starts
//!    every 16 colours. Backgrounds wrap at colour 4095, objects do not.
//! 4. Bit 7 of an opacity selects coverage by pen: full up to BF, fading to
//!    nothing at FF. Otherwise bits 5-0 go from full at 0 to nothing at 63.
//! 5. The overlay replaces the line when bit 7 is set. Otherwise bits 6-0
//!    weigh it in steps of 1/128.
//! 6. Steps have ten fractional bits. An object starts at the corner of its
//!    first source dot, and its scaled size rounds to the nearest dot. A
//!    step of 0 hides it. A reflection turns the whole rectangle.
//! 7. A background step is 65536 / (64 + zoom), cut to a whole number. The
//!    scroll is subtracted after the scale. Tile banks below 0A are ignored.
//! 8. A tile beyond the fitted graphics ROMs has only pen 0.
//!
//! # Known unknowns
//! U-6510 registers, U-6511 sampling, U-6512 priorities and blending.
//!
//! # References
//! - \[1] `docs/research/psikyo-sh2/README.md` §3 and its source keys.

use crate::bus::load;
use alloc::{boxed::Box, vec, vec::Vec};
use top_state::MemBlock;

/// Visible dots of a line.
pub(crate) const WIDTH: usize = 320;
/// Bytes of a bank.
const BANK: usize = 0x800;
const LIST: usize = 0x3800;
const ENTRIES: usize = 0x400;
/// First bank that can hold tiles.
const FIRST_MAP: u32 = 0x0a;
const UNITY: u32 = 1 << 10;
/// Weight of a source that replaces what is below.
const FULL: u32 = 256;

/// Amount of work done. It never feeds back into the board.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct VideoCounters {
    /// Object lists read from the captured banks.
    pub lists: u64,
    /// Walks over the objects of one line. One per line that nothing
    /// changed while it was drawn.
    pub walks: u64,
    /// Object spans after clipping.
    pub spans: u64,
    /// Background rows.
    pub rows: u64,
    /// Dots that an object or a layer covered.
    pub covered: u64,
    /// Visible writes that found passed dots to draw first.
    pub flushes: u64,
}

/// Memory of the chip as the line that is being drawn sees it.
#[derive(Clone, Copy)]
pub(crate) struct Source<'a> {
    pub banks: &'a [u8],
    pub colours: &'a [u8],
    pub zoom: &'a [u8],
    pub control: &'a [u8],
    pub captured: &'a [u8],
    pub graphics: &'a [u8],
}

impl Source<'_> {
    fn control(&self, offset: usize) -> u32 {
        load(self.control, offset, 4)
    }

    fn slot(&self, bank: u32, half: usize, slot: usize) -> u32 {
        load(self.banks, bank as usize * BANK + half + slot * 4, 4)
    }

    fn colour(&self, index: usize) -> u32 {
        load(self.colours, index * 4, 4) >> 8
    }

    fn step(&self, index: u32) -> u32 {
        load(self.zoom, index as usize * 2, 2)
    }

    /// Bank of the fill and the overlay, if it exists.
    fn fill_bank(&self) -> Option<u32> {
        Some(self.control(0x1c) >> 24).filter(|&bank| bank < 32)
    }

    fn layer(&self, number: usize) -> Option<Layer> {
        let mode = self.control(0x1c) >> (12 - 4 * number) & 15;
        let selector = self.control(0x18) >> (24 - 8 * number) & 0xff;
        let bank = selector & 0x7f;
        (mode & 8 != 0 && bank < 32).then_some(Layer {
            bank,
            by_line: selector & 0x80 != 0,
            slot: 252 + number,
            deep: mode & 4 != 0,
            tall: mode & 1 != 0,
        })
    }

    /// Banks that can reach the picture, one bit each.
    pub(crate) fn banks_in_use(&self) -> u32 {
        let mut used = self.fill_bank().map_or(0, |bank| 1 << bank);
        for layer in (0..4).filter_map(|number| self.layer(number)) {
            used |= 1 << layer.bank;
            if layer.by_line {
                used |= u32::MAX << FIRST_MAP;
            } else {
                let map = self.slot(layer.bank, 0x400, layer.slot) & 0x1f;
                used |= 1 << map | 1 << ((map + 1) & 0x1f);
            }
        }
        used
    }
}

#[derive(Clone, Copy)]
struct Layer {
    bank: u32,
    by_line: bool,
    slot: usize,
    deep: bool,
    tall: bool,
}

/// One line of a layer.
#[derive(Clone, Copy)]
struct Row {
    priority: u32,
    /// Offset of 32 tile entries.
    entries: usize,
    /// Line inside the tiles.
    line: usize,
    scroll: u32,
    step: u32,
    opacity: Opacity,
    deep: bool,
}

#[derive(Clone, Copy)]
enum Opacity {
    Flat(u32),
    ByPen,
}

/// Weight of a six-bit opacity, out of 256.
const fn weight(opacity: u32) -> u32 {
    let left = 63 - (opacity & 63);
    let wide = left << 2 | left >> 4;
    // 255 is solid, so the last step counts double.
    wide + wide / 255
}

impl Opacity {
    const fn new(byte: u32) -> Self {
        if byte & 0x80 == 0 {
            Self::Flat(weight(byte))
        } else {
            Self::ByPen
        }
    }

    fn of(self, pen: u8) -> u32 {
        match self {
            Self::Flat(weight) => weight,
            Self::ByPen if pen < 0xc0 => FULL,
            Self::ByPen => weight(u32::from(pen)),
        }
    }
}

/// Blend two colours of 24 bits. Each component is cut, not rounded.
const fn mix(below: u32, above: u32, weight: u32) -> u32 {
    const EVEN: u32 = 0x00ff_00ff;
    const ODD: u32 = 0x0000_ff00;
    let rest = FULL - weight;
    let even = (above & EVEN) * weight + (below & EVEN) * rest;
    let odd = (above & ODD) * weight + (below & ODD) * rest;
    even >> 8 & EVEN | odd >> 8 & ODD
}

/// An object whose shape is already on the screen.
#[derive(Clone, Copy)]
struct Object {
    x: i32,
    y: i32,
    /// Size on the screen and in tiles.
    extent: [i32; 2],
    tiles_across: u32,
    step: [u32; 2],
    reflect: [bool; 2],
    class: usize,
    tile: u32,
    opacity: usize,
    deep: bool,
    /// First colour.
    palette: usize,
}

/// Dots that a length of `tiles` covers, 0 for a step of 0.
fn extent(tiles: u32, step: u32) -> i32 {
    // At most 2^18.
    let size = (tiles * 16 * UNITY * UNITY)
        .checked_div(step)
        .map_or(0, |size| (size + UNITY / 2) / UNITY);
    i32::try_from(size).unwrap_or(i32::MAX)
}

const fn signed(field: u32) -> i32 {
    i32::from_ne_bytes((field << 22).to_ne_bytes()) >> 22
}

impl Object {
    fn read(source: &Source, entry: u32) -> Self {
        let at = (entry & 0x3ff) as usize * 16;
        let [place, shape, tile] = [0, 4, 8].map(|long| load(source.captured, at + long, 4));
        let step = [shape & 0xff, shape >> 16 & 0xff].map(|index| source.step(index));
        let tiles = [(shape >> 8 & 15) + 1, (shape >> 24 & 15) + 1];
        let hidden = step.contains(&0);
        let size = |axis: usize| {
            if hidden {
                0
            } else {
                extent(tiles[axis], step[axis])
            }
        };
        Self {
            x: signed(place),
            y: signed(place >> 16),
            extent: [size(0), size(1)],
            tiles_across: tiles[0],
            step,
            reflect: [shape >> 15 & 1 != 0, shape >> 31 != 0],
            class: (shape >> 12 & 3) as usize,
            tile: tile & 0x7_ffff,
            opacity: (tile >> 20 & 7) as usize,
            deep: tile >> 23 & 1 != 0,
            palette: (tile >> 24) as usize * 16,
        }
    }

    /// Visible lines that it covers.
    fn lines(&self, height: usize) -> core::ops::Range<usize> {
        let clip = |line: i32| usize::try_from(line).unwrap_or(0).min(height);
        clip(self.y)..clip(self.y + self.extent[1])
    }

    /// Source dot under dot `at` of the rectangle.
    fn sample(&self, axis: usize, at: i32) -> u32 {
        let at = if self.reflect[axis] {
            self.extent[axis] - 1 - at
        } else {
            at
        };
        (at.unsigned_abs() * self.step[axis]) / UNITY
    }
}

/// Pens of one row of a tile.
fn pens(graphics: &[u8], tile: u32, deep: bool, row: usize) -> [u8; 16] {
    let mut pens = [0; 16];
    let stride = if deep { 16 } else { 8 };
    let at = (tile as usize * 16 + row) * stride;
    let Some(bytes) = graphics.get(at..at + stride) else {
        return pens;
    };
    if deep {
        pens.copy_from_slice(bytes);
    } else {
        for (pair, byte) in pens.chunks_exact_mut(2).zip(bytes) {
            pair[0] = byte >> 4;
            pair[1] = byte & 15;
        }
    }
    pens
}

/// Progress through one field and the objects of its lines. The dots are in
/// a memory block of three bytes each, and everything here can be found again
/// from the memories and the place of the beam.
pub(crate) struct Picture {
    /// Dots of this field that are final.
    drawn: usize,
    /// Objects in list order, and for each line the ones that cover it.
    objects: Vec<Object>,
    first: Box<[u32]>,
    members: Vec<u16>,
    /// The objects do not match the captured banks or the scales.
    stale: bool,
    pub counters: VideoCounters,
}

impl Picture {
    pub(crate) fn new(height: usize) -> Self {
        Self {
            drawn: 0,
            objects: Vec::new(),
            first: vec![0; height + 1].into_boxed_slice(),
            members: Vec::new(),
            stale: true,
            counters: VideoCounters::default(),
        }
    }

    /// Draw the dots before number `passed` that are still missing.
    pub(crate) fn draw(&mut self, source: &Source, passed: usize, frame: &mut MemBlock) {
        let passed = passed.min(frame.len() / 3);
        if self.drawn >= passed {
            return;
        }
        if self.stale {
            self.sort(source);
        }
        while self.drawn < passed {
            let line = self.drawn / WIDTH;
            let start = line * WIDTH;
            let end = passed.min(start + WIDTH);
            self.line(source, line, self.drawn - start, end - start, frame);
            self.drawn = end;
        }
    }

    /// Dots up to `passed` are about to see a change.
    pub(crate) fn flush(&mut self, source: &Source, passed: usize, frame: &mut MemBlock) {
        self.counters.flushes += u64::from(self.drawn < passed);
        self.draw(source, passed, frame);
    }

    /// Objects or their scales changed.
    pub(crate) fn resort(&mut self) {
        self.stale = true;
    }

    /// The next dot is the first one of a field.
    pub(crate) fn restart(&mut self) {
        self.drawn = 0;
        self.stale = true;
    }

    /// The memories came from a saved state, with `passed` final dots.
    pub(crate) fn resume(&mut self, passed: usize) {
        self.drawn = passed;
        self.stale = true;
    }

    /// Read the list and find the objects of each line.
    fn sort(&mut self, source: &Source) {
        self.stale = false;
        self.counters.lists += 1;
        self.objects.clear();
        for entry in 0..ENTRIES {
            let entry = load(source.captured, LIST + entry * 2, 2);
            self.objects.push(Object::read(source, entry));
            if entry & 0x4000 != 0 {
                break;
            }
        }
        let height = self.first.len() - 1;
        self.first.fill(0);
        for object in &self.objects {
            for line in object.lines(height) {
                self.first[line + 1] += 1;
            }
        }
        for line in 0..height {
            self.first[line + 1] += self.first[line];
        }
        self.members.clear();
        self.members.resize(self.first[height] as usize, 0);
        // Fill each line from its end, so that `first` ends up right.
        for (order, object) in self.objects.iter().enumerate().rev() {
            let order = u16::try_from(order).unwrap_or(u16::MAX);
            for line in object.lines(height) {
                let next = &mut self.first[line + 1];
                *next -= 1;
                self.members[*next as usize] = order;
            }
        }
        // Each entry moved down to the start of its line.
        self.first.copy_within(1.., 0);
        self.first[height] = u32::try_from(self.members.len()).unwrap_or(u32::MAX);
    }

    /// Draw dots `from..to` of a line.
    fn line(&mut self, source: &Source, line: usize, from: usize, to: usize, frame: &mut MemBlock) {
        let Self {
            objects,
            first,
            members,
            counters,
            ..
        } = self;
        let mut dots = [0; WIDTH];
        let mut run = Run {
            source,
            dots: &mut dots[..to - from],
            from: i32::try_from(from).unwrap_or(0),
            order: [0; WIDTH],
            counters,
        };
        let fill_bank = source.fill_bank();
        run.dots
            .fill(fill_bank.map_or(0, |bank| source.slot(bank, 0, line) >> 8));
        let overlay = fill_bank.map(|bank| source.slot(bank, 0x400, line));
        let classes = source.control(8);
        let class = |number: usize| classes >> (28 - 4 * number) & 15;
        let members = &members[first[line] as usize..first[line + 1] as usize];
        let rows = [0, 1, 2, 3].map(|number| row(source, number, line));

        let mut used = 1u32 << (classes & 15);
        for (number, row) in rows.iter().enumerate() {
            used |= 1 << class(number);
            used |= row.map_or(0, |row| 1 << row.priority);
        }
        run.counters.walks += 1;
        run.counters.rows += rows.iter().flatten().count() as u64;
        for priority in (0..8).filter(|priority| used >> priority & 1 != 0) {
            for &order in members {
                let object = &objects[usize::from(order)];
                if class(object.class) == priority {
                    run.object(object, order + 1, line);
                }
            }
            for row in rows.iter().flatten().filter(|row| row.priority == priority) {
                run.row(row);
            }
            if let Some(overlay) = overlay.filter(|_| classes & 15 == priority) {
                run.overlay(overlay);
            }
        }
        let written = frame.update((line * WIDTH + from) * 3, (to - from) * 3, |bytes| {
            for (rgb, dot) in bytes.chunks_exact_mut(3).zip(dots) {
                rgb.copy_from_slice(&dot.to_be_bytes()[1..]);
            }
        });
        debug_assert!(written);
    }
}

/// What a layer shows on a line.
fn row(source: &Source, number: usize, line: usize) -> Option<Row> {
    let layer = source.layer(number)?;
    let slot = if layer.by_line { line } else { layer.slot };
    let scroll = source.slot(layer.bank, 0, slot);
    let [priority, zoom, opacity, map] = source.slot(layer.bank, 0x400, slot).to_be_bytes();
    let map = u32::from(map);
    if priority > 7 || !(FIRST_MAP..32).contains(&map) {
        return None;
    }
    let height = if layer.tall { 512 } else { 256 };
    let y = (line + height - (scroll >> 16 & 0x1ff) as usize % height) % height;
    let bank = (map as usize + y / 256) % 32;
    Some(Row {
        priority: u32::from(priority),
        entries: bank * BANK + y % 256 / 16 * 128,
        line: y % 16,
        scroll: scroll & 0x1ff,
        step: 64 * UNITY / (64 + u32::from(zoom)),
        opacity: Opacity::new(u32::from(opacity)),
        deep: layer.deep,
    })
}

/// Consecutive dots of one line.
struct Run<'a> {
    source: &'a Source<'a>,
    dots: &'a mut [u32],
    /// Screen position of the first one.
    from: i32,
    /// Position in the list of the object on each dot, from 1.
    order: [u16; WIDTH],
    counters: &'a mut VideoCounters,
}

impl Run<'_> {
    fn object(&mut self, object: &Object, order: u16, line: usize) {
        let end = self.from + i32::try_from(self.dots.len()).unwrap_or(0);
        let (from, to) = (
            object.x.max(self.from),
            end.min(object.x + object.extent[0]),
        );
        if from >= to {
            return;
        }
        self.counters.spans += 1;
        let y = object.sample(1, i32::try_from(line).unwrap_or(0) - object.y);
        let first = object.tile + y / 16 * object.tiles_across;
        let opacity = Opacity::new(u32::from(self.source.control[object.opacity]));
        let mut column = u32::MAX;
        let mut row = [0; 16];
        let mut covered = 0;
        let index = |x: i32| usize::try_from(x - self.from).unwrap_or(0);
        let range = index(from)..index(to);
        let spots = self.dots[range.clone()]
            .iter_mut()
            .zip(&mut self.order[range]);
        for (at, (dot, holder)) in (from - object.x..).zip(spots) {
            let x = object.sample(0, at);
            if x / 16 != column {
                column = x / 16;
                let tile = (first + column) & 0x7_ffff;
                row = pens(self.source.graphics, tile, object.deep, (y % 16) as usize);
            }
            let pen = row[(x % 16) as usize];
            if pen == 0 || *holder > order {
                continue;
            }
            *holder = order;
            covered += 1;
            let colour = self.source.colour(object.palette + usize::from(pen));
            *dot = mix(*dot, colour, opacity.of(pen));
        }
        self.counters.covered += covered;
    }

    fn row(&mut self, row: &Row) {
        let mut column = u32::MAX;
        let mut pen_row = [0; 16];
        let mut palette = 0;
        let mut covered = 0;
        for (x, dot) in (self.from.unsigned_abs()..).zip(self.dots.iter_mut()) {
            let x = (x * row.step / UNITY).wrapping_sub(row.scroll) & 0x1ff;
            if x / 16 != column {
                column = x / 16;
                let entry = load(self.source.banks, row.entries + column as usize * 4, 4);
                palette = (entry >> 24) as usize * 16;
                pen_row = pens(self.source.graphics, entry & 0x7_ffff, row.deep, row.line);
            }
            let pen = pen_row[(x % 16) as usize];
            if pen == 0 {
                continue;
            }
            covered += 1;
            let colour = self.source.colour((palette + usize::from(pen)) & 0xfff);
            *dot = mix(*dot, colour, row.opacity.of(pen));
        }
        self.counters.covered += covered;
    }

    fn overlay(&mut self, value: u32) {
        let weight = if value & 0x80 == 0 {
            (value & 0x7f) * 2
        } else {
            FULL
        };
        if weight != 0 {
            for dot in self.dots.iter_mut() {
                *dot = mix(*dot, value >> 8, weight);
            }
        }
    }
}
