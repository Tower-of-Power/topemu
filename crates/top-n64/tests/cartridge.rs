// SPDX-License-Identifier: MPL-2.0
//! The cartridge and its save memory, against references 21 and 22 of the
//! crate header.

use top_joybus::{Answer, Clock, Reply, Request};
use top_n64::cartridge::{Chips, SaveKind, Slot};
use top_n64::flash::Model;
use top_n64::pi::{Pi, Register};
use top_n64::ram::Ram;

const SAVE: u32 = 0x0800_0000;
const COMMAND: u32 = 0x0801_0000;

/// Main memory of a few pages.
struct Main(Vec<u8>);

impl Ram for Main {
    fn read(&mut self, address: u32, bytes: &mut [u8]) {
        let start = address as usize;
        bytes.copy_from_slice(&self.0[start..start + bytes.len()]);
    }

    fn write(&mut self, address: u32, bytes: &[u8]) {
        let start = address as usize;
        self.0[start..start + bytes.len()].copy_from_slice(bytes);
    }
}

/// A console with nothing but the interface and a cartridge.
struct Rig {
    pi: Pi,
    main: Main,
    rom: Vec<u8>,
    kind: SaveKind,
    save: Vec<u8>,
    chips: Chips,
}

impl Rig {
    fn new(kind: SaveKind) -> Self {
        let mut pi = Pi::default();
        // The page size that the Flash page recommends.
        pi.write(Register::Dom2Pgs as u32, 0xf);
        pi.write(Register::Dom1Pgs as u32, 7);
        Self {
            pi,
            main: Main(vec![0; 0x2_0000]),
            rom: (0..=255).collect(),
            kind,
            save: vec![0; kind.bytes()],
            chips: Chips::new(kind),
        }
    }

