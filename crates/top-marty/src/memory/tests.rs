// SPDX-License-Identifier: MPL-2.0
use alloc::{boxed::Box, vec, vec::Vec};

use top_state::file::FillProfile;

use super::*;

/// Records the cycles that leave the memory module.
#[derive(Default)]
struct Log {
    reads: Vec<(Location, bool)>,
    writes: Vec<(Location, u16, bool)>,
}

impl Windows for Log {
    fn read(&mut self, location: Location, word: bool) -> u16 {
        self.reads.push((location, word));
        0xa55a
    }

    fn write(&mut self, location: Location, value: u16, word: bool) {
        self.writes.push((location, value, word));
    }
}

/// Synthetic firmware byte: it depends on the part and on every offset bit.
fn pattern(part: Part, offset: usize) -> u8 {
    let mixed = offset ^ (offset >> 8) ^ (offset >> 16);
    (mixed as u8).wrapping_mul(3).wrapping_add(part as u8 * 17)
}

pub(crate) fn memory() -> Memory {
    with_ram(RamSize::default())
}

pub(crate) fn with_ram(ram: RamSize) -> Memory {
    let images: Vec<Vec<u8>> = Part::ALL
        .iter()
        .map(|part| (0..part.size()).map(|i| pattern(*part, i)).collect())
        .collect();
    let Ok(roms) = Roms::new(|part| images.get(part as usize).map(Vec::as_slice)) else {
        panic!("every part is present");
    };
    let power = PowerOn {
        seed: 0,
        profile: FillProfile::Zeros,
    };
    Memory::with_ram(roms, power, ram)
}

/// The font port at a row of a character.
fn glyph(code: u16, row: usize) -> Glyph {
    let mut m = memory();
    let [high, low] = code.to_be_bytes();
    m.write_font_register(0x14, high, false);
    m.write_font_register(0x15, low, false);
    for _ in 0..row {
        m.read_font_register(0x17, false);
    }
    m.latches.glyph
}

fn read(memory: &Memory, address: u32) -> u8 {
    memory.read(address, false, &mut Log::default()) as u8
}

fn write(memory: &mut Memory, address: u32, value: u8) {
    memory.write(address, u16::from(value), false, &mut Log::default());
}

#[test]
fn roms_need_every_part_at_its_size() {
    let image = vec![0; 0x8_0000];
    let sized = |part: Part| image.get(..part.size());
    assert!(Roms::new(sized).is_ok());
    let missing = Roms::new(|part| sized(part).filter(|_| part != Part::Font));
    assert_eq!(missing.err(), Some(Part::Font));
    let short = Roms::new(|part| sized(part).map(|i| &i[usize::from(part == Part::Os)..]));
    assert_eq!(short.err(), Some(Part::Os));
}

#[test]
fn roms_show_both_ends_and_ignore_writes() {
    let mut m = memory();
    let ends = [
        (0x60_0000, Part::Os, 0),
        (0x67_ffff, Part::Os, 0x7_ffff),
        (0x68_0000, Part::Extension0, 0),
        (0x6f_ffff, Part::Extension0, 0x7_ffff),
        (0x70_0000, Part::Extension1, 0),
        (0x77_ffff, Part::Extension1, 0x7_ffff),
        (0x78_0000, Part::Extension2, 0),
        (0x7f_ffff, Part::Extension2, 0x7_ffff),
        (0x80_0000, Part::Extension3, 0),
        (0x87_ffff, Part::Extension3, 0x7_ffff),
        (0xe8_0000, Part::Dictionary, 0),
        (0xef_ffff, Part::Dictionary, 0x7_ffff),
        (0xf0_0000, Part::Font, 0),
        (0xf3_ffff, Part::Font, 0x3_ffff),
        (0xfc_0000, Part::System, 0),
        (0xff_ffff, Part::System, 0x3_ffff),
        (0x0f_8000, Part::System, 0x3_8000),
        (0x0f_ffff, Part::System, 0x3_ffff),
    ];
    for (address, part, offset) in ends {
        let expected = pattern(part, offset);
        write(&mut m, address, !expected);
        assert_eq!(read(&m, address), expected, "{address:06x}");
    }
}

#[test]
fn dictionary_bank_moves_the_window() {
    let mut m = memory();
    assert_eq!(read(&m, 0x0d_0000), 0xff);
    m.latches.switches.dictionary = true;
    for bank in 0..16 {
        m.latches.switches.dictionary_bank = bank;
        let base = usize::from(bank) << 15;
        assert_eq!(read(&m, 0x0d_0000), pattern(Part::Dictionary, base));
        assert_eq!(
            read(&m, 0x0d_7fff),
            pattern(Part::Dictionary, base + 0x7fff)
        );
    }
}

