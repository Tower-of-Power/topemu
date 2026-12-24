// SPDX-License-Identifier: MPL-2.0
//! Unit tests for the sprites, their priority, the collisions and the window.

extern crate std;

use std::vec::Vec;

use super::collision::Collision;
use super::color::Look;
use super::priority::Order;
use super::shift::Resolution;
use super::sprite::{Control, Sprites, repeated};
use super::window::{Border, View, Window};
use super::*;
use crate::sprites::SSCAN2;

/// The horizontal fields of `SPRxPOS` and `SPRxCTL` for a position in
/// super-high-resolution pixels.
fn place(position: u16) -> (u16, u16) {
    let control = ((position >> 2) & 1) | ((position & 3) << 3);
    (position >> 3, control)
}

/// Shows `data` in `sprite` at `position`.
fn put(sprites: &mut Sprites, sprite: u8, position: u16, data: [u64; 2]) {
    let (high, low) = place(position);
    sprites.write_position(sprite, high);
    sprites.write_control(sprite, low);
    sprites.write_data(sprite, false, data[0]);
    sprites.write_data(sprite, true, data[1]);
    sprites.arm(sprite);
}

/// The pixels of a line at which any sprite is shown, with their bits.
fn line(sprites: &mut Sprites, control: Control) -> Vec<(u16, u16)> {
    (0..0x71C)
        .map(|counter| (counter, sprites.step(counter, control)))
        .filter(|&(_, bits)| bits != 0)
        .collect()
}

#[test]
fn a_sprite_starts_at_every_35_ns_position() {
    let control = Control::new(0, 0, 0);
    for position in 0x100..0x140 {
        let mut sprites = Sprites::default();
        put(&mut sprites, 3, position, [repeated(0x8001, 0), 0]);
        let shown: Vec<_> = line(&mut sprites, control)
            .iter()
            .map(|&(at, bits)| {
                assert_eq!(bits, 1 << 6);
                at - position
            })
            .collect();
        assert_eq!(shown, [4, 5, 6, 7, 64, 65, 66, 67]);
    }
}

#[test]
fn the_two_registers_are_the_two_bits() {
    let mut sprites = Sprites::default();
    let data = [repeated(0x5000, 0), repeated(0x3000, 0)];
    put(&mut sprites, 0, 0x200, data);
    let shown = line(&mut sprites, Control::new(0, 0, 0));
    let bits: Vec<_> = shown.iter().step_by(4).map(|&(_, bits)| bits).collect();
    assert_eq!(bits, [1, 2, 3]);
    assert_eq!(shown[0].0, 0x208);
}

#[test]
fn spres_selects_the_length() {
    let cases = [
        (0, 0x0000, Resolution::Low),
        (0, HIRES, Resolution::Low),
        (0, SHRES, Resolution::High),
        (1, SHRES, Resolution::Low),
        (2, 0x0000, Resolution::High),
        (3, 0x0000, Resolution::SuperHigh),
    ];
    for (spres, bplcon0, resolution) in cases {
        let control = Control::new(bplcon0, spres << 6, 0);
        assert_eq!(control.resolution, resolution);
        for (fmode, bits) in [(0, 16), (SPR32, 32), (SPAGEM, 32), (SPR32 | SPAGEM, 64)] {
            let mut sprites = Sprites::default();
            put(&mut sprites, 7, 0x101, [repeated(0xFFFF, fmode), 0]);
            let shown = line(&mut sprites, control);
            let length = bits * usize::from(resolution.length());
            assert_eq!(shown.len(), length, "{spres} {bits}");
            assert_eq!(shown[0], (0x105, 1 << 14));
            assert_eq!(usize::from(shown[length - 1].0), 0x105 + length - 1);
        }
    }
}

#[test]
fn control_disarms_and_the_rest_of_the_sprite_is_shown() {
    let mut sprites = Sprites::default();
    let control = Control::new(0, 0, 0);
    put(&mut sprites, 0, 0x100, [repeated(0xFFFF, 0), 0]);
    for counter in 0..0x110 {
        sprites.step(counter, control);
    }
    let (_, low) = place(0x180);
    sprites.write_control(0, low);
    let rest = (0x110..0x400)
        .filter(|&counter| sprites.step(counter, control) != 0)
        .count();
    assert_eq!(rest, 64 - 12);
    assert!(line(&mut sprites, control).is_empty());
}

