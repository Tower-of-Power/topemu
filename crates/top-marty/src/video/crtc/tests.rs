// SPDX-License-Identifier: MPL-2.0
use alloc::vec::Vec;

use super::*;
use crate::clock::GRID_HZ;
use crate::video::layer::VRAM_SIZE;

const HORIZONTAL_0: u8 = 0x10;
const VERTICAL_0: u8 = 0x40;
const VERTICAL_1: u8 = 0x80;

/// Registers of a databook mode: HSW1, HST, VST1, VST, the horizontal and the
/// vertical window of layer 0, and the dot clock.
type Mode = [u16; 9];

const VGA_31: Mode = [0x60, 0x31f, 0, 0x419, 0x8a, 0x30a, 0x46, 0x406, 2];
const TEXT_24: Mode = [0x40, 0x35f, 0, 0x36f, 0x9c, 0x31c, 0x40, 0x360, 3];
const WIDE_15: Mode = [0x86, 0x71b, 6, 0x20c, 0x129, 0x6c9, 0x2a, 0x20a, 0];
const GAME_15: Mode = [0x74, 0x617, 6, 0x20c, 0xe7, 0x5e7, 0x2a, 0x20a, 1];

fn set(crtc: &mut Crtc, register: usize, value: u16) {
    let [low, high] = value.to_le_bytes();
    crtc.write(0x0440, register as u8, 0);
    crtc.write(0x0442, low, 0);
    crtc.write(0x0443, high, 0);
}

fn program(crtc: &mut Crtc, mode: Mode) {
    let [hsw1, hst, vst1, vst, left, right, top, bottom, clock] = mode;
    for (register, value) in [
        (HSW1, hsw1),
        (HST, hst),
        (VST1, vst1),
        (VST, vst),
        (HDS0, left),
        (HDS0 + 1, right),
        (HDS0 + 2, left),
        (HDS0 + 3, right),
        (VDS0, top),
        (VDS0 + 1, bottom),
        (VDS0 + 2, top),
        (VDS0 + 3, bottom),
        (CR1, clock),
        (CR0, START),
    ] {
        set(crtc, register, value);
    }
}

fn running(mode: Mode) -> Crtc {
    let mut crtc = Crtc::POWER_ON;
    program(&mut crtc, mode);
    crtc
}

/// High byte of the status register.
fn status(crtc: &mut Crtc, uptime: u64) -> u8 {
    crtc.write(0x0440, FR as u8, 0);
    crtc.read(0x0443, uptime)
}

/// First time in `range` where `test` is true, for a test that turns true once.
fn first(range: core::ops::Range<u64>, test: impl Fn(u64) -> bool) -> u64 {
    let (mut low, mut high) = (range.start, range.end);
    while low < high {
        let middle = low + (high - low) / 2;
        if test(middle) {
            high = middle;
        } else {
            low = middle + 1;
        }
    }
    low
}

#[test]
fn registers_keep_sixteen_bits() {
    let mut crtc = Crtc::POWER_ON;
    for register in 0..32 {
        set(&mut crtc, register, 0xa5c3 ^ register as u16);
    }
    for register in 0..32_u8 {
        // The three high bits of the index do not count.
        crtc.write(0x0440, register | 0xe0, 0);
        assert_eq!(crtc.read(0x0440, 0), register);
        let [low, high] = (0xa5c3 ^ u16::from(register)).to_le_bytes();
        assert_eq!(crtc.read(0x0442, 0), low);
        if usize::from(register) != FR {
            assert_eq!(crtc.read(0x0443, 0), high, "{register:02x}");
        }
    }
    assert_eq!(crtc.read(0x0441, 0), 0xff);
}