#[test]
fn rams_keep_both_ends() {
    let mut m = memory();
    let ends = [
        0x00_0000, 0x0b_ffff, 0x0f_0000, 0x0f_7fff, 0x10_0000, 0x1f_ffff, 0xc0_0000, 0xc1_ffff,
        0xf4_0000, 0xf4_1fff, 0xf4_2000, 0xf4_7fff,
    ];
    for (i, address) in ends.into_iter().enumerate() {
        write(&mut m, address, i as u8 + 1);
    }
    for (i, address) in ends.into_iter().enumerate() {
        assert_eq!(read(&m, address), i as u8 + 1, "{address:06x}");
    }
}

#[test]
fn main_memory_is_kept_under_the_windows() {
    let mut m = memory();
    m.latches.switches.main_ram = true;
    m.latches.switches.boot_ram = true;
    for address in [0x0c_0000, 0x0e_ffff, 0x0f_8000, 0x0f_ffff] {
        write(&mut m, address, 0x42);
    }
    m.latches.switches = Switches::POWER_ON;
    write(&mut m, 0x0e_ffff, 0x99);
    write(&mut m, 0x0f_8000, 0x99);
    assert_eq!(read(&m, 0x0e_ffff), 0xff);
    m.latches.switches.main_ram = true;
    m.latches.switches.boot_ram = true;
    for address in [0x0c_0000, 0x0e_ffff, 0x0f_8000, 0x0f_ffff] {
        assert_eq!(read(&m, address), 0x42, "{address:06x}");
    }
}

#[test]
fn words_are_little_endian_and_open_bus_reads_ones() {
    let mut m = memory();
    let mut log = Log::default();
    m.write(0x1000, 0x1234, true, &mut log);
    assert_eq!((read(&m, 0x1000), read(&m, 0x1001)), (0x34, 0x12));
    assert_eq!(m.read(0x1000, true, &mut log), 0x1234);
    assert_eq!(m.read(0x1001, false, &mut log), 0x12);
    for address in [0x20_0000, 0x5f_fffe, 0x88_0000, 0xf4_8000, 0xf8_1000] {
        m.write(address, 0, true, &mut log);
        assert_eq!(m.read(address, true, &mut log), 0xffff, "{address:06x}");
        assert_eq!(m.read(address, false, &mut log), 0xff);
    }
    assert!(log.reads.is_empty() && log.writes.is_empty());
}

#[test]
fn ram_card_extends_the_bus_without_mirroring_the_board() {
    for (ram, size, first, last) in [
        (RamSize::Standard, 0x20_0000, 0xffff, 0xffff),
        (RamSize::Expanded, 0x40_0000, 0x1234, 0x5678),
    ] {
        let mut m = with_ram(ram);
        assert_eq!(m.volatile()[0].len(), size);
        let mut log = Log::default();
        for (address, value) in [
            (0, 0x0102),
            (0x1f_fffe, 0x0304),
            (0x20_0000, 0x1234),
            (0x3f_fffe, 0x5678),
            (0x40_0000, 0xaabb),
            (0x5f_fffe, 0xccdd),
        ] {
            m.write(address, value, true, &mut log);
        }
        m.latches.processor_reset();
        for (address, value) in [
            (0, 0x0102),
            (0x1f_fffe, 0x0304),
            (0x20_0000, first),
            (0x3f_fffe, last),
            (0x40_0000, 0xffff),
            (0x5f_fffe, 0xffff),
        ] {
            assert_eq!(m.read(address, true, &mut log), value);
            // The 386SX drives only 24 address bits.
            assert_eq!(m.read(address | 0x100_0000, true, &mut log), value);
            assert_eq!(m.peek_byte(address + 1, |_| 0), value.to_le_bytes()[1]);
        }
        assert_eq!(read(&m, 0x60_0000), pattern(Part::Os, 0));
        assert!(log.reads.is_empty() && log.writes.is_empty());
    }
}