#[test]
fn a_moved_sprite_is_shown_twice_in_a_line() {
    let mut sprites = Sprites::default();
    let control = Control::new(0, 0, 0);
    put(&mut sprites, 0, 0x100, [repeated(0x8000, 0), 0]);
    let mut shown = Vec::new();
    for counter in 0..0x400 {
        if counter == 0x180 {
            sprites.write_position(0, place(0x200).0);
        }
        if sprites.step(counter, control) != 0 {
            shown.push(counter);
        }
    }
    let expected: Vec<_> = (0x104..0x108).chain(0x204..0x208).collect();
    assert_eq!(shown, expected);
}

#[test]
fn a_sprite_moved_to_the_left_waits_for_the_next_line() {
    let mut sprites = Sprites::default();
    let control = Control::new(0, 0, 0);
    put(&mut sprites, 0, 0x207, [repeated(0x8000, 0), 0]);
    let mut shown = 0;
    for counter in 0..0x71C {
        if counter == 0x180 {
            // The three lowest bits are in the other register and stay.
            sprites.write_position(0, place(0x107).0);
        }
        shown += u32::from(sprites.step(counter, control) != 0);
    }
    assert_eq!(shown, 0);
    assert_eq!(line(&mut sprites, control)[0].0, 0x10B);
}

#[test]
fn scan_doubling_ignores_the_highest_position_bit() {
    let mut sprites = Sprites::default();
    put(&mut sprites, 0, 0x500, [repeated(0x8000, 0), 0]);
    let first = |sprites: &mut Sprites, fmode| {
        let shown = line(sprites, Control::new(0, 0, fmode));
        shown.iter().step_by(4).map(|&(at, _)| at).collect()
    };
    let single: Vec<_> = first(&mut sprites, 0);
    assert_eq!(single, [0x504]);
    let double: Vec<_> = first(&mut sprites, SSCAN2);
    assert_eq!(double, [0x104, 0x504]);
}

#[test]
fn the_lower_sprite_is_in_front() {
    let order = Order::new(0, 0x0024);
    let entry = |sprites, attached| order.sprite(0, sprites, attached, 0x00A5);
    assert_eq!(entry(0, 0xFF), None);
    for sprite in 0..8_u8 {
        // This sprite and all above it, with the bits 2.
        let sprites = 0xAAAA << (2 * sprite);
        let bank = if sprite & 1 == 0 { 0xA0 } else { 0x50 };
        let expected = bank | ((sprite / 2) << 2) | 2;
        assert_eq!(entry(sprites, 0), Some(expected), "{sprite}");
    }
}

#[test]
fn the_odd_sprite_attaches_a_pair() {
    let order = Order::new(0, 0x0024);
    for pair in 0..4 {
        for bits in 1..16_u8 {
            let sprites = u16::from(bits) << (4 * pair);
            let odd = 2 << (2 * pair);
            let attached = order.sprite(0, sprites, odd, 0x00A5);
            assert_eq!(attached, Some(0x50 | bits));
            let even = order.sprite(0, sprites, !odd, 0x00A5);
            assert_eq!(even, order.sprite(0, sprites, 0, 0x00A5));
        }
    }
}

/// Table 7-2 of the manual, for each playfield.
#[test]
fn a_playfield_stands_among_the_pairs() {
    for place in 0..8 {
        for pair in 0..4 {
            let sprites = 1 << (4 * pair);
            let seen = |bplcon0, bplcon2, pixel| {
                Order::new(bplcon0, bplcon2)
                    .sprite(pixel, sprites, 0, 0x0011)
                    .is_some()
            };
            let in_front = pair < place;
            // One playfield uses the second field, for every plane.
            assert_eq!(seen(0, place << 3, 1), in_front);
            assert_eq!(seen(0, place << 3, 0x80), in_front);
            assert_eq!(seen(DPF, place, 1), in_front);
            assert_eq!(seen(DPF, place << 3, 2), in_front);
            assert!(seen(0, 0, 0) && seen(DPF, 0, 0));
        }
    }
}

#[test]
fn the_playfield_that_is_seen_counts() {
    // Playfield 1 in front of all sprites, playfield 2 behind all.
    let bplcon2 = 4 << 3;
    let seen = |bplcon2| Order::new(DPF, bplcon2).pairs_in_front(3);
    assert_eq!(seen(bplcon2), 0);
    assert_eq!(seen(bplcon2 | PF2PRI), 4);
}

