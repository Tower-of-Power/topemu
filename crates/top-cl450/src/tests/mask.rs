// SPDX-License-Identifier: MPL-2.0
//! Queued interrupt mask changes at the host port (crate notes 2, 3 and 12).

use super::{INTRA_STREAM, STATUS, running, running_with_mask, submit};
use crate::{Acceptance, Host, HostError, Opcode, PacketTiming, ReferenceClock, Service};
use top_mpeg1::{Reference, Step, Video};

const SET_MASK: u16 = 0x0104;
const HEADER: u16 = 1 << 9;
const PICTURE: u16 = 1 << 6;
const END: u16 = 1 << 5;
const SHOWN: u16 = 1 << 1;

fn queue_mask(host: &mut Host<2>, mask: u16) {
    submit(host, &[SET_MASK, mask]);
    assert_eq!(host.accept(), Ok(Acceptance::Queued));
}

fn check_status(host: &mut Host<2>, expected: u16) {
    host.write(0x88, STATUS).unwrap();
    assert_eq!(host.read(0x8c), Ok(expected));
    assert_eq!(host.interrupt_asserted(), expected != 0);
}

fn acknowledge(host: &mut Host<2>) {
    host.write(0x88, STATUS).unwrap();
    host.write(0x8c, 0).unwrap();
    host.write(0x90, 0x80).unwrap();
    assert!(!host.interrupt_asserted());
}

#[test]
fn each_mask_bit_selects_only_its_defined_source() {
    for bit in 0..16 {
        let mut host = running();
        let mask = 1 << bit;
        queue_mask(&mut host, mask);
        assert_eq!(
            host.dispatch(Service::Idle).unwrap().opcode,
            Opcode::SetInterruptMask
        );
        host.signal(u16::MAX);
        host.publish_interrupt();
        check_status(&mut host, if bit == 7 || bit >= 12 { 0 } else { mask });
    }
}

#[test]
fn dispatch_uses_the_accepted_mask_even_with_another_request_pending() {
    let mut host = running_with_mask(HEADER);
    queue_mask(&mut host, PICTURE);
    queue_mask(&mut host, END);
    submit(&mut host, &[SET_MASK, 0]);
    assert_eq!(host.accept(), Err(HostError::QueueFull));
    assert_eq!(host.dispatch(Service::Decoding), None);
    host.signal(u16::MAX);
    host.publish_interrupt();
    check_status(&mut host, HEADER);
    acknowledge(&mut host);

    for expected in [PICTURE, END] {
        assert_eq!(host.dispatch(Service::Paused).unwrap().words[1], expected);
        assert_eq!(host.read(0x56), Ok(1));
        host.signal(u16::MAX);
        host.publish_interrupt();
        check_status(&mut host, expected);
        acknowledge(&mut host);
    }
    assert_eq!(host.accept(), Ok(Acceptance::Queued));
    assert_eq!(host.dispatch(Service::Idle).unwrap().words[1], 0);
    host.signal(u16::MAX);
    host.publish_interrupt();
    check_status(&mut host, 0);
}

#[test]
fn mask_changes_preserve_published_and_accumulated_events_only() {
    let mut host = running_with_mask(HEADER | PICTURE);
    host.signal(HEADER);
    host.publish_interrupt();
    check_status(&mut host, HEADER);
    host.signal(PICTURE | END);
    queue_mask(&mut host, END | SHOWN);
    assert_eq!(host.dispatch(Service::Idle).unwrap().words[1], END | SHOWN);
    check_status(&mut host, HEADER);
    host.signal(HEADER | SHOWN);
    host.publish_interrupt();
    check_status(&mut host, HEADER);
    acknowledge(&mut host);
    host.publish_interrupt();
    // Both enabled events survive. Enabling END cannot recover the earlier END.
    check_status(&mut host, PICTURE | SHOWN);
    acknowledge(&mut host);
    host.publish_interrupt();
    check_status(&mut host, 0);
}

#[test]
fn enabling_picture_interrupts_at_completion_first_reports_the_next_picture() {
    let mut host = running_with_mask(0);
    let mut video = Video::new();
    video.push(&INTRA_STREAM[..29]);
    video.push(&INTRA_STREAM[12..]);
    assert_eq!(host.decode(&mut video, Reference::Later), Step::Sequence);
    queue_mask(&mut host, PICTURE);
    let mut decode = |host: &mut Host<2>| host.decode(&mut video, Reference::Later);
    assert!(matches!(decode(&mut host), Step::Picture { .. }));
    assert_eq!(
        host.dispatch(Service::PictureDecoded).unwrap().words[1],
        PICTURE
    );
    host.publish_interrupt();
    check_status(&mut host, 0);
    assert!(matches!(decode(&mut host), Step::Picture { .. }));
    host.publish_interrupt();
    check_status(&mut host, PICTURE);
}

#[test]
fn display_always_returns_the_frame_and_samples_the_mask_at_handoff() {
    for (before, at_display) in [(0, SHOWN), (SHOWN, 0)] {
        let mut host = running_with_mask(before);
        let mut video = Video::new();
        video.push(&INTRA_STREAM);
        assert_eq!(host.decode(&mut video, Reference::Later), Step::Sequence);
        assert!(matches!(
            host.decode(&mut video, Reference::Later),
            Step::Picture { shows: false, .. }
        ));
        assert!(host.present(&video).is_none());
        assert_eq!(host.decode(&mut video, Reference::Later), Step::Flush);
        host.publish_interrupt();
        check_status(&mut host, 0);

        queue_mask(&mut host, at_display);
        assert!(host.dispatch(Service::Paused).is_some());
        assert_eq!(host.present(&video).unwrap().info.stream_offset, 12);
        queue_mask(&mut host, before);
        assert!(host.dispatch(Service::Paused).is_some());
        assert!(host.present(&video).is_none());
        host.publish_interrupt();
        check_status(&mut host, at_display);
    }
}

#[test]
fn packet_retry_and_completion_use_the_mask_before_picture_dispatch() {
    let mut host = running_with_mask(PICTURE);
    let mut video = Video::new();
    video.push(&INTRA_STREAM);
    let mut timing = PacketTiming::<1>::default();
    assert!(timing.new_packet(34, Some(3001)));
    queue_mask(&mut host, END);
    let mut step = |host: &mut Host<2>, count| {
        let clock = ReferenceClock::from_count(count);
        host.decode_with_packets(&mut video, Reference::Later, &clock, &mut timing)
    };
    assert_eq!(step(&mut host, 0), Step::Sequence);
    assert_eq!(step(&mut host, 0), Step::Deferred { stream_offset: 12 });
    assert_eq!(host.dispatch(Service::Decoding), None);
    host.publish_interrupt();
    check_status(&mut host, 0);
    assert!(matches!(step(&mut host, 1), Step::Picture { .. }));
    assert_eq!(
        host.dispatch(Service::PictureDecoded).unwrap().words[1],
        END
    );
    check_status(&mut host, 0);
    host.publish_interrupt();
    check_status(&mut host, PICTURE);
    acknowledge(&mut host);
    assert_eq!(step(&mut host, 1), Step::Flush);
    assert_eq!(step(&mut host, 1), Step::End);
    host.publish_interrupt();
    check_status(&mut host, END);
}