// `single-source (FMT)`.
#[test]
fn protected_vector_keeps_its_four_bytes() {
    let mut m = memory();
    let mut log = Log::default();
    for address in 0..0x18 {
        write(&mut m, address, 0x11);
    }
    m.latches.protect_vector = true;
    for address in (0..0x0c).step_by(2) {
        m.write(address, 0x2222, true, &mut log);
    }
    // Operands across both edges, as the byte cycles of an odd address.
    for address in [0x07, 0x08, 0x0b, 0x0c] {
        write(&mut m, address, 0x55);
    }
    assert_eq!((read(&m, 0x07), read(&m, 0x08)), (0x55, 0x11));
    assert_eq!((read(&m, 0x0b), read(&m, 0x0c)), (0x11, 0x55));
    write(&mut m, 0x07, 0x22);
    for address in 0x0a..0x18 {
        write(&mut m, address, 0x33);
    }
    for address in 0..0x18 {
        let expected = match address {
            0x00..=0x07 => 0x22,
            0x08..=0x0b => 0x11,
            _ => 0x33,
        };
        assert_eq!(read(&m, address), expected, "{address:02x}");
    }
    m.latches.protect_vector = false;
    m.write(0x08, 0x4444, true, &mut log);
    assert_eq!(m.read(0x08, true, &mut log), 0x4444);
}

// `single-source (Geartowns)`.
#[test]
fn backup_protection_leaves_the_settings_alone() {
    let mut m = memory();
    m.latches.switches.backup_protect = 0x0a;
    for address in [
        0xf4_1fff, 0xf4_2000, 0xf4_3fff, 0xf4_4000, 0xf4_5fff, 0xf4_6000, 0xf4_7fff,
    ] {
        write(&mut m, address, 0x77);
    }
    let kept = |address| read(&m, address) == 0;
    assert!(!kept(0xf4_1fff));
    assert!(kept(0xf4_2000) && kept(0xf4_3fff));
    assert!(!kept(0xf4_4000) && !kept(0xf4_5fff));
    assert!(kept(0xf4_6000) && kept(0xf4_7fff));
}

#[test]
fn settings_have_a_low_window() {
    let mut m = memory();
    m.latches.switches.dictionary = true;
    write(&mut m, 0x0d_8000, 1);
    write(&mut m, 0x0d_9fff, 2);
    assert_eq!((read(&m, 0xf4_0000), read(&m, 0xf4_1fff)), (1, 2));
    assert_eq!(read(&m, 0x0d_a000), 0xff);
}

// `single-source (Geartowns)`.
#[test]
fn text_window_is_the_start_of_sprite_memory() {
    let mut m = memory();
    write(&mut m, 0xc0_0000, 9);
    assert!(!m.latches.text_written);
    write(&mut m, 0x0c_b000, 5);
    assert!(!m.latches.text_written);
    assert_eq!((read(&m, 0x0c_b000), read(&m, 0xc0_3000)), (0xff, 0));
    write(&mut m, 0x0c_afff, 6);
    assert!(m.latches.text_written);
    assert_eq!((read(&m, 0x0c_afff), m.sprite_ram()[0x2fff]), (6, 6));
    assert_eq!(read(&m, 0x0c_8000), 9);
}

// `single-source (Geartowns)`.
#[test]
fn fonts_cover_the_text_window() {
    let mut m = memory();
    for address in [0x0c_8fff, 0x0c_9000, 0x0c_9fff, 0x0c_a000] {
        write(&mut m, address, 0x5a);
    }
    m.latches.font_window = true;
    let font = |offset| pattern(Part::Font, offset);
    let expected = [
        (0x0c_8fff, 0x5a),
        (0x0c_9000, 0xff),
        (0x0c_9fff, 0xff),
        (0x0c_a000, font(0x3_d000)),
        (0x0c_afff, font(0x3_dfff)),
        (0x0c_b000, font(0x3_d800)),
        (0x0c_bfff, font(0x3_e7ff)),
        (0x0c_c000, 0xff),
        (0x0c_ff7f, 0xff),
    ];
    for (address, value) in expected {
        assert_eq!(read(&m, address), value, "{address:06x}");
    }
    // A write goes to the memory under the font.
    write(&mut m, 0x0c_a000, 0x66);
    assert_eq!(m.sprite_ram()[0x2000], 0x66);
    m.latches.font_window = false;
    assert_eq!((read(&m, 0x0c_9000), read(&m, 0x0c_a000)), (0x5a, 0x66));
}

