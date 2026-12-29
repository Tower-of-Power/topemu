// SPDX-License-Identifier: MPL-2.0
//! Configurable 8 MiB (Dreamcast) and 16 MiB (NAOMI / NAOMI 2) CLX2 VRAM
//! geometry, byte-lane preservation across 4, 8, 12, and 16 MiB boundaries,
//! U-5841 candidate narrow/wide mappings, and pointer helpers.

use top_pvr2_format::VramGeometry;
use top_pvr2_format::param::{TextureControl, object_list_set_pointer_in};
use top_pvr2_format::region::{ListPointer, ObjectEntry};
use top_pvr2_format::texture::{
    BANK_SIZE, NAOMI_SIZE, PAGE_SIZE, SIZE, view32_to_view64, view32_to_view64_with,
    view64_to_view32, view64_to_view32_with,
};

#[test]
fn geometry_constants_and_metadata() {
    assert_eq!(VramGeometry::default(), VramGeometry::DREAMCAST);
    assert_eq!(VramGeometry::DREAMCAST, VramGeometry::Mib8);
    assert_eq!(VramGeometry::NAOMI, VramGeometry::Mib16);

    assert_eq!(PAGE_SIZE, 0x0080_0000);
    assert_eq!(NAOMI_SIZE, 0x0100_0000);
    assert_eq!(SIZE, PAGE_SIZE);
    assert_eq!(BANK_SIZE, 0x0040_0000);

    let dc = VramGeometry::DREAMCAST;
    assert_eq!(dc.bytes(), 0x0080_0000);
    assert_eq!(dc.bytes_usize(), 0x0080_0000);
    assert_eq!(dc.words(), 0x0020_0000);
    assert_eq!(dc.mask(), 0x007F_FFFF);
    assert_eq!(dc.word_mask(), 0x007F_FFFC);
    assert_eq!(dc.block_mask(), 0x007F_FFE0);
    assert_eq!(dc.bank_size(), 0x0040_0000);
    assert_eq!(dc.page_size(), 0x0080_0000);
    assert_eq!(dc.pages(), 1);
    assert!(dc.contains(0x007F_FFFF));
    assert!(!dc.contains(0x0080_0000));

    let naomi = VramGeometry::NAOMI;
    assert_eq!(naomi.bytes(), 0x0100_0000);
    assert_eq!(naomi.bytes_usize(), 0x0100_0000);
    assert_eq!(naomi.words(), 0x0040_0000);
    assert_eq!(naomi.mask(), 0x00FF_FFFF);
    assert_eq!(naomi.word_mask(), 0x00FF_FFFC);
    assert_eq!(naomi.block_mask(), 0x00FF_FFE0);
    assert_eq!(naomi.bank_size(), 0x0040_0000);
    assert_eq!(naomi.page_size(), 0x0080_0000);
    assert_eq!(naomi.pages(), 2);
    assert!(naomi.contains(0x0080_0000));
    assert!(naomi.contains(0x00FF_FFFF));
    assert!(!naomi.contains(0x0100_0000));

    assert_eq!(VramGeometry::from_bytes(SIZE), Some(dc));
    assert_eq!(VramGeometry::from_bytes(NAOMI_SIZE), Some(naomi));
    assert_eq!(VramGeometry::from_bytes(BANK_SIZE), None);
    assert_eq!(VramGeometry::from_bytes(0), None);

    assert_eq!(VramGeometry::from_memory_len(0), dc);
    assert_eq!(VramGeometry::from_memory_len(SIZE as usize), dc);
    assert_eq!(VramGeometry::from_memory_len((NAOMI_SIZE - 1) as usize), dc);
    assert_eq!(VramGeometry::from_memory_len(NAOMI_SIZE as usize), naomi);
}

