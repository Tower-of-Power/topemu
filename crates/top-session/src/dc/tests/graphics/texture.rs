// SPDX-License-Identifier: MPL-2.0
//! Synthetic stores to both texture memory paths and Holly's palette RAM.
//! Pixel values and offsets follow System Architecture §§3.6 and 3.7.9.

use top_host_api::{DcPaletteFormat, DcTexel, DcTextureFormat, DcTextureLayout, DcTextureSource};

use super::*;

const WIDE: u32 = 0xA400_0000;
const PALETTE: u32 = REGS + 0x1000;
const PAL_CTRL: u32 = REGS + 0x108;
const RASTER: u32 = 1 << 26;
const VQ: u32 = 1 << 30;
const MIP: u32 = 1 << 31;

fn words(tsp: u32, control: u32) -> DcTextureSource {
    DcTextureSource::Words { tsp, control }
}

#[test]
fn polygon_texture_selects_both_materials_and_rejects_invalid_targets() {
    let mut stores = vec![
        (REGS + 0x074, 0),
        (WIDE + 0x1000, 0xFC00),
        (WIDE + 0x2000, 0x1234),
    ];
    put(&mut stores, REGIONS, &[LAST, LIST, LIST, LIST + 8, LIST]);
    put(&mut stores, LIST, &[0x8160_0000, END, 0x8000_0040, END]);
    // One two-volume triangle. Area 1 requests bilinear filtering and
    // ignores texture alpha, neither of which changes the stored colour.
    put(
        &mut stores,
        PARAM,
        &[1 << 25, 1, 0x200, 0x0008_2008, 0x1000_0400],
    );
    let mut session = display(&stores, &[]);
    let dc = inspect(&mut session);
    let polygon = dc.dc_polygon(FIRST).unwrap();
    let source = |id, area| DcTextureSource::Polygon { id, area };
    for (area, size, address, colour) in [
        (0, [8, 16], 0x1000, [255, 255, 0, 0]),
        (1, [16, 8], 0x2000, [17, 34, 51, 68]),
    ] {
        let image = dc.dc_texture(source(FIRST, area), 0).unwrap();
        assert_eq!(image.size, size);
        assert_eq!(image.address, address);
        assert_eq!(image.texels[0].argb, colour);
        let raw = words(polygon.tsp[area], polygon.texture[area]);
        assert_eq!(dc.dc_texture(raw, 0).unwrap(), image);
    }
    let invalid = Err(DebugError::InvalidTarget);
    for list in [
        DcList::OpaqueVolume,
        DcList::TranslucentVolume,
        DcList::Translucent,  // untextured
        DcList::PunchThrough, // absent
    ] {
        let id = DcPolygonId { list, ..FIRST };
        assert_eq!(dc.dc_texture(source(id, 0), 0), invalid);
    }
    assert_eq!(dc.dc_texture(source(FIRST, usize::MAX), 0), invalid);
    assert_eq!(dc.dc_texture(source(FIRST, 0), 1), invalid);
}

#[test]
fn twiddled_rectangles_cross_banks_and_wrap_in_wide_memory_order() {
    let stores = [
        (WIDE + 0x007F_FFF8, 0x8002_8001),
        (VRAM + 0x007F_FFFC, 0x8008_8004), // last word of the second bank
        (WIDE, 0x8010),
        (WIDE + 120, 0x801F), // first texel of the lower 8×8 square
    ];
    let mut session = display(&stores, &[]);
    let dc = inspect(&mut session);
    let address = 0x001F_FFFF;
    let image = dc.dc_texture(words(1, address), 0).unwrap();
    assert_eq!(image.address, 0x00FF_FFF8);
    assert_eq!(image.size, [8, 16]);
    assert_eq!(image.format, DcTextureFormat::Argb1555);
    assert_eq!(image.layout, DcTextureLayout::Twiddled);
    assert_eq!(image.texels.len(), 128);
    let blue = [0, 1, 8, 9, 16, 64].map(|i| image.texels[i].argb[3]);
    assert_eq!(blue, [8, 33, 16, 66, 132, 255]);
    let reserved = dc.dc_texture(words(1, (7 << 27) | address), 0).unwrap();
    assert_eq!(reserved.format, DcTextureFormat::Reserved);
    assert_eq!(reserved.texels, image.texels);
    let bump = dc.dc_texture(words(1, (4 << 27) | address), 0).unwrap();
    assert_eq!(bump.format, DcTextureFormat::BumpMap);
    assert_eq!(bump.texels[1].raw, 0x8004);
}

#[test]
fn raster_stride_and_yuv_pairs_ignore_compression_and_mip_flags() {
    let stores = [
        (REGS + 0x0E4, 2),
        (WIDE, 0x3288_6480),
        (WIDE + 16, 0x07E0),
        (WIDE + 128, 0xF800),
    ];
    let mut session = display(&stores, &[]);
    let dc = inspect(&mut session);
    let yuv = dc.dc_texture(words(0, RASTER | (3 << 27)), 0).unwrap();
    assert_eq!(yuv.layout, DcTextureLayout::Raster { stride: 8 });
    assert_eq!(yuv.format, DcTextureFormat::Yuv422);
    assert_eq!(yuv.texels[0].argb, [255, 111, 95, 100]);
    assert_eq!(yuv.texels[1].argb, [255, 61, 45, 50]);
    assert_eq!(yuv.texels[8].raw, 0x07E0);
    let source = words(0, MIP | VQ | RASTER | (1 << 25) | (1 << 27));
    let rgb = dc.dc_texture(source, 0).unwrap();
    assert_eq!(rgb.layout, DcTextureLayout::Raster { stride: 64 });
    assert_eq!(rgb.format, DcTextureFormat::Rgb565);
    assert_eq!(rgb.size, [8, 8]);
    assert_eq!(rgb.levels, 1);
    assert_eq!(rgb.texels[8].argb, [255, 248, 0, 0]);
    assert_eq!(dc.dc_texture(source, 1), Err(DebugError::InvalidTarget));
}

