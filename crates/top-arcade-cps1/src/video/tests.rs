// SPDX-License-Identifier: MPL-2.0
//! Single-source (MAME) video expectations from the board research, §§5–8.

use super::*;
use alloc::vec;

#[test]
fn palette_page_holes_retention_and_dac_endpoints() {
    let mut v = Video::new(Profile::Ffight);
    assert_eq!(v.ports.layer, 0x2e);
    assert_eq!(v.ports.priority, Some([0x26, 0x30, 0x28, 0x32]));
    v.control.b[0x2a / 2] = 0xa;
    v.control.a[5] = 0x9007;
    assert!(v.gfx.set16(0x400, 0x0f00));
    assert!(v.gfx.set16(0xc00, 0xffff));
    assert!(v.palette.set16(0x800, 0x1234));
    v.transfer();
    assert!(v.gfx.set16(0x400, 0));
    assert_eq!(word(v.palette.bytes(), 0x400), 0x0f00);
    assert_eq!(word(v.palette.bytes(), 0x800), 0x1234);
    assert_eq!(word(v.palette.bytes(), 0xc00), 0xffff);
    assert_eq!(rgb(0x0f00), [85, 0, 0]);
    assert_eq!(rgb(0xffff), [255; 3]);
    assert_eq!(rgb(0xf000), [0; 3]);
    assert_eq!(rgb(0xf123), [17, 34, 51]);
    v.control.a[5] = 0x9300;
    v.transfer();
    assert_eq!(word(v.palette.bytes(), 0x400), 0x0f00);
}

#[test]
fn plane_significance_column_parity_map_bands_and_flips() {
    for plane in 0..4 {
        let mut group = [0; 4];
        group[plane] = 0x80;
        assert_eq!(pen(&group, 0, 0), 1 << plane);
        assert_eq!(pen(&group, 0, 1), 0);
    }
    let mut v = Video::new(Profile::Sfzch);
    v.control.b[0x26 / 2] = 14;
    v.control.a[17] = 12;
    let mut rom = vec![0; 512];
    rom[0] = 0x80;
    rom[5] = 0x80;
    assert_eq!(v.scroll(&rom, 1, 0, 0), Some((513, false)));
    assert_eq!(v.scroll(&rom, 1, 8, 0), Some((514, false)));
    for layer in 1..=3 {
        let size = 4 << layer;
        let band = 4 * 64 * (256 / size);
        assert!(v.gfx.set16(band + 2, 1));
        assert_eq!(
            v.scroll(&rom, layer, 0, 256),
            Some((layer * 512 + 17, false))
        );
        assert_eq!(v.scroll(&rom, layer, 0, 255), Some((layer * 512, false)));
        assert!(v.gfx.set16(band + 2, 0));
        assert!(v.gfx.set16(2, 0x60));
        assert_eq!(
            v.scroll(&rom, layer, size - 1, size - 1),
            Some((layer * 512 + 1, false))
        );
        assert!(v.gfx.set16(2, 0));
    }
    v.control.a[17] = 0;
    assert_eq!(v.scroll(&rom, 2, 0, 0), None);
    assert_eq!(v.scroll(&rom, 3, 0, 0), None);
}

#[test]
fn row_scroll_uses_unscrolled_raster_and_wraps() {
    let mut v = Video::new(Profile::Sfzch);
    v.control.a[2] = 0x9040;
    v.control.a[4] = 0x9100;
    v.control.a[9] = 32;
    v.control.a[16] = 1008;
    v.control.a[17] = 5;
    v.control.b[0x26 / 2] = 4;
    assert!(v.gfx.set16(0x1_0000, 976)); // x = 64 + 976 = 16 modulo 1024
    assert!(v.gfx.set16(0x4000 + 4 * (16 + 3) + 2, 2));
    assert_eq!(v.scroll(&[0; 128], 2, 64, 16), Some((1056, false)));
    v.control.a[17] = 4;
    assert_eq!(v.scroll(&[0; 128], 2, 64, 16), Some((1024, false)));
}

