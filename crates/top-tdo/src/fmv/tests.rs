// SPDX-License-Identifier: MPL-2.0
//! Portfolio write protocol (note 1), Woody register window (notes 6–9) and
//! explicit transfer events (U-3752).

use alloc::vec;
use alloc::vec::Vec;

use super::{
    AUDIO_DMA_IN_INT1_BIT, AUDIO_DMA_OUT_INT1_BIT, AUDIO_READ_FIFO_BYTES, AUDIO_WRITE_FIFO_BYTES,
    AudioDecodeStep, AudioPath, AudioStatus, BridgeError, MAX_ROM_BYTES, PCM_RING_SAMPLES,
    VIDEO_INTERRUPT_STATUS, VideoInput, Woody,
};
use top_cl450::{Acceptance, CodedInput, Host, HostError, PacketTiming, ReferenceClock, Service};
use top_clio::{Clio, ClioRevision, ClioStandard, ClioWriteOutcome};
use top_mpeg1::{PictureKind, Reference, Step, Video};
use top_mpeg1_audio::{
    Audio as MpegAudio, CODED_BYTES as AUDIO_CODED_BYTES, Layer as AudioLayer,
    MAX_SAMPLES as AUDIO_MAX_SAMPLES, Step as MpegAudioStep,
};

// Synthetic MPEG-1, 16 × 16 at 25 Hz. The second packet contains just the
// first two bytes of the I picture's start code. Nonzero bytes outside the
// payload would break the code or shift its offset.
const SPLIT_HEADER: &[u8] = &[
    0xaa, 0xbb, 0, 0, 1, 0xb3, 1, 0, 0x10, 0x13, 0xff, 0xff, 0xe0, 0xa0, 0xcc, 0xdd,
];
const SPLIT_PREFIX: &[u8] = &[0xaa, 0xbb, 0, 0];
const SPLIT_REST: &[u8] = &[
    1, 0, 0, 0x0f, 0xff, 0xf8, // Rest of picture header.
    0, 0, 1, 1, 0x0b, 0x34, 0xa5, 0x22, 0x20, // One macroblock.
    0, 0, 0, 0, 0, 1, 0xb7, 0xcc, 0xdd, // Stuffing, sequence end and DMA padding.
];
const SPLIT_PACKETS: [(u16, u16, u32, &[u8]); 3] = [
    (12, 0, 0x0060_0080, SPLIT_HEADER),
    (2, 9000, 0x0040_0080, SPLIT_PREFIX),
    (22, 0, 0x0020_0080, SPLIT_REST),
];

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
    let mut bridge = VideoInput::default();
    let mut host = Host::<1>::after_load([0; 16], VIDEO_INTERRUPT_STATUS, 0x42).unwrap();
    host.program_ready();
    let mut timing = PacketTiming::<1>::default();
    let mut chip = CodedInput::new(0);
    let mut video = Video::new();
    for (length, pts, control, bytes) in SPLIT_PACKETS {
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

fn woody_cl450_addr(register: u8) -> u32 {
    (u32::from(register) >> 1) | (1 << 10)
}

fn woody_write_cl450<const N: usize>(
    woody: &mut Woody,
    host: &mut Host<N>,
    register: u8,
    value: u32,
) -> Result<(), BridgeError> {
    woody.write_word(0x08, woody_cl450_addr(register), host)?;
    woody.write_word(0x1c, value, host)
}

fn woody_read_cl450<const N: usize>(
    woody: &mut Woody,
    host: &mut Host<N>,
    register: u8,
) -> Result<u32, BridgeError> {
    woody.write_word(0x08, woody_cl450_addr(register), host)?;
    woody.read_word(0x1c, host, &[])
}

#[test]
fn woody_identity_set_clear_and_latched_registers_reject_aliases_and_wrong_directions() {
    for invalid_id in [0x0000_0000, 0x02ff_ffff, 0x0400_0000, 0xffff_ffff] {
        assert!(Woody::new(invalid_id, 0).is_none());
    }
    let mut woody = Woody::new(0x0300_1001, 1 << 20).unwrap();
    let mut host = Host::<1>::after_load([0; 16], VIDEO_INTERRUPT_STATUS, 0).unwrap();
    host.program_ready();

    assert_eq!(woody.read_word(0x00, &host, &[]), Ok(0x0300_1001));
    assert_eq!(
        woody.write_word(0x00, 0, &mut host),
        Err(BridgeError::UnsupportedAccess)
    );
    assert_eq!(woody.read_word(0x04, &host, &[]), Ok(0));
    assert_eq!(woody.write_word(0x04, 0x1234_5678, &mut host), Ok(()));
    assert_eq!(woody.read_word(0x04, &host, &[]), Ok(0));

    // Set/clear control semantics and readback from both offsets (note 6).
    assert_eq!(woody.control(), 1 << 20);
    assert_eq!(woody.read_word(0x10, &host, &[]), Ok(1 << 20));
    assert_eq!(woody.read_word(0x14, &host, &[]), Ok(1 << 20));
    assert_eq!(woody.write_word(0x14, 1 << 20, &mut host), Ok(()));
    assert_eq!(woody.write_word(0x10, 0x0040_0080, &mut host), Ok(()));
    assert_eq!(woody.read_word(0x10, &host, &[]), Ok(0x0040_0080));
    assert_eq!(woody.read_word(0x14, &host, &[]), Ok(0x0040_0080));
    assert_eq!(woody.write_word(0x14, 0x0040_0000, &mut host), Ok(()));
    assert_eq!(woody.control(), 0x0000_0080);

    // Latched geometry, sideband and dither words.
    for (offset, value) in [
        (0x20, 0x0140_00f0),
        (0x24, 0x0080_0a0a),
        (0x28, 0xff5a_660a),
        (0x2c, 0x0005_5aa5),
        (0x34, 0x0123_4567),
        (0x38, 0x89ab_cdef),
    ] {
        assert_eq!(woody.read_word(offset, &host, &[]), Ok(0));
        assert_eq!(woody.write_word(offset, value, &mut host), Ok(()));
        assert_eq!(woody.read_word(offset, &host, &[]), Ok(value));
    }

    let snapshot = woody.clone();
    assert_eq!(
        woody.read_word(0x08, &host, &[]),
        Err(BridgeError::UnsupportedAccess)
    );
    assert_eq!(
        woody.write_word(0x0c, 0, &mut host),
        Err(BridgeError::UnsupportedAccess)
    );
    for invalid in [0x01, 0x12, 0x18, 0x3c, 0x40, 0x3ffc] {
        assert_eq!(
            woody.read_word(invalid, &host, &[]),
            Err(BridgeError::UnsupportedAccess)
        );
        assert_eq!(
            woody.write_word(invalid, 0xffff_ffff, &mut host),
            Err(BridgeError::UnsupportedAccess)
        );
    }
    assert_eq!(woody, snapshot);
}

#[test]
fn woody_rom_port_reads_bytes_without_auto_increment_and_honors_norom() {
    let rom = [0x3d, 0x00, 0xfa, 0xce];
    let mut with_rom = Woody::new(0x0300_0001, 0).unwrap();
    let mut host = Host::<1>::after_load([0; 16], VIDEO_INTERRUPT_STATUS, 0).unwrap();

    let mut assembled = 0_u32;
    for index in 0..4_u32 {
        with_rom.write_word(0x08, index, &mut host).unwrap();
        with_rom.write_word(0x2c, index >> 1, &mut host).unwrap();
        let byte = with_rom.read_word(0x0c, &host, &rom).unwrap();
        assert_eq!(with_rom.read_word(0x0c, &host, &rom), Ok(byte));
        assembled = (assembled << 8) | byte;
    }
    assert_eq!(assembled, 0x3d00_face);
    assert_eq!(with_rom.read_word(0x2c, &host, &rom), Ok(1));

    for oob in [4_u32, u32::try_from(MAX_ROM_BYTES).unwrap(), u32::MAX] {
        with_rom.write_word(0x08, oob, &mut host).unwrap();
        assert_eq!(with_rom.read_word(0x0c, &host, &rom), Ok(0));
    }

    // Even when a larger slice is passed, ROMREG stops at the 2 MiB limit.
    let oversized = vec![0x5a_u8; MAX_ROM_BYTES + 1];
    with_rom
        .write_word(0x08, u32::try_from(MAX_ROM_BYTES - 1).unwrap(), &mut host)
        .unwrap();
    assert_eq!(with_rom.read_word(0x0c, &host, &oversized), Ok(0x5a));
    with_rom
        .write_word(0x08, u32::try_from(MAX_ROM_BYTES).unwrap(), &mut host)
        .unwrap();
    assert_eq!(with_rom.read_word(0x0c, &host, &oversized), Ok(0));

    let mut no_rom = Woody::new(0x0380_0001, 0).unwrap();
    no_rom.write_word(0x08, 0, &mut host).unwrap();
    assert_eq!(no_rom.read_word(0x0c, &host, &rom), Ok(0));
}

#[test]
fn woody_vidreg_decodes_cl450_register_addresses_and_rejects_dram_and_upper_bits() {
    let mut woody = Woody::new(0x0300_0001, 0).unwrap();
    let mut host = Host::<1>::after_load([0; 16], VIDEO_INTERRUPT_STATUS, 0).unwrap();

    // Reset address 0, low DRAM addresses and extra bits never reach Host.
    for addr in [
        0x0000_0000,
        0x0000_0044,
        0x0000_03ff,
        woody_cl450_addr(0x88) | (1 << 7),
        woody_cl450_addr(0x88) | (1 << 11),
    ] {
        woody.write_word(0x08, addr, &mut host).unwrap();
        assert_eq!(
            woody.read_word(0x1c, &host, &[]),
            Err(BridgeError::UnsupportedAccess)
        );
        assert_eq!(
            woody.write_word(0x1c, 0, &mut host),
            Err(BridgeError::UnsupportedAccess)
        );
    }

    // Valid CL450 register bank offsets forward Host diagnostics intact.
    assert_eq!(
        woody_read_cl450(&mut woody, &mut host, 0x80),
        Err(BridgeError::Host(HostError::UnsupportedAccess))
    );
    assert_eq!(
        woody_read_cl450(&mut woody, &mut host, 0x8c),
        Err(BridgeError::Host(HostError::UnsupportedAccess))
    );
    assert_eq!(
        woody_write_cl450(&mut woody, &mut host, 0x56, 1),
        Err(BridgeError::Host(HostError::NotReady))
    );

    host.program_ready();
    woody_write_cl450(&mut woody, &mut host, 0x88, 0).unwrap();
    // Consecutive VIDREG writes reuse ADDRREG while CL450 advances HOST_raddr,
    // keeping only the low 16 bits of each 32-bit word.
    woody
        .write_word(0x08, woody_cl450_addr(0x8c), &mut host)
        .unwrap();
    woody.write_word(0x1c, 0xdead_0103, &mut host).unwrap();
    woody.write_word(0x1c, 0xbeef_1234, &mut host).unwrap();
    woody_write_cl450(&mut woody, &mut host, 0x88, 1).unwrap();
    assert_eq!(woody_read_cl450(&mut woody, &mut host, 0x8c), Ok(0x1234));
    woody_write_cl450(&mut woody, &mut host, 0x56, 1).unwrap();
    assert_eq!(
        woody_write_cl450(&mut woody, &mut host, 0x56, 1),
        Err(BridgeError::Host(HostError::Busy))
    );
    assert_eq!(host.accept(), Ok(Acceptance::Queued));
    assert_eq!(host.dispatch(Service::Idle).unwrap().words[1], 0x1234);
}

#[test]
fn woody_vsync_interrupt_and_cl450_pin_share_clio_pdint_independently() {
    let mut woody = Woody::new(0x0300_0001, 0).unwrap();
    let mut host = Host::<1>::after_load([0; 16], VIDEO_INTERRUPT_STATUS, 1 << 6).unwrap();
    host.program_ready();
    let mut clio = Clio::power_on(ClioRevision::Green, ClioStandard::Ntsc);
    assert_eq!(clio.write_word(0x68, 1 << 2), ClioWriteOutcome::Done);

    // VSync latches FMVSTAT bit 0 even while masked; writing 0 does not clear it.
    woody.signal_vsync_interrupt();
    assert_eq!(woody.read_word(0x30, &host, &[]), Ok(1));
    assert!(!woody.vsync_interrupt_asserted());
    assert!(!woody.interrupt_asserted(&host));
    woody.write_word(0x30, 0, &mut host).unwrap();
    assert_eq!(woody.read_word(0x30, &host, &[]), Ok(1));

    // Enabling FMVCNTL bit 0 exposes VSync on PDINT; disabling masks it again.
    woody.write_word(0x10, 1, &mut host).unwrap();
    assert!(woody.vsync_interrupt_asserted());
    clio.set_pdint(woody.interrupt_asserted(&host));
    assert!(clio.fiq_asserted());
    woody.write_word(0x14, 1, &mut host).unwrap();
    assert!(!woody.vsync_interrupt_asserted());
    assert_eq!(woody.read_word(0x30, &host, &[]), Ok(1));
    clio.set_pdint(woody.interrupt_asserted(&host));
    assert_eq!(clio.write_word(0x64, 1 << 2), ClioWriteOutcome::Done);
    assert!(!clio.fiq_asserted());

    // CL450 drives PDINT even with FMVCNTL bit 0 clear.
    host.signal(1 << 6);
    host.publish_interrupt();
    assert!(woody.interrupt_asserted(&host));
    clio.set_pdint(woody.interrupt_asserted(&host));
    assert!(clio.fiq_asserted());

    // With both sources active, clearing only FMVSTAT keeps PDINT asserted
    // until CL450's pin is released through VIDREG.
    woody.write_word(0x10, 1, &mut host).unwrap();
    woody.write_word(0x30, 1, &mut host).unwrap();
    assert_eq!(woody.read_word(0x30, &host, &[]), Ok(0));
    assert!(!woody.vsync_interrupt_asserted());
    assert!(woody.interrupt_asserted(&host));
    clio.set_pdint(woody.interrupt_asserted(&host));
    assert_eq!(clio.write_word(0x64, 1 << 2), ClioWriteOutcome::Done);
    assert!(clio.fiq_asserted());

    let control = woody_read_cl450(&mut woody, &mut host, 0x90).unwrap();
    assert_eq!(control & 0x80, 0);
    woody_write_cl450(&mut woody, &mut host, 0x90, control | 0x80).unwrap();
    assert!(!woody.interrupt_asserted(&host));
    clio.set_pdint(woody.interrupt_asserted(&host));
    assert_eq!(clio.write_word(0x64, 1 << 2), ClioWriteOutcome::Done);
    assert!(!clio.fiq_asserted());
}

fn service_woody_video_interrupt(
    woody: &mut Woody,
    host: &mut Host<1>,
    clio: &mut Clio,
    expected: u32,
) {
    host.publish_interrupt();
    clio.set_pdint(woody.interrupt_asserted(host));
    assert_eq!(clio.write_word(0x64, 1 << 2), ClioWriteOutcome::Done);
    assert!(clio.fiq_asserted());
    woody_write_cl450(woody, host, 0x88, u32::from(VIDEO_INTERRUPT_STATUS)).unwrap();
    assert_eq!(woody_read_cl450(woody, host, 0x8c), Ok(expected));
    let ctrl = woody_read_cl450(woody, host, 0x90).unwrap();
    assert_eq!(ctrl & 0x80, 0);
    woody_write_cl450(woody, host, 0x90, ctrl | 0x80).unwrap();
    clio.set_pdint(woody.interrupt_asserted(host));
    assert!(!clio.fiq_asserted());
    woody_write_cl450(woody, host, 0x8c, 0).unwrap();
}

#[test]
fn woody_register_window_drives_packet_dma_decode_display_and_clio_interrupts() {
    let mut woody = Woody::new(0x0300_0001, 1 << 20).unwrap();
    let mut video_in = VideoInput::default();
    let mut host = Host::<1>::after_load([0; 16], VIDEO_INTERRUPT_STATUS, 0x42).unwrap();
    host.program_ready();
    let mut timing = PacketTiming::<1>::default();
    let mut chip = CodedInput::new(0);
    let mut video = Video::new();

    // Boot probe and SBOF clear via the register window.
    assert_eq!(woody.read_word(0x00, &host, &[]), Ok(0x0300_0001));
    woody.write_word(0x04, 0, &mut host).unwrap();
    woody.write_word(0x14, 1 << 20, &mut host).unwrap();

    for (length, pts, control, bytes) in SPLIT_PACKETS {
        assert_eq!(woody_read_cl450(&mut woody, &mut host, 0x56), Ok(0));
        woody_write_cl450(&mut woody, &mut host, 0x88, 0).unwrap();
        let flags = if pts == 0 { 0 } else { 0x8000 };
        for word in [0x0408, u32::from(length), flags, 0, u32::from(pts)] {
            woody_write_cl450(&mut woody, &mut host, 0x8c, word).unwrap();
        }
        woody_write_cl450(&mut woody, &mut host, 0x56, 1).unwrap();
        assert_eq!(host.accept(), Ok(Acceptance::Queued));
        let command = host
            .dispatch_with_packets(Service::Idle, &mut timing, u64::from)
            .unwrap()
            .unwrap();
        // Reset skip bits explicitly between transfers (U-3752), then program FMVCNTL.
        woody.write_word(0x14, 0x0060_0080, &mut host).unwrap();
        woody.write_word(0x10, control, &mut host).unwrap();
        let register = u32::try_from(bytes.len() - 4).unwrap();
        assert_eq!(
            woody.start_video_input(&mut video_in, register),
            Some(u32::from(command.words[1]))
        );
        // Starting DMA does not mutate FMVCNTL readback (U-3752).
        assert_eq!(woody.control(), control);
        for word in bytes.chunks_exact(4) {
            assert!(video_in.push(word.try_into().unwrap()));
            while video_in.transfer(&mut chip) {
                assert!(chip.transfer(&mut video));
            }
        }
        assert!(!video_in.active());
    }

    let clock = ReferenceClock::from_count(6000);
    assert_eq!(
        host.decode_with_packets(&mut video, Reference::Earlier, &clock, &mut timing),
        Step::Sequence
    );
    let Step::Picture {
        decoded,
        shows: false,
    } = host.decode_with_packets(&mut video, Reference::Earlier, &clock, &mut timing)
    else {
        panic!("expected intra picture");
    };
    assert_eq!(decoded.kind, PictureKind::Intra);

    let mut clio = Clio::power_on(ClioRevision::Green, ClioStandard::Ntsc);
    assert_eq!(clio.write_word(0x68, 1 << 2), ClioWriteOutcome::Done);
    service_woody_video_interrupt(&mut woody, &mut host, &mut clio, 1 << 6);

    assert_eq!(
        host.decode_with_packets(&mut video, Reference::Earlier, &clock, &mut timing),
        Step::Flush
    );
    let frame = host.present(&video).unwrap();
    assert_eq!(frame.info, decoded);
    assert_eq!(frame.luma, [129; 256]);
    assert_eq!(frame.cb, [128; 64]);
    assert_eq!(frame.cr, [128; 64]);
    service_woody_video_interrupt(&mut woody, &mut host, &mut clio, 1 << 1);
    assert_eq!(
        host.decode_with_packets(&mut video, Reference::Earlier, &clock, &mut timing),
        Step::End
    );
}

const AUDIO_SKIP_FIRST_BIT: u32 = 1 << 24;
const AUDIO_SKIP_LAST_BIT: u32 = 1 << 23;
const AUDIO_GPIO0_BIT: u32 = 1 << 17;
const AUDIO_GPIODIR0_BIT: u32 = 1 << 14;
const AUDIO_DMA_IN_BIT: u32 = 1 << 5;
const AUDIO_DMA_OUT_BIT: u32 = 1 << 4;
const AUDIO_RESET_BIT: u32 = 1 << 2;
const FMV_RESET_BIT: u32 = 1 << 1;

struct BitWriter {
    bytes: Vec<u8>,
    bit_pos: usize,
}

impl BitWriter {
    fn new(header: u32, frame_bytes: usize) -> Self {
        let mut bytes = vec![0_u8; frame_bytes];
        bytes[..4].copy_from_slice(&header.to_be_bytes());
        Self { bytes, bit_pos: 32 }
    }

    fn push_bits(&mut self, value: u32, width: usize) {
        for shift in (0..width).rev() {
            let byte_idx = self.bit_pos / 8;
            let bit_in_byte = 7 - (self.bit_pos % 8);
            self.bytes[byte_idx] |= u8::from((value >> shift) & 1 != 0) << bit_in_byte;
            self.bit_pos += 1;
        }
    }

    fn finish(self) -> Vec<u8> {
        self.bytes
    }
}

// Synthetic MPEG-1 Layer II stereo frame: 64 kbit/s (32/ch -> TABLE_8), 48 kHz, 192 bytes.
// Band 0 uses distinct scales and opposite granule codes on L and R so channel order and
// big-endian word packing are verified end to end.
fn synthetic_layer2_stereo_48khz(left_code: u32, right_code: u32) -> Vec<u8> {
    let mut writer = BitWriter::new(0xfffd_4400, 192);
    for band in 0..8 {
        let width = if band < 2 { 4 } else { 3 };
        let alloc = u32::from(band == 0);
        writer.push_bits(alloc, width);
        writer.push_bits(alloc, width);
    }
    writer.push_bits(2, 2); // scfsi left: single scale factor for all 3 parts
    writer.push_bits(2, 2); // scfsi right
    writer.push_bits(6, 6); // left scale index 6
    writer.push_bits(9, 6); // right scale index 9
    for _ in 0..12 {
        writer.push_bits(left_code, 5);
        writer.push_bits(right_code, 5);
    }
    writer.finish()
}

// Synthetic MPEG-1 Layer II mono frame: 32 kbit/s (TABLE_8), 48 kHz (96 bytes), 44.1 kHz
// (104 bytes), or 44.1 kHz padded (105 bytes). Passing `granule_code = 31` yields an
// out-of-range shared code (damaged frame).
fn synthetic_layer2_mono_padded(sample_hz_code: u32, padding: bool, granule_code: u32) -> Vec<u8> {
    let base_bytes = if sample_hz_code == 0 { 104 } else { 96 };
    let frame_bytes = base_bytes + usize::from(padding);
    let header = 0xfffd_10c0 | (sample_hz_code << 10) | (u32::from(padding) << 9);
    let mut writer = BitWriter::new(header, frame_bytes);
    for band in 0..8 {
        let width = if band < 2 { 4 } else { 3 };
        writer.push_bits(u32::from(band == 0), width);
    }
    writer.push_bits(2, 2);
    writer.push_bits(6, 6);
    for part in 0..12 {
        let code = if granule_code <= 26 && part % 2 == 1 {
            26 - granule_code
        } else {
            granule_code
        };
        writer.push_bits(code, 5);
    }
    writer.finish()
}

fn synthetic_layer2_mono(sample_hz_code: u32, granule_code: u32) -> Vec<u8> {
    synthetic_layer2_mono_padded(sample_hz_code, false, granule_code)
}

// Synthetic MPEG-1 Layer I mono frame: 32 kbit/s, 48 kHz, 32 bytes -> 384 stereo pairs.
fn synthetic_layer1_mono_48khz() -> Vec<u8> {
    let mut writer = BitWriter::new(0xffff_14c0, 32);
    for band in 0..32 {
        writer.push_bits(u32::from(band == 0), 4);
    }
    writer.push_bits(6, 6);
    for slot in 0..12 {
        writer.push_bits(if slot % 2 == 0 { 2 } else { 0 }, 2);
    }
    writer.finish()
}

fn reference_decode_pcm_words(stream: &[u8]) -> Vec<[u8; 4]> {
    let mut decoder = MpegAudio::COLD;
    let mut out = [[0_i16; 2]; AUDIO_MAX_SAMPLES];
    let mut words = Vec::new();
    let mut rest = stream;
    loop {
        let taken = decoder.push(rest);
        rest = &rest[taken..];
        match decoder.step(&mut out) {
            MpegAudioStep::NeedInput if rest.is_empty() => break,
            MpegAudioStep::NeedInput | MpegAudioStep::Skipped { .. } => {}
            MpegAudioStep::Frame(info) => {
                for &[left, right] in &out[..info.samples] {
                    let [l_hi, l_lo] = left.to_be_bytes();
                    let [r_hi, r_lo] = right.to_be_bytes();
                    words.push([l_hi, l_lo, r_hi, r_lo]);
                }
            }
        }
    }
    words
}

fn woody_dma_write_audio_chunk<const N: usize>(
    woody: &mut Woody,
    host: &mut Host<N>,
    audio: &mut AudioPath,
    payload: &[u8],
    skip_first: bool,
    skip_last: bool,
) {
    let mut wire = Vec::with_capacity(payload.len() + 4);
    if skip_first {
        wire.extend_from_slice(&[0xaa, 0xbb]);
    }
    wire.extend_from_slice(payload);
    if skip_last {
        wire.extend_from_slice(&[0xcc, 0xdd]);
    }
    assert_eq!(wire.len() % 4, 0);

    woody
        .write_word(
            0x14,
            AUDIO_SKIP_FIRST_BIT | AUDIO_SKIP_LAST_BIT | AUDIO_DMA_IN_BIT,
            host,
        )
        .unwrap();
    let mut bits = AUDIO_DMA_IN_BIT;
    if skip_first {
        bits |= AUDIO_SKIP_FIRST_BIT;
    }
    if skip_last {
        bits |= AUDIO_SKIP_LAST_BIT;
    }
    woody.write_word(0x10, bits, host).unwrap();

    let register = u32::try_from(wire.len() - 4).unwrap();
    assert_eq!(
        woody.start_audio_input(audio, register),
        Some(u32::try_from(payload.len()).unwrap())
    );
    for chunk in wire.chunks_exact(4) {
        let word: [u8; 4] = chunk.try_into().unwrap();
        while !woody.push_audio_word(audio, word) {
            assert!(audio.transfer_coded_halfword());
        }
    }
    assert!(!audio.input_active());
    while audio.transfer_coded_halfword() {}
}

fn woody_dma_drain_pcm_words<const N: usize>(
    woody: &mut Woody,
    host: &mut Host<N>,
    audio: &mut AudioPath,
    word_count: usize,
    out: &mut Vec<[u8; 4]>,
) {
    woody.write_word(0x10, AUDIO_DMA_OUT_BIT, host).unwrap();
    let byte_len = u32::try_from(word_count * 4).unwrap();
    assert_eq!(
        woody.start_audio_output(audio, byte_len - 4),
        Some(byte_len)
    );
    for _ in 0..word_count {
        while audio.read_fifo_bytes() == 0 {
            assert!(audio.transfer_pcm_to_read_fifo());
        }
        out.push(woody.pop_audio_word(audio).unwrap());
    }
    assert!(!audio.output_active());
    assert_eq!(audio.take_dma_interrupts(), AUDIO_DMA_OUT_INT1_BIT);
}

#[test]
fn audio_skip_bits_select_outer_halfwords_and_reject_invalid_dma_starts() {
    let words = [[0, 1, 2, 3], [4, 5, 6, 7], [8, 9, 10, 11]];
    for (control, first, end) in [
        (0x0060_0020, 0_u8, 12_u8), // Video skip bits must be ignored by audio DMA.
        (AUDIO_SKIP_FIRST_BIT | AUDIO_DMA_IN_BIT, 2, 12),
        (AUDIO_SKIP_LAST_BIT | AUDIO_DMA_IN_BIT, 0, 10),
        (
            AUDIO_SKIP_FIRST_BIT | AUDIO_SKIP_LAST_BIT | AUDIO_DMA_IN_BIT,
            2,
            10,
        ),
    ] {
        let mut audio = AudioPath::new();
        assert_eq!(audio.start_input(control, 8), Some(u32::from(end - first)));
        for word in words {
            assert!(audio.input_active());
            assert!(audio.push_coded_word(word));
        }
        assert!(!audio.input_active());
        assert_eq!(audio.write_fifo_bytes(), usize::from(end - first));
        assert_eq!(audio.take_dma_interrupts(), AUDIO_DMA_IN_INT1_BIT);
        while audio.transfer_coded_halfword() {}
        assert_eq!(audio.decoder_buffered_bytes(), usize::from(end - first));
    }

    // Rejected input and output starts preserve queued bytes and DMA counters.
    let mut audio = AudioPath::new();
    assert!(!audio.push_coded_word([0; 4]));
    assert_eq!(audio.pop_pcm_word(), None);
    assert!(audio.status().is_empty());

    assert_eq!(
        audio.start_input(AUDIO_SKIP_LAST_BIT | AUDIO_DMA_IN_BIT, 0),
        Some(2)
    );
    assert!(audio.push_coded_word([1, 2, 3, 4]));
    assert_eq!(audio.take_dma_interrupts(), AUDIO_DMA_IN_INT1_BIT);
    for (control, length) in [
        (AUDIO_DMA_OUT_BIT, 0),
        (AUDIO_DMA_IN_BIT, 2),
        (AUDIO_DMA_IN_BIT, 0x8000_0000),
        (AUDIO_DMA_IN_BIT, 0xffff_fffc),
        (
            AUDIO_SKIP_FIRST_BIT | AUDIO_SKIP_LAST_BIT | AUDIO_DMA_IN_BIT,
            0,
        ),
    ] {
        assert_eq!(audio.start_input(control, length), None);
        assert_eq!(audio.write_fifo_bytes(), 2);
    }
    for (control, length) in [
        (AUDIO_DMA_IN_BIT, 0),
        (AUDIO_DMA_OUT_BIT, 2),
        (AUDIO_DMA_OUT_BIT, 0x8000_0000),
        (AUDIO_DMA_OUT_BIT, 0xffff_fffc),
    ] {
        assert_eq!(audio.start_output(control, length), None);
        assert!(!audio.output_active());
    }
}

#[test]
fn woody_audio_decodes_valid_layer2_stereo_and_layer1_frames_bit_exact() {
    let mut woody = Woody::new(0x0300_0001, 0).unwrap();
    let mut host = Host::<1>::after_load([0; 16], VIDEO_INTERRUPT_STATUS, 0).unwrap();
    let mut audio = AudioPath::new();

    // Two valid Layer II stereo frames (distinct L/R signs & scales).
    let mut layer2_stream = synthetic_layer2_stereo_48khz(26, 0);
    layer2_stream.extend_from_slice(&synthetic_layer2_stereo_48khz(0, 26));
    let expected_layer2 = reference_decode_pcm_words(&layer2_stream);
    assert_eq!(expected_layer2.len(), AUDIO_MAX_SAMPLES * 2);

    woody_dma_write_audio_chunk(
        &mut woody,
        &mut host,
        &mut audio,
        &layer2_stream,
        false,
        false,
    );
    assert_eq!(audio.take_dma_interrupts(), AUDIO_DMA_IN_INT1_BIT);

    let mut actual_layer2 = Vec::new();
    for expected_offset in [0_u64, 192] {
        let AudioDecodeStep::Frame(info) = audio.step_decode() else {
            panic!("expected Layer II stereo frame");
        };
        assert_eq!(info.header.layer, AudioLayer::Two);
        assert_eq!(info.header.sample_hz, 48_000);
        assert_eq!(info.samples, AUDIO_MAX_SAMPLES);
        assert_eq!(info.stream_offset, expected_offset);
        assert!(!info.damaged);
    }
    assert_eq!(audio.pcm_ring_samples(), PCM_RING_SAMPLES);
    assert_eq!(audio.step_decode(), AudioDecodeStep::OutputStalled);

    woody_dma_drain_pcm_words(
        &mut woody,
        &mut host,
        &mut audio,
        AUDIO_MAX_SAMPLES,
        &mut actual_layer2,
    );
    woody_dma_drain_pcm_words(
        &mut woody,
        &mut host,
        &mut audio,
        AUDIO_MAX_SAMPLES,
        &mut actual_layer2,
    );
    assert_eq!(audio.step_decode(), AudioDecodeStep::NeedInput);
    assert_eq!(actual_layer2, expected_layer2);
    // Verify stereo separation and non-zero big-endian PCM words.
    assert!(actual_layer2.iter().any(|&[lh, ll, rh, rl]| {
        let left = i16::from_be_bytes([lh, ll]);
        let right = i16::from_be_bytes([rh, rl]);
        left != 0 && right != 0 && left != right
    }));

    // Layer I mono 48 kHz handoff through the same Woody DMA path (384 pairs/frame).
    audio.reset();
    let mut layer1_stream = synthetic_layer1_mono_48khz();
    layer1_stream.extend_from_slice(&synthetic_layer1_mono_48khz());
    let expected_layer1 = reference_decode_pcm_words(&layer1_stream);
    assert_eq!(expected_layer1.len(), 384 * 2);

    woody_dma_write_audio_chunk(
        &mut woody,
        &mut host,
        &mut audio,
        &layer1_stream,
        false,
        false,
    );
    assert_eq!(audio.take_dma_interrupts(), AUDIO_DMA_IN_INT1_BIT);

    let mut actual_layer1 = Vec::new();
    for expected_offset in [0_u64, 32] {
        let AudioDecodeStep::Frame(info) = audio.step_decode() else {
            panic!("expected Layer I mono frame");
        };
        assert_eq!(info.header.layer, AudioLayer::One);
        assert_eq!(info.samples, 384);
        assert_eq!(info.stream_offset, expected_offset);
        assert!(!info.damaged);
    }
    woody_dma_drain_pcm_words(
        &mut woody,
        &mut host,
        &mut audio,
        384 * 2,
        &mut actual_layer1,
    );
    assert_eq!(actual_layer1, expected_layer1);
    assert!(actual_layer1.iter().any(|&word| word != [0; 4]));
}

#[test]
fn woody_audio_split_frame_writes_across_all_alignments_preserve_samples() {
    let mut woody = Woody::new(0x0300_0001, 0).unwrap();
    let mut host = Host::<1>::after_load([0; 16], VIDEO_INTERRUPT_STATUS, 0).unwrap();
    let mut audio = AudioPath::new();

    // Three Layer II stereo frames (576 bytes) split across headers and bodies with
    // all four (skip_first, skip_last) alignment combinations.
    let mut stream = Vec::new();
    stream.extend_from_slice(&synthetic_layer2_stereo_48khz(26, 0));
    stream.extend_from_slice(&synthetic_layer2_stereo_48khz(0, 26));
    stream.extend_from_slice(&synthetic_layer2_stereo_48khz(26, 13));
    let expected = reference_decode_pcm_words(&stream);
    assert_eq!(expected.len(), AUDIO_MAX_SAMPLES * 3);

    // Split lengths sum to 576 and cover every alignment mode (0/2 mod 4, both skips).
    let plan: [(usize, bool, bool); 12] = [
        (2, true, false),   // First halfword of frame 0 header.
        (2, false, true),   // Second halfword of frame 0 header.
        (12, true, true),   // Double-skipped body slice.
        (174, true, false), // Leaves 2 bytes before frame 1 header.
        (6, false, true),   // Crosses frame 0 -> frame 1 header boundary.
        (188, false, false),
        (2, true, false), // Crosses frame 1 -> frame 2 header boundary.
        (18, false, true),
        (44, true, true),
        (30, true, false),
        (50, false, true),
        (48, false, false),
    ];
    assert_eq!(
        plan.iter().map(|&(len, ..)| len).sum::<usize>(),
        stream.len()
    );

    let mut cursor = 0;
    let mut actual = Vec::new();
    for (len, skip_first, skip_last) in plan {
        let piece = &stream[cursor..cursor + len];
        cursor += len;
        woody_dma_write_audio_chunk(
            &mut woody, &mut host, &mut audio, piece, skip_first, skip_last,
        );
        assert_eq!(audio.take_dma_interrupts(), AUDIO_DMA_IN_INT1_BIT);
        while let AudioDecodeStep::Frame(info) = audio.step_decode() {
            assert!(!info.damaged);
            woody_dma_drain_pcm_words(&mut woody, &mut host, &mut audio, info.samples, &mut actual);
        }
    }
    assert_eq!(actual, expected);
    assert_eq!(audio.decoder_buffered_bytes(), 0);
    assert_eq!(audio.pcm_ring_samples(), 0);
}

fn pulse_woody_gpio0<const N: usize>(woody: &mut Woody, host: &mut Host<N>) {
    woody.write_word(0x10, AUDIO_GPIO0_BIT, host).unwrap();
    woody.write_word(0x14, AUDIO_GPIO0_BIT, host).unwrap();
}

#[test]
fn audio_write_fifo_stalls_retry_whole_words_across_wraparound() {
    let mut audio = AudioPath::new();
    assert_eq!(audio.start_input(AUDIO_DMA_IN_BIT, 12), Some(16));
    for base in (0_u8..16).step_by(4) {
        assert!(audio.push_coded_word([base, base + 1, base + 2, base + 3]));
    }
    assert!(!audio.input_active());
    assert_eq!(audio.write_fifo_bytes(), AUDIO_WRITE_FIFO_BYTES);
    assert_eq!(audio.write_fifo_free_bytes(), 0);
    assert_eq!(audio.take_dma_interrupts(), AUDIO_DMA_IN_INT1_BIT);

    // Start a second transfer with both outer halfwords skipped (8 payload bytes).
    assert_eq!(
        audio.start_input(
            AUDIO_SKIP_FIRST_BIT | AUDIO_SKIP_LAST_BIT | AUDIO_DMA_IN_BIT,
            8
        ),
        Some(8)
    );
    assert!(!audio.push_coded_word([0xff, 0xff, 16, 17]));
    assert_eq!(audio.input_remaining(), 12);

    // Freeing 1 halfword suffices for word 0 (skip_first leaves 1 halfword).
    assert!(audio.transfer_coded_halfword());
    assert!(audio.push_coded_word([0xff, 0xff, 16, 17]));
    assert_eq!(audio.input_remaining(), 8);

    // Word 1 needs 2 halfwords: freeing only 1 must stall atomically.
    assert!(audio.transfer_coded_halfword());
    assert!(!audio.push_coded_word([18, 19, 20, 21]));
    assert_eq!(audio.input_remaining(), 8);
    assert!(audio.transfer_coded_halfword());
    assert!(audio.push_coded_word([18, 19, 20, 21]));
    assert_eq!(audio.input_remaining(), 4);

    // Word 2 needs 1 halfword (skip_last): freeing 1 halfword finishes the DMA.
    assert!(audio.transfer_coded_halfword());
    assert!(audio.push_coded_word([22, 23, 0xff, 0xff]));
    assert!(!audio.input_active());
    assert_eq!(audio.take_dma_interrupts(), AUDIO_DMA_IN_INT1_BIT);
    while audio.transfer_coded_halfword() {}
    assert_eq!(audio.decoder_buffered_bytes(), 24);
}

#[test]
fn woody_audio_coded_buffer_pcm_ring_and_read_fifo_stalls_resume() {
    let mut woody = Woody::new(0x0300_0001, 0).unwrap();
    let mut host = Host::<1>::after_load([0; 16], VIDEO_INTERRUPT_STATUS, 0).unwrap();
    let mut audio = AudioPath::new();
    let frame = synthetic_layer2_mono(1, 26); // 96 bytes
    let mut coded = Vec::with_capacity(AUDIO_CODED_BYTES + 4);
    while coded.len() < AUDIO_CODED_BYTES {
        coded.extend_from_slice(&frame);
    }
    let fill_chunk = &coded[..AUDIO_CODED_BYTES];
    woody_dma_write_audio_chunk(&mut woody, &mut host, &mut audio, fill_chunk, false, false);
    assert_eq!(audio.take_dma_interrupts(), AUDIO_DMA_IN_INT1_BIT);
    assert_eq!(audio.decoder_buffered_bytes(), AUDIO_CODED_BYTES);

    // Queue 4 more bytes in Woody's write FIFO: handoff stalls because coded buffer is full.
    woody.write_word(0x10, AUDIO_DMA_IN_BIT, &mut host).unwrap();
    assert_eq!(woody.start_audio_input(&mut audio, 0), Some(4));
    assert!(woody.push_audio_word(&mut audio, [0xff, 0xfd, 0x14, 0xc0]));
    assert_eq!(audio.take_dma_interrupts(), AUDIO_DMA_IN_INT1_BIT);
    assert!(!audio.transfer_coded_halfword());
    assert_eq!(audio.write_fifo_bytes(), 4);

    // Decoding 1 frame frees 96 coded bytes and unblocks the stalled write FIFO.
    assert!(matches!(audio.step_decode(), AudioDecodeStep::Frame(_)));
    assert_eq!(audio.pcm_ring_samples(), AUDIO_MAX_SAMPLES);
    assert!(audio.transfer_coded_halfword());
    assert!(audio.transfer_coded_halfword());
    assert!(!audio.transfer_coded_halfword());
    assert_eq!(audio.write_fifo_bytes(), 0);

    // Decoding a 2nd frame fills the 2,304-sample PCM ring; a 3rd stalls cleanly.
    assert!(matches!(audio.step_decode(), AudioDecodeStep::Frame(_)));
    assert_eq!(audio.pcm_ring_samples(), PCM_RING_SAMPLES);
    assert_eq!(audio.pcm_ring_free_samples(), 0);
    let buffered_before_stall = audio.decoder_buffered_bytes();
    assert_eq!(audio.step_decode(), AudioDecodeStep::OutputStalled);
    assert_eq!(audio.decoder_buffered_bytes(), buffered_before_stall);

    // Fill Woody's 16-byte (4-word) read FIFO; 5th push stalls.
    for _ in 0..4 {
        assert!(audio.transfer_pcm_to_read_fifo());
    }
    assert_eq!(audio.read_fifo_bytes(), AUDIO_READ_FIFO_BYTES);
    assert_eq!(audio.read_fifo_free_bytes(), 0);
    assert!(!audio.transfer_pcm_to_read_fifo());

    // Start a 1-frame (4,608-byte) output DMA, pause via ADMA_OUT clear, then resume.
    woody
        .write_word(0x10, AUDIO_DMA_OUT_BIT, &mut host)
        .unwrap();
    assert_eq!(woody.start_audio_output(&mut audio, 4608 - 4), Some(4608));
    assert!(woody.pop_audio_word(&mut audio).is_some());
    assert!(woody.pop_audio_word(&mut audio).is_some());

    // Clearing ADMA_OUT pauses pop without decrementing count or raising OUTPUT_UNDERFLOW.
    woody
        .write_word(0x14, AUDIO_DMA_OUT_BIT, &mut host)
        .unwrap();
    let remaining_paused = audio.output_remaining();
    assert_eq!(woody.pop_audio_word(&mut audio), None);
    assert_eq!(audio.output_remaining(), remaining_paused);
    assert!(!audio.status().contains(AudioStatus::OUTPUT_UNDERFLOW));

    // Re-enable ADMA_OUT and drain until 1,151 pairs have left the PCM ring (still stalled).
    woody
        .write_word(0x10, AUDIO_DMA_OUT_BIT, &mut host)
        .unwrap();
    let mut popped = 2_usize;
    while audio.pcm_ring_free_samples() < AUDIO_MAX_SAMPLES - 1 {
        if audio.read_fifo_bytes() > 0 && popped < AUDIO_MAX_SAMPLES {
            assert!(woody.pop_audio_word(&mut audio).is_some());
            popped += 1;
        }
        assert!(audio.transfer_pcm_to_read_fifo());
    }
    assert_eq!(audio.pcm_ring_free_samples(), AUDIO_MAX_SAMPLES - 1);
    assert_eq!(audio.step_decode(), AudioDecodeStep::OutputStalled);

    // Moving one more pair into the read FIFO reaches exact free == MAX_SAMPLES and unblocks.
    if audio.read_fifo_free_bytes() == 0 {
        assert!(woody.pop_audio_word(&mut audio).is_some());
        popped += 1;
    }
    assert!(audio.transfer_pcm_to_read_fifo());
    assert_eq!(audio.pcm_ring_free_samples(), AUDIO_MAX_SAMPLES);
    assert!(matches!(audio.step_decode(), AudioDecodeStep::Frame(_)));

    while popped < AUDIO_MAX_SAMPLES {
        while audio.read_fifo_bytes() == 0 {
            assert!(audio.transfer_pcm_to_read_fifo());
        }
        assert!(woody.pop_audio_word(&mut audio).is_some());
        popped += 1;
    }
    assert!(!audio.output_active());
    assert_eq!(audio.take_dma_interrupts(), AUDIO_DMA_OUT_INT1_BIT);
}

#[test]
fn audio_coded_handoff_stalls_with_one_free_byte_without_splitting_halfword() {
    let mut woody = Woody::new(0x0300_0001, 0).unwrap();
    let mut host = Host::<1>::after_load([0; 16], VIDEO_INTERRUPT_STATUS, 0).unwrap();
    let mut audio = AudioPath::new();

    // 42 padded 44.1 kHz Layer II mono frames (105 bytes each = 4,410 bytes total).
    let odd_frame = synthetic_layer2_mono_padded(0, true, 26);
    assert_eq!(odd_frame.len(), 105);
    let mut stream = Vec::with_capacity(42 * 105);
    for _ in 0..42 {
        stream.extend_from_slice(&odd_frame);
    }
    let expected = reference_decode_pcm_words(&stream);

    // Fill all 4,096 bytes, decode Frame 0 (-105 -> 3,991), then push 104 bytes -> 4,095
    // buffered (exactly 1 free byte in top-mpeg1-audio's coded buffer).
    woody_dma_write_audio_chunk(
        &mut woody,
        &mut host,
        &mut audio,
        &stream[..4096],
        false,
        false,
    );
    assert_eq!(audio.take_dma_interrupts(), AUDIO_DMA_IN_INT1_BIT);
    assert_eq!(audio.decoder_buffered_bytes(), AUDIO_CODED_BYTES);

    let mut actual = Vec::new();
    let AudioDecodeStep::Frame(f0) = audio.step_decode() else {
        panic!("expected frame 0");
    };
    assert_eq!(f0.header.sample_hz, 44_100);
    assert!(!f0.damaged);
    assert_eq!(audio.decoder_buffered_bytes(), 3991);

    woody_dma_write_audio_chunk(
        &mut woody,
        &mut host,
        &mut audio,
        &stream[4096..4200],
        false,
        false,
    );
    assert_eq!(audio.take_dma_interrupts(), AUDIO_DMA_IN_INT1_BIT);
    assert_eq!(audio.decoder_buffered_bytes(), AUDIO_CODED_BYTES - 1);

    // Queue the next 4 stream bytes into Woody's write FIFO: handoff must stall at 1 free byte
    // rather than splitting a halfword.
    woody.write_word(0x10, AUDIO_DMA_IN_BIT, &mut host).unwrap();
    assert_eq!(woody.start_audio_input(&mut audio, 0), Some(4));
    assert!(woody.push_audio_word(&mut audio, stream[4200..4204].try_into().unwrap()));
    assert_eq!(audio.take_dma_interrupts(), AUDIO_DMA_IN_INT1_BIT);
    assert!(!audio.transfer_coded_halfword());
    assert_eq!(audio.write_fifo_bytes(), 4);
    assert_eq!(audio.decoder_buffered_bytes(), AUDIO_CODED_BYTES - 1);

    // Decoding Frame 1 frees 105 bytes and lets both queued halfwords cross intact.
    assert!(matches!(audio.step_decode(), AudioDecodeStep::Frame(_)));
    assert!(audio.transfer_coded_halfword());
    assert!(audio.transfer_coded_halfword());
    assert!(!audio.transfer_coded_halfword());
    assert_eq!(audio.write_fifo_bytes(), 0);

    woody_dma_drain_pcm_words(
        &mut woody,
        &mut host,
        &mut audio,
        AUDIO_MAX_SAMPLES * 2,
        &mut actual,
    );
    // Decode and drain 2 more frames (210 coded bytes) so the remaining 206 bytes fit cleanly.
    for _ in 0..2 {
        let AudioDecodeStep::Frame(info) = audio.step_decode() else {
            panic!("expected buffered odd-length frame");
        };
        assert!(!info.damaged);
    }
    woody_dma_drain_pcm_words(
        &mut woody,
        &mut host,
        &mut audio,
        AUDIO_MAX_SAMPLES * 2,
        &mut actual,
    );
    woody_dma_write_audio_chunk(
        &mut woody,
        &mut host,
        &mut audio,
        &stream[4204..],
        false,
        true,
    );
    assert_eq!(audio.take_dma_interrupts(), AUDIO_DMA_IN_INT1_BIT);

    while let AudioDecodeStep::Frame(info) = audio.step_decode() {
        assert!(!info.damaged);
        woody_dma_drain_pcm_words(&mut woody, &mut host, &mut audio, info.samples, &mut actual);
    }
    assert_eq!(audio.decoder_buffered_bytes(), 0);
    assert_eq!(actual, expected);
}

#[test]
fn woody_audio_reset_clears_fifos_decoder_ring_transfers_and_irqs() {
    let mut woody = Woody::new(0x0300_0001, 0).unwrap();
    let mut host = Host::<1>::after_load([0; 16], VIDEO_INTERRUPT_STATUS, 0).unwrap();
    let mut audio = AudioPath::new();
    audio.set_irq_enable(AudioStatus::DECODER_EVENTS);

    // Populate decoder, PCM ring, read FIFO, write FIFO, active DMAs, GPIO0 pulse and IRQ latches.
    let mut two_frames = synthetic_layer2_mono(1, 26);
    two_frames.extend_from_slice(&synthetic_layer2_mono(1, 26));
    woody_dma_write_audio_chunk(&mut woody, &mut host, &mut audio, &two_frames, false, false);
    assert!(matches!(audio.step_decode(), AudioDecodeStep::Frame(_)));
    assert!(audio.transfer_pcm_to_read_fifo());
    assert!(audio.interrupt_asserted());

    woody
        .write_word(
            0x10,
            AUDIO_DMA_IN_BIT | AUDIO_DMA_OUT_BIT | AUDIO_GPIODIR0_BIT,
            &mut host,
        )
        .unwrap();
    assert_eq!(woody.start_audio_input(&mut audio, 4), Some(8));
    assert!(woody.push_audio_word(&mut audio, [1, 2, 3, 4]));
    assert_eq!(woody.start_audio_output(&mut audio, 4), Some(8));

    // Mid-stream abort cancels active descriptors without flushing queued data or decoder state.
    audio.abort_input();
    audio.abort_output();
    assert!(!audio.input_active() && !audio.output_active());
    assert_eq!(audio.write_fifo_bytes(), 4);
    assert_eq!(audio.read_fifo_bytes(), 4);

    // Restart active transfers to exercise soft and hard resets.
    assert_eq!(woody.start_audio_input(&mut audio, 4), Some(8));
    assert_eq!(woody.start_audio_output(&mut audio, 4), Some(8));

    // Soft decoder reset flushes decoder, PCM ring and read FIFO while keeping IRQ enable
    // and active DMA transfers intact.
    audio.reset_decoder();
    assert_eq!(audio.decoder_buffered_bytes(), 0);
    assert_eq!(audio.last_header(), None);
    assert_eq!(audio.pcm_ring_samples(), 0);
    assert_eq!(audio.read_fifo_bytes(), 0);
    assert_eq!(audio.irq_enable(), AudioStatus::DECODER_EVENTS);
    assert!(audio.input_active() && audio.output_active());
    assert_eq!(audio.write_fifo_bytes(), 4);

    // Latch an unconsumed GPIO0 clear pulse, then issue Portfolio's set-only RESETAUDIO write
    // alongside another control bit: RESETAUDIO self-clears while ADMA_IN stays latched.
    pulse_woody_gpio0(&mut woody, &mut host);
    woody
        .write_word(0x10, AUDIO_RESET_BIT | AUDIO_DMA_IN_BIT, &mut host)
        .unwrap();
    assert_eq!(woody.control() & AUDIO_RESET_BIT, 0);
    assert_ne!(woody.control() & AUDIO_DMA_IN_BIT, 0);
    assert!(woody.audio_reset_pending());
    assert!(!woody.push_audio_word(&mut audio, [5, 6, 7, 8]));
    assert_eq!(woody.pop_audio_word(&mut audio), None);
    assert!(woody.sync_audio_reset(&mut audio));
    assert!(!woody.audio_reset_pending());
    assert!(!woody.sync_audio_reset(&mut audio));

    // Writing reset bits to FMVCNTL_C never triggers a reset strobe.
    woody
        .write_word(0x14, AUDIO_RESET_BIT | FMV_RESET_BIT, &mut host)
        .unwrap();
    assert!(!woody.audio_reset_pending());

    assert!(!audio.input_active() && !audio.output_active());
    assert_eq!(audio.write_fifo_bytes(), 0);
    assert_eq!(audio.read_fifo_bytes(), 0);
    assert_eq!(audio.decoder_buffered_bytes(), 0);
    assert_eq!(audio.pcm_ring_samples(), 0);
    assert_eq!(audio.last_header(), None);
    assert_eq!(audio.status(), AudioStatus::EMPTY);
    assert_eq!(audio.irq_enable(), AudioStatus::EMPTY);
    assert!(!audio.interrupt_asserted());
    assert_eq!(audio.take_dma_interrupts(), 0);

    // The earlier unconsumed GPIO0 pulse was discarded by reset and cannot swallow a new IRQ.
    audio.set_irq_enable(AudioStatus::OUTPUT_UNDERFLOW);
    assert_eq!(woody.start_audio_output(&mut audio, 0), Some(4));
    assert_eq!(woody.pop_audio_word(&mut audio), None);
    assert!(audio.interrupt_asserted());
    assert!(!woody.acknowledge_audio_interrupt(&mut audio));
    assert!(audio.interrupt_asserted());

    // Set-only subsystem reset (FMVCNTL bit 1) also self-clears and resets cleanly.
    woody.write_word(0x10, FMV_RESET_BIT, &mut host).unwrap();
    assert_eq!(woody.control() & FMV_RESET_BIT, 0);
    assert!(woody.audio_reset_pending());
    assert_eq!(woody.start_audio_input(&mut audio, 0), None);
    assert_eq!(woody.start_audio_output(&mut audio, 0), None);
    assert!(woody.sync_audio_reset(&mut audio));

    // Clean decode immediately after set-only reset without writing FMVCNTL_C.
    let expected = reference_decode_pcm_words(&two_frames);
    woody_dma_write_audio_chunk(&mut woody, &mut host, &mut audio, &two_frames, false, false);
    assert_eq!(audio.take_dma_interrupts(), AUDIO_DMA_IN_INT1_BIT);
    let mut actual = Vec::new();
    while let AudioDecodeStep::Frame(info) = audio.step_decode() {
        woody_dma_drain_pcm_words(&mut woody, &mut host, &mut audio, info.samples, &mut actual);
    }
    assert_eq!(actual, expected);
}

#[test]
fn woody_audio_gpio0_pulse_and_shared_pdint_handshake() {
    let mut woody = Woody::new(0x0300_0001, 0).unwrap();
    let mut host = Host::<1>::after_load([0; 16], VIDEO_INTERRUPT_STATUS, 1 << 6).unwrap();
    host.program_ready();
    let mut audio = AudioPath::new();
    let mut clio = Clio::power_on(ClioRevision::Green, ClioStandard::Ntsc);
    assert_eq!(clio.write_word(0x68, 1 << 2), ClioWriteOutcome::Done);

    audio.set_irq_enable(AudioStatus::OUTPUT_UNDERFLOW);

    // Pause on an empty read FIFO must NOT raise OUTPUT_UNDERFLOW; popping while enabled does,
    // including mid-transfer after an earlier word succeeded.
    let mut frames = synthetic_layer2_mono(1, 26);
    frames.extend_from_slice(&synthetic_layer2_mono(1, 26));
    woody_dma_write_audio_chunk(&mut woody, &mut host, &mut audio, &frames, false, false);
    assert!(matches!(audio.step_decode(), AudioDecodeStep::Frame(_)));
    assert!(audio.transfer_pcm_to_read_fifo());

    woody
        .write_word(0x10, AUDIO_DMA_OUT_BIT, &mut host)
        .unwrap();
    assert_eq!(woody.start_audio_output(&mut audio, 4), Some(8));
    assert!(woody.pop_audio_word(&mut audio).is_some());
    assert_eq!(audio.read_fifo_bytes(), 0);
    assert_eq!(audio.output_remaining(), 4);

    // Clearing ADMA_OUT while read FIFO is empty pauses cleanly with no underflow.
    woody
        .write_word(0x14, AUDIO_DMA_OUT_BIT, &mut host)
        .unwrap();
    assert_eq!(woody.pop_audio_word(&mut audio), None);
    assert!(!audio.status().contains(AudioStatus::OUTPUT_UNDERFLOW));
    assert!(!audio.interrupt_asserted());

    // Re-enabling ADMA_OUT with an empty read FIFO triggers mid-transfer OUTPUT_UNDERFLOW.
    woody
        .write_word(0x10, AUDIO_DMA_OUT_BIT, &mut host)
        .unwrap();
    assert_eq!(woody.pop_audio_word(&mut audio), None);
    assert_eq!(audio.output_remaining(), 4);
    assert!(audio.status().contains(AudioStatus::OUTPUT_UNDERFLOW));
    assert!(audio.interrupt_asserted());
    clio.set_pdint(woody.interrupt_asserted_with_audio(&host, &audio));
    assert_eq!(clio.int1_pending_effective(), 1 << 2);
    assert!(clio.fiq_asserted());

    // Clearing status flags alone or pulsing GPIO0 without GPIODIR0 keeps PDINT asserted.
    audio.clear_status(AudioStatus::OUTPUT_UNDERFLOW);
    assert!(audio.interrupt_asserted());
    pulse_woody_gpio0(&mut woody, &mut host);
    assert!(!woody.acknowledge_audio_interrupt(&mut audio));
    assert!(audio.interrupt_asserted());

    // Clearing GPIO0 and GPIODIR0 in one FMVCNTL_C write still latches the clear pulse.
    woody
        .write_word(0x10, AUDIO_GPIODIR0_BIT | AUDIO_GPIO0_BIT, &mut host)
        .unwrap();
    woody
        .write_word(0x14, AUDIO_GPIODIR0_BIT | AUDIO_GPIO0_BIT, &mut host)
        .unwrap();
    assert!(woody.acknowledge_audio_interrupt(&mut audio));
    assert!(!audio.interrupt_asserted());
    clio.set_pdint(woody.interrupt_asserted_with_audio(&host, &audio));
    assert!(!clio.fiq_asserted());

    // Shared PDINT: Audio + Woody VSync + CL450 all active must stay asserted until
    // all three sources are acknowledged independently.
    woody
        .write_word(0x10, AUDIO_GPIODIR0_BIT, &mut host)
        .unwrap();
    assert_eq!(woody.pop_audio_word(&mut audio), None);
    assert!(audio.interrupt_asserted());
    woody.write_word(0x10, 1, &mut host).unwrap();
    woody.signal_vsync_interrupt();
    host.signal(1 << 6);
    host.publish_interrupt();
    clio.set_pdint(woody.interrupt_asserted_with_audio(&host, &audio));
    assert!(clio.fiq_asserted());

    pulse_woody_gpio0(&mut woody, &mut host);
    assert!(woody.acknowledge_audio_interrupt(&mut audio));
    assert!(woody.interrupt_asserted_with_audio(&host, &audio));

    woody.write_word(0x30, 1, &mut host).unwrap();
    assert!(woody.interrupt_asserted_with_audio(&host, &audio));

    let ctrl = woody_read_cl450(&mut woody, &mut host, 0x90).unwrap();
    woody_write_cl450(&mut woody, &mut host, 0x90, ctrl | 0x80).unwrap();
    assert!(!woody.interrupt_asserted_with_audio(&host, &audio));
    clio.set_pdint(woody.interrupt_asserted_with_audio(&host, &audio));
    assert!(!clio.fiq_asserted());
}

fn assert_clio_edge_irq(clio: &mut Clio, mask: u32) {
    clio.raise_int1(mask);
    assert_eq!(clio.int1_pending_effective(), mask);
    assert!(clio.fiq_asserted());
    assert_eq!(clio.write_word(0x64, mask), ClioWriteOutcome::Done);
    assert!(!clio.fiq_asserted());
}

#[test]
fn woody_audio_dma_completion_damaged_stream_and_sample_rate_irqs() {
    let mut woody = Woody::new(0x0300_0001, 0).unwrap();
    let mut host = Host::<1>::after_load([0; 16], VIDEO_INTERRUPT_STATUS, 0).unwrap();
    let mut audio = AudioPath::new();
    let mut clio = Clio::power_on(ClioRevision::Green, ClioStandard::Ntsc);
    assert_eq!(
        clio.write_word(0x68, AUDIO_DMA_IN_INT1_BIT | AUDIO_DMA_OUT_INT1_BIT),
        ClioWriteOutcome::Done
    );
    woody
        .write_word(0x10, AUDIO_GPIODIR0_BIT, &mut host)
        .unwrap();
    audio.set_irq_enable(AudioStatus::SAMPLE_RATE_CHANGED.union(AudioStatus::STREAM_DAMAGED));

    let mut mixed = Vec::new();
    mixed.extend_from_slice(&synthetic_layer2_mono(1, 26)); // 48 kHz good
    mixed.extend_from_slice(&synthetic_layer2_mono(1, 26)); // 48 kHz good
    mixed.extend_from_slice(&synthetic_layer2_mono(1, 31)); // 48 kHz damaged granule
    mixed.extend_from_slice(&[0x12, 0x34, 0x56, 0x78]); // junk bytes
    mixed.extend_from_slice(&synthetic_layer2_mono(0, 26)); // 44.1 kHz good
    mixed.extend_from_slice(&synthetic_layer2_mono(0, 26)); // 44.1 kHz good

    // Input DMA completion fires CLIO INT1 bit 6 (DEXTW).
    woody_dma_write_audio_chunk(&mut woody, &mut host, &mut audio, &mixed, false, false);
    let in_mask = audio.take_dma_interrupts();
    assert_eq!(in_mask, AUDIO_DMA_IN_INT1_BIT);
    assert_clio_edge_irq(&mut clio, in_mask);

    // Frame 0 decodes at 48 kHz (FRAME_DECODED masked); output DMA fires CLIO INT1 bit 7 (DEXTR).
    let AudioDecodeStep::Frame(f0) = audio.step_decode() else {
        panic!("expected frame 0");
    };
    assert_eq!(f0.header.sample_hz, 48_000);
    assert!(!f0.damaged && !audio.interrupt_asserted());

    woody
        .write_word(0x10, AUDIO_DMA_OUT_BIT, &mut host)
        .unwrap();
    assert_eq!(woody.start_audio_output(&mut audio, 0), Some(4));
    assert!(audio.transfer_pcm_to_read_fifo());
    assert!(woody.pop_audio_word(&mut audio).is_some());
    assert!(!audio.output_active());
    let out_mask = audio.take_dma_interrupts();
    assert_eq!(out_mask, AUDIO_DMA_OUT_INT1_BIT);
    assert_clio_edge_irq(&mut clio, out_mask);

    let mut discard = Vec::new();
    woody_dma_drain_pcm_words(
        &mut woody,
        &mut host,
        &mut audio,
        AUDIO_MAX_SAMPLES - 1,
        &mut discard,
    );

    // Frame 1 (good) + Frame 2 (damaged granule -> STREAM_DAMAGED IRQ).
    assert!(matches!(audio.step_decode(), AudioDecodeStep::Frame(_)));
    let AudioDecodeStep::Frame(f2) = audio.step_decode() else {
        panic!("expected damaged frame 2");
    };
    assert!(f2.damaged && audio.status().contains(AudioStatus::STREAM_DAMAGED));
    assert!(audio.interrupt_asserted());
    audio.clear_status(AudioStatus::STREAM_DAMAGED);
    pulse_woody_gpio0(&mut woody, &mut host);
    assert!(woody.acknowledge_audio_interrupt(&mut audio));
    assert!(!audio.interrupt_asserted());

    woody_dma_drain_pcm_words(
        &mut woody,
        &mut host,
        &mut audio,
        AUDIO_MAX_SAMPLES * 2,
        &mut discard,
    );

    // Junk skip raises STREAM_DAMAGED, then 44.1 kHz frame raises SAMPLE_RATE_CHANGED.
    assert_eq!(
        audio.step_decode(),
        AudioDecodeStep::Skipped {
            stream_offset: 288,
            bytes: 4,
        }
    );
    assert!(audio.status().contains(AudioStatus::STREAM_DAMAGED) && audio.interrupt_asserted());
    audio.clear_status(AudioStatus::STREAM_DAMAGED);
    pulse_woody_gpio0(&mut woody, &mut host);
    assert!(woody.acknowledge_audio_interrupt(&mut audio));

    let AudioDecodeStep::Frame(f3) = audio.step_decode() else {
        panic!("expected 44.1 kHz frame 3");
    };
    assert_eq!(f3.header.sample_hz, 44_100);
    assert_eq!(audio.last_header().map(|h| h.sample_hz), Some(44_100));
    assert!(audio.status().contains(AudioStatus::SAMPLE_RATE_CHANGED));
    assert!(audio.interrupt_asserted());
}
