// SPDX-License-Identifier: MPL-2.0
//! The Atari 2600 debug render: a parallel observation frame (issue #402).
//!
//! # What it shows
//!
//! Every colour clock of the last completed field wears the fixed colour of the
//! object that won it (P0, P1, M0, M1, BL, PF, BK, see
//! [`A2600RenderObject::colour`]). Horizontal blank, the extended blank that HMOVE
//! leaves at colour clocks 68 to 75 (the HMOVE bar) and VBLANK have colours of their
//! own. Each object has a layer toggle: a hidden object leaves its colour clocks to the
//! next object in the TIA's priority order. The cropped view is the 160-wide picture
//! window. The raw view is every colour clock of every line (228 wide), with the lines
//! outside the picture window dimmed.
//!
//! # Where it comes from
//!
//! The TIA tags each colour clock with the sources it lit and the priority mode in
//! force ([`top_core::a2600::TAG_SOURCES`]). It does so only for a sink that asks for
//! palette attribution, through the general one-clock path, so the colour spans of a
//! tagged run are the ones an untagged run gives. The session keeps the tags in an
//! arena indexed like the field's colour codes, so a debugger stop that retains or
//! rolls back a prefix keeps the two in step, and lays them on a second grid.
//!
//! # What it never does
//!
//! It is not a TIA mode: the canonical field, its digests, the picture and the machine
//! are the same with the render on or off. With it off nothing is tagged and `Play`
//! takes the path it always took. A session that shows it reports informed
//! presentation and refuses an integrity claim.
//!
//! # Unknowns
//!
//! None. The frame restates what the chip computed, so it cannot disagree with it.

use alloc::{boxed::Box, vec, vec::Vec};
use top_core::{
    a2600::{HBLANK, TAG_PRIORITY, TAG_SCORE, TAG_SOURCES, VBLANK},
    av::{Field, PixelCode},
};
use top_host_api::{
    A2600_RENDER_HBLANK, A2600_RENDER_HMOVE_BAR, A2600_RENDER_VBLANK, A2600RenderFrame,
    A2600RenderObject as Object, A2600RenderOptions,
};

use super::{
    CODES,
    present::{Grid, Window},
};

/// The first colour clock of the picture. A blank clock at or after it is the HMOVE bar.
const PICTURE: usize = 68;
const LINE_CLOCKS: usize = 228;
const MAX_RASTERS: usize = 676;

/// The tags of the field, the options and the grid the tags are laid on.
pub(super) struct DebugRender {
    pub(super) options: A2600RenderOptions,
    /// One tag per colour code of the field arena.
    pub(super) tags: Box<[PixelCode]>,
    grid: Grid,
    /// A field that began with the render on has been laid out.
    ready: bool,
    /// The field now in progress began before the render came on.
    warming: bool,
}

impl DebugRender {
    pub(super) fn new(options: A2600RenderOptions, field_in_progress: bool) -> Self {
        Self {
            options,
            tags: vec![PixelCode(0); CODES].into_boxed_slice(),
            grid: Grid::new(),
            ready: false,
            warming: field_in_progress,
        }
    }

    /// Lay the tags of a completed field on the grid.
    pub(super) fn load(&mut self, field: &Field<'_>) {
        if core::mem::take(&mut self.warming) {
            // The field began untagged: its early clocks have no tags.
            self.ready = false;
            return;
        }
        let used = field.codes.len().min(self.tags.len());
        self.ready = self.grid.load_codes(field, &self.tags[..used]);
    }

    /// The tags of a field are no longer the grid's.
    pub(super) const fn invalidate(&mut self) {
        self.ready = false;
    }

    /// Paint the frame from the canonical grid, its tags and the picture window.
    pub(super) fn frame(&self, canonical: &Grid, window: Window) -> Option<A2600RenderFrame> {
        if !self.ready || canonical.rows() == 0 {
            return None;
        }
        let raw = self.options.raw;
        let (first, rows, from, width) = if raw {
            (0, canonical.rows(), 0, LINE_CLOCKS)
        } else {
            (
                usize::from(window.first),
                usize::from(window.height),
                PICTURE,
                LINE_CLOCKS - PICTURE,
            )
        };
        let rows = rows.min(MAX_RASTERS.saturating_sub(first));
        let mut pixels = Vec::with_capacity(rows * width);
        for row in 0..rows {
            let raster = first + row;
            let outside = raw && !Self::inside(raster, window);
            for clock in from..from + width {
                let colour = self.colour(canonical, raster, clock);
                pixels.push(pack(if outside { dim(colour) } else { colour }));
            }
        }
        let inside_first = usize::from(window.first).saturating_sub(first);
        Some(A2600RenderFrame {
            width: u32::try_from(width).ok()?,
            height: u32::try_from(rows).ok()?,
            first_raster: u16::try_from(first).ok()?,
            window: if raw {
                (
                    u16::try_from(inside_first).ok()?,
                    window.height.min(u16::try_from(rows).ok()?),
                )
            } else {
                (0, u16::try_from(rows).ok()?)
            },
            pixels,
        })
    }