#[test]
fn palette_preserves_raw_words_and_decodes_all_four_formats() {
    let raw = 0x1234_FC00;
    for (mode, format, argb) in [
        (0, DcPaletteFormat::Argb1555, [255, 255, 0, 0]),
        (1, DcPaletteFormat::Rgb565, [255, 255, 130, 0]),
        (2, DcPaletteFormat::Argb4444, [255, 204, 0, 0]),
        (3, DcPaletteFormat::Argb8888, [18, 52, 252, 0]),
    ] {
        let stores = [(PAL_CTRL, mode), (PALETTE, raw), (PALETTE + 4092, raw)];
        let mut session = display(&stores, &[]);
        let dc = inspect(&mut session);
        let palette = dc.dc_palette();
        assert_eq!(palette.format, format);
        assert_eq!(palette.entries.len(), 1024);
        assert_eq!(palette.entries[0], DcTexel { raw, argb });
        assert_eq!(palette.entries[1023], palette.entries[0]);
        let image = dc.dc_texture(words(0, 5 << 27), 0).unwrap();
        assert_eq!(image.texels[0], DcTexel { raw: 0, argb });
    }
}

#[test]
fn indexed_code_books_select_the_last_banks_and_survive_restore_without_side_effects() {
    let stores = [
        (PAL_CTRL, 3),
        (PALETTE + 4 * 1009, 0x1020_3040),
        (PALETTE + 4 * 1023, 0x5060_7080),
        (WIDE + 2040, 0x0000_F1FF), // code 255
        (WIDE + 2048, 255),
    ];
    let mut session = display(&stores, &[]);
    let saved = session.save_bytes(StateContext::File).unwrap();
    let hash = session.state_hash().unwrap();
    let cut = session.cut();
    let dc = inspect(&mut session);
    let palette = dc.dc_palette();
    let four = words(0, VQ | (5 << 27) | (63 << 21));
    let eight = words(0, VQ | (6 << 27) | (3 << 25));
    let small = dc.dc_texture(four, 0).unwrap();
    let large = dc.dc_texture(eight, 0).unwrap();
    assert_eq!(small.format, DcTextureFormat::Palette4 { bank: 63 });
    assert_eq!(large.format, DcTextureFormat::Palette8 { bank: 3 });
    assert_eq!(small.layout, DcTextureLayout::VectorQuantised);
    assert_eq!(large.layout, DcTextureLayout::VectorQuantised);
    assert_eq!(small.texels[0].raw, 15);
    assert_eq!(small.texels[1].raw, 1);
    assert_eq!(large.texels[0].raw, 255);
    assert_eq!(large.texels[8].raw, 241);
    assert_eq!(small.texels[0].argb, [80, 96, 112, 128]);
    assert_eq!(large.texels[0].argb, palette.entries[1023].argb);
    assert_eq!(small.texels[1].argb, palette.entries[1009].argb);
    assert_eq!(large.texels[8].argb, [16, 32, 48, 64]);
    assert_eq!(session.cut(), cut);
    assert_eq!(session.state_hash().unwrap(), hash);
    session.reset(ResetKind::PowerOn).unwrap();
    let reset = inspect(&mut session);
    assert_eq!(reset.dc_palette().entries[1023].raw, 0);
    assert_eq!(reset.dc_texture(four, 0).unwrap().texels[0].raw, 0);
    session.load_bytes(StateContext::File, &saved).unwrap();
    let restored = inspect(&mut session);
    assert_eq!(restored.dc_palette(), palette);
    assert_eq!(restored.dc_texture(four, 0).unwrap(), small);
    assert_eq!(restored.dc_texture(eight, 0).unwrap(), large);
    assert_eq!(session.state_hash().unwrap(), hash);
}

#[test]
fn compressed_mip_levels_use_the_square_u_size_and_padded_index_offsets() {
    let stores = [
        (WIDE + 8, 0x2222_1111),
        (WIDE + 12, 0x4444_3333),
        (WIDE + 2048, 0x0001_0001), // 1×1 and 4×4
        (WIDE + 2052, 0x0001_0000), // 8×8
    ];
    let mut session = display(&stores, &[]);
    let dc = inspect(&mut session);
    let source = words(7, MIP | VQ | (2 << 27));
    for (level, side, first) in [(0, 8, 0x1111), (1, 4, 0x1111), (2, 2, 0), (3, 1, 0x4444)] {
        let image = dc.dc_texture(source, level).unwrap();
        assert_eq!(image.levels, 4);
        assert_eq!(image.size, [side; 2]);
        assert_eq!(image.texels.len(), (side * side) as usize);
        assert_eq!(image.texels[0].raw, first);
    }
    for level in [4, u32::MAX] {
        assert_eq!(dc.dc_texture(source, level), Err(DebugError::InvalidTarget));
    }
}
