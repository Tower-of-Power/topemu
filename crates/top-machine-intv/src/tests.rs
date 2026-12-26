// SPDX-License-Identifier: MPL-2.0
//! Wiring checks with images written here, instruction words worked by hand
//! from the CP1610 encoding in `top-cp1610`.

use alloc::{boxed::Box, vec};

use top_cp1610::{Bus, Event, Phase};
use top_intv::cartridge::{Features, MapDescription, RamRange, RomSegment, Width};

use crate::{
    BoardProfile, Cartridge, Firmware, FirmwareImage, FirmwareRole, Key, LEFT, LaunchError,
    Machine, Model, Units, VideoStandard,
};

const PROFILE: BoardProfile = BoardProfile {
    model: Model::MasterComponent,
    video: VideoStandard::Ntsc,
    voice: false,
    ecs: false,
};

fn firmware(program: &[u16]) -> Firmware {
    let mut executive = vec![0u16; 4096];
    executive[..program.len()].copy_from_slice(program);
    Firmware {
        executive: executive.into_boxed_slice(),
        grom: vec![0u8; 2048].into_boxed_slice(),
        extension: None,
    }
}

#[test]
fn program_reaches_ram_ports_and_cartridge() {
    let program = [
        0x02b8, 0x0005, // MVII #5, R0
        0x0240, 0x0200, // MVO R0, $0200
        0x0281, 0x0200, // MVI $0200, R1
        0x0282, 0x01ff, // MVI $01FF, R2: the left hand controller
        0x0001, // SDBD
        0x02bc, 0x0000, 0x0050, // MVII #$5000, R4
        0x02a3, // MVI@ R4, R3
        0x0000, // HLT
    ];
    let image: Box<[u16]> = vec![0x0155, 0x02aa].into_boxed_slice();
    let cartridge = Cartridge::new(MapDescription::standard(2), image).unwrap();
    let mut machine = Machine::power_on(PROFILE, firmware(&program), Some(cartridge)).unwrap();
    assert_eq!(machine.step(), Event::Reset);
    assert_eq!(machine.cpu().registers().r[7], 0x1000);
    machine.board_mut().controllers[LEFT].set_key(Key::One, true);

    for _ in 0..8 {
        machine.step();
    }
    assert!(machine.cpu().halted());
    let registers = machine.cpu().registers();
    assert_eq!(registers.r[0], 5);
    assert_eq!(registers.r[1], 5);
    assert_eq!(registers.r[2], 0x007e);
    assert_eq!(registers.r[3], 0x0155);
    assert_eq!(registers.r[4], 0x5001);
    assert_eq!(machine.board().ram().read_system(0), 5);
}

#[test]
fn cp1610_fills_and_resets_the_spb640_while_the_cartridge_stays_visible() {
    let mut program = vec![0x02b8, 0x035a]; // MVII #$35A, R0
    for _ in 0..64 {
        program.extend([0x0240, 0x0081]); // MVO R0, $81
    }
    program.extend([
        0x0281, 0x0081, // MVI $81, R1 (full)
        0x0001, 0x02bc, 0x00, 0x50,   // SDBD / MVII #$5000, R4
        0x02a2, // MVI@ R4, R2 (cartridge)
        0x0001, 0x02b8, 0x00, 0x04, // SDBD / MVII #$0400, R0
        0x0240, 0x0081, // MVO R0, $81 (reset)
        0x0283, 0x0081, // MVI $81, R3
        0x0285, 0x0080, // MVI $80, R5
        0x0000, // HLT
    ]);
    let cartridge = Cartridge::new(MapDescription::standard(1), vec![0x123].into()).unwrap();
    let units = Units {
        cartridge: Some(cartridge),
        speech_rom: Some(vec![0; 2048].into()),
    };
    let profile = BoardProfile {
        voice: true,
        ..PROFILE
    };
    let mut machine = Machine::power_on_with_units(profile, firmware(&program), units).unwrap();
    for _ in 0..1000 {
        machine.cycle();
    }
    assert!(machine.cpu().halted());
    let r = machine.cpu().registers().r;
    assert_eq!([r[1], r[2], r[3], r[5]], [0x8000, 0x123, 0, 0]);
    assert_eq!(machine.board().voice().unwrap().board().fifo().held(), 0);
}

