// SPDX-License-Identifier: MPL-2.0
//! Tests of the board map, the clocks and the serial and sector formats.

use top_mcd212::regs::Channel as VideoChannel;

use crate::board::{Device, In4Owner, decode};
use crate::dvc::{
    self, DECODER_DRAM_UNLOCK_WRITES, PixelClock, State as DvcState, Target as DvcTarget,
};
use crate::firmware::CARTRIDGE_ROM_BYTES;
use crate::pointing::{BAUD_STANDARD, BITS_PER_BYTE, DeviceClass, Motion};
use crate::sector::{self, Class, EDC_POLYNOMIAL, Header, SECTOR_BYTES, Subheader, Submode};
use crate::slave::{
    ANSWER_DELAY, Action, Channel, Command, DISC_STATUS_DELAY, Disc, POINTER_ACTIVE,
    POINTER_BUTTON_1, POINTER_BUTTON_2, POINTER_MAX_X, Player, Slave,
};
use crate::timing::{self, Standard};

#[test]
fn board_ranges() {
    let cases = [
        (
            0x0007_ffff,
            Device::Dram {
                channel: VideoChannel::One,
                offset: 0x7_ffff,
            },
        ),
        (0x0008_0000, Device::Undriven),
        (
            0x0020_0400,
            Device::Dram {
                channel: VideoChannel::Two,
                offset: 0x400,
            },
        ),
        (0x0030_3c00, Device::Cdic { offset: 0x3c00 }),
        (0x0031_0005, Device::Slave { channel: Some(2) }),
        (0x0031_0004, Device::Slave { channel: None }),
        (0x0031_0008, Device::Undriven),
        (0x0032_0000, Device::Battery { offset: Some(0) }),
        (0x0032_0001, Device::Battery { offset: None }),
        (
            0x0032_3ffe,
            Device::Battery {
                offset: Some(0x1fff),
            },
        ),
        (0x0032_4000, Device::Undriven),
        (0x0040_0004, Device::Rom { offset: 4 }),
        (0x004f_fc00, Device::SystemIo { offset: 0 }),
        (
            0x004f_ffe2,
            Device::VideoRegisters {
                channel: VideoChannel::Two,
                offset: 2,
            },
        ),
        (
            0x004f_fff0,
            Device::VideoRegisters {
                channel: VideoChannel::One,
                offset: 0,
            },
        ),
        (0x0050_0000, Device::Undriven),
    ];
    for (address, device) in cases {
        assert_eq!(decode(address), device, "{address:X}");
        assert_eq!(decode(address | 0xff00_0000), device, "{address:X}");
    }
}

#[test]
fn dvc_board_ranges() {
    let cases = [
        (0x00cf_ffff, Device::Undriven),
        (
            0x00d0_0000,
            Device::Cartridge(DvcTarget::SystemRam { offset: 0 }),
        ),
        (
            0x00df_ffff,
            Device::Cartridge(DvcTarget::SystemRam { offset: 0x0f_ffff }),
        ),
        (
            0x00e0_1000,
            Device::Cartridge(DvcTarget::PixelClock { offset: 0 }),
        ),
        (
            0x00e3_1ffe,
            Device::Cartridge(DvcTarget::PixelClock { offset: 0x0ffe }),
        ),
        (
            0x00e0_3000,
            Device::Cartridge(DvcTarget::AudioRegister { offset: 0 }),
        ),
        (
            0x00e2_3024,
            Device::Cartridge(DvcTarget::AudioRegister { offset: 0x24 }),
        ),
        (
            0x00e0_4000,
            Device::Cartridge(DvcTarget::VideoRegister { offset: 0 }),
        ),
        (
            0x00e1_40da,
            Device::Cartridge(DvcTarget::VideoRegister { offset: 0xda }),
        ),
        (
            0x00e3_40f4,
            Device::Cartridge(DvcTarget::VideoRegister { offset: 0xf4 }),
        ),
        (
            0x00e0_0000,
            Device::Cartridge(DvcTarget::OtherRegister { offset: 0 }),
        ),
        (0x00e4_0000, Device::Cartridge(DvcTarget::Rom { offset: 0 })),
        (
            0x00e5_ffff,
            Device::Cartridge(DvcTarget::Rom { offset: 0x01_ffff }),
        ),
        (0x00e6_0000, Device::Cartridge(DvcTarget::Rom { offset: 0 })),
        (
            0x00e7_ffff,
            Device::Cartridge(DvcTarget::Rom { offset: 0x01_ffff }),
        ),
        (
            0x00e8_0000,
            Device::Cartridge(DvcTarget::DecoderDram { offset: 0 }),
        ),
        (
            0x00ef_ffff,
            Device::Cartridge(DvcTarget::DecoderDram { offset: 0x07_ffff }),
        ),
        (0x00f0_0000, Device::Undriven),
    ];
    for (address, device) in cases {
        assert_eq!(decode(address), device, "{address:X}");
        assert_eq!(decode(address | 0xff00_0000), device, "{address:X}");
    }
}

