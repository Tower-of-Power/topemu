// SPDX-License-Identifier: MPL-2.0
//! Portfolio write protocol (note 1), Woody register window (notes 6–9) and
//! explicit transfer events (U-3752).

use alloc::vec;

use super::{BridgeError, MAX_ROM_BYTES, VIDEO_INTERRUPT_STATUS, VideoInput, Woody};
use top_cl450::{Acceptance, CodedInput, Host, HostError, PacketTiming, ReferenceClock, Service};
use top_clio::{Clio, ClioRevision, ClioStandard, ClioWriteOutcome};
use top_mpeg1::{PictureKind, Reference, Step, Video};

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
