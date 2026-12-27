// SPDX-License-Identifier: MPL-2.0
//! Synthetic SH-4 writes to the TA FIFO and the 32-bit texture memory path.
//! Fixtures follow Sega System Architecture §§3.4 and 3.7.7–3.7.9.

use top_host_api::{
    DcList, DcObject, DcPolygonId, DcProbeExt, DcShape, DcTranslucentOrder, DebugError,
};

use super::*;

mod texture;

const VRAM: u32 = 0xA500_0000;
const PARAM: u32 = 0x10_0000;
const LIST: u32 = 0x20_0000;
const REGIONS: u32 = 0x40_0000;
const EMPTY: u32 = 1 << 31;
const LAST: u32 = 1 << 31;
const END: u32 = 0xF000_0000;
const FIRST: DcPolygonId = DcPolygonId {
    region: 0,
    list: DcList::Opaque,
    word: 0,
    polygon: 0,
};

fn put(stores: &mut Vec<(u32, u32)>, at: u32, words: &[u32]) {
    stores.extend((VRAM + at..).step_by(4).zip(words.iter().copied()));
}

fn display(stores: &[(u32, u32)], units: &[[u32; 8]]) -> DcSession {
    let mut writes = vec![
        (REGS + 0x008, 0),
        (REGS + 0x020, PARAM),
        (REGS + 0x02C, REGIONS),
    ];
    writes.extend_from_slice(stores);
    let rom = program_with_bursts(&writes, units);
    let setup = setup(ConsoleProfile::default(), rom);
    let mut session = DcSession::boot(setup, NonZeroU64::MIN, &Serial).unwrap();
    let cut = Time::dc(10_000 * DcTimebase::CORE_CLOCK);
    let result = session
        .system
        .run_dc_with_output(&mut Play, cut, &mut session.recovery, &mut ());
    assert_eq!(result, top_core::RunOutcome::Reached(cut));
    session
}

fn inspect(session: &mut DcSession) -> &dyn DcProbeExt {
    session.probe().unwrap().dc_ext().unwrap()
}

#[test]
fn ta_bursts_expose_completed_lists_and_a_half_received_parameter_without_side_effects() {
    let mut stores = vec![
        (0xFF00_0038, 0x10), // QACR0 routes bursts to the TA
        (REGS + 0x124, LIST),
        (REGS + 0x128, PARAM),
        (REGS + 0x12C, LIST + 0x1000),
        (REGS + 0x130, PARAM + 0x1000),
        (REGS + 0x140, 1),
        (REGS + 0x164, LIST + 0x100),
        (REGS + 0x144, 1 << 31),
    ];
    put(&mut stores, REGIONS, &[LAST, LIST, EMPTY, EMPTY, EMPTY]);
    let vertex = |control, x: f32, y: f32| {
        [
            control,
            x.to_bits(),
            y.to_bits(),
            1.0_f32.to_bits(),
            0,
            0,
            0xFFAA_4422,
            0,
        ]
    };
    let pending = [0x8200_002C, 1, 2, 3, 4, 5, 6, 7];
    let units = [
        [0x8080_0000, 0xE000_0000, 0x2244, 0, 0, 0, 0, 0],
        vertex(0xE000_0000, 0.0, 0.0),
        vertex(0xE000_0000, 8.0, 0.0),
        vertex(0xF000_0000, 0.0, 8.0),
        [0; 8],
        [0x2000_0000, 0, 0, 0, 2, 3, 8, 9],
        pending,
    ];
    let mut session = display(&stores, &units);
    let saved = session.save_bytes(StateContext::File).unwrap();
    let hash = session.state_hash().unwrap();
    let cut = session.cut();
    let dc = inspect(&mut session);
    let ta = dc.dc_ta();
    assert_eq!(ta.open, Some(DcList::Translucent));
    assert_eq!(ta.lists_done, 1);
    assert_eq!(ta.global_pcw, pending[0]);
    assert_eq!(ta.pending, Some(pending));
    assert_eq!(ta.user_clip, [2, 3, 8, 9]);
    assert_eq!((ta.list_base, ta.list_limit), (LIST, LIST + 0x1000));
    assert_eq!(ta.next_block_words, (LIST + 0x100) / 4);
    assert_eq!((ta.isp_base, ta.isp_current), (PARAM, PARAM + 60));
    assert_eq!((ta.param_base, ta.region_base), (PARAM, REGIONS));
    let polygon = dc.dc_polygon(FIRST).unwrap();
    assert_eq!(polygon.tsp, [0x2244; 2]);
    assert_eq!(polygon.vertices[2].base, [0xFFAA_4422; 2]);
    let masks = dc.dc_highlight(FIRST).unwrap();
    assert_eq!(masks.len(), 1);
    assert_eq!(&masks[0].rows[..4], &[255, 127, 63, 31]);
    assert_eq!(session.cut(), cut);
    assert_eq!(session.state_hash().unwrap(), hash);
    session.reset(ResetKind::PowerOn).unwrap();
    assert_eq!(inspect(&mut session).dc_ta().pending, None);
    session.load_bytes(StateContext::File, &saved).unwrap();
    let restored = inspect(&mut session);
    assert_eq!(restored.dc_ta(), ta);
    assert_eq!(restored.dc_polygon(FIRST).unwrap(), polygon);
    assert_eq!(restored.dc_highlight(FIRST).unwrap(), masks);
    assert_eq!(session.state_hash().unwrap(), hash);
}