// The even byte: `single-source (FMT)`. The zero above it and the odd byte
// cycles: `single-source (Geartowns)`.
#[test]
fn the_font_port_steps_through_the_rows() {
    let mut m = memory();
    let font = |offset| pattern(Part::Font, offset);
    // The first kanji of the code. Bit 7 of its high byte is ignored.
    m.write_font_register(0x14, 0xb0, false);
    m.write_font_register(0x15, 0x21, false);
    for row in (0..16).chain(0..3) {
        let place = 0x401 * 32 + row * 2;
        assert_eq!(m.read_font_register(0x14, false), 0x80);
        // Only a read of the right byte steps.
        for _ in 0..2 {
            assert_eq!(m.read_font_register(0x16, false), font(place));
            assert_eq!(m.peek_font_register(0x17, false), font(place + 1));
        }
        assert_eq!(m.read_font_register(0x17, false), font(place + 1));
    }
    // A write steps too. The high byte keeps the row, and the low byte starts
    // the character again.
    m.write_font_register(0x17, 0, false);
    m.write_font_register(0x14, 0x31, false);
    assert_eq!(m.read_font_register(0x16, false), font(0x421 * 32 + 4 * 2));
    m.write_font_register(0x15, 0x22, false);
    assert_eq!(m.read_font_register(0x16, false), font(0x422 * 32));
    // A write to the left half does nothing.
    m.read_font_register(0x17, false);
    let before = m.latches;
    m.write_font_register(0x16, 0xff, false);
    assert_eq!(m.latches, before);
    // The rest of the block is not the font's.
    for offset in (0..0x14).chain([0x15, 0x18]).chain(0x19..0x80) {
        let before = m.latches;
        assert_eq!(m.read_font_register(offset, false), 0xff, "{offset:x}");
        if !matches!(offset, 0x15 | 0x19) {
            m.write_font_register(offset, 0xff, false);
        }
        assert_eq!(m.latches, before);
    }
}

// `single-source (Geartowns)`, U-4751.
#[test]
fn the_font_registers_read_back() {
    let mut m = memory();
    m.write_font_register(0x14, 0xb1, false);
    m.write_font_register(0x15, 0xa2, false);
    m.write_font_register(0x19, 0xff, false);
    for _ in 0..5 {
        m.read_font_register(0x17, false);
    }
    let registers = [(0x19, 0x01), (0x1c, 0x31), (0x1d, 0xa2), (0x1e, 0x05)];
    let before = m.latches;
    for (offset, value) in registers {
        assert_eq!(m.read_font_register(offset, true), value, "{offset:x}");
        assert_eq!(m.read_font_register(offset, false), 0xff, "{offset:x}");
    }
    // The switch changes no other register.
    for offset in (0..0x80).filter(|&offset| registers.iter().all(|r| r.0 != offset)) {
        let read = |readback| m.peek_font_register(offset, readback);
        assert_eq!(read(true), read(false), "{offset:x}");
    }
    // The code takes no write here, and the row takes one with the switch on.
    m.write_font_register(0x1c, 0x55, true);
    m.write_font_register(0x1d, 0x55, true);
    m.write_font_register(0x1e, 0x0a, false);
    assert_eq!(m.latches, before);
    m.write_font_register(0x1e, 0xfa, true);
    assert_eq!(m.read_font_register(0x1e, true), 0x0a);
    let glyph = m.latches.glyph;
    assert_eq!(glyph.place(), before.glyph.place() + 5 * 2);
    m.write_font_register(0x19, 0xfe, true);
    assert_eq!(m.read_font_register(0x19, true), 0x00);
}

#[test]
fn the_font_window_has_a_register() {
    let mut m = memory();
    for (value, on) in [(0xff, true), (0xfe, false), (0x01, true)] {
        m.write_font_register(0x19, value, false);
        assert_eq!(m.latches.font_window, on);
    }
}

#[test]
fn the_written_flag_clears_when_it_is_read() {
    let mut m = memory();
    // Text memory and kanji memory, and the same bytes at their own address.
    for (address, flag) in [
        (0x0c_8000, 0xff),
        (0x0c_9fff, 0xff),
        (0x0c_a000, 0xff),
        (0x0c_afff, 0xff),
        (0x0c_b000, 0),
        (0xc0_0000, 0),
    ] {
        write(&mut m, address, 1);
        let _ = read(&m, address);
        assert_eq!(m.take_text_written(), flag, "{address:x}");
        assert_eq!(m.take_text_written(), 0);
    }
}

#[test]
fn wave_memory_is_on_the_low_lane() {
    let mut m = memory();
    let mut log = Log::default();
    assert_eq!(m.read(0xf8_0002, true, &mut log), 0x005a);
    assert_eq!(m.read(0xf8_0003, false, &mut log), 0x005a);
    m.write(0xf8_0ffe, 0x1234, true, &mut log);
    m.write(0xf8_0fff, 0x0056, false, &mut log);
    let at = |offset| Location {
        region: Region::WaveRam,
        offset,
    };
    assert_eq!(log.reads, [(at(2), false), (at(3), false)]);
    assert_eq!(
        log.writes,
        [(at(0xffe), 0x34, false), (at(0xfff), 0x56, false)]
    );
}

