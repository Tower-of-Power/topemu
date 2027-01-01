// SPDX-License-Identifier: MPL-2.0
use super::*;

const PROGRAM: u32 = 0x0600_0000;
const APERTURE: u32 = 0x0420_0000;
const EEPROM: u32 = INPUT + 0x1000;

fn unlock(p: &mut Program, command: u8) {
    p.byte(PROGRAM + 4 * 0x555, 0xaa);
    p.byte(PROGRAM + 4 * 0x2aa, 0x55);
    p.byte(PROGRAM + 4 * 0x555, command);
}

#[test]
fn chip_lane_selection_identification_busy_poll_and_power_loss() {
    let mut p = Program::new();
    unlock(&mut p, 0x90);
    p.read(PROGRAM, 2, 0);
    p.read(PROGRAM + 4, 2, 4);
    p.byte(PROGRAM, 0xf0);
    unlock(&mut p, 0xa0);
    p.byte(PROGRAM + 0x40000, 0x42);
    p.read(PROGRAM + 0x40000, 0, 8);
    p.read(PROGRAM + 0x40000, 0, 12);
    p.pause(200);
    p.read(PROGRAM + 0x40000, 2, 16);
    let boot = p.finish();
    let mount = || {
        Board::new(
            boot.clone(),
            vec![chip(1, 1), chip(1, 0)],
            Some(test_cart()),
            TIMING,
            true,
        )
        .unwrap()
    };
    let mut b = mount();
    let mut programmed = false;
    for _ in 0..2000 {
        b.advance(CLOCK, |_, e| {
            if let Event::Strobe {
                kind: CycleKind::Write,
                address: 0x0604_0000,
                ..
            } = e
            {
                programmed = true;
            }
        });
        if programmed {
            break;
        }
    }
    assert!(programmed);
    let before = b.save_image();
    assert!(before.patch.iter().all(|&b| b == 0));
    let b = replay(b, 20_000);
    assert_eq!([0, 4].map(|i| result(&b, i)), [0x04ff_ffff, 0xadff_ffff]);
    assert_eq!((result(&b, 8) ^ result(&b, 12)) & 0xff, 0x40);
    assert_eq!(result(&b, 16), 0x42ff_ffff);
    let mut restored = mount();
    restored.load_image(&before).unwrap();
    assert_eq!(restored.flash.cells.get(0x10000), Some(255));
    let mut after = b.save_image();
    restored.load_image(&after).unwrap();
    assert_eq!(restored.flash.cells.get(0x10000), Some(0x42));
    after.patch[0] ^= 1;
    assert_eq!(restored.load_image(&after), Err(Error::InvalidSave));
    assert_eq!(restored.flash.cells.get(0x10000), Some(0x42));
    let mut other = Program::new().board(vec![chip(1, 1)]);
    assert_eq!(other.load_image(&before), Err(Error::WrongBase));
}

/// The identity of a board is that of its factory chips. The flash a game
/// wrote arrives after it, so an older savestate still loads.
#[test]
fn a_state_from_before_a_flash_write_loads_after_a_cold_start_with_the_save() {
    let mut p = Program::new();
    unlock(&mut p, 0xa0);
    p.byte(PROGRAM + 0x40000, 0x42);
    let boot = p.finish();
    let mount = || {
        Board::new(
            boot.clone(),
            vec![chip(1, 0)],
            Some(test_cart()),
            TIMING,
            false,
        )
        .unwrap()
    };
    let id = file::Identity {
        major: 1,
        release: 1,
        power: file::PowerOn::default(),
        fields: &[],
        manifest: &[],
    };
    let mut first = synced(mount());
    silent(&mut first.sys, 8);
    first.set_cut(Time::arcade(8));
    let mut scratch = Scratch::new(first.sys.scalars());
    let (len, count) = file::buffer_requirements(&first, &id, &mut scratch).unwrap();
    let mut early = vec![0; len];
    let len = file::encode(&first, &id, &mut early, &mut scratch).unwrap();
    silent(&mut first.sys, 20_000);
    assert_eq!(first.sys.flash.cells.get(0x10000), Some(0x42));

    let mut cold = mount();
    cold.load_image(&first.sys.save_image()).unwrap();
    let mut cold = synced(cold);
    assert_eq!(cold.sys.flash.cells.get(0x10000), Some(0x42));
    let mut directory = file::Directory::new(count);
    file::decode(
        &mut cold,
        &id,
        &early[..len],
        &mut scratch,
        &mut directory,
        file::MediaPolicy::Require,
    )
    .unwrap();
    assert_eq!(cold.sys.flash.cells.get(0x10000), Some(255));
    silent(&mut cold.sys, 20_000);
    assert_eq!(digest(&cold.sys), digest(&first.sys));
}

#[test]
fn sector_and_whole_chip_erase_are_independent() {
    let mut p = Program::new();
    unlock(&mut p, 0x80);
    unlock(&mut p, 0x30);
    p.pause(400);
    p.read(PROGRAM, 2, 0);
    p.read(PROGRAM + 4 * 0x10000, 2, 4);
    unlock(&mut p, 0x80);
    unlock(&mut p, 0x10);
    p.pause(700);
    p.read(PROGRAM + 4 * 0x10000, 2, 8);
    let mut flash = chip(1, 0);
    flash.bytes[0] = 0;
    flash.bytes[0x10000] = 1;
    let mut b = p.board(vec![flash]);
    silent(&mut b, 80_000);
    assert_eq!(
        [0, 4, 8].map(|a| result(&b, a)),
        [u32::MAX, 0x01ff_ffff, u32::MAX]
    );
}