#[test]
fn the_windows_of_the_documented_modes() {
    for (mode, high_rate, size) in [
        (VGA_31, true, (640, 480)),
        (TEXT_24, true, (640, 400)),
        (WIDE_15, false, (1440, 240)),
        (GAME_15, false, (1280, 240)),
    ] {
        let mut crtc = running(mode);
        assert_eq!(crtc.timing.map(Timing::high_rate), Some(high_rate));
        for layer in 0..2 {
            let Some(window) = crtc.window(layer) else {
                panic!("no window");
            };
            let height = (window.bottom - window.top) / 2;
            assert_eq!((window.right - window.left, height), size);
        }
        // The same edges in the status register, in television lines.
        let [_, _, vst1, _, _, _, top, bottom, _] = mode;
        let (start, lines) = if high_rate { (22, 4) } else { (0, 2) };
        let edge = |half_line: u16| u64::from(half_line - vst1) * LINE / lines + start * LINE;
        // The end of a 480-line picture falls past the field, U-4704.
        let end = edge(bottom).min(FIELD);
        let middle = edge(top).midpoint(end);
        for bit in [VERTICAL_0, VERTICAL_1] {
            let open = first(0..middle, |time| status(&mut crtc.clone(), time) & bit != 0);
            let close = first(middle..FIELD, |time| {
                status(&mut crtc.clone(), time) & bit == 0
            });
            // The 15 kHz lines are not exactly as long as those of the field.
            assert!(open.abs_diff(edge(top)) < LINE / 10, "{open}");
            assert!(close.abs_diff(end) < LINE, "{close}");
        }
        assert_eq!(status(&mut crtc, 0) & (VERTICAL_0 | VERTICAL_1), 0);
    }
}

#[test]
fn a_window_shows_outside_sync_and_inside_the_line() {
    let mut crtc = running(GAME_15);
    set(&mut crtc, HDS0, 0x20);
    set(&mut crtc, HDS0 + 1, 0xffff);
    let edges = crtc.window(0).map(|window| (window.left, window.right));
    assert_eq!(edges, Some((0x74, 0x618)));
    set(&mut crtc, HDS0 + 1, 0x74);
    assert_eq!(crtc.window(0), None);
    set(&mut crtc, VDS0 + 2, 0x20a);
    assert_eq!(crtc.window(1), None);
}

#[test]
fn no_dot_clock_drifts_over_one_second() {
    for (clock, dots) in [
        (0, 28_636_363),
        (1, 24_545_454),
        (2, 25_175_000),
        (3, 21_052_500),
    ] {
        assert_eq!(DOT_CLOCKS[clock].periods(GRID_HZ), dots);
    }
    // The clock of the field gives whole lines of 1560 clocks in every field.
    let crtc = running([0x74, 1559, 0, 0x20c, 0, 0, 0, 0, 1]);
    for field in [0, 1, 59] {
        let position = |line| crtc.position(field * FIELD + line * LINE);
        for line in [0, 1, 261] {
            let half_line = 2 * line as u32;
            let clock = 0;
            assert_eq!(position(line), Some(Position { half_line, clock }));
        }
    }
}

#[test]
fn the_counters_of_each_dot_clock() {
    // One line of a 15 kHz mode for each clock.
    for (clock, hst) in [(0, 0x71b), (1, 0x617), (2, 0x63f), (3, 0x539)] {
        let crtc = running([0x40, hst, 6, 0x20c, 0, 0, 0, 0, clock]);
        let rate = DOT_CLOCKS[usize::from(clock)];
        let line = u64::from(hst) + 1;
        // First tick of a dot.
        let tick = |dot: u64| first(0..FIELD, |time| rate.periods(time) >= dot);
        for (dot, half_line, clock) in [
            (0, 6, 0),
            (line / 2 - 1, 6, line / 2 - 1),
            (line / 2, 7, line / 2),
            (line - 1, 7, line - 1),
            (line, 8, 0),
            (200 * line + 5, 406, 5),
        ] {
            let clock = clock as u32;
            let expected = Some(Position { half_line, clock });
            assert_eq!(crtc.position(FIELD + tick(dot)), expected);
            let before = crtc.position(FIELD + tick(dot + 1) - 1);
            assert_eq!(before, expected);
        }
    }
}

#[test]
fn a_high_rate_line_takes_a_television_line() {
    let crtc = running(VGA_31);
    assert_eq!(crtc.position(22 * LINE - 1), None);
    let at = |quarters: u64| crtc.position(22 * LINE + quarters * LINE / 4);
    for (quarters, half_line, clock) in [(0, 0, 0), (1, 1, 200), (2, 2, 400), (4, 4, 0)] {
        assert_eq!(at(quarters), Some(Position { half_line, clock }));
    }
}

