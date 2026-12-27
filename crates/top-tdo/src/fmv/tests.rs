// SPDX-License-Identifier: MPL-2.0
//! Portfolio write protocol (note 1) and explicit transfer events (U-3752).

use super::{VIDEO_INTERRUPT_STATUS, VideoInput};
use top_cl450::{Acceptance, CodedInput, Host, PacketTiming, ReferenceClock, Service};
use top_clio::{Clio, ClioRevision, ClioStandard, ClioWriteOutcome};
use top_mpeg1::{PictureKind, Reference, Step, Video};

#[test]
fn video_skip_bits_select_only_the_outer_halfwords_before_cmem_swap() {
    let words = [[0, 1, 2, 3], [4, 5, 6, 7], [8, 9, 10, 11]];
    for (control, first, end) in [
        (0x0180_0080, 0_u8, 12_u8), // Audio skips only.
        (0x0040_0080, 2, 12),
        (0x0020_0080, 0, 10),
        (0x0060_0080, 2, 10),
    ] {
        let mut bridge = VideoInput::default();
        assert_eq!(bridge.start(control, 8), Some(u32::from(end - first)));
        for word in words {
            assert!(bridge.active());
            assert!(bridge.push(word));
        }
        assert!(!bridge.active());
        assert!(!bridge.push([0; 4]));
        let mut chip = CodedInput::new(0x20);
        let mut expected = CodedInput::new(0x20);
        for byte in (first..end).step_by(2) {
            assert!(bridge.transfer(&mut chip));
            assert!(expected.push([byte, byte + 1]));
        }
        assert!(!bridge.transfer(&mut chip));
        assert_eq!(chip, expected);
    }
}

#[test]
fn rejected_video_dma_starts_preserve_the_transfer_and_queued_data() {
    let mut bridge = VideoInput::default();
    assert!(!bridge.push([0; 4]));
    assert_eq!(bridge.start(0x0020_0080, 0), Some(2));
    assert!(bridge.push([1, 2, 3, 4]));
    let before = bridge.clone();
    for (control, length) in [
        (0x40, 0), // Video output only.
        (0x80, 2),
        (0x80, 0x8000_0000), // Negative, even though adding four would fit.
        (0x80, 0xffff_fff8),
        (0x80, 0xffff_fffc),
        (0x0060_0080, 0), // Both halves of the only word skipped.
    ] {
        assert_eq!(bridge.start(control, length), None);
        assert_eq!(bridge, before);
    }
    assert_eq!(bridge.start(0x0040_0080, 0), Some(2));
    let active = bridge.clone();
    assert_eq!(bridge.start(0x80, 4), None);
    assert_eq!(bridge, active);
    assert!(bridge.push([5, 6, 7, 8]));
    let mut chip = CodedInput::new(0);
    let mut expected = CodedInput::new(0);
    for pair in [[1, 2], [7, 8]] {
        assert!(bridge.transfer(&mut chip));
        assert!(expected.push(pair));
    }
    assert_eq!(chip, expected);
}

#[test]
fn video_dma_retries_whole_beats_across_fifo_wrap_and_chip_stalls() {
    let mut bridge = VideoInput::default();
    let mut chip = CodedInput::new(0);
    let mut expected = CodedInput::new(0);
    for n in 0..16 {
        assert!(chip.push([n; 2]));
        assert!(expected.push([n; 2]));
    }
    assert_eq!(bridge.start(0x80, 12), Some(16));
    for n in (16..32).step_by(4) {
        assert!(bridge.push([n, n + 1, n + 2, n + 3]));
    }
    // Both FIFOs are full. Starting another DMA cannot flush the first.
    assert_eq!(bridge.start(0x0060_0080, 8), Some(8));
    let full = bridge.clone();
    assert!(!bridge.transfer(&mut chip));
    assert_eq!(chip, expected);
    assert!(!bridge.push([0xff, 0xff, 32, 33]));
    assert_eq!(bridge, full);

    let mut video = Video::new();
    let mut reference = Video::new();
    for byte in (16..40).step_by(2) {
        assert!(chip.transfer(&mut video));
        assert!(expected.transfer(&mut reference));
        assert!(bridge.transfer(&mut chip));
        assert!(expected.push([byte, byte + 1]));
        assert_eq!(chip, expected);
        match byte {
            16 => assert!(bridge.push([0xff, 0xff, 32, 33])),
            18 => {
                let before = bridge.clone();
                assert!(!bridge.push([34, 35, 36, 37]));
                assert_eq!(bridge, before);
            }
            20 => assert!(bridge.push([34, 35, 36, 37])),
            22 => assert!(bridge.push([38, 39, 0xff, 0xff])),
            _ => {}
        }
    }
    assert!(!bridge.active());
    assert!(!bridge.transfer(&mut chip));
}

