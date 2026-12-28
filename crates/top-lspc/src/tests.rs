// SPDX-License-Identifier: MPL-2.0
extern crate alloc;

use super::*;
use alloc::{boxed::Box, vec};

const N: usize = FIRST_VISIBLE_LINE;
const SIX_FIELDS: u64 = 6 * Grid::FIELD;
const RED: u16 = 0x4f00;
const GREEN: u16 = 0x20f0;
const BLUE: u16 = 0x100f;
const BACK: u16 = 0x8000;
const SINGLE_SOURCE: &str = "Geolith model (U-0732/U-0734/U-0735)";

struct Rig {
    chip: Lspc,
    sprites: Box<[u8; SPRITE_BYTES]>,
    fix: Box<[u8; FIX_BYTES]>,
    zoom: Box<[u8; ZOOM_BYTES]>,
    next: u64,
}

fn boxed_zeroes<const N: usize>() -> Box<[u8; N]> {
    vec![0; N].into_boxed_slice().try_into().unwrap()
}

fn at(line: usize, cycle: u64) -> u64 {
    ((line + LINES - FIELD_CUT_LINE) % LINES) as u64 * Grid::LINE + cycle * 2 * Grid::MASTER
}

impl Rig {
    fn new() -> Self {
        let mut rig = Self {
            chip: Lspc::new(),
            sprites: boxed_zeroes(),
            fix: boxed_zeroes(),
            zoom: boxed_zeroes(),
            next: 0,
        };
        for (row, value) in rig.zoom[0xff00..].iter_mut().enumerate() {
            *value = u8::try_from(row).unwrap();
        }
        rig.chip.enable_video(true);
        rig.color(false, 0xfff, BACK);
        rig
    }

    fn color(&mut self, bank: bool, index: usize, word: u16) {
        let previous = self.chip.bank();
        self.chip.select_bank(bank);
        self.chip.palette_word_write(index * 2, word);
        self.chip.select_bank(previous);
    }

    fn vram(&mut self, word: u16, value: u16) {
        self.chip.port_write(0, word, self.next.saturating_sub(1));
        self.chip.port_write(2, value, self.next.saturating_sub(1));
    }

    fn strip(&mut self, sprite: u16, x: u16, origin: u16, height: u16, shrink: u16) {
        self.vram(0x8000 + sprite, shrink);
        self.vram(0x8200 + sprite, (((512 - origin) & 511) << 7) | height);
        self.vram(0x8400 + sprite, x << 7);
    }

    fn tile(&mut self, sprite: u16, slot: u16, tile: u16, attr: u16) {
        self.vram(sprite * 64 + slot * 2, tile);
        self.vram(sprite * 64 + slot * 2 + 1, attr);
    }

    fn pen(&mut self, tile: usize, x: usize, row: usize, pen: u8) {
        let half = if x < 8 { 64 } else { 0 };
        let offset = tile * 128 + half + row * 4;
        for (plane, bit) in [1, 0, 3, 2].into_iter().enumerate() {
            let mask = 1 << (x % 8);
            let value = ((pen >> bit) & 1) << (x % 8);
            self.sprites[offset + plane] = (self.sprites[offset + plane] & !mask) | value;
        }
    }

    fn solid(&mut self, tile: usize, pen: u8) {
        for y in 0..16 {
            for x in 0..16 {
                self.pen(tile, x, y, pen);
            }
        }
    }

    fn red(&mut self, x: u16) {
        self.strip(1, x, 16, 1, 0x0fff);
        self.tile(1, 0, 1, 0x2300);
        self.solid(1, 1);
        self.color(false, 0x231, RED);
    }

    fn advance(&mut self, cut: u64) {
        assert!(cut >= self.next);
        let graphics = Graphics {
            sprites: &self.sprites,
            fix: &self.fix,
            zoom: &self.zoom,
        };
        loop {
            let event = self.chip.next(self.next);
            if event >= cut {
                self.next = cut;
                break;
            }
            self.chip.service(event, &graphics);
            self.next = event + 1;
        }
    }

    fn completed(&mut self, line: usize) {
        self.advance(at(line, 573) + 1);
    }

    fn pixel(&self, x: usize, y: usize, bank: bool, index: u16, word: u16) {
        assert_eq!(
            self.chip.surface().pixel(x, y),
            Some(Pixel {
                bank,
                index,
                word,
                shadow: false
            }),
            "{SINGLE_SOURCE}, pixel ({x},{y})",
        );
    }
}