    fn with<T>(&mut self, run: impl FnOnce(&mut Pi, &mut Main, &mut Slot<'_>) -> T) -> T {
        let mut slot = Slot {
            rom: &self.rom,
            kind: self.kind,
            save: &mut self.save,
            chips: &mut self.chips,
            clock: None,
        };
        run(&mut self.pi, &mut self.main, &mut slot)
    }

    fn read(&mut self, address: u32) -> u32 {
        self.with(|pi, _, slot| pi.read_bus(slot, address).0)
    }

    fn write(&mut self, address: u32, word: u32) {
        self.with(|pi, _, slot| pi.write_bus(slot, address, word));
        self.pi.finish_write();
    }

    fn command(&mut self, word: u32) {
        self.write(COMMAND, word);
    }

    fn transfer(&mut self, length: Register, main: u32, address: u32, bytes: u32) {
        self.pi.write(Register::DramAddr as u32, main);
        self.pi.write(Register::CartAddr as u32, address);
        self.pi.write(length as u32, bytes - 1);
        while self.pi.remaining != 0 {
            self.with(|pi, main, slot| pi.block(slot, main));
        }
    }

    /// Bytes that a transfer to main memory brings.
    fn load(&mut self, address: u32, bytes: u32) -> Vec<u8> {
        self.transfer(Register::WrLen, 0, address, bytes);
        self.main.0[..bytes as usize].to_vec()
    }

    /// Transfers bytes from main memory to the cartridge.
    fn store(&mut self, address: u32, bytes: &[u8]) {
        self.main.0[..bytes.len()].copy_from_slice(bytes);
        self.transfer(
            Register::RdLen,
            0,
            address,
            u32::try_from(bytes.len()).unwrap(),
        );
    }

    /// Lets the operation in progress end and returns its length.
    fn finish(&mut self) -> u32 {
        let cycles = self.chips.next_event().expect("an operation");
        self.chips.pass(cycles - 1);
        assert_eq!(self.chips.next_event(), Some(1));
        self.chips.pass(1);
        assert_eq!(self.chips.next_event(), None);
        cycles
    }
}

fn flash(model: Model) -> Rig {
    Rig::new(SaveKind::Flash(model))
}

#[test]
fn rom_and_open_bus() {
    let mut rig = Rig::new(SaveKind::None);
    assert_eq!(rig.read(0x1000_0004), 0x0405_0607);
    assert_eq!(rig.read(0x1000_1234), 0x1234_1236);
    assert_eq!(rig.read(SAVE + 0x10), 0x0010_0012);
    assert_eq!(rig.read(0x0500_0508), 0x0508_050a);
    rig.write(0x1000_0004, 0);
    assert_eq!(rig.read(0x1000_0004), 0x0405_0607);
}

#[test]
fn sram_repeats() {
    let mut rig = Rig::new(SaveKind::Sram);
    rig.write(SAVE + 0x7ffc, 0x1234_5678);
    assert_eq!(rig.save[0x7ffc..], [0x12, 0x34, 0x56, 0x78]);
    assert_eq!(rig.read(SAVE + 0xfffc), 0x1234_5678);
    rig.store(SAVE + 0x100, &[1, 2, 3, 4, 5, 6, 7, 8]);
    assert_eq!(rig.load(SAVE + 0x100, 8), [1, 2, 3, 4, 5, 6, 7, 8]);
}

#[test]
fn sram_banks() {
    let mut rig = Rig::new(SaveKind::SramBanked);
    for bank in 0..3 {
        rig.write(SAVE + (bank << 18), 0x1111_1111 * (bank + 1));
    }
    assert_eq!(
        [rig.save[0], rig.save[0x8000], rig.save[0x1_0000]],
        [0x11, 0x22, 0x33]
    );
    // No chip behind the first 32 KiB of a bank, and no fourth bank.
    assert_eq!(rig.read(SAVE + 0x8000), 0x8000_8002);
    assert_eq!(rig.read(SAVE + (3 << 18)), 0x0000_0002);
}

#[test]
fn flash_identifier() {
    let macronix = [0x11, 0x11, 0x80, 0x01, 0, 0xc2, 0, 0x1d];
    let matsushita = [0x11, 0x11, 0x80, 0x01, 0, 0x32, 0, 0xf1];
    let mut rig = flash(Model::Mx29L1101A);
    rig.command(0xe100_0000);
    let bytes = rig.load(SAVE, 16);
    assert_eq!([&bytes[..8], &bytes[8..]], [macronix, macronix]);
    // A processor read is a burst of its own.
    assert_eq!(rig.read(SAVE + 4), 0x1111_8001);
    assert_eq!(rig.read(COMMAND), 0x1111_8001);

    let mut rig = flash(Model::Mn63F8Mpn);
    rig.command(0xe100_0000);
    let bytes = rig.load(SAVE, 12);
    assert_eq!(
        [&bytes[..8], &bytes[8..]],
        [&matsushita[..], &[0, 0xf1, 0, 0xf1]]
    );
    // Nothing answers from the command register on, until the next command.
    assert_eq!(rig.read(COMMAND), 0x0000_0002);
    assert_eq!(rig.read(SAVE + 8), 0x0008_000a);
    rig.command(0xe100_0000);
    assert_eq!(rig.read(SAVE), 0x1111_8001);
}

#[test]
fn flash_program_and_erase() {
    // Cycles of 62.5 MHz: 85 ms, 85 ms, 3.5 ms; 280 ms, 300 ms, 300 us.
    for (model, times, idle, good) in [
        (
            Model::Mx29L1101A,
            [5_312_500, 5_312_500, 218_750],
            0x8c,
            0x0c,
        ),
        (Model::Mn63F8Mpn, [17_500_000, 18_750_000, 18_750], 0x80, 0),
    ] {
        let mut rig = flash(model);
        let status = |status: u32| status << 16 | status;
        rig.command(0xd200_0000);
        assert_eq!(rig.read(SAVE), status(idle));

        // An erase alone does nothing.
        rig.command(0x7800_0000);
        assert_eq!(rig.chips.next_event(), None);
        // Page 0x123 is in sector 2.
        rig.command(0x4b00_0123);
        rig.command(0x7800_0000);
        assert_eq!(rig.read(SAVE), status(good | 2));
        // A command during the operation is lost.
        rig.command(0xf000_0000);
        assert_eq!(rig.read(SAVE), status(good | 2));
        assert_eq!(rig.finish(), times[0]);
        assert_eq!(rig.read(SAVE), status(0x88 | good));
        let erased = |byte: &u8| *byte == 0xff;
        assert!(rig.save[0x8000..0xc000].iter().all(erased));
        assert_eq!(rig.save.iter().filter(|byte| erased(byte)).count(), 0x4000);
        rig.write(SAVE, 0);
        assert_eq!(rig.read(SAVE), status(idle));

        let page: Vec<u8> = (0..128).collect();
        rig.command(0xb400_0000);
        assert_eq!(rig.read(SAVE), 0xffff_ffff);
        rig.store(SAVE, &page);
        assert_eq!(rig.load(SAVE, 128), page);
        rig.command(0xa500_0101);
        assert_eq!(rig.read(SAVE), status(good | 1));
        assert_eq!(rig.finish(), times[2]);
        assert_eq!(rig.read(SAVE), status(0x84 | good));
        assert_eq!(rig.save[0x8080..0x8100], page);
        // The buffer is all ones again.
        rig.command(0xb400_0000);
        assert_eq!(rig.read(SAVE), 0xffff_ffff);
        rig.command(0xf000_0000);
        assert_eq!(rig.load(SAVE + 0x8080, 128), page);

        rig.command(0x3c00_0000);
        rig.command(0x7800_0000);
        assert_eq!(rig.finish(), times[1]);
        assert!(rig.save.iter().all(erased));
    }
}

#[test]
fn flash_program_clears_bits_only() {
    let mut rig = flash(Model::default());
    rig.save[..4].copy_from_slice(&[0xf0, 0xff, 0x0f, 0x00]);
    rig.command(0xb400_0000);
    rig.write(SAVE, 0x3c3c_3c3c);
    rig.command(0xa500_0000);
    assert_eq!(rig.save[..4], [0x30, 0x3c, 0x0c, 0x00]);
}

#[test]
fn flash_page_buffer_writes() {
    for (model, second) in [
        (Model::Mx29L1101A, 0x5a5a_5a5a),
        (Model::Mn63F8Mpn, 0x0000_0000),
    ] {
        let mut rig = flash(model);
        rig.command(0xb400_0000);
        rig.write(SAVE + 8, 0xa5a5_a5a5);
        rig.write(SAVE + 8, 0x5a5a_5a5a);
        assert_eq!(rig.read(SAVE + 8), second);
        assert_eq!(rig.read(SAVE + 4), 0xffff_ffff);
    }
}

#[test]
fn flash_status_without_answer() {
    let mut rig = flash(Model::default());
    rig.command(0xd200_0000);
    assert_eq!(rig.read(COMMAND + 4), 0x0004_0006);
    assert_eq!(rig.read(SAVE), 0x0000_0002);
    rig.command(0xd200_0000);
    assert_eq!(rig.read(SAVE), 0x008c_008c);
}

#[test]
fn flash_reads_go_round() {
    for (model, address) in [(Model::Mx29L1101A, 0xfff8), (Model::Mx29L1100, 0x7ffc)] {
        let mut rig = flash(model);
        rig.save[0x8000..0x8008].fill(1);
        rig.save[0xfff8..0x1_0000].fill(2);
        rig.save[0x1_0000..0x1_0008].fill(3);
        let bytes = rig.load(SAVE + address, 16);
        assert_eq!([&bytes[..8], &bytes[8..]], [[2; 8], [1; 8]]);
        // A page of 128 bytes makes the interface send the address again.
        rig.pi.write(Register::Dom2Pgs as u32, 5);
        let bytes = rig.load(SAVE + 0xfff8, 16);
        let expected = if model.word_address() { 0 } else { 3 };
        assert_eq!(bytes[8..], [expected; 8]);
    }
}

#[test]
fn eeprom() {
    let mut reply: Reply = [0; 63];
    let mut rig = Rig::new(SaveKind::Sram);
    let info = Request::Command(&[0]);
    assert_eq!(
        rig.with(|_, _, slot| slot.answer(info, &mut reply)),
        Answer::NoDevice
    );

    let mut rig = Rig::new(SaveKind::Eeprom4k);
    let write = [5, 1, 1, 2, 3, 4, 5, 6, 7, 8];
    let mut ask = |rig: &mut Rig, sent: &[u8]| {
        let answer = rig.with(|_, _, slot| slot.answer(Request::Command(sent), &mut reply));
        (answer, reply[2])
    };
    assert_eq!(ask(&mut rig, &write).0, Answer::Bytes(1));
    assert_eq!(rig.save[8..16], write[2..]);
    assert_eq!(ask(&mut rig, &[0]), (Answer::Bytes(3), 0x80));
    // A refused write does not make the first one longer.
    rig.chips.pass(300_000);
    assert_eq!(ask(&mut rig, &write).0, Answer::Bytes(1));
    assert_eq!(rig.finish(), 75_000);
    assert_eq!(ask(&mut rig, &[0]), (Answer::Bytes(3), 0));
}

#[test]
fn cartridge_clock_and_eeprom_coexist_on_channel_4() {
    let mut reply: Reply = [0; 63];
    let mut clock = Clock::default();

    // Clock alone answers 0x06..=0x08 and ignores 0x00.
    let mut rig = Rig::new(SaveKind::None);
    let mut slot = Slot {
        rom: &rig.rom,
        kind: rig.kind,
        save: &mut rig.save,
        chips: &mut rig.chips,
        clock: Some(&mut clock),
    };
    assert_eq!(
        slot.answer(Request::Command(&[0x00]), &mut reply),
        Answer::NoDevice
    );
    assert_eq!(
        slot.answer(Request::Command(&[0x06]), &mut reply),
        Answer::Bytes(3)
    );
    assert_eq!(reply[..3], [0x00, 0x10, 0x00]);

    // Clock and EEPROM together both answer their own commands.
    let mut rig = Rig::new(SaveKind::Eeprom4k);
    let mut slot = Slot {
        rom: &rig.rom,
        kind: rig.kind,
        save: &mut rig.save,
        chips: &mut rig.chips,
        clock: Some(&mut clock),
    };
    assert_eq!(
        slot.answer(Request::Command(&[0x00]), &mut reply),
        Answer::Bytes(3)
    );
    assert_eq!(reply[..3], [0x00, 0x80, 0x00]);
    assert_eq!(
        slot.answer(Request::Command(&[0x06]), &mut reply),
        Answer::Bytes(3)
    );
    assert_eq!(reply[..3], [0x00, 0x10, 0x00]);
    assert_eq!(
        slot.answer(Request::Command(&[0x07, 0x02]), &mut reply),
        Answer::Bytes(9)
    );
    assert_eq!(reply[..8], [0x00, 0x00, 0x80, 0x01, 0x06, 0x01, 0x00, 0x01]);
    assert_eq!(reply[8], 0x00);

    // Without a clock, an EEPROM cartridge stays silent on 0x06.
    let mut rig = Rig::new(SaveKind::Eeprom4k);
    assert_eq!(
        rig.with(|_, _, slot| slot.answer(Request::Command(&[0x06]), &mut reply)),
        Answer::Silent
    );
}
