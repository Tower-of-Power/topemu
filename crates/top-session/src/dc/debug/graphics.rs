// SPDX-License-Identifier: MPL-2.0
//! # Dreamcast tile accelerator and display lists (DBG-03)
//!
//! ## Overview
//!
//! Inspect the TA input and the display list a render would read at this cut.
//! Borrow the board's live texture memory. A previous render's scratch copy
//! has no lifetime beyond that job and need not survive a restore.
//!
//! ## Register and port map
//!
//! | Offset from `005F8000` | Read |
//! |---|---|
//! | `020/02C` | parameter bank and region array base |
//! | `074..080/098` | volume mode, culling, region format, sampling and sorting |
//! | `124..140` | TA list and parameter areas, cursors, grid and allocation |
//!
//! ## Behaviour and quirks
//!
//! 1. Regions, lists and polygons use the 32-bit memory path. A five-word
//!    region has no punch-through list. Links change the next word address,
//!    including when a block crosses a memory bank. (official \[1], high)
//! 2. A strip can have a different triangle mask in each tile. A polygon's
//!    tag names its parameter block and triangle, independent of the word or
//!    its ordinal in a tile. Arrays can pack several blocks into one word.
//!    (official \[1], high, model \[2]) Match tag, shape and list for overlays.
//! 3. Highlight the geometry submitted to each tile, even under another
//!    surface. Use the renderer's culling, winding and sample positions.
//!    The highlight is a host mask, never an edit to the frame buffer.
//!    Cap the entire search at one VRAM of list words so damaged pointers
//!    cannot multiply the renderer's single-list bound by the region count.
//!
//! ## Known unknowns
//!
//! U-5223 (precision), U-5225 (code 110), U-5232 (list state), U-5237
//! (unterminated lists) and U-5238 (edge coverage) follow the current model.
//!
//! ## References
//!
//! 1. Sega, *Dreamcast / Dev.Box System Architecture*, 2 September 1999,
//!    §§2.4, 3.4, 3.7.7–3.7.9 and 8.4.2.
//! 2. `TopEmu` at `3d3921354a457d03850db3b67db8b1fdea7c821d`,
//!    `crates/top-holly/src/ta_bin.rs:762–839`, `crates/top-pvr2/src/scene.rs:128–247`,
//!    `crates/top-pvr2/src/params.rs:88–172,290–315` and `crates/top-pvr2/src/isp.rs:139–157`.

use alloc::vec::Vec;

use top_core::dc::{
    Machine,
    graphics::{
        ListPointer, ObjectEntry, Objects, Primitive, Real, Snapshot, TILE_PIXELS, reg, snapshot,
    },
};
use top_host_api::{
    DcList, DcListWord, DcObject, DcPolygonId, DcPolygonView, DcRegionView, DcShape, DcTaView,
    DcTileMask, DcTranslucentOrder, DcVertex, DebugError,
};

pub(super) fn scene(machine: &Machine) -> Snapshot<'_> {
    snapshot(&machine.board().core, machine.texture_memory())
}

pub(super) fn ta(machine: &Machine) -> DcTaView {
    let input = machine.board().ta.input();
    let clip = input.user_clip;
    let core = &machine.board().core;
    let registers = scene(machine).registers;
    DcTaView {
        open: input.list.map(|list| DcList::ALL[list as usize]),
        lists_done: input.lists_done,
        global_pcw: input.global_pcw,
        pending: input.second_half.then_some(input.held),
        user_clip: [clip.x_min, clip.y_min, clip.x_max, clip.y_max],
        global_tile_clip: core.read(reg::TA_GLOB_TILE_CLIP),
        allocation_control: core.read(reg::TA_ALLOC_CTRL),
        list_base: core.read(reg::TA_OL_BASE),
        list_limit: core.read(reg::TA_OL_LIMIT),
        next_block_words: core.read(reg::TA_NEXT_OPB),
        isp_base: core.read(reg::TA_ISP_BASE),
        isp_limit: core.read(reg::TA_ISP_LIMIT),
        isp_current: core.read(reg::TA_ITP_CURRENT),
        param_base: registers.param_base,
        region_base: registers.region_base,
        type_two: registers.region_type2(),
        two_volumes: registers.two_volumes(),
    }
}

pub(super) fn regions(scene: Snapshot<'_>) -> impl Iterator<Item = DcRegionView> {
    let mut regions = scene.regions();
    core::iter::from_fn(move || {
        let address = regions.address();
        let region = regions.next()?;
        let control = region.control;
        Some(DcRegionView {
            address,
            control: control.0,
            tile: [control.tile_x(), control.tile_y()],
            last: control.last(),
            keep_z: control.keep_z(),
            no_flush: control.no_flush(),
            translucent: if scene.pre_sorted(&region) {
                DcTranslucentOrder::List
            } else {
                DcTranslucentOrder::Depth
            },
            lists: region.lists.map(ListPointer::address),
        })
    })
}

