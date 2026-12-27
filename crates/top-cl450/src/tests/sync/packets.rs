// SPDX-License-Identifier: MPL-2.0
//! Packet association at the synchronized decode boundary (U-3750).

use super::{B, END, INTRA_STREAM, P, running};
use crate::{Host, PacketTiming, ReferenceClock};
use top_mpeg1::{PictureKind, Reference, Skip, Step, Video};

fn decode<const N: usize>(
    host: &mut Host<2>,
    video: &mut Video,
    timing: &mut PacketTiming<N>,
    count: u64,
) -> Step {
    let clock = ReferenceClock::from_count(count);
    host.decode_with_packets(video, Reference::Later, u16::MAX, &clock, timing)
}

#[test]
fn split_start_uses_the_first_byte_and_retries_keep_the_same_stamp() {
    for split in 12..=16 {
        let mut host = running();
        let mut video = Video::new();
        let mut timing = PacketTiming::<2>::default();
        assert!(timing.new_packet(split, Some(4001)));
        assert!(timing.new_packet(34 - split, Some(8001)));
        let mut step = |video: &mut Video, count| decode(&mut host, video, &mut timing, count);
        video.push(&INTRA_STREAM[..usize::from(split)]);
        if split == 16 {
            assert_eq!(step(&mut video, 0), Step::Sequence);
        }
        assert_eq!(step(&mut video, 0), Step::NeedInput);
        video.push(&INTRA_STREAM[usize::from(split)..]);
        if split < 16 {
            assert_eq!(step(&mut video, 0), Step::Sequence);
        }
        let target = if split == 12 { 8001 } else { 4001 };
        for _ in 0..2 {
            assert_eq!(
                step(&mut video, target - 3001),
                Step::Deferred { stream_offset: 12 }
            );
        }
        assert!(matches!(
            step(&mut video, target - 3000),
            Step::Picture { .. }
        ));
    }
}

#[test]
fn only_the_first_picture_uses_the_stamp_and_a_late_b_costs_one_period() {
    let mut host = running();
    let mut video = Video::new();
    let mut timing = PacketTiming::<1>::default();
    assert!(timing.new_packet(78, Some(0)));
    video.push(&INTRA_STREAM[..29]);
    video.push(&P);
    video.push(&B);
    let mut second = B;
    second[5] = 0x9f;
    video.push(&second);
    video.push(&END);
    let mut step = |count| decode(&mut host, &mut video, &mut timing, count);
    assert_eq!(step(0), Step::Sequence);
    assert!(matches!(step(0), Step::Picture { .. }));
    // At 25 pictures/s the decode targets are 0, 3600, 7200 and 10800.
    assert_eq!(step(599), Step::Deferred { stream_offset: 29 });
    assert!(matches!(step(600), Step::Picture { .. }));
    assert_eq!(
        step(10_201),
        Step::Skipped {
            stream_offset: 44,
            reason: Skip::DiscardedB,
        }
    );
    assert!(matches!(step(10_201), Step::Picture { shows: true, .. }));
    assert_eq!(video.shown().unwrap().info.stream_offset, 59);
}

#[test]
fn packet_without_a_start_expires_and_queue_backpressure_preserves_offsets() {
    let mut host = running();
    let mut video = Video::new();
    let mut timing = PacketTiming::<1>::default();
    assert!(timing.new_packet(12, Some(9000)));
    assert!(timing.new_packet(17, None));
    assert!(!timing.new_packet(15, Some(3001)));
    video.push(&INTRA_STREAM[..29]);
    assert_eq!(
        decode(&mut host, &mut video, &mut timing, 0),
        Step::Sequence
    );
    assert!(timing.new_packet(15, Some(3001)));
    video.push(&P);
    video.push(&END);
    assert!(matches!(
        decode(&mut host, &mut video, &mut timing, 0),
        Step::Picture { .. }
    ));
    assert_eq!(
        decode(&mut host, &mut video, &mut timing, 0),
        Step::Deferred { stream_offset: 29 }
    );
}

