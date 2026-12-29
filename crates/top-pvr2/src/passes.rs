// SPDX-License-Identifier: MPL-2.0
//! # Punch-through, translucent and volume lists
//!
//! ## Overview
//!
//! More than one polygon can matter for a pixel of these lists. The chip sorts
//! the fragments of each pixel by depth and works through them one layer at a
//! time. (official \[1] §3.4.2 and §3.4.3, confidence high) So does this module:
//! every pass over a list picks the next fragment for each pixel, until no
//! pixel has another one.
//!
//! ## Behaviour and quirks
//!
//! 1. Punch-through fragments are tried from the front to the back. The first
//!    one with an alpha of at least `PT_ALPHA_REF` is visible, the others are
//!    not drawn at all. (official \[1] §3.4.3 and §8.4.2, confidence high) The
//!    test uses the colours of area 0. (official \[1] §3.4.5.3, confidence
//!    medium)
//! 2. Translucent fragments are blended from the back to the front. (official
//!    \[1] §3.4.2.1, confidence high)
//! 3. Both kinds ignore their compare mode. A fragment counts when its depth is
//!    greater than or equal to that of the opaque polygons. (official \[1]
//!    §3.4.2.1 and §3.4.3, confidence high)
//! 4. Of two fragments with the same depth, the one that comes first in the
//!    list is behind the other. (official \[1] §3.4.2.1 and §3.4.3, confidence
//!    high)
//! 5. A translucent fragment with the same depth as a visible punch-through
//!    pixel is not drawn. (official \[1] §3.4.3.2, confidence medium)
//! 6. The sorted translucent list does not change the depth buffer. That
//!    matters only for a later entry of the same tile. (confidence low, U-5240)
//! 7. In pre-sort mode translucent polygons are drawn in the order of the list,
//!    with their own compare mode, and without volumes. (official \[1]
//!    §3.4.2.2, confidence high)
//! 8. A volume is a list of triangles up to one marked as the last. A pixel is
//!    inside when an odd number of them is at its depth or in front of it. (\[2],
//!    confidence medium)
//! 9. An inclusion volume is combined with the area flag by "or", an exclusion
//!    volume by "and". The flag starts at 0. (official \[1] §3.4.5.1, confidence
//!    medium: the text around the formulas says the opposite for exclusion
//!    volumes, U-5240)
//! 10. Volumes for translucent polygons are worked out again for every layer.
//!     (official \[1] §3.4.5.3, confidence high)
//! 11. The reserved volume instructions count as "not the last". (confidence
//!     low)
//!
//! ## Known unknowns
//!
//! U-5238: a pixel exactly on the edge between two triangles of a volume counts
//! both of them, which leaves it outside. U-5240: quirks 6 and 9.
//!
//! ## References
//!
//! 1. Sega Enterprises, *Dreamcast / `Dev.Box` System Architecture*.
//! 2. `refsw-offline`, `src/refsw_lists.cpp` and `src/refsw_pixel.cpp`.
//!    <https://github.com/skmp/refsw-offline>

use top_pvr2_format::param::VolumeInstruction;
use top_pvr2_format::region::ListPointer;

use crate::cache::TextureCache;
use crate::isp::{PIXELS, Tile, covered, passes};
use crate::number::Real;
use crate::params::{Primitive, Tag};
use crate::scene::Snapshot;
use crate::shade::{Accumulators, Shaders, blend};

/// A primitive at one pixel.
#[derive(Clone, Copy, Debug)]
struct Fragment {
    depth: Real,
    /// Place of the primitive in its list.
    order: u32,
    tag: Tag,
}

impl Fragment {
    /// Quirk 4 decides between equal depths.
    fn in_front_of(&self, other: &Self) -> bool {
        self.depth > other.depth || self.depth == other.depth && self.order > other.order
    }
}

type Layer = [Option<Fragment>; PIXELS];

/// The primitives of a list with their places in it.
fn listed(snapshot: &Snapshot<'_>, list: ListPointer) -> impl Iterator<Item = (u32, Primitive)> {
    let primitives = snapshot
        .objects(list)
        .flat_map(move |object| snapshot.primitives(object));
    (0..).zip(primitives)
}

