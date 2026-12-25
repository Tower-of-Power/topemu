// SPDX-License-Identifier: MPL-2.0
//! Frame buffer change modes over several fields. Page numbers are the
//! printed ones of the VDP1 User's Manual (ST-013-R3-061694).

use super::*;

const LINES: u32 = 224;
/// Clocks of a V-blank of 39 lines, more than the test areas need.
const BLANK: u32 = 39 * 1708;

/// A chip that erases 320 x 224 pixels with `8000h`, set up by one change,
/// with both buffers full of `1111h`.
fn chip(tvmr: u16) -> Vdp1 {
    let mut chip = Vdp1::new(Config);
    chip.write(reg::TVMR, tvmr);
    chip.write(reg::EWDR, 0x8000);
    chip.write(reg::EWRR, 40 << 9 | 0xDF);
    chip.change_frame();
    chip.change_frame();
    fill(&mut chip);
    chip
}

fn fill(chip: &mut Vdp1) {
    for block in [&mut chip.frame_buffer_0, &mut chip.frame_buffer_1] {
        for at in (0..FRAME_BUFFER_BYTES).step_by(2) {
            assert!(block.write(at, &[0x11, 0x11]));
        }
    }
}

/// One field: V-blank, then the display. Returns whether the buffers changed.
fn field(chip: &mut Vdp1) -> bool {
    chip.start_blank();
    let changed = chip.end_blank(BLANK);
    for _ in 0..LINES {
        chip.end_line();
    }
    changed
}

fn word(bytes: &[u8], x: usize, y: usize) -> u16 {
    let at = y * 1024 + x * 2;
    u16::from_be_bytes([bytes[at], bytes[at + 1]])
}

/// The words at the corners of the test area and just outside of it.
fn corners(bytes: &[u8]) -> [u16; 5] {
    [(0, 0), (319, 0), (320, 0), (319, 223), (0, 224)].map(|(x, y)| word(bytes, x, y))
}

const FULL: [u16; 5] = [0x1111; 5];
const ERASED: [u16; 5] = [0x8000, 0x8000, 0x1111, 0x8000, 0x1111];

#[test]
fn one_cycle_mode_changes_and_erases_every_field() {
    let mut chip = chip(0);
    assert!(field(&mut chip));
    assert_eq!(chip.state().draw_buffer, 1);
    assert_eq!(corners(chip.display_buffer()), ERASED);
    assert_eq!(corners(chip.draw_buffer()), FULL);
    assert!(field(&mut chip));
    assert_eq!(chip.state().draw_buffer, 0);
    assert_eq!(corners(chip.display_buffer()), ERASED);
}

#[test]
fn a_line_is_erased_after_it_was_shown() {
    let mut chip = chip(0);
    chip.start_blank();
    assert!(chip.end_blank(BLANK));
    for line in 0..3 {
        assert_eq!(chip.display_line(line)[..2], [0x11, 0x11]);
        chip.end_line();
        assert_eq!(chip.display_line(line)[..2], [0x80, 0]);
        assert_eq!(chip.display_line(line + 1)[..2], [0x11, 0x11]);
    }
}

#[test]
fn manual_erase_and_change_wait_for_a_write_and_act_once() {
    let mut chip = chip(0);
    chip.write(reg::FBCR, 2);
    assert!(!field(&mut chip));
    assert_eq!(corners(chip.display_buffer()), ERASED);
    fill(&mut chip);
    assert!(!field(&mut chip));
    assert_eq!(corners(chip.display_buffer()), FULL);
    chip.write(reg::FBCR, 3);
    assert_eq!(chip.state().draw_buffer, 0);
    assert!(field(&mut chip));
    assert_eq!(chip.state().draw_buffer, 1);
    assert_eq!(corners(chip.display_buffer()), FULL);
    assert_eq!(corners(chip.draw_buffer()), FULL);
    assert!(!field(&mut chip));
    // The last write before the field decides.
    chip.write(reg::FBCR, 3);
    chip.write(reg::FBCR, 2);
    assert!(!field(&mut chip));
    assert_eq!(corners(chip.display_buffer()), ERASED);
}

#[test]
fn erase_and_change_clears_the_shown_buffer_in_the_blank() {
    let mut chip = chip(0);
    chip.write(reg::TVMR, tvmr::VBE);
    chip.write(reg::FBCR, 3);
    chip.start_blank();
    assert!(chip.end_blank(BLANK * 2));
    // The buffer that was shown is the new draw buffer.
    assert_eq!(corners(chip.draw_buffer()), ERASED);
    assert_eq!(corners(chip.display_buffer()), FULL);
    // VBE goes on erasing until it is cleared (p. 40).
    chip.start_blank();
    assert!(!chip.end_blank(BLANK * 2));
    assert_eq!(corners(chip.display_buffer()), ERASED);
}

