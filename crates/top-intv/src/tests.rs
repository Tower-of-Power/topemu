// SPDX-License-Identifier: MPL-2.0
//! Structure checks worked by hand from the maps and pattern tables in
//! lib.rs.

use alloc::vec;

use top_cp1610::Phase;

use crate::{
    bus::{Access, Latch},
    cartridge::{Features, MapDescription, MapError, RomSegment, Width},
    controller::{Contacts, Key},
    memory::{Ram, Region, region},
    psg::{Level, REGISTER_ORDER, level},
};

#[test]
fn controller_port_values() {
    let mut contacts = Contacts::RELEASED;
    assert_eq!(contacts.port(), 0xff);
    contacts.set_key(Key::One, true);
    assert_eq!(contacts.port(), 0x7e);
    contacts.set_key(Key::Nine, true);
    assert_eq!(contacts.port(), 0x5a);
    contacts.set_key(Key::One, false);
    contacts.set_key(Key::Nine, false);
    contacts.set_disc(Some(0));
    assert_eq!(contacts.port(), 0xfb);
    contacts.set_disc(None);
    assert_eq!(contacts.port(), 0xff);
    contacts.keys = 0x0fff;
    contacts.actions = 7;
    contacts.set_disc(Some(15));
    assert!(contacts.is_valid());
    assert!(
        !Contacts {
            actions: 8,
            ..contacts
        }
        .is_valid()
    );
}

#[test]
fn sound_chip_levels_and_order() {
    assert_eq!(level(0x0f), Level::Fixed(15));
    assert_eq!(level(0x3f), Level::Envelope { shift: 0 });
    assert_eq!(level(0x25), Level::Envelope { shift: 1 });
    assert_eq!(level(0x15), Level::Envelope { shift: 2 });
    let mut seen = 0u16;
    for register in REGISTER_ORDER {
        seen |= 1 << register;
    }
    assert_eq!(seen, 0xffff);
}

#[test]
fn console_regions() {
    assert_eq!(region(0x0100, false), Some(Region::ScratchRam(0)));
    assert_eq!(region(0x01f0, false), Some(Region::Psg(0)));
    assert_eq!(region(0x035f, false), Some(Region::SystemRam(0x015f)));
    assert_eq!(region(0x0360, false), None);
    assert_eq!(region(0x0400, false), None);
    assert_eq!(region(0x0400, true), Some(Region::ExecutiveExtension(0)));
    assert_eq!(region(0x1fff, false), Some(Region::Executive(0x0fff)));
    assert_eq!(region(0x5000, false), None);
}

#[test]
fn latch_follows_the_phases() {
    let mut latch = Latch::COLD;
    assert_eq!(latch.begin(Phase::Bar, 0x1234), Access::None);
    assert_eq!(latch.begin(Phase::Adar, 0), Access::Read(0x1234));
    latch.finish(0x0200);
    assert_eq!(latch.address, 0x0200);
    assert_eq!(latch.begin(Phase::Dw, 7), Access::None);
    assert_eq!(
        latch.begin(Phase::Dws, 7),
        Access::Write {
            address: 0x0200,
            data: 7,
        }
    );
    assert_eq!(latch.begin(Phase::Dtb, 0), Access::Read(0x0200));
    latch.finish(0x0042);
    assert_eq!(latch.address, 0x0200);
    assert_eq!(latch.data, 0x0042);
}

#[test]
fn background_row_comes_from_system_ram() {
    let mut ram = Ram::COLD;
    ram.write_system(20, 0x1111);
    ram.write_system(39, 0x2222);
    let row = ram.background_row(1);
    assert_eq!(row[0], 0x1111);
    assert_eq!(row[19], 0x2222);
    // Row 18 would start past the end of system RAM.
    assert_eq!(ram.background_row(18), [0; 20]);
}

#[test]
fn scratch_ram_is_eight_bits_wide() {
    let mut ram = Ram::COLD;
    ram.write_scratch(3, 0xabcd);
    assert_eq!(ram.read_scratch(3), 0x00cd);
    assert_eq!(ram.read_scratch(240), 0xffff);
}

#[test]
fn cartridge_maps() {
    let standard = MapDescription::standard(0x1000);
    assert_eq!(standard.rom.len(), 1);
    assert_eq!(standard.rom[0].start, 0x5000);
    assert_eq!(standard.rom[0].end, 0x5fff);
    assert_eq!(standard.validate(0x1000), Ok(()));
    assert_eq!(standard.validate(0x0fff), Err(MapError::PastImage));
    assert!(MapDescription::standard(0).rom.is_empty());
    let conflict = MapDescription {
        rom: vec![RomSegment {
            image_offset: 0,
            start: 0x1000,
            end: 0x1fff,
            width: Width::Ten,
            page: None,
        }],
        ram: vec![],
        features: Features::default(),
    };
    assert_eq!(conflict.validate(0x1000), Err(MapError::ConsoleConflict));
}