#[test]
fn launch_refuses_missing_firmware_and_pal() {
    let mut short = firmware(&[]);
    short.grom = vec![0u8; 16].into_boxed_slice();
    assert_eq!(
        Machine::power_on(PROFILE, short, None).err(),
        Some(LaunchError::MissingFirmware(FirmwareRole::Grom))
    );
    let pal = BoardProfile {
        video: VideoStandard::Pal,
        ..PROFILE
    };
    assert!(Machine::power_on(pal, firmware(&[]), None).is_err());
}

#[test]
fn frame_position_follows_the_cycle_count() {
    // B $1000: an endless loop of nine-cycle branches back to itself.
    let mut machine = Machine::power_on(PROFILE, firmware(&[0x0220, 0x0001]), None).unwrap();
    for _ in 0..4000 {
        machine.step();
    }
    let board = machine.board();
    assert!(board.cycles() > 2 * 14_934);
    assert_eq!(u64::from(board.frame().cycle), board.cycles() % 14_934);
}

#[test]
fn a_frame_with_a_picture_copies_the_background_and_stops_the_processor() {
    let program = [
        0x02b8, 0x0234, // MVII #$0234, R0
        0x0240, 0x0200, // MVO R0, $0200
        0x0240, 0x02ef, // MVO R0, $02EF: the last background word
        0x0240, 0x0020, // MVO R0, $0020: the display enable strobe
        0x0220, 0x0001, // B: branch to itself
    ];
    let mut machine = Machine::power_on(PROFILE, firmware(&program), None).unwrap();
    let mut granted = 0;
    while machine.board().frame().cycle < 14_920 {
        let start = machine.board().cycles();
        if machine.step() == Event::BusReturned {
            granted += machine.board().cycles() - start;
        }
    }
    let frame = machine.board().frame();
    assert_eq!((frame.row, frame.table_row), (11, 12));
    assert_eq!(frame.row_buffer[19], 0x0234);
    assert_eq!(frame.row_buffer[0], 0);
    // Each of the fourteen requests waits for the end of a nine-cycle
    // instruction before it is granted, and costs two idle cycles after it.
    let least = 1421 - 14 * 9 + 14 * 2;
    assert!((least..=1421 + 14 * 2).contains(&granted), "{granted}");
}

#[test]
fn registers_open_in_the_cycle_after_the_acknowledge() {
    let program = [
        0x0240, 0x0020, // MVO R0, $0020: the display enable strobe
        0x0220, 0x0001, // B: branch to itself
    ];
    let mut machine = Machine::power_on(PROFILE, firmware(&program), None).unwrap();
    while machine.board().cycles() < 14_934 {
        machine.cycle();
    }
    // The frame had a picture, so nothing opens before the acknowledge.
    let board = machine.board_mut();
    board.cycle(Phase::Bar, 0x002c);
    let before = board.cycle(Phase::Dtb, 0);
    board.cycle(Phase::Intak, 0x002c);
    let after = board.cycle(Phase::Dtb, 0);
    assert_eq!((before, after), (0x000c, 0x3ff0));
}

fn run(image_offset: u32, start: u16, width: Width, page: Option<u8>) -> RomSegment {
    RomSegment {
        image_offset,
        start,
        end: start + 0x0fff,
        width,
        page,
    }
}

#[test]
fn cartridge_widths_and_overlap() {
    let mut image = vec![0xffffu16; 0x3000];
    image[0x2000] = 0x8123;
    let ram = |start, end, width| RamRange { start, end, width };
    let map = MapDescription {
        rom: vec![
            run(0, 0x5000, Width::Ten, None),
            run(0x1000, 0x6000, Width::Eight, None),
            // Later entry over part of both runs.
            RomSegment {
                end: 0x6000,
                ..run(0x2000, 0x5fff, Width::Sixteen, None)
            },
        ],
        ram: vec![
            ram(0x5100, 0x51ff, Width::Sixteen),
            ram(0x5180, 0x527f, Width::Eight),
            ram(0x9000, 0x9000, Width::Ten),
        ],
        features: Features::default(),
    };
    assert!(Cartridge::new(map.clone(), vec![0; 0x2001].into_boxed_slice()).is_err());
    let mut cartridge = Cartridge::new(map, image.into_boxed_slice()).unwrap();
    assert_eq!(cartridge.read(0x5000), Some(0x03ff));
    assert_eq!(cartridge.read(0x5fff), Some(0x8123));
    assert_eq!(cartridge.read(0x6000), Some(0xffff));
    assert_eq!(cartridge.read(0x6001), Some(0x00ff));
    assert_eq!(cartridge.read(0x7000), None);
    for (address, stored) in [(0x5100, 0xfedc), (0x5180, 0x00dc), (0x9000, 0x02dc)] {
        cartridge.write(address, 0xfedc);
        assert_eq!(cartridge.read(address), Some(stored));
    }
    // ROM ignores writes.
    cartridge.write(0x5000, 0);
    assert_eq!(cartridge.read(0x5000), Some(0x03ff));
}

