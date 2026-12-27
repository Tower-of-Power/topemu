// SPDX-License-Identifier: MPL-2.0
//! Synthetic transactions against the protocol in crate notes 1–8.
//! Status slot 12 and queue depth two are test inputs only (U-3748).

use top_mpeg1::{PictureKind, Reference, Skip, Step, Video};

use crate::{
    Acceptance, CODED_CAPACITY, CodedInput, Decision, Host, HostError, Opcode, ReferenceClock,
    Service,
};

const STATUS: u16 = 12;

mod mask;
mod new_packet;
mod sync;

fn running() -> Host<2> {
    running_with_mask(u16::MAX)
}

fn running_with_mask(mask: u16) -> Host<2> {
    let mut host = Host::after_load([0; 16], STATUS, mask).unwrap();
    host.program_ready();
    host
}

fn submit<const N: usize>(host: &mut Host<N>, words: &[u16]) {
    assert_eq!(host.read(0x56), Ok(0));
    host.write(0x88, 0).unwrap();
    for &word in words {
        host.write(0x8c, word).unwrap();
    }
    host.write(0x56, 1).unwrap();
}

#[test]
fn ready_and_acceptance_require_program_events() {
    let mut host = Host::<2>::after_load([0; 16], STATUS, 0).unwrap();
    host.write(0x88, 15).unwrap();
    host.write(0x8c, 0xbeef).unwrap();
    host.write(0x88, 15).unwrap();
    assert_eq!(host.read(0x8c), Ok(0xbeef));
    assert_eq!(host.write(0x56, 1), Err(HostError::NotReady));
    assert_eq!(host.read(0x8c), Ok(0xbeef));
    host.program_ready();
    assert_eq!(host.read(0x8c), Ok(0));

    submit(&mut host, &[0x0103, 2048]);
    assert_eq!(host.read(0x56), Ok(1));
    assert_eq!(host.write(0x56, 1), Err(HostError::Busy));
    assert_eq!(host.read(0x56), Ok(1));
    assert_eq!(host.dispatch(Service::Idle), None);
    assert_eq!(host.accept(), Ok(Acceptance::Queued));
    assert_eq!(host.read(0x56), Ok(0));
    assert_eq!(host.accept(), Err(HostError::NoCommand));
    assert_eq!(host.dispatch(Service::Idle).unwrap().words[1], 2048);
}

#[test]
fn only_data_writes_increment_and_invalid_access_does_not_alias() {
    for status in [0, 1, 2, 3, 4, 16] {
        assert!(Host::<2>::after_load([0; 16], status, 0).is_none());
    }
    assert!(Host::<2>::after_load([0; 16], 5, 0).is_some());
    let mut host = running();
    assert_eq!(host.read(0x8c), Err(HostError::UnsupportedAccess));
    assert_eq!(host.write(0x8c, 1), Err(HostError::UnsupportedAccess));
    assert_eq!(host.read(0x55), Err(HostError::UnsupportedAccess));
    assert_eq!(host.write(0x55, 1), Err(HostError::UnsupportedAccess));
    host.write(0x88, 0).unwrap();
    host.write(0x8c, 0x1234).unwrap();
    host.write(0x8c, 0x5678).unwrap();
    host.write(0x88, 1).unwrap();
    assert_eq!(host.read(0x8c), Ok(0x5678));
    assert_eq!(host.read(0x8c), Ok(0x5678));
    assert_eq!(host.write(0x88, 16), Err(HostError::UnsupportedAccess));
    assert_eq!(host.read(0x8c), Ok(0x5678));
    host.write(0x88, 15).unwrap();
    host.write(0x8c, 0xffff).unwrap();
    assert_eq!(host.write(0x8c, 0), Err(HostError::UnsupportedAccess));
    assert_eq!(host.read(0x8c), Err(HostError::UnsupportedAccess));
    host.write(0x88, 0).unwrap();
    assert_eq!(host.read(0x8c), Ok(0x1234));
}

