// SPDX-License-Identifier: MPL-2.0
//! Interpret one physical DMA byte under the registers at its commit slot.
//! High confidence for agreement with the current Mode 5 address generators.
//! The prohibited plane sizes, wide scroll bank and plane B bank coupling
//! inherit the model's single-source confidence. Actual display use is unknown.
//!
//! 1. R1 selects Mode 5 and wide VRAM. Wide reads duplicate one physical
//!    byte across a logical word. Narrow reads ignore table base bit 16.
//! 2. R2/R4 select A/B. R16 masks row bits, so some sizes leave holes.
//!    R12 selects the window stride and masks low R3/R5 base bits in H40.
//!    The sprite footprint describes the table, independent of cache contents.
//! 3. R11 masks line bits within the R13 scroll table. Interlace mode 2
//!    doubles pattern size. R6 and R14 select wide pattern banks.
//!
//! References: `crates/top-vdp/src/ports.rs:1322-1346`,
//! `crates/top-vdp/src/ports/render.rs:465-536,598-654,691-696,785-793,859-864,1028-1035`,
//! `crates/top-vdp/src/ports/render/tests.rs:499-545,745-790`.

use top_core::VdpSpace;
use top_host_api::MdVdpAsset as Asset;

pub(super) fn classify(space: VdpSpace, offset: u32, registers: &[u8; 24]) -> Asset {
    match space {
        VdpSpace::Cram => Asset::Palette { entry: offset / 2 },
        VdpSpace::Vsram => Asset::VerticalScroll { word: offset / 2 },
        VdpSpace::Vram if registers[1] & 4 != 0 => vram(offset, registers),
        VdpSpace::Vram => Asset::Unclassified,
    }
}

// Inverse of Ports::remap on even addresses. Both lanes read the same byte.
fn wide_word(offset: u32) -> u32 {
    (((offset & 1) ^ 1) << 1) | ((offset & 2) << 9) | (offset & 0x3fc) | ((offset & 0xfc00) << 1)
}

fn plane_mask(size: u8, wide: bool) -> Option<u32> {
    let legal = matches!(size, 0 | 1 | 3 | 0x10 | 0x11 | 0x30);
    if !legal && (wide || size & !0x33 != 0) {
        return None;
    }
    let columns = size & 3;
    let stride = [32, 64, 32, 128][usize::from(columns)];
    let rows = if columns == 2 {
        0
    } else {
        u32::from(size >> 4) * 32 + 31
    };
    Some(((rows * stride) | (stride - 1)) & 4095)
}

