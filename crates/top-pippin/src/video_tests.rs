// SPDX-License-Identifier: MPL-2.0

use super::*;

/// Timing of the usual 640x480 frame: register and value.
const FRAME: [(u32, u32); 6] = [
    (0x34, 144),
    (0x3C, 784),
    (0x40, 800),
    (0x54, 35),
    (0x58, 515),
    (0x64, 525),
];
const ON: u32 = 1 << 24;

fn controller() -> VideoController {
    let mut video = VideoController::new();
    for (offset, value) in FRAME {
        assert_eq!(video.write(offset, Size::Word, value << 20), Ok(false));
    }
    video
}

#[test]
fn the_control_register_starts_the_frame() {
    let mut video = controller();
    assert_eq!(video.timing(), None);
    assert_eq!(video.write(0x20, Size::Word, ON), Ok(true));
    let timing = video.timing().unwrap();
    let expected = Timing {
        pixels: 800,
        lines: 525,
        left: 144,
        right: 784,
        top: 35,
        bottom: 515,
    };
    assert_eq!(timing, expected);
    assert!(timing.shows(35) && timing.shows(514));
    assert!(!timing.shows(34) && !timing.shows(515));
    assert_eq!(video.write(0x20, Size::Word, 0), Ok(true));
    assert_eq!(video.timing(), None);
}

#[test]
fn a_frame_that_is_not_known_is_refused() {
    // Nothing shown, a window past the line, one past the frame.
    for (offset, value) in [(0x3C, 144), (0x40, 783), (0x64, 514)] {
        let mut video = controller();
        video.write(offset, Size::Word, value << 20).unwrap();
        let before = video;
        assert_eq!(
            video.write(0x20, Size::Word, ON),
            Err(Unmodelled::Timing),
            "{offset:#x}"
        );
        assert_eq!(video, before);
    }
    // A television mode, set before or after the output is on.
    let mut video = controller();
    video.write(0x0C, Size::Word, 1 << 30).unwrap();
    assert_eq!(
        video.write(0x20, Size::Word, ON),
        Err(Unmodelled::Interlaced)
    );
    let mut video = controller();
    video.write(0x20, Size::Word, ON).unwrap();
    assert_eq!(
        video.write(0x0C, Size::Byte, 0x80),
        Err(Unmodelled::Interlaced)
    );
    assert!(video.is_on());
}

#[test]
fn registers_read_back_in_any_lane() {
    let mut video = VideoController::new();
    video.write(0x04, Size::Word, 0x1122_3344).unwrap();
    video.write(0x06, Size::Half, 0xAABB).unwrap();
    video.write(0x05, Size::Byte, 0xCC).unwrap();
    let read = |offset, size| video.read(offset, size, Pins::default());
    assert_eq!(read(0x04, Size::Word), Some(0x11CC_AABB));
    assert_eq!(read(0x04, Size::Half), Some(0x11CC));
    assert_eq!(read(0x07, Size::Byte), Some(0xBB));
    assert_eq!(read(0x8C, Size::Byte), Some(0xA5));
    assert_eq!(read(0x68, Size::Word), Some(0xCA00_0000));
    for (blank, tray_open, value) in [
        (true, false, 0xC800_0000),
        (false, true, 0xC200_0000),
        (true, true, 0xC000_0000),
    ] {
        let pins = Pins { blank, tray_open };
        assert_eq!(video.read(0x68, Size::Word, pins), Some(value));
    }
    // Two registers at once, a gap and the end.
    for (offset, size) in [
        (0x04, Size::Double),
        (0x28, Size::Word),
        (0x84, Size::Word),
        (0x98, Size::Word),
    ] {
        assert_eq!(read(offset, size), None);
        assert_eq!({ video }.write(offset, size, 0), Err(Unmodelled::Register));
    }
}

#[test]
fn the_colour_table_takes_whole_words() {
    let mut video = VideoController::new();
    assert!(video.write_colour(0x3FC, Size::Word, 0x1020_30FF));
    assert_eq!(video.read_colour(0x3FC, Size::Word), Some(0x1020_3000));
    assert!(!video.write_colour(0x3FC, Size::Byte, 0));
    assert!(!video.write_colour(0x400, Size::Word, 0));
    assert_eq!(video.read_colour(0x3FE, Size::Half), None);
}

#[test]
fn a_line_comes_from_its_row() {
    let mut video = VideoController::new();
    video.write_colour(4, Size::Word, 0xFF00_0000);
    // 32 bytes from the start, 16 bytes in a row.
    video.write(0x00, Size::Word, 0x1000_0000).unwrap();
    video.write(0x04, Size::Word, 0x0100_0000).unwrap();
    let mut memory = [0; 64];
    memory[48] = 1;
    let mut out = [[9; 3]; 2];
    assert!(video.scan_out(&memory, 1, &mut out));
    assert_eq!(out, [[0xFF, 0, 0], [0; 3]]);
    assert!(!video.scan_out(&memory, 2, &mut out));
    // The same bytes as one pixel of 16 bits.
    video.write(0x08, Size::Word, 1 << 31).unwrap();
    memory[48..50].copy_from_slice(&[0x04, 0x00]);
    assert!(video.scan_out(&memory, 1, &mut out[..1]));
    assert_eq!(out[0], [0xFF, 0, 0]);
}

#[test]
fn the_vertical_blank_waits_for_software() {
    let bit = 1 << 21;
    let levels = |video: &VideoController| video.read(0x78, Size::Word, Pins::default()).unwrap();
    let mut video = VideoController::new();
    video.enter_blank();
    assert_eq!((levels(&video), video.interrupt()), (bit, false));
    video.write(0x7C, Size::Word, !bit).unwrap();
    assert!(!video.interrupt());
    video.write(0x7C, Size::Word, bit).unwrap();
    assert!(video.interrupt());
    // Neither a write to the levels nor another bit clears it.
    video.write(0x78, Size::Word, 0).unwrap();
    video.write(0x80, Size::Word, !bit).unwrap();
    assert!(video.interrupt());
    // A byte of the clear register is enough.
    video.write(0x81, Size::Byte, 0x20).unwrap();
    assert_eq!((levels(&video), video.interrupt()), (0, false));
    video.write(0x90, Size::Half, 0x0020).unwrap();
    assert_eq!((levels(&video), video.interrupt()), (bit, true));
    for offset in [0x80, 0x90] {
        assert_eq!(video.read(offset, Size::Word, Pins::default()), Some(0));
    }
    assert!(video.is_valid());
}
