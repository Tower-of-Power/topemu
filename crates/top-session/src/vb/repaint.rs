// SPDX-License-Identifier: MPL-2.0
//! Which colour of a pack a dot takes.
//!
//! # Overview
//!
//! [`super::colour_pack`] reads the file. This module looks a dot up in it by
//! what drew the dot ([`Origin`]). The rules are those the packs were painted
//! with, from `docs/research/vb/colour.md`, sections 5 and 6.
//!
//! # Behaviour
//!
//! 1. When a drawing pass starts, every character is hashed as it is then,
//!    because games move characters about in memory. The attributes of the
//!    worlds and objects are taken at the same time.
//! 2. **Order.** The first of these that has a paint counts: the map cell, if
//!    its palette and character are the expected ones; the context; the
//!    palette; the world; the character. Only the map cell lets a later one
//!    colour what it does not. A bare pixel of a map cell has no colour.
//! 3. A transparent background pixel takes a colour from its map cell only.
//! 4. **Contexts.** A character that marks groups puts them in the cell of 8 by
//!    8 dots where the left eye sees it. A dot takes the paint of a group that
//!    has a marker within one cell, and else within four, in this frame or the
//!    last two. Objects are marked by objects. A background is marked only for
//!    groups that are bound to a world, by the same world.
//! 5. **Left-eye place.** A dot of the right eye lies as far to the right of it
//!    as the parallax of its object, or of its world if both eyes see that. The
//!    parallax of a world in its map counts too, except in affine worlds.
//! 6. **Worlds of one eye.** Neighbours of one mode, some for the left and some
//!    for the right eye, are pairs in drawing order. The right one has the
//!    paints of the left one.
//! 7. **Flash.** An object whose palette has three equal levels is a
//!    silhouette. Its paint goes three fifths of the way to a grey for that
//!    level.
//! 8. **Ambiguous characters** take the paint of the nearest dot up to eight
//!    away, above, below, to the left or to the right, with the same value,
//!    world and kind.

use alloc::{vec, vec::Vec};
use core::array;

use top_core::vb::debug::vip::{
    CHARACTER_TABLE, OBJECTS, Vip, WORLDS, World, WorldMode,
    origin::{Origin, Placed},
    palette_level,
};

use super::{
    HEIGHT, WIDTH,
    colour_pack::{CellPaint, ColourPack, Groups, Paint, character_hash},
};

const DOTS: usize = WIDTH as usize;
const ROWS: usize = HEIGHT as usize;
const CHARACTERS: usize = 2048;
/// The grid of behaviour 4.
const COLUMNS: usize = DOTS / 8;
const CELLS: usize = COLUMNS * ROWS / 8;
/// Cells that a marker reaches, next to it and at most.
const REACH: [usize; 2] = [1, 4];
/// Dots that behaviour 8 looks away.
const NEIGHBOURS: usize = 8;
/// The greys of behaviour 7, for levels 0 to 3.
const GREYS: [u32; 4] = [0, 0, 128, 255];

/// The chip when a drawing pass started (behaviour 1).
struct Pass {
    hashes: Vec<u32>,
    /// Whether a character marks a group.
    marks: Vec<bool>,
    /// Twice the parallax (behaviour 5).
    worlds: [i32; WORLDS],
    objects: Vec<i32>,
    /// The world whose paints each one has (behaviour 6).
    painted_as: [u8; WORLDS],
    /// Whether an object palette has three equal levels.
    flat: [bool; 4],
}

/// Groups that a character put in a cell (behaviour 4).
#[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd)]
struct Mark {
    /// The world for a bound group, none for objects.
    world: Option<u8>,
    cell: usize,
    hash: u32,
}

/// The groups within reach of each cell.
struct Near {
    world: Option<u8>,
    cells: [Vec<Groups>; 2],
}

/// A pack in use.
pub(super) struct Repaint {
    pack: ColourPack,
    /// For each frame-buffer pair.
    passes: [Pass; 2],
    /// Of this frame and the last two.
    marks: [Vec<Mark>; 3],
    near: Vec<Near>,
}

/// What a dot is looked up with.
#[derive(Clone, Copy, Eq, PartialEq)]
struct Key {
    placed: Placed,
    character: u16,
    palette: u8,
    world: u8,
    cell: usize,
}

/// What the pack has for a [`Key`].
#[derive(Clone, Copy)]
struct Found<'a> {
    cell: Option<&'a CellPaint>,
    paint: Option<&'a Paint>,
    ambiguous: bool,
    flat: bool,
}

