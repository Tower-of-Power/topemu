// SPDX-License-Identifier: MPL-2.0
//! Wiring checks with images written here, instruction words worked by hand
//! from the CP1610 encoding in `top-cp1610`.

use alloc::{boxed::Box, vec};

use top_cp1610::{Bus, Event, Phase};
use top_intv::{
    cartridge::{Features, JlpConfig, JlpMode, MapDescription, RamRange, RomSegment, Width},
    jlp,
};

use crate::{
    BoardProfile, Cartridge, Firmware, FirmwareImage, FirmwareRole, Intellivision, Key, LEFT,
    LaunchError, Machine, Model, Units, VideoStandard,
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
        ecs_rom: None,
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
fn launch_refuses_missing_firmware_and_accepts_pal() {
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
    let machine = Machine::power_on(pal, firmware(&[]), None).unwrap();
    assert_eq!(machine.board().timing(), &top_stic::timing::Timing::PAL);
    assert_eq!(machine.board().timing().cycles_per_frame(), 19_968);
}

#[test]
fn pal_stic_vblank_windows_and_busrq_cadence() {
    use top_stic::timing::{Timing, Window};

    let pal = BoardProfile {
        video: VideoStandard::Pal,
        ..PROFILE
    };
    let program = [
        0x02b8, 0x0234, // MVII #$0234, R0
        0x0240, 0x0200, // MVO R0, $0200
        0x0240, 0x02ef, // MVO R0, $02EF: the last background word
        0x0240, 0x0020, // MVO R0, $0020: display enable strobe
        0x0220, 0x0001, // B: branch to itself (9 cycles)
    ];
    let mut machine = Machine::power_on(pal, firmware(&program), None).unwrap();
    assert_eq!(
        machine.board().frame().window(&Timing::PAL),
        Window::Registers
    );
    assert!(machine.board().lines().intrm);

    // Register window stays open through cycle 6,392 and closes at 6,393.
    while machine.board().cycles() < u64::from(Timing::PAL.register_window) - 1 {
        machine.cycle();
    }
    assert_eq!(
        machine.board().frame().window(&Timing::PAL),
        Window::Registers
    );
    assert!(machine.board().lines().intrm);
    machine.cycle();
    assert_eq!(
        machine.board().frame().cycle,
        u32::from(Timing::PAL.register_window)
    );
    assert!(machine.board().frame().enabled);
    assert_eq!(
        machine.board().frame().window(&Timing::PAL),
        Window::Graphics
    );

    // Unacknowledged interrupt drops at cycle 6,400.
    while machine.board().cycles() < u64::from(Timing::PAL.interrupt_hold) {
        machine.cycle();
    }
    assert!(!machine.board().lines().intrm);

    // Graphics window closes at 7,456 and raises the first short 64-cycle BUSRQ.
    while machine.board().cycles() < u64::from(Timing::PAL.graphics_window) - 1 {
        machine.cycle();
    }
    assert_eq!(
        machine.board().frame().window(&Timing::PAL),
        Window::Graphics
    );
    assert!(!machine.board().lines().busrq);
    machine.cycle();
    assert_eq!(
        machine.board().frame().window(&Timing::PAL),
        Window::Display
    );
    assert!(machine.board().lines().busrq);
    assert_eq!(
        machine.board().frame().request_left,
        Timing::PAL.first_request_hold
    );

    // Measure BUSRQ grants across a complete PAL frame with display enabled.
    let mut active = Machine::power_on(pal, firmware(&program), None).unwrap();
    let mut granted = 0;
    let mut bursts = 0u32;
    while active.board().frame().cycle < Timing::PAL.cycles_per_frame() - 10 {
        let start = active.board().cycles();
        if active.step() == Event::BusReturned {
            granted += active.board().cycles() - start;
            bursts += 1;
        }
    }
    let frame = active.board().frame();
    assert_eq!((frame.row, frame.table_row), (11, 12));
    assert_eq!(frame.row_buffer[19], 0x0234);
    assert_eq!(frame.row_buffer[0], 0);
    // 14 BUSRQ bursts: 64 + 12 * 118 + 60 = 1,540 request cycles.
    assert_eq!(bursts, 14);
    let total_hold = u64::from(Timing::PAL.first_request_hold)
        + 12 * u64::from(Timing::PAL.row_request_hold)
        + u64::from(Timing::PAL.last_request_hold);
    assert_eq!(total_hold, 1_540);
    let least = total_hold - 14 * 9 + 14 * 2;
    assert!(
        (least..=total_hold + 14 * 2).contains(&granted),
        "{granted}"
    );

    // Frame wraps at exact 312 * 64 = 19,968 cycles and re-asserts VBLANK INTRM.
    while active.board().cycles() < u64::from(Timing::PAL.cycles_per_frame()) {
        active.cycle();
    }
    assert_eq!(active.board().frame().cycle, 0);
    assert!(active.board().lines().intrm);
    assert!(active.board().frame().closed);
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

fn sdbd_mvii(program: &mut alloc::vec::Vec<u16>, reg: u16, value: u16) {
    program.extend([0x0001, 0x02b8 | (reg & 7), value & 0x00ff, value >> 8]);
}

const fn mvo_at(src: u16, ptr: u16) -> u16 {
    0x0240 | ((ptr & 7) << 3) | (src & 7)
}

const fn mvi_at(ptr: u16, dst: u16) -> u16 {
    0x0280 | ((ptr & 7) << 3) | (dst & 7)
}

fn jlp_test_cartridge(mode: JlpMode, flash_sectors: u16) -> Cartridge {
    let map = MapDescription {
        rom: vec![RomSegment {
            image_offset: 0,
            start: 0x8040,
            end: 0x8041,
            width: Width::Sixteen,
            page: None,
        }],
        ram: alloc::vec::Vec::new(),
        features: Features {
            jlp: JlpConfig {
                mode,
                flash_sectors,
            },
            ..Features::default()
        },
    };
    Cartridge::new(map, vec![0x55aa, 0xaa55].into_boxed_slice()).unwrap()
}

#[test]
fn cp1610_exercises_jlp_ram_accelerators_crc_prng_and_flash_poll() {
    let mut program = alloc::vec::Vec::new();
    // Write JLP RAM $8040 = 0x1234, $8041 = 0xABCD via auto-inc R4.
    sdbd_mvii(&mut program, 4, jlp::RAM_START);
    sdbd_mvii(&mut program, 0, 0x1234);
    program.push(mvo_at(0, 4));
    sdbd_mvii(&mut program, 0, 0xabcd);
    program.push(mvo_at(0, 4));

    // MPYSS: (-7) * 100 = -700 (lo = 0xFD44, hi = 0xFFFF).
    sdbd_mvii(&mut program, 4, 0x9f80);
    sdbd_mvii(&mut program, 0, u16::from_be_bytes((-7i16).to_be_bytes()));
    program.push(mvo_at(0, 4));
    sdbd_mvii(&mut program, 0, 100);
    program.push(mvo_at(0, 4));
    sdbd_mvii(&mut program, 4, 0x9f8e);
    program.push(mvi_at(4, 2)); // R2 = lo
    program.push(mvi_at(4, 3)); // R3 = hi

    // CRC-16: seed $9FFD = 0xFFFF, feed $9FFC = 0x1234, store $9FFD to $0200.
    sdbd_mvii(&mut program, 1, jlp::REG_CRC_ACCUM);
    sdbd_mvii(&mut program, 0, 0xffff);
    program.push(mvo_at(0, 1));
    sdbd_mvii(&mut program, 1, jlp::REG_CRC_DATA);
    sdbd_mvii(&mut program, 0, 0x1234);
    program.push(mvo_at(0, 1));
    sdbd_mvii(&mut program, 1, jlp::REG_CRC_ACCUM);
    program.push(mvi_at(1, 0));
    program.extend([0x0240, 0x0200]);

    // PRNG: read $9FFE twice into $0201 and $0202.
    sdbd_mvii(&mut program, 1, jlp::REG_RNG);
    program.push(mvi_at(1, 0));
    program.extend([0x0240, 0x0201]);
    program.push(mvi_at(1, 0));
    program.extend([0x0240, 0x0202]);

    // Flash write row 0 from JLP RAM $8040, followed by IntyBASIC's `ADD@ R1, PC` poll.
    sdbd_mvii(&mut program, 1, jlp::REG_FLASH_RAM_ADDR);
    sdbd_mvii(&mut program, 0, jlp::RAM_START);
    program.push(mvo_at(0, 1));
    sdbd_mvii(&mut program, 1, jlp::REG_FLASH_ROW);
    sdbd_mvii(&mut program, 0, 0);
    program.push(mvo_at(0, 1));
    sdbd_mvii(&mut program, 1, jlp::REG_FLASH_WRITE);
    sdbd_mvii(&mut program, 0, jlp::MAGIC_FLASH_WRITE);
    program.push(mvo_at(0, 1));
    program.push(0x02cf); // ADD@ R1, PC (polls $802D: 0 falls through, -1 loops)

    // Clobber $8040 = 0x0000, read flash row 0 back into $8040 with `ADD@ R1, PC` poll.
    sdbd_mvii(&mut program, 1, jlp::RAM_START);
    sdbd_mvii(&mut program, 0, 0x0000);
    program.push(mvo_at(0, 1));
    sdbd_mvii(&mut program, 1, jlp::REG_FLASH_READ);
    sdbd_mvii(&mut program, 0, jlp::MAGIC_FLASH_READ);
    program.push(mvo_at(0, 1));
    program.push(0x02cf); // ADD@ R1, PC (polls $802E)
    sdbd_mvii(&mut program, 1, jlp::RAM_START);
    program.push(mvi_at(1, 5));
    program.push(0x0000); // HLT

    let cartridge = jlp_test_cartridge(JlpMode::SwitchableOn, 2);
    assert_eq!(cartridge.flash_bytes(), 2 * jlp::FLASH_SECTOR_BYTES);
    assert!(cartridge.flash().unwrap().iter().all(|&b| b == 0xff));

    let mut machine = Machine::power_on(PROFILE, firmware(&program), Some(cartridge)).unwrap();
    for _ in 0..2000 {
        machine.cycle();
        if machine.cpu().halted() {
            break;
        }
    }
    assert!(machine.cpu().halted());
    let r = machine.cpu().registers().r;
    assert_eq!([r[2], r[3], r[5]], [0xfd44, 0xffff, 0x1234]);
    assert_eq!(
        machine.board().ram().read_system(0),
        jlp::crc16_step(0xffff, 0x1234)
    );
    let rng1 = machine.board().ram().read_system(1);
    let rng2 = machine.board().ram().read_system(2);
    assert_ne!(rng1, rng2);
    // Debugger peek of $9FFE does not advance the PRNG.
    let peeked = machine.board().peek(jlp::REG_RNG);
    assert_eq!(machine.board().peek(jlp::REG_RNG), peeked);
    assert_ne!(peeked, rng2);

    let flash = machine.board().cartridge().unwrap().flash().unwrap();
    assert_eq!(&flash[0..4], &[0x12, 0x34, 0xab, 0xcd]);
}

#[test]
fn jlp_switchable_rom_flash_and_reset_semantics() {
    let cartridge = jlp_test_cartridge(JlpMode::SwitchableOn, 2);
    let mut machine = Machine::power_on(PROFILE, firmware(&[0x0000]), Some(cartridge)).unwrap();
    let cart = machine.board_mut().cartridge_mut().unwrap();

    // Write row 0 = 0x1234, then switch JLP RAM off via $8034 to expose underlying ROM.
    cart.write(jlp::RAM_START, 0x1234);
    cart.write(jlp::REG_FLASH_RAM_ADDR, jlp::RAM_START);
    cart.write(jlp::REG_FLASH_ROW, 0);
    cart.write(jlp::REG_FLASH_WRITE, jlp::MAGIC_FLASH_WRITE);
    cart.write(jlp::REG_RAM_DISABLE, jlp::MAGIC_RAM_DISABLE);
    assert_eq!(cart.read(0x8040), Some(0x55aa));
    assert_eq!(cart.read(0x8041), Some(0xaa55));

    // Flash programming without erase applies bitwise AND; sector erase restores 0xFFFF.
    cart.write(jlp::REG_RAM_ENABLE, jlp::MAGIC_RAM_ENABLE);
    cart.write(jlp::RAM_START, 0x0ff0);
    cart.write(jlp::REG_FLASH_WRITE, jlp::MAGIC_FLASH_WRITE);
    assert_eq!(&cart.flash().unwrap()[0..2], &[0x02, 0x30]);

    cart.write(jlp::REG_FLASH_ROW, 7); // last row of sector 0 erases whole sector 0
    cart.write(jlp::REG_FLASH_ERASE, jlp::MAGIC_FLASH_ERASE);
    assert!(
        cart.flash().unwrap()[..jlp::FLASH_SECTOR_BYTES]
            .iter()
            .all(|&b| b == 0xff)
    );

    // Re-write row 0, mutate CRC, disable RAM, then soft-reset.
    cart.write(jlp::RAM_START, 0x7788);
    cart.write(jlp::REG_FLASH_ROW, 0);
    cart.write(jlp::REG_FLASH_WRITE, jlp::MAGIC_FLASH_WRITE);
    cart.write(jlp::REG_CRC_ACCUM, 0xbeef);
    cart.write(jlp::REG_RAM_DISABLE, jlp::MAGIC_RAM_DISABLE);
    assert_eq!(cart.read(0x8040), Some(0x55aa));
    machine.reset();
    // Soft reset restores SwitchableOn RAM enable and clears CRC while preserving RAM & flash.
    assert_eq!(machine.board().peek(jlp::REG_CRC_ACCUM), 0);
    assert_eq!(machine.board().peek(0x8040), 0x7788);
    assert_eq!(
        &machine.board().cartridge().unwrap().flash().unwrap()[0..2],
        &[0x77, 0x88]
    );

    // Power-cycle zeroes volatile JLP RAM while preserving non-volatile flash.
    let system = Intellivision::power_on(
        PROFILE,
        firmware(&[0x0000]),
        Some(machine.board().cartridge().unwrap().replugged()),
        core::num::NonZeroU64::MIN,
    )
    .unwrap();
    let cycled = Intellivision::power_cycle(&system, core::num::NonZeroU64::MIN).unwrap();
    let cycled_cart = cycled.machine().board().cartridge().unwrap();
    assert_eq!(cycled_cart.read(jlp::RAM_START), Some(0));
    assert_eq!(&cycled_cart.flash().unwrap()[0..2], &[0x77, 0x88]);
}

#[test]
fn ecs_requires_all_three_images_in_address_order() {
    let exec = vec![0; 8192];
    let graphics = vec![0; 2048];
    let segments = [0x11, 0x22, 0x33].map(|low| [1, low].repeat(4096));
    let image = |sha1, bytes| FirmwareImage { sha1, bytes };
    let executive = image("5a65b922b562cb1f57dab51b73151283f0e20c7a", &exec);
    let grom = image("f9608bb4ad1cfe3640d02844c7ad8e0bcd974917", &graphics);
    let first = image("083a3e7405b8f8b4b8a5003ca9c31b8d824b535c", &segments[0]);
    let second = image("eda44a8476fdada1ae90fba0d0287611e2efa074", &segments[1]);
    let third = image("b3c14955f56c57e6f0d8fbb695771946cfcf6582", &segments[2]);
    let profile = BoardProfile {
        ecs: true,
        ..PROFILE
    };
    let missing = Some(LaunchError::MissingFirmware(FirmwareRole::EcsRom));
    for last in [first, image(third.sha1, &segments[2][..8190])] {
        let images = [executive, grom, first, second, last];
        assert_eq!(Firmware::from_images(profile, &images).err(), missing);
    }
    let images = [third, grom, second, first, executive];
    let bare = Firmware::from_images(PROFILE, &images).unwrap();
    assert!(bare.ecs_rom.is_none());
    assert_eq!(Machine::power_on(profile, bare, None).err(), missing);
    let mut fitted = Firmware::from_images(profile, &images).unwrap();
    let rom = fitted.ecs_rom.as_ref().unwrap();
    assert_eq!([rom[0], rom[4096], rom[8192]], [0x111, 0x122, 0x133]);
    fitted.ecs_rom = Some(vec![0; 0x2fff].into());
    assert_eq!(Machine::power_on(profile, fitted, None).err(), missing);
}

#[test]
fn ecs_shares_select_writes_with_the_cartridge_and_ram_aliases_with_the_stic() {
    fn write(board: &mut crate::Board, address: u16, data: u16) {
        board.cycle(Phase::Bar, address);
        board.cycle(Phase::Dw, data);
        board.cycle(Phase::Dws, data);
    }
    fn read(board: &mut crate::Board, address: u16) -> u16 {
        let expected = board.peek(address);
        board.cycle(Phase::Bar, address);
        let value = board.cycle(Phase::Dtb, 0);
        assert_eq!(value, expected);
        value
    }

    let map = MapDescription {
        rom: vec![
            run(0, 0x7000, Width::Ten, Some(1)),
            run(0x1000, 0xe000, Width::Ten, Some(0)),
        ],
        ..MapDescription::default()
    };
    let cart = Cartridge::new(map, vec![0x234; 8192].into()).unwrap();
    let mut fw = firmware(&[]);
    fw.ecs_rom = Some(vec![0xfd23; crate::ECS_ROM_WORDS].into());
    let profile = BoardProfile {
        ecs: true,
        ..PROFILE
    };
    let mut board = crate::Board::new(profile, fw, Some(cart)).unwrap();
    assert_eq!(read(&mut board, 0x2000), 0xffff);
    assert_eq!(read(&mut board, 0x7000), 0x123);
    assert_eq!(board.cartridge_offset(0x7000), None);
    assert_eq!(read(&mut board, 0xefff), 0x234);
    assert_eq!(board.cartridge_offset(0xefff), Some(8191));
    write(&mut board, 0x7fff, 0x7a51);
    write(&mut board, 0xefff, 0xea51);
    write(&mut board, 0x2fff, 0x2a51);
    assert_eq!(read(&mut board, 0x2000), 0x123);
    assert_eq!(read(&mut board, 0x7000), 0x234);
    assert_eq!(board.cartridge_offset(0x7000), Some(0));
    assert_eq!(read(&mut board, 0xefff), 0x123);
    assert_eq!(board.cartridge_offset(0xefff), None);

    write(&mut board, 0x4000, 0xabcd);
    write(&mut board, 0x47ff, 0x1ef);
    write(&mut board, 0x402c, 5);
    assert_eq!(board.stic().raw[0x2c] & 15, 5);
    board.poke(0x402c, 9);
    assert_eq!(board.stic().raw[0x2c] & 15, 5);
    assert_eq!(read(&mut board, 0x402c), 9);
    board.arm_reset();
    assert_eq!(read(&mut board, 0x4000), 0xcd);
    assert_eq!(read(&mut board, 0x47ff), 0xef);
    assert_eq!(read(&mut board, 0x4800), 0xffff);
    assert_eq!(read(&mut board, 0x2000), 0xffff);
    assert_eq!(read(&mut board, 0x7000), 0x123);

    write(&mut board, 0x00fe, 0xaa55);
    write(&mut board, 0x00ff, 0x55aa);
    write(&mut board, 0x00f8, 0xc0);
    let before = board.ecs_sound().unwrap().selector();
    assert_eq!(board.peek(0x00fe), 0x55);
    assert_eq!(board.ecs_sound().unwrap().selector(), before);
    assert_eq!(read(&mut board, 0x00ff), 0xaa);
    assert_eq!(board.ecs_sound().unwrap().selector(), 15);
    assert_eq!(read(&mut board, 0x01ff), 0xff);
    write(&mut board, 0x00f8, 0);
    assert_eq!(read(&mut board, 0x00fe), 0xff);
}