#[test]
fn distinct_pens_and_layering() {
    let mut r = Rig::new();
    r.red(0);
    r.strip(2, 0, 16, 1, 0x0fff);
    r.tile(2, 0, 2, 0x2400);
    for x in (0..16).step_by(2) {
        r.pen(2, x, 0, 2);
    }
    r.vram(0x7002, 0x3001);
    r.fix[32 + 0x10] = 3;
    r.color(false, 0x242, GREEN);
    r.color(false, 0x033, BLUE);
    r.advance(SIX_FIELDS);
    for (x, index, word) in [
        (0, 0x033, BLUE),
        (1, 0x231, RED),
        (2, 0x242, GREEN),
        (16, 0xfff, BACK),
    ] {
        r.pixel(x, 0, false, index, word);
    }
}

#[test]
fn admits_96_even_if_the_first_95_are_horizontal_offscreen() {
    let mut r = Rig::new();
    for sprite in 1..=97 {
        r.strip(sprite, if sprite <= 95 { 320 } else { 20 }, 16, 1, 0x0fff);
    }
    r.tile(96, 0, 1, 0x2300);
    r.tile(97, 0, 2, 0x2400);
    r.solid(1, 1);
    r.solid(2, 2);
    r.color(false, 0x231, RED);
    r.color(false, 0x242, GREEN);
    r.vram(0x867f, 0x1234);
    r.completed(N);
    r.pixel(20, 0, false, 0x231, RED);
    r.vram(0x8201, 0);
    r.completed(N + 3);
    r.pixel(20, 3, false, 0x242, GREEN);
    r.advance(SIX_FIELDS);
    r.pixel(20, 0, false, 0x242, GREEN);
    r.chip.port_write(0, 0x867f, r.next);
    assert_eq!(r.chip.port_read(0, r.next), 0x1234);
}

#[test]
fn asymmetric_horizontal_shrink_flip_and_sticky_width() {
    for flip in [false, true] {
        let mut r = Rig::new();
        r.strip(1, 9, 16, 1, 0x03ff);
        r.tile(1, 0, 1, 0x2300 | u16::from(flip));
        for x in 0..15 {
            r.pen(1, x, 0, u8::try_from(x + 1).unwrap());
            r.color(false, 0x231 + x, 0x101 + u16::try_from(x).unwrap());
        }
        r.completed(N);
        let expected = if flip { [14, 12, 8, 4] } else { [3, 5, 9, 13] };
        for (x, pen) in (9..13).zip(expected) {
            r.pixel(x, 0, false, 0x230 + pen, 0x100 + pen);
        }
        r.pixel(13, 0, false, 0xfff, BACK);
        r.strip(2, 99, 99, 0x40, 0x0000);
        r.tile(2, 0, 2, 0x2300);
        r.solid(2, 1);
        r.advance(SIX_FIELDS);
        r.pixel(13, 0, false, 0x231, 0x101);
        r.pixel(14, 0, false, 0xfff, BACK);
    }
}

#[test]
fn height_33_folds_the_odd_zoom_table_and_mirrors() {
    let mut r = Rig::new();
    r.zoom[0x300..0x304].copy_from_slice(&[0x01, 0x23, 0x45, 0x67]);
    let pairs = [
        (0, 1),
        (2, 3),
        (4, 5),
        (6, 7),
        (25, 8),
        (27, 10),
        (29, 12),
        (31, 14),
    ];
    for ((slot, row), pen) in pairs.into_iter().zip(1_u8..=8) {
        r.tile(1, slot, slot, 0x2400);
        r.pen(usize::from(slot), 8, row, pen);
        r.color(false, 0x240 + usize::from(pen), 0x200 + u16::from(pen));
    }
    r.strip(1, 0, 16, 33, 3);
    r.completed(N + 8);
    for (y, pen) in (0..9).zip((1..=8).chain([1])) {
        r.pixel(0, y, false, 0x240 + pen, 0x200 + pen);
    }
    r.strip(1, 0, 17, 33, 3);
    r.advance(SIX_FIELDS);
    r.pixel(0, 0, false, 0x248, 0x208);
}