#[test]
fn six_word_regions_preserve_pass_order_and_follow_links_in_all_five_lists() {
    let mut stores = vec![(REGS + 0x07C, 1 << 21)];
    let pointers = [LIST, LIST + 4, LIST + 8, LIST + 12, LIST + 16];
    put(&mut stores, REGIONS, &[0x7000_0308]);
    put(&mut stores, REGIONS + 4, &pointers);
    put(
        &mut stores,
        REGIONS + 24,
        &[LAST | 0x308, EMPTY, EMPTY, EMPTY, EMPTY, EMPTY],
    );
    // Unknown code, then a link to the upper bank. Alignment bits ignored.
    let target = 0x40_1000;
    let link = 0xE000_0003 | target;
    put(&mut stores, LIST, &[0xC000_0001, link, END, END, END]);
    put(&mut stores, target, &[0xA260_0010, END, 0x8000_0000]);
    let mut session = display(&stores, &[]);
    let dc = inspect(&mut session);
    assert!(dc.dc_ta().type_two);
    let regions: Vec<_> = dc.dc_regions().collect();
    assert_eq!(regions.len(), 2);
    assert_eq!(regions[0].lists, pointers.map(Some));
    assert_eq!(regions[0].tile, [2, 3]);
    assert!(regions[0].keep_z && regions[0].no_flush && !regions[0].last);
    assert_eq!(regions[0].translucent, DcTranslucentOrder::List);
    assert_eq!(regions[1].address, REGIONS + 24);
    assert_eq!(regions[1].translucent, DcTranslucentOrder::Depth);
    assert!(regions[1].last);
    for (list, first) in DcList::ALL.into_iter().zip(pointers) {
        let word = dc.dc_objects(0, list).unwrap().next().unwrap();
        assert_eq!(word.address, first);
        assert_eq!(dc.dc_objects(1, list).unwrap().count(), 0);
    }
    let words: Vec<_> = dc.dc_objects(0, DcList::Opaque).unwrap().collect();
    assert_eq!(words.len(), 4);
    assert_eq!(words[0].entry, DcObject::Undocumented);
    assert_eq!(
        (words[1].raw, words[1].entry),
        (link, DcObject::Link(target))
    );
    assert_eq!(words[2].address, target);
    assert_eq!(
        words[2].entry,
        DcObject::Polygons {
            shape: DcShape::Quads { count: 2 },
            offset: 16,
            skip: 3,
            shadow: false,
        }
    );
    assert_eq!(words[3].entry, DcObject::End);
    let id = DcPolygonId {
        word: 2,
        polygon: 1,
        ..FIRST
    };
    let quad = dc.dc_polygon(id).unwrap();
    assert!(quad.quad);
    assert_eq!(quad.tag, (3 << 24) | ((16 + 3 + 4 * 6) << 3));
    for word in [0, 1, 3, 4, usize::MAX] {
        let bad = DcPolygonId { word, ..FIRST };
        assert_eq!(dc.dc_polygon(bad), Err(DebugError::InvalidTarget));
        assert_eq!(dc.dc_highlight(bad), Err(DebugError::InvalidTarget));
    }
    assert!(matches!(
        dc.dc_objects(usize::MAX, DcList::Opaque),
        Err(DebugError::InvalidTarget)
    ));
}

