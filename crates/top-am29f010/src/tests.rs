// SPDX-License-Identifier: MPL-2.0
//! A programmer at the pins of the chip.

use super::*;

/// Ticks in a microsecond.
const US: u64 = 10;

struct Bench {
    chip: Flash,
    now: u64,
}

impl Bench {
    fn new() -> Self {
        let id = MemId {
            path: [0; 4],
            key: 1,
        };
        Self {
            chip: Flash::new(id, US),
            now: 1_000,
        }
    }

    fn wait(&mut self, microseconds: u64) {
        self.now += microseconds * US;
        self.chip.run(self.now);
        assert!(self.chip.state().is_valid(US, self.now));
    }

    fn write(&mut self, address: u32, value: u8) {
        self.chip.write(self.now, address, value);
        assert!(self.chip.state().is_valid(US, self.now));
    }

    fn command(&mut self, value: u8) {
        self.write(0x5555, 0xAA);
        self.write(0x2AAA, 0x55);
        self.write(0x5555, value);
    }

    fn program(&mut self, address: u32, value: u8) {
        self.command(0xA0);
        self.write(address, value);
    }

    /// The sequence of an erase but for its last write.
    fn erase(&mut self) {
        self.command(0x80);
        self.write(0x555, 0xAA);
        self.write(0x2AA, 0x55);
    }

    fn read(&mut self, address: u32) -> u8 {
        self.chip.read(address)
    }
}

/// A bench with a zero at the first and the last byte of each sector.
fn marked() -> Bench {
    let mut bench = Bench::new();
    for sector in 0..BYTES / SECTOR_BYTES {
        for at in [0, SECTOR_BYTES - 1] {
            let array = bench.chip.array_mut();
            assert!(array.set(sector * SECTOR_BYTES + at, 0));
        }
    }
    bench
}

fn erased(bench: &Bench) -> u8 {
    let sectors = bench.chip.array().bytes().chunks(SECTOR_BYTES);
    sectors.enumerate().fold(0, |set, (index, sector)| {
        let ends = [sector[0], sector[SECTOR_BYTES - 1]];
        assert_eq!(ends[0], ends[1]);
        set | u8::from(ends[0] == ERASED) << index
    })
}

#[test]
fn it_names_itself_until_a_reset() {
    let mut bench = Bench::new();
    bench.command(0x90);
    let codes = [0, 1, 2, 0x1_C002].map(|address| bench.read(address));
    assert_eq!(codes, [0x01, 0x20, 0, 0]);
    bench.write(0x1_2345, 0xF0);
    assert_eq!(bench.read(0), ERASED);
    bench.command(0x90);
    bench.command(0xF0);
    assert_eq!(bench.read(0), ERASED);
}

#[test]
fn a_byte_takes_seven_microseconds() {
    let mut bench = Bench::new();
    bench.program(0x1_2345, 0x35);
    assert_eq!(bench.chip.next(), Some(bench.now + 7 * US));
    // The inverse of bit 7, and a bit that changes.
    assert_eq!([bench.read(0x1_2345), bench.read(0x1_2345)], [0xC0, 0x80]);
    // It listens to nothing.
    bench.write(0, 0xF0);
    bench.write(0, 0xB0);
    bench.wait(6);
    assert_eq!(bench.read(0x1_2345) & 0x80, 0x80);
    bench.wait(1);
    assert_eq!(bench.read(0x1_2345), 0x35);
    assert_eq!(bench.chip.next(), None);
    // Bits that are already clear can be cleared again.
    bench.program(0x1_2345, 0x05);
    bench.wait(7);
    assert_eq!(bench.read(0x1_2345), 0x05);
}

#[test]
fn the_value_of_a_reset_can_be_programmed() {
    let mut bench = Bench::new();
    bench.program(5, 0xF0);
    bench.wait(7);
    assert_eq!(bench.read(5), 0xF0);
}

#[test]
fn a_bit_cannot_be_set_again() {
    let mut bench = Bench::new();
    bench.program(5, 0x0F);
    bench.wait(7);
    bench.program(5, 0xF3);
    bench.wait(299);
    assert_eq!(bench.read(5) & 0xA0, 0);
    bench.write(0, 0xF0);
    bench.wait(1);
    assert_eq!(bench.read(5) & 0xA0, 0x20);
    bench.program(6, 0);
    assert_eq!(bench.read(5) & 0xA0, 0x20);
    bench.write(0, 0xF0);
    assert_eq!([bench.read(5), bench.read(6)], [0x03, ERASED]);
}

#[test]
fn a_wrong_write_ends_the_sequence() {
    let mut bench = Bench::new();
    // A wrong address, a wrong value, and a value that needs the start.
    for wrong in [(0x554, 0xA0), (0x555, 0xA1), (0x555, 0xAA)] {
        bench.write(0x555, 0xAA);
        bench.write(0x2AA, 0x55);
        bench.write(wrong.0, wrong.1);
        bench.write(7, 0);
        bench.wait(10);
        assert_eq!(bench.read(7), ERASED, "{wrong:x?}");
    }
}