#[test]
fn cd_sprite_plane_order_is_upload_order() {
    let mut r = Rig::new();
    r.strip(1, 0, 16, 1, 0x0fff);
    r.tile(1, 0, 1, 0x2300);
    r.sprites[192..196].copy_from_slice(&[1, 2, 4, 8]);
    r.sprites[129] = 1;
    for pen in 1_u16..=15 {
        r.color(false, usize::from(0x230 + pen), 0x100 + pen);
    }
    r.advance(SIX_FIELDS);
    for (x, pen) in [(0, 2), (1, 1), (2, 8), (3, 4), (8, 1)] {
        r.pixel(x, 0, false, 0x230 + pen, 0x100 + pen);
    }
    for x in [4, 9] {
        r.pixel(x, 0, false, 0xfff, BACK);
    }
}

#[test]
fn auto_animation_uses_eight_then_four_and_can_disable_substitution() {
    for (attr, mode, index, word) in [
        (12, 0x100, 0x231, RED),
        (4, 0x100, 0x232, GREEN),
        (12, 0x108, 0x233, BLUE),
    ] {
        let mut r = Rig::new();
        r.strip(1, 0, 16, 1, 0x0fff);
        r.tile(1, 0, 0xd, 0x2300 | attr);
        for (tile, pen, word) in [(0xb, 1, RED), (0xf, 2, GREEN), (0xd, 3, BLUE)] {
            r.color(false, 0x230 + usize::from(pen), word);
            r.solid(tile, pen);
        }
        r.chip.port_write(6, mode, 0);
        for (field, counter) in (1..=6).zip([1, 1, 2, 2, 3, 3]) {
            r.advance(field * Grid::FIELD);
            assert_eq!(r.chip.port_read(6, r.next) & 7, counter);
        }
        r.pixel(0, 0, false, index, word);
    }
}

#[test]
fn midline_palette_word_visibility() {
    for (cycle, current) in [(400, GREEN), (700, RED)] {
        let mut r = Rig::new();
        r.red(0);
        r.advance(at(N, cycle));
        r.color(false, 0x231, GREEN);
        r.completed(N + 1);
        for x in 0..16 {
            r.pixel(x, 0, false, 0x231, current);
            r.pixel(x, 1, false, 0x231, GREEN);
        }
        r.advance(SIX_FIELDS);
        r.pixel(0, 0, false, 0x231, GREEN);
    }
}

#[test]
fn midline_bank_switch_lags_for_sprites_and_is_immediate_for_fix() {
    let mut r = Rig::new();
    r.red(0);
    r.color(true, 0x231, GREEN);
    r.color(true, 0x033, BLUE);
    r.vram(0x7042, 0x3001);
    r.fix[32 + 0x10] = 3;
    r.advance(at(N, 400));
    r.chip.select_bank(true);
    r.completed(N + 2);
    r.pixel(0, 0, false, 0x231, RED);
    r.pixel(0, 1, false, 0x231, RED);
    r.pixel(0, 2, true, 0x231, GREEN);
    r.pixel(16, 0, true, 0x033, BLUE);
    r.advance(SIX_FIELDS);
    r.pixel(0, 0, true, 0x231, GREEN);
}

#[test]
fn midline_scb_write_changes_future_preparation() {
    for (cycle, moved) in [(400, 2), (700, 3)] {
        let mut r = Rig::new();
        r.red(20);
        r.advance(at(N, cycle));
        r.vram(0x8401, 40 << 7);
        r.completed(N + 3);
        r.pixel(20, moved - 1, false, 0x231, RED);
        r.pixel(20, moved, false, 0xfff, BACK);
        r.pixel(40, moved, false, 0x231, RED);
        r.advance(SIX_FIELDS);
        r.pixel(40, 0, false, 0x231, RED);
    }
}

#[test]
fn timer_arithmetic_and_status_without_waiting_billions_of_dots() {
    let r = Rig::new();
    let graphics = Graphics {
        sprites: &r.sprites,
        fix: &r.fix,
        zoom: &r.zoom,
    };
    for (high, low, count) in [(0, 1, 1), (0, 0, 1 << 32), (0xffff, 0xffff, (1 << 32) - 1)] {
        let mut chip = Lspc::new();
        let write_at = 43 * Grid::DOT + Grid::MASTER;
        chip.port_write(6, 0x30, write_at);
        chip.port_write(8, high, write_at);
        chip.port_write(10, low, write_at);
        let expiry = (43 + count) * Grid::DOT;
        assert_eq!(chip.timer_deadline(), expiry);
        assert!(!chip.service(expiry - 1, &graphics).timer);
        assert!(chip.service(expiry, &graphics).timer);
        assert_eq!(chip.timer_deadline(), expiry + (1 << 32) * Grid::DOT);
        assert!(!chip.service(expiry + 1, &graphics).timer);
        let wrap = at(263, 712);
        for (delta, value) in [(0, 0x1ff), (1, 0x0f8), (2, 0x0f8)] {
            assert_eq!(chip.port_read(6, wrap - 1 + delta) >> 7, value);
        }
    }
}

