// SPDX-License-Identifier: MPL-2.0
//! CL450 synchronization (crate notes 5, 7 and 9, `official` for the
//! comparison, U-3749 for error priority). Packet cases use notes 10–11.

use super::{INTRA_STREAM, STATUS, running, running_with_mask, submit};
use crate::{Acceptance, Host, Opcode, ReferenceClock, Service};
use top_mpeg1::{PictureKind, Reference, Skip, Step, Video};

mod packets;

// Extend the 16 × 16 I picture with a P at display position 3 and two
// intervening B pictures. One macroblock per slice, zero displacement,
// forward prediction for P and the mean of both references for B.
const P: [u8; 15] = [
    0, 0, 1, 0, 0, 0xd7, 0xff, 0xf8, 0x80, 0, 0, 1, 1, 0x0a, 0x70,
];
const B: [u8; 15] = [
    0, 0, 1, 0, 0, 0x5f, 0xff, 0xf8, 0x88, 0, 0, 1, 1, 0x0b, 0x78,
];
const END: [u8; 4] = [0, 0, 1, 0xb7];

fn references() -> (Host<2>, Video) {
    let mut host = running_with_mask(0);
    let mut video = Video::new();
    video.push(&INTRA_STREAM[..29]);
    video.push(&P);
    video.push(&B);
    let clock = ReferenceClock::from_count(3001);
    let nearest = Reference::Later;
    assert_eq!(
        host.decode_timed(&mut video, nearest, &clock, |_| {
            panic!("sequence header has no picture target")
        }),
        Step::Sequence
    );
    // Both references must decode even one count outside the late edge.
    for (kind, offset) in [(PictureKind::Intra, 12), (PictureKind::Predicted, 29)] {
        let step = host.decode_timed(&mut video, nearest, &clock, |info| {
            assert_eq!(info.stream_offset, offset);
            Some(0)
        });
        assert!(matches!(step, Step::Picture { decoded, .. } if decoded.kind == kind));
    }
    assert_eq!(video.shown().unwrap().info.kind, PictureKind::Intra);
    submit(&mut host, &[0x0104, u16::MAX]);
    assert_eq!(host.accept(), Ok(Acceptance::Queued));
    assert_eq!(
        host.dispatch(Service::PictureDecoded).unwrap().opcode,
        Opcode::SetInterruptMask
    );
    host.write(0x88, STATUS).unwrap();
    (host, video)
}

#[test]
fn display_hands_off_i_b_p_once_each_in_presentation_order() {
    let (mut host, mut video) = references();
    video.push(&END);
    // P released I. The mask changed after decoding and before display.
    host.publish_interrupt();
    assert!(!host.interrupt_asserted());
    // Only the B picture is both decoded and displayed in the same step.
    for (kind, offset, status) in [
        (PictureKind::Intra, 12, 0x02),
        (PictureKind::Bidirectional, 44, 0x42),
        (PictureKind::Predicted, 29, 0x02),
    ] {
        let frame = host.present(&video).unwrap();
        assert_eq!((frame.info.kind, frame.info.stream_offset), (kind, offset));
        assert_eq!(frame.luma, [129; 256]);
        assert!(!host.interrupt_asserted());
        host.publish_interrupt();
        host.write(0x88, STATUS).unwrap();
        assert_eq!(host.read(0x8c), Ok(status));
        host.write(0x8c, 0).unwrap();
        host.write(0x90, 0x80).unwrap();
        assert!(host.present(&video).is_none());
        host.publish_interrupt();
        assert!(!host.interrupt_asserted());
        let step = host.decode(&mut video, Reference::Later);
        match kind {
            PictureKind::Intra => assert!(matches!(step, Step::Picture { shows: true, .. })),
            PictureKind::Bidirectional => assert_eq!(step, Step::Flush),
            PictureKind::Predicted => assert_eq!(step, Step::End),
        }
    }
    assert!(host.present(&video).is_none());
}

#[test]
fn waiting_repeating_skipping_and_holding_do_not_offer_an_old_picture() {
    let (mut host, mut video) = references();
    // Advance past the I picture's display opportunity without taking it.
    assert_eq!(host.decode(&mut video, Reference::Earlier), Step::NeedInput);
    assert!(host.present(&video).is_none());
    video.push(&B);
    video.push(&[0, 0, 1, 0xb4]); // Damage the second B.
    let clock = ReferenceClock::from_count(3001);
    assert_eq!(
        host.decode_timed(&mut video, Reference::Earlier, &clock, |_| Some(6002)),
        Step::Deferred { stream_offset: 44 }
    );
    assert!(host.present(&video).is_none());
    assert_eq!(
        host.decode_timed(&mut video, Reference::Earlier, &clock, |_| Some(0)),
        Step::Skipped {
            reason: Skip::DiscardedB,
            stream_offset: 44,
        }
    );
    assert!(host.present(&video).is_none());
    assert_eq!(
        host.decode(&mut video, Reference::Later),
        Step::Skipped {
            reason: Skip::DamagedPicture(PictureKind::Bidirectional),
            stream_offset: 59,
        }
    );
    // Recovery can even select a different store without a display event.
    assert_eq!(video.shown().unwrap().info.stream_offset, 29);
    assert!(host.present(&video).is_none());
    host.publish_interrupt();
    assert_eq!(host.read(0x8c), Ok(1));
}