/// Calls `visit` for every fragment of a list in the tile at `corner`.
fn fragments(
    snapshot: &Snapshot<'_>,
    corner: [u32; 2],
    list: ListPointer,
    mut visit: impl FnMut(usize, Fragment),
) {
    for (order, primitive) in listed(snapshot, list) {
        let tag = primitive.tag;
        covered(snapshot, corner, &primitive, |place, depth| {
            visit(place, Fragment { depth, order, tag });
        });
    }
}

/// The area flags that a list of volumes gives to pixels of these depths
/// (quirks 8 and 9).
fn areas(
    snapshot: &Snapshot<'_>,
    corner: [u32; 2],
    list: ListPointer,
    depth_at: impl Fn(usize) -> Option<Real>,
) -> [bool; PIXELS] {
    let mut inside = [false; PIXELS];
    let mut odd = [false; PIXELS];
    for (_, triangle) in listed(snapshot, list) {
        covered(snapshot, corner, &triangle, |place, depth| {
            if depth_at(place).is_some_and(|pixel| depth >= pixel) {
                odd[place] = !odd[place];
            }
        });
        let instruction = triangle.material.isp.volume_instruction();
        let inclusion = match instruction {
            VolumeInstruction::Normal | VolumeInstruction::Reserved => continue,
            VolumeInstruction::InsideLast => true,
            VolumeInstruction::OutsideLast => false,
        };
        for (flag, odd) in inside.iter_mut().zip(&mut odd) {
            if inclusion {
                *flag |= *odd;
            } else {
                *flag &= *odd;
            }
            *odd = false;
        }
    }
    inside
}

impl Tile {
    /// Finds the visible pixels of a punch-through list. It follows the opaque
    /// list.
    pub fn punch_through(&mut self, snapshot: &Snapshot<'_>, list: ListPointer) {
        self.punch_through_inner(snapshot, list, None);
    }

    /// Like [`Self::punch_through`], serving decoded texture levels through
    /// `cache`.
    pub fn punch_through_cached(
        &mut self,
        snapshot: &Snapshot<'_>,
        list: ListPointer,
        cache: &mut TextureCache,
    ) {
        self.punch_through_inner(snapshot, list, Some(cache));
    }

    pub(crate) fn punch_through_inner(
        &mut self,
        snapshot: &Snapshot<'_>,
        list: ListPointer,
        mut cache: Option<&mut TextureCache>,
    ) {
        let limit = snapshot.registers.alpha_reference & 0xFF;
        let mut shaders = Shaders::new(snapshot, self.corner);
        // The fragment that failed last at each pixel. A pixel that is done
        // takes no more of them.
        let mut tried: Layer = [None; PIXELS];
        let mut done = [false; PIXELS];
        loop {
            let mut next: Layer = [None; PIXELS];
            fragments(snapshot, self.corner, list, |place, fragment| {
                let behind = tried[place].is_none_or(|last| last.in_front_of(&fragment));
                let visible = fragment.depth >= self.pixels[place].depth;
                let nearest = next[place].is_none_or(|known| fragment.in_front_of(&known));
                if !done[place] && behind && visible && nearest {
                    next[place] = Some(fragment);
                }
            });
            if next.iter().all(Option::is_none) {
                return;
            }
            for (place, fragment) in next.iter().enumerate() {
                let Some(fragment) = *fragment else {
                    continue;
                };
                tried[place] = Some(fragment);
                let (colour, _) =
                    shaders.pixel_with_cache(fragment.tag, place, false, cache.as_deref_mut());
                if u32::from(colour[0]) >= limit {
                    done[place] = true;
                    let pixel = &mut self.pixels[place];
                    pixel.depth = fragment.depth;
                    pixel.tag = Some(fragment.tag);
                    pixel.punched = true;
                }
            }
        }
    }

    /// Sorts the pixels into the two areas of a list of opaque modifier
    /// volumes.
    pub fn volumes(&mut self, snapshot: &Snapshot<'_>, list: ListPointer) {
        let inside = areas(snapshot, self.corner, list, |place| {
            Some(self.pixels[place].depth)
        });
        for (pixel, inside) in self.pixels.iter_mut().zip(inside) {
            pixel.inside = inside;
        }
    }