fn object(v: &mut Video, n: usize, fields: [u16; 4]) {
    for (i, value) in fields.into_iter().enumerate() {
        assert!(v.gfx.set16(n * 8 + i * 2, value));
    }
}

#[test]
fn object_buffer_terminator_low_nibble_wrap_and_screen_flip() {
    let mut v = Video::new(Profile::Sfzch);
    let mut rom = vec![0; 0x40 * 128];
    rom[0x2f * 128] = 0x80;
    rom[0x20 * 128 + 1] = 0x80;
    rom[0x3f * 128 + 2] = 0x80;
    object(&mut v, 0, [64, 16, 0x2f, 0x1100]);
    object(&mut v, 1, [0, 0, 0, 0xff1f]);
    object(&mut v, 2, [64, 16, 0, 3]);
    assert_eq!(v.compose(&rom, 64, 16), 0xbff);
    v.latch();
    assert_eq!(v.compose(&rom, 64, 16), 1);
    assert_eq!(v.compose(&rom, 80, 16), 2);
    assert_eq!(v.compose(&rom, 64, 32), 4);
    v.control.a[17] = 0x8000;
    assert_eq!(v.compose(&rom, 447, 239), 1);
    assert_eq!(v.compose(&rom, 446, 239), 0);
    assert_eq!(v.compose(&rom, 447, 238), 0);
    assert_eq!(v.compose(&rom, 431, 239), 2);
    v.control.a[17] = 0;
    object(&mut v, 0, [64, 16, 0x2f, 0x1160]);
    assert_eq!(v.compose(&rom, 64, 16), 1);
    v.latch();
    assert_eq!(v.compose(&rom, 95, 47), 1);
    assert_eq!(v.compose(&rom, 79, 47), 2);
    v.control.a[17] = 0x8000;
    assert_eq!(v.compose(&rom, 416, 208), 1);
    object(&mut v, 0, [0, 0, 0, 0xff00]);
    v.latch();
    assert_eq!(v.compose(&rom, 416, 208), 0xbff);
    v.control.a[17] = 0;
    assert!(v.gfx.fill(0, 0x800, 0));
    object(&mut v, 255, [64, 16, 0x2f, 0]);
    v.latch();
    assert_eq!(v.compose(&rom, 64, 16), 1);
    rom[..4].fill(0xff);
    rom[0x2f * 128..0x2f * 128 + 4].fill(0xff);
    v.invalidate();
    assert_eq!(v.compose(&rom, 64, 16), 0xbff);
}

const PRIORITY_PROFILES: [Profile; 7] = [
    Profile::Ffight,
    Profile::Sf2,
    Profile::Sf2ee,
    Profile::Sf2ue,
    Profile::Sf2ce,
    Profile::Rainbow,
    Profile::Sfzch,
];

#[test]
fn first_opaque_object_wins_across_flipped_groups() {
    let mut rom = vec![0; 0x40 * 128];
    // Two holes at the start of cell 2f, one at the end of cell 1.
    rom[0x2f * 128..0x2f * 128 + 4].fill(0xc0);
    rom[252..256].fill(1);
    for profile in PRIORITY_PROFILES {
        let mut v = Video::new(profile);
        object(&mut v, 0, [64, 16, 0x2f, 0x1161]); // 2 × 2, both axes flipped
        object(&mut v, 1, [80, 32, 1, 2]);
        object(&mut v, 2, [64, 16, 0, 0x1103]);
        object(&mut v, 3, [64, 16, 0, 0x1104]);
        object(&mut v, 4, [0, 0, 0, 0xff00]);
        v.latch();
        for (x, y) in [(64, 16), (95, 16), (64, 47), (93, 47)] {
            assert_eq!(v.compose(&rom, x, y), 16, "{profile:?} at {x},{y}");
        }
        assert_eq!(v.compose(&rom, 94, 47), 32);
        assert_eq!(v.compose(&rom, 95, 47), 48);
        v.control.a[17] = 0x8000;
        assert_eq!(v.compose(&rom, 418, 208), 16);
        assert_eq!(v.compose(&rom, 417, 208), 32);
        assert_eq!(v.compose(&rom, 416, 208), 48);
    }
}

