// SPDX-License-Identifier: MPL-2.0
//! Standard program sequence defaults and interrupts (crate notes 6–8,
//! `official`). The status slot and service points are test inputs (U-3748).

use top_cl450::{Acceptance, CodedInput, Host, Opcode, reset_sequence};
use top_mpeg1::{PictureKind, Reference, Skip, Step, Video};

const STATUS: u16 = 12;
const SMALL: [u8; 12] = [0, 0, 1, 0xb3, 1, 0, 0x10, 0x13, 0xff, 0xff, 0xe0, 0xa0];
const END: [u8; 4] = [0, 0, 1, 0xb7];

fn running() -> Host<1> {
    let mut host = Host::after_load([0; 16], STATUS).unwrap();
    host.program_ready();
    host.write(0x88, STATUS).unwrap();
    host
}

fn decode(host: &mut Host<1>, video: &mut Video) -> Step {
    host.decode(video, Reference::Earlier, u16::MAX)
}

// ISO/IEC 11172-2. Each row has a slice at scale 1. Each macroblock
// advances one address and codes four Y and two chroma blocks with
// zero DC difference and no AC coefficients. Pad each slice to a byte.
fn intra(columns: usize, rows: u8) -> Vec<u8> {
    let mut data = vec![0, 0, 1, 0, 0, 0x0f, 0xff, 0xf8];
    let block = concat!("11", "10010", "10010", "10010", "10010", "0010", "0010");
    let bits = format!("000010{}", block.repeat(columns));
    for row in 1..=rows {
        data.extend_from_slice(&[0, 0, 1, row]);
        for chunk in bits.as_bytes().chunks(8) {
            let byte = chunk.iter().fold(0_u8, |n, &bit| (n << 1) | (bit - b'0'));
            data.push(byte << (8 - chunk.len()));
        }
    }
    data
}

fn check_intra(host: &mut Host<1>, video: &mut Video, offset: u64) {
    let Step::Picture {
        decoded,
        shows: false,
    } = decode(host, video)
    else {
        panic!("expected an intra picture at offset {offset}");
    };
    assert_eq!(decoded.kind, PictureKind::Intra);
    assert_eq!(decoded.stream_offset, offset);
    assert_eq!(decoded.concealed, 0);
    assert_eq!(decode(host, video), Step::Flush);
    let frame = video.shown().unwrap();
    assert_eq!((frame.width, frame.height, frame.stride), (352, 240, 352));
    assert!(
        frame
            .luma
            .iter()
            .chain(frame.cb)
            .chain(frame.cr)
            .all(|&s| s == 128)
    );
}

#[test]
fn headerless_intra_crosses_the_fifo_without_a_sequence_interrupt() {
    let mut host = running();
    let mut video = Video::new();
    let mut fifo = CodedInput::new(0);
    let mut data = intra(22, 15);
    data.extend_from_slice(&END);
    assert_eq!(data.len() % 2, 0);
    for pair in data.chunks_exact(2) {
        assert_eq!(decode(&mut host, &mut video), Step::NeedInput);
        assert!(fifo.push([pair[0], pair[1]]));
        assert!(fifo.transfer(&mut video));
    }
    host.publish_interrupt();
    assert!(!host.interrupt_asserted());
    assert_eq!(video.sequence().unwrap().picture_rate(), Some((30, 1)));
    check_intra(&mut host, &mut video, 0);
    host.publish_interrupt();
    assert_eq!(host.read(0x8c), Ok(1 << 6));
    assert_eq!(decode(&mut host, &mut video), Step::End);
    assert_eq!(video.buffered(), 0);
    host.write(0x8c, 0).unwrap();
    host.write(0x90, 0x80).unwrap();
    host.write(0x88, STATUS).unwrap();
    host.publish_interrupt();
    assert_eq!(host.read(0x8c), Ok(1 << 5));
}

#[test]
fn sequence_end_flushes_the_old_size_before_restarting_buffered_video() {
    let mut host = running();
    let mut video = Video::new();
    video.push(&SMALL);
    video.push(&intra(1, 1));
    video.push(&END);
    let next = video.buffered();
    let picture = intra(22, 15);
    video.push(&picture);
    video.push(&END);
    assert_eq!(decode(&mut host, &mut video), Step::Sequence);
    assert_eq!(video.sequence().unwrap().picture_rate(), Some((25, 1)));
    assert!(matches!(
        decode(&mut host, &mut video),
        Step::Picture { .. }
    ));
    assert_eq!(decode(&mut host, &mut video), Step::Flush);
    assert_eq!(video.shown().unwrap().luma, [128; 256]);
    assert_eq!(decode(&mut host, &mut video), Step::End);
    assert!(video.shown().is_none());
    assert_eq!(video.buffered(), picture.len() + END.len());
    assert_eq!(video.sequence().unwrap().picture_rate(), Some((30, 1)));
    check_intra(&mut host, &mut video, u64::try_from(next).unwrap());
    host.publish_interrupt();
    assert_eq!(host.read(0x8c), Ok((1 << 9) | (1 << 6) | (1 << 5)));
}

#[test]
fn reset_execution_discards_prediction_and_waits_for_a_headerless_intra() {
    let mut host = running();
    let mut video = Video::new();
    video.push(&SMALL);
    video.push(&intra(1, 1));
    video.push(&[0, 0, 1, 0, 0, 0x57, 0xff, 0xf8, 0x80]); // P
    video.push(&[0, 0, 1, 0, 0, 0x9f, 0xff, 0xf8, 0x88]); // B
    let next = video.buffered();
    video.push(&intra(22, 15));
    video.push(&END);
    assert_eq!(decode(&mut host, &mut video), Step::Sequence);
    assert!(matches!(
        decode(&mut host, &mut video),
        Step::Picture { .. }
    ));
    host.write(0x88, 0).unwrap();
    host.write(0x8c, 0x8000).unwrap();
    host.write(0x56, 1).unwrap();
    let Ok(Acceptance::Immediate(command)) = host.accept() else {
        panic!("Reset must bypass the command queue");
    };
    assert_eq!(command.opcode, Opcode::Reset);
    assert_eq!(video.sequence().unwrap().width, 16);
    reset_sequence(&mut video);
    for _ in 0..2 {
        assert!(matches!(
            decode(&mut host, &mut video),
            Step::Skipped {
                reason: Skip::MissingReference,
                ..
            }
        ));
    }
    check_intra(&mut host, &mut video, u64::try_from(next).unwrap());
}

#[test]
fn damaged_headerless_picture_recovers_without_inventing_a_header() {
    let mut host = running();
    let mut video = Video::new();
    let short = intra(22, 14);
    video.push(&short);
    video.push(&intra(22, 15));
    video.push(&END);
    assert_eq!(
        decode(&mut host, &mut video),
        Step::Skipped {
            reason: Skip::DamagedPicture(PictureKind::Intra),
            stream_offset: 0,
        }
    );
    assert!(video.shown().is_none());
    check_intra(&mut host, &mut video, u64::try_from(short.len()).unwrap());
    host.publish_interrupt();
    assert_eq!(host.read(0x8c), Ok(1 | (1 << 6)));
}
