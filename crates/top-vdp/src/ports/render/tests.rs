// SPDX-License-Identifier: MPL-2.0
#![cfg(test)]

extern crate std;

use super::*;
use crate::{Config, Level4Ack, PalInterlace};
use std::{vec, vec::Vec};

fn device() -> Ports {
    let mut p = Ports::new(
        Config {
            region: Region::Ntsc,
            level4_ack: Level4Ack::Horizontal,
            pal_interlace: PalInterlace::Fixed313,
        },
        42,
    );
    p.write_control(0x8144);
    p.write_control(0x8c81);
    p.picture.scroll = [0; 2];
    p
}

#[test]
fn shadow_highlight_and_priority_truth_table() {
    for ap in [0u8, 64] {
        for bp in [0u8, 64] {
            for sp in [0u8, 64] {
                for a in [0, 2] {
                    for b in [0, 3] {
                        for sprite in 0..64 {
                            let plane = [(ap, a), (bp, b)]
                                .into_iter()
                                .filter(|&(_, c)| c != 0)
                                .max_by_key(|&(pri, c)| (pri, c == 2));
                            let underlying = plane.map_or(4, |(_, c)| c);
                            let visible = sprite & 15 != 0 && plane.is_none_or(|(p, _)| p <= sp);
                            let shade = u32::from(ap | bp == 0);
                            let expected = if visible {
                                match sprite {
                                    63 => (underlying, 1),
                                    62 => (underlying, if shade == 1 { 0 } else { 2 }),
                                    14 | 30 | 46 => (sprite, 0),
                                    _ => (sprite, if sp != 0 { 0 } else { shade }),
                                }
                            } else {
                                (underlying, shade)
                            };
                            assert_eq!(mix(a | ap, b | bp, sprite | sp, 4, true), expected);
                            assert_eq!(
                                mix(a | ap, b | bp, sprite | sp, 4, false),
                                (if visible { sprite } else { underlying }, 0)
                            );
                        }
                    }
                }
            }
        }
    }
}

#[test]
fn scroll_mode_is_sampled_at_h_and_display_off_retains_it() {
    let mut p = device();
    for (mode, line) in [(0, 0), (1, 5), (2, 40), (3, 45)] {
        p.raster.state.v = 45;
        p.write_control(0x8b00 | mode);
        p.write_control(0x8d20);
        let addr = 0x8000 + 4 * line;
        assert!(p.vram.set16(addr, 0x21fd)); // port-swapped storage, low ten bits = 0x121
        assert!(p.vram.set16(addr + 2, 0x43fe));
        p.render_slot(0, &mut (), |_| None).unwrap();
        assert_eq!(p.picture.scroll, [0x121, 0x243]);
        p.write_control(0x8104);
        p.write_control(0x8d00);
        p.render_slot(0, &mut (), |_| None).unwrap();
        assert_eq!(p.picture.scroll, [0x121, 0x243]);
        p.write_control(0x8144);
    }
}

#[test]
fn names_latch_attributes_and_scroll_at_the_name_slot() {
    let mut p = device();
    p.write_control(0x8220);
    p.write_control(0x8b04);
    assert!(p.vsram.set16(0, 6));
    assert!(p.vsram.set16(4, 12));
    assert!(p.vram.set16(0x8000, 0x0198)); // tile 1, high priority, both flips
    assert!(p.vram.set16(0x8044, 0x0200));
    p.render_slot(13, &mut (), |_| None).unwrap();
    assert_eq!(p.picture.cells[0][0].row, 6);
    p.write_control(0x8200);
    assert!(p.vram.set16(0x8000, 0));
    assert!(p.vram.set(32 + 4 + 2, 0xa3)); // flipped row 1; physical low byte of second word
    p.render_slot(15, &mut (), |_| None).unwrap();
    assert_eq!(&p.picture.planes[0][..2], &[0x43, 0x4a]);
    p.write_control(0x8220);
    p.render_slot(21, &mut (), |_| None).unwrap();
    assert_eq!(
        (p.picture.cells[0][0].attr, p.picture.cells[0][0].row),
        (2, 4)
    );
    p.render_slot(5, &mut (), |_| None).unwrap();
    assert_eq!(p.picture.cells[0][0].row, 6);
    p.write_control(0x8c00);
    p.render_slot(5, &mut (), |_| None).unwrap();
    assert_eq!(p.picture.cells[0][0].row, 0);
    p.write_control(0x9181);
    p.raster.state.h = 0x107;
    p.tick_pixel();
    p.render_slot(21, &mut (), |_| None).unwrap();
    assert!(p.picture.cells[0][0].window);
    assert_eq!(p.picture.cells[0][0].row, 0);
}

#[test]
fn sprite_walk_sees_only_entries_after_the_hole_and_caps_the_count() {
    let mut p = device();
    for i in 0u8..80 {
        let addr = u32::from(i) * 8;
        p.store_byte(addr, 220);
        p.store_byte(addr + 1, 0);
        p.store_byte(addr + 2, (i + 1) % 80);
        p.store_byte(addr + 3, 0);
    }
    for s in 175..198 {
        p.render_slot(s, &mut (), |_| None).unwrap();
    }
    assert_eq!(p.picture.scanned, 34);
    for i in 0..80 {
        p.store_byte(i * 8, 130);
    }
    for s in (198..210).chain(0..13) {
        p.render_slot(s, &mut (), |_| None).unwrap();
    }
    assert_eq!(p.picture.scanned, 80);
    assert_eq!(p.picture.count, 20);
    assert_eq!(
        p.picture.selected,
        core::array::from_fn(|i| 34 + i.to_le_bytes()[0])
    );
    assert_eq!(p.read_status(0, false) & 0x40, 0x40);
    assert_eq!(p.read_status(0, false) & 0x40, 0);
}

#[test]
fn sprite_mask_earliest_winner_and_padding_carry() {
    let mut p = device();
    p.picture.attr_count = 4;
    for (i, x) in [128, 128, 0, 144].into_iter().enumerate() {
        p.picture.sprites[i] = Sprite {
            x,
            attr: u16::from(i.to_le_bytes()[0]) + 1,
            ..UNUSED
        };
        let addr = (i + 1) * 32;
        assert!(p.vram.fill(addr, 4, (i.to_le_bytes()[0] + 1) * 17));
    }
    for s in 175..179 {
        p.render_slot(s, &mut (), |_| None).unwrap();
    }
    assert_eq!(&p.picture.pixels[..8], &[1; 8]);
    assert_eq!(p.picture.pixels[16], 0);
    assert_eq!(p.read_status(0, false) & 32, 32);
    assert_eq!(p.read_status(0, false) & 32, 0);
    p.picture.sprites[0].x = 0;
    p.render_slot(175, &mut (), |_| None).unwrap();
    assert!(p.picture.masked);
    p.render_slot(175, &mut (), |_| None).unwrap();
    assert!(!p.picture.masked);
}

#[test]
fn actual_fifo_pop_drives_one_or_two_pixels_then_blanking_wins() {
    for (slot, n, visible) in [
        (14, 1, false),
        (22, 1, true),
        (30, 2, true),
        (198, 2, false),
    ] {
        let mut p = device();
        assert!(p.cram.fill(0, 128, 0));
        p.write_control(0xc002);
        p.write_control(0);
        assert!(p.write_data(0xeca));
        if n == 2 {
            assert!(p.write_data(0x222));
        }
        p.service_slot(Access::NameB);
        p.service_slot(Access::PatternB);
        while p.raster.h40_slot() != Some(slot) {
            p.tick_pixel();
        }
        p.render_slot(slot, &mut (), |_| None).unwrap();
        for _ in 0..2 {
            assert_ne!(p.render_pixel().0, 0xeca);
        }
        for _ in 0..n {
            assert_eq!(p.render_pixel().0, if visible { 0xeca } else { 1 << 18 });
        }
        assert_ne!(p.render_pixel().0, 0xeca);
    }
}

#[test]
fn sprite_fetch_budget_and_missed_slots_in_both_widths() {
    for (w, mode, tail, count) in [(Width::H40, 0x81, 175, 40), (Width::H32, 0, 143, 32)] {
        let mut p = device();
        p.write_control(0x8c00 | mode);
        p.picture.attr_count = 20;
        p.picture.sprites.fill(Sprite {
            width: 4,
            x: 128,
            ..UNUSED
        });
        for slot in (tail..w.slot_count()).chain(0..=10) {
            p.service_render_slot(slot, &mut (), |_| None).unwrap();
        }
        assert_eq!(p.picture.sprite, count / 4);
        assert_eq!(p.picture.column, 0);
        assert_eq!(p.read_status(0, false) & 64, 0);
        p.write_control(0x8104);
        p.render_slot(tail, &mut (), |_| None).unwrap();
        p.write_control(0x8144);
        for slot in (tail + 1..w.slot_count()).chain(0..=10) {
            p.render_slot(slot, &mut (), |_| None).unwrap();
        }
        assert_eq!(p.picture.sprite, count / 4 - 1);
        assert_eq!(p.picture.column, 3);
        p.picture.count = 4;
        p.render_slot(13, &mut (), |_| None).unwrap();
        p.render_slot(18, &mut (), |_| None).unwrap();
        p.write_control(0x8104);
        p.render_slot(26, &mut (), |_| None).unwrap();
        p.write_control(0x8144);
        p.render_slot(34, &mut (), |_| None).unwrap();
        assert_eq!(p.picture.attr_count, 1);
    }
}

