// SPDX-License-Identifier: MPL-2.0
//! Independent vectors for affine, bitmap, windows, effects and DMA3 capture.

use super::{AgbPpu, BLUE, FRAME, GREEN, MasterCycle, Oam, Palette, Pixels, RED, Size, Vram};
use super::{beat, checkpoint, edge, flat_bg, objects, reg, seed, start_text, step, write};
use top_agb_ppu::ports::{CaptureControl, PortGrant};

const RESET: MasterCycle = MasterCycle(0);

const fn stable(line: u16, cycle: u16) -> MasterCycle {
    MasterCycle(edge(line, cycle).0 + FRAME)
}

fn colors(ppu: &mut AgbPpu, through: MasterCycle) -> Vec<u16> {
    let mut out = Pixels::default();
    ppu.advance_edge(through, &mut out);
    out.0.into_iter().map(|(_, _, _, color)| color).collect()
}

fn mode(mode: u32) -> AgbPpu {
    let mut ppu = AgbPpu::new();
    reg(&mut ppu, RESET, 0, Size::Word, 0x0400 | mode);
    seed(&mut ppu, Palette, 0, RED);
    seed(&mut ppu, Palette, 2, GREEN);
    seed(&mut ppu, Palette, 4, BLUE);
    ppu
}

#[test]
fn mode_one_enables_bg2_affine_but_not_bg3() {
    for expected in [RED, GREEN] {
        let mut ppu = mode(1);
        reg(&mut ppu, RESET, 0, Size::Word, 0x0f01);
        reg(&mut ppu, RESET, 0xc, Size::Word, 0x0800);
        reg(&mut ppu, RESET, 0xe, Size::Word, 0x0900);
        seed(&mut ppu, Vram, 0x4800, 1);
        seed(&mut ppu, Vram, 32, 0x1111);
        if expected == GREEN {
            seed(&mut ppu, Vram, 0x4000, 2);
            seed(&mut ppu, Vram, 128, 0x0101);
        }
        step(&mut ppu, stable(0, 0));
        assert_eq!(colors(&mut ppu, stable(0, 53)), [expected; 2]);
    }

    let mut ppu = mode(1);
    reg(&mut ppu, RESET, 0, Size::Word, 0x0c01);
    let probe = beat(Vram, 0x4000, Size::Word);
    step(&mut ppu, stable(0, 31));
    for (cycle, expected) in [
        (32, PortGrant::Ready),
        (33, PortGrant::Ready),
        (34, PortGrant::Retry),
        (35, PortGrant::Retry),
    ] {
        let at = stable(0, cycle);
        step(&mut ppu, at);
        assert_eq!(ppu.try_port(at, probe), expected);
    }
}

fn affine(wrap: bool) -> AgbPpu {
    let mut ppu = mode(2);
    reg(
        &mut ppu,
        RESET,
        0xc,
        Size::Word,
        0x0800 | if wrap { 0x2000 } else { 0 },
    );
    reg(&mut ppu, RESET, 0x28, Size::Long, 0x0fff_ff00);
    reg(&mut ppu, RESET, 0x26, Size::Word, 0); // Keep Y fixed on successive lines.
    seed(&mut ppu, Vram, 0x4000, 2);
    seed(&mut ppu, Vram, 0x400e, 0x0300);
    seed(&mut ppu, Vram, 128, 0x0201);
    seed(&mut ppu, Vram, 136, 0x0201);
    seed(&mut ppu, Vram, 198, 0x0200);
    ppu
}

#[test]
fn affine_wrap_and_clip_keep_both_fetch_slots() {
    for (wrap, left) in [(false, RED), (true, BLUE)] {
        let mut ppu = affine(wrap);
        let port = beat(Vram, 0x4000, Size::Word);
        step(&mut ppu, stable(0, 34));
        assert_eq!(ppu.try_port(stable(0, 34), port), PortGrant::Retry);
        let mut restored = checkpoint(&ppu);
        for ppu in [&mut ppu, &mut restored] {
            step(ppu, stable(0, 35));
            assert_eq!(ppu.try_port(stable(0, 35), port), PortGrant::Retry);
            assert_eq!(colors(ppu, stable(0, 53)), [left, GREEN]);
        }
    }
}

