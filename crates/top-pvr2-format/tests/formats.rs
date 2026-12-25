// SPDX-License-Identifier: MPL-2.0
//! Texture memory views, twiddled order, region array, object lists and tile
//! accelerator parameters.
use top_pvr2_format::param::{
    ColType, Colour, CullMode, DepthCompare, FilterMode, FogMode, IspTspWord, ListType, ParaType,
    Pcw, PolygonGlobal, PolygonKind, ShadeMode, SpriteVertex, TextureControl, TileRect, TspWord,
    UserClip, Vertex, VertexKind,
};
use top_pvr2_format::region::{ObjectEntry, RegionEntry, vertex_words};
use top_pvr2_format::texture::{
    BANK_SIZE, PixelFormat, SIZE, level_start, palette4_index, palette8_index, stride_width,
    twiddled_index, view32_to_view64, view64_to_view32,
};

#[test]
fn texture_memory_views() {
    // Comstedt: 64-bit view bytes 0-3 are 32-bit view bytes 0-3, bytes 4-7
    // are at 0x400000, bytes 8-B are at 4.
    assert_eq!(view64_to_view32(0), 0);
    assert_eq!(view64_to_view32(4), BANK_SIZE);
    assert_eq!(view64_to_view32(8), 4);
    assert_eq!(view64_to_view32(SIZE - 1), SIZE - 1);
    for offset in (0..SIZE).step_by(0x1237) {
        assert_eq!(view32_to_view64(view64_to_view32(offset)), offset);
        assert_eq!(view64_to_view32(view32_to_view64(offset)), offset);
    }
}

#[test]
fn twiddled_order() {
    // The first four texels are (0,0), (0,1), (1,0), (1,1).
    let order = [(0, 0), (0, 1), (1, 0), (1, 1), (0, 2)];
    for (index, (x, y)) in (0..).zip(order) {
        assert_eq!(twiddled_index(x, y, 3, 3), index);
    }
    // A rectangle is a row of squares; every texel has its own index.
    for (log2_width, log2_height) in [(3, 3), (5, 3), (3, 6)] {
        let texels = 1_u32 << (log2_width + log2_height);
        let mut seen = vec![false; texels as usize];
        for y in 0..1 << log2_height {
            for x in 0..1 << log2_width {
                let index = twiddled_index(x, y, log2_width, log2_height) as usize;
                assert!(!std::mem::replace(&mut seen[index], true));
            }
        }
        assert!(seen.iter().all(|used| *used));
    }
    assert_eq!(twiddled_index(8, 0, 5, 3), 64);
}

#[test]
fn palette_and_stride() {
    assert_eq!(palette4_index(63, 15), 1023);
    assert_eq!(palette8_index(3, 255), 1023);
    assert_eq!(stride_width(20), 640);
    assert_eq!(PixelFormat::from_bits(5).bits_per_texel(), 4);
    assert_eq!(PixelFormat::from_bits(7).bits_per_texel(), 16);
}

/// The table of §3.6.2.4: byte offsets for 8-bit texels, which are also the
/// offsets in texels of the other formats.
#[test]
fn mip_map_levels() {
    let table = [
        0x3, 0x4, 0x8, 0x18, 0x58, 0x158, 0x558, 0x1558, 0x5558, 0x1_5558, 0x5_5558,
    ];
    for (level, expected) in (0..).zip(table) {
        assert_eq!(level_start(level), expected);
    }
    // 16-bit texels, then indices of a code book for four texels each.
    assert_eq!(
        [0, 1, 2, 10].map(|n| 2 * level_start(n)),
        [6, 8, 0x10, 0xA_AAB0]
    );
    assert_eq!(
        [0, 1, 2, 3, 10].map(|n| level_start(n) / 4),
        [0, 1, 2, 6, 0x1_5556]
    );
}

#[test]
fn region_entry() {
    let control = (1 << 31) | (1 << 28) | (14 << 8) | (19 << 2);
    let words = [
        control,
        0x0010_0000,
        0x8000_0000,
        0x0010_0020,
        0x8000_0000,
        0x40,
    ];
    let entry = RegionEntry::parse(&words, true);
    assert!(entry.control.last() && entry.control.no_flush() && !entry.control.keep_z());
    assert_eq!((entry.control.tile_x(), entry.control.tile_y()), (19, 14));
    assert_eq!(entry.lists[0].address(), Some(0x0010_0000));
    assert_eq!(entry.lists[1].address(), None);
    assert_eq!(entry.lists[4].address(), Some(0x40));
    let type1 = RegionEntry::parse(&words, false);
    assert_eq!(type1.lists[4].address(), None);
}

#[test]
fn object_list_entries() {
    assert_eq!(
        ObjectEntry::parse(0x7E60_0010),
        ObjectEntry::TriangleStrip {
            mask: 0x3F,
            shadow: false,
            skip: 3,
            param_offset: 0x10,
        }
    );
    assert_eq!(
        ObjectEntry::parse((4 << 29) | (15 << 25) | (1 << 24) | (1 << 21)),
        ObjectEntry::TriangleArray {
            count: 16,
            shadow: true,
            skip: 1,
            param_offset: 0,
        }
    );
    assert!(matches!(
        ObjectEntry::parse(5 << 29),
        ObjectEntry::QuadArray { count: 1, .. }
    ));
    assert_eq!(
        ObjectEntry::parse(0xF000_0000),
        ObjectEntry::Link {
            end_of_list: true,
            next: 0,
        }
    );
    assert_eq!(
        ObjectEntry::parse(0xE012_3458),
        ObjectEntry::Link {
            end_of_list: false,
            next: 0x0012_3458,
        }
    );
    assert!(matches!(
        ObjectEntry::parse(6 << 29),
        ObjectEntry::Undocumented(_)
    ));
    assert_eq!((vertex_words(3, false), vertex_words(3, true)), (6, 9));
}

