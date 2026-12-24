// SPDX-License-Identifier: MPL-2.0

use super::*;

const LOUD: Option<[u8; 4]> = Some([0x7F, 0xFF, 0x80, 0x00]);

fn command(codec: &mut Awacs, register: u32, value: u32) {
    codec.write(Register::Command, 1 << 24 | register << 12 | value);
}

#[test]
fn the_registers_have_their_numbers() {
    let mut codec = Awacs::new(REVISION_AWACS);
    let register = |number| Register::from_number(number).unwrap();
    assert_eq!(codec.read(register(2)), 0x0040_2100);
    for (number, written, read) in [
        (0, u32::MAX, 0x0001_E7FF),
        (1, 0x0155_5555, 0x0055_5555),
        (2, u32::MAX, 0x0040_2100),
        (3, 0x1234, 0x1234),
        (4, 3, 1),
    ] {
        codec.write(register(number), written);
        assert_eq!(codec.read(register(number)), read, "{number}");
    }
    assert_eq!(Register::from_number(5), None);
    codec.reset();
    assert_eq!(codec, Awacs::new(REVISION_AWACS));
}

#[test]
fn the_rate_is_in_the_control_register() {
    let mut codec = Awacs::new(REVISION_AWACS);
    let rates = [44_100, 29_400, 22_050, 17_640, 14_700, 11_025, 8_820, 7_350];
    for (select, rate) in (0..).zip(rates) {
        codec.write(Register::Control, 0x11 | select << 8);
        // The other field does not count.
        command(&mut codec, 1, (7 - select) << 3);
        assert_eq!(codec.sample_clocks() * rate, CLOCK_HZ);
    }
}

#[test]
fn a_sample_has_two_byte_orders() {
    let mut codec = Awacs::new(REVISION_AWACS);
    let sample = Some([0x12, 0x34, 0xFE, 0xDC]);
    assert_eq!(codec.play(sample).a, [0x1234, -0x0124]);
    codec.write(Register::ByteSwap, 1);
    assert_eq!(codec.play(sample).a, [0x3412, -0x2302]);
    assert_eq!(codec.play(None), Levels::default());
}

#[test]
fn each_output_has_its_mute_and_attenuation() {
    let mut codec = Awacs::new(REVISION_AWACS);
    let full = [i16::MAX, i16::MIN];
    assert_eq!(codec.play(LOUD), Levels { a: full, c: full });
    // Left by 6 dB and right by 22.5 dB on A, the reverse on C.
    command(&mut codec, 2, 4 << 6 | 15);
    command(&mut codec, 4, 15 << 6 | 4);
    let levels = codec.play(LOUD);
    assert_eq!(levels.a, [16_422, -2_457]);
    assert_eq!(levels.c, [2_457, -16_423]);
    command(&mut codec, 1, u32::from(MUTE_A));
    assert_eq!((codec.play(LOUD).a, codec.play(LOUD).c), ([0; 2], levels.c));
    command(&mut codec, 1, u32::from(MUTE_C));
    assert_eq!((codec.play(LOUD).a, codec.play(LOUD).c), (levels.a, [0; 2]));
}

#[test]
fn a_step_is_a_decibel_and_a_half() {
    // Four steps halve the level but for 0.02 dB, and each step falls.
    assert!(LEVELS.windows(2).all(|pair| pair[1] < pair[0]));
    for pair in LEVELS.windows(5) {
        let ratio = i64::from(pair[4]) * 100_000 / i64::from(pair[0]);
        assert!((50_110..=50_125).contains(&ratio), "{ratio}");
    }
}

#[test]
fn the_number_of_a_codec_register_has_three_bits() {
    let mut codec = Awacs::new(REVISION_AWACS);
    command(&mut codec, 7, 0xABC);
    assert_eq!(codec.codec_register(7), 0xABC);
    command(&mut codec, 0x3FA, 0x555);
    assert_eq!(codec.codec_register(2), 0x555);
    assert_eq!(codec.codec_register(7), 0xABC);
}

#[test]
fn an_impossible_state_is_refused() {
    let mut codec = Awacs::new(REVISION_AWACS);
    codec.write(Register::Control, u32::MAX);
    codec.write(Register::Command, u32::MAX);
    command(&mut codec, 6, 0xFFF);
    assert!(codec.is_valid() && codec.record() == [0; 4]);
    let refused = [
        Awacs {
            revision: 16,
            ..codec
        },
        Awacs {
            control: 1 << 17,
            ..codec
        },
        Awacs {
            command: 1 << 24,
            ..codec
        },
        Awacs {
            registers: [0x1000; 8],
            ..codec
        },
    ];
    assert!(refused.iter().all(|codec| !codec.is_valid()));
}