#[test]
fn page_selects_are_per_segment() {
    let image: Box<[u16]> = (0..4u16)
        .flat_map(|page| core::iter::repeat_n(page + 1, 0x1000))
        .collect();
    let map = MapDescription {
        rom: vec![
            run(0, 0x5000, Width::Ten, Some(0)),
            run(0x1000, 0x5000, Width::Ten, Some(3)),
            run(0x2000, 0xf000, Width::Ten, Some(0)),
            run(0x3000, 0xf000, Width::Ten, Some(1)),
        ],
        ..MapDescription::default()
    };
    let mut cartridge = Cartridge::new(map, image).unwrap();
    let both = |cartridge: &Cartridge| (cartridge.read(0x5000), cartridge.read(0xffff));
    assert_eq!(both(&cartridge), (Some(1), Some(3)));
    cartridge.write(0x5fff, 0x5a53);
    assert_eq!(both(&cartridge), (Some(2), Some(3)));
    cartridge.write(0xffff, 0xfa51);
    assert_eq!(both(&cartridge), (Some(2), Some(4)));
    // The pattern of another segment, another address, another key.
    cartridge.write(0x5fff, 0xfa50);
    cartridge.write(0x5ffe, 0x5a50);
    cartridge.write(0x5fff, 0x5b50);
    assert_eq!(both(&cartridge), (Some(2), Some(4)));
    // A page the segment does not have.
    cartridge.write(0x5fff, 0x5a52);
    assert_eq!(both(&cartridge), (None, Some(4)));
}

#[test]
fn firmware_is_picked_by_identity() {
    // The table's hashes over images of ours: hashing is the caller's work.
    let plain = [0x01, 0x02].repeat(0x1000);
    let combined = [[0x03, 0x00].repeat(0x100), [0x04, 0x01].repeat(0x1000)].concat();
    let grom = vec![0x55; 0x800];
    let image = |sha1, bytes| FirmwareImage { sha1, bytes };
    let executive = image("5a65b922b562cb1f57dab51b73151283f0e20c7a", &plain);
    let second = image("fb821a643b7714ed4c812553cd3f668766fd44ab", &combined);
    let grom = image("f9608bb4ad1cfe3640d02844c7ad8e0bcd974917", &grom);
    let on = |model| BoardProfile { model, ..PROFILE };

    let master = Firmware::from_images(PROFILE, &[grom, second, executive]).unwrap();
    assert_eq!(master.executive[0], 0x0102);
    assert_eq!(master.extension, None);
    let profile = on(Model::IntellivisionII);
    let later = Firmware::from_images(profile, &[grom, second, executive]).unwrap();
    assert_eq!(later.executive[0], 0x0104);
    assert_eq!(later.executive.len(), 0x1000);
    assert_eq!(later.extension.as_deref(), Some(&[0x0003; 0x100][..]));
    assert!(Machine::power_on(profile, later, None).is_ok());

    let missing = |role| Some(LaunchError::MissingFirmware(role));
    let refused =
        |model, images: &[FirmwareImage<'_>]| Firmware::from_images(on(model), images).err();
    assert_eq!(
        refused(Model::Sears, &[grom, second, executive]),
        missing(FirmwareRole::Executive)
    );
    assert_eq!(
        refused(Model::MasterComponent, &[executive]),
        missing(FirmwareRole::Grom)
    );
    let wrong = image("0000000000000000000000000000000000000000", &plain);
    assert_eq!(
        refused(Model::MasterComponent, &[grom, wrong]),
        missing(FirmwareRole::Executive)
    );
    let cut = image(executive.sha1, &plain[..0x100]);
    assert_eq!(
        refused(Model::MasterComponent, &[grom, cut]),
        missing(FirmwareRole::Executive)
    );
}