#[test]
fn strip_highlight_uses_the_triangle_tag_across_different_masks_and_repeated_tiles() {
    let mut stores = vec![(REGS + 0x098, 1)];
    put(&mut stores, REGIONS, &[0, LIST, EMPTY, EMPTY, EMPTY]);
    let right = [4, LIST + 8, EMPTY, EMPTY, EMPTY];
    put(&mut stores, REGIONS + 20, &right);
    put(
        &mut stores,
        REGIONS + 40,
        &[LAST | 4, LIST, EMPTY, EMPTY, EMPTY],
    );
    put(&mut stores, LIST, &[0x6000_0000, END, 0x2000_0000, END]);
    // Negative signed area normally culls, but this is the odd triangle.
    let mut block = vec![2 << 27, 0, 0];
    for (x, y) in [(0.0, 0.0), (30.0, 0.0), (30.0, 4.0), (36.0, 0.0)] {
        block.extend([x, y, 1.0].map(f32::to_bits));
    }
    put(&mut stores, PARAM, &block);
    let mut session = display(&stores, &[]);
    let dc = inspect(&mut session);
    assert!(!dc.dc_ta().type_two);
    let regions: Vec<_> = dc.dc_regions().collect();
    assert_eq!(regions.len(), 3);
    assert_eq!(regions[1].address, REGIONS + 20);
    assert_eq!(regions[1].lists[4], None);
    assert_eq!(regions[1].translucent, DcTranslucentOrder::List);
    let id = DcPolygonId {
        polygon: 1,
        ..FIRST
    };
    let other = DcPolygonId { region: 1, ..FIRST };
    let triangle = dc.dc_polygon(id).unwrap();
    assert!(triangle.odd && !triangle.quad);
    assert_eq!(triangle.tag, 1);
    assert_eq!(dc.dc_polygon(other).unwrap(), triangle);
    let masks = dc.dc_highlight(id).unwrap();
    assert_eq!(dc.dc_highlight(other).unwrap(), masks);
    assert_eq!(masks.len(), 2);
    assert_eq!(masks[0].origin, [0, 0]);
    assert_eq!(masks[1].origin, [32, 0]);
    assert_eq!(
        &masks[0].rows[..4],
        &[0xC000_0000, 0xC000_0000, 0xC000_0000, 0x4000_0000]
    );
    assert_eq!(&masks[1].rows[..4], &[7, 3, 0, 0]);
    assert!(masks.iter().all(|tile| tile.rows[4..] == [0; 28]));
    for polygon in [1, usize::MAX] {
        let missing = DcPolygonId { polygon, ..other };
        assert_eq!(dc.dc_polygon(missing), Err(DebugError::InvalidTarget));
    }
}

#[test]
fn array_highlight_respects_shape_list_and_tile_membership() {
    let mut stores = Vec::new();
    put(&mut stores, REGIONS, &[0, LIST, EMPTY, EMPTY, EMPTY]);
    put(
        &mut stores,
        REGIONS + 20,
        &[LAST | 4, LIST + 8, EMPTY, LIST, EMPTY],
    );
    // Quad 1 shares its tag with a triangle on the right, and the same
    // quad occurs there only in the translucent list.
    put(&mut stores, LIST, &[0xA200_0000, END, 0x8000_000F, END]);
    let mut block = vec![0, 0, 0];
    for (x, y) in [(29.0, 1.0), (35.0, 1.0), (35.0, 3.0), (29.0, 3.0)] {
        block.extend([x, y, 1.0].map(f32::to_bits));
    }
    put(&mut stores, PARAM + 60, &block);
    let mut session = display(&stores, &[]);
    let dc = inspect(&mut session);
    assert!(dc.dc_highlight(FIRST).unwrap().is_empty());
    let id = DcPolygonId {
        polygon: 1,
        ..FIRST
    };
    let quad = dc.dc_polygon(id).unwrap();
    assert!(quad.quad);
    assert_eq!(quad.tag, 15 << 3);
    assert_eq!(
        quad.vertices[3].position,
        [29.0, 3.0, 1.0].map(f32::to_bits)
    );
    let masks = dc.dc_highlight(id).unwrap();
    assert_eq!(masks.len(), 1);
    assert_eq!(masks[0].origin, [0, 0]);
    assert_eq!(&masks[0].rows[..4], &[0, 0xE000_0000, 0xE000_0000, 0]);
    let translucent = DcPolygonId {
        list: DcList::Translucent,
        region: 1,
        ..id
    };
    let right = dc.dc_highlight(translucent).unwrap();
    assert_eq!(right.len(), 1);
    assert_eq!(right[0].origin, [32, 0]);
    assert_eq!(&right[0].rows[..4], &[0, 7, 7, 0]);
}