#[test]
fn early_picture_waits_for_a_complete_unit_then_retries_across_clock_wrap() {
    let (mut host, mut video) = references();
    let mut clock = ReferenceClock::from_count((1 << 33) - 100);
    video.push(&END[..3]);
    assert_eq!(
        host.decode_timed(&mut video, Reference::Later, &clock, |_| {
            panic!("incomplete picture")
        }),
        Step::NeedInput
    );
    video.push(&END[3..]);
    let retry = |host: &mut Host<2>, video: &mut Video, clock: &ReferenceClock| {
        host.decode_timed(video, Reference::Later, clock, |info| {
            assert_eq!(info.stream_offset, 44);
            assert_eq!(info.temporal_reference, 1);
            Some(6503)
        })
    };
    assert_eq!(
        retry(&mut host, &mut video, &clock),
        Step::Deferred { stream_offset: 44 }
    );
    assert_eq!(video.buffered(), B.len() + END.len());
    assert_eq!(video.shown().unwrap().info.kind, PictureKind::Intra);
    host.publish_interrupt();
    assert!(!host.interrupt_asserted());

    // One picture period at 25 Hz leaves exactly 3000 counts of lead.
    clock.advance(40_000_000 / 25);
    assert_eq!(clock.count(), 3503);
    assert!(matches!(
        retry(&mut host, &mut video, &clock),
        Step::Picture { shows: true, .. }
    ));
    assert_eq!(video.shown().unwrap().info.stream_offset, 44);
    assert_eq!(video.buffered(), END.len());
    host.publish_interrupt();
    assert_eq!(host.read(0x8c), Ok(1 << 6));
}

#[test]
fn late_b_consumes_one_picture_without_a_decode_event() {
    let (mut host, mut video) = references();
    let mut second = B;
    second[5] = 0x9f; // Display position 2.
    video.push(&second);
    video.push(&END);
    submit(&mut host, &[0x000e]); // Pause at the next successful decode.
    assert_eq!(host.accept(), Ok(Acceptance::Queued));
    let clock = ReferenceClock::from_count(3001);
    let decode = |host: &mut Host<2>, video: &mut Video, target| {
        host.decode_timed(video, Reference::Later, &clock, |_| Some(target))
    };
    assert_eq!(
        decode(&mut host, &mut video, 0),
        Step::Skipped {
            reason: Skip::DiscardedB,
            stream_offset: 44,
        }
    );
    assert_eq!(video.shown().unwrap().info.kind, PictureKind::Intra);
    assert_eq!(video.stream_offset(), 59);
    host.publish_interrupt();
    assert!(!host.interrupt_asserted());
    assert_eq!(host.dispatch(Service::Decoding), None);
    assert!(matches!(
        decode(&mut host, &mut video, 1),
        Step::Picture { shows: true, .. }
    ));
    assert_eq!(video.shown().unwrap().info.temporal_reference, 2);
    assert_eq!(
        host.dispatch(Service::PictureDecoded).unwrap().opcode,
        Opcode::Pause
    );
    host.write(0x88, STATUS).unwrap();
    host.publish_interrupt();
    assert_eq!(host.read(0x8c), Ok(1 << 6));
    assert_eq!(decode(&mut host, &mut video, 0), Step::Flush);
    assert_eq!(video.shown().unwrap().info.kind, PictureKind::Predicted);
    assert_eq!(decode(&mut host, &mut video, 0), Step::End);
    assert_eq!(video.sequence().unwrap().picture_rate(), Some((30, 1)));
}

#[test]
fn sequence_error_precedes_timing_but_a_skipped_b_never_reads_its_slices() {
    for marker in [0xb4, 0xb7] {
        let (mut host, mut video) = references();
        video.push(&[0, 0, 1, 1, 0]); // Illegal scale in an extra slice.
        video.push(&[0, 0, 1, marker]);
        let clock = ReferenceClock::from_count(3001);
        let step = host.decode_timed(&mut video, Reference::Later, &clock, |_| {
            assert_eq!(marker, 0xb7);
            Some(0)
        });
        let reason = if marker == 0xb4 {
            Skip::DamagedPicture(PictureKind::Bidirectional)
        } else {
            Skip::DiscardedB
        };
        assert_eq!(
            step,
            Step::Skipped {
                reason,
                stream_offset: 44,
            }
        );
        host.publish_interrupt();
        assert_eq!(host.interrupt_asserted(), marker == 0xb4);
        assert_eq!(host.read(0x8c), Ok(u16::from(marker == 0xb4)));
    }
}

#[test]
fn unsynchronized_decode_matches_ordinary_events_at_every_input_split() {
    let clock = ReferenceClock::from_count(1 << 32);
    for split in 0..=INTRA_STREAM.len() {
        let (mut ordinary, mut timed) = (running(), running());
        let (mut first, mut second) = (Video::new(), Video::new());
        for bytes in [&INTRA_STREAM[..split], &INTRA_STREAM[split..]] {
            first.push(bytes);
            second.push(bytes);
            loop {
                let expected = ordinary.decode(&mut first, Reference::Earlier);
                let step = timed.decode_timed(&mut second, Reference::Earlier, &clock, |_| None);
                assert_eq!(step, expected);
                assert_eq!(ordinary, timed);
                assert_eq!(first.stream_offset(), second.stream_offset());
                if step == Step::NeedInput {
                    break;
                }
            }
        }
        timed.write(0x88, STATUS).unwrap();
        timed.publish_interrupt();
        assert_eq!(timed.read(0x8c), Ok((1 << 9) | (1 << 6) | (1 << 5)));
    }
}
