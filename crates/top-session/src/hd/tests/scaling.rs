// SPDX-License-Identifier: MPL-2.0
//! Check the delivered frame after stamp rendering, Word RAM DMA and VDP fetch.
use super::{Native, Sink, session_with};
use crate::{
    MCD_RESOLUTION_KEY, NativeSession,
    mcd_fixture::{check_tile, program},
    state::Buffer,
};
use alloc::vec::Vec;
use top_core::MdCd;
use top_host_api::{
    CoreSession, ExecutionPhase, FrameLayout, FrameOutputs, FrameRef, HostEvent, HostEventKind,
    RunControl, RunOutcome, StateContext, VideoOut,
};

fn set_detail(session: &mut NativeSession<MdCd>, value: &str) {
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

fn draw(session: &mut NativeSession<MdCd>) -> FrameRef<'_> {
    let control = RunControl {
        video: true,
        audio: true,
        audio_never_needed: false,
        phase: ExecutionPhase::Retained,
    };
    let mut output = FrameOutputs {
        video: VideoOut::None,
        audio: &mut Sink,
        effects: &mut Sink,
    };
    assert_eq!(
        session.run_frame(control, &mut output),
        RunOutcome::FrameDone
    );
    let VideoOut::Software(frame) = output.video else {
        panic!("missing field");
    };
    frame
}

fn play(detail: Option<&str>, scale: usize, fields: usize) -> Vec<Native> {
    let mut session = session_with(&program());
    if let Some(value) = detail {
        set_detail(&mut session, value);
    }
    let mut evidence = Vec::new();
    let mut previous = None;
    for field in 0..fields {
        let frame = draw(&mut session);
        if field >= 3 {
            let flip = check_tile(frame, scale);
            assert_ne!(previous, Some(flip), "stale field {field}");
            previous = Some(flip);
        }
        assert_eq!(session.staging.hd.is_some(), scale > 1);
        let digests = session.digests();
        let surface = session.surface_digest();
        if field >= 3 {
            assert!(digests.is_some() && surface.is_some());
        }
        evidence.push((session.state_hash().unwrap(), digests, surface));
    }
    evidence
}

#[test]
fn scaled_rotation_preserves_native_digests() {
    let native = play(None, 1, 5);
    for (detail, scale) in [("native", 1), ("2x", 2), ("4x", 4)] {
        assert_eq!(play(Some(detail), scale, 5), native, "{detail}");
    }
}

// Keep the same eight-field workload separately timed by the test runner.
// The measured duration never decides correctness.
fn check_picture(detail: Option<&str>, scale: usize) {
    let fields = play(detail, scale, 8);
    for pair in fields[3..].windows(2) {
        assert_ne!(pair[0].1.unwrap().vid2, pair[1].1.unwrap().vid2);
    }
}

#[test]
fn rotated_picture_default() {
    check_picture(None, 1);
}

#[test]
fn rotated_picture_2x() {
    check_picture(Some("2x"), 2);
}

#[test]
fn rotated_picture_4x() {
    check_picture(Some("4x"), 4);
}

fn states(session: &mut NativeSession<MdCd>) -> [Vec<u8>; 2] {
    [StateContext::File, StateContext::SameBinary].map(|context| {
        let mut bytes = Buffer(Vec::new());
        session.save_state(context, &mut bytes).unwrap();
        assert!(!bytes.0.is_empty());
        bytes.0
    })
}

fn picture(frame: FrameRef<'_>) -> (FrameLayout, Vec<u8>) {
    (frame.into(), frame.pixels.to_vec())
}

#[test]
fn disabling_detail_restores_native_pixels_and_preserves_state_bytes() {
    let mut reference = session_with(&program());
    for _ in 0..5 {
        draw(&mut reference);
    }
    let saved = states(&mut reference);
    let native = picture(draw(&mut reference));
    let next = states(&mut reference);
    drop(reference);

    for (detail, scale) in [("native", 1), ("2x", 2), ("4x", 4)] {
        let mut session = session_with(&program());
        set_detail(&mut session, detail);
        for _ in 0..4 {
            draw(&mut session);
        }
        check_tile(draw(&mut session), scale);
        assert!(states(&mut session) == saved, "{detail} changed the state");
        set_detail(&mut session, "native");
        let frame = draw(&mut session);
        assert_eq!(FrameLayout::from(frame), native.0);
        assert!(frame.pixels == native.1, "native pixels after {detail}");
        assert!(session.staging.hd.is_none());
        assert!(states(&mut session) == next, "state after {detail}");
    }
}

#[test]
fn rotated_frames_repeat_after_loading_a_native_slot() {
    let mut session = session_with(&program());
    for _ in 0..5 {
        draw(&mut session);
    }
    let slot = session.save_slot("rotation").unwrap();
    for (detail, scale) in [("2x", 2), ("4x", 4)] {
        set_detail(&mut session, detail);
        let mut replay = || {
            session.load_slot(&slot).unwrap();
            // The compositor has no history until the next stamp and DMA.
            draw(&mut session);
            let frames = [0, 1].map(|_| {
                let frame = draw(&mut session);
                (check_tile(frame, scale), picture(frame))
            });
            assert_ne!(frames[0].0, frames[1].0, "{detail} stamp did not flip");
            (frames, session.state_hash().unwrap())
        };
        let expected = replay();
        assert!(replay() == expected, "{detail} replay diverged");
    }
}