    /// Draws a translucent list and its modifier volumes in the order of the
    /// depth. All other lists of the tile must be shaded.
    ///
    /// # Panics
    ///
    /// When there are fewer than 1024 buffers.
    pub fn translucent_sorted(
        &self,
        snapshot: &Snapshot<'_>,
        lists: [ListPointer; 2],
        buffers: &mut [Accumulators],
    ) {
        self.translucent_sorted_inner(snapshot, lists, buffers, None);
    }

    /// Like [`Self::translucent_sorted`], serving decoded texture levels
    /// through `cache`.
    ///
    /// # Panics
    ///
    /// When there are fewer than 1024 buffers.
    pub fn translucent_sorted_cached(
        &self,
        snapshot: &Snapshot<'_>,
        lists: [ListPointer; 2],
        buffers: &mut [Accumulators],
        cache: &mut TextureCache,
    ) {
        self.translucent_sorted_inner(snapshot, lists, buffers, Some(cache));
    }

    pub(crate) fn translucent_sorted_inner(
        &self,
        snapshot: &Snapshot<'_>,
        [list, volumes]: [ListPointer; 2],
        buffers: &mut [Accumulators],
        mut cache: Option<&mut TextureCache>,
    ) {
        let mut shaders = Shaders::new(snapshot, self.corner);
        let mut drawn: Layer = [None; PIXELS];
        loop {
            let mut next: Layer = [None; PIXELS];
            fragments(snapshot, self.corner, list, |place, fragment| {
                let pixel = &self.pixels[place];
                let visible = match &drawn[place] {
                    Some(previous) => fragment.in_front_of(previous),
                    None if pixel.punched => fragment.depth > pixel.depth,
                    None => fragment.depth >= pixel.depth,
                };
                if visible && next[place].is_none_or(|known| known.in_front_of(&fragment)) {
                    next[place] = Some(fragment);
                }
            });
            if next.iter().all(Option::is_none) {
                return;
            }
            let inside = areas(snapshot, self.corner, volumes, |place| {
                next[place].map(|fragment| fragment.depth)
            });
            for (place, fragment) in next.iter().enumerate() {
                let Some(fragment) = *fragment else {
                    continue;
                };
                drawn[place] = Some(fragment);
                let (colour, tsp) = shaders.pixel_with_cache(
                    fragment.tag,
                    place,
                    inside[place],
                    cache.as_deref_mut(),
                );
                blend(tsp, colour, &mut buffers[place]);
            }
        }
    }

    /// Draws a translucent list that the program has sorted (quirk 7).
    ///
    /// # Panics
    ///
    /// When there are fewer than 1024 buffers.
    pub fn translucent_in_order(
        &mut self,
        snapshot: &Snapshot<'_>,
        list: ListPointer,
        buffers: &mut [Accumulators],
    ) {
        self.translucent_in_order_inner(snapshot, list, buffers, None);
    }

    /// Like [`Self::translucent_in_order`], serving decoded texture levels
    /// through `cache`.
    ///
    /// # Panics
    ///
    /// When there are fewer than 1024 buffers.
    pub fn translucent_in_order_cached(
        &mut self,
        snapshot: &Snapshot<'_>,
        list: ListPointer,
        buffers: &mut [Accumulators],
        cache: &mut TextureCache,
    ) {
        self.translucent_in_order_inner(snapshot, list, buffers, Some(cache));
    }

    pub(crate) fn translucent_in_order_inner(
        &mut self,
        snapshot: &Snapshot<'_>,
        list: ListPointer,
        buffers: &mut [Accumulators],
        mut cache: Option<&mut TextureCache>,
    ) {
        let mut shaders = Shaders::new(snapshot, self.corner);
        for (_, primitive) in listed(snapshot, list) {
            let isp = primitive.material.isp;
            covered(snapshot, self.corner, &primitive, |place, depth| {
                let pixel = &mut self.pixels[place];
                if !passes(isp.depth_compare(), depth, pixel.depth) {
                    return;
                }
                if !isp.z_write_disable() {
                    pixel.depth = depth;
                }
                let (colour, tsp) =
                    shaders.pixel_with_cache(primitive.tag, place, false, cache.as_deref_mut());
                blend(tsp, colour, &mut buffers[place]);
            });
        }
    }
}