/// Twice the parallax of a world that both eyes see.
fn parallax(world: &World) -> i32 {
    if !(world.left() && world.right()) {
        return 0;
    }
    let display = world.display_x(true) - world.display_x(false);
    match world.mode() {
        WorldMode::Affine => display,
        _ => display - (world.source_x(true) - world.source_x(false)),
    }
}

/// Behaviour 6.
fn pairs(worlds: &[World; WORLDS]) -> [u8; WORLDS] {
    let mut painted_as = array::from_fn(|world| u8::try_from(world).unwrap_or(0));
    let one_eyed = |world: usize| {
        let attribute = &worlds[world];
        (attribute.left() != attribute.right()).then(|| attribute.mode())
    };
    // World 31 is drawn first.
    let mut end = WORLDS;
    while let Some(first) = end.checked_sub(1) {
        let mode = one_eyed(first);
        let count = (0..end)
            .rev()
            .take_while(|&world| mode.is_some() && one_eyed(world) == mode)
            .count();
        let run = end - count..end;
        let of = |left: bool| {
            let worlds = run.clone().rev().filter(move |&w| worlds[w].left() == left);
            worlds.collect::<Vec<_>>()
        };
        let [lefts, rights] = [of(true), of(false)];
        if let (Some(last), false) = (lefts.len().min(rights.len()).checked_sub(1), count == 0) {
            for side in [&lefts, &rights] {
                for (index, &world) in side.iter().enumerate() {
                    painted_as[world] = u8::try_from(lefts[index.min(last)]).unwrap_or(0);
                }
            }
        }
        end -= count.max(1);
    }
    painted_as
}

impl Pass {
    fn new() -> Self {
        Self {
            hashes: vec![0; CHARACTERS],
            marks: vec![false; CHARACTERS],
            worlds: [0; WORLDS],
            objects: vec![0; OBJECTS],
            painted_as: [0; WORLDS],
            flat: [false; 4],
        }
    }

    fn take(&mut self, vip: &Vip, pack: &ColourPack) {
        let memory = vip.memory().bytes();
        for (table, hashes) in CHARACTER_TABLE
            .iter()
            .zip(self.hashes.chunks_exact_mut(512))
        {
            let bytes = memory[*table as usize..].chunks_exact(16);
            for (hash, character) in hashes.iter_mut().zip(bytes) {
                *hash = character_hash(character);
            }
        }
        for (marks, &hash) in self.marks.iter_mut().zip(&self.hashes) {
            *marks = pack.markers.get(hash).is_some();
        }
        let mut worlds = [World([0; 16]); WORLDS];
        for (index, world) in (0..).zip(&mut worlds) {
            *world = vip.world(index);
        }
        self.worlds = worlds.each_ref().map(parallax);
        self.painted_as = pairs(&worlds);
        for (index, shift) in (0..).zip(&mut self.objects) {
            let object = vip.object(index);
            *shift = object.display_x(true) - object.display_x(false);
        }
        self.flat = vip.state().jplt.map(|palette| {
            let [one, two, three] = [1, 2, 3].map(|value| palette_level(palette, value));
            one == two && two == three
        });
    }

    fn shift(&self, origin: Origin, placed: Placed) -> i32 {
        match placed {
            Placed::Map(_) => self.worlds[usize::from(origin.world())],
            Placed::Object(object) => self.objects[usize::from(object) % OBJECTS],
        }
    }

    /// The grid cell in which the left eye sees a dot (behaviours 4 and 5).
    fn cell(&self, right: bool, at: usize, origin: Origin, placed: Placed) -> usize {
        let [mut x, y] = [at % DOTS, at / DOTS];
        if right {
            let left = i32::try_from(x).unwrap_or(0) - self.shift(origin, placed);
            x = usize::try_from(left).unwrap_or(0).min(DOTS - 1);
        }
        y / 8 * COLUMNS + x / 8
    }

    fn key(&self, right: bool, at: usize, origin: Origin, placed: Placed) -> Key {
        Key {
            placed,
            character: origin.character(),
            palette: origin.palette(),
            world: self.painted_as[usize::from(origin.world())],
            cell: self.cell(right, at, origin, placed),
        }
    }
}

/// Behaviour 7.
fn wash(colour: u32, level: u8) -> u32 {
    let grey = GREYS[usize::from(level & 3)];
    [16, 8, 0].iter().fold(0, |washed, shift| {
        let part = colour >> shift & 0xff;
        washed | ((part * 2 + grey * 3) / 5) << shift
    })
}