#[test]
fn affine_reference_reload_changes_only_the_written_axis() {
    let mut ppu = affine(true);
    reg(&mut ppu, RESET, 0x22, Size::Word, 256);
    // Mark (1,1) differently from (1,0) and (0,1).
    seed(&mut ppu, Vram, 136, 0x0102);

    step(&mut ppu, stable(0, 0));
    assert_eq!(colors(&mut ppu, stable(0, 53)), [BLUE, GREEN]);
    step(&mut ppu, stable(1, 0));
    assert_eq!(colors(&mut ppu, stable(1, 53)), [GREEN, BLUE]);
    let at = stable(1, 400);
    step(&mut ppu, at);
    reg(&mut ppu, at, 0x2d, Size::Byte, 1); // Y = 1.0, next line only.
    let mut restored = checkpoint(&ppu);
    for ppu in [&mut ppu, &mut restored] {
        step(ppu, stable(2, 0));
        assert_eq!(colors(ppu, stable(2, 53))[0], GREEN); // (1,1)
        let next_field = MasterCycle(stable(0, 0).0 + FRAME);
        step(ppu, next_field);
        assert_eq!(colors(ppu, MasterCycle(next_field.0 + 53))[0], RED); // (-1,1) wraps
    }
}

#[test]
fn bitmap_direct_zero_indexed_zero_page_and_rectangle() {
    let mut ppu = mode(3);
    let vram = beat(Vram, 2, Size::Word);
    let palette = beat(Palette, 0, Size::Word);
    step(&mut ppu, stable(0, 35));
    assert_eq!(ppu.try_port(stable(0, 35), vram), PortGrant::Retry);
    step(&mut ppu, stable(0, 47));
    assert_eq!(ppu.try_port(stable(0, 47), palette), PortGrant::Ready);
    assert_eq!(colors(&mut ppu, stable(0, 53)), [0, 0]);

    let mut ppu = mode(0x14);
    seed(&mut ppu, Vram, 0x0000, 0x0202);
    seed(&mut ppu, Vram, 0xa000, 0x0100);
    step(&mut ppu, stable(0, 0));
    assert_eq!(colors(&mut ppu, stable(0, 53)), [RED, GREEN]);
    let at = stable(0, 53);
    reg(&mut ppu, at, 0, Size::Byte, 4);
    // Keep coordinates on row zero while checking the other page.
    reg(&mut ppu, at, 0x26, Size::Word, 0);
    step(&mut ppu, stable(1, 0));
    assert_eq!(colors(&mut ppu, stable(1, 53)), [BLUE, BLUE]);

    let mut ppu = mode(0x15);
    seed(&mut ppu, Vram, 0xa000 + 2 * (127 * 160 + 159), BLUE);
    step(&mut ppu, stable(127, 0));
    let line = colors(&mut ppu, stable(127, 1005));
    assert_eq!(&line[159..161], [BLUE, RED]);
    step(&mut ppu, stable(128, 0));
    assert_eq!(colors(&mut ppu, stable(128, 1005))[159], RED);
}

fn two_backgrounds() -> AgbPpu {
    let mut ppu = flat_bg();
    reg(&mut ppu, RESET, 0, Size::Word, 0x0300);
    reg(&mut ppu, RESET, 0xa, Size::Word, 0x0901);
    for i in 0..32 {
        seed(&mut ppu, Vram, 0x4800 + 2 * i, 1);
    }
    for i in 0..16 {
        seed(&mut ppu, Vram, 32 + 2 * i, 0x2222);
    }
    ppu
}

