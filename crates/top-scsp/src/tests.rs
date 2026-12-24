// SPDX-License-Identifier: MPL-2.0
//! Values pinned against the SCSP User's Manual (ST-077-R2-052594).

use super::*;

#[test]
fn every_region_of_the_register_map_decodes_to_its_target() {
    let table = [
        (0x000, Target::Slot(0, 0)),
        (0x016, Target::Slot(0, 11)),
        (0x018, Target::None),
        (0x3F6, Target::Slot(31, 11)),
        (0x400, Target::Common(0)),
        (0x42E, Target::Common(23)),
        (0x430, Target::None),
        (0x600, Target::Stack(0)),
        (0x67E, Target::Stack(63)),
        (0x680, Target::None),
        (0x700, Target::Coef(0)),
        (0x77E, Target::Coef(63)),
        (0x780, Target::Madrs(0)),
        (0x7BE, Target::Madrs(31)),
        (0x7C0, Target::None),
        (0x800, Target::Mpro(0, 0)),
        (0xBFE, Target::Mpro(127, 3)),
        (0xC00, Target::Temp(0, 0)),
        (0xDFE, Target::Temp(127, 1)),
        (0xE00, Target::Mems(0, 0)),
        (0xE7E, Target::Mems(31, 1)),
        (0xE80, Target::Mixs(0, 0)),
        (0xEBE, Target::Mixs(15, 1)),
        (0xEC0, Target::Efreg(0)),
        (0xEDE, Target::Efreg(15)),
        (0xEE2, Target::Exts(1)),
        (0xEE4, Target::None),
    ];
    for (offset, expected) in table {
        assert_eq!(target(offset), expected, "offset {offset:03X}");
    }
}

#[test]
fn slot_fields_come_from_their_bits() {
    let mut chip = Scsp::new(Config);
    let slot = 2 * SLOT_STRIDE;
    for (offset, value) in [
        (0x00, 0x08B5),
        (0x02, 0x4321),
        (0x04, 0x0010),
        (0x06, 0x0200),
        (0x08, 0xF83F),
        (0x0A, 0x2BE1),
        (0x0C, 0x0180),
        (0x10, 0x7A9A),
        (0x16, 0xE1BF),
    ] {
        chip.write(slot + offset, value);
        assert_eq!(chip.read(slot + offset), Some(value));
    }
    let slot = &chip.state().slots[2];
    assert!(slot.key_on());
    assert_eq!(slot.source(), Source::Noise);
    assert_eq!(slot.loop_mode(), Loop::Forward);
    assert!(slot.pcm8());
    assert_eq!(slot.start_address(), 0x5_4321);
    assert_eq!(slot.loop_points(), (0x10, 0x200));
    assert_eq!(slot.rates(), (0x1F, 0, 0x1F, 1));
    assert_eq!(slot.decay_level_and_scaling(), (0x1F, 0xA));
    assert_eq!(slot.total_level(), 0x80);
    // OCT = Fh is -1; FNS is 10 bits.
    assert_eq!(slot.pitch(), (-1, 0x29A));
    assert_eq!(slot.sends(), (7, 1, 5, 0x1F));
}

#[test]
fn sound_interrupt_levels_take_one_bit_of_each_register() {
    let mut chip = Scsp::new(Config);
    chip.write(reg::SCILV0, 0x0080);
    chip.write(reg::SCILV1, 0x0008);
    chip.write(reg::SCILV2, 0x0088);
    let level = |bit| chip.state().sound_interrupt_level(bit);
    assert_eq!(level(3), 6);
    assert_eq!(level(6), 0);
    for shared in 7..=10 {
        assert_eq!(level(shared), 5);
    }
}

#[test]
fn memories_that_are_not_modelled_have_no_value() {
    let mut chip = Scsp::new(Config);
    for offset in [reg::SOUS, reg::TEMP, reg::MEMS, reg::MIXS, 0x430] {
        chip.write(offset, 0xFFFF);
        assert_eq!(chip.read(offset), None);
    }
}

#[test]
fn sound_ram_wraps_and_refuses_a_write_across_the_end() {
    let mut chip = Scsp::new(Config);
    assert!(chip.write_sound_ram(0x8_0000, &[0xAA, 0x55]));
    assert_eq!(&chip.sound_ram()[..2], [0xAA, 0x55]);
    assert!(!chip.write_sound_ram(0x7_FFFF, &[0, 0]));
}

#[test]
fn state_survives_a_save() {
    let mut chip = Scsp::new(Config);
    chip.write(reg::MPRO + 6, 0x1234);
    let mut saved = ScspState::power_on();
    chip.save_scalars(&mut saved);
    assert!(Scsp::validate(&saved, chip.config()).is_ok());
    let mut other = Scsp::new(Config);
    other.load_scalars(&saved);
    assert_eq!(other.state(), chip.state());
    assert_eq!(other.state().mpro[0][3], 0x1234);
}