#[test]
fn an_erase_waits_for_further_sectors() {
    let mut bench = marked();
    bench.erase();
    bench.write(0x4123, 0x30);
    bench.wait(49);
    assert_eq!(bench.read(0x4000) & 0x88, 0);
    bench.write(0x1_FFFF, 0x30);
    bench.wait(49);
    assert_eq!(bench.read(0x4000) & 0x88, 0);
    bench.wait(1);
    // Too late for one more.
    bench.write(0, 0x30);
    assert_eq!(bench.read(0x4000) & 0x88, 0x08);
    bench.wait(999_999);
    assert_eq!(erased(&bench), 0);
    bench.wait(1);
    assert_eq!(erased(&bench), 0b1000_0010);
    assert_eq!([bench.read(0x4000), bench.read(0)], [ERASED, 0]);
}

#[test]
fn another_command_in_the_wait_cancels_the_erase() {
    let mut bench = marked();
    bench.erase();
    bench.write(0, 0x30);
    bench.write(0, 0xF0);
    assert_eq!(bench.chip.next(), None);
    bench.wait(2_000_000);
    assert_eq!((erased(&bench), bench.read(0)), (0, 0));
}

#[test]
fn the_whole_chip_is_erased_at_once() {
    let mut bench = marked();
    bench.erase();
    bench.write(0x555, 0x10);
    assert_eq!(bench.read(0) & 0x88, 0x08);
    // An erase of the chip is not suspended.
    bench.write(0, 0xB0);
    bench.wait(1_000_000);
    assert_eq!(erased(&bench), 0xFF);
}

#[test]
fn an_erase_can_be_suspended() {
    let mut bench = marked();
    bench.erase();
    bench.write(0, 0x30);
    bench.wait(50 + 400_000);
    bench.write(0, 0xB0);
    assert_eq!(bench.chip.next(), None);
    // The sector reads its status, which stands still, and the others their
    // bytes.
    let status = bench.read(3);
    assert_eq!((status & 0xA0, bench.read(3)), (0x80, status));
    assert_eq!([bench.read(0x4000), bench.read(0x4001)], [0, ERASED]);
    // Programming works outside the sector only, and there is no other erase.
    for address in [0x4001, 1] {
        bench.program(address, 0x55);
        bench.wait(7);
    }
    assert_eq!(bench.read(0x4001), 0x55);
    assert_eq!(bench.chip.array().bytes()[1], ERASED);
    bench.erase();
    bench.write(0x4000, 0x30);
    bench.wait(700_000);
    assert_eq!(erased(&bench), 0);
    // The identification comes back to the suspended erase.
    bench.command(0x90);
    assert_eq!(bench.read(0), MAKER);
    bench.write(0, 0xF0);
    assert_eq!(bench.read(3), status);
    bench.write(0x1_0000, 0x30);
    bench.wait(599_999);
    assert_eq!(erased(&bench), 0);
    bench.wait(1);
    assert_eq!((erased(&bench), bench.read(1)), (1, ERASED));
}

#[test]
fn a_suspension_in_the_wait_leaves_the_whole_erase() {
    let mut bench = marked();
    bench.erase();
    bench.write(0, 0x30);
    bench.wait(20);
    bench.write(0, 0xB0);
    bench.write(0, 0x30);
    assert_eq!(bench.chip.next(), Some(bench.now + 1_000_000 * US));
}

#[test]
fn one_long_run_is_many_short_ones() {
    let start = || {
        let mut bench = marked();
        bench.erase();
        bench.write(0x8000, 0x30);
        bench
    };
    let (mut whole, mut parts) = (start(), start());
    whole.wait(1_100_000);
    for _ in 0..11 {
        parts.wait(100_000);
    }
    assert_eq!(whole.chip.state(), parts.chip.state());
    assert_eq!((erased(&whole), erased(&parts)), (4, 4));
}

#[test]
fn an_image_has_the_size_of_the_chip() {
    let mut bench = Bench::new();
    assert!(!bench.chip.set_image(&[0; SECTOR_BYTES]));
    assert_eq!(bench.read(0), ERASED);
    assert!(bench.chip.set_image(marked().chip.array().bytes()));
    assert_eq!([bench.read(0), bench.read(1)], [0, ERASED]);
}

#[test]
fn an_impossible_state_is_refused() {
    let good = State::new();
    assert!(good.is_valid(US, 0));
    let bad = [
        State {
            address: 0x2_0000,
            ..good
        },
        State { sectors: 1, ..good },
        State {
            suspended: true,
            ..good
        },
        State {
            work: Work::Erase,
            ..good
        },
        State {
            work: Work::Program,
            until: 71,
            ..good
        },
        State {
            work: Work::Program,
            identify: true,
            ..good
        },
        State {
            left: ERASE * US + 1,
            ..good
        },
        State {
            work: Work::Erase,
            sectors: 1,
            suspended: true,
            ..good
        },
    ];
    for state in bad {
        assert!(!state.is_valid(US, 0), "{state:?}");
    }
}