fn scene_with_windows() -> AgbPpu {
    let mut ppu = two_backgrounds();
    for n in 0..128 {
        seed(&mut ppu, Oam, 8 * n, 0x0200);
    }
    seed(&mut ppu, Oam, 0, 0x4001); // 16x8 visible OBJ
    seed(&mut ppu, Oam, 8, 0x0801); // 8x8 window OBJ
    for i in 0..32 {
        seed(&mut ppu, Vram, 0x10000 + 2 * i, 0x1111);
    }
    seed(&mut ppu, Palette, 0x202, BLUE);
    ppu
}

#[test]
fn window_priority_and_wrapped_edge_history() {
    let mut ppu = scene_with_windows();
    reg(&mut ppu, RESET, 0, Size::Word, 0xf300);
    reg(&mut ppu, RESET, 0x40, Size::Word, 0x0104);
    reg(&mut ppu, RESET, 0x42, Size::Word, 0x0206);
    reg(&mut ppu, RESET, 0x44, Size::Word, 0x0108);
    reg(&mut ppu, RESET, 0x46, Size::Word, 0x0108);
    reg(&mut ppu, RESET, 0x48, Size::Word, 0x0201);
    reg(&mut ppu, RESET, 0x4a, Size::Word, 0x0010);
    step(&mut ppu, edge(2, 0));
    assert_eq!(
        colors(&mut ppu, edge(2, 85)),
        [0, RED, RED, RED, GREEN, GREEN, 0, 0, BLUE, BLUE]
    );

    let mut ppu = scene_with_windows();
    reg(&mut ppu, RESET, 0, Size::Word, 0x3300);
    reg(&mut ppu, RESET, 0x40, Size::Word, 0xee02);
    reg(&mut ppu, RESET, 0x44, Size::Word, 0x0108);
    reg(&mut ppu, RESET, 0x48, Size::Word, 1);
    reg(&mut ppu, RESET, 0x4a, Size::Word, 0x10);
    // Put the same red tile at the far end of BG0's row.
    seed(&mut ppu, Vram, 0x4000 + 29 * 2, 0);
    step(&mut ppu, edge(2, 0));
    let line = colors(&mut ppu, edge(2, 1005));
    assert_eq!(&line[..3], [RED, RED, BLUE]);
    assert_eq!(&line[238..], [RED, RED]);
}

#[test]
fn alpha_uses_only_the_immediate_layer_and_its_own_palette_phase() {
    for (second_target, expected) in [(2, 0x4010), (0x20, RED)] {
        let mut ppu = two_backgrounds();
        seed(&mut ppu, Palette, 4, BLUE);
        reg(
            &mut ppu,
            RESET,
            0x50,
            Size::Word,
            (second_target << 8) | 0x41,
        );
        reg(&mut ppu, RESET, 0x52, Size::Word, 0x0808);
        let probe = beat(Palette, 4, Size::Word);
        step(&mut ppu, edge(1, 48));
        let mut restored = checkpoint(&ppu);
        for ppu in [&mut ppu, &mut restored] {
            step(ppu, edge(1, 49));
            assert_eq!(
                ppu.try_port(edge(1, 49), probe),
                if second_target == 2 {
                    PortGrant::Retry
                } else {
                    PortGrant::Ready
                }
            );
            assert_eq!(colors(ppu, edge(1, 53)), [expected; 2]);
        }
    }
}

#[test]
fn semitransparent_obj_ignores_window_effect_bit_and_direct_green_has_six_bits() {
    let mut ppu = scene_with_windows();
    reg(&mut ppu, RESET, 0, Size::Word, 0x3200);
    reg(&mut ppu, RESET, 0x40, Size::Word, 240);
    reg(&mut ppu, RESET, 0x44, Size::Word, 8);
    reg(&mut ppu, RESET, 0x48, Size::Word, 0x12);
    reg(&mut ppu, RESET, 0x50, Size::Word, 0x0200);
    reg(&mut ppu, RESET, 0x52, Size::Word, 0x0808);
    seed(&mut ppu, Oam, 0, 0x4401);
    seed(&mut ppu, Palette, 0x202, RED);
    seed(&mut ppu, Palette, 4, BLUE);
    step(&mut ppu, edge(2, 0));
    assert_eq!(colors(&mut ppu, edge(2, 53)), [0x4010; 2]);

    let mut ppu = mode(3);
    seed(&mut ppu, Vram, 0, 0x8000);
    seed(&mut ppu, Vram, 2, 0x8000);
    reg(&mut ppu, RESET, 0x50, Size::Word, 0x0084);
    reg(&mut ppu, RESET, 0x54, Size::Word, 8);
    step(&mut ppu, stable(0, 0));
    assert_eq!(colors(&mut ppu, stable(0, 53)), [0x4210; 2]);
}