impl Repaint {
    pub(super) fn new(pack: ColourPack) -> Self {
        Self {
            pack,
            passes: [Pass::new(), Pass::new()],
            marks: [Vec::new(), Vec::new(), Vec::new()],
            near: Vec::new(),
        }
    }

    /// The light of level 3 that the paints are meant for, where 128 is full.
    pub(super) fn reference(&self) -> u32 {
        u32::from(self.pack.reference) * 512 / 255
    }

    pub(super) fn power_on(&mut self) {
        self.marks = [Vec::new(), Vec::new(), Vec::new()];
        self.near.clear();
    }

    /// A drawing pass into this pair starts.
    pub(super) fn pass(&mut self, pair: usize, vip: &Vip) {
        self.passes[pair & 1].take(vip, &self.pack);
    }

    /// Find the markers of a new frame. `held` gives the origin of each opaque
    /// dot of the left and the right eye, which show these pairs.
    pub(super) fn mark(
        &mut self,
        pairs: [usize; 2],
        held: impl Fn(usize, usize) -> Option<(Origin, Placed)>,
    ) {
        if self.pack.markers.is_empty() {
            return;
        }
        self.marks.rotate_right(1);
        let marks = &mut self.marks[0];
        marks.clear();
        for (right, pair) in pairs.into_iter().enumerate() {
            let pass = &self.passes[pair & 1];
            for at in 0..DOTS * ROWS {
                let Some((origin, placed)) = held(right, at) else {
                    continue;
                };
                let character = usize::from(origin.character());
                if !pass.marks[character] {
                    continue;
                }
                let mark = Mark {
                    world: matches!(placed, Placed::Map(_))
                        .then(|| pass.painted_as[usize::from(origin.world())]),
                    cell: pass.cell(right == 1, at, origin, placed),
                    hash: pass.hashes[character],
                };
                if marks.last() != Some(&mark) {
                    marks.push(mark);
                }
            }
        }
        marks.sort_unstable();
        marks.dedup();
        self.spread();
    }

    /// Give each cell the groups within reach.
    fn spread(&mut self) {
        let mut all = self.marks.concat();
        all.sort_unstable();
        all.dedup();
        self.near.clear();
        for mark in all {
            let Some(groups) = self.pack.markers.get(mark.hash) else {
                continue;
            };
            let wanted = match mark.world {
                Some(_) => self.pack.bound,
                None => self.pack.bound.others(),
            };
            let mut counted = Groups::default();
            counted.add(groups, &wanted);
            if !counted.any() {
                continue;
            }
            if self.near.last().is_none_or(|near| near.world != mark.world) {
                self.near.push(Near {
                    world: mark.world,
                    cells: array::from_fn(|_| vec![Groups::default(); CELLS]),
                });
            }
            let Some(near) = self.near.last_mut() else {
                continue;
            };
            let [x, y] = [mark.cell % COLUMNS, mark.cell / COLUMNS];
            for (reach, cells) in REACH.into_iter().zip(&mut near.cells) {
                let columns = x.saturating_sub(reach)..(x + reach + 1).min(COLUMNS);
                let rows = cells.chunks_exact_mut(COLUMNS);
                for row in rows.take(y + reach + 1).skip(y.saturating_sub(reach)) {
                    for cell in &mut row[columns.clone()] {
                        cell.add(&counted, &wanted);
                    }
                }
            }
        }
    }

    /// The paint of a character in its context (behaviour 4).
    fn context(&self, hash: u32, key: &Key) -> Option<&Paint> {
        let paints = self.pack.contexts_of(hash);
        if paints.is_empty() {
            return None;
        }
        let world = matches!(key.placed, Placed::Map(_)).then_some(key.world);
        let near = self.near.iter().find(|near| near.world == world)?;
        near.cells.iter().find_map(|cells| {
            let groups = cells[key.cell];
            let paint = |row: &&((u32, u16), Paint)| groups.has(row.0.1.into());
            paints.iter().find(paint).map(|row| &row.1)
        })
    }