#[test]
fn output_gate_preserves_surface_and_sprite_gate_drains_selected_buffer() {
    let mut r = Rig::new();
    r.red(0);
    r.completed(N);
    r.pixel(0, 0, false, 0x231, RED);
    let freeze = r.chip.surface().digest();
    r.chip.enable_video(false);
    r.advance(at(N + 3, 400));
    assert_eq!(r.chip.surface().digest(), freeze);
    r.chip.enable_video(true);
    r.chip.disable_sprites(true);
    r.completed(N + 3);
    r.pixel(0, 3, false, 0x231, RED);
    r.advance(at(N + 5, 400));
    r.pixel(0, 4, false, 0xfff, BACK);
    r.chip.disable_sprites(false);
    r.completed(N + 7);
    r.pixel(0, 5, false, 0xfff, BACK);
    r.pixel(0, 6, false, 0x231, RED);
    r.pixel(0, 7, false, 0x231, RED);
}

#[test]
fn vram_aliases_negative_modulo_and_zone_wrapping() {
    let mut r = Rig::new();
    r.chip.port_write(4, 0xffff, 0);
    r.vram(0, 0x1234);
    r.chip.port_write(2, 0x5678, 0);
    r.vram(0x8000, 0x9abc);
    assert_eq!(r.chip.port_read(0, 0), 0xffff);
    r.chip.port_write(2, 0xffff, 0);
    for (addr, word) in [
        (0, 0x1234),
        (0x7fff, 0x5678),
        (0x8000, 0x9abc),
        (0xffff, 0xffff),
    ] {
        r.chip.port_write(0, addr, 0);
        for port in [0, 2, 8, 10] {
            assert_eq!(r.chip.port_read(port, 0), word);
        }
    }
    assert_eq!(r.chip.port_read(4, 0), 0xffff);
    assert_eq!(r.chip.port_read(12, 0), 0xffff);
}

#[test]
fn beam_geometry_and_border_signals() {
    for (line, h, hsync, vsync, vblank) in [
        (0, 0, false, true, true),
        (24, 13, false, false, true),
        (24, 14, false, false, false),
        (247, 356, true, false, false),
        (248, 0, false, false, false),
        (248, 14, false, false, true),
        (263, 383, true, false, true),
    ] {
        let beam = Beam::at(at(line, 0) + h as u64 * Grid::DOT);
        assert_eq!(
            beam,
            Beam {
                h,
                line,
                hsync,
                vsync,
                vblank
            }
        );
    }
}

#[test]
fn spacing_thresholds_preserve_the_longer_cross_zone_rule() {
    let edge = 50 * Grid::DOT;
    let read = edge + 32 * Grid::MASTER;
    let mut chip = Lspc::new();
    chip.port_write(0, 0x7fff, edge);
    assert!(chip.needs_immediate_vram(8, false, 0, read - 1));
    assert!(!chip.needs_immediate_vram(8, false, 0, read));
    chip.port_write(4, 1, edge);
    chip.port_write(2, 0x4567, edge);
    let same_zone = edge + 24 * Grid::MASTER;
    for (port, addr) in [(0, 0x7000), (2, 0)] {
        assert!(chip.needs_immediate_vram(port, true, addr, same_zone - 1));
        assert!(!chip.needs_immediate_vram(port, true, addr, same_zone));
    }
    assert!(chip.needs_immediate_vram(0, true, 0x8000, read - 1));
    assert!(!chip.needs_immediate_vram(0, true, 0x8000, read));
}

#[test]
fn horizontal_reference_has_palette_zero_and_distinct_shadow() {
    let mut r = Rig::new();
    r.color(true, 0, BACK);
    r.chip.select_bank(true);
    r.chip.set_shadow(true);
    let edge = at(N, 0) + 350 * Grid::DOT;
    let (beam, signal) = r.chip.signal(edge);
    assert!(!beam.vblank && !beam.hsync && !beam.vsync);
    let Signal::HorizontalReference(reference) = signal else {
        panic!("horizontal reference");
    };
    assert_eq!(
        (reference.bank, reference.index, reference.word),
        (true, 0, BACK)
    );
    assert!(reference.dark() && reference.shadow);
    assert_eq!(r.chip.signal(at(N, 0) + 356 * Grid::DOT).1, Signal::Blank);
    assert_eq!(r.chip.signal(at(0, 0)).1, Signal::Blank);
}

