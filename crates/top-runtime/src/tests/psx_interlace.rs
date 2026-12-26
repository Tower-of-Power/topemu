// SPDX-License-Identifier: MPL-2.0
//! A 640 × 480 picture through the console, session and desktop mailbox.

use top_gfx::{
    FramePacket,
    deinterlace::{Deinterlacer, Interlace},
};
use top_host_api::{
    ExecutionPhase, FrameOutputs, FrameRef, Parity, RunControl, RunOutcome, VideoOut,
};

use super::TestSinks;
use crate::{
    RuntimeSession,
    launch::psx::{Console, tests::start},
    video::{Picture, frames},
};

/// Fill the screen white with a red top row and a green bottom row. Each
/// field has one distinctive edge, so a misplaced or repeated row shows up.
fn console() -> Console {
    let mut launch = start();
    let mut code = vec![0x3c08_1f80_u32]; // LUI T0, 0x1f80
    let stores: [(u32, u32); 15] = [
        (0x1060, 0x0b88),      // RAM size
        (0x1810, 0xe100_0400), // Allow drawing to both fields.
        (0x1810, 0x02ff_ffff),
        (0x1810, 0),
        (0x1810, 0x01e0_0280), // 640 × 480
        (0x1810, 0x0200_00ff),
        (0x1810, 0),
        (0x1810, 0x0001_0280), // 640 × 1
        (0x1810, 0x0200_ff00),
        (0x1810, 479 << 16),
        (0x1810, 0x0001_0280), // 640 × 1
        (0x1814, 0x06c6_0260), // Display clocks 608..3168
        (0x1814, 0x0704_0010), // Rasters 16..256
        (0x1814, 0x0800_0027), // 640 × 480 interlaced
        (0x1814, 0x0300_0000), // Display on
    ];
    for (offset, word) in stores {
        // LUI and ORI into T1, then SW T1, offset(T0).
        code.extend([
            0x3c09_0000 | word >> 16,
            0x3529_0000 | word & 0xffff,
            0xad09_0000 | offset,
        ]);
    }
    code.extend([0x1000_ffff, 0]); // Loop with a NOP in the delay slot.
    let bytes = std::sync::Arc::get_mut(&mut launch.firmware.bytes).unwrap();
    for (out, word) in bytes.chunks_exact_mut(4).zip(code) {
        out.copy_from_slice(&word.to_le_bytes());
    }
    launch.open().unwrap()
}

fn check_rows(frame: FrameRef<'_>, top: usize, bottom: usize) {
    assert_eq!(
        (frame.width, frame.height, frame.pitch),
        (640, 480, 640 * 4)
    );
    assert_eq!(frame.pixels.len(), 640 * 480 * 4);
    for (y, row) in frame.pixels.chunks_exact(640 * 4).enumerate() {
        let colour: u32 = if y < top {
            0x00f8_0000
        } else if y >= 480 - bottom {
            0x0000_f800
        } else {
            0x00f8_f8f8
        };
        assert!(
            row.chunks_exact(4).all(|p| p == colour.to_ne_bytes()),
            "row {y}"
        );
    }
}

fn present(mode: Interlace) {
    let mut console = console();
    let (mut sender, mut receiver) = frames();
    receiver.interlace = mode;
    let mut bob = Deinterlacer::default();
    let run = RunControl {
        video: true,
        audio: false,
        audio_never_needed: false,
        phase: ExecutionPhase::Retained,
    };
    for index in 0..=6 {
        let mut out = FrameOutputs {
            video: VideoOut::None,
            audio: &mut TestSinks,
            effects: &mut TestSinks,
        };
        assert_eq!(
            console.core().run_frame(run, &mut out),
            RunOutcome::FrameDone
        );
        let VideoOut::Software(native) = out.video else {
            panic!("missing field {index}");
        };
        let info = *native.field.unwrap();
        assert_eq!(info.index, index);
        assert_eq!((native.width, native.height), (640, 240));
        // Skip two posts. The next parity is opposite but the pair is stale.
        if matches!(index, 4 | 5) {
            continue;
        }
        let copy = sender.copy(native);
        sender.post(
            Picture::Frame(FramePacket::Software(copy)),
            console.active_lines(),
            None,
        );
        let Some(FramePacket::Software(shown)) = receiver.take() else {
            panic!("missing picture {index}");
        };
        let picture = shown.as_frame();
        assert_eq!(picture.field, Some(&info));
        if index == 0 {
            // The program sets the mode during the initial progressive field.
            assert_eq!(info.parity, Parity::Progressive);
            assert_eq!(picture.height, 240);
            assert_eq!(shown.integer_lines(), 240);
            assert_eq!(shown.row_step(), 1);
        } else {
            assert_eq!(shown.integer_lines(), 480);
            assert_eq!(
                shown.row_step(),
                if mode == Interlace::Weave { 2 } else { 1 }
            );
            let odd = index % 2 == 1;
            assert_eq!(info.parity, if odd { Parity::Odd } else { Parity::Even });
            let picture = if mode == Interlace::Bob {
                // Desktop Bob scales the native field to full height. Also
                // check the shared deinterlacer's explicit two rows per line.
                assert_eq!(picture.height, 240);
                bob.deinterlace(picture, mode)
            } else {
                picture
            };
            if mode == Interlace::Weave && matches!(index, 2 | 3) {
                check_rows(picture, 1, 1);
            } else if odd {
                check_rows(picture, 0, 2);
            } else {
                check_rows(picture, 2, 0);
            }
        }
        receiver.recycle(shown);
    }
}

#[test]
fn psx_480i_bob_fills_every_row_of_each_field() {
    present(Interlace::Bob);
}

#[test]
fn psx_480i_weave_fills_every_row_even_on_entry_and_after_a_gap() {
    present(Interlace::Weave);
}