#[test]
fn h32_keeps_high_sat_cache_rows_but_aliases_attribute_fetch() {
    let mut p = device();
    p.store_byte(0, 130);
    p.store_byte(1, 0);
    p.store_byte(2, 65);
    p.store_byte(3, 0);
    for (offset, byte) in [130, 0, 0, 0].into_iter().enumerate() {
        p.store_byte(65 * 8 + u32::try_from(offset).unwrap(), byte);
    }
    p.write_control(0x8c00);
    p.store_byte(65 * 8, 222);
    p.store_byte(8 + 4, 3);
    p.store_byte(8 + 5, 0);
    p.store_byte(8 + 6, 128);
    p.store_byte(8 + 7, 0);
    for slot in (143..171).chain(0..27) {
        p.render_slot(slot, &mut (), |_| None).unwrap();
    }
    assert_eq!(&p.picture.selected[..2], &[0, 65]);
    let s = p.picture.sprites[1];
    assert_eq!((s.index, s.attr, s.x), (65, 3, 128));
}

#[test]
fn changed_y_after_selection_wraps_within_32_rows_and_flips_by_size() {
    struct Rows {
        pattern: u32,
        row: u8,
    }
    impl LayerSink for Rows {
        const ENABLED: bool = true;
        fn fetch(&mut self, f: Fetch, _: &[u8]) {
            self.pattern = f.pattern;
            self.row = f.row;
        }
    }
    for (size, order) in [
        (0, [0, 1, 2, 3]),
        (1, [1, 0, 3, 2]),
        (2, [2, 1, 0, 3]),
        (3, [3, 2, 1, 0]),
    ] {
        let mut p = device();
        p.picture.count = 1;
        p.picture.selected[0] = 0;
        p.store_byte(1, 0);
        p.store_byte(3, size);
        p.store_byte(4, 1);
        p.store_byte(5, 0x10);
        p.store_byte(6, 128);
        p.store_byte(7, 0);
        for (i, expected) in order.into_iter().enumerate() {
            // Scan retained index 0, then software rewrites its cached Y.
            p.store_byte(0, 129 - 33 - i.to_le_bytes()[0] * 8);
            p.render_slot(13, &mut (), |_| None).unwrap();
            p.render_slot(18, &mut (), |_| None).unwrap();
            let mut rows = Rows { pattern: 0, row: 0 };
            p.render_slot(175, &mut rows, |_| None).unwrap();
            assert_eq!(rows.pattern, 32 * (1 + expected));
            assert_eq!(rows.row, 1);
        }
    }
}

#[test]
fn border_open_keeps_243_ntsc_picture_lines_and_closes_on_boundary_write() {
    let mut p = device();
    p.write_control(0x814c);
    while p.raster.state.v != 225 {
        p.tick_pixel();
    }
    p.write_control(0x8144);
    let mut active = 225;
    while p.raster.state.v != 0 {
        let v = p.raster.state.v;
        active += u16::from(p.raster.picture_active(v));
        while p.raster.state.v == v {
            p.tick_pixel();
        }
    }
    assert_eq!(active, 243);
    p.write_control(0x814c);
    while p.raster.state.v != 224 {
        p.tick_pixel();
    }
    p.write_control(0x8144);
    assert!(!p.raster.picture_active(224));
    p.write_control(0x814c);
    while p.raster.state.v != 225 {
        p.tick_pixel();
    }
    p.write_control(0x8144);
    assert!(!p.raster.picture_active(225));
}

#[test]
fn cache_compare_includes_a16_and_base_moves_do_not_reload() {
    let mut p = device();
    p.write_control(0x8581); // A16, H40 ignores A9
    let old = p.picture.sat;
    p.store_byte(0, 88);
    assert_eq!(p.picture.sat, old);
    p.store_byte(0x10000, 99);
    p.write_control(0x8502);
    assert_eq!(p.picture.sat[0][0], 99);
    p.store_byte(0x400, 44);
    assert_eq!(p.picture.sat[0][0], 44);
}

/// Die analysis by static netlist trace, not simulated and not run on a
/// console (U-0109): the cache takes the port word and ignores address bit 0,
/// while 64 KiB VRAM swaps the bytes of an odd-address word.
#[test]
fn sprite_cache_takes_the_unswapped_port_word() {
    for wide in [false, true] {
        for half in [0u16, 2] {
            for odd in [0u16, 1] {
                let mut p = device();
                p.write_control(if wide { 0x81c4 } else { 0x8144 });
                p.raster.state.code = 1;
                let address = p.sat_base() + u32::from(half + odd);
                p.raster.state.address = address;
                assert!(p.write_data(0x1234));
                p.pop_byte_or_word();
                if !wide {
                    assert_eq!(p.count, 1);
                    p.pop_byte_or_word();
                }
                assert_eq!(p.count, 0);
                // Stored lanes are low byte first, in the cache and in VRAM.
                let i = usize::from(half);
                assert_eq!(p.picture.sat[0][i..i + 2], [0x34, 0x12]);
                if wide {
                    assert_eq!(p.vram.bytes()[Ports::remap(address)], 0x34);
                } else {
                    let stored = if odd == 1 { [0x12, 0x34] } else { [0x34, 0x12] };
                    assert_eq!(p.vram.bytes()[i..i + 2], stored);
                }
                assert!(!p.picture.uncertain_sat);
            }
        }
    }
}

/// The fill rule is `unknown` (U-0109): the cache follows the VRAM byte.
#[test]
fn fill_updates_the_sprite_cache_per_byte() {
    for address in [0u8, 1] {
        let mut p = device();
        p.picture.sat[0] = [0; 4];
        p.raster.state.reg[23] = 0x80;
        p.raster.state.address = u32::from(address);
        p.fifo[3].code = 1;
        p.fifo[3].data = 0x1234;
        p.dma.phase = super::super::DmaPhase::Fill;
        p.internal_dma_slot();
        let mut expected = [0; 4];
        expected[usize::from(address ^ 1)] = 0x12;
        assert_eq!(p.picture.sat[0], expected);
        assert_eq!(p.vram.bytes()[usize::from(address ^ 1)], 0x12);
    }
}

/// A state saved while HACK-0006 was active carries its marker. It loads and
/// raises nothing.
#[test]
fn restored_retired_sat_marker_raises_no_hypothesis() {
    use top_state::Stateful;

    let mut p = device();
    let mut saved = p.scalars();
    saved.picture.uncertain_sat = true;
    Ports::validate(&saved, p.config()).unwrap();
    p.load_scalars(&saved);
    let dot = p.step_video(VideoHacks::STRICT, &mut (), |_| None).unwrap();
    assert_eq!(dot.hack, VideoHacks::STRICT);
    assert!(p.scalars().picture.uncertain_sat);
}

#[test]
fn debug_layer_force_preserves_slot_ownership_and_freezes_sprite_storage() {
    let mut p = device();
    p.raster.state.h = 26;
    p.picture.planes[0][0] = 3;
    p.picture.planes[1][0] = 1;
    assert!(p.cram.set16(2, 0xe00));
    assert!(p.cram.set16(6, 0xe));
    p.write_debug(0x180).unwrap(); // force B in addition to A: 3 & 1
    assert_eq!(p.render_pixel().0, 0xe00);
    p.raster.state.h = 26;
    p.write_debug(0x140).unwrap(); // A only
    assert_eq!(p.render_pixel().0, 0xe);
    p.write_debug(0x7040).unwrap();
    p.picture.attr_count = 4;
    p.picture.count = 3;
    p.picture.scanned = 12;
    p.picture.pixels[0] = 4;
    for slot in [13, 18, 181] {
        p.service_render_slot(slot, &mut (), |_| None).unwrap();
    }
    assert_eq!(
        (p.picture.attr_count, p.picture.count, p.picture.scanned),
        (4, 3, 12)
    );
    p.raster.state.h = 32;
    p.render_pixel();
    assert_eq!(p.picture.pixels[0], 4);
    assert_eq!(p.raster.line(), Line::Active);
    p.write_debug(8).unwrap();
    assert!(p.fixed_hypothesis().used(HackId::DebugUnresolved));
}

#[test]
fn simultaneous_hypotheses_can_be_disabled_independently_and_retried() {
    let mut p = device();
    p.picture.transition = true;
    p.write_debug(0x180).unwrap();
    let both = VideoHacks::STRICT
        .with(HackId::DisplayTransition, true)
        .with(HackId::DebugForcing, true);
    let before = p.scalars();
    for id in [HackId::DisplayTransition, HackId::DebugForcing] {
        let selected = VideoHacks::default().with(id, false);
        assert_eq!(
            p.step_video(selected, &mut (), |_| None),
            Err(RenderError::DisabledHacks(
                VideoHacks::STRICT.with(id, true)
            ))
        );
    }
    assert_eq!(
        p.step_video(VideoHacks::STRICT, &mut (), |_| None),
        Err(RenderError::DisabledHacks(both))
    );
    assert_eq!(p.scalars(), before);
    assert_eq!(p.step_video(both, &mut (), |_| None).unwrap().hack, both);
}

