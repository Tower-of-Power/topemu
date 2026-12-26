// SPDX-License-Identifier: MPL-2.0
//! A Mode 2 program that redraws one rotated cell each VBlank and tiles the
//! active picture with it. No injected observations or pre-rendered pixels.
extern crate std;

use super::{Native, Sink, session_with};
use crate::MCD_RESOLUTION_KEY;
use alloc::{vec, vec::Vec};
use std::time::{Duration, Instant};
use top_host_api::{
    CoreSession, ExecutionPhase, FrameOutputs, FrameRef, HostEvent, HostEventKind, RunControl,
    RunOutcome, VideoOut,
};

fn program() -> Vec<u8> {
    let sub = [
        7, 0xfff0, 0, 8, // Stack and PC.
        0x0839, 1, 0x00ff, 0x8003, 0x67f6, // Wait for DMNA.
        0x33fc, 0x0800, 0x00ff, 0x805a, // Map at $2000.
        0x33fc, 0x0400, 0x00ff, 0x805e, // Image at $1000.
        0x33fc, 8, 0x00ff, 0x8062, // Eight dots.
        0x33fc, 8, 0x00ff, 0x8064, // Eight lines.
        0x33fc, 0x0c00, 0x00ff, 0x8066, // Start with trace at $3000.
        0x4a79, 0x00ff, 0x8058, 0x6bf8, // TST.W GRON; BMI.S back.
        0x13fc, 1, 0x00ff, 0x8003, // RET to Main.
        0x4ef9, 0, 8, // JMP back to the wait.
    ];
    let mut main = vec![0x13fc, 2, 0x00a1, 0x2001]; // Request the Sub bus.
    for (offset, word) in (0_u16..).step_by(2).zip(sub) {
        main.extend([0x33fc, word, 2, offset]);
    }
    // Stamp 1 has red/green in the left column and blue/white on the right.
    for (cell, colour) in [0x1111, 0x2222, 0x3333, 0x4444].into_iter().enumerate() {
        for row in 0..8 {
            let at = 128 + u16::try_from(cell).unwrap() * 32 + row * 4;
            main.extend([0x23fc, colour, colour, 0x0020, at]);
        }
    }
    main.extend([0x33fc, 1, 0x0020, 0x2000]);
    // Output X advances (+1/2, +1/2) in the source, Y (-1/2, +1/2).
    for y in 0..8 {
        main.extend([0x23fc, 65 - 4 * y, 33 + 4 * y, 0x0020, 0x3000 + y * 8]);
        main.extend([0x23fc, 1024, 1024, 0x0020, 0x3004 + y * 8]);
    }
    main.extend([0x13fc, 1, 0x00a1, 0x2001]); // Release Sub reset.
    for word in [
        0x8004, 0x8114, 0x8230, 0x8406, // Mode 5, DMA, both planes at $C000.
        0x8578, 0x8c81, 0x8d3c, 0x8f02, 0x9001, // H40, 64 by 32 cells.
        0xc002, 0, // CRAM entry 1.
    ] {
        main.extend([0x33fc, word, 0x00c0, 4]);
    }
    for colour in [0x000e, 0x00e0, 0x0e00, 0x0eee] {
        main.extend([0x33fc, colour, 0x00c0, 0]);
    }
    // Clear both scroll offsets, and end the sprite list at its first entry.
    for [hi, lo] in [[0x4000, 0x10], [0x7000, 3]] {
        main.extend([0x23fc, hi, lo, 0x00c0, 4]);
        main.extend([0x23fc, 0, 0, 0x00c0, 0]);
    }
    main.extend([0x23fc, 0x4000, 3, 0x00c0, 4]); // Name table.
    main.extend([0x303c, 2047, 0x33fc, 0x8002, 0x00c0, 0, 0x51c8, 0xfff6]); // DBRA.
    main.extend([0x33fc, 0x8154, 0x00c0, 4]); // Display on.

    let again = 0x200 + 2 * u16::try_from(main.len()).unwrap();
    // Wait for active display and then the next VBlank.
    for branch in [0x66f6, 0x67f6] {
        main.extend([0x0839, 3, 0x00c0, 5, branch]);
    }
    main.extend([0x0a79, 0x8000, 0x0020, 0x2000]); // Alternate the stamp flip.
    main.extend([0x13fc, 2, 0x00a1, 0x2003]); // Give Word RAM to Sub.
    main.extend([0x0839, 0, 0x00a1, 0x2003, 0x67f6]); // Wait for RET.
    // DMA $201000 to tile 2. Word RAM returns the previous beat, so start
    // one word before $40 and send a seventeenth beat to drain the latch.
    for word in [0x9311, 0x9400, 0x9500, 0x9608, 0x9710, 0x403e, 0x0080] {
        main.extend([0x33fc, word, 0x00c0, 4]);
    }
    main.extend([0x4ef9, 0, again]);
    main.into_iter().flat_map(u16::to_be_bytes).collect()
}