#[test]
fn pairs_collide_with_each_other() {
    let pairs = [
        (9, 0, 1),
        (10, 0, 2),
        (11, 0, 3),
        (12, 1, 2),
        (13, 1, 3),
        (14, 2, 3),
    ];
    for (bit, first, second) in pairs {
        for (first_bits, second_bits) in [(1, 2), (4, 1), (2, 8), (12, 12)] {
            for enable in 0..16_u16 {
                let mut collision = Collision::default();
                // All planes must be set, so that only sprites collide.
                collision.write_control((enable << 12) | 0x0FFF);
                let sprites = (first_bits << (4 * first)) | (second_bits << (4 * second));
                collision.step(Some(0), sprites, true);
                let part = |bits: u16, pair: u16| bits & 3 != 0 || enable & (1 << pair) != 0;
                let hit = part(first_bits, first) && part(second_bits, second);
                let expected = if hit { 1 << bit } else { 0 };
                assert_eq!(collision.read(), 0x8000 | expected);
                assert_eq!(collision.read(), 0x8000);
            }
        }
    }
}

#[test]
fn enabled_planes_must_match() {
    for plane in 0..8 {
        let bit = 1_u8 << plane;
        let mut collision = Collision::default();
        if plane < 6 {
            collision.write_control(0x0041 << plane);
        } else {
            collision.write_control2(0x0041 << (plane - 6));
        }
        let mut read = |pixel| {
            collision.step(Some(pixel), 1, true);
            collision.read() & 0x7FFF
        };
        // The group of the plane drops out; the other has no enabled plane.
        let other = if plane % 2 == 0 { 0x20 } else { 0x02 };
        assert_eq!(read(bit), 0x23, "{plane}");
        assert_eq!(read(!bit), other, "{plane}");
    }
}

#[test]
fn one_playfield_needs_the_even_planes_too() {
    let mut collision = Collision::default();
    // Plane 2 must be set.
    collision.write_control(0x0082);
    collision.step(Some(0), 0x0100, false);
    assert_eq!(collision.data, 0);
    collision.step(Some(0), 0x0100, true);
    assert_eq!(collision.data, 1 << 3);
    collision.step(Some(2), 0x0100, false);
    assert_eq!(collision.data, (1 << 3) | (1 << 7) | 1);
}

#[test]
fn the_border_and_the_second_register() {
    let mut collision = Collision::default();
    collision.step(None, 0, false);
    assert_eq!(collision.data, 0);
    collision.step(None, 1, false);
    assert_eq!(collision.read(), 0x8022);
    collision.write_control2(0x00C3);
    collision.step(Some(0), 1, true);
    assert_eq!(collision.data, 0);
    collision.write_control(0);
    assert_eq!(collision.control2, 0);
}

const PLAIN: Border = Border {
    blank: false,
    sprites: false,
};

/// The pixels of a line that `test` accepts, as first and one past the last.
fn span(window: &mut Window, border: Border, test: impl Fn(View) -> bool) -> (u16, u16) {
    let seen: Vec<_> = (0..0x71C)
        .filter(|&counter| test(window.step(counter, border)))
        .collect();
    let first = seen[0];
    let end = seen[seen.len() - 1] + 1;
    assert_eq!(usize::from(end - first), seen.len());
    (first, end)
}

/// The normal window of 320 pixels, in a line with bit planes.
fn normal() -> Window {
    let mut window = Window::default();
    window.write_start(0x2C81);
    window.write_stop(0x2CC1);
    window.planes = true;
    window.sprites = true;
    window
}

#[test]
fn the_window_has_steps_of_35_ns() {
    let mut window = normal();
    let edges = (0x81 * 4, 0x1C1 * 4);
    assert_eq!(span(&mut window, PLAIN, |view| view.planes), edges);
    assert_eq!(span(&mut window, PLAIN, |view| view.sprites), edges);
    for fine in 0..4 {
        window.write_high(0x2000 | (fine << 11) | ((3 - fine) << 3));
        let edges = (0x81 * 4 + 3 - fine, 0x1C1 * 4 + fine);
        assert_eq!(span(&mut window, PLAIN, |view| view.planes), edges);
    }
    // The start in the upper half of the line.
    window.write_high(0x2020);
    window.write_start(0x0081);
    assert_eq!((window.start, window.stop), edges);
    window.write_high(0x3838);
    assert_eq!((window.start, window.stop), (0x607, 0x707));
    window.write_stop(0x00C1);
    assert_eq!((window.start, window.stop), edges);
}