#[test]
fn punch_through_array_decodes_both_materials_and_culls_back_faces() {
    let mut stores = vec![(REGS + 0x07C, 1 << 21), (REGS + 0x080, 0)];
    put(
        &mut stores,
        REGIONS,
        &[LAST, EMPTY, EMPTY, EMPTY, EMPTY, LIST],
    );
    // Two triangles, shadow, three words per area (packed UV and two colours).
    put(&mut stores, LIST, &[0x8360_0000, END]);
    let mut data = Vec::new();
    for mode in [3, 0] {
        data.extend([(mode << 27) | 0x0340_0000, 1, 2, 3, 4]);
        for (x, y) in [(0.0, 0.0), (3.0, 0.0), (0.0, 3.0)] {
            data.extend([x, y, 0.5].map(f32::to_bits));
            data.extend([0x3F80_4000, 5, 6, 0x4000_3F80, 7, 8]);
        }
    }
    put(&mut stores, PARAM, &data);
    let mut session = display(&stores, &[]);
    let dc = inspect(&mut session);
    assert!(dc.dc_ta().two_volumes);
    let first = DcPolygonId {
        list: DcList::PunchThrough,
        ..FIRST
    };
    assert!(dc.dc_highlight(first).unwrap().is_empty());
    let id = DcPolygonId {
        polygon: 1,
        ..first
    };
    let triangle = dc.dc_polygon(id).unwrap();
    assert!(triangle.shadow);
    assert_eq!(triangle.tag, 0x0B00_0100);
    assert_eq!((triangle.tsp, triangle.texture), ([1, 3], [2, 4]));
    let vertex = triangle.vertices[0];
    assert_eq!(vertex.base, [5, 7]);
    assert_eq!(vertex.offset, [6, 8]);
    assert_eq!(
        vertex.uv,
        [[0x3F80_0000, 0x4000_0000], [0x4000_0000, 0x3F80_0000]]
    );
    // Corner sampling keeps the fourth pixel along the top edge.
    let masks = dc.dc_highlight(id).unwrap();
    assert_eq!(&masks[0].rows[..5], &[15, 7, 3, 1, 0]);
}

#[test]
fn cyclic_links_and_unterminated_regions_do_not_publish_partial_highlights() {
    let mut stores = Vec::new();
    put(&mut stores, REGIONS, &[0, LIST, EMPTY, EMPTY, EMPTY]);
    put(
        &mut stores,
        REGIONS + 20,
        &[LAST | 4, LIST + 8, EMPTY, EMPTY, EMPTY],
    );
    put(
        &mut stores,
        LIST,
        &[0x8000_0000, END, 0xE000_0000 | (LIST + 8)],
    );
    let mut session = display(&stores, &[]);
    let dc = inspect(&mut session);
    let cycle = dc.dc_objects(1, DcList::Opaque).unwrap();
    assert_eq!(cycle.count(), 1 << 21);
    assert_eq!(dc.dc_highlight(FIRST), Err(DebugError::Unavailable));
    drop(session);

    // An array of zeroes always names tile (0,0). Give the first entry a
    // triangle without leaving a last bit anywhere in memory.
    let mut session = display(&[(VRAM + REGIONS + 4, LIST), (VRAM + LIST, 1 << 30)], &[]);
    let dc = inspect(&mut session);
    assert_eq!(dc.dc_regions().count(), (1 << 21) / 5);
    assert_eq!(dc.dc_highlight(FIRST), Err(DebugError::Unavailable));
}