#[test]
fn scroll_masks_select_individual_pens_on_each_board() {
    let regular = [0x28, 0x2a, 0x2c, 0x2e];
    let early = crate::Layout::B01.ports();
    assert_eq!((early.layer, early.priority), (0x26, Some(regular)));
    assert_eq!((early.palette, early.enables), (0x30, [2, 4, 8]));

    for profile in PRIORITY_PROFILES {
        let mut v = Video::new(profile);
        let mut rom = vec![0; profile.lengths()[1]];
        let (control, masks, enables) = match profile {
            Profile::Ffight => (0x2e, [0x26, 0x30, 0x28, 0x32], [2, 4, 8]),
            Profile::Sf2 => (0x26, regular, [8, 16, 32]),
            Profile::Sf2ee | Profile::Sf2ue => (0x1c, [0x1a, 0x18, 0x16, 0x14], [16, 8, 2]),
            _ => (0x26, regular, [2, 4, 8]),
        };
        let codes = if profile == Profile::Ffight {
            [0x4400, 0x3000, 0x0980]
        } else {
            [0x4000, 0x2800, 0x0400]
        };
        assert_eq!((v.ports.layer, v.ports.priority), (control, Some(masks)));
        assert_eq!(v.ports.enables, enables);
        v.control.a[17] = 12;
        object(&mut v, 0, [64, 32, 0, 3]);
        object(&mut v, 1, [0, 0, 0, 0xff00]);
        v.latch();

        // Rotate the maps behind OBJ. Enable just its immediate neighbour.
        for (i, (source, order)) in [
            (Source::Scroll1, 0x0780_u16),
            (Source::Scroll2, 0x09c0),
            (Source::Scroll3, 0x0e40),
        ]
        .into_iter()
        .enumerate()
        {
            let size = 8 << i;
            let entry = tile_index(64 / size, 32 / size, size) * 4;
            assert!(v.gfx.set16(entry, codes[i]));
            let start = v.pal.address(source, codes[i]).unwrap();
            // Pens 5, 2 and 15 at three adjacent dots in palette 9.
            rom[start..start + 4].copy_from_slice(&[0xa0, 0x60, 0xa0, 0x20]);
            let page = (i + 1) * 512 + 9 * 16;
            v.control.b[control / 2] = order | enables[i];
            for (group, port) in masks.into_iter().enumerate() {
                let attr = u16::try_from(group << 7).unwrap() | 9;
                assert!(v.gfx.set16(entry + 2, attr));
                v.control.b[port / 2] = 1 << 5;
                assert_eq!(v.compose(&rom, 64, 32), page + 5);
                assert_eq!(v.compose(&rom, 65, 32), 48);
                assert_eq!(v.compose(&rom, 66, 32), 48);
                v.control.b[port / 2] = 0x8004;
                assert_eq!(v.compose(&rom, 64, 32), 48);
                assert_eq!(v.compose(&rom, 65, 32), page + 2);
                assert_eq!(v.compose(&rom, 66, 32), 0xbff);
                v.control.b[port / 2] = 0;
            }
        }
    }
}

#[test]
fn only_the_slot_immediately_behind_obj_can_mask_it() {
    let mut v = Video::new(Profile::Ffight);
    object(&mut v, 0, [64, 32, 0, 1]);
    object(&mut v, 1, [0, 0, 0, 0xff00]);
    v.latch();
    let rom = vec![0; Profile::Ffight.lengths()[1]];
    assert!(v.gfx.set16(tile_index(8, 4, 8) * 4, 0x4400));
    v.control.a[17] = 4;
    v.control.b[0x26 / 2] = 1;
    v.control.b[0x2e / 2] = 0x3242; // Scroll 1, disabled Scroll 2, OBJ, disabled Scroll 3
    assert_eq!(v.compose(&rom, 64, 32), 16);
    v.control.b[0x2e / 2] = 0x3842; // Scroll 1, OBJ, Scroll 2, Scroll 3
    assert_eq!(v.compose(&rom, 64, 32), 512);
    v.control.b[0x26 / 2] = 0;
    assert_eq!(v.compose(&rom, 64, 32), 16);
    v.control.b[0x2e / 2] = 0x3902; // OBJ, Scroll 1, Scroll 2, Scroll 3
    assert_eq!(v.compose(&rom, 64, 32), 512);

    // Scroll 2 code zero has no socket. Its pen 15 can expose Scroll 1.
    v.control.b[0x2e / 2] = 0x3246;
    assert_eq!(v.compose(&rom, 64, 32), 16);
    v.control.b[0x26 / 2] = 0x8000;
    assert_eq!(v.compose(&rom, 64, 32), 512);
}