#[test]
fn old_timer_expiry_precedes_same_tick_field_reload() {
    let mut r = Rig::new();
    let graphics = Graphics {
        sprites: &r.sprites,
        fix: &r.fix,
        zoom: &r.zoom,
    };
    let slot = LINE_SAMPLE;
    r.chip.port_write(6, 0xf0, 0);
    r.chip.port_write(10, 5, 0);
    r.chip.state.raster.expiry = slot;
    assert!(!r.chip.service(slot - 1, &graphics).timer);
    assert!(r.chip.service(slot, &graphics).timer);
    assert_eq!(
        r.chip.timer_deadline(),
        slot - slot % Grid::DOT + 5 * Grid::DOT
    );
    assert!(!r.chip.service(slot + 1, &graphics).timer);
}

#[test]
fn sprite_wrap_and_sticky_inheritance_use_virtual_coordinates() {
    let mut r = Rig::new();
    r.strip(1, 508, 16, 1, 0x0fff);
    r.tile(1, 0, 1, 0x2302); // Vertical flip.
    r.strip(2, 0, 0, 0x40, 0x0000);
    r.tile(2, 0, 2, 0x2400);
    for x in 4..16 {
        r.pen(1, x, 15, 1);
    }
    r.pen(2, 8, 0, 2);
    r.color(false, 0x231, RED);
    r.color(false, 0x242, GREEN);
    r.advance(SIX_FIELDS);
    for x in 0..12 {
        r.pixel(x, 0, false, 0x231, RED);
    }
    r.pixel(12, 0, false, 0x242, GREEN);
    r.pixel(13, 0, false, 0xfff, BACK);
    r.pixel(0, 1, false, 0xfff, BACK);
}

#[test]
fn restored_timer_deadline_must_be_on_the_dot_grid() {
    let mut state = Rig::new().chip.scalars();
    state.raster.expiry = 3 * Grid::DOT;
    assert_eq!(Lspc::validate(&state, &BoardGrid::NGCD), Ok(()));
    assert!(state.valid_at(3 * Grid::DOT));
    state.raster.expiry += 1;
    assert_eq!(
        Lspc::validate(&state, &BoardGrid::NGCD),
        Err(StateError::InvalidScalar)
    );
    assert!(!state.valid_at(3 * Grid::DOT));
    state.raster.expiry = u64::MAX;
    assert!(state.valid_at(3 * Grid::DOT));
}

#[test]
fn controls_peek_leaves_the_vram_address_where_the_port_put_it() {
    let mut chip = Lspc::new();
    chip.port_write(0, 0x0010, 0);
    chip.port_write(6, 0x0508, 10);
    chip.set_shadow(true);
    chip.select_bank(true);
    let peek = chip.controls(10);
    assert!(peek.shadow && peek.palette_bank && peek.substitution_disabled);
    assert_eq!(
        (peek.animation, peek.animation_speed, peek.animation_divider),
        (0, 5, 0)
    );
    assert_eq!(peek.mode_read, chip.port_read(6, 10));
    chip.port_write(2, 0xABCD, 100);
    assert_eq!(&chip.vram_bytes()[0x20..0x22], &0xABCDu16.to_be_bytes());
}

#[test]
fn eligible_sprite_counts_follow_height_and_sticky_inheritance() {
    let mut r = Rig::new();
    // Sprite 1 covers display lines 0..32 and sprite 2 inherits that position.
    r.strip(1, 0, 16, 2, 0x0fff);
    r.strip(2, 0, 0, 0x40, 0x0000);
    // Sprite 3 covers lines 16..32.
    r.strip(3, 0, 32, 1, 0x0fff);
    r.advance(SIX_FIELDS);
    let counts = r.chip.eligible_sprites_per_line();
    assert_eq!(counts[0], 2);
    assert_eq!(counts[15], 2);
    assert_eq!(counts[16], 3);
    assert_eq!(counts[31], 3);
    assert_eq!(counts[32], 0);
    assert_eq!(counts[223], 0);
}