#[test]
fn two_fields_show_every_line_of_a_picture() {
    for (mode, lines) in [
        (VGA_31, 240),
        (TEXT_24, 200),
        (WIDE_15, 240),
        (GAME_15, 240),
    ] {
        let crtc = running(mode);
        let [_, _, _, _, _, _, top, bottom, _] = mode.map(u32::from);
        assert!((lines..=lines + 1).contains(&(crtc.lines().len() as u32)));
        let high_rate = mode == VGA_31 || mode == TEXT_24;
        let mut seen = alloc::vec![];
        for mid_line_field in [false, true] {
            let mut count = 0;
            for line in crtc.lines() {
                let Some(shown) = crtc.shown(line, mid_line_field) else {
                    panic!("no line");
                };
                // These high-rate modes have a whole number of lines, so no
                // field adds the field offset.
                assert_eq!(shown.second_field, mid_line_field && !high_rate);
                let row = crtc.row(0, LAYER, shown.half_line, shown.second_field);
                let inside = (top..bottom).contains(&shown.half_line);
                assert_eq!(row.is_some(), inside);
                if inside {
                    seen.push((shown.half_line, shown.second_field));
                    count += 1;
                }
            }
            assert_eq!(count, lines);
        }
        seen.sort_unstable();
        // 24 and 31 kHz: each line in one field. 15 kHz: each line in both,
        // with and without the field offset.
        let step = if high_rate { 1 } else { 2 };
        for (index, half_line) in (top..bottom).step_by(2).enumerate() {
            let [first, last] = [seen[index * step], seen[index * step + step - 1]];
            assert_eq!(first, (half_line, false));
            assert_eq!(last, (half_line, !high_rate));
        }
        assert_eq!(seen.len(), (bottom - top) as usize / 2 * step);
    }
}

#[test]
fn the_beam_passes_one_picture_line_in_a_television_line() {
    for (mode, start) in [(VGA_31, 22), (TEXT_24, 22), (WIDE_15, 0), (GAME_15, 0)] {
        let crtc = running(mode);
        let first = u32::from(mode[2]) / 2;
        if start != 0 {
            assert_eq!(crtc.scan(start * LINE - 1), None);
        }
        for line in 0..262 - start as u32 {
            // The 15 kHz lines are not exactly as long as those of the field.
            let time = (start + u64::from(line)) * LINE + LINE / 2;
            let Some(scan) = crtc.scan(time) else {
                panic!("no beam");
            };
            let first = if start == 0 { first } else { 0 };
            assert_eq!(scan.line, first + line);
            let middle = u32::from(mode[1]).div_ceil(2);
            assert!(scan.clock.abs_diff(middle) < middle / 4, "{line} {scan:?}");
            // Palette writes show lower with one of the dot clocks.
            let lead = if mode == VGA_31 { 17 } else { 0 };
            let expected = Scan {
                line: scan.line + lead,
                ..scan
            };
            assert_eq!(crtc.palette_scan(time), Some(expected));
        }
    }
    // With that, the last line of a 480-line picture is the last of the field.
    let crtc = running(VGA_31);
    let last = crtc.palette_scan(FIELD - 1).map(|scan| scan.line);
    assert_eq!(last, Some(crtc.lines().end - 1));
}

#[test]
fn a_high_rate_mode_with_an_odd_field_alternates() {
    let mut mode = TEXT_24;
    mode[3] -= 1;
    let crtc = running(mode);
    for mid_line_field in [false, true] {
        let shown = crtc.shown(20, mid_line_field);
        let half_line = if mid_line_field { 82 } else { 80 };
        let second_field = mid_line_field;
        assert_eq!(
            shown,
            Some(Shown {
                half_line,
                second_field
            })
        );
    }
}

