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