#[test]
fn a_short_blank_leaves_the_erase_unfinished() {
    let mut chip = chip(0);
    chip.write(reg::TVMR, tvmr::VBE);
    chip.write(reg::FBCR, 2);
    chip.start_blank();
    // One line of 40 steps, then the line start and two steps of the next.
    chip.end_blank(41 * 8 + 8 + 16);
    let shown = chip.display_buffer();
    assert_eq!(word(shown, 319, 0), 0x8000);
    assert_eq!(word(shown, 15, 1), 0x8000);
    assert_eq!(word(shown, 16, 1), 0x1111);
    assert_eq!(word(shown, 0, 2), 0x1111);
}

#[test]
fn a_rotated_buffer_is_erased_in_the_next_blank() {
    let mut chip = chip(tvmr::ROTATION);
    chip.write(reg::FBCR, 2);
    assert!(!field(&mut chip));
    assert_eq!(corners(chip.display_buffer()), FULL);
    chip.start_blank();
    chip.end_blank(BLANK * 2);
    assert_eq!(corners(chip.display_buffer()), ERASED);
}

#[test]
fn erase_settings_are_taken_at_the_change() {
    let mut chip = chip(0);
    chip.write(reg::EWDR, 0x8421);
    chip.write(reg::EWLR, 1 << 9 | 2);
    chip.write(reg::FBCR, 2);
    field(&mut chip);
    assert_eq!(corners(chip.display_buffer()), ERASED);
    chip.write(reg::FBCR, 3);
    field(&mut chip);
    chip.write(reg::FBCR, 2);
    field(&mut chip);
    let shown = chip.display_buffer();
    assert_eq!(word(shown, 8, 2), 0x8421);
    assert_eq!(word(shown, 7, 2), 0x1111);
    assert_eq!(word(shown, 8, 1), 0x1111);
}

#[test]
fn eight_bit_shapes_erase_in_steps_of_sixteen_pixels() {
    for (tvmr, line, start) in [(1, 0, 0), (3, 0, 0), (3, 256, 512)] {
        let mut chip = Vdp1::new(Config);
        chip.write(reg::TVMR, tvmr);
        chip.write(reg::EWDR, 0x1234);
        chip.write(reg::EWLR, 1 << 9 | line);
        chip.write(reg::EWRR, 3 << 9 | line);
        for _ in 0..2 {
            chip.start_blank();
            chip.end_blank(BLANK);
        }
        chip.end_line();
        // The rotated shape is erased in the next blank, before the change.
        let erased = if tvmr == 1 {
            chip.display_buffer()
        } else {
            chip.draw_buffer()
        };
        assert_eq!(erased[start + 14..start + 18], [0, 0, 0x12, 0x34]);
        assert_eq!(erased[start + 46..start + 50], [0x12, 0x34, 0, 0]);
    }
}

#[test]
fn corners_in_the_wrong_order_still_erase_one_step() {
    let mut chip = Vdp1::new(Config);
    chip.write(reg::EWDR, 0x8000);
    chip.write(reg::EWLR, 2 << 9 | 5);
    chip.write(reg::EWRR, 1 << 9 | 5);
    chip.start_blank();
    chip.end_blank(BLANK);
    chip.end_line();
    let shown = chip.display_buffer();
    assert_eq!(
        [15, 16, 23, 24].map(|x| word(shown, x, 5)),
        [0, 0x8000, 0x8000, 0]
    );
}

#[test]
fn the_status_registers_follow_the_change() {
    let mut chip = Vdp1::new(Config);
    // A skipped table and the end.
    assert!(chip.write_vram(0, &[0x40, 0]));
    assert!(chip.write_vram(0x20, &[0x80, 0]));
    chip.write(reg::PTMR, 2);
    chip.write(reg::FBCR, 3);
    assert!(field(&mut chip));
    chip.step_list();
    chip.step_list();
    let status = |chip: &Vdp1| [reg::EDSR, reg::LOPR, reg::COPR].map(|at| chip.read(at));
    assert_eq!(status(&chip), [Some(edsr::CEF), Some(0), Some(4)]);
    // No change: nothing moves, and the list does not start again.
    assert!(!field(&mut chip));
    assert_eq!(status(&chip), [Some(edsr::CEF), Some(0), Some(4)]);
    assert!(!chip.state().drawing);
    chip.write(reg::FBCR, 3);
    assert!(field(&mut chip));
    assert_eq!(status(&chip), [Some(edsr::BEF), Some(4), Some(4)]);
    assert!(chip.state().drawing);
}

#[test]
fn a_state_saved_in_an_erase_goes_on_with_it() {
    let mut chip = chip(0);
    chip.start_blank();
    chip.end_blank(BLANK);
    for _ in 0..100 {
        chip.end_line();
    }
    let mut saved = Vdp1State::power_on();
    chip.save_scalars(&mut saved);
    assert!(Vdp1::validate(&saved, chip.config()).is_ok());
    let mut other = Vdp1::new(Config);
    fill(&mut other);
    other.load_scalars(&saved);
    for _ in 100..LINES {
        chip.end_line();
        other.end_line();
    }
    assert_eq!(other.state(), chip.state());
    assert_eq!(chip.display_line(100), other.display_line(100));
    assert_eq!(chip.display_line(223), other.display_line(223));
    assert_ne!(chip.display_line(99), other.display_line(99));
}