#[test]
fn standard_commands_follow_their_documented_service_paths() {
    let mut host = running();
    for (code, opcode) in [
        (0x000a, Opcode::Scan),
        (0x000b, Opcode::SingleStep),
        (0x000c, Opcode::DisplayStill),
        (0x000d, Opcode::Play),
        (0x000e, Opcode::Pause),
        (0x0103, Opcode::SetThreshold),
        (0x0104, Opcode::SetInterruptMask),
        (0x0105, Opcode::SetVideoFormat),
        (0x0109, Opcode::SlowMotion),
        (0x0111, Opcode::SetColorMode),
        (0x030f, Opcode::SetBlank),
        (0x0406, Opcode::SetWindow),
        (0x0407, Opcode::SetBorder),
        (0x0408, Opcode::NewPacket),
    ] {
        submit(&mut host, &[code]);
        assert_eq!(host.accept(), Ok(Acceptance::Queued));
        assert_eq!(host.dispatch(Service::Idle).unwrap().opcode, opcode);
    }

    let mut host = Host::<0>::after_load([0; 16], STATUS, 0).unwrap();
    host.program_ready();
    for (code, opcode) in [
        (0x8000, Opcode::Reset),
        (0x8001, Opcode::InquireBufferFullness),
        (0x8102, Opcode::FlushBitstream),
        (0x8312, Opcode::AccessScr),
    ] {
        submit(&mut host, &[code]);
        let Ok(Acceptance::Immediate(command)) = host.accept() else {
            panic!("immediate command {code:#06x} needed queue space");
        };
        assert_eq!(command.opcode, opcode);
    }
    assert_eq!(host.dispatch(Service::Idle), None);
    submit(&mut host, &[0x000d]);
    assert_eq!(host.accept(), Err(HostError::QueueFull));
}

#[test]
fn immediate_commands_bypass_a_full_queue_without_changing_its_arguments() {
    let mut host = running();
    submit(&mut host, &[0x0408, 1, 2, 3, 4]);
    assert_eq!(host.accept(), Ok(Acceptance::Queued));
    submit(&mut host, &[0x000d]);
    assert_eq!(host.accept(), Ok(Acceptance::Queued));
    submit(&mut host, &[0x8312, 7, 8, 9]);
    let Ok(Acceptance::Immediate(scr)) = host.accept() else {
        panic!("AccessSCR must bypass both queued commands");
    };
    assert_eq!(scr.opcode, Opcode::AccessScr);
    assert_eq!(&scr.words[1..4], &[7, 8, 9]);
    assert_eq!(host.read(0x56), Ok(0));
    assert_eq!(host.dispatch(Service::Decoding), None);
    let packet = host.dispatch(Service::PictureDecoded).unwrap();
    assert_eq!(packet.opcode, Opcode::NewPacket);
    assert_eq!(&packet.words[1..5], &[1, 2, 3, 4]);
    assert_eq!(host.dispatch(Service::Decoding), None);
    assert_eq!(host.dispatch(Service::Paused).unwrap().opcode, Opcode::Play);
    assert_eq!(host.dispatch(Service::Idle), None);
}

#[test]
fn failed_acceptance_keeps_the_request_live() {
    let mut host = running();
    for _ in 0..2 {
        submit(&mut host, &[0x000b]);
        assert_eq!(host.accept(), Ok(Acceptance::Queued));
    }
    submit(&mut host, &[0x000e]);
    assert_eq!(host.accept(), Err(HostError::QueueFull));
    assert_eq!(host.read(0x56), Ok(1));
    assert_eq!(
        host.dispatch(Service::Idle).unwrap().opcode,
        Opcode::SingleStep
    );
    assert_eq!(host.accept(), Ok(Acceptance::Queued));
    assert_eq!(
        host.dispatch(Service::Idle).unwrap().opcode,
        Opcode::SingleStep
    );
    assert_eq!(host.dispatch(Service::Idle).unwrap().opcode, Opcode::Pause);
    submit(&mut host, &[0xffff]);
    assert_eq!(host.accept(), Err(HostError::UnknownOpcode(0xffff)));
    assert_eq!(host.read(0x56), Ok(1));
}

#[test]
fn status_can_be_acknowledged_without_releasing_a_pending_command() {
    let mut host = Host::<2>::after_load([0; 16], STATUS, 1 << 10).unwrap();
    host.signal(1 << 10);
    host.publish_interrupt();
    assert!(!host.interrupt_asserted());
    host.program_ready();
    submit(&mut host, &[0x0103, 512]);
    host.publish_interrupt();
    assert!(host.interrupt_asserted());
    for address in [0, 1] {
        host.write(0x88, address).unwrap();
        assert_eq!(host.write(0x8c, 0), Err(HostError::Busy));
    }
    host.write(0x88, STATUS).unwrap();
    assert_eq!(host.read(0x8c), Ok(1 << 10));
    host.write(0x8c, 0).unwrap();
    host.write(0x90, 0x80).unwrap();
    assert!(!host.interrupt_asserted());
    assert_eq!(host.read(0x56), Ok(1));
    assert_eq!(host.accept(), Ok(Acceptance::Queued));
    let command = host.dispatch(Service::Idle).unwrap();
    assert_eq!(&command.words[..2], &[0x0103, 512]);
}