    /// Behaviour 2.
    fn find(&self, pass: &Pass, key: &Key) -> Found<'_> {
        let hash = pass.hashes[usize::from(key.character)];
        let pack = &self.pack;
        Found {
            cell: match key.placed {
                Placed::Map(cell) => pack.cells.get((cell, key.palette, hash)),
                Placed::Object(_) => None,
            },
            paint: self
                .context(hash, key)
                .or_else(|| pack.palettes.get((hash, key.palette)))
                .or_else(|| pack.worlds.get((hash, key.world)))
                .or_else(|| pack.characters.get(hash)),
            ambiguous: pack.ambiguous.get(hash).is_some(),
            flat: matches!(key.placed, Placed::Object(_)) && pass.flat[usize::from(key.palette)],
        }
    }

    /// Something that gives the colours of the dots of one eye in turn.
    pub(super) const fn eye(&self, right: bool, pair: usize) -> Eye<'_> {
        Eye {
            repaint: self,
            pass: &self.passes[pair & 1],
            right,
            last: None,
        }
    }
}

impl Found<'_> {
    /// The colour of a pixel before behaviours 7 and 8.
    fn colour(&self, origin: Origin) -> Option<u32> {
        let pixel = origin.pixel();
        if let Some(cell) = self.cell {
            if cell.bare >> pixel & 1 != 0 {
                return None;
            }
            if let Some(colour) = cell.paint.colour(pixel) {
                return Some(colour);
            }
        }
        // Behaviour 3.
        self.paint.filter(|_| origin.value() != 0)?.colour(pixel)
    }
}

/// Colours the dots of one eye. Dots side by side mostly have one key.
pub(super) struct Eye<'a> {
    repaint: &'a Repaint,
    pass: &'a Pass,
    right: bool,
    last: Option<(Key, Found<'a>)>,
}

impl Eye<'_> {
    /// The colour of the dot `at`, if the pack has one. `held` gives the
    /// origin of the other dots of this eye.
    pub(super) fn colour(
        &mut self,
        at: usize,
        origin: Origin,
        held: impl Fn(usize) -> Option<Origin>,
    ) -> Option<u32> {
        let placed = origin.placed()?;
        let key = self.pass.key(self.right, at, origin, placed);
        let found = match self.last {
            Some((last, found)) if last == key => found,
            _ => self.repaint.find(self.pass, &key),
        };
        self.last = Some((key, found));
        let mut colour = found.colour(origin)?;
        if found.ambiguous && origin.value() != 0 {
            colour = self.beside(at, origin, placed, held).unwrap_or(colour);
        }
        Some(if found.flat {
            wash(colour, origin.level())
        } else {
            colour
        })
    }

    /// Behaviour 8.
    fn beside(
        &self,
        at: usize,
        origin: Origin,
        placed: Placed,
        held: impl Fn(usize) -> Option<Origin>,
    ) -> Option<u32> {
        let [x, y] = [at % DOTS, at / DOTS];
        (1..=NEIGHBOURS)
            .flat_map(|away| {
                [
                    (y >= away).then(|| at - away * DOTS),
                    (y + away < ROWS).then(|| at + away * DOTS),
                    (x >= away).then(|| at - away),
                    (x + away < DOTS).then(|| at + away),
                ]
            })
            .flatten()
            .find_map(|at| {
                let other = held(at)?;
                let its = other.placed()?;
                let same = match (placed, its) {
                    (Placed::Map(_), Placed::Map(_)) => true,
                    // Parts of one figure are at one depth.
                    (Placed::Object(_), Placed::Object(_)) => {
                        self.pass.shift(origin, placed) == self.pass.shift(other, its)
                    }
                    _ => false,
                };
                if !same || other.value() != origin.value() || other.world() != origin.world() {
                    return None;
                }
                let key = self.pass.key(self.right, at, other, its);
                let found = self.repaint.find(self.pass, &key);
                found.colour(other).filter(|_| !found.ambiguous)
            })
    }
}

#[cfg(test)]
mod tests {
    use super::{super::colour_pack::tests::Written, *};
    use top_core::vb::debug::vip::Cell;

    const SHARED: u32 = 1;
    const MARKER: u32 = 2;
    const RED: u32 = 0xff_0000;
    const GREEN: u32 = 0x00_ff00;
    const BLUE: u32 = 0x00_00ff;
    const GREY: u32 = 0x80_8080;

    /// Every pixel in one colour.
    fn solid(colour: u32) -> Vec<(u8, u32)> {
        (0..64).map(|pixel| (pixel, colour)).collect()
    }

