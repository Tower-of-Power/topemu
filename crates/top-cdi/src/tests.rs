// SPDX-License-Identifier: MPL-2.0
//! Tests of the board map, the clocks and the serial and sector formats.

use top_mcd212::regs::Channel as VideoChannel;

use crate::board::{Device, decode};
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
        sector::FORM2_RESERVED_OFFSET
    );
    assert_eq!(sector::FORM2_RESERVED_OFFSET + 4, SECTOR_BYTES);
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
        (header.seconds, header.sectors, header.mode),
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