#[test]
fn display_transition_is_observed_in_border_but_not_dac_vblank() {
    for (line, visible) in [(231, true), (232, false), (500, false), (501, true)] {
        let mut p = device();
        p.picture.line = line;
        p.picture.running = true;
        p.raster.state.h = 30;
        p.write_control(0x8104);
        let dot = p
            .step_video(VideoHacks::default(), &mut (), |_| None)
            .unwrap();
        assert_eq!(dot.hack.used(HackId::DisplayTransition), visible);
    }
}

/// crates/top-vdp/src/lib.rs § R10. The prohibited cases and 8 KiB truncation are single-source.
#[test]
fn name_fetch_plane_size_vectors() {
    // At every even VRAM address store that byte address as the name word.
    let mut p = device();
    for addr in (0..=u16::MAX).step_by(2) {
        assert!(p.vram.set16(usize::from(addr), addr.swap_bytes()));
    }
    for h40 in [false, true] {
        for interlace in [false, true] {
            p.write_control(0x8c00 | if h40 { 0x81 } else { 0 } | if interlace { 6 } else { 0 });
            for plane in 0..2 {
                let mut check = |r10: u8, base: u16, x: i16, y: u16, expected| {
                    p.write_control(0x9000 | u16::from(r10));
                    p.write_control(0x8200 | base >> 10);
                    p.write_control(0x8400 | base >> 13);
                    // Group 1 begins at x=0. Coarse scroll chooses an even cell,
                    // and the adjacent fetch supplies the odd cell of the pair.
                    p.picture.scroll[plane] =
                        u16::from_ne_bytes((-(x & !1) * 8).to_ne_bytes()) & 1023;
                    p.picture.line = y * 8 + 1;
                    p.raster.state.odd = true;
                    assert!(p.vsram.set16(plane * 2, 0));
                    p.names(plane, 1, p.plane_size.unwrap(), &mut ());
                    let cell = p.picture.cells[plane][usize::from(x & 1 != 0)];
                    assert_eq!(cell.attr, expected, "R10={r10:02x} plane={plane} ({x},{y})");
                    assert_eq!(cell.row, if interlace { 3 } else { 1 });
                };
                for (reg, stride, rows, at35) in [
                    (0x00, 32, 31, 0xc0c6),
                    (0x01, 64, 31, 0xc1c6),
                    (0x02, 32, 0, 0xc006),
                    (0x03, 128, 31, 0xc346),
                    (0x10, 32, 63, 0xc8c6),
                    (0x11, 64, 63, 0xd1c6),
                    (0x12, 32, 0, 0xc006),
                    (0x13, 128, 31, 0xc346),
                    (0x20, 32, 95, 0xc0c6),
                    (0x21, 64, 31, 0xc1c6),
                    (0x22, 32, 0, 0xc006),
                    (0x23, 128, 31, 0xc346),
                    (0x30, 32, 127, 0xc8c6),
                    (0x31, 64, 63, 0xd1c6),
                    (0x32, 32, 0, 0xc006),
                    (0x33, 128, 31, 0xc346),
                ] {
                    let x = i16::try_from(stride - 1).unwrap();
                    check(reg, 0xc000, 0, 0, 0xc000);
                    check(reg, 0xc000, x, 0, 0xc000 + 2 * (stride - 1));
                    check(reg, 0xc000, x + 1, 0, 0xc000);
                    check(
                        reg,
                        0xc000,
                        x,
                        rows,
                        0xc000 + 2 * (rows * stride + stride - 1),
                    );
                    check(reg, 0xc000, 35, 35, at35);
                }
                for (y, expected) in [
                    (31, 0xc7c0),
                    (32, 0xc000),
                    (63, 0xc7c0),
                    (64, 0xd000),
                    (96, 0xd000),
                    (128, 0xc000),
                ] {
                    check(0x20, 0xc000, 0, y, expected);
                }
                check(0x21, 0xc000, 0, 64, 0xc000);
                for reg in [0x13, 0x23, 0x33] {
                    check(reg, 0xc000, 127, 31, 0xdffe);
                    check(reg, 0xc000, 0, 32, 0xc000);
                }
                check(0x31, 0xe000, 63, 63, 0xfffe);
                check(0x31, 0xe000, 0, 64, 0xe000);
                check(0x22, 0xc000, -1, 127, 0xc03e);
                check(0x30, 0, 31, 127, 0x1ffe);
                check(0x30, 0, 32, 128, 0);
            }
        }
    }
}

#[test]
fn debug_register_zero_vectors() {
    let mut p = device();
    p.picture.planes[0][0] = 0x2a;
    p.picture.planes[1][0] = 0x13;
    p.picture.shift[0] = 0x35 | 64;
    p.write_control(0x8707);
    for (word, index) in [
        (0, 0x35),
        (0x0400, 0x35),
        (0x0800, 0x35),
        (0x0c00, 0x35),
        (0x0040, 7),
        (0x0080, 0x35),
        (0x0100, 0x20),
        (0x0180, 0x11),
        (0x00c0, 0x35),
        (0x0140, 0x2a),
        (0x01c0, 0x13),
        (0x1000, 0x35),
        (0x2000, 0x35),
        (0x4000, 0x35),
        (0x0200, 0x35),
        (0x0600, 0x35),
        (0x0a00, 0x35),
        (0x0e00, 0x35),
        (1, 0x35),
        (2, 0x35),
        (4, 0x35),
        (8, 0x35),
        (0x10, 0x35),
        (0x20, 0x35),
        (0x8000, 0x35),
        (0x8040, 7),
    ] {
        p.write_debug(word).unwrap();
        assert_eq!(p.debug_word(), word);
        assert_eq!(p.colour_index(0, true).0, index, "word={word:04x}");
        let required = p.fixed_hypothesis();
        assert_eq!(required.used(HackId::DebugForcing), word & 0x1c0 != 0);
        assert_eq!(required.used(HackId::DebugUnresolved), word & 0x803f != 0);
        let before = p.scalars();
        if required.bits() != 0 {
            assert_eq!(
                p.step_video(VideoHacks::STRICT, &mut (), |_| None),
                Err(RenderError::DisabledHacks(required))
            );
            assert_eq!(p.scalars(), before);
        }
    }
}

/// Consensus of the cores and the netlist (ports.rs § Debug register, "Forced
/// layer over the backdrop"): the backdrop takes no part in the AND.
#[test]
fn debug_forced_layer_replaces_the_backdrop() {
    let mut p = device();
    p.write_control(0x8707);
    // Transparent pixels still carry their palette lines.
    p.picture.planes[0][0] = 0x20;
    p.picture.planes[1][0] = 0x10;
    p.picture.shift[0] = 0x30;
    for (word, index) in [
        (0, 7),
        (0x0080, 0x30),
        (0x0100, 0x20),
        (0x0180, 0x10),
        (0x0040, 7),
        (0x0140, 0x20),
    ] {
        p.write_debug(word).unwrap();
        assert_eq!(p.colour_index(0, true), (index, 0), "word={word:04x}");
        // The left and right borders have no winner.
        assert_eq!(p.colour_index(0, false), (index, 0), "word={word:04x}");
    }

    // The hidden column shows the forced layer even under an opaque plane.
    p.write_control(0x8020);
    for x in [0, 8] {
        p.picture.planes[0][x] = 0x2a;
        p.picture.planes[1][x] = 0x13;
    }
    p.write_debug(0x0180).unwrap();
    assert_eq!(p.colour_index(0, true).0, 0x13);
    assert_eq!(p.colour_index(8, true).0, 0x2a & 0x13);

    // An operator sprite over the backdrop keeps its gain.
    p.write_control(0x8000);
    p.write_control(0x8c89);
    p.picture.planes[0][0] = 0x20;
    p.picture.planes[1][0] = 0x10;
    p.write_debug(0x0100).unwrap();
    for (sprite, gain) in [(63, 1), (62, 0)] {
        p.picture.shift[0] = sprite;
        assert_eq!(p.colour_index(0, true), (0x20, gain));
    }
    // Over an opaque plane the winner is ANDed.
    p.picture.planes[1][0] = 0x31;
    p.write_debug(0x0080).unwrap();
    assert_eq!(p.colour_index(0, true).0, 0x31 & 0x3e);

    // Display off keeps the plain backdrop (U-0003).
    p.write_control(0x8104);
    assert_eq!(p.colour_index(0, false).0, 7);
}