#[test]
fn u5841_candidate_offsets_and_byte_lanes_around_4_8_12_16_mib() {
    let naomi = VramGeometry::NAOMI;
    let dc = VramGeometry::DREAMCAST;

    // U-5841 candidate narrow offsets -> expected wide offsets on 16 MiB NAOMI:
    // Bit 23 selects the 8 MiB page, bit 22 selects the 4 MiB bank inside it.
    let pairs: [(u32, u32, u32, u32); 12] = [
        // (narrow, wide, page, narrow_bank)
        (0x0000_0000, 0x0000_0000, 0, 0),
        (0x0000_0004, 0x0000_0008, 0, 0),
        (0x003F_FFFC, 0x007F_FFF8, 0, 0),
        (0x0040_0000, 0x0000_0004, 0, 1),
        (0x0040_0004, 0x0000_000C, 0, 1),
        (0x007F_FFFC, 0x007F_FFFC, 0, 1),
        (0x0080_0000, 0x0080_0000, 1, 0),
        (0x0080_0004, 0x0080_0008, 1, 0),
        (0x00BF_FFFC, 0x00FF_FFF8, 1, 0),
        (0x00C0_0000, 0x0080_0004, 1, 1),
        (0x00C0_0004, 0x0080_000C, 1, 1),
        (0x00FF_FFFC, 0x00FF_FFFC, 1, 1),
    ];

    for (narrow, wide, page, bank) in pairs {
        for lane in 0..4_u32 {
            let n = narrow + lane;
            let w = wide + lane;
            assert_eq!(naomi.view32_to_view64(n), w, "narrow {n:#010X}");
            assert_eq!(naomi.view64_to_view32(w), n, "wide {w:#010X}");
            assert_eq!(view32_to_view64_with(n, naomi), w);
            assert_eq!(view64_to_view32_with(w, naomi), n);
            assert_eq!(naomi.page(n), page);
            assert_eq!(naomi.page(w), page);
            assert_eq!(naomi.narrow_bank(n), bank);
            assert_eq!(naomi.wide_bank(w), bank);
            // Wrapping at 16 MiB aliases back to page 0.
            assert_eq!(naomi.view32_to_view64(n + NAOMI_SIZE), w);
            assert_eq!(naomi.view64_to_view32(w + NAOMI_SIZE), n);
            // On Dreamcast (8 MiB), page 1 aliases onto page 0 identically.
            assert_eq!(dc.view32_to_view64(n), view32_to_view64(n));
            assert_eq!(dc.view64_to_view32(w), view64_to_view32(w));
            assert_eq!(dc.view32_to_view64(n), w & (SIZE - 1));
            assert_eq!(dc.view64_to_view32(w), n & (SIZE - 1));
            assert_eq!(dc.page(n), 0);
        }
    }

    // Final byte at 16 MiB - 1 and first wrapped byte at 16 MiB.
    assert_eq!(naomi.view32_to_view64(0x00FF_FFFF), 0x00FF_FFFF);
    assert_eq!(naomi.view64_to_view32(0x00FF_FFFF), 0x00FF_FFFF);
    assert_eq!(naomi.view32_to_view64(0x0100_0000), 0);
    assert_eq!(naomi.view64_to_view32(0x0100_0000), 0);
}

#[test]
fn wide_narrow_bijection_across_all_boundaries() {
    for geometry in [VramGeometry::DREAMCAST, VramGeometry::NAOMI] {
        let size = geometry.bytes();
        // Dense check around every 4 MiB boundary (0, 4, 8, 12, 16 MiB).
        for boundary in [0_u32, BANK_SIZE, PAGE_SIZE, PAGE_SIZE + BANK_SIZE, size] {
            for delta in -16_i32..=16 {
                let offset = boundary.wrapping_add_signed(delta);
                let expected = geometry.wrap(offset);
                let to32 = geometry.view64_to_view32(offset);
                let to64 = geometry.view32_to_view64(offset);
                assert_eq!(to32 & 3, expected & 3);
                assert_eq!(to64 & 3, expected & 3);
                assert_eq!(geometry.view32_to_view64(to32), expected);
                assert_eq!(geometry.view64_to_view32(to64), expected);
            }
        }
        // Full-range strided sweep with coprime step covering every byte lane.
        for offset in (0..size).step_by(0x1237) {
            assert_eq!(
                geometry.view32_to_view64(geometry.view64_to_view32(offset)),
                offset
            );
            assert_eq!(
                geometry.view64_to_view32(geometry.view32_to_view64(offset)),
                offset
            );
        }
    }
}

#[test]
fn pointer_and_fb_write_helpers_respect_geometry() {
    let dc = VramGeometry::DREAMCAST;
    let naomi = VramGeometry::NAOMI;

    // TextureControl: 21-bit address in 8-byte units covers full 16 MiB.
    let high_tex = TextureControl(0x001F_FFFF);
    assert_eq!(high_tex.address(), 0x001F_FFFF);
    assert_eq!(high_tex.byte_address(naomi), 0x00FF_FFF8);
    assert_eq!(high_tex.byte_address(dc), 0x007F_FFF8);

    // ListPointer, ObjectEntry::Link, and object_list_set_pointer_in.
    let high_ptr = ListPointer(0x00C1_2344);
    assert_eq!(high_ptr.address(), Some(0x00C1_2344));
    assert_eq!(high_ptr.address_in(naomi), Some(0x00C1_2344));
    assert_eq!(high_ptr.address_in(dc), Some(0x0041_2344));
    assert_eq!(ListPointer::EMPTY.address_in(naomi), None);

    let link = ObjectEntry::parse(0xE0FF_FFFC);
    assert_eq!(link.next_in(naomi), Some(0x00FF_FFFC));
    assert_eq!(link.next_in(dc), Some(0x007F_FFFC));
    assert_eq!(ObjectEntry::parse(0xF0FF_FFFC).next_in(naomi), None);

    let ols = [0x4000_0000, 0x0080_1234, 0, 0, 0, 0, 0, 0];
    assert_eq!(object_list_set_pointer_in(&ols, naomi), 0x0080_1234);
    assert_eq!(object_list_set_pointer_in(&ols, dc), 0x0000_1234);

    // Framebuffer write path flag stays independent of offset wrap at 16 MiB.
    assert_eq!(naomi.place_fb_write(0x00FF_FFFC, true), 0x00FF_FFFC);
    assert_eq!(naomi.place_fb_write(0x0100_0000, true), 0x0000_0000);
    assert_eq!(naomi.place_fb_write(0x00C0_0000, false), 0x0080_0004);
    assert_eq!(naomi.place_fb_write(0x0100_0004, false), 0x0000_0008);
    assert_eq!(dc.place_fb_write(0x00C0_0000, false), 0x0000_0004);
    assert_eq!(dc.place_fb_write(0x0080_0008, true), 0x0000_0008);
}