#[test]
fn the_lines_cover_both_windows() {
    let mut crtc = running(GAME_15);
    set(&mut crtc, VDS0, 0x101);
    set(&mut crtc, VDS0 + 1, 0x105);
    set(&mut crtc, VDS0 + 2, 0x140);
    set(&mut crtc, VDS0 + 3, 0x143);
    assert_eq!(crtc.lines(), 0x80..0xa2);
    // A layer without a window does not count, and a picture may have none.
    set(&mut crtc, VDS0 + 2, 0x143);
    assert_eq!(crtc.lines(), 0x80..0x83);
    set(&mut crtc, VDS0, 0x105);
    assert_eq!(crtc.lines(), 0..0);
    assert_eq!(Crtc::POWER_ON.lines(), 0..0);
    assert_eq!(Crtc::POWER_ON.shown(0, false), None);
}

#[test]
fn the_line_rate_that_separates_the_modes() {
    // The last line length of each clock at 23 600 Hz or more.
    for (clock, line) in [(0, 1212), (1, 1040), (2, 1066), (3, 892)] {
        let high_rate = |line| {
            Timing {
                line,
                clock,
                odd: false,
            }
            .high_rate()
        };
        assert!(high_rate(line) && !high_rate(line + 2), "{clock}");
    }
    // The dot clock alone does not move the palette writes.
    for (hst, lead) in [(1065, 17), (1067, 0)] {
        let mut mode = VGA_31;
        mode[1] = hst;
        let crtc = running(mode);
        let [scan, palette] = [crtc.scan(100 * LINE), crtc.palette_scan(100 * LINE)];
        let lines = scan
            .zip(palette)
            .map(|(scan, palette)| palette.line - scan.line);
        assert_eq!(lines, Some(lead));
    }
}

#[test]
fn a_window_of_one_half_line_may_leave_its_line_empty() {
    let mut crtc = running(GAME_15);
    set(&mut crtc, VDS0, 0x101);
    set(&mut crtc, VDS0 + 1, 0x102);
    set(&mut crtc, VDS0 + 2, 0);
    set(&mut crtc, VDS0 + 3, 0);
    assert_eq!(crtc.lines(), 0x80..0x81);
    for mid_line_field in [false, true] {
        let row = crtc
            .shown(0x80, mid_line_field)
            .and_then(|shown| crtc.row(0, LAYER, shown.half_line, shown.second_field));
        assert_eq!(row, None);
    }
}

#[test]
fn every_register_value_has_a_position() {
    for clock in 0..4 {
        for hst in [0, 1, 0xffff] {
            for vst1 in [0, 1, 0xffff] {
                let mut crtc = running([0xffff, hst, vst1, 0xffff, 0, 0xffff, 0, 0xffff, clock]);
                for time in [0, FIELD - 1, u64::MAX] {
                    let position = crtc.position(time);
                    assert!(position.is_none_or(|place| place.clock <= u32::from(hst | 1)));
                    status(&mut crtc, time);
                }
                assert!(crtc.validate().is_ok());
            }
        }
    }
}

#[test]
fn a_restart_keeps_the_timing_until_the_next_field() {
    let mut crtc = running(GAME_15);
    let old = crtc.timing;
    set(&mut crtc, CR0, 0);
    program(&mut crtc, VGA_31);
    assert_eq!(crtc.timing, old);
    // The first half line and the windows are live.
    assert_eq!(crtc.position(0).map(|place| place.half_line), Some(0));
    assert_eq!(crtc.window(0).map(|window| window.top), Some(0x46));
    assert!(crtc.validate().is_ok());
    crtc.start_field();
    assert_eq!(crtc, running(VGA_31));
    assert!(crtc.validate().is_ok());
}

#[test]
fn a_start_joins_the_running_field() {
    let mut crtc = Crtc::POWER_ON;
    let time = 3 * FIELD + 100 * LINE + 7;
    // The syncs run without the controller.
    assert_eq!(status(&mut crtc, 3 * FIELD), 0x04);
    assert_eq!(status(&mut crtc, 2 * FIELD), 0x06);
    crtc.start_field();
    assert_eq!((crtc.position(time), crtc.window(0)), (None, None));
    program(&mut crtc, GAME_15);
    assert_eq!(crtc.position(time), running(GAME_15).position(time));
    // A stop blanks the picture and leaves the counters running.
    set(&mut crtc, CR0, 0);
    assert!(!crtc.started());
    assert_eq!(crtc.position(time), running(GAME_15).position(time));
    crtc.start_field();
    assert!(crtc.position(time).is_some());
}

