// SPDX-License-Identifier: MPL-2.0
//! The flash ROM, from the data sheet of the MBM29F002TC.

use top_dc::flash::{
    DEVICE, ERASE_NS, ERASE_WAIT_NS, Flash, PROGRAM_LIMIT_NS, PROGRAM_NS, PROTECTED_ERASE_NS,
    PROTECTED_PROGRAM_NS, SECTORS,
};
use top_dc::map::FLASH_LEN;

/// The factory sector.
const FACTORY: u32 = 0x1_A000;

struct Bench {
    flash: Flash,
    array: Vec<u8>,
    now: u64,
}

impl Bench {
    fn new() -> Self {
        Self {
            flash: Flash::default(),
            array: vec![0; FLASH_LEN as usize],
            now: 1_000,
        }
    }

    fn write(&mut self, offset: u32, value: u8) {
        self.flash.settle(self.now, &mut self.array);
        self.flash.write(self.now, offset, value, &self.array);
    }

    fn read(&mut self, offset: u32) -> u8 {
        self.flash.settle(self.now, &mut self.array);
        self.flash.read(self.now, offset, &self.array)
    }

    /// The two unlock writes and a command.
    fn command(&mut self, value: u8) {
        self.write(0x555, 0xAA);
        self.write(0x2AA, 0x55);
        self.write(0x555, value);
    }

    fn erase(&mut self, sector: u32) {
        self.command(0x80);
        self.write(0x555, 0xAA);
        self.write(0x2AA, 0x55);
        self.write(sector, 0x30);
    }

    fn program(&mut self, offset: u32, value: u8) {
        self.command(0xA0);
        self.write(offset, value);
    }

    fn blank(&self, sector: usize) -> bool {
        let (first, size) = SECTORS[sector];
        let range = first as usize..(first + size) as usize;
        self.array[range].iter().all(|&byte| byte == 0xFF)
    }
}

#[test]
fn sectors_cover_the_window() {
    let mut next = 0;
    for (first, size) in SECTORS {
        assert_eq!(first, next);
        next += size;
    }
    assert_eq!(next, FLASH_LEN);
}

#[test]
fn identification() {
    let mut bench = Bench::new();
    bench.command(0x90);
    assert_eq!((bench.read(0), bench.read(1)), (0x04, DEVICE));
    assert_eq!((bench.read(2), bench.read(FACTORY + 2)), (0, 1));
    bench.write(0, 0xF0);
    assert_eq!(bench.read(0), 0);
}

#[test]
fn upper_address_bits_do_not_matter() {
    let mut bench = Bench::new();
    bench.write(0x1_0D55, 0xAA);
    bench.write(0x0_FAAA, 0x55);
    bench.write(0x1_F555, 0x90);
    assert_eq!(bench.read(0), 0x04);
}

#[test]
fn wrong_sequence_returns_to_the_array() {
    let mut bench = Bench::new();
    bench.write(0x555, 0xAA);
    bench.write(0x2AA, 0x54);
    bench.write(0x555, 0x90);
    assert_eq!(bench.read(0), 0);
}

#[test]
fn program_with_polling() {
    let mut bench = Bench::new();
    bench.array.fill(0xFF);
    bench.program(0x100, 0x55);
    // Bit 7 is the inverse of the programmed bit, bit 6 toggles, bit 2 is 1.
    assert_eq!([bench.read(0x100), bench.read(0x100)], [0xC4, 0x84]);
    // Commands are ignored meanwhile.
    bench.write(0, 0xF0);
    bench.now += PROGRAM_NS - 1;
    assert_eq!(bench.read(0x100), 0xC4);
    bench.now += 1;
    assert_eq!(bench.read(0x100), 0x55);
    // Further bits can be cleared.
    bench.program(0x100, 0x11);
    bench.now += PROGRAM_NS;
    assert_eq!(bench.read(0x100), 0x11);
}

#[test]
fn programming_a_one_never_ends() {
    let mut bench = Bench::new();
    bench.program(0x100, 0x80);
    assert_eq!(bench.read(0x100) & 0x20, 0);
    bench.now += PROGRAM_LIMIT_NS;
    assert_eq!(bench.read(0x100) & 0xA0, 0x20);
    bench.write(0, 0xF0);
    assert_eq!(bench.read(0x100), 0);
}

#[test]
fn erase_of_two_sectors() {
    let mut bench = Bench::new();
    bench.erase(0x1_0000);
    // Bit 3 is 0 while further sectors are accepted; bits 6 and 2 toggle.
    assert_eq!([bench.read(0x1_0000), bench.read(0x1_0000)], [0x44, 0]);
    bench.now += ERASE_WAIT_NS - 1;
    bench.write(0x1_FFFF, 0x30);
    bench.now += ERASE_WAIT_NS;
    assert_eq!([bench.read(0x1_0000), bench.read(0x1_0000)], [0x4C, 0x08]);
    // Another sector comes too late.
    bench.write(0, 0x30);
    bench.now += 2 * ERASE_NS;
    assert_eq!(bench.read(0x1_0000), 0xFF);
    let blank = [0, 1, 2, 3, 4].map(|sector| bench.blank(sector));
    assert_eq!(blank, [false, true, false, false, true]);
}

#[test]
fn other_command_cancels_a_waiting_erase() {
    let mut bench = Bench::new();
    bench.erase(0);
    bench.write(0, 0xF0);
    bench.now += 2 * ERASE_NS;
    assert_eq!(bench.read(0), 0);
}

#[test]
fn protected_sector_keeps_its_data() {
    let mut bench = Bench::new();
    bench.array[FACTORY as usize] = 0x30;
    bench.program(FACTORY, 0);
    assert_ne!(bench.read(FACTORY), 0x30);
    bench.now += PROTECTED_PROGRAM_NS;
    assert_eq!(bench.read(FACTORY), 0x30);
    bench.erase(FACTORY);
    bench.now += ERASE_WAIT_NS + PROTECTED_ERASE_NS - 1;
    assert_ne!(bench.read(FACTORY), 0x30);
    bench.now += 1;
    assert_eq!(bench.read(FACTORY), 0x30);

    // A chip erase passes over it as well.
    bench.command(0x80);
    bench.command(0x10);
    bench.now += 6 * ERASE_NS;
    assert_eq!(bench.read(FACTORY), 0x30);
    let blank = [0, 1, 2, 3, 4].map(|sector| bench.blank(sector));
    assert_eq!(blank, [true, true, true, false, true]);
}

#[test]
fn erase_suspend_and_resume() {
    let mut bench = Bench::new();
    bench.array[0] = 0x0F;
    bench.erase(0x1_0000);
    bench.now += ERASE_WAIT_NS + ERASE_NS / 4;
    assert_eq!(bench.read(0) & 0x80, 0);
    bench.write(0, 0xB0);
    // Other sectors can be read and programmed.
    assert_eq!(bench.read(0), 0x0F);
    bench.program(0, 0x05);
    bench.now += PROGRAM_NS;
    assert_eq!(bench.read(0), 0x05);
    // The suspended one gives bits 7 and 6 set and toggles bit 2.
    let status = [bench.read(0x1_0000), bench.read(0x1_0000)];
    assert_eq!([status[0] & 0xC0, status[0] ^ status[1]], [0xC0, 0x04]);
    bench.now += 9 * ERASE_NS;
    assert_eq!(bench.read(0), 0x05);
    bench.write(0, 0x30);
    bench.now += ERASE_NS * 3 / 4 - 1;
    assert_ne!(bench.read(0), 0x05);
    bench.now += 1;
    assert_eq!(bench.read(0), 0x05);
    assert!(bench.blank(1));
}