#[test]
fn interrupt_batches_survive_status_read_clear_and_acknowledgement() {
    let mut host = running();
    host.write(0x88, STATUS).unwrap();
    host.signal(0xf080); // Reserved bits only.
    host.publish_interrupt();
    assert!(!host.interrupt_asserted());
    host.signal(1 << 9); // Sequence header.
    host.publish_interrupt();
    assert!(host.interrupt_asserted());
    assert_eq!(host.read(0x8c), Ok(1 << 9));
    host.signal(1 << 6); // Picture decoded.
    host.publish_interrupt();
    assert_eq!(host.read(0x8c), Ok(1 << 9));
    assert_eq!(host.write(0x90, 0), Err(HostError::UnsupportedAccess));
    assert_eq!(host.read(0x90), Ok(0));
    host.write(0x8c, 0).unwrap();
    host.signal(1 << 6 | 1 << 1); // Duplicate plus picture shown.
    host.publish_interrupt();
    assert!(host.interrupt_asserted());
    host.write(0x88, STATUS).unwrap();
    assert_eq!(host.read(0x8c), Ok(0));
    assert_eq!(host.read(0x90), Ok(0));
    host.write(0x90, 0x80).unwrap();
    assert_eq!(host.read(0x90), Ok(0x80));
    assert!(!host.interrupt_asserted());
    host.publish_interrupt();
    assert!(host.interrupt_asserted());
    assert_eq!(host.read(0x8c), Ok(0x42));
    host.write(0x8c, 0).unwrap();
    host.write(0x90, 0x80).unwrap();
    host.publish_interrupt();
    assert!(!host.interrupt_asserted());
}

#[test]
fn releasing_the_pin_before_clearing_underflow_preserves_the_next_batch() {
    // Portfolio leaves the status word occupied until more input is sent
    // (note 16). Exercise this with a command waiting for acceptance.
    let mut host = running();
    host.signal(1 << 8);
    assert_eq!(host.read(0x90), Ok(0x80));
    host.publish_interrupt();
    submit(&mut host, &[0x0103, 512]);
    host.write(0x88, STATUS).unwrap();
    assert_eq!(host.read(0x8c), Ok(1 << 8));
    assert_eq!(host.read(0x90), Ok(0));
    host.signal(1 << 6);
    host.write(0x90, 0x80).unwrap();
    assert!(!host.interrupt_asserted());
    host.signal(1 << 1);
    host.publish_interrupt();
    assert_eq!(host.read(0x90), Ok(0x80));
    assert_eq!(host.read(0x8c), Ok(1 << 8));
    host.write(0x8c, 0).unwrap();
    assert!(!host.interrupt_asserted());
    host.publish_interrupt();
    assert!(host.interrupt_asserted());
    host.write(0x88, STATUS).unwrap();
    assert_eq!(host.read(0x8c), Ok(0x42));
    assert_eq!(host.read(0x56), Ok(1));
    assert_eq!(host.accept(), Ok(Acceptance::Queued));
    assert_eq!(host.dispatch(Service::Idle).unwrap().words[1], 512);
}

#[test]
fn dram_backpressure_and_fifo_dma_are_independent() {
    static PADDING: [u8; 47_103] = [0; 47_103];
    let mut fifo = CodedInput::new(0);
    let mut video = Video::new();
    assert!(!fifo.dma_request(false));
    assert!(fifo.dma_request(true));
    assert!(!fifo.transfer(&mut video));
    assert_eq!(CODED_CAPACITY, 47_104);
    assert_eq!(video.push(&PADDING), 47_103);
    for space in (1..=16).rev() {
        assert_eq!(fifo.space(), space);
        assert!(fifo.push([1, 2]));
        assert!(!fifo.transfer(&mut video));
    }
    assert_eq!(video.buffered(), 47_103);
    assert!(!fifo.dma_request(true));
    assert!(!fifo.push([3, 4]));
    // Searching for the next start code consumes the padding.
    assert_eq!(video.step(), Step::NeedInput);
    assert!(fifo.transfer(&mut video));
    assert_eq!(fifo.space(), 1);
    assert!(fifo.dma_request(true));
    assert!(!fifo.dma_request(false));
    let refill = CODED_CAPACITY - video.buffered() - 2;
    assert_eq!(video.push(&PADDING[..refill]), refill);
    assert!(fifo.transfer(&mut video));
    assert_eq!(video.buffered(), CODED_CAPACITY);
    assert!(!fifo.transfer(&mut video));
    assert!(fifo.dma_request(true));
}