    fn inside(raster: usize, window: Window) -> bool {
        let first = usize::from(window.first);
        (first..first + usize::from(window.height)).contains(&raster)
    }

    /// The colour of one colour clock.
    fn colour(&self, canonical: &Grid, raster: usize, clock: usize) -> [u8; 3] {
        let Some(code) = canonical.code(raster, clock) else {
            return [0; 3];
        };
        if code & VBLANK != 0 {
            A2600_RENDER_VBLANK
        } else if code & HBLANK != 0 {
            if clock >= PICTURE {
                A2600_RENDER_HMOVE_BAR
            } else {
                A2600_RENDER_HBLANK
            }
        } else {
            let tag = self.grid.code(raster, clock).unwrap_or(0);
            let object = winner(tag, &self.options);
            if object == Object::Background && !self.options.shows(Object::Background) {
                [0; 3]
            } else {
                object.colour()
            }
        }
    }
}

/// The object that wins a colour clock, in the TIA's priority order, among those
/// the options show. The order is the one the chip applies to its colour registers:
/// priority mode puts the ball and playfield first; otherwise player 0 and missile 0,
/// then the playfield in score mode, then player 1 and missile 1, then ball and
/// playfield.
fn winner(tag: u32, options: &A2600RenderOptions) -> Object {
    let shown = Object::ALL[..6]
        .iter()
        .enumerate()
        .filter(|&(_, &object)| options.shows(object))
        .fold(0, |bits, (bit, _)| bits | 1 << bit);
    let lit = tag & TAG_SOURCES & shown;
    let front = |lit: u32| {
        if lit & 0x10 != 0 {
            Object::Ball
        } else {
            Object::Playfield
        }
    };
    if tag & TAG_PRIORITY != 0 && lit & 0x30 != 0 {
        front(lit)
    } else if lit & 0x05 != 0 {
        if lit & 1 != 0 {
            Object::Player0
        } else {
            Object::Missile0
        }
    } else if tag & TAG_SCORE != 0 && lit & 0x20 != 0 {
        Object::Playfield
    } else if lit & 0x0a != 0 {
        if lit & 2 != 0 {
            Object::Player1
        } else {
            Object::Missile1
        }
    } else if lit & 0x30 != 0 {
        front(lit)
    } else {
        Object::Background
    }
}

const fn pack([red, green, blue]: [u8; 3]) -> u32 {
    (red as u32) << 16 | (green as u32) << 8 | blue as u32
}

/// Five eighths of each lane: the lines outside the picture window.
fn dim(colour: [u8; 3]) -> [u8; 3] {
    colour.map(|lane| u8::try_from(u16::from(lane) * 5 / 8).unwrap_or(u8::MAX))
}

#[cfg(test)]
mod tests {
    use super::*;

    const ALL: A2600RenderOptions = A2600RenderOptions {
        enabled: true,
        raw: false,
        visible: [true; 7],
    };

    #[test]
    fn priority_follows_the_chip() {
        // Players beat the playfield, the ball and the second player's missile.
        assert_eq!(winner(0b11_1111, &ALL), Object::Player0);
        assert_eq!(winner(0b11_1110, &ALL), Object::Missile0);
        assert_eq!(winner(0b11_1010, &ALL), Object::Player1);
        // Priority mode puts the ball over everything, then the playfield.
        assert_eq!(winner(TAG_PRIORITY | 0b11_1111, &ALL), Object::Ball);
        assert_eq!(winner(TAG_PRIORITY | 0b10_1111, &ALL), Object::Playfield);
        // Score mode puts the playfield over player 1 and missile 1 but not player 0.
        assert_eq!(winner(TAG_SCORE | 0b10_1010, &ALL), Object::Playfield);
        assert_eq!(winner(TAG_SCORE | 0b10_1011, &ALL), Object::Player0);
        assert_eq!(winner(0, &ALL), Object::Background);
    }

    #[test]
    fn a_hidden_object_leaves_its_clocks_to_the_next_one() {
        let mut options = ALL;
        options.visible[Object::Player0 as usize] = false;
        assert_eq!(winner(0b00_0011, &options), Object::Player1);
        options.visible[Object::Player1 as usize] = false;
        assert_eq!(winner(0b00_0011, &options), Object::Background);
        options.visible[Object::Playfield as usize] = false;
        assert_eq!(winner(0b10_0000, &options), Object::Background);
    }

    #[test]
    fn dim_keeps_black_and_scales_the_rest() {
        assert_eq!(dim([0; 3]), [0; 3]);
        assert_eq!(dim([240, 160, 8]), [150, 100, 5]);
    }
}