#[test]
fn a_rejected_picture_uses_its_stamp_even_before_the_timing_callback() {
    let mut host = running();
    let mut video = Video::new();
    let mut timing = PacketTiming::<1>::default();
    assert!(timing.new_packet(55, Some(100)));
    video.push(&INTRA_STREAM[..29]);
    video.push(&[0, 0, 1, 0xb4]);
    video.push(&INTRA_STREAM[12..]);
    let mut step = |count| decode(&mut host, &mut video, &mut timing, count);
    assert_eq!(step(0), Step::Sequence);
    assert_eq!(
        step(0),
        Step::Skipped {
            stream_offset: 12,
            reason: Skip::DamagedPicture(PictureKind::Intra),
        }
    );
    assert_eq!(step(699), Step::Deferred { stream_offset: 33 });
    assert!(matches!(step(700), Step::Picture { .. }));
}

#[test]
fn fractional_periods_carry_across_wrap_until_an_explicit_stamp() {
    let mut host = running();
    let mut video = Video::new();
    let mut timing = PacketTiming::<2>::default();
    let mut header = INTRA_STREAM;
    header[7] = 0x11; // 24000/1001 pictures/s, 3753.75 ticks per picture.
    video.push(&header[..12]);
    for _ in 0..6 {
        video.push(&INTRA_STREAM[12..29]);
    }
    video.push(&END);
    assert!(timing.new_packet(29, Some((1 << 33) - 100)));
    assert!(timing.new_packet(68, None));
    assert!(timing.new_packet(21, Some(20_000)));
    let mut step = |count| decode(&mut host, &mut video, &mut timing, count);
    assert_eq!(step(0), Step::Sequence);
    assert!(matches!(step(0), Step::Picture { .. }));
    for (offset, target) in [
        (29, 3653),
        (46, 7407),
        (63, 11_161),
        (80, 14_915),
        (97, 20_000),
    ] {
        assert_eq!(
            step(target - 3001),
            Step::Deferred {
                stream_offset: offset
            }
        );
        assert!(matches!(step(target - 3000), Step::Picture { .. }));
    }
}

#[test]
fn end_clears_the_prediction_and_preserves_a_future_stamp() {
    let mut host = running();
    let mut video = Video::new();
    let mut timing = PacketTiming::<2>::default();
    assert!(timing.new_packet(34, Some(0)));
    assert!(timing.new_packet(29, None));
    assert!(timing.new_packet(19, Some(6000)));
    video.push(&INTRA_STREAM);
    video.push(&INTRA_STREAM[..29]);
    video.push(&P);
    video.push(&END);
    let mut step = || decode(&mut host, &mut video, &mut timing, 0);
    assert_eq!(step(), Step::Sequence);
    assert!(matches!(step(), Step::Picture { .. }));
    assert_eq!(step(), Step::Flush);
    assert_eq!(step(), Step::End);
    assert_eq!(step(), Step::Sequence);
    assert!(matches!(step(), Step::Picture { .. }));
    assert_eq!(step(), Step::Deferred { stream_offset: 63 });
}

#[test]
fn reserved_rate_allows_explicit_targets_but_cannot_supply_a_period() {
    let mut host = running();
    let mut video = Video::new();
    let mut timing = PacketTiming::<1>::default();
    assert!(timing.new_packet(0, Some(0)));
    assert!(timing.new_packet(48, Some(4000)));
    let mut stream = INTRA_STREAM;
    stream[7] = 0x1f;
    video.push(&stream[..29]);
    video.push(&P);
    video.push(&END);
    let mut step = |count| decode(&mut host, &mut video, &mut timing, count);
    assert_eq!(step(0), Step::Sequence);
    assert_eq!(step(0), Step::Deferred { stream_offset: 12 });
    assert!(matches!(step(1000), Step::Picture { .. }));
    assert!(matches!(step(1000), Step::Picture { .. }));
}