#[test]
fn all_orders_and_each_priority_group() {
    let mut v = Video::new(Profile::Sfzch);
    v.control.a[0] = 0x9100;
    v.control.a[17] = 12;
    assert!(v.gfx.set16(0x1_0000, 64));
    assert!(v.gfx.set16(0x1_0002, 16));
    assert!(v.gfx.set16(0x1_000e, 0xff00));
    v.latch();
    let rom = [0; 512];
    let mut orders = 0;
    for order in 0_u16..=255 {
        let names = [0, 2, 4, 6].map(|shift| (order >> shift) & 3_u16);
        if !(0..4).all(|n| names.contains(&n)) {
            continue;
        }
        orders += 1;
        v.control.b[0x26 / 2] = (order << 6) | 0b1110;
        assert_eq!(v.compose(&rom, 64, 16), usize::from(names[3]) * 512);
    }
    assert_eq!(orders, 24);
    for group in 0..4 {
        let entry = tile_index(8, 2, 8) * 4;
        assert!(v.gfx.set16(entry + 2, u16::try_from(group << 7).unwrap()));
        v.control.b[0x26 / 2] = 0x3842;
        v.control.b[0x28 / 2 + group] = 1;
        assert_eq!(v.compose(&rom, 64, 16), 512);
        v.control.b[0x28 / 2 + group] = 0;
        assert_eq!(v.compose(&rom, 64, 16), 0);
    }
    v.control.b[0x26 / 2] = 0x3842;
    v.invalidate();
    assert_eq!(v.compose(&[0xff; 512], 64, 16), 0xbff);
}

#[test]
fn all_pal_window_ends_holes_and_bank_selection() {
    let full = (0, 0xffff);
    let cases = [
        (
            Pal::S224B,
            [
                (0, 0x21ff),
                (0x4400, 0x4bff),
                (0x3000, 0x3fff),
                (0x980, 0xbff),
            ],
        ),
        (
            Pal::Stf29,
            [
                (0, 0x8fff),
                (0x4000, 0x4fff),
                (0x2800, 0x3fff),
                (0x400, 0x7ff),
            ],
        ),
        (
            Pal::S9263B,
            [
                (0, 0x8fff),
                (0x4000, 0x4fff),
                (0x2800, 0x3fff),
                (0x400, 0x7ff),
            ],
        ),
        (
            Pal::Cc63B,
            [(0, 0x7fff), (0x8000, 0xffff), (0, 0x7fff), (0x1000, 0x1fff)],
        ),
        (
            Pal::Kr63B,
            [(0, 0x67ff), (0x8000, 0x9fff), (0, 0x67ff), (0x1a00, 0x1fff)],
        ),
        (Pal::Sfz63B, [full, full, full, (0, 0x3fff)]),
        (Pal::Tk263B, [(0, 0x7fff), full, (0, 0x7fff), (0, 0x1fff)]),
        (Pal::Lw621, [(0, 0x3fff), full, full, (0, 0x3fff)]),
        (
            Pal::St24M1,
            [(0, 0x27ff), (0x7000, 0x7fff), (0x2000, 0x3fff), (0, 0xfff)],
        ),
    ];
    for (pal, windows) in cases {
        for (source, (first, last)) in [
            Source::Obj,
            Source::Scroll1,
            Source::Scroll2,
            Source::Scroll3,
        ]
        .into_iter()
        .zip(windows)
        {
            assert!(pal.address(source, first).is_some());
            assert!(pal.address(source, last).is_some());
            if first != 0 {
                assert_eq!(pal.address(source, first - 1), None);
            }
            if last
                < if source == Source::Scroll3 {
                    0x3fff
                } else {
                    0xffff
                }
            {
                assert_eq!(pal.address(source, last + 1), None);
            }
        }
    }
    assert_eq!(Pal::Stf29.address(Source::Scroll1, 0x4000), Some(0x50_0000));
    assert_eq!(Pal::Stf29.address(Source::Obj, 0x4000), Some(0x20_0000));
    assert_eq!(Pal::Lw621.address(Source::Scroll2, 0x4001), Some(0x20_0080));
    assert_eq!(
        Pal::Sfz63B.address(Source::Scroll3, 0xffff),
        Some(0x7f_fe00)
    );
}