#[test]
fn timing_waits_for_the_next_field_and_windows_do_not() {
    let mut crtc = running(GAME_15);
    let time = 100 * LINE + LINE / 3;
    let before = crtc.position(time);
    set(&mut crtc, HST, 0x71b);
    set(&mut crtc, CR1, 0);
    assert_eq!(crtc.position(time), before);
    crtc.start_field();
    assert_ne!(crtc.position(time), before);
    let mut crtc = running(GAME_15);
    assert_ne!(status(&mut crtc, time) & VERTICAL_0, 0);
    set(&mut crtc, VDS0 + 1, 0x2b);
    assert_eq!(status(&mut crtc, time) & VERTICAL_0, 0);
}

#[test]
fn bit_zero_of_the_line_length_counts_as_one() {
    let [even, odd] = [0x616, 0x617].map(|hst| {
        let mut mode = GAME_15;
        mode[1] = hst;
        running(mode)
    });
    assert_eq!(even.timing, odd.timing);
}

#[test]
fn the_status_shows_the_field_and_the_horizontal_window() {
    const FIELD_BIT: u8 = 0x08;
    // An odd number of half lines alternates, and a 15 kHz mode always does.
    let mut even = VGA_31;
    even[3] = 0x41a;
    for (mode, alternates) in [(GAME_15, true), (VGA_31, false), (even, true)] {
        let mut crtc = running(mode);
        let line = 100 * LINE;
        assert_eq!(status(&mut crtc, line) & FIELD_BIT, 0);
        if mode[8] == VGA_31[8] {
            assert_eq!(status(&mut crtc, FIELD + 21 * LINE) & FIELD_BIT, 0);
        }
        let second = status(&mut crtc, FIELD + line) & FIELD_BIT != 0;
        assert_eq!(second, alternates);
        let across = [0, LINE / 2].map(|time| status(&mut crtc, line + time) & HORIZONTAL_0);
        assert_eq!(across, [0, HORIZONTAL_0]);
    }
}

#[test]
fn state_validation() {
    let good = running(GAME_15);
    assert!(Crtc::POWER_ON.validate().is_ok());
    assert!(good.validate().is_ok());
    let timing = |line, clock| {
        let timing = Some(Timing {
            line,
            clock,
            odd: true,
        });
        Crtc { timing, ..good }.validate().is_ok()
    };
    assert!(timing(2, 3) && timing(0x1_0000, 0));
    assert!(!timing(0, 0) && !timing(3, 0) && !timing(0x1_0002, 0) && !timing(2, 4));
    // The start bit cannot be set without the counters.
    assert!(
        Crtc {
            timing: None,
            ..good
        }
        .validate()
        .is_err()
    );
    assert!(Crtc { index: 32, ..good }.validate().is_err());
}

const LAYER: (View, Format) = (View::Page(0), Format::Sixteen);

/// The first pixel of a row, read from memory where each pixel of page 0 holds
/// its number.
fn first_pixel(crtc: &Crtc, layer: usize, half_line: u32, second_field: bool) -> u16 {
    let mut vram = alloc::vec![0; VRAM_SIZE];
    for (number, pixel) in (0..=u16::MAX).zip(vram.chunks_exact_mut(2)) {
        pixel.copy_from_slice(&number.to_le_bytes());
    }
    let Some(row) = crtc.row(layer, LAYER, half_line, second_field) else {
        panic!("no row");
    };
    let mut pixels = [0];
    row.read(vram.as_slice().try_into().expect("the size"), &mut pixels);
    pixels[0]
}