#[test]
fn one_line_is_960_processor_clocks_and_10_timer_ticks() {
    assert_eq!(timing::CPU_CLOCKS_PER_LINE, 960);
    assert_eq!(timing::TIMER_TICKS_PER_LINE, 10);
    assert_eq!(Standard::Hz50.cpu_hz(), (30_000_000, 2));
    assert_eq!(Standard::Hz50.crystal_periods_per_field(), 312 * 1920);
    assert_eq!(Standard::Hz60.lines_per_field(), 262);
}

#[test]
fn audio_ratios() {
    let (up, down) = timing::ADPCM_HIGH_RATIO;
    assert_eq!(timing::ADPCM_HIGH_HZ * up, timing::AUDIO_HZ * down);
    let (up, down) = timing::ADPCM_LOW_RATIO;
    assert_eq!(timing::ADPCM_LOW_HZ * up, timing::AUDIO_HZ * down);
    assert_eq!(timing::AUDIO_FRAMES_PER_SECTOR, 588);
}

#[test]
fn motion_packets_round_trip() {
    for x in [-128, -1, 0, 1, 63, 64, 127] {
        for y in [-128, -65, 0, 5, 127] {
            for buttons in 0..4 {
                let motion = Motion {
                    button_1: buttons & 1 != 0,
                    button_2: buttons & 2 != 0,
                    x,
                    y,
                };
                let bytes = motion.encode();
                assert!(bytes.iter().all(|byte| byte & 0x80 == 0));
                assert_eq!(Motion::decode(bytes), Some(motion));
            }
        }
    }
}

#[test]
fn a_known_motion_packet() {
    // Button 1, X = -1 (11 111111), Y = 64 (01 000000).
    let motion = Motion {
        button_1: true,
        button_2: false,
        x: -1,
        y: 64,
    };
    assert_eq!(motion.encode(), [0b110_0111, 0b011_1111, 0]);
    assert_eq!(Motion::decode([0, 0, 0]), None);
    assert_eq!(Motion::decode([0x40, 0x40, 0]), None);
}

#[test]
fn device_classes_and_packet_rate() {
    for class in [
        DeviceClass::Relative,
        DeviceClass::Maneuvering,
        DeviceClass::Absolute,
        DeviceClass::AbsoluteScreen,
    ] {
        let byte = class.identification();
        assert_eq!(DeviceClass::from_identification(byte), Some(class));
    }
    assert_eq!(BAUD_STANDARD / (3 * BITS_PER_BYTE), 40);
}