#[test]
fn cps1_m_series_fixed_reverse_objects_and_scroll_origins() {
    let mut rom = vec![0; 0x60_0000];
    for profile in [Profile::Sf2M, Profile::Sf2M4] {
        let mut v = Video::new(profile);
        if profile == Profile::Sf2M4 {
            assert_eq!(v.ports.layer, 0x14);
            assert_eq!(v.ports.palette, 0x0a);
            assert_eq!(v.ports.priority, Some([0x12, 0x10, 0x0e, 0x0c]));
            assert_eq!(v.ports.enables, [14; 3]);
        } else {
            assert_eq!(v.ports.layer, 0x26);
        }
        v.control.a[0] = 0x9000;
        object(&mut v, 0, [0, 0, 0, 0xff00]);
        let page = 0x1_0000 / 8;
        object(&mut v, page, [64, 16, 0, 1]);
        object(&mut v, page + 1, [64, 16, 1, 2]);
        object(&mut v, page + 2, [0, 0, 0, 0xff00]);
        v.latch();
        assert_eq!(v.compose(&rom, 64, 16), 32);
        v.control.a[17] = 12;
        v.control.b[v.ports.layer / 2] = 14;
        for (layer, source, code, origin) in [
            (1, Source::Scroll1, 0x4000, 12),
            (2, Source::Scroll2, 0x2800, 14),
            (3, Source::Scroll3, 0x400, 16),
        ] {
            assert!(v.gfx.set16(0, code));
            let address = v.pal.address(source, code).unwrap();
            rom[address] = 0x80;
            assert_eq!(
                v.scroll(&rom, layer, origin, 0),
                Some((layer * 512 + 1, false))
            );
            assert_eq!(
                v.scroll(&rom, layer, origin + 1, 0),
                Some((layer * 512, false))
            );
        }
    }
}

#[test]
fn cps1_reverse_obj_order_respects_transparency_terminator_and_screen_flip() {
    let mut rom = vec![0; 256];
    rom[128..132].fill(0x40); // Pen 15 at the second pixel of cell 1.
    for (profile, first) in [
        (Profile::Sf2ce, 16),
        (Profile::Rainbow, 16),
        (Profile::Sf2M, 32),
        (Profile::Sf2M4, 32),
    ] {
        let mut v = Video::new(profile);
        v.control.a[0] = 0x9100;
        let page = 0x1_0000 / 8;
        object(&mut v, page, [64, 16, 0, 1]);
        object(&mut v, page + 1, [64, 16, 1, 2]);
        object(&mut v, page + 2, [0, 0, 0, 0xff1f]);
        object(&mut v, page + 255, [64, 16, 0, 3]);
        v.latch();
        assert_eq!(v.compose(&rom, 64, 16), first, "{profile:?}");
        assert_eq!(v.compose(&rom, 65, 16), 16);
        v.control.a[17] = 0x8000;
        assert_eq!(v.compose(&rom, 447, 239), first);
        assert_eq!(v.compose(&rom, 446, 239), 16);

        // A full list includes slot 255. An empty list draws no stale data.
        object(&mut v, page + 2, [0; 4]);
        v.latch();
        assert_eq!(v.compose(&rom, 447, 239), if first == 32 { 48 } else { 16 });
        object(&mut v, page, [0, 0, 0, 0xff00]);
        v.latch();
        assert_eq!(v.compose(&rom, 447, 239), 0xbff);
    }
}