#[test]
fn rows_follow_offsets_and_zoom() {
    let mut crtc = running(GAME_15);
    let top = u32::from(GAME_15[6]);
    for layer in 0..2 {
        for (register, value) in [(FA0, 0x100), (HAJ0, GAME_15[4]), (FO0, 7), (LO0, 0x80)] {
            set(&mut crtc, register + 4 * layer, value << layer);
        }
    }
    set(&mut crtc, CR0, START | 0x30);
    // Two pixels in a unit.
    for (down, line, offset) in [(0, 0, 0), (0, 5, 5), (1, 5, 2), (2, 5, 1), (15, 31, 1)] {
        set(&mut crtc, ZOOM, down << 4 | down << 12);
        for layer in 0..2 {
            let start = (0x200 + 0x100 * offset) << layer;
            let at = |second| first_pixel(&crtc, layer, top + 2 * line, second);
            assert_eq!(at(false), start);
            assert_eq!(at(true), start + (14 << layer));
        }
    }
    // Each layer has its own horizontal factor.
    for across in 0..16 {
        set(&mut crtc, ZOOM, across | (15 - across) << 8);
        let zoom = |layer| crtc.row(layer, LAYER, top, false).map(|row| row.zoom);
        assert_eq!(zoom(0), Some(u32::from(across) + 1));
        assert_eq!(zoom(1), Some(16 - u32::from(across)));
    }
    assert_eq!(crtc.row(0, LAYER, top - 1, false), None);
    assert_eq!(crtc.row(0, LAYER, u32::from(GAME_15[7]), false), None);
    set(&mut crtc, CR0, 0);
    assert_eq!(crtc.row(0, LAYER, top, false), None);
}

#[test]
fn the_carry_bit_of_each_layer() {
    let mut crtc = running(GAME_15);
    let top = u32::from(GAME_15[6]);
    for layer in 0..2 {
        // One unit passes before the window opens.
        set(&mut crtc, FA0 + 4 * layer, 0x1ff);
        set(&mut crtc, HAJ0 + 4 * layer, GAME_15[4] - 2);
    }
    for carry in 0..4 {
        set(&mut crtc, CR0, START | carry << 4);
        for layer in 0..2 {
            let expected = if carry >> layer & 1 == 1 {
                0x400
            } else {
                0x200
            };
            assert_eq!(first_pixel(&crtc, layer, top, false), expected);
        }
    }
}

#[test]
fn a_fetch_start_waits_after_the_window_opens() {
    // The high-rate mode has a part of the field before its first line.
    for mode in [GAME_15, VGA_31] {
        let mut crtc = running(mode);
        let [top, left] = [mode[6], mode[4]].map(u32::from);
        let opening = first(0..FIELD, |uptime| {
            crtc.position(uptime)
                .is_some_and(|place| place.half_line >= top)
        });
        let write = |crtc: &mut Crtc, register: usize, value: u32, uptime| {
            let [low, high] = (value as u16).to_le_bytes();
            crtc.write(0x0440, register as u8, uptime);
            crtc.write(0x0442, low, uptime);
            crtc.write(0x0443, high, uptime);
        };
        let pixel = |crtc: &Crtc| first_pixel(crtc, 1, top, false);
        // Both registers act until the last tick before the window opens.
        write(&mut crtc, FA0 + 4, 5, 0);
        write(&mut crtc, HAJ0 + 4, left, 0);
        assert_eq!(pixel(&crtc), 10);
        write(&mut crtc, FA0 + 4, 7, opening - 1);
        write(&mut crtc, HAJ0 + 4, left - 1, opening - 1);
        assert_eq!(pixel(&crtc), 15);
        write(&mut crtc, FA0 + 4, 9, opening);
        write(&mut crtc, HAJ0 + 4, left - 4, opening);
        assert_eq!(crtc.registers[FA0 + 4], 9);
        assert_eq!(pixel(&crtc), 15);
        // The other registers of a row act at once.
        write(&mut crtc, LO0 + 4, 0x10, opening);
        write(&mut crtc, FO0 + 4, 0x20, opening);
        assert_eq!(first_pixel(&crtc, 1, top + 2, false), 15 + 0x20);
        assert_eq!(first_pixel(&crtc, 1, top, true), 15 + 0x40);
        write(&mut crtc, ZOOM, 0x1100, opening);
        assert_eq!(first_pixel(&crtc, 1, top + 2, false), 14);
        assert_eq!(first_pixel(&crtc, 1, top + 4, false), 14 + 0x20);
        crtc.start_field();
        assert_eq!(pixel(&crtc), 18 + 2);
    }
}

