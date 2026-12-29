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
    BANK_SIZE, MAX_MIP_LEVELS, MAX_MIP_LOG2, MIP_LEVEL_STARTS, PixelFormat, SIZE,
    VQ_CODEBOOK_BYTES, VQ_CODEBOOK_ENTRIES, VQ_ENTRY_BYTES, level_byte_offset, level_start,
    palette4_index, palette8_index, stride_width, twiddled_index, view32_to_view64,
    view64_to_view32, vq_codebook_offset, vq_index_location, vq_level_byte_offset,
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
    assert_eq!(stride_width(0), 0);
    assert_eq!(stride_width(1), 32);
    assert_eq!(stride_width(10), 320);
    assert_eq!(stride_width(20), 640);
    assert_eq!(stride_width(31), 992);
    assert_eq!(stride_width(0xFFFF_FFE0 | 0x14), 640);
    assert_eq!(PixelFormat::from_bits(5).bits_per_texel(), 4);
    assert_eq!(PixelFormat::from_bits(7).bits_per_texel(), 16);
}

#[test]
fn vq_codebook_and_index_locations() {
    assert_eq!(VQ_CODEBOOK_ENTRIES, 256);
    assert_eq!(VQ_ENTRY_BYTES, 8);
    assert_eq!(VQ_CODEBOOK_BYTES, 2048);
    assert_eq!(VQ_CODEBOOK_ENTRIES * VQ_ENTRY_BYTES, VQ_CODEBOOK_BYTES);

    for format in [
        PixelFormat::Argb1555,
        PixelFormat::Rgb565,
        PixelFormat::Argb4444,
        PixelFormat::Yuv422,
        PixelFormat::BumpMap,
        PixelFormat::Reserved,
    ] {
        assert_eq!(format.vq_texels_per_entry(), 4);
    }
    assert_eq!(PixelFormat::Palette8.vq_texels_per_entry(), 8);
    assert_eq!(PixelFormat::Palette4.vq_texels_per_entry(), 16);

    assert_eq!(vq_codebook_offset(0), 0);
    assert_eq!(vq_codebook_offset(1), 8);
    assert_eq!(vq_codebook_offset(255), 2040);
    assert_eq!(vq_codebook_offset(256), 0);

    assert_eq!(vq_index_location(0, PixelFormat::Argb1555), (2048, 0));
    assert_eq!(vq_index_location(3, PixelFormat::Argb1555), (2048, 3));
    assert_eq!(vq_index_location(4, PixelFormat::Argb1555), (2049, 0));
    assert_eq!(
        vq_index_location(twiddled_index(2, 0, 3, 3), PixelFormat::Rgb565),
        (2050, 0)
    );
    assert_eq!(
        vq_index_location(level_start(10), PixelFormat::Argb4444),
        (2048 + 0x1_5556, 0)
    );
    assert_eq!(vq_index_location(7, PixelFormat::Palette8), (2048, 7));
    assert_eq!(vq_index_location(8, PixelFormat::Palette8), (2049, 0));
    assert_eq!(vq_index_location(15, PixelFormat::Palette4), (2048, 15));
    assert_eq!(vq_index_location(16, PixelFormat::Palette4), (2049, 0));
}

/// The table of §3.6.2.4: byte offsets for 8-bit texels, which are also the
/// offsets in texels of the other formats, plus byte offsets for 16-bit,
/// 4-bit and VQ textures across all 11 levels (1×1..1024×1024).
#[test]
fn mip_map_levels() {
    assert_eq!(MAX_MIP_LOG2, 10);
    assert_eq!(MAX_MIP_LEVELS, 11);
    let table = [
        0x3, 0x4, 0x8, 0x18, 0x58, 0x158, 0x558, 0x1558, 0x5558, 0x1_5558, 0x5_5558,
    ];
    assert_eq!(MIP_LEVEL_STARTS, table);
    for (level, expected) in (0..).zip(table) {
        assert_eq!(level_start(level), expected);
    }

    let bytes_16 = [
        0x6, 0x8, 0x10, 0x30, 0xB0, 0x2B0, 0xAB0, 0x2AB0, 0xAAB0, 0x2_AAB0, 0xA_AAB0,
    ];
    let bytes_4 = [
        0x1, 0x2, 0x4, 0xC, 0x2C, 0xAC, 0x2AC, 0xAAC, 0x2AAC, 0xAAAC, 0x2_AAAC,
    ];
    let bytes_vq16 = [
        0x0, 0x1, 0x2, 0x6, 0x16, 0x56, 0x156, 0x556, 0x1556, 0x5556, 0x1_5556,
    ];
    for level in 0..=MAX_MIP_LOG2 {
        let index = level as usize;
        assert_eq!(
            level_byte_offset(level, PixelFormat::Argb1555),
            bytes_16[index]
        );
        assert_eq!(
            level_byte_offset(level, PixelFormat::Rgb565),
            bytes_16[index]
        );
        assert_eq!(
            level_byte_offset(level, PixelFormat::Argb4444),
            bytes_16[index]
        );
        assert_eq!(
            level_byte_offset(level, PixelFormat::Palette8),
            table[index]
        );
        assert_eq!(
            level_byte_offset(level, PixelFormat::Palette4),
            bytes_4[index]
        );
        assert_eq!(
            vq_level_byte_offset(level, PixelFormat::Argb1555),
            bytes_vq16[index]
        );
    }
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