#[test]
fn device_windows_get_whole_cycles() {
    let mut m = memory();
    let windows = [
        (0x0c_7ffe, Region::VramPlanes, 0x7ffe),
        (0x0c_ff80, Region::TextRegisters, 0),
        (0xa7_fffe, Region::VramTwoLayers, 0x7_fffe),
        (0xb0_0000, Region::VramOneLayer, 0),
        (0xdf_fffe, Region::IcCard, 0xf_fffe),
    ];
    for (address, region, offset) in windows {
        let mut log = Log::default();
        let location = Location { region, offset };
        assert_eq!(m.read(address, true, &mut log), 0xa55a);
        m.write(address, 0xbeef, true, &mut log);
        assert_eq!(log.reads, [(location, true)]);
        assert_eq!(log.writes, [(location, 0xbeef, true)]);
    }
}

// `single-source (Geartowns)`.
#[test]
fn processor_reset_shows_the_rom_again() {
    let mut latches = Latches {
        switches: Switches {
            main_ram: true,
            boot_ram: true,
            dictionary: true,
            dictionary_bank: 3,
            backup_protect: 6,
        },
        protect_vector: true,
        font_window: true,
        text_written: true,
        glyph: glyph(0x3441, 5),
    };
    latches.processor_reset();
    let mut expected = Latches::POWER_ON;
    expected.switches.backup_protect = 6;
    expected.protect_vector = true;
    expected.text_written = true;
    expected.glyph = latches.glyph;
    assert_eq!(latches, expected);
    assert_eq!(latches.glyph, glyph(0x3441, 5));
}

#[test]
fn state_refuses_latch_bits_that_do_not_exist() {
    let mut latches = Latches::POWER_ON;
    latches.switches.dictionary_bank = 0x0f;
    latches.switches.backup_protect = 0x0e;
    assert!(latches.validate().is_ok());
    latches.switches.dictionary_bank = 0x10;
    assert!(latches.validate().is_err());
    latches.switches.dictionary_bank = 0;
    latches.switches.backup_protect = 1;
    assert!(latches.validate().is_err());
}

#[test]
fn memories_start_with_the_fill_of_power_on() {
    let zeros = vec![0; 0x20_0000];
    let Ok(roms) = Roms::new(|part| Some(&zeros[..part.size()])) else {
        panic!("every part is present");
    };
    let power = PowerOn::default();
    let memory = Memory::new(roms, power);
    let byte = |path, key, offset| power.byte(path, 1, key, offset);
    let battery = [13, 0, 0, 0];
    // The first 64 bytes of each page of main memory are those of the plain
    // fill, and go on through the page.
    for (address, expected) in [
        (0x1f_f03f, byte([0; 4], 1, 0x1f_f03f)),
        (0x1f_ffff, byte([0; 4], 1, 0x1f_f03f)),
        (0xc1_ffff, byte([0; 4], 2, 0x1_ffff)),
        (0xf4_1fff, byte(battery, 1, 0x1fff)),
        (0xf4_7fff, byte(battery, 2, 0x5fff)),
    ] {
        assert_eq!(read(&memory, address), expected, "{address:06x}");
    }
}

#[test]
fn the_battery_puts_back_what_it_kept() {
    let mut memory = memory();
    let before = memory.battery_backed().map(|block| block.bytes().to_vec());
    let mut settings = Box::new([0x5a; SETTINGS_RAM_SIZE as usize]);
    settings[0x7ff] = 0x12;
    memory.put_back(&Battery {
        settings: Some(settings),
        backup: None,
    });
    assert_eq!(read(&memory, 0xf4_07ff), 0x12);
    assert_eq!(memory.setting(0x7ff), 0x12);
    assert_eq!(read(&memory, 0xf4_1fff), 0x5a);
    // Nothing was kept of the other one.
    assert_eq!(memory.battery_backed()[1].bytes(), before[1]);

    let mut backup = vec![0xa5; BACKUP_RAM_SIZE as usize];
    backup[0x5fff] = 0x34;
    // The protection stops the processor, not the battery.
    memory.latches.switches.backup_protect = 0x0e;
    memory.put_back(&Battery {
        settings: None,
        backup: Some(backup.try_into().unwrap()),
    });
    assert_eq!(read(&memory, 0xf4_2000), 0xa5);
    assert_eq!(read(&memory, 0xf4_7fff), 0x34);
    assert_eq!(memory.setting(0x7ff), 0x12);
}