/// Check a whole interior tile in the delivered XRGB frame. The two diagonal
/// boundaries follow directly from the trace origin (8 1/8, 4 1/8). Both cut
/// through native dots, so a nearest-neighbour enlargement cannot pass.
fn check_tile(frame: &FrameRef<'_>, scale: usize) -> bool {
    assert_eq!(frame.height as usize, 224 * scale);
    // A fine H40 raster already has four samples per dot horizontally.
    let columns = frame.width as usize / 320;
    assert!(frame.width as usize == 320 * scale || frame.width == 1280);
    let pixel = |x: usize, y: usize| {
        let at = (64 * scale + y) * frame.pitch as usize + (64 * columns + x) * 4;
        u32::from_ne_bytes(frame.pixels[at..at + 4].try_into().unwrap())
    };
    let flipped = pixel(0, 0) == 0xff_0000;
    for y in 0..8 * scale {
        for column in 0..8 * columns {
            let x = column * scale / columns;
            let right = (4 * x + scale >= 4 * y) ^ flipped;
            let bottom = 4 * (x + y) >= 31 * scale;
            let colour = match (right, bottom) {
                (false, false) => 0xff_0000,
                (false, true) => 0x00_ff00,
                (true, false) => 0x00_00ff,
                (true, true) => 0xff_ffff,
            };
            assert_eq!(pixel(column, y), colour, "{scale}x at ({column}, {y})");
        }
    }
    flipped
}

fn play(program: &[u8], detail: Option<&str>, scale: usize) -> Vec<Native> {
    let mut session = session_with(program);
    if let Some(value) = detail {
        session
            .push_event(HostEvent {
                at: None,
                kind: HostEventKind::Option {
                    key: MCD_RESOLUTION_KEY.into(),
                    value: value.into(),
                },
            })
            .unwrap();
    }
    let control = RunControl {
        video: true,
        audio: true,
        audio_never_needed: false,
        phase: ExecutionPhase::Retained,
    };
    let mut evidence = Vec::new();
    let mut previous = None;
    let mut elapsed = Duration::ZERO;
    for field in 0..8 {
        let mut output = FrameOutputs {
            video: VideoOut::None,
            audio: &mut Sink,
            effects: &mut Sink,
        };
        let start = Instant::now();
        let outcome = session.run_frame(control, &mut output);
        let cost = start.elapsed();
        assert_eq!(outcome, RunOutcome::FrameDone);
        let VideoOut::Software(frame) = output.video else {
            panic!("missing field {field}");
        };
        if field >= 3 {
            elapsed += cost;
            let flip = check_tile(&frame, scale);
            assert_ne!(previous, Some(flip), "stale field {field}");
            previous = Some(flip);
            assert!(session.digests().is_some() && session.surface_digest().is_some());
        }
        assert_eq!(session.staging.hd.is_some(), scale > 1);
        evidence.push((
            session.state_hash().unwrap(),
            session.digests(),
            session.surface_digest(),
        ));
    }
    // Diagnostic only. Neither CI load nor build profile decides correctness.
    std::println!(
        "{detail:?} mean run_frame over five fields: {:?}",
        elapsed / 5
    );
    evidence
}

#[test]
fn scaled_rotation_reaches_the_picture_and_preserves_native_digests() {
    let program = program();
    let native = play(&program, None, 1);
    for (detail, scale) in [("native", 1), ("2x", 2), ("4x", 4)] {
        assert_eq!(play(&program, Some(detail), scale), native, "{detail}");
    }
}