impl Rig {
    fn hit(&self, x: usize, y: usize) -> HitTest {
        let graphics = Graphics {
            sprites: &self.sprites,
            fix: &self.fix,
            zoom: &self.zoom,
        };
        let hit = self.chip.hit_test(&graphics, x, y).unwrap();
        let winner = core::iter::once(hit.backdrop)
            .chain(hit.sprites.iter().map(|s| s.pixel))
            .chain(hit.fix.iter().map(|f| f.pixel))
            .nth(hit.winner());
        assert_eq!(winner, self.chip.surface().pixel(x, y), "({x},{y})");
        hit
    }
}

#[test]
fn hit_test_matches_cd_paint_order_wrap_chain_and_shrink() {
    let mut r = Rig::new();
    r.red(0);
    r.strip(2, 508, 16, 1, 0x0fff);
    r.tile(2, 0, 2, 0x2400);
    r.pen(2, 4, 0, 3);
    r.strip(3, 99, 99, 0x40, 0x0300);
    r.tile(3, 0, 0x8002, 0x24a3);
    r.pen(2, 13, 15, 2);
    r.color(false, 0x242, GREEN);
    r.vram(0x7002, 0x3001);
    r.fix[48] = 0x30;
    r.color(false, 0x33, BLUE);
    r.completed(N);
    for x in 0..WIDTH {
        r.hit(x, 0);
    }
    let overlap = r.hit(0, 0);
    assert_eq!(overlap.sprites.len(), 2);
    assert_eq!(overlap.sprites[1].column, 4);
    assert_eq!(overlap.fix.unwrap().pixel.index, 0x30);
    let opaque = r.hit(1, 0);
    assert_eq!(opaque.winner(), 3);
    assert_eq!(
        opaque.fix.unwrap().sample.unwrap(),
        FixSample {
            tile_base: 32,
            byte: 48,
            nibble: 1,
            pen: 3,
        }
    );
    let sticky = r.hit(12, 0);
    assert_eq!(sticky.winner(), 2);
    let s = &sticky.sprites[1];
    assert_eq!(s.chain, Some((2, [0x0fff, 0xf801, 508 << 7])));
    assert_eq!((s.x, s.y, s.width, s.zoom), (12, 16, 4, 255));
    assert_eq!((s.programmed, s.fetched), (0xa_8002, 0xa_8002));
    assert_eq!((s.row, s.column), (15, 13));
    assert_eq!(
        s.sample.unwrap(),
        SpriteSample {
            tile_base: 256,
            planes: [317, 316, 319, 318],
            bit: 5,
            pen: 2,
        }
    );
    assert_eq!(r.hit(16, 0).winner(), 0);
}

#[test]
fn hit_test_cuts_before_clipping_and_preserves_l0_mirror() {
    let mut r = Rig::new();
    for i in 1..=97 {
        r.strip(i, if i < 96 { 320 } else { 0 }, 16, 33, 3);
    }
    r.zoom[0x303] = 0x67;
    r.tile(96, 25, 1, 0x2300);
    r.pen(1, 8, 8, 1);
    r.color(false, 0x231, RED);
    r.completed(N + 4);
    let hit = r.hit(0, 4);
    assert_eq!(hit.sprites.len(), 1);
    let s = &hit.sprites[0];
    assert_eq!((s.index, s.lookup, s.value), (96, 3, 0x67));
    assert!(s.mirrored);
    assert_eq!((s.slot, s.row, s.column), (25, 8, 8));
    assert_eq!(s.pixel.word, RED);
}

#[test]
fn hit_test_substitutes_low_bits_only_and_honors_disable() {
    for (attr, mode, tile) in [(12, 0x100, 11), (4, 0x100, 15), (12, 0x108, 13)] {
        let mut r = Rig::new();
        r.strip(1, 0, 16, 1, 0x0fff);
        r.tile(1, 0, 13, 0x23f0 | attr);
        r.chip.port_write(6, mode, 0);
        r.solid(tile, 1);
        r.advance(SIX_FIELDS);
        let hit = r.hit(0, 0);
        let s = &hit.sprites[0];
        assert_eq!(s.programmed, 0xf_000d);
        assert_eq!(s.fetched, 0xf_0000 | u32::try_from(tile).unwrap());
        assert_eq!(s.sample.unwrap().tile_base, tile * 128);
        assert_eq!(hit.winner(), 1);
    }
}