/// Register-0 sprite freezes stop their respective producer. The next
/// stage still consumes the old sprite index, attributes, or pixel row.
#[test]
fn debug_freezes_preserve_entries_for_the_consumer() {
    let mut p = device();
    p.picture.selected[0] = 3;
    p.picture.count = 1;
    p.picture.scanned = 1;
    p.picture.link = 5;
    p.picture.sat[5] = [130, 0, 0, 0];
    p.picture.sprites[0] = Sprite {
        index: 7,
        x: 128,
        ..UNUSED
    };
    p.picture.attr_count = 1;
    p.write_debug(0x4000).unwrap();
    p.service_render_slot(181, &mut (), |_| None).unwrap();
    p.service_render_slot(13, &mut (), |_| None).unwrap();
    p.service_render_slot(18, &mut (), |_| None).unwrap();
    assert_eq!(p.picture.sprites[0].index, 3);

    p.picture.sprites[0] = Sprite {
        index: 7,
        x: 128,
        ..UNUSED
    };
    p.write_debug(0x1000).unwrap();
    p.service_render_slot(13, &mut (), |_| None).unwrap();
    p.service_render_slot(18, &mut (), |_| None).unwrap();
    assert_eq!(p.picture.sprites[0].index, 7);
    assert_eq!(p.picture.attr_count, 1);
    p.picture.sprite = 0;
    p.picture.masked = false;
    p.picture.pixels[..8].fill(0);
    for addr in 0..4 {
        assert!(p.vram.set(addr, 0x55));
    }
    p.sprite_row(0, &mut ());
    assert_eq!(&p.picture.pixels[..8], &[5; 8]);

    p.write_debug(0x2000).unwrap();
    p.picture.sprite = 0;
    p.picture.pixels[..8].fill(9);
    p.sprite_row(0, &mut ());
    p.shift_sprites(0, 320);
    p.shift_sprites(6, 320);
    assert_eq!(p.picture.shift, [9; 8]);
    assert_eq!(&p.picture.pixels[..8], &[9; 8]);
    p.write_debug(0).unwrap();
    p.shift_sprites(6, 320);
    assert_eq!(&p.picture.pixels[..8], &[0; 8]);
}

/// Model 1, crates/top-vdp/src/lib.rs §128 KiB mode. Scroll register A16 and the plane B
/// bank coupling are single-source. Place distinct bytes at the physical
/// pins for each bank and both word lanes, independent of the remap helper.
#[test]
fn wide_fetches_decode_table_and_pattern_banks() {
    struct Tile(u32, [u8; 4]);
    impl LayerSink for Tile {
        const ENABLED: bool = true;
        fn fetch(&mut self, f: Fetch, bytes: &[u8]) {
            self.0 = f.pattern;
            self.1.copy_from_slice(&bytes[..4]);
        }
    }
    let mut p = device();
    p.write_control(0x81c4);
    p.write_control(0x8d40);
    for (offset, byte) in [(0x8001, 0x12), (0x8000, 0x34), (1, 0x56), (0, 0x78)] {
        assert!(p.vram.set(offset, byte));
    }
    p.render_slot(0, &mut (), |_| None).unwrap();
    assert_eq!(p.picture.scroll, [0x212, 0x34]);
    p.picture.scroll = [0; 2];
    assert!(p.vsram.set16(0, 0));
    assert!(p.vsram.set16(2, 0));
    p.raster.state.reg[2] = 0x40;
    p.raster.state.reg[4] = 8;
    for plane in 0..2 {
        p.names(plane, 1, (32, 31), &mut ());
        assert_eq!(p.picture.cells[plane][0].attr, 0x1212);
    }
    p.picture.window[0] = 0x80;
    p.raster.state.reg[3] = 0x40;
    p.names(0, 1, (32, 31), &mut ());
    assert!(p.picture.cells[0][0].window);
    assert_eq!(p.picture.cells[0][0].attr, 0x1212);

    for (reg, plane, upper) in [(1, 0, true), (0x10, 1, false), (0x11, 1, true)] {
        p.raster.state.reg[14] = reg;
        p.picture.cells[plane][0] = EMPTY;
        let mut tile = Tile(0, [0; 4]);
        p.plane_row(plane, 1, &mut tile);
        let (base, bytes, pixels) = if upper {
            (0x1_0000, [0x12, 0x12, 0x34, 0x34], [1, 2, 1, 2, 3, 4, 3, 4])
        } else {
            (0, [0x56, 0x56, 0x78, 0x78], [5, 6, 5, 6, 7, 8, 7, 8])
        };
        assert_eq!((tile.0, tile.1), (base, bytes));
        assert_eq!(p.picture.planes[plane][..8], pixels);
    }
}

#[test]
fn partial_column_only_uses_the_vertical_window_test() {
    let mut p = device();
    for horizontal in [5, 0x80] {
        for (vertical, window) in [(0, false), (1, true), (0x80, true)] {
            p.picture.window = [horizontal, vertical];
            p.names(0, 0, (32, 31), &mut ());
            assert_eq!(p.picture.cells[0][0].window, window);
        }
    }
}

/// A composition that accepts spans and records only observable interrupt
/// points, the first source attempt and the actual codes / hypothesis union.
#[derive(Default)]
struct SpanProbe {
    pixels: [u32; 8],
    len: usize,
    bits: u32,
    edge: Option<u64>,
    source: Option<u64>,
}

impl DotSink for SpanProbe {
    const SPANS: bool = true;
    fn ticked(&mut self, r: &crate::Raster, at: u64) {
        if r.z80_vint_edge() || r.z80_vint_end() {
            self.edge = Some(at);
        }
    }
    fn source(&mut self, _: u32, at: u64) -> Option<u16> {
        self.source.get_or_insert(at);
        None
    }
    fn dot(&mut self, _: u64, dot: &VideoDot) {
        self.pixels[self.len] = dot.code.0;
        self.len += 1;
        self.bits |= dot.hack.bits();
    }
    fn span(
        &mut self,
        _: u64,
        _: u16,
        _: u16,
        hack: VideoHacks,
        count: usize,
        codes: &[PixelCode],
    ) {
        assert_eq!(count, codes.len());
        self.bits |= hack.bits();
        for code in codes {
            self.pixels[self.len] = code.0;
            self.len += 1;
        }
    }
}

#[test]
fn span_fifo_drain_has_its_own_first_cut() {
    // H40 external slot 22 at H=21. End immediately before, on and
    // after that slot. An odd SAT drain raises no hypothesis.
    for dots in 2..=4 {
        let mut p = device();
        p.raster.state.h = 18;
        p.raster.state.address = p.sat_base() + 1;
        p.raster.state.code = 1;
        assert!(p.write_data(0xface));
        p.fifo[0].delay = 0;
        let mut sink = SpanProbe::default();
        p.sample_dots(VideoHacks::DEFAULT, 24, 24 * (1 + dots), &mut sink)
            .unwrap();
        assert_eq!(p.fifo[0].second_byte, dots >= 3, "FIFO drain at H=21");
        assert_eq!(sink.bits, 0);
    }
}

#[test]
fn blank_span_first_code_and_interrupt_edges() {
    let mut p = device();
    p.raster.state.h = 2;
    assert!(p.cram.set16(0, 0xeee));
    let mut sink = SpanProbe::default();
    p.sample_dots(VideoHacks::DEFAULT, 24, 72, &mut sink)
        .unwrap();
    assert_eq!(sink.pixels[0], 1 << 18, "first blank dot");
    for (before, v) in [(0, 224), (0x149, 223)] {
        let mut p = device();
        p.raster.state.h = before;
        p.raster.state.v = v;
        let mut sink = SpanProbe::default();
        p.sample_dots(VideoHacks::DEFAULT, 24, 96, &mut sink)
            .unwrap();
        assert_eq!(sink.edge, Some(24), "Z80 INT at H={}", before + 1);
    }
}

#[test]
fn bus_dma_frontier_stops_at_first_source_timestamp() {
    for queued in [0, 4] {
        let mut p = device();
        p.raster.state.h = 17;
        p.raster.state.code = 3;
        for _ in 0..queued {
            assert!(p.write_data(0xeee));
        }
        p.fifo[0].delay = 0;
        p.dma.phase = super::super::DmaPhase::Bus;
        // Space permits a source at H=19. Full needs the H=21 drain.
        let distance = if queued == 0 { 2 } else { 4 };
        let (dots, clocks) = p.quiet_interrupt_distance().unwrap();
        let frontier = 24 + 3 * clocks * (dots - 1);
        let mut sink = SpanProbe::default();
        p.sample_dots(VideoHacks::DEFAULT, 24, frontier, &mut sink)
            .unwrap();
        assert_eq!(
            sink.source, None,
            "source before scheduled change at {frontier}"
        );
        p.sample_dots(VideoHacks::DEFAULT, frontier, frontier + 1, &mut sink)
            .unwrap();
        assert_eq!(sink.source, Some(24 * distance));
    }
}

/// Records each code at its own start, from spans or single dots. Every bus
/// DMA source word is available at once.
struct Codes<const SPANS: bool, const MUX: bool = false>([(u64, u32); 32], usize);

impl<const SPANS: bool, const MUX: bool> DotSink for Codes<SPANS, MUX> {
    const SPANS: bool = SPANS;
    fn wants_md_transparency(&self) -> bool {
        MUX
    }
    fn ticked(&mut self, _: &crate::Raster, _: u64) {}
    fn source(&mut self, _: u32, _: u64) -> Option<u16> {
        Some(0x0e00)
    }
    fn dot(&mut self, at: u64, dot: &VideoDot) {
        self.0[self.1] = (at, dot.code.0);
        self.1 += 1;
    }
    fn span(&mut self, at: u64, _: u16, period: u16, _: VideoHacks, _: usize, codes: &[PixelCode]) {
        for (i, code) in codes.iter().enumerate() {
            self.0[self.1] = (at + i as u64 * u64::from(period), code.0);
            self.1 += 1;
        }
    }
}

