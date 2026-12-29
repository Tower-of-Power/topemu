// SPDX-License-Identifier: MPL-2.0
//! Address decode, clock ratios, video totals and console profiles.
use top_dc::map::{Target, decode};
use top_dc::profile::{Broadcast, Cable, ConsoleProfile, ConsoleRegion};
use top_dc::timing::{
    AUDIO_CLOCKS_PER_SAMPLE, AUDIO_HZ, CPU_BUS_HZ, CPU_CORE_HZ, CPU_MODULE_HZ, SAMPLE_HZ, VIDEO_HZ,
    VideoMode,
};
use top_time::DcTimebase;

/// Base address, length and target of one block.
type Block = (u32, u32, fn(u32) -> Target);

#[test]
fn every_block_at_its_first_and_last_byte() {
    let blocks: [Block; 15] = [
        (0x0000_0000, 0x0020_0000, Target::BootRom),
        (0x0020_0000, 0x0002_0000, Target::Flash),
        (0x005F_6800, 0x200, Target::SystemBus),
        (0x005F_6C00, 0x100, Target::Maple),
        (0x005F_7000, 0x100, Target::GdRom),
        (0x005F_7400, 0x100, Target::G1Control),
        (0x005F_7800, 0x100, Target::G2Control),
        (0x005F_7C00, 0x100, Target::GraphicsDma),
        (0x005F_8000, 0x2000, Target::GraphicsCore),
        (0x0070_0000, 0x8000, Target::AicaRegisters),
        (0x0080_0000, 0x0020_0000, Target::SoundRam),
        (0x0400_0000, 0x0080_0000, Target::Texture64),
        (0x0500_0000, 0x0080_0000, Target::Texture32),
        (0x0C00_0000, 0x0100_0000, Target::MainRam),
        (0x1000_0000, 0x0080_0000, Target::TaParameters),
    ];
    for (base, length, target) in blocks {
        assert_eq!(decode(base), target(0));
        assert_eq!(decode(base + length - 1), target(length - 1));
        // The three region bits do not take part.
        assert_eq!(decode(0xA000_0000 | base), target(0));
    }
}

#[test]
fn images() {
    // Main memory repeats four times in its area, in every processor region.
    for region in 0..8 {
        let prefix = region << 29;
        for image in 0..4 {
            let base = prefix | (0x0C00_0000 + image * 0x0100_0000);
            assert_eq!(decode(base), Target::MainRam(0));
            assert_eq!(decode(base + 0x00FF_FFFF), Target::MainRam(0x00FF_FFFF));
        }
        assert_eq!(decode(prefix | 0x001F_FFFF), Target::BootRom(0x001F_FFFF));
        assert_eq!(decode(prefix | 0x0020_0000), Target::Flash(0));
        assert_eq!(decode(prefix | 0x0200_0000), Target::Unmapped(0x0200_0000));
    }
    // The upper halves of areas 0, 1 and 4 repeat the lower ones, except for
    // the boot and flash ROM.
    assert_eq!(decode(0x025F_6800), Target::SystemBus(0));
    assert_eq!(decode(0x0280_0004), Target::SoundRam(4));
    assert_eq!(decode(0x0300_0000), Target::Expansion(0x0100_0000));
    assert_eq!(decode(0x0600_0004), Target::Texture64(4));
    assert_eq!(decode(0x0700_0004), Target::Texture32(4));
    assert_eq!(decode(0x1280_0004), Target::TaYuv(4));
    assert_eq!(decode(0x1300_0004), Target::TaTexture(4));
}

#[test]
fn expansion_internal_and_empty_ranges() {
    assert_eq!(decode(0x0100_0000), Target::Expansion(0x0100_0000));
    assert_eq!(decode(0x1400_0000), Target::Expansion(0x1400_0000));
    assert_eq!(decode(0x1F00_0000), Target::Internal(0x1F00_0000));
    for address in [
        0x0022_0000,
        0x0200_0000,
        0x0220_0000,
        0x023F_FFFF,
        0x0480_0000,
        0x0800_0000,
        0x1800_0000,
    ] {
        assert_eq!(decode(address), Target::Unmapped(address));
    }
}