#[test]
fn sector_forms_fill_the_sector() {
    assert_eq!(
        sector::DATA_OFFSET + sector::FORM1_DATA_BYTES,
        sector::FORM1_EDC_OFFSET
    );
    assert_eq!(sector::FORM1_ECC_OFFSET + sector::ECC_BYTES, SECTOR_BYTES);
    assert_eq!(
        sector::DATA_OFFSET + sector::FORM2_DATA_BYTES,
        sector::FORM2_EDC_OFFSET
    );
    assert_eq!(sector::FORM2_EDC_OFFSET + 4, SECTOR_BYTES);
}

/// The constant equals the product of the two published factors.
#[test]
fn error_detection_generator() {
    let first: u64 = (1 << 16) | (1 << 15) | (1 << 2) | 1;
    let second: u64 = (1 << 16) | (1 << 2) | (1 << 1) | 1;
    let product = (0..=16)
        .filter(|bit| second & (1 << bit) != 0)
        .fold(0, |sum, bit| sum ^ (first << bit));
    assert_eq!(product, (1 << 32) | u64::from(EDC_POLYNOMIAL));
}

#[test]
fn submode_classes_and_forms() {
    let audio = Submode(Submode::AUDIO | Submode::FORM | Submode::REAL_TIME);
    assert_eq!(
        (audio.class(), audio.data_bytes()),
        (Some(Class::Audio), 2324)
    );
    assert!(audio.conforms() && audio.has(Submode::REAL_TIME));
    assert!(!Submode(Submode::AUDIO).conforms());
    assert!(!Submode(Submode::DATA | Submode::FORM).conforms());
    assert_eq!(Submode(Submode::DATA | Submode::VIDEO).class(), None);
    assert_eq!(Submode(0).class(), Some(Class::EmptyOrMessage));
}

#[test]
fn header_and_both_subheader_copies() {
    let mut bytes = [0; SECTOR_BYTES];
    bytes[12..24].copy_from_slice(&[0x00, 0x02, 0x16, 2, 1, 5, 0x64, 0x01, 1, 6, 0x64, 0x01]);
    let header = Header::of(&bytes);
    assert_eq!(
        (header.seconds, header.frames, header.mode),
        (2, 0x16, sector::MODE)
    );
    let [first, second] = Subheader::copies(&bytes);
    assert_eq!((first.file, first.channel, second.channel), (1, 5, 6));
    assert_eq!(first.submode.class(), Some(Class::Audio));
}

const PLAYER: Player = Player {
    disc: Disc::WithData,
    sixty_hertz: false,
    test_plug: false,
};

/// Reads a whole answer; an empty channel reads as FF (quirk 6).
fn answer<const N: usize>(slave: &mut Slave, channel: Channel) -> [u8; N] {
    let bytes = core::array::from_fn(|_| slave.read(channel));
    assert_eq!(slave.read(channel), 0xff);
    bytes
}

#[test]
fn slave_messages() {
    assert_eq!(
        [1, 3, 5, 7].map(Channel::at),
        [Channel::A, Channel::B, Channel::C, Channel::D].map(Some)
    );
    assert_eq!(Channel::at(2), None);
    let position = Command::of(Channel::A, 0xc5).expect("listed");
    assert_eq!(
        (position, position.bytes()),
        (Command::SetPointerPosition, 3)
    );
    assert_eq!(Command::of(Channel::B, 0x83), None);
    assert_eq!(Command::of(Channel::C, 0xcf).map(Command::bytes), Some(5));
}

#[test]
fn slave_answers_requests_after_a_delay() {
    let mut slave = Slave::RESET;
    assert_eq!(slave.write(Channel::D, 0xf0, PLAYER), None);
    assert!(!slave.interrupt());
    assert_eq!(slave.next_event(), Some(ANSWER_DELAY));
    slave.advance(ANSWER_DELAY);
    assert!(slave.interrupt());
    assert_eq!(slave.read(Channel::C), 0xf0);
    assert!(!slave.interrupt());
    assert_eq!(answer(&mut slave, Channel::C), [0x20, 0x20]);

    for (disc, code) in [(Disc::None, 0), (Disc::AudioOnly, 1), (Disc::WithData, 2)] {
        for byte in [0xb0, 0, 0, 0] {
            slave.write(Channel::D, byte, Player { disc, ..PLAYER });
        }
        slave.advance(DISC_STATUS_DELAY - 1);
        assert!(!slave.interrupt());
        slave.advance(1);
        assert!(slave.interrupt());
        assert_eq!(answer(&mut slave, Channel::D), [0xb0, 0, code, 0x15]);
    }
}