#[test]
fn mux_spans_mark_only_resolved_palette_colours() {
    let setup = || {
        let mut p = device();
        p.write_control(0x8020); // First eight pixels show backdrop entry 0.
        p.write_control(0x8700);
        p.raster.state.h = 8;
        p.raster.state.code = 3;
        p.raster.state.address = 0;
        assert!(p.write_data(0xe00));
        p
    };
    let mut scalar = setup();
    let mut expected = Codes::<false>([(0, 0); 32], 0);
    for at in (24..24 * 33).step_by(24) {
        scalar.tick_pixel();
        let plan = scalar.dot_plan().unwrap();
        let mut dot = scalar
            .dot(&plan, VideoHacks::DEFAULT, &mut (), |_| None)
            .unwrap();
        if scalar.palette_attribution(dot.code).0 & 0x20f == 0x200 {
            dot.code.0 |= PixelCode::MD_TRANSPARENT;
        }
        expected.dot(at, &dot);
    }

    let mut spans = setup();
    let mut got = Codes::<true, true>([(0, 0); 32], 0);
    spans
        .sample_dots(VideoHacks::DEFAULT, 24, 24 * 33, &mut got)
        .unwrap();
    assert!(
        expected
            .0
            .iter()
            .any(|&(_, code)| code & PixelCode::MD_TRANSPARENT != 0)
    );
    assert!(expected.0.iter().any(|&(_, code)| code == 0xe00));
    assert_eq!(got.1, expected.1);
    assert_eq!(got.0, expected.0);
    assert_eq!(spans.scalars(), scalar.scalars());
}

/// A border run may be filled with one backdrop colour only while nothing
/// can drain into CRAM. Under bus DMA a source word can enqueue at the first
/// slot and reach the backdrop entry inside the same run.
#[test]
fn bus_dma_to_the_backdrop_inside_a_border_span() {
    let run = |spans: bool| {
        let mut p = device();
        p.write_control(0x8700); // backdrop: CRAM entry 0
        p.write_control(0x8f00); // no auto-increment
        p.write_control(0x9310); // length 16
        p.write_control(0x9400);
        // A bottom-border line of NTSC V28: border from H=13, not blank.
        p.raster.state.v = 226;
        p.picture.line = 226;
        p.refresh_line();
        p.raster.state.h = 12;
        p.raster.state.code = 3; // CRAM write
        p.raster.state.address = 0;
        p.dma.phase = super::super::DmaPhase::Bus;
        assert!(!p.line_active && !p.vblank_range().contains(&226));
        let codes = if spans {
            let mut sink = Codes::<true>([(0, 0); 32], 0);
            p.sample_dots(VideoHacks::DEFAULT, 24, 24 * 33, &mut sink)
                .unwrap();
            sink.0
        } else {
            let mut sink = Codes::<false>([(0, 0); 32], 0);
            p.sample_dots(VideoHacks::DEFAULT, 24, 24 * 33, &mut sink)
                .unwrap();
            sink.0
        };
        (codes, p.scalars())
    };
    let (scalar, state) = run(false);
    assert!(
        scalar.windows(2).any(|w| w[0].1 != w[1].1),
        "the drain changes a border dot: {scalar:x?}"
    );
    assert_eq!(run(true), (scalar, state));
}

/// A single-dot oracle deliberately cannot enter either tile helper. Compare
/// all scalars too: the held sprite tail and window latch can affect later lines.
fn compare_run(fast: &mut Ports, exact: &mut Ports, at: u64, dots: usize) -> u64 {
    let mut time = at;
    let mut want = Codes::<false>([(0, 0); 32], 0);
    for _ in 0..dots {
        exact.tick_pixel();
        let plan = exact.sample_plan.clone().unwrap();
        let dot = exact
            .dot(&plan, VideoHacks::DEFAULT, &mut (), |_| Some(0xe00))
            .unwrap();
        want.dot(time, &dot);
        time += u64::from(dot.period);
    }
    let mut got = Codes::<true>([(0, 0); 32], 0);
    fast.sample_dots(VideoHacks::DEFAULT, at, time, &mut got)
        .unwrap();
    assert_eq!(got.1, want.1);
    assert_eq!(got.0, want.0, "pixels at {at}");
    assert_eq!(fast.scalars(), exact.scalars(), "state after {at}");
    time
}

fn check_palette_drain(dma: bool) {
    let setup = || {
        let mut p = device();
        p.write_control(0x8020); // First eight pixels show backdrop entry 0.
        p.write_control(0x8700);
        p.write_control(0x9301);
        p.write_control(0x9400);
        p.raster.state.h = 8;
        p.raster.state.code = 3;
        p.raster.state.address = 0;
        if dma {
            p.dma.phase = super::super::DmaPhase::Bus;
        } else {
            assert!(p.write_data(0xe00));
        }
        p
    };
    let (mut fast, mut exact) = (setup(), setup());
    let next = compare_run(&mut fast, &mut exact, 24, 17); // through H=25
    assert_eq!(fast.cram.bytes()[..2], 0xe00_u16.to_be_bytes());
    compare_run(&mut fast, &mut exact, next, 8);
    assert_eq!(fast.palette[0], 0xe00);
}

#[test]
fn midline_modes_window_tail_and_overflow_match_each_cut() {
    for width in [0x00, 0x01, 0x81] {
        let setup = || {
            let mut p = device();
            p.raster.state.h = 25;
            p.picture.planes[0].fill(0x41);
            p.picture.planes[1].fill(0x43);
            for row in p.picture.pixels[..32].chunks_exact_mut(8) {
                row.copy_from_slice(&[62, 63, 14, 30, 46, 2, 0, 65]);
            }
            p
        };
        let (mut fast, mut exact) = (setup(), setup());
        let mut at = 24;
        for reg in [0x8c00 | width, 0x8c08 | width, 0x870e, 0x8104, 0x8144] {
            fast.write_control(reg);
            exact.write_control(reg);
            at = compare_run(&mut fast, &mut exact, at, 8);
        }
        let latch = if width == 0 { 0x108 } else { 0x148 };
        for p in [&mut fast, &mut exact] {
            p.raster.state.h = latch - 4;
            p.write_control(0x9194);
            p.write_control(0x9203);
            // More than the selected-sprite capacity on the target line.
            for (i, entry) in p.picture.sat.iter_mut().enumerate() {
                *entry = [130, 0, u8::try_from(i + 1).unwrap(), 0];
            }
        }
        for dots in [7, 17, 32, 32, 21] {
            at = compare_run(&mut fast, &mut exact, at, dots);
        }
        assert_eq!(fast.picture.window, [0x94, 3]);
        assert_ne!(fast.picture.flags & 0x40, 0);
    }
}

#[test]
fn packed_priority_matches_each_scalar_lane() {
    for a in 0u8..128 {
        for b in 0u8..128 {
            for s in (0u8..128).step_by(8) {
                let sprites = core::array::from_fn(|i| s + u8::try_from(i).unwrap());
                let indices = mix_group([[a; 8], [b; 8]], sprites, 7);
                assert_eq!(indices, sprites.map(|sprite| mix(a, b, sprite, 7, false).0));
            }
        }
    }
}

#[test]
fn cut_edge_lanes_match_scalar_pixels_and_state() {
    use top_state::Stateful;
    let setup = |mode: u16, blank_left: u16, group: u16| {
        let mut p = device();
        p.write_control(0x8c00 | mode);
        p.write_control(0x8000 | blank_left);
        p.write_control(0x872d);
        for i in 0u16..64 {
            let colour = ((i & 7) << 1) | ((i >> 3) << 5);
            assert!(p.cram.set16(usize::from(i * 2), colour));
        }
        p.refresh_palette();
        for (i, pixel) in p.picture.planes[0].iter_mut().enumerate() {
            *pixel = [0, 0x41, 5, 0x48, 0, 0, 0x35, 0][i % 8];
            if *pixel != 0 && i & 8 != 0 {
                *pixel ^= 0x10;
            }
        }
        for (i, pixel) in p.picture.planes[1].iter_mut().enumerate() {
            *pixel = [0, 2, 0x49, 0, 3, 0, 0, 0][i % 8];
        }
        p.picture.shift = [0x43, 62, 0, 127, 0, 0x45, 0, 0];
        let group = usize::from(group);
        p.picture.pixels[group..group + 8].copy_from_slice(&[0x4a, 127, 62, 0, 0, 46, 0x43, 0]);
        p
    };
    #[cfg(feature = "span-coverage")]
    let _ = crate::span_coverage::take();
    for mode in [0x00, 0x01, 0x81, 0x89] {
        for blank in [0, 32] {
            for group in [0, 8, 24, 56, 64] {
                let (mut fast, mut exact) = (setup(mode, blank, group), setup(mode, blank, group));
                let initial = fast.scalars();
                for lane in 0u16..8 {
                    for length in 1..=(8 - lane).min(7) {
                        for p in [&mut fast, &mut exact] {
                            p.load_scalars(&initial);
                            p.raster.state.h = PICTURE_START + group + lane - 1;
                        }
                        compare_run(&mut fast, &mut exact, 24, usize::from(length));
                    }
                }
            }
        }
    }
    #[cfg(feature = "span-coverage")]
    {
        let hits = crate::span_coverage::take();
        // 112 lane-dots per group for the 35 proper subranges.
        assert_eq!(hits.edge_dots, 4 * 2 * 5 * 112);
    }
}