#[test]
fn a_window_that_moves_down_takes_fetch_starts_again() {
    // The rule compares with the window at the time of the write, as in the
    // reference.
    let mut crtc = running(GAME_15);
    let top = GAME_15[6];
    let late = LINE * 20;
    set(&mut crtc, HAJ0, GAME_15[4]);
    crtc.write(0x0440, FA0 as u8, late);
    crtc.write(0x0442, 5, late);
    assert_eq!(first_pixel(&crtc, 0, u32::from(top), false), 0);
    set(&mut crtc, VDS0, top + 40);
    crtc.write(0x0440, FA0 as u8, late);
    crtc.write(0x0442, 6, late);
    assert_eq!(first_pixel(&crtc, 0, u32::from(top) + 40, false), 12);
}

/// Each end of a line is where the beam goes to the next line of the picture.
#[test]
fn a_fetch_ends_with_its_line() {
    for (mode, bytes) in [
        (VGA_31, 640 / 2 + 640 * 2),
        (TEXT_24, 640 / 2 + 640 * 2),
        (WIDE_15, 1440 / 2 + 1440 * 2),
        (GAME_15, 1280 / 2 + 1280 * 2),
    ] {
        let mut crtc = running(mode);
        let formats = [Some(Format::Four), Some(Format::Sixteen)];
        for field in 4..6 {
            let (start, end) = (field * FIELD, (field + 1) * FIELD);
            let (mut time, mut lines) = (start, 0);
            while let Some(fetch) = crtc.next_fetch(time, formats) {
                assert!(time < fetch.time && fetch.time < end);
                let line = crtc.scan(fetch.time - 1).map(|scan| scan.line);
                let next = crtc.scan(fetch.time).map(|scan| scan.line);
                assert_eq!(next, line.map(|line| line + 1));
                // The answer is the same from every place in the line.
                let middle = time.midpoint(fetch.time);
                assert_eq!(crtc.next_fetch(middle, formats), Some(fetch));
                assert_eq!(crtc.next_fetch(fetch.time - 1, formats), Some(fetch));
                // It reads what the row of the line shows.
                let shown = crtc.shown(line.expect("a line"), field % 2 == 1);
                let Shown { half_line, .. } = shown.expect("a running controller");
                let source = (View::Page(0), Format::Four);
                let shown = crtc.row(0, source, half_line, false).is_some();
                assert_eq!(fetch.bytes, if shown { bytes } else { 0 });
                assert_eq!(fetch.high_rate, mode[8] > 1);
                lines += u32::from(shown);
                time = fetch.time;
            }
            // The last line of the field has no end.
            assert_eq!(crtc.next_fetch(end - 1, formats), None);
            assert!(lines >= 200, "{lines}");
        }
        // The zoom factor of each layer, a layer that is off, and a window that
        // goes past the end of the line.
        let time = 4 * FIELD + FIELD / 2;
        let count = |crtc: &Crtc, formats| crtc.next_fetch(time, formats).map(|f| f.bytes);
        let width = u32::from(mode[5] - mode[4]);
        set(&mut crtc, ZOOM, 0x0301);
        assert_eq!(count(&crtc, formats), Some(width / 2 / 2 + width / 4 * 2));
        assert_eq!(count(&crtc, [Some(Format::Eight), None]), Some(width / 2));
        assert_eq!(count(&crtc, [None; 2]), Some(0));
        set(&mut crtc, ZOOM, 0);
        set(&mut crtc, HDS0 + 1, 0xffff);
        let rest = u32::from(mode[1] + 1 - mode[4]);
        assert_eq!(count(&crtc, [Some(Format::Eight), None]), Some(rest));
        // A stop changes nothing.
        set(&mut crtc, CR0, 0);
        assert_eq!(count(&crtc, [Some(Format::Eight), None]), Some(rest));
    }
    assert_eq!(Crtc::POWER_ON.next_fetch(0, [None; 2]), None);
}