#[test]
fn slave_video_standard_raises_no_interrupt() {
    let mut slave = Slave::RESET;
    for (sixty_hertz, code) in [(true, 1), (false, 2)] {
        let player = Player {
            sixty_hertz,
            ..PLAYER
        };
        slave.write(Channel::D, 0xf6, player);
        assert_eq!(slave.next_event(), None);
        slave.advance(u16::MAX);
        assert!(!slave.interrupt());
        assert_eq!(answer(&mut slave, Channel::C), [0xf6, code]);
    }
}

#[test]
fn slave_pointer_position_and_state() {
    let mut slave = Slave::RESET;
    // X = 0b101_0000011 = 643, Y = 0b0111_000101 = 453.
    for byte in [0xc0 | 0b00_0101, 0b0101_0111, 0b000_0011] {
        assert_eq!(slave.write(Channel::A, byte, PLAYER), None);
    }
    assert_eq!(slave.pointer(), (643, 453));

    slave.move_pointer(0, 0, false, false);
    assert!(!slave.interrupt());
    slave.move_pointer(1, -3, true, false);
    assert!(slave.interrupt());
    // X = 644 = 5 * 128 + 4, Y = 450 = 3 * 128 + 66.
    assert_eq!(
        answer(&mut slave, Channel::A),
        [POINTER_ACTIVE | POINTER_BUTTON_1 | 5, 4, 3, 66]
    );
    slave.move_pointer(i16::MAX, i16::MIN, false, true);
    assert_eq!(slave.pointer(), (POINTER_MAX_X, 0));
    assert_eq!(
        slave.read(Channel::A),
        POINTER_ACTIVE | POINTER_BUTTON_2 | 5
    );
}

#[test]
fn slave_leaves_board_work_to_the_caller() {
    let mut slave = Slave::RESET;
    assert_eq!(
        slave.write(Channel::C, 0x82, PLAYER),
        Some(Action::Mute(true))
    );
    assert_eq!(
        slave.write(Channel::C, 0x8a, PLAYER),
        Some(Action::ResetProcessor)
    );
    assert_eq!(slave.write(Channel::B, 0x55, PLAYER), None);
    let mut last = None;
    for byte in [0xc0, 1, 45, 2, 46] {
        // A message on another channel does not disturb this one.
        slave.write(Channel::A, 0x83, PLAYER);
        last = slave.write(Channel::C, byte, PLAYER);
    }
    assert_eq!(last, Some(Action::Attenuate([1, 45, 2, 46])));
    let mut last = slave.write(Channel::C, 0xf0, PLAYER);
    for byte in 1..=16 {
        assert_eq!(last, None);
        last = slave.write(Channel::C, byte, PLAYER);
    }
    assert_eq!(
        last,
        Some(Action::Display(core::array::from_fn(|n| {
            u8::try_from(n + 1).unwrap()
        })))
    );
}