/// One group split by a register write at every interior cut, after live
/// name and pattern fetches. The second piece must sample the plane ring,
/// the sprite shift register and the registers again.
#[test]
fn register_write_at_each_cut_inside_a_fetched_group_matches_scalar() {
    let setup = |group: u16, mode: u16| {
        let mut p = device();
        p.write_control(0x8c00 | mode);
        p.write_control(0x8b00);
        p.write_control(0x8700 | 0x2d);
        let mut seed = 0x2545_f491_u32;
        let mut next = move || {
            seed ^= seed << 13;
            seed ^= seed >> 17;
            seed ^= seed << 5;
            seed
        };
        // Names and patterns share the first 128 tiles.
        for i in (0..0x1000).step_by(2) {
            let word = u16::try_from(next() & 0xe07f).unwrap();
            assert!(p.vram.set16(i, word));
        }
        for i in 0u16..64 {
            let colour = u16::try_from(next() & 0xeee).unwrap();
            assert!(p.cram.set16(usize::from(i * 2), colour));
        }
        p.refresh_palette();
        for pixel in &mut p.picture.pixels[..] {
            let v = next().to_le_bytes()[2];
            *pixel = if v & 1 == 0 { 0 } else { v & 0x7f };
        }
        p.raster.state.h = PICTURE_START + group - 1;
        p
    };
    // 0x8C08 toggles shadow/highlight in the current width; 0x8C00 and
    // 0x8C81 force a width change at the cut.
    let writes: [&[u16]; 9] = [
        &[0x8711],
        &[0x8c08],
        &[0x8c00],
        &[0x8c81],
        &[0x8104],
        &[0x8020],
        &[0x9001],
        &[0x8b03, 0x8214, 0x8405],
        &[0x8711, 0x8c08],
    ];
    #[cfg(feature = "span-coverage")]
    let _ = crate::span_coverage::take();
    for mode in [0x00, 0x81] {
        for group in [0, 40] {
            for writes in writes {
                for cut in 1usize..8 {
                    let (mut fast, mut exact) = (setup(group, mode), setup(group, mode));
                    // Load the ring for the group with the preceding fetches.
                    let mut at = compare_run(&mut fast, &mut exact, 24, 8);
                    at = compare_run(&mut fast, &mut exact, at, cut);
                    for &word in writes {
                        let word = if word == 0x8c08 { word | mode } else { word };
                        fast.write_control(word);
                        exact.write_control(word);
                    }
                    at = compare_run(&mut fast, &mut exact, at, 8 - cut);
                    compare_run(&mut fast, &mut exact, at, 8);
                }
            }
        }
    }
    #[cfg(feature = "span-coverage")]
    assert_ne!(crate::span_coverage::take().edge_dots, 0);
}

#[test]
fn cut_edge_cram_write_and_dac_transient_match_scalar() {
    let setup = || {
        let mut p = device();
        p.raster.state.h = PICTURE_START + 7;
        p.write_control(0x872d);
        p
    };
    let (mut fast, mut exact) = (setup(), setup());
    // X=8..10, followed by a CPU write at the cut. The external slot
    // sampling X=11 drains it. Check each cut through the delayed DAC dot.
    #[cfg(feature = "span-coverage")]
    let _ = crate::span_coverage::take();
    let mut at = compare_run(&mut fast, &mut exact, 24, 3);
    #[cfg(feature = "span-coverage")]
    assert_eq!(crate::span_coverage::take().edge_dots, 3);
    for p in [&mut fast, &mut exact] {
        p.raster.state.code = 3;
        p.raster.state.address = 2 * 45;
        assert!(p.write_data(0xe0e));
        p.fifo[0].delay = 0;
    }
    at = compare_run(&mut fast, &mut exact, at, 1);
    #[cfg(feature = "span-coverage")]
    assert_eq!(crate::span_coverage::take().edge_dots, 0);
    for count in [2, 1, 1, 3, 2] {
        at = compare_run(&mut fast, &mut exact, at, count);
    }
    assert_eq!(fast.palette[45], 0xe0e);
}

#[test]
fn cpu_cram_drain_reaches_the_next_group() {
    check_palette_drain(false);
}

#[test]
fn dma_cram_drain_reaches_the_next_group() {
    check_palette_drain(true);
}

#[test]
fn restored_palette_and_live_dac_exclude_stale_group_codes() {
    use top_state::Stateful;
    let setup = || {
        let mut p = device();
        p.write_control(0x8020);
        p.raster.state.h = 25;
        p.blocks_mut(|block| {
            if block.id().key == 2 {
                assert!(block.set16(0, 0xeee));
            }
        });
        p
    };
    let (mut fast, mut exact) = (setup(), setup());
    let at = compare_run(&mut fast, &mut exact, 24, 8);
    for p in [&mut fast, &mut exact] {
        p.raster.state.code = 3;
        assert!(p.write_data(0xe00));
        p.fifo[0].delay = 0;
    }
    let at = compare_run(&mut fast, &mut exact, at, 8);
    for p in [&mut fast, &mut exact] {
        p.picture.dot_delay = 2;
        p.picture.pending_dot = 0x0e0;
        p.picture.pending_pixels = 2;
    }
    compare_run(&mut fast, &mut exact, at, 8);
}

#[test]
fn operator_sprites_and_debug_forcing_in_aligned_groups() {
    let setup = || {
        let mut p = device();
        p.write_control(0x8c89);
        p.raster.state.h = 25;
        p.picture.planes[0].fill(0x41);
        p.picture.planes[1].fill(0x42);
        // High-priority highlight and shadow operators over a bright plane.
        p.picture.pixels[..2].copy_from_slice(&[126, 127]);
        p
    };
    let (mut fast, mut exact) = (setup(), setup());
    let at = compare_run(&mut fast, &mut exact, 24, 8);
    fast.write_debug(0x1c0).unwrap();
    exact.write_debug(0x1c0).unwrap();
    compare_run(&mut fast, &mut exact, at, 8);
}

/// Bus DMA to VRAM never enters a group: the cut can lie beyond the next
/// source beat in a direct caller, and a group only services queued work.
#[test]
fn bus_dma_to_vram_keeps_dot_order_across_an_aligned_group() {
    let setup = || {
        let mut p = device();
        p.write_control(0x8f02);
        p.write_control(0x9310); // length 16
        p.write_control(0x9400);
        p.raster.state.h = 25;
        p.raster.state.code = 1; // VRAM write
        p.raster.state.address = 0x1000;
        p.dma.phase = super::super::DmaPhase::Bus;
        p
    };
    let (mut fast, mut exact) = (setup(), setup());
    compare_run(&mut fast, &mut exact, 24, 32);
    assert_ne!(fast.dma.phase, super::super::DmaPhase::Idle);
}

/// A queued odd SAT write drains at the group's external slot (dot 3). The
/// group must report an active hypothesis up to the cut, as the dot path
/// does, and the drain itself raises none.
#[test]
fn odd_sat_drain_in_the_last_group_matches_the_dot_path() {
    struct Seen(u32);
    impl DotSink for Seen {
        const SPANS: bool = true;
        fn ticked(&mut self, _: &crate::Raster, _: u64) {}
        fn source(&mut self, _: u32, _: u64) -> Option<u16> {
            None
        }
        fn dot(&mut self, _: u64, dot: &VideoDot) {
            self.0 |= dot.hack.bits();
        }
        fn span(&mut self, _: u64, _: u16, _: u16, hack: VideoHacks, _: usize, _: &[PixelCode]) {
            self.0 |= hack.bits();
        }
    }
    let setup = || {
        let mut p = device();
        p.raster.state.code = 1;
        p.raster.state.address = 1; // odd byte of SAT entry 0
        assert!(p.write_data(0x1234));
        p.fifo[0].delay = 0;
        p.raster.state.h = 33; // the next dot starts the group at X = 8
        p.picture.transition = true;
        p
    };
    for dots in 3..=8 {
        let (mut fast, mut exact) = (setup(), setup());
        let (mut want, mut time) = (0, 24);
        for _ in 0..dots {
            exact.tick_pixel();
            let plan = exact.sample_plan.clone().unwrap();
            let dot = exact
                .dot(&plan, VideoHacks::DEFAULT, &mut (), |_| None)
                .unwrap();
            want |= dot.hack.bits();
            time += u64::from(dot.period);
        }
        let mut got = Seen(0);
        fast.sample_dots(VideoHacks::DEFAULT, 24, time, &mut got)
            .unwrap();
        assert_eq!(fast.scalars(), exact.scalars());
        let transition = VideoHacks::STRICT.with(HackId::DisplayTransition, true);
        assert_eq!(want, transition.bits());
        assert_eq!(got.0, want);
    }
}

/// A VRAM read-ahead with an empty FIFO is bus work too: a group must give
/// it the external slot at its dot 3 (H=37 reads the first byte, H=69 the
/// word; slot 38 between them is refresh).
#[test]
fn vram_read_ahead_completes_inside_aligned_groups() {
    let setup = || {
        let mut p = device();
        p.raster.state.h = 25;
        p.write_control(0x0000);
        p.write_control(0x0000); // VRAM read at 0
        assert!(p.prefetch && p.count == 0);
        p
    };
    let (mut fast, mut exact) = (setup(), setup());
    let at = compare_run(&mut fast, &mut exact, 24, 16);
    assert!(exact.prefetch && exact.first_byte.is_some());
    compare_run(&mut fast, &mut exact, at, 32);
    assert!(!exact.prefetch && exact.buffer.is_some());
}