// Portfolio's pin-first acknowledgement (note 5). Only the decoder
// drives PDINT in this fixture. Clearing a CLIO edge cannot silence it.
fn service_video_interrupt(host: &mut Host<1>, clio: &mut Clio, expected: u16) {
    host.publish_interrupt();
    clio.set_pdint(host.interrupt_asserted());
    assert_eq!(clio.int1_pending_effective(), 1 << 2);
    assert_eq!(clio.write_word(0x64, 1 << 2), ClioWriteOutcome::Done);
    assert!(clio.fiq_asserted());
    host.write(0x88, 10).unwrap();
    assert_eq!(host.read(0x8c), Ok(expected));
    let control = host.read(0x90).unwrap();
    assert_eq!(control & 0x80, 0);
    host.write(0x90, control | 0x80).unwrap();
    clio.set_pdint(host.interrupt_asserted());
    assert!(!clio.fiq_asserted());
    assert_eq!(host.read(0x8c), Ok(expected));
    host.write(0x8c, 0).unwrap();
}

#[test]
fn aligned_video_packets_preserve_a_split_picture_start_and_its_target() {
    // Synthetic MPEG-1, 16 × 16 at 25 Hz. The second packet contains
    // just the first two bytes of the I picture's start code. Nonzero
    // bytes outside the payload would break the code or shift its offset.
    let header: &[u8] = &[
        0xaa, 0xbb, 0, 0, 1, 0xb3, 1, 0, 0x10, 0x13, 0xff, 0xff, 0xe0, 0xa0, 0xcc, 0xdd,
    ];
    let prefix: &[u8] = &[0xaa, 0xbb, 0, 0];
    let rest: &[u8] = &[
        1, 0, 0, 0x0f, 0xff, 0xf8, // Rest of picture header.
        0, 0, 1, 1, 0x0b, 0x34, 0xa5, 0x22, 0x20, // One macroblock.
        0, 0, 0, 0, 0, 1, 0xb7, 0xcc, 0xdd, // Stuffing, sequence end and DMA padding.
    ];
    let packets = [
        (12, 0, 0x0060_0080, header),
        (2, 9000, 0x0040_0080, prefix),
        (22, 0, 0x0020_0080, rest),
    ];
    let mut bridge = VideoInput::default();
    let mut host = Host::<1>::after_load([0; 16], VIDEO_INTERRUPT_STATUS, 0x42).unwrap();
    host.program_ready();
    let mut timing = PacketTiming::<1>::default();
    let mut chip = CodedInput::new(0);
    let mut video = Video::new();
    for (length, pts, control, bytes) in packets {
        host.write(0x88, 0).unwrap();
        let flags = if pts == 0 { 0 } else { 0x8000 };
        for word in [0x0408, length, flags, 0, pts] {
            host.write(0x8c, word).unwrap();
        }
        host.write(0x56, 1).unwrap();
        assert_eq!(host.accept(), Ok(Acceptance::Queued));
        let command = host
            .dispatch_with_packets(Service::Idle, &mut timing, u64::from)
            .unwrap()
            .unwrap();
        let register = u32::try_from(bytes.len() - 4).unwrap();
        assert_eq!(
            bridge.start(control, register),
            Some(u32::from(command.words[1]))
        );
        for word in bytes.chunks_exact(4) {
            assert!(bridge.push(word.try_into().unwrap()));
            while bridge.transfer(&mut chip) {
                assert!(chip.transfer(&mut video));
            }
        }
        assert!(!bridge.active());
    }
    assert_eq!(video.buffered(), 36);
    let mut step = |host: &mut Host<1>, video: &mut Video, count| {
        let clock = ReferenceClock::from_count(count);
        host.decode_with_packets(video, Reference::Earlier, &clock, &mut timing)
    };
    assert_eq!(step(&mut host, &mut video, 5999), Step::Sequence);
    assert_eq!(
        step(&mut host, &mut video, 5999),
        Step::Deferred { stream_offset: 12 }
    );
    host.publish_interrupt();
    assert!(!host.interrupt_asserted());
    let Step::Picture {
        decoded,
        shows: false,
    } = step(&mut host, &mut video, 6000)
    else {
        panic!("expected the delayed intra frame");
    };
    assert_eq!(decoded.kind, PictureKind::Intra);
    assert_eq!(decoded.stream_offset, 12);
    assert_eq!(decoded.concealed, 0);
    let mut clio = Clio::power_on(ClioRevision::Green, ClioStandard::Ntsc);
    assert_eq!(clio.write_word(0x68, 1 << 2), ClioWriteOutcome::Done);
    service_video_interrupt(&mut host, &mut clio, 1 << 6);
    assert_eq!(step(&mut host, &mut video, 6000), Step::Flush);
    let frame = host.present(&video).unwrap();
    assert_eq!(frame.info, decoded);
    assert_eq!(frame.luma, [129; 256]);
    assert_eq!(frame.cb, [128; 64]);
    assert_eq!(frame.cr, [128; 64]);
    service_video_interrupt(&mut host, &mut clio, 1 << 1);
    assert_eq!(step(&mut host, &mut video, 6000), Step::End);
    host.publish_interrupt();
    assert!(!host.interrupt_asserted());
    assert_eq!(video.stream_offset(), 36);
    assert_eq!(video.buffered(), 0);
}
