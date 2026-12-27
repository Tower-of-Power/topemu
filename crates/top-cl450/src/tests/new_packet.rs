// SPDX-License-Identifier: MPL-2.0
//! Portfolio command words (note 13) and their service boundary (note 14).

use super::{INTRA_STREAM, STATUS, running, running_with_mask, submit};
use crate::{Acceptance, Host, HostError, Opcode, PacketTiming, ReferenceClock, Service};
use top_mpeg1::{Reference, Step, Video};

const NEW_PACKET: u16 = 0x0408;

fn queue(host: &mut Host<2>, words: &[u16]) {
    submit(host, words);
    assert_eq!(host.accept(), Ok(Acceptance::Queued));
}

fn unexpected_stamp(_: u32) -> u64 {
    panic!("no stamp should be selected at this event")
}

#[test]
fn new_packet_reads_the_valid_bit_and_all_three_pts_fields() {
    for (fields, expected) in [
        ([0x8000, 0, 0], 0),
        ([0x8000, 0, 0x7fff], 0x7fff),
        ([0x8000, 1, 0], 1 << 15),
        ([0x8000, 0x4000, 0], 1 << 29),
        ([0x8001, 0, 0], 1 << 30),
        ([0x8002, 0, 0], 1 << 31),
        ([0x8003, 0x7fff, 0x7fff], u32::MAX),
        ([0xfffc, 0x8000, 0x8000], 0), // Only unused bits besides validity.
    ] {
        let mut host = running();
        let mut timing = PacketTiming::<1>::default();
        let [high, middle, low] = fields;
        queue(&mut host, &[NEW_PACKET, u16::MAX, high, middle, low]);
        let command = host
            .dispatch_with_packets(Service::Idle, &mut timing, |pts| {
                assert_eq!(pts, expected);
                u64::from(pts)
            })
            .unwrap()
            .unwrap();
        assert_eq!(command.opcode, Opcode::NewPacket);
        let mut direct = PacketTiming::<1>::default();
        assert!(direct.new_packet(u16::MAX, Some(u64::from(expected))));
        assert_eq!(timing, direct);
    }
}

#[test]
fn unstamped_lengths_and_empty_packets_need_no_stamp_storage() {
    let mut host = running();
    let mut timing = PacketTiming::<0>::default();
    let mut direct = timing.clone();
    for words in [
        [NEW_PACKET, 12, 0, 0, 0],
        [NEW_PACKET, 17, 0x7fff, 0xffff, 0xffff],
        [NEW_PACKET, 0, 0x8001, 2, 3],
    ] {
        queue(&mut host, &words);
        assert!(matches!(
            host.dispatch_with_packets(Service::Paused, &mut timing, unexpected_stamp),
            Ok(Some(_))
        ));
        assert!(direct.new_packet(words[1], None));
        assert_eq!(timing, direct);
    }
    assert_eq!(
        host.dispatch_with_packets(Service::Idle, &mut timing, unexpected_stamp),
        Ok(None)
    );
}

#[test]
fn accepted_pts_survives_host_reuse_and_selects_one_target_across_retries() {
    let mut host = running();
    let mut timing = PacketTiming::<1>::default();
    queue(&mut host, &[NEW_PACKET, 12, 0, 0, 0]);
    queue(&mut host, &[NEW_PACKET, 22, 0x8002, 1, 2]);
    // Reuse all five host words, including the low part of the queued PTS.
    submit(&mut host, &[0x8312, 7, 8, 9, 0]);
    assert!(matches!(host.accept(), Ok(Acceptance::Immediate(_))));
    assert_eq!(
        host.dispatch_with_packets(Service::Decoding, &mut timing, unexpected_stamp),
        Ok(None)
    );
    assert_eq!(timing, PacketTiming::default());
    let first = host
        .dispatch_with_packets(Service::Idle, &mut timing, unexpected_stamp)
        .unwrap()
        .unwrap();
    assert_eq!(first.words[1], 12);
    assert_eq!(
        host.dispatch_with_packets(Service::Decoding, &mut timing, unexpected_stamp),
        Ok(None)
    );
    let target = (1_u64 << 32) + 3001;
    let second = host
        .dispatch_with_packets(Service::Idle, &mut timing, |pts| {
            assert_eq!(pts, 0x8000_8002);
            target
        })
        .unwrap()
        .unwrap();
    assert_eq!(second.words[1], 22);

    let mut video = Video::new();
    video.push(&INTRA_STREAM);
    let mut step = |count| {
        let clock = ReferenceClock::from_count(count);
        host.decode_with_packets(&mut video, Reference::Later, &clock, &mut timing)
    };
    assert_eq!(step(target - 3001), Step::Sequence);
    for _ in 0..2 {
        assert_eq!(step(target - 3001), Step::Deferred { stream_offset: 12 });
    }
    assert!(matches!(step(target - 3000), Step::Picture { .. }));
}

#[test]
fn full_stamp_storage_preserves_the_packet_and_the_following_mask() {
    let picture = 1 << 6;
    let mut host = running_with_mask(picture);
    let mut timing = PacketTiming::<1>::default();
    queue(&mut host, &[NEW_PACKET, 29, 0x8000, 0, 0]);
    queue(&mut host, &[NEW_PACKET, 22, 0x8000, 0, 9000]);
    assert!(matches!(
        host.dispatch_with_packets(Service::Idle, &mut timing, u64::from),
        Ok(Some(_))
    ));
    queue(&mut host, &[0x0104, 0]);
    let before = (host.clone(), timing.clone());
    assert_eq!(
        host.dispatch_with_packets(Service::Idle, &mut timing, unexpected_stamp),
        Err(HostError::PacketStampsFull)
    );
    assert_eq!((&host, &timing), (&before.0, &before.1));

    let mut video = Video::new();
    video.push(&INTRA_STREAM[..29]);
    video.push(&INTRA_STREAM[12..]);
    let mut step = |host: &mut Host<2>, timing: &mut PacketTiming<1>, count| {
        let clock = ReferenceClock::from_count(count);
        host.decode_with_packets(&mut video, Reference::Later, &clock, timing)
    };
    assert_eq!(step(&mut host, &mut timing, 0), Step::Sequence);
    assert!(matches!(
        step(&mut host, &mut timing, 0),
        Step::Picture { .. }
    ));
    let packet = host
        .dispatch_with_packets(Service::PictureDecoded, &mut timing, u64::from)
        .unwrap()
        .unwrap();
    assert_eq!(packet.opcode, Opcode::NewPacket);
    let mask = host
        .dispatch_with_packets(Service::Paused, &mut timing, unexpected_stamp)
        .unwrap()
        .unwrap();
    assert_eq!(mask.opcode, Opcode::SetInterruptMask);
    host.publish_interrupt();
    host.write(0x88, STATUS).unwrap();
    assert_eq!(host.read(0x8c), Ok(picture));
    host.write(0x8c, 0).unwrap();
    host.write(0x90, 0x80).unwrap();
    assert_eq!(
        step(&mut host, &mut timing, 5999),
        Step::Deferred { stream_offset: 29 }
    );
    assert!(matches!(
        step(&mut host, &mut timing, 6000),
        Step::Picture { .. }
    ));
    host.publish_interrupt();
    assert!(!host.interrupt_asserted());
}