    /// Characters 0 to 7 have their number for a hash.
    fn repaint(written: &Written) -> Repaint {
        let mut repaint = Repaint::new(ColourPack::read(&written.bytes()).unwrap());
        for pass in &mut repaint.passes {
            for (character, (hash, marks)) in (0..).zip(pass.hashes.iter_mut().zip(&mut pass.marks))
            {
                *hash = character;
                *marks = repaint.pack.markers.get(character).is_some();
            }
            pass.painted_as = array::from_fn(|world| world.try_into().unwrap());
        }
        repaint
    }

    /// Pixel 9 with value 2 and level 2.
    fn dot(cell: u16, world: u8, placed: Placed) -> Origin {
        Origin::new(Cell(cell), 9, 2, 2, world, placed)
    }

    fn colour(repaint: &Repaint, at: usize, origin: Origin) -> Option<u32> {
        repaint.eye(false, 0).colour(at, origin, |_| None)
    }

    #[test]
    fn the_first_paint_in_the_order_counts() {
        let mut written = Written {
            characters: vec![(SHARED, solid(GREY))],
            worlds: vec![(SHARED, 30, solid(RED))],
            palettes: vec![(SHARED, 2, vec![(9, GREEN)])],
            cells: vec![
                (5, 1, SHARED, 0, vec![(9, BLUE)]),
                (6, 1, SHARED, 1 << 9, Vec::new()),
                (7, 1, SHARED, 0, vec![(8, BLUE)]),
            ],
            ..Written::default()
        };
        let pack = repaint(&written);
        let map = |cell, world, place| colour(&pack, 0, dot(cell, world, Placed::Map(place)));
        assert_eq!(map(1, 31, 0), Some(GREY));
        assert_eq!(map(1, 30, 0), Some(RED));
        assert_eq!(map(0x8001, 30, 0), Some(GREEN));
        // The cell counts only for its palette and character.
        assert_eq!(map(0x4001, 30, 5), Some(BLUE));
        assert_eq!(map(1, 31, 5), Some(GREY));
        assert_eq!(map(0x4002, 31, 5), None);
        assert_eq!(map(0x4001, 31, 6), None, "bare");
        assert_eq!(map(0x4001, 31, 7), Some(GREY));
        // Only a cell colours a transparent pixel.
        let clear = |place| Origin::new(Cell(0x4001), 9, 0, 0, 31, Placed::Map(place));
        assert_eq!(colour(&pack, 0, clear(5)), Some(BLUE));
        assert_eq!(colour(&pack, 0, clear(0)), None);
        // A paint without this pixel hides the ones after it.
        written.palettes[0].2 = vec![(8, GREEN)];
        let pack = repaint(&written);
        assert_eq!(colour(&pack, 0, dot(0x8001, 31, Placed::Map(0))), None);
    }

    #[test]
    fn a_marker_gives_its_neighbours_their_colours() {
        let mut pack = repaint(&Written {
            characters: vec![(SHARED, solid(GREY))],
            groups: vec![vec![MARKER], vec![3], vec![4]],
            // These come after a context.
            palettes: vec![(SHARED, 0, solid(GREY))],
            worlds: vec![(SHARED, 9, solid(GREY))],
            contexts: vec![
                (SHARED, 0, solid(RED)),
                (SHARED, 1, solid(GREEN)),
                (SHARED, 2, solid(BLUE)),
            ],
            bound: 0b100,
            ..Written::default()
        });
        // Markers of groups 0 and 1 in cells 0 and 3 of the first row, and one
        // of group 2 in world 20.
        let marks = |right: usize, at: usize| {
            match (right, at) {
                (0, 0) => Some((MARKER, 9, Placed::Object(1))),
                (0, 24) => Some((3, 9, Placed::Object(2))),
                (0, 100) => Some((4, 20, Placed::Map(0))),
                _ => None,
            }
            .map(|(character, world, placed)| {
                (dot(character.try_into().unwrap(), world, placed), placed)
            })
        };
        pack.mark([0, 0], marks);
        let object = |pack: &Repaint, at| colour(pack, at, dot(1, 9, Placed::Object(3)));
        assert_eq!(object(&pack, 15), Some(RED));
        assert_eq!(object(&pack, 16), Some(GREEN), "the nearer one");
        assert_eq!(object(&pack, 63), Some(GREEN));
        assert_eq!(object(&pack, 64), Some(GREY));
        assert_eq!(object(&pack, 40 * DOTS), Some(GREY));
        let map = |pack: &Repaint, world| colour(pack, 100, dot(1, world, Placed::Map(0)));
        assert_eq!(map(&pack, 20), Some(BLUE));
        assert_eq!(map(&pack, 21), Some(GREY));
        // They hold for two frames more.
        for _ in 0..2 {
            pack.mark([0, 0], |_, _| None);
        }
        assert_eq!(object(&pack, 15), Some(RED));
        pack.mark([0, 0], |_, _| None);
        assert_eq!(object(&pack, 15), Some(GREY));
    }