#[test]
fn both_data_halves_physical_boundaries_and_partial_population() {
    let mut p = Program::new();
    for (i, bank) in [2, 3, 4, 10, 18, 20, 33, 34].into_iter().enumerate() {
        p.word(PPU + 0x88, bank);
        p.read(APERTURE, 2, u32::try_from(i).unwrap() * 4);
    }
    let mut chips = pair(&[1, 2, 3, 4]);
    chips[0].bytes[0x10_0000] = 5;
    for (slot, n, value) in [(3, 2, 6), (4, 1, 7), (5, 0, 8), (6, 7, 9)] {
        let mut part = chip(slot, n);
        part.bytes[if slot == 6 { 0x10_0000 } else { 0 }] = value;
        chips.push(part);
    }
    let mut b = p.board(chips);
    silent(&mut b, 20_000);
    assert_eq!(
        [0, 4, 8, 12, 16, 20, 24, 28].map(|i| result(&b, i)),
        [
            0x0102_0304,
            0x05ff_ffff,
            0x06ff_ffff,
            0xff07_ffff,
            0x08ff_ffff,
            u32::MAX,
            0xff09_ffff,
            u32::MAX
        ]
    );
}

#[test]
fn settings_latch_adjacent_words_and_cartridge_bytes_survive_a_cold_start() {
    let mut p = Program::new();
    p.word(EEPROM + 0x80, 0x1234);
    p.word(EEPROM + 0x82, 0x5678);
    p.read(EEPROM + 0x100, 1, 0);
    p.read(EEPROM + 0x200, 2, 4);
    p.read(EEPROM + 0x102, 1, 8);
    p.read(EEPROM + 0x202, 1, 12);
    p.long(0x0300_0000, 0x1122_3344);
    p.read(0x0300_0000, 2, 16);
    let boot = p.finish();
    let mount = || Board::new(boot.clone(), vec![], Some(test_cart()), TIMING, true).unwrap();
    let mut b = mount();
    silent(&mut b, 8000);
    assert_eq!(
        [0, 4, 8, 12, 16].map(|a| result(&b, a)),
        [0, 0x1234, 0, 0x5678, 0xff22_ff44]
    );
    let mut cold = mount();
    cold.load_image(&b.save_image()).unwrap();
    let image = cold.save_image();
    assert_eq!(&image.eeprom[..4], &[0x12, 0x34, 0x56, 0x78]);
    assert_eq!(&image.fram.unwrap()[..2], &[0x22, 0x44]);
    let mut swapped = Program::new().board(vec![]);
    swapped.load_settings(&image.eeprom).unwrap();
    assert_eq!(swapped.save_image().eeprom, image.eeprom);
    assert_eq!(swapped.save_image().fram, Some([0; 512]));
    assert_eq!(b.load_settings(&image.eeprom), Err(Error::InvalidSave));
}

#[test]
fn walk_both_harnesses_and_drive_lockouts_and_counter_edges() {
    for (player, positions) in [
        [0, 1, 2, 3, 4, 5, 6, 51, 50, 49, 28],
        [8, 9, 10, 11, 12, 13, 14, 52, 53, 26, 29],
    ]
    .into_iter()
    .enumerate()
    {
        for (bit, position) in positions.into_iter().enumerate() {
            let mut input = Inputs::IDLE;
            input.players[player] = 1 << bit;
            let [a, b] = input.ports(3);
            assert_eq!(u64::from(!a) | (u64::from(!b) << 32), 1_u64 << position);
        }
    }
    let mut p = Program::new();
    p.read(INPUT, 2, 0);
    for value in [0x33, 0x33, 3, 0x13] {
        p.word(INPUT + 8, value);
    }
    p.read(INPUT, 2, 4);
    p.read(INPUT + 4, 2, 8);
    let mut b = p.board(vec![]);
    b.set_inputs(Inputs {
        players: [0x480, 0x600],
        switches: 0x53,
    });
    silent(&mut b, 6000);
    assert_eq!(b.meters(), [2, 1]);
    assert_eq!(b.locked(), [false, false]);
    assert_eq!(!result(&b, 0), 0x3403_0000);
    assert_eq!(!result(&b, 4), 0x3703_0000);
    assert_eq!(!result(&b, 8), 1 << 19);
}

#[test]
fn refuse_an_unconfigured_cartridge_and_bad_population() {
    let boot = Program::new().finish();
    assert!(matches!(
        Board::new(boot.clone(), vec![], None, TIMING, false),
        Err(Error::UnsupportedCartridge)
    ));
    for (chips, error) in [
        (vec![chip(1, 0), chip(1, 0)], Error::DuplicateChip),
        (vec![chip(7, 0)], Error::InvalidChip),
    ] {
        assert_eq!(
            Board::new(boot.clone(), chips, Some(test_cart()), TIMING, false).err(),
            Some(error)
        );
    }
}