#[test]
fn parameter_control_word() {
    // Polygon, translucent list, group enable, strips of 6, inside clip,
    // textured, offset colour, Gouraud, 16-bit U/V.
    let pcw = Pcw(0x828E_000F);
    assert_eq!(pcw.para_type(), ParaType::PolygonOrModifierVolume);
    assert_eq!(pcw.list_type(), Some(ListType::Translucent));
    assert!(pcw.group_enable() && pcw.gouraud() && pcw.uv16());
    assert_eq!((pcw.strip_len(), pcw.user_clip()), (6, UserClip::Inside));
    assert_eq!(pcw.col_type(), ColType::Packed);
    assert_eq!(VertexKind::select(pcw), VertexKind::P4);
    // Vertex with end of strip.
    assert_eq!(Pcw(0xF000_0000).para_type(), ParaType::Vertex);
    assert!(Pcw(0xF000_0000).end_of_strip());
    assert_eq!(Pcw(0).para_type(), ParaType::EndOfList);
}

#[test]
fn layouts_for_every_control_combination() {
    for bits in 0..0x80 {
        let pcw = Pcw(0x8000_0000 | bits);
        let kind = VertexKind::select(pcw);
        // Only textured vertices with floating colour or with two volumes need
        // 16 words.
        let long = pcw.texture() && (pcw.volume() || pcw.col_type() == ColType::Floating);
        assert_eq!(kind.words(), if long { 16 } else { 8 }, "{bits:02X}");
        if pcw.volume() && pcw.col_type() == ColType::Floating {
            // As intensity with the previous face colours.
            let intensity = Pcw(pcw.0 | 0x20);
            assert_eq!(kind, VertexKind::select(intensity));
            assert_eq!(PolygonKind::select(pcw), PolygonKind::select(intensity));
        }
    }
    assert_eq!(PolygonKind::select(Pcw(0x2C)), PolygonKind::Type2);
    assert_eq!(PolygonKind::select(Pcw(0x20)), PolygonKind::Type1);
    assert_eq!(PolygonKind::select(Pcw(0x60)), PolygonKind::Type4);
}

#[test]
fn rendering_words() {
    let isp = IspTspWord((6 << 29) | (2 << 27) | (1 << 25) | (1 << 23));
    assert_eq!(isp.depth_compare(), DepthCompare::GreaterOrEqual);
    assert_eq!(isp.cull_mode(), CullMode::Negative);
    assert!(isp.texture() && isp.gouraud() && !isp.uv16() && !isp.offset());

    let tsp = TspWord((2 << 22) | (1 << 13) | (4 << 8) | (3 << 6) | (5 << 3) | 7);
    assert_eq!(tsp.fog(), FogMode::NoFog);
    assert_eq!(tsp.filter(), FilterMode::Bilinear);
    assert_eq!(tsp.shade(), ShadeMode::ModulateAlpha);
    assert_eq!((tsp.u_size(), tsp.v_size()), (256, 1024));
    assert_eq!(tsp.mipmap_d_adjust(), 4);

    let texture = TextureControl(0xC800_1000);
    assert!(texture.mipmapped() && texture.vq() && !texture.non_twiddled());
    assert_eq!(texture.pixel_format(), PixelFormat::Rgb565);
    assert_eq!(texture.address(), 0x1000);
    assert_eq!(TextureControl(0x2FE0_0000).palette_selector4(), 63);
}

#[test]
fn vertex_words_are_placed_by_kind() {
    let words: [u32; 16] = std::array::from_fn(|n| 0x100 * u32::try_from(n).unwrap());
    let v = Vertex::parse(VertexKind::P3, &words).unwrap();
    assert_eq!(v.xyz, [0x100, 0x200, 0x300]);
    assert_eq!(v.uv[0], [0x400, 0x500]);
    assert_eq!(v.base[0], Colour::Packed(0x600));
    assert_eq!(v.offset, [Colour::Packed(0x700), Colour::Absent]);
    let v = Vertex::parse(VertexKind::P5, &words).unwrap();
    assert_eq!(v.base[0], Colour::Floating([0x800, 0x900, 0xA00, 0xB00]));
    let v = Vertex::parse(VertexKind::P13, &words).unwrap();
    assert_eq!(v.uv, [[0x400, 0x500], [0x800, 0x900]]);
    assert_eq!(v.base[1], Colour::Intensity(0xA00));
    let mut half = words;
    half[4] = 0x3F80_3F00; // U = 1.0, V = 0.5 as the high halves of floats.
    let v = Vertex::parse(VertexKind::P4, &half).unwrap();
    assert_eq!(v.uv[0], [1.0_f32.to_bits(), 0.5_f32.to_bits()]);
    assert_eq!(Vertex::parse(VertexKind::Sprite1, &words), None);

    let sprite = SpriteVertex::parse(VertexKind::Sprite1, &words);
    assert_eq!(
        (sprite.d, sprite.uv),
        ([0xA00, 0xB00], [0xD00, 0xE00, 0xF00])
    );
    let global = PolygonGlobal::parse(PolygonKind::Type2, &words);
    assert_eq!(global.face_base[0], Some([0x800, 0x900, 0xA00, 0xB00]));
    assert_eq!(global.face_offset, Some([0xC00, 0xD00, 0xE00, 0xF00]));
}

#[test]
fn tile_rectangle() {
    let words = [0x2000_0000, 0, 0, 0, 1, 2, 19, 14];
    let rect = TileRect::parse(&words);
    assert_eq!(
        (rect.x_min, rect.y_min, rect.x_max, rect.y_max),
        (1, 2, 19, 14)
    );
}