#[test]
fn a_window_that_is_not_closed_stays_open() {
    let mut window = normal();
    window.write_stop(0x00FF);
    let (first, end) = span(&mut window, PLAIN, |view| view.planes);
    assert_eq!((first, end), (0x81 * 4, 0x71C));
    window.begin_line();
    assert!(window.open);
    assert!(!window.step(0, PLAIN).planes);
    window.planes = true;
    assert!(window.step(1, PLAIN).planes);
    // Start and stop at the same pixel close it.
    window.stop = window.start;
    assert!(!window.step(window.start, PLAIN).planes);
}

#[test]
fn the_border_shows_sprites_or_black() {
    assert_eq!(Border::new(0, BRDRBLNK | BRDSPRT), PLAIN);
    let blank = Border::new(ECSENA, BRDRBLNK | BRDSPRT);
    assert!(blank.blank && !blank.sprites);
    let shown = Border::new(ECSENA, BRDSPRT);
    assert!(shown.sprites && !shown.blank);

    let mut window = normal();
    assert_eq!(span(&mut window, shown, |view| view.sprites), (0, 0x71C));
    let clear = span(&mut window, blank, |view| !view.black);
    assert_eq!(clear, (0x81 * 4 - 1, 0x1C1 * 4 - 1));
    // Without bit planes the whole line is border.
    window.begin_line();
    assert_eq!(span(&mut window, blank, |view| view.black), (0, 0x71C));
}

/// The order in the header of [`super`], for a line with one of everything.
#[test]
fn a_line_goes_through_all_parts() {
    let mut palette = Palette::black();
    for (number, entry) in (1_u32..).zip(&mut palette.entry) {
        *entry = number;
    }
    let window = normal();
    let mut planes = shift::Shifters::default();
    let mut sprites = Sprites::default();
    let mut collision = Collision::default();
    // Eight low-resolution pixels of the planes at the start of the window, and
    // a sprite over the last four of them and four of background.
    planes.write(0, shift::repeated(0xFF00, 0), 0);
    let first = 0x80 * 4;
    put(&mut sprites, 2, first + 16, [repeated(0xFF00, 0), 0]);
    let mut colors = |bplcon2: u16| {
        let (mut window, mut planes, mut sprites) = (window, planes, sprites);
        let look = Look::new(0x1000, bplcon2, 0, BPLCON4_RESET);
        let order = Order::new(0x1000, bplcon2);
        let mut held = 0;
        let shown: Vec<_> = (first - 4..first + 68)
            .map(|counter| {
                let view = window.step(counter, PLAIN);
                let pixel = planes.step(counter, shift::Control::new(0x1000, 0, 0));
                let bits = sprites.step(counter, Control::new(0x1000, 0, 0));
                let pixel = view.planes.then_some(pixel);
                let bits = if view.sprites { bits } else { 0 };
                collision.step(pixel, bits, false);
                let under = match pixel {
                    Some(pixel) => look.color(pixel, &palette, &mut held),
                    None => Look::border(&palette, &mut held),
                };
                order
                    .sprite(pixel.unwrap_or(0), bits, sprites.attached, BPLCON4_RESET)
                    .map_or(under, |entry| palette.rgb(entry))
            })
            .collect();
        let pixels: Vec<_> = shown[8..].iter().step_by(4).copied().collect();
        assert_eq!(shown[..8], [1; 8]);
        pixels
    };
    // The entries count from 1: background 1, planes 2, sprite 2 has entry 21.
    let front = [2, 2, 2, 2, 22, 22, 22, 22, 22, 22, 22, 22, 1, 1, 1, 1];
    assert_eq!(colors(4 << 3), front);
    let behind = [2, 2, 2, 2, 2, 2, 2, 2, 22, 22, 22, 22, 1, 1, 1, 1];
    assert_eq!(colors(0), behind);
    assert_eq!(collision.read(), 0x8000 | 1 | (1 << 2) | (1 << 6));
}