    #[test]
    fn the_right_eye_uses_the_place_in_the_left_one() {
        let mut pack = repaint(&Written {
            characters: vec![(SHARED, solid(GREY))],
            groups: vec![vec![MARKER]],
            contexts: vec![(SHARED, 0, solid(RED))],
            ..Written::default()
        });
        pack.passes[0].objects[1] = 80;
        pack.passes[0].objects[3] = 80;
        pack.mark([0, 0], |right, at| {
            let placed = Placed::Object(1);
            (right == 1 && at == 80).then(|| (dot(2, 9, placed), placed))
        });
        let mut eye = pack.eye(true, 0);
        let origin = dot(1, 9, Placed::Object(3));
        assert_eq!(eye.colour(80, origin, |_| None), Some(RED));
        assert_eq!(colour(&pack, 0, origin), Some(RED));
        assert_eq!(colour(&pack, 80, origin), Some(GREY));
    }

    #[test]
    fn a_flash_shows_through_the_paint() {
        let mut pack = repaint(&Written {
            characters: vec![(SHARED, solid(RED))],
            ..Written::default()
        });
        pack.passes[0].flat[0] = true;
        let object = dot(1, 9, Placed::Object(3));
        // 60% of the way to 128.
        assert_eq!(colour(&pack, 0, object), Some(0xb2_4c4c));
        assert_eq!(colour(&pack, 0, dot(1, 9, Placed::Map(3))), Some(RED));
    }

    #[test]
    fn an_ambiguous_character_takes_the_colour_beside_it() {
        let pack = repaint(&Written {
            characters: vec![(SHARED, solid(GREY)), (3, solid(RED)), (4, solid(GREEN))],
            ambiguous: vec![SHARED],
            ..Written::default()
        });
        let at = 100 * DOTS + 100;
        let look = |held: &dyn Fn(usize) -> Option<Origin>| {
            let origin = dot(1, 9, Placed::Object(3));
            pack.eye(false, 0).colour(at, origin, held)
        };
        assert_eq!(look(&|_| None), Some(GREY));
        let red = dot(3, 9, Placed::Object(4));
        let green = dot(4, 9, Placed::Object(5));
        let beside = |other: usize| match other {
            _ if other == at + 2 => Some(red),
            _ if other == at - 3 * DOTS => Some(green),
            _ => None,
        };
        assert_eq!(look(&beside), Some(RED));
        // Another world is another figure.
        let far = dot(3, 8, Placed::Object(4));
        assert_eq!(look(&|other| (other == at + 1).then_some(far)), Some(GREY));
        assert_eq!(look(&|other| (other == at + 9).then_some(red)), Some(GREY));
    }

    #[test]
    fn worlds_of_one_eye_are_pairs() {
        const LEFT: u16 = 0x8000;
        const RIGHT: u16 = 0x4000;
        const AFFINE: u16 = 0x2000;
        let mut worlds = [World([0; 16]); WORLDS];
        for (world, head) in [
            (31, LEFT | RIGHT),
            (30, LEFT),
            (29, RIGHT),
            (28, LEFT | AFFINE),
            (27, LEFT | AFFINE),
            (26, RIGHT | AFFINE),
            (25, RIGHT | AFFINE),
            (24, RIGHT | AFFINE),
            (20, RIGHT),
        ] {
            worlds[world].0[0] = head;
        }
        let as_ = pairs(&worlds);
        assert_eq!(as_[29..], [30, 30, 31]);
        assert_eq!(as_[24..29], [27, 27, 28, 27, 28]);
        assert_eq!(as_[20], 20);
    }

    #[test]
    fn parallax_goes_from_the_left_to_the_right_eye() {
        let mut world = World([0; 16]);
        world.0[0] = 0xc000;
        world.0[World::GP] = 5;
        world.0[World::MP] = 2;
        assert_eq!(parallax(&world), 6);
        world.0[0] = 0xe000;
        assert_eq!(parallax(&world), 10);
        world.0[0] = 0x4000;
        assert_eq!(parallax(&world), 0);
    }
}