/// A border run fills with the cached backdrop colour, which may sit in the
/// upper two palettes.
#[test]
fn border_fill_reads_a_backdrop_in_palette_three() {
    use top_state::Stateful;
    let setup = || {
        let mut p = device();
        p.write_control(0x873f); // backdrop: CRAM entry 63
        p.blocks_mut(|block| {
            if block.id().key == 2 {
                assert!(block.set16(126, 0x0e0));
                assert!(block.set16(62, 0x00e));
            }
        });
        // A bottom-border line of NTSC V28: border from H=13, not blank.
        p.raster.state.v = 226;
        p.picture.line = 226;
        p.refresh_line();
        p.raster.state.h = 12;
        p
    };
    let (mut fast, mut exact) = (setup(), setup());
    assert!(!fast.line_active && !fast.vblank_range().contains(&226));
    let at = compare_run(&mut fast, &mut exact, 24, 32);
    compare_run(&mut fast, &mut exact, at, 32);
}

/// Debug bit 14 freezes the sprite scan, here in the middle of one. Tail
/// runs cover the scan slots from tail + 6 and must honour the freeze there.
#[test]
fn tail_runs_keep_the_debug_scan_freeze() {
    let setup = || {
        let mut p = device();
        for (i, entry) in p.picture.sat.iter_mut().enumerate() {
            *entry = [130, 0, u8::try_from(i + 1).unwrap(), 0];
        }
        (p.picture.link, p.picture.scanned, p.picture.count) = (0, 0, 0);
        p.write_debug(0x4000).unwrap();
        p.raster.state.h = 0x139;
        p
    };
    let (mut fast, mut exact) = (setup(), setup());
    let at = compare_run(&mut fast, &mut exact, 24, 32);
    compare_run(&mut fast, &mut exact, at, 32);
    assert_eq!(exact.picture.scanned, 0);
}

/// Records every delivered dot, from spans or single dots, with its hypothesis
/// bits. `next` is the start of the following dot and `ticked` the last tick.
#[derive(Default)]
struct Sweep<const SPANS: bool> {
    dots: Vec<(u64, u32, u32)>,
    next: u64,
    ticked: u64,
}

impl<const SPANS: bool> DotSink for Sweep<SPANS> {
    const SPANS: bool = SPANS;
    fn ticked(&mut self, _: &crate::Raster, at: u64) {
        self.ticked = at;
    }
    fn source(&mut self, _: u32, _: u64) -> Option<u16> {
        None
    }
    fn dot(&mut self, at: u64, dot: &VideoDot) {
        self.dots.push((at, dot.code.0, dot.hack.bits()));
        self.next = at + u64::from(dot.period);
    }
    fn span(
        &mut self,
        at: u64,
        _: u16,
        period: u16,
        hack: VideoHacks,
        count: usize,
        codes: &[PixelCode],
    ) {
        assert_eq!(codes.len(), count);
        for (i, code) in codes.iter().enumerate() {
            let t = at + i as u64 * u64::from(period);
            self.dots.push((t, code.0, hack.bits()));
        }
        self.next = at + count as u64 * u64::from(period);
    }
}

#[derive(Clone, Copy)]
enum Step {
    Run(u64),
    Control(u16),
    Debug(u16),
    Data(u16),
}

/// Plays `steps` under `hacks`. Returns the delivered dots and the first
/// error. With `resume`, each `DisabledHacks` stop is recorded, the missing
/// IDs are enabled, and the stopped dot (already ticked, not yet serviced)
/// is sampled before the run continues on the same device.
fn play<const SPANS: bool>(
    steps: &[Step],
    mut hacks: VideoHacks,
    resume: Option<&mut Vec<VideoHacks>>,
) -> (Vec<(u64, u32, u32)>, Option<RenderError>) {
    let mut p = device();
    let mut sink = Sweep::<SPANS> {
        next: 24,
        ..Default::default()
    };
    let mut reports = resume;
    for step in steps {
        match *step {
            Step::Run(clocks) => {
                let until = sink.next + clocks;
                while sink.next < until {
                    match p.sample_dots(hacks, sink.next, until, &mut sink) {
                        Ok(()) => break,
                        Err(RenderError::DisabledHacks(missing)) if reports.is_some() => {
                            reports.as_mut().unwrap().push(missing);
                            hacks = hacks.union(missing);
                            let dot = if p.raster.mode4() {
                                let required = p.native_mode4_hypothesis(hacks).unwrap();
                                p.native_mode4_dot(required, &mut (), |_| None)
                            } else {
                                let plan = p.sample_plan.clone().unwrap();
                                p.dot(&plan, hacks, &mut (), |_| None).unwrap()
                            };
                            sink.dot(sink.ticked, &dot);
                        }
                        Err(e) => return (sink.dots, Some(e)),
                    }
                }
            }
            Step::Control(word) => {
                p.write_control(word);
            }
            Step::Debug(word) => p.write_debug(word).unwrap(),
            Step::Data(word) => assert!(p.write_data(word)),
        }
    }
    (sink.dots, None)
}

const LINE: u64 = 3420;

/// Each scenario raises exactly the listed active hypotheses (crates/top-vdp/src/lib.rs, HACKS.md).
fn hypothesis_scenarios() -> Vec<(&'static str, Vec<Step>, VideoHacks)> {
    use Step::{Control, Data, Debug, Run};
    let transition = vec![Run(2 * LINE + 1500), Control(0x8104), Run(2 * LINE)];
    // VRAM write to $0001: odd byte of SAT entry 0 at the default SAT base.
    // HACK-0006 is retired, so it raises nothing.
    let odd_sat = vec![
        Run(2 * LINE),
        Control(0x4001),
        Control(0x0000),
        Data(0xface),
        Run(2 * LINE),
    ];
    let debug = |word| vec![Run(2 * LINE + 700), Debug(word), Run(2 * LINE)];
    let mode4 = vec![Debug(0), Control(0x8004), Control(0x8140), Run(LINE)];
    let all = [
        transition.clone(),
        odd_sat.clone(),
        debug(0x8040),
        mode4.clone(),
    ]
    .concat();
    let one = |id| VideoHacks::STRICT.with(id, true);
    // A debug write while running also marks a mid-line transition.
    let forced = one(HackId::DebugForcing).with(HackId::DisplayTransition, true);
    vec![
        ("transition", transition, one(HackId::DisplayTransition)),
        ("odd SAT", odd_sat, VideoHacks::STRICT),
        ("debug bit 6", debug(0x0040), forced),
        ("debug bit 7", debug(0x0080), forced),
        ("debug bit 8", debug(0x0100), forced),
        ("native Mode 4", mode4, one(HackId::NativeMode4Timing)),
        ("all", all, VideoHacks::DEFAULT),
    ]
}

const ALL_IDS: [HackId; 11] = [
    HackId::H32Phase,
    HackId::NtscV30,
    HackId::FirstBlankSchedule,
    HackId::DisplayTransition,
    HackId::LineZeroPrefetch,
    HackId::OddSatWrite,
    HackId::H32SpriteMask,
    HackId::WindowSliver,
    HackId::DebugForcing,
    HackId::DebugUnresolved,
    HackId::NativeMode4Timing,
];

fn codes(dots: &[(u64, u32, u32)]) -> Vec<(u64, u32)> {
    dots.iter().map(|d| (d.0, d.1)).collect()
}

/// prior discussion: turning one hypothesis off changes nothing until that
/// hypothesis is needed, then stops naming exactly the missing IDs before the
/// dot is delivered. Turning one on, or a retired one on or off, changes
/// nothing. Span-capable sinks see the same dots and never a disabled ID.
#[test]
fn hypothesis_switch_sweep_changes_only_its_own_firings() {
    for (name, steps, fires) in hypothesis_scenarios() {
        let (want, error) = play::<false>(&steps, VideoHacks::DEFAULT, None);
        assert_eq!(error, None, "{name}");
        let seen = want.iter().fold(0, |acc, d| acc | d.2);
        assert_eq!(seen, fires.bits(), "{name}: scenario raises its hypotheses");
        let (spans, error) = play::<true>(&steps, VideoHacks::DEFAULT, None);
        assert_eq!(error, None, "{name}");
        assert_eq!(codes(&spans), codes(&want), "{name}: spans");

        let mut masks = vec![VideoHacks::STRICT, VideoHacks(0x5ff)];
        for id in ALL_IDS {
            masks.push(VideoHacks::DEFAULT.with(id, false));
            masks.push(VideoHacks::DEFAULT.with(id, true));
            masks.push(VideoHacks::STRICT.with(id, true));
        }
        for mask in masks {
            let (got, error) = play::<false>(&steps, mask, None);
            let first = want.iter().position(|d| d.2 & !mask.bits() != 0);
            match first {
                None => {
                    assert_eq!(error, None, "{name} {mask:?}");
                    assert_eq!(got, want, "{name} {mask:?}");
                }
                Some(i) => {
                    let missing = VideoHacks(want[i].2 & !mask.bits());
                    assert_eq!(
                        error,
                        Some(RenderError::DisabledHacks(missing)),
                        "{name} {mask:?}"
                    );
                    assert_eq!(got, want[..i], "{name} {mask:?}");
                }
            }
            let (spans, span_error) = play::<true>(&steps, mask, None);
            assert_eq!(span_error, error, "{name} {mask:?}: spans");
            assert_eq!(codes(&spans), codes(&got), "{name} {mask:?}: spans");
            assert!(
                spans.iter().all(|d| d.2 & !mask.bits() == 0),
                "{name} {mask:?}: a span used a disabled hypothesis"
            );
        }
    }
}