/// The table of ADR-0060 §2, from the constants of the board.
#[test]
fn clocks_are_whole_ticks_of_the_grid() {
    for (hertz, ticks) in [
        (CPU_CORE_HZ, 2_016),
        (CPU_BUS_HZ, 4_032),
        (CPU_MODULE_HZ, 8_064),
        (VIDEO_HZ, 14_896),
        (AUDIO_HZ, 11_875),
        (SAMPLE_HZ, 9_120_000),
    ] {
        assert_eq!(hertz * ticks, DcTimebase::TICKS_PER_SECOND, "{hertz} Hz");
    }
    let video = |clocks| clocks * DcTimebase::VIDEO_CLOCK;
    assert_eq!(video(VideoMode::VGA.clocks_per_line()), 12_780_768);
    assert_eq!(video(VideoMode::VGA.clocks_per_frame()), 6_709_903_200);
    assert_eq!(video(VideoMode::NTSC.clocks_per_frame()), 13_419_806_400);
    assert_eq!(video(VideoMode::PAL.clocks_per_frame()), 16_087_680_000);
}

#[test]
fn video_totals() {
    // 525-line field rate 60 / 1.001 Hz, as the exact ratio 60 000 / 1001.
    let ntsc = VideoMode::NTSC.clocks_per_frame();
    assert_eq!(VIDEO_HZ * 2 * 1001, 60_000 * ntsc);
    // The VGA mode shows a whole frame in the time of one NTSC field.
    assert_eq!(VideoMode::VGA.clocks_per_frame() * 2, ntsc);
    assert_eq!(VIDEO_HZ, 25 * VideoMode::PAL.clocks_per_frame());
    assert_eq!(AUDIO_CLOCKS_PER_SAMPLE, 768);
}

#[test]
fn retail_profiles() {
    // The first five characters of the flash factory partition, as read from
    // consoles by the homebrew system library: 00, region, language,
    // broadcast standard.
    for (region, code) in [
        (ConsoleRegion::Japan, *b"00000"),
        (ConsoleRegion::NorthAmerica, *b"00110"),
        (ConsoleRegion::Europe, *b"00211"),
    ] {
        let profile = ConsoleProfile::retail(region);
        let digits = [
            b'0',
            b'0',
            profile.region.flash_digit(),
            profile.language.flash_digit(),
            profile.broadcast.flash_digit(),
        ];
        assert_eq!(digits, code, "{region:?}");
    }
    let europe = ConsoleProfile::retail(ConsoleRegion::Europe);
    assert_eq!(europe.broadcast, Broadcast::Pal);
    assert_eq!(europe.region.area_symbol(), b'E');
    let default = ConsoleProfile::default();
    assert_eq!(default, ConsoleProfile::retail(ConsoleRegion::Japan));
    // The cable occupies bits 9 and 8 of the port only.
    for cable in [Cable::Vga, Cable::Rgb, Cable::Composite] {
        assert_eq!(cable.port_bits() & !0x0300, 0);
    }
}

/// The pin levels of §6.1 and table 6-1 of the system architecture document.
#[test]
fn general_port() {
    let port = |cable, broadcast| {
        let profile = ConsoleProfile {
            cable,
            broadcast,
            ..ConsoleProfile::default()
        };
        profile.port_levels(0, 0) & !0b11
    };
    assert_eq!(port(Cable::Vga, Broadcast::Ntsc), 0b00_0000_0000);
    assert_eq!(port(Cable::Rgb, Broadcast::Pal), 0b10_0000_0100);
    assert_eq!(port(Cable::Composite, Broadcast::PalM), 0b11_0000_1100);
    assert_eq!(port(Cable::Composite, Broadcast::PalN), 0b11_0001_0100);
}

#[test]
fn two_port_pins_are_joined() {
    let profile = ConsoleProfile::default();
    let line = |outputs, levels| profile.port_levels(outputs, levels) & 0b11;
    // Nothing drives the line: it is pulled up.
    assert_eq!(line(0b00, 0b00), 0b11);
    for pin in [0b01, 0b10] {
        assert_eq!(line(pin, 0b00), 0b00);
        assert_eq!(line(pin, 0b11), 0b11);
        // The latch of the input does not count.
        assert_eq!(line(pin, 0b11 ^ pin), 0b00);
    }
}