// ISO/IEC 11172-2. One 16x16 macroblock, first luma DC difference +1,
// all other differences zero, no AC coefficients. Pad the last word.
const INTRA_STREAM: [u8; 34] = [
    0, 0, 1, 0xb3, 1, 0, 0x10, 0x13, 0xff, 0xff, 0xe0, 0xa0, // sequence
    0, 0, 1, 0, 0, 0x0f, 0xff, 0xf8, // I picture
    0, 0, 1, 1, 0x0b, 0x34, 0xa5, 0x22, 0x20, // slice
    0, 0, 1, 0xb7, 0, // sequence end
];

#[test]
fn coded_port_delivers_a_synthetic_intra_picture_across_fifo_wrap() {
    let stream = INTRA_STREAM;
    for control in [0, 0x20] {
        let mut fifo = CodedInput::new(control);
        let mut video = Video::new();
        for pair in stream.chunks_exact(2) {
            if !fifo.dma_request(true) {
                assert!(fifo.transfer(&mut video));
            }
            let word = if control == 0 {
                [pair[0], pair[1]]
            } else {
                [pair[1], pair[0]]
            };
            assert!(fifo.push(word));
        }
        assert_eq!(video.buffered(), 2);
        while fifo.transfer(&mut video) {}
        assert_eq!(video.buffered(), stream.len());
        assert_eq!(video.step(), Step::Sequence);
        let Step::Picture {
            decoded,
            shows: false,
        } = video.step()
        else {
            panic!("expected a delayed reference picture");
        };
        assert_eq!(decoded.kind, PictureKind::Intra);
        assert_eq!(decoded.concealed, 0);
        assert_eq!(video.step(), Step::Flush);
        let picture = video.shown().unwrap();
        assert_eq!(picture.luma, &[129; 256]);
        assert_eq!(picture.cb, &[128; 64]);
        assert_eq!(picture.cr, &[128; 64]);
        assert_eq!(video.step(), Step::End);
    }
}

#[test]
fn coded_sequence_error_waits_for_the_marker_and_interrupt_service() {
    let mut host = running();
    let mut fifo = CodedInput::new(0);
    let mut video = Video::new();
    let mut stream = INTRA_STREAM;
    stream[32] = 0xb4; // Error immediately after a complete, decodable slice.
    for pair in stream[..32].chunks_exact(2) {
        assert!(fifo.push([pair[0], pair[1]]));
    }
    while fifo.transfer(&mut video) {}
    host.write(0x88, STATUS).unwrap();
    let decode = |host: &mut Host<2>, video: &mut Video| host.decode(video, Reference::Later);
    assert_eq!(decode(&mut host, &mut video), Step::Sequence);
    assert_eq!(decode(&mut host, &mut video), Step::NeedInput);
    assert!(!host.interrupt_asserted());
    host.publish_interrupt();
    assert_eq!(host.read(0x8c), Ok(1 << 9));
    assert!(fifo.push([stream[32], stream[33]]));
    assert!(fifo.transfer(&mut video));
    assert_eq!(
        decode(&mut host, &mut video),
        Step::Skipped {
            reason: Skip::DamagedPicture(PictureKind::Intra),
            stream_offset: 12,
        }
    );
    assert!(video.shown().is_none());
    assert_eq!(video.buffered(), 1);
    host.publish_interrupt();
    assert_eq!(host.read(0x8c), Ok(1 << 9));
    host.write(0x8c, 0).unwrap();
    host.write(0x90, 0x80).unwrap();
    assert!(!host.interrupt_asserted());
    host.publish_interrupt();
    host.write(0x88, STATUS).unwrap();
    assert_eq!(host.read(0x8c), Ok(1));
    assert!(host.interrupt_asserted());
}