/// Strict mode with every hypothesis off reports each one the scenario needs,
/// at its first dot. Enabling each reported ID and resuming at the stopped
/// dot reproduces the default output: the stop happened before the dot's
/// slot was serviced.
#[test]
fn strict_resume_reports_every_needed_hypothesis() {
    for (name, steps, fires) in hypothesis_scenarios() {
        let (want, _) = play::<false>(&steps, VideoHacks::DEFAULT, None);
        let mut reports = Vec::new();
        let (got, error) = play::<false>(&steps, VideoHacks::STRICT, Some(&mut reports));
        assert_eq!(error, None, "{name}");
        assert_eq!(got, want, "{name}");
        let mut enabled = VideoHacks::STRICT;
        for (i, dot) in want.iter().enumerate() {
            let missing = dot.2 & !enabled.bits();
            if missing != 0 {
                assert_eq!(
                    reports.first(),
                    Some(&VideoHacks(missing)),
                    "{name} dot {i}"
                );
                reports.remove(0);
                enabled = enabled.union(VideoHacks(missing));
            }
        }
        assert!(reports.is_empty(), "{name}: {reports:?}");
        assert_eq!(enabled, fires, "{name}");
    }
}

/// HACKS.md: strict mode reports before the dot is serviced. At every dot of
/// two lines on the single-dot path (debug forcing), and up to slot 0 on the
/// tile path (display transition), a stop leaves the device exactly as a bare
/// tick does, and nothing is delivered.
#[test]
fn strict_stop_precedes_slot_service_at_every_dot() {
    // Slot 0 is the 397th dot after H=0 and ends the display transition.
    for (id, dots) in [
        (HackId::DebugForcing, 2 * 420),
        (HackId::DisplayTransition, 396),
    ] {
        let (mut p, mut twin) = (device(), device());
        for d in [&mut p, &mut twin] {
            if id == HackId::DebugForcing {
                d.write_debug(0x40).unwrap();
            } else {
                d.picture.transition = true;
            }
        }
        let missing = VideoHacks::STRICT.with(id, true);
        let mut next = 24;
        for _ in 0..dots {
            let mut sink = Sweep::<false>::default();
            assert_eq!(
                p.sample_dots(VideoHacks::STRICT, next, next + LINE, &mut sink),
                Err(RenderError::DisabledHacks(missing))
            );
            assert!(sink.dots.is_empty());
            twin.tick_pixel();
            assert_eq!(p.scalars(), twin.scalars(), "H={}", twin.raster.state.h);
            let plan = p.sample_plan.clone().unwrap();
            let dot = p
                .dot(&plan, VideoHacks::DEFAULT, &mut (), |_| None)
                .unwrap();
            let same = twin
                .dot(&plan, VideoHacks::DEFAULT, &mut (), |_| None)
                .unwrap();
            assert_eq!(dot, same);
            next += u64::from(dot.period);
        }
    }
}

/// HACK-0004 covers the rest of the line only: the dot carrying the line's
/// first slot (slot 0) and the dots after it do not report it. Display enable
/// and each width change (`$0C` both bits, or bit 7 alone) raise it. Bit 7 set
/// with bit 0 clear is the unsettled fast H32 row (crates/top-vdp/src/lib.rs) and stops instead.
#[test]
fn display_transition_ends_at_the_line_slot() {
    for word in [0x8104, 0x8c00, 0x8c01] {
        let mut p = device();
        let plan = p.sample_plan.clone().unwrap();
        let start = (0..512)
            .find(|&h| plan.timing.dots[h].0 == 0)
            .expect("a slot-0 dot");
        p.raster.state.h = u16::try_from(start).unwrap() - 2;
        p.picture.running = true;
        p.write_control(word);
        let mut used = [false; 4];
        for u in &mut used {
            match p.step_video(VideoHacks::DEFAULT, &mut (), |_| None) {
                Ok(dot) => *u = dot.hack.used(HackId::DisplayTransition),
                Err(e) => panic!("{word:04x}: {e:?}"),
            }
        }
        assert_eq!(used, [true, true, false, false], "{word:04x}");
    }
}

#[test]
fn palette_attribution_distinguishes_duplicate_entries_and_tracks_displayed_field() {
    for mode in [0x00, 0x81, 0x06, 0x87] {
        let mut p = device();
        p.write_control(0x8c00 | mode);
        p.write_control(0x8705);
        p.picture.line = 20;
        p.refresh_line();
        for index in [1, 17, 33, 49] {
            p.debug_set_cram(index, 0x444);
        }
        for odd in [false, true] {
            p.raster.state.odd = odd;
            for (lane, index) in [1, 17, 33, 49].into_iter().enumerate() {
                let x = 8 + u16::try_from(lane).unwrap();
                p.raster.state.h = PICTURE_START + x;
                p.picture.planes[0][usize::from(x)] = index;
                p.picture.planes[1][usize::from(x)] = 0;
                p.picture.shift[usize::from(x & 7)] = 0;
                let code = p.pixel::<false>(&p.dot_plan().unwrap());
                assert_eq!(code, PixelCode(0x444));
                assert_eq!(
                    p.palette_attribution(code),
                    PixelCode(512 | u32::from(index))
                );
            }
        }
        p.write_control(0x8020);
        p.raster.state.h = PICTURE_START;
        let code = p.pixel::<false>(&p.dot_plan().unwrap());
        assert_eq!(p.palette_attribution(code), PixelCode(512 | 256 | 5));
    }
}

#[test]
fn palette_attribution_marks_operator_gain_and_backdrop_by_layer_not_colour() {
    let mut p = device();
    p.write_control(0x8c89);
    p.write_control(0x8701);
    p.picture.line = 20;
    p.refresh_line();
    p.raster.state.h = PICTURE_START + 9;
    p.picture.planes[0][9] = 0x41; // Same entry as backdrop, but a plane won.
    p.picture.planes[1][9] = 0;
    for (sprite, gain) in [(0, 0), (127, 1), (126, 2)] {
        p.picture.shift[1] = sprite;
        let code = p.pixel::<false>(&p.dot_plan().unwrap());
        assert_eq!(p.palette_attribution(code), PixelCode(512 | gain << 6 | 1));
    }
    p.picture.planes[0][9] = 0;
    for (sprite, gain) in [(0, 1), (127, 1), (126, 0)] {
        p.picture.shift[1] = sprite;
        let code = p.pixel::<false>(&p.dot_plan().unwrap());
        assert_eq!(
            p.palette_attribution(code),
            PixelCode(512 | 256 | gain << 6 | 1)
        );
    }
    assert_eq!(p.palette_attribution(PixelCode(1 << 18)), PixelCode(0));
}

// crates/top-core/src/mld/video.rs note 5 (single-source, ares). Same palette entry and RGB,
// alternating opaque and transparent lanes, including operator sprites.
#[test]
fn pac_backdrop_follows_the_underlying_winner_in_groups_and_scalar_dots() {
    #[derive(Default)]
    struct Plane<const GROUP: bool>(Vec<bool>, Vec<PixelCode>);
    impl<const GROUP: bool> DotSink for Plane<GROUP> {
        const SPANS: bool = GROUP;
        const BACKDROP: bool = true;
        fn backdrop(&mut self, b: bool) {
            self.0.push(b);
        }
        fn ticked(&mut self, _: &crate::Raster, _: u64) {}
        fn source(&mut self, _: u32, _: u64) -> Option<u16> {
            None
        }
        fn dot(&mut self, _: u64, d: &VideoDot) {
            self.1.push(d.code);
        }
        fn span(&mut self, _: u64, _: u16, _: u16, _: VideoHacks, _: usize, c: &[PixelCode]) {
            self.1.extend_from_slice(c);
        }
    }
    fn capture<const GROUP: bool>(operator: u8, cut: u64) -> Plane<GROUP> {
        let mut p = device();
        p.write_control(0x8701);
        p.write_control(if operator == 0 { 0x8c81 } else { 0x8c89 });
        p.picture.line = 20;
        p.refresh_line();
        p.raster.state.h = PICTURE_START + 7;
        p.picture.planes[0][8..16].copy_from_slice(&[1, 0, 1, 0, 1, 0, 1, 0]);
        p.picture.planes[1][8..16].fill(0);
        p.picture.pixels[8..16].fill(operator);
        p.debug_set_cram(1, 0x444);
        let mut sink = Plane::default();
        p.sample_dots(VideoHacks::DEFAULT, 24, cut, &mut sink)
            .unwrap();
        p.sample_dots(VideoHacks::DEFAULT, cut, 216, &mut sink)
            .unwrap();
        sink
    }
    for op in [0, 126, 127] {
        let expected = capture::<false>(op, 24);
        assert_eq!(
            expected.0,
            [false, true, false, true, false, true, false, true]
        );
        assert!(expected.1.iter().all(|code| code.0 & 0xeee == 0x444));
        for cut in (24..=216).step_by(24) {
            let got = capture::<true>(op, cut);
            assert_eq!(got.0, expected.0);
            assert_eq!(got.1, expected.1);
        }
    }
}

mod raster;