#[test]
fn mosaic_repeats_indices_and_clamps_obj_local_y() {
    let mut ppu = start_text(0, 0, 0x0840);
    reg(&mut ppu, RESET, 0x4c, Size::Word, 1);
    seed(&mut ppu, Vram, 4, 0x2121);
    seed(&mut ppu, Palette, 2, RED);
    seed(&mut ppu, Palette, 4, GREEN);
    step(&mut ppu, edge(1, 0));
    assert_eq!(colors(&mut ppu, edge(1, 61)), [RED; 4]);

    let mut ppu = objects(0);
    seed(&mut ppu, Oam, 0, 0x1001);
    seed(&mut ppu, Vram, 0x10004, 0x2222);
    reg(&mut ppu, RESET, 0x4c, Size::Word, 0x3000);
    step(&mut ppu, edge(2, 0));
    assert_eq!(colors(&mut ppu, edge(2, 53)), [RED; 2]);
}

#[test]
fn green_swap_samples_control_at_pair_commit() {
    let mut ppu = start_text(0, 0, 0x0800);
    seed(&mut ppu, Vram, 4, 0x0021);
    seed(&mut ppu, Palette, 2, 0x003f);
    seed(&mut ppu, Palette, 4, 0x07e0);
    let at = edge(1, 51);
    step(&mut ppu, at);
    reg(&mut ppu, at, 2, Size::Byte, 1);
    assert_eq!(colors(&mut ppu, edge(1, 53)), [0x03ff, 0x0420]);
}

#[test]
fn capture_arms_for_the_next_field_and_stops_before_line_162() {
    let mut ppu = AgbPpu::new();
    assert_eq!(step(&mut ppu, edge(162, 0)).capture_control, None);
    assert!(step(&mut ppu, edge(162, 1)).capture_control.is_none());
    let arm_at = edge(163, 0);
    assert_eq!(
        step(&mut ppu, arm_at).capture_control,
        Some(CaptureControl::SampleArm)
    );
    ppu.latch_capture(arm_at, true);
    let mut restored = checkpoint(&ppu);

    for ppu in [&mut ppu, &mut restored] {
        for line in 0..=161 {
            assert!(!step(ppu, stable(line, 2)).capture_line);
            assert_eq!(step(ppu, stable(line, 3)).capture_line, line >= 2);
            assert!(!step(ppu, stable(line, 4)).capture_line);
        }
        assert_eq!(
            step(ppu, stable(162, 0)).capture_control,
            Some(CaptureControl::EndField)
        );
        assert!(!step(ppu, stable(162, 3)).capture_line);
        let next_arm = stable(163, 0);
        assert_eq!(
            step(ppu, next_arm).capture_control,
            Some(CaptureControl::SampleArm)
        );
        ppu.latch_capture(next_arm, false);
        assert!(!step(ppu, MasterCycle(stable(161, 3).0 + FRAME)).capture_line);
    }
}

#[test]
fn byte_stores_follow_the_live_bitmap_boundary() {
    let mut ppu = mode(4);
    let bg = beat(Vram, 0x13fff, Size::Byte);
    let obj = beat(Vram, 0x14001, Size::Byte);
    write(&mut ppu, RESET, bg, 0xa5);
    write(&mut ppu, RESET, obj, 0x5a);
    assert_eq!(ppu.peek_port(beat(Vram, 0x13ffe, Size::Word)), 0xa5a5);
    assert_eq!(ppu.peek_port(beat(Vram, 0x1c000, Size::Word)), 0);
}