#[test]
fn dvc_rom_interleave_places_high_bytes_at_even_offsets() {
    extern crate alloc;
    use alloc::{boxed::Box, vec};

    let mut high: Box<[u8; CARTRIDGE_ROM_BYTES]> = vec![0u8; CARTRIDGE_ROM_BYTES]
        .into_boxed_slice()
        .try_into()
        .unwrap();
    let mut low: Box<[u8; CARTRIDGE_ROM_BYTES]> = vec![0u8; CARTRIDGE_ROM_BYTES]
        .into_boxed_slice()
        .try_into()
        .unwrap();
    for i in 0..CARTRIDGE_ROM_BYTES {
        high[i] = u8::try_from(i & 0xff).unwrap();
        low[i] = u8::try_from((i.wrapping_mul(3) ^ 0xa5) & 0xff).unwrap();
    }
    let mut rom: Box<[u8; dvc::ROM_BYTES]> = vec![0u8; dvc::ROM_BYTES]
        .into_boxed_slice()
        .try_into()
        .unwrap();
    dvc::interleave_rom(&high, &low, &mut rom);
    assert_eq!(rom[0], high[0]);
    assert_eq!(rom[1], low[0]);
    assert_eq!(rom[2], high[1]);
    assert_eq!(rom[3], low[1]);
    assert_eq!(rom[dvc::ROM_BYTES - 2], high[CARTRIDGE_ROM_BYTES - 1]);
    assert_eq!(rom[dvc::ROM_BYTES - 1], low[CARTRIDGE_ROM_BYTES - 1]);
}

#[test]
fn dvc_state_tracks_pixel_clock_and_decoder_dram_gate() {
    assert!(!DvcState::ABSENT.decoder_dram_unlocked());
    assert!(DvcState::ABSENT.is_valid());

    let mut state = DvcState::RESET;
    assert!(state.is_valid());
    assert_eq!(state.pixel_clock, PixelClock::Cdi);
    assert!(!state.decoder_dram_unlocked());

    // Even-byte lane write does not change bit 0 of the pixel clock register,
    // but still counts as a register write.
    state.write_register(DvcTarget::PixelClock { offset: 0 }, 0x0101, 0xff00, 0);
    assert_eq!(state.pixel_clock, PixelClock::Cdi);
    assert_eq!(state.register_writes, 1);

    // Low-byte / word write sets bit 0 -> VideoCd pixel clock.
    state.write_register(DvcTarget::PixelClock { offset: 0 }, 0x0001, 0x00ff, 0);
    assert_eq!(state.pixel_clock, PixelClock::VideoCd);
    assert_eq!(state.register_writes, 2);

    // 61 more register writes keep decoder DRAM locked (63 total).
    for _ in 0..(DECODER_DRAM_UNLOCK_WRITES - 3) {
        state.write_register(DvcTarget::VideoRegister { offset: 0xda }, 4, 0xffff, 0);
    }
    assert_eq!(state.register_writes, DECODER_DRAM_UNLOCK_WRITES - 1);
    assert!(!state.decoder_dram_unlocked());

    // The 64th write unlocks the decoder DRAM window and saturates.
    state.write_register(DvcTarget::AudioRegister { offset: 0 }, 0, 0xffff, 0);
    assert_eq!(state.register_writes, DECODER_DRAM_UNLOCK_WRITES);
    assert!(state.decoder_dram_unlocked());
    state.write_register(DvcTarget::OtherRegister { offset: 0 }, 0, 0xffff, 0);
    assert_eq!(state.register_writes, DECODER_DRAM_UNLOCK_WRITES);

    // Clearing bit 0 switches back to the CD-i pixel clock.
    state.write_register(DvcTarget::PixelClock { offset: 2 }, 0x0000, 0xffff, 0);
    assert_eq!(state.pixel_clock, PixelClock::Cdi);

    // Reset restores pixel clock and re-locks decoder DRAM while keeping presence.
    state.reset(0);
    assert_eq!(state, DvcState::RESET);
    assert!(!state.decoder_dram_unlocked());

    // Validation rejects out-of-range write counts and non-idle absent states.
    let mut bad = DvcState::RESET;
    bad.register_writes = DECODER_DRAM_UNLOCK_WRITES + 1;
    assert!(!bad.is_valid());
    let mut bad_absent = DvcState::ABSENT;
    bad_absent.pixel_clock = PixelClock::VideoCd;
    assert!(!bad_absent.is_valid());
}