fn vram(offset: u32, r: &[u8; 24]) -> Asset {
    let wide = r[1] & 0x80 != 0;
    let h40 = r[12] & 1 != 0;
    let address = if wide { wide_word(offset) } else { offset };
    let delta = |base: u32| address.wrapping_sub(if wide { base } else { base & 0xffff });
    let mask = plane_mask(r[16], wide);
    let name = |base| {
        let index = delta(base) / 2;
        mask.filter(|&bits| index & !bits == 0).map(|_| index)
    };
    let window = delta(u32::from(r[3] & if h40 { 0x7c } else { 0x7e }) << 10) / 2;
    let sprite = delta(u32::from(r[5] & if h40 { 0xfe } else { 0xff }) << 9) / 8;
    let scroll = delta(u32::from(r[13] & 127) << 10) / 2;
    let lines = [0_u32, 7, 248, 255][usize::from(r[11] & 3)];
    let tile_bytes = if r[12] & 6 == 6 { 64 } else { 32 };
    let upper = address & 0x1_0000 != 0;
    let pattern_bank =
        !wide || [r[14] & 1 != 0, r[14] & 0x11 == 0x11, r[6] & 32 != 0].contains(&upper);
    Asset::Vram {
        plane_a: name(u32::from(r[2] & 0x78) << 10),
        plane_b: name(u32::from(r[4] & 15) << 13),
        window: (window < if h40 { 2048 } else { 1024 }).then_some(window),
        sprite: (sprite < if h40 { 80 } else { 64 }).then_some(sprite),
        hscroll_word: ((scroll / 2) & !lines == 0).then_some(scroll),
        tile: pattern_bank.then_some((address & 0xffff) / tile_bytes),
        tile_bytes,
        wide,
        h40,
        planes_known: mask.is_some(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn mode5() -> [u8; 24] {
        let mut r = [0; 24];
        r[1] = 4;
        r
    }

    #[test]
    fn width_masks_window_and_sprite_bases_and_caps_their_footprints() {
        let mut r = mode5();
        r[3] = 0x7f;
        r[5] = 0xff;
        for (width, window_base, sat_base, count) in
            [(0x80, 0xf800, 0xfe00, 64), (0x01, 0xf000, 0xfc00, 80)]
        {
            r[12] = width;
            for offset in [
                window_base - 1,
                window_base,
                0xffff,
                sat_base - 1,
                sat_base,
                sat_base + count * 8 - 1,
            ] {
                let Asset::Vram { window, sprite, .. } = vram(offset, &r) else {
                    unreachable!()
                };
                assert_eq!(window, offset.checked_sub(window_base).map(|d| d / 2));
                assert_eq!(
                    sprite,
                    offset
                        .checked_sub(sat_base)
                        .map(|d| d / 8)
                        .filter(|&i| i < count)
                );
            }
        }
        assert!(matches!(vram(0xfe80, &r), Asset::Vram { sprite: None, .. }));
    }

    #[test]
    fn scroll_modes_select_pairs_of_words_including_sparse_cell_rows() {
        let mut r = mode5();
        r[13] = 0x7f;
        for (mode, mask) in [(0, 0), (1, 7), (2, 248), (3, 255)] {
            r[11] = mode;
            for word in 0..512 {
                let Asset::Vram { hscroll_word, .. } = vram(0xfc01 + 2 * word, &r) else {
                    unreachable!()
                };
                assert_eq!(
                    hscroll_word,
                    ((word / 2) & mask == word / 2).then_some(word)
                );
            }
        }
    }

    // Single-source prohibited R16 layouts, including the missing row bit.
    #[test]
    fn sparse_plane_sizes_do_not_claim_the_holes_or_exceed_eight_kib() {
        let mut r = mode5();
        r[16] = 0x20;
        for (row, selected) in [(31, true), (32, false), (64, true), (96, false)] {
            let Asset::Vram {
                plane_a, plane_b, ..
            } = vram(row * 64, &r)
            else {
                unreachable!()
            };
            assert_eq!(plane_a, selected.then_some(row * 32));
            assert_eq!(plane_b, plane_a);
        }
        assert_eq!(plane_mask(0x33, false), Some(4095));
        assert_eq!(plane_mask(0x32, false), Some(31));
        assert_eq!(plane_mask(0x33, true), None);
        r[16] = 0x80;
        assert!(matches!(
            vram(0, &r),
            Asset::Vram {
                planes_known: false,
                plane_a: None,
                ..
            }
        ));
        assert_eq!(classify(VdpSpace::Vram, 0, &[0; 24]), Asset::Unclassified);
    }

    // Wide R13 and R14 bank selection follows the single-source model.
    #[test]
    fn wide_banks_use_physical_pins_and_require_an_addressable_pattern() {
        let mut r = mode5();
        r[1] |= 0x80;
        r[2] = 0x40;
        r[13] = 0x40;
        assert!(matches!(
            vram(0x8001, &r),
            Asset::Vram {
                plane_a: Some(0),
                plane_b: None,
                hscroll_word: Some(0),
                tile: None,
                wide: true,
                ..
            }
        ));
        r[14] = 0x11;
        r[6] = 32;
        assert!(matches!(
            vram(0x8000, &r),
            Asset::Vram {
                plane_a: Some(1),
                hscroll_word: Some(1),
                tile: Some(0),
                ..
            }
        ));
        assert!(matches!(
            vram(1, &r),
            Asset::Vram {
                plane_b: Some(0),
                tile: None,
                ..
            }
        ));
        r[14] = 1;
        assert!(matches!(
            vram(3, &r),
            Asset::Vram {
                plane_b: Some(512),
                tile: Some(32),
                ..
            }
        ));
    }
}