/// The lines of the picture that start in the field at `uptime`.
fn rasters(crtc: &Crtc, uptime: u64) -> Vec<(u32, Raster)> {
    (0..1024)
        .filter_map(|line| Some((line, crtc.raster(line, uptime)?)))
        .collect()
}

#[test]
fn a_line_stands_where_the_beam_reaches_it() {
    const START: u64 = 3 * FIELD;
    // First and last line of the picture, with their television lines.
    for (mode, first, last) in [
        (VGA_31, (0, 5), (257, 262)),
        (TEXT_24, (0, 22), (240, 262)),
        (WIDE_15, (3, 0), (265, 262)),
        (GAME_15, (3, 0), (265, 262)),
    ] {
        let crtc = running(mode);
        let rasters = rasters(&crtc, START + 12_345);
        let ends = [rasters.first(), rasters.last()].map(|end| end.map(|end| (end.0, end.1.line)));
        assert_eq!(ends, [Some(first), Some(last)]);
        for pair in rasters.windows(2) {
            assert_eq!(pair[1].0, pair[0].0 + 1);
            assert_eq!(pair[1].1.line, pair[0].1.line + 1);
        }
        for (line, raster) in rasters {
            let nominal = START + u64::from(raster.line) * LINE;
            assert!(raster.start.abs_diff(nominal) < LINE / 10);
            // A line is as long as its dots, but for less than two of them.
            let clocks = u64::from(mode[1]) + 1;
            assert!((LINE - clocks * raster.dot).abs_diff(0) < 2 * raster.dot);
            // The counters show no line before the picture of a high rate.
            if raster.line >= 22 || !crtc.timing.is_some_and(Timing::high_rate) {
                let at = |time| crtc.palette_scan(time);
                assert_eq!(at(raster.start), Some(Scan { line, clock: 0 }));
                assert_ne!(
                    at(raster.start - 1).map(|scan| scan.line),
                    Some(line),
                    "{line}"
                );
            }
        }
    }
    assert_eq!(Crtc::POWER_ON.raster(10, START), None);
}

#[test]
fn the_space_of_a_field_holds_any_mode() {
    // The longest line, and the shortest that is not of a high rate.
    for clock in 0..4 {
        let shortest = DOT_CLOCKS[usize::from(clock)].periods(GRID_HZ) / HIGH_LINE_RATE + 1;
        for hst in [0xffff, shortest as u16] {
            let crtc = running([0x40, hst, 0, 0xffff, 0, 0, 0, 0, clock]);
            assert_eq!(crtc.timing.map(Timing::high_rate), Some(false));
            let lines = rasters(&crtc, 0).len();
            assert!(lines <= FIELD_LINES, "{lines}");
            let dots = lines * (usize::from(hst) + 1);
            assert!(dots <= FIELD_DOTS, "{dots}");
        }
    }
    assert_eq!(DOT_CLOCKS[2].period(), 1372);
}

#[test]
fn the_fields_differ_in_a_high_rate_or_with_an_offset() {
    assert!(!Crtc::POWER_ON.interlaced());
    for mode in [VGA_31, TEXT_24] {
        assert!(running(mode).interlaced());
    }
    let mut crtc = running(GAME_15);
    assert!(!crtc.interlaced());
    set(&mut crtc, FO0 + 4, 0x100);
    assert!(crtc.interlaced());
    // A layer without a window does not count.
    set(&mut crtc, VDS0 + 2, 0x20a);
    assert!(!crtc.interlaced());
}

#[test]
fn a_line_behind_the_end_of_time_has_no_place() {
    let last = u64::MAX - u64::MAX % FIELD;
    for mode in [GAME_15, VGA_31, TEXT_24] {
        let crtc = running(mode);
        for line in 0..2000 {
            let here = crtc.raster(line, last).map(|raster| raster.start);
            let first = crtc.raster(line, 0).map(|raster| raster.start);
            assert_eq!(here, first.and_then(|start| last.checked_add(start)));
        }
    }
    assert!(!Crtc::POWER_ON.has_clock(1) && Crtc::POWER_ON.has_clock(0));
    let crtc = running(VGA_31);
    assert!(crtc.has_clock(799) && !crtc.has_clock(800));
}