#[test]
fn dvc_video_latches_masked_retraces_until_a_status_read() {
    // Single source, dvc quirk 6. The vector field spans both lanes.
    let video = |offset| DvcTarget::VideoRegister { offset };
    let mut state = DvcState::RESET;
    for offset in [0x60, 0x62, 0xdc] {
        assert_eq!(state.read_register(video(offset), 0), Some(0));
    }
    state.vertical_blank();
    assert!(!state.interrupt());
    assert!(state.is_valid());
    state.write_register(video(0x61), 0x00ff, 0x00ff, 0);
    assert!(!state.interrupt());
    state.write_register(video(0x60), 0x0800, 0xff00, 0);
    assert!(state.interrupt());
    assert_eq!(state.read_register(video(0x60), 0), Some(0x08ff));
    state.write_register(video(0xdc), 0xfa00, 0xff00, 0);
    state.write_register(video(0xdd), 0x00d4, 0x00ff, 0);
    assert_eq!(state.read_register(video(0xdc), 0), Some(0xfad4));
    assert_eq!(state.vector(), 0x5a);
    state.write_register(video(0x60), 0, 0xff00, 0);
    assert!(!state.interrupt());
    state.write_register(video(0x62), 0xffff, 0xffff, 0);
    assert_eq!(state.read_register(video(0x62), 0), Some(0x0800));
    state.write_register(video(0x60), 0xffff, 0xffff, 0);
    assert!(!state.interrupt());
    state.vertical_blank();
    state.vertical_blank();
    assert!(state.interrupt());
    assert_eq!(state.read_register(video(0x63), 0), Some(0x0800));
    assert_eq!(state.read_register(video(0x62), 0), Some(0));
    assert!(!state.interrupt());
    state.reset(0);
    assert_eq!(state, DvcState::RESET);

    let mut absent = DvcState::ABSENT;
    absent.vertical_blank();
    absent.write_register(video(0x60), 0xffff, 0xffff, 0);
    assert_eq!(absent.read_register(video(0x60), 0), None);
    assert_eq!(absent, DvcState::ABSENT);
    absent.video_status = 0x0800;
    assert!(!absent.is_valid());
    state.video_status = 1;
    assert!(!state.is_valid());
}

#[test]
fn dvc_state_needs_one_write_per_changed_control_register() {
    let mut state = DvcState::RESET;
    state.video_enable = 0x0800;
    assert!(!state.is_valid());
    state.register_writes = 1;
    assert!(state.is_valid());
    state.interrupt_control = 0x02d4;
    assert!(!state.is_valid());
    state.register_writes = 2;
    assert!(state.is_valid());
    state.pixel_clock = PixelClock::VideoCd;
    assert!(!state.is_valid());
    state.register_writes = 3;
    assert!(state.is_valid());
}

#[test]
fn in4_owner_latch_keeps_first_requester_until_it_drops() {
    let mut owner = In4Owner::None;
    assert!(!owner.update(false, false));
    assert_eq!(owner, In4Owner::None);

    // Same-tick tie from idle is a board choice (U-4605).
    assert!(owner.update(true, true));
    assert_eq!(owner, In4Owner::Cdic);
    assert!(!owner.update(false, false));

    // Cartridge asks first, then CDIC asks: cartridge keeps IN4.
    assert!(owner.update(false, true));
    assert_eq!(owner, In4Owner::Cartridge);
    assert!(owner.update(true, true));
    assert_eq!(owner, In4Owner::Cartridge);

    // Cartridge drops while CDIC still asks: handoff to CDIC.
    assert!(owner.update(true, false));
    assert_eq!(owner, In4Owner::Cdic);

    // Cartridge asks again while CDIC holds: CDIC keeps IN4.
    assert!(owner.update(true, true));
    assert_eq!(owner, In4Owner::Cdic);

    // Both drop -> None.
    assert!(!owner.update(false, false));
    assert_eq!(owner, In4Owner::None);
}