fn words(scene: Snapshot<'_>, region: usize, list: DcList) -> Result<Objects<'_>, DebugError> {
    let region = scene
        .regions()
        .nth(region)
        .ok_or(DebugError::InvalidTarget)?;
    Ok(scene.objects(region.lists[list as usize]))
}

fn decode(entry: ObjectEntry) -> DcObject {
    let polygons = |shape, offset, skip, shadow| DcObject::Polygons {
        shape,
        offset,
        skip,
        shadow,
    };
    match entry {
        ObjectEntry::TriangleStrip {
            mask,
            shadow,
            skip,
            param_offset,
        } => polygons(DcShape::Strip { mask }, param_offset, skip, shadow),
        ObjectEntry::TriangleArray {
            count,
            shadow,
            skip,
            param_offset,
        } => polygons(DcShape::Triangles { count }, param_offset, skip, shadow),
        ObjectEntry::QuadArray {
            count,
            shadow,
            skip,
            param_offset,
        } => polygons(DcShape::Quads { count }, param_offset, skip, shadow),
        ObjectEntry::Link {
            end_of_list: true, ..
        } => DcObject::End,
        ObjectEntry::Link { next, .. } => DcObject::Link(next),
        ObjectEntry::Undocumented(_) => DcObject::Undocumented,
    }
}

pub(super) fn objects(
    scene: Snapshot<'_>,
    region: usize,
    list: DcList,
) -> Result<impl Iterator<Item = DcListWord>, DebugError> {
    let mut stream = words(scene, region, list)?;
    Ok(core::iter::from_fn(move || {
        let (address, raw, entry) = stream.next_word()?;
        Some(DcListWord {
            address,
            raw,
            entry: decode(entry),
        })
    }))
}

pub(super) fn selected(scene: Snapshot<'_>, id: DcPolygonId) -> Result<Primitive, DebugError> {
    let mut stream = words(scene, id.region, id.list)?;
    let (_, _, entry) = core::iter::from_fn(|| stream.next_word())
        .nth(id.word)
        .ok_or(DebugError::InvalidTarget)?;
    scene
        .primitives(entry)
        .nth(id.polygon)
        .ok_or(DebugError::InvalidTarget)
}

pub(super) fn polygon(scene: Snapshot<'_>, id: DcPolygonId) -> Result<DcPolygonView, DebugError> {
    let polygon = selected(scene, id)?;
    let material = polygon.material;
    Ok(DcPolygonView {
        tag: polygon.tag.0,
        quad: polygon.quad,
        odd: polygon.odd,
        shadow: polygon.shadow,
        isp: material.isp.0,
        tsp: material.tsp.map(|word| word.0),
        texture: material.texture.map(|word| word.0),
        vertices: polygon.vertices.map(|vertex| DcVertex {
            position: vertex.position.map(Real::bits),
            uv: vertex.areas.map(|area| area.uv.map(Real::bits)),
            base: vertex.areas.map(|area| area.base),
            offset: vertex.areas.map(|area| area.offset),
        }),
    })
}

fn submitted(
    scene: Snapshot<'_>,
    list: ListPointer,
    polygon: &Primitive,
    budget: &mut usize,
) -> Result<bool, DebugError> {
    let mut stream = scene.objects(list);
    while let Some((_, _, entry)) = stream.next_word() {
        *budget = budget.checked_sub(1).ok_or(DebugError::Unavailable)?;
        if scene
            .primitives(entry)
            .keys()
            .any(|key| key == (polygon.tag, polygon.quad))
        {
            return Ok(true);
        }
    }
    Ok(false)
}

pub(super) fn highlight(
    scene: Snapshot<'_>,
    id: DcPolygonId,
) -> Result<Vec<DcTileMask>, DebugError> {
    let polygon = selected(scene, id)?;
    let mut masks = Vec::new();
    let mut budget = scene.memory.len() / 4;
    // Both tile indices are six bits. A later pass may be the first to
    // include this polygon, so mark a tile only when we find a match.
    let mut seen = [0_u64; 64];
    for region in scene.regions() {
        let control = region.control;
        let (x, y) = (control.tile_x(), control.tile_y());
        let row = &mut seen[y as usize];
        let list = region.lists[id.list as usize];
        if *row & (1 << x) == 0 && submitted(scene, list, &polygon, &mut budget)? {
            *row |= 1 << x;
            let origin = [x * TILE_PIXELS, y * TILE_PIXELS];
            let rows = scene.coverage(origin, &polygon);
            if rows != [0; 32] {
                masks.push(DcTileMask { origin, rows });
            }
        }
        if control.last() {
            return Ok(masks);
        }
    }
    Err(DebugError::Unavailable)
}