#[test]
fn recovery_respects_event_enables_and_leaves_playback_commands_queued() {
    let mut host = running_with_mask((1 << 6) | (1 << 5));
    submit(&mut host, &[0x000e]); // Pause at the next successful decode.
    assert_eq!(host.accept(), Ok(Acceptance::Queued));
    let mut video = Video::new();
    video.push(&INTRA_STREAM[..20]); // I header with no slice.
    video.push(&[0, 0, 1, 0, 0, 0x57, 0xff, 0xf8, 0x80]); // P without a reference.
    video.push(&INTRA_STREAM[12..]);
    let decode = |host: &mut Host<2>, video: &mut Video| host.decode(video, Reference::Earlier);
    assert_eq!(decode(&mut host, &mut video), Step::Sequence);
    assert!(matches!(
        decode(&mut host, &mut video),
        Step::Skipped {
            reason: Skip::DamagedPicture(PictureKind::Intra),
            ..
        }
    ));
    assert!(matches!(
        decode(&mut host, &mut video),
        Step::Skipped {
            reason: Skip::MissingReference,
            ..
        }
    ));
    host.publish_interrupt();
    assert!(!host.interrupt_asserted());
    assert!(matches!(
        decode(&mut host, &mut video),
        Step::Picture { shows: false, .. }
    ));
    assert_eq!(
        host.dispatch(Service::PictureDecoded).unwrap().opcode,
        Opcode::Pause
    );
    assert_eq!(decode(&mut host, &mut video), Step::Flush);
    assert_eq!(video.shown().unwrap().luma, [129; 256]);
    assert_eq!(decode(&mut host, &mut video), Step::End);
    assert_eq!(decode(&mut host, &mut video), Step::NeedInput);
    assert!(!host.interrupt_asserted());
    host.publish_interrupt();
    host.write(0x88, STATUS).unwrap();
    assert_eq!(host.read(0x8c), Ok((1 << 6) | (1 << 5)));
}

#[test]
fn rejected_sequence_size_does_not_activate_the_startup_format() {
    let mut host = running();
    let mut video = Video::new();
    let mut stream = INTRA_STREAM;
    stream[4] = 0; // Width zero.
    video.push(&stream);
    for (reason, stream_offset) in [(Skip::UnsupportedSize, 0), (Skip::NoSequence, 12)] {
        assert_eq!(
            host.decode(&mut video, Reference::Later),
            Step::Skipped {
                reason,
                stream_offset
            }
        );
        assert!(video.sequence().is_none());
    }
    host.publish_interrupt();
    assert!(!host.interrupt_asserted());
    assert_eq!(host.decode(&mut video, Reference::Later), Step::End);
    assert_eq!(video.sequence().unwrap().macroblocks(), (22, 15));
}

#[test]
fn clock_retains_fractional_ticks_across_wrap_and_split_advances() {
    let mut clock = ReferenceClock::from_count((1 << 33) - 1);
    clock.advance(443);
    assert_eq!(clock.count(), (1 << 33) - 1);
    clock.advance(1);
    assert_eq!(clock.count(), 0);
    let mut other = clock;
    clock.advance(u64::MAX);
    other.advance(u64::MAX - 444);
    other.advance(444);
    assert_eq!(other, clock);
    assert_eq!(clock.count(), (u64::MAX / 444) % (1 << 33));
}

#[test]
fn only_late_b_pictures_are_skipped_and_the_window_is_inclusive() {
    let period = 1 << 33;
    let clock = ReferenceClock::from_count(0);
    for kind in [
        PictureKind::Intra,
        PictureKind::Predicted,
        PictureKind::Bidirectional,
    ] {
        assert_eq!(clock.decision(None, kind), Decision::Decode);
        for target in [period - 3000, 0, 3000] {
            assert_eq!(clock.decision(Some(target), kind), Decision::Decode);
        }
        assert_eq!(clock.decision(Some(3001), kind), Decision::Repeat);
        let late = if kind == PictureKind::Bidirectional {
            Decision::Skip
        } else {
            Decision::Decode
        };
        assert_eq!(clock.decision(Some(period - 3001), kind), late);
    }
    let clock = ReferenceClock::from_count(period - 1);
    assert_eq!(
        clock.decision(Some(3000), PictureKind::Intra),
        Decision::Repeat
    );
    let clock = ReferenceClock::from_count(3000);
    assert_eq!(
        clock.decision(Some(period - 1), PictureKind::Bidirectional),
        Decision::Skip
    );
}
