// SPDX-License-Identifier: MPL-2.0
//! Local protocol tests for the right-jack 24LC256.
//!
//! The expectations come from the spec in the `eeprom` module header and R-IO
//! §11 (`crates/top-core/src/a2600/io.rs`, items 50-63), which cites Microchip
//! DS20001203 §§4-8: byte `1010_000w`, a 15-bit word address, 64-byte pages
//! that wrap on STOP, current-address and random reads, roll-over from
//! `0x7FFF` to `0x0000`, and a write cycle that ignores STARTs until
//! `ceil(5 ms * f_CPU)` cycles after the committing STOP (item 60). The tests
//! drive `Serial` and `Image` directly as a bit-banging guest would, with no
//! `System`.

use alloc::{boxed::Box, vec, vec::Vec};
use sha2::{Digest, Sha256};
use top_state::{MemClass, MemId};

use crate::eeprom::{EEPROM_LEN, Image, PATH, Serial};

/// SWCHA D2 and D3 on the right jack (R-IO §11 item 51).
const SDA: u8 = 4;
const SCL: u8 = 8;
/// Item 60: `ceil(0.005 * 3,579,545 / 3)` CPU cycles at the NTSC CPU rate.
const BUSY: u64 = 5966;

/// A guest that bit-bangs the two lines, one resolved `(SCL, SDA)` pair per
/// publish, in the clock-first order of item 52.
struct Guest {
    serial: Serial,
    image: Image,
    cycle: u64,
    scl: bool,
    sda: bool,
}

impl Guest {
    fn new() -> Self {
        Self::with_image(None)
    }

    fn with_image(initial: Option<Box<[u8]>>) -> Self {
        Self {
            serial: Serial::COLD,
            image: Image::new(initial),
            cycle: 100,
            scl: true,
            sda: true,
        }
    }

    fn drive(&mut self, scl: bool, sda: bool) {
        self.scl = scl;
        self.sda = sda;
        let outputs = if scl { SCL } else { 0 } | if sda { SDA } else { 0 };
        self.serial
            .publish(outputs, self.cycle, BUSY, &mut self.image.working);
        self.cycle += 1;
    }

    /// The wired-AND line the guest reads back (item 52).
    fn line(&self) -> bool {
        self.sda && self.serial.pins() & SDA != 0
    }

    /// SDA falls while SCL is high; SDA is high with SCL low before it.
    fn start(&mut self) {
        self.drive(false, true);
        self.drive(true, true);
        self.drive(true, false);
    }

    /// STOP; returns the cycle passed to `publish` for the committing SDA
    /// rise, which is the cycle item 60 counts the write cycle from.
    fn stop(&mut self) -> u64 {
        self.drive(false, false);
        self.drive(true, false);
        let commit = self.cycle;
        self.drive(true, true);
        commit
    }

    fn bit(&mut self, value: bool) {
        self.drive(false, value);
        self.drive(true, value);
        self.drive(false, value);
    }

    /// One byte, MSB first, then the ninth clock; true if the device ACKs.
    fn send(&mut self, byte: u8) -> bool {
        for n in (0..8).rev() {
            self.bit(byte >> n & 1 != 0);
        }
        self.drive(false, true);
        self.drive(true, true);
        let ack = !self.line();
        self.drive(false, true);
        ack
    }

    /// One byte out of the device, then the master's ACK or NAK clock.
    fn receive(&mut self, ack: bool) -> u8 {
        let mut byte = 0;
        for _ in 0..8 {
            self.drive(true, true);
            byte = byte << 1 | u8::from(self.line());
            self.drive(false, true);
        }
        self.drive(false, !ack);
        self.drive(true, !ack);
        self.drive(false, !ack);
        self.drive(false, true);
        byte
    }

    /// START, `0xA0`, then the two address bytes; true if the device acknowledges all three.
    fn set_address(&mut self, address: u16) -> bool {
        let [high, low] = address.to_be_bytes();
        self.start();
        self.send(0xa0) && self.send(high) && self.send(low)
    }

    /// A complete byte write at `address`, ending with STOP.
    fn write(&mut self, address: u16, data: &[u8]) -> u64 {
        assert!(self.set_address(address));
        for &byte in data {
            assert!(self.send(byte));
        }
        self.stop()
    }

    /// Random read: address bytes, repeated START, `0xA1`, `count` bytes,
    /// NAK on the last, STOP.
    fn random_read(&mut self, address: u16, count: usize) -> Vec<u8> {
        assert!(self.set_address(address));
        self.start();
        assert!(self.send(0xa1));
        let out = (0..count).map(|n| self.receive(n + 1 < count)).collect();
        self.stop();
        out
    }

    fn bytes(&self) -> &[u8] {
        self.image.working.bytes()
    }
}

fn pattern(index: usize) -> u8 {
    u8::try_from((index.wrapping_mul(31) ^ (index >> 7)) & 0xff).unwrap()
}

fn patterned() -> Guest {
    let image: Vec<u8> = (0..EEPROM_LEN).map(pattern).collect();
    Guest::with_image(Some(image.into_boxed_slice()))
}

#[test]
fn start_and_stop_with_no_data_change_nothing() {
    let mut guest = Guest::new();
    assert_eq!(guest.serial.pins(), 0xff);
    guest.start();
    assert!(guest.send(0xa0));
    guest.stop();
    assert!(guest.image.dirty().is_none());
    assert!(guest.bytes().iter().all(|&b| b == 0xff));
}

#[test]
fn device_byte_is_acked_only_for_1010_000w() {
    let mut guest = Guest::new();
    for good in [0xa0, 0xa1] {
        guest.start();
        assert!(guest.send(good), "{good:#x}");
        guest.stop();
    }
    for bad in [0x00, 0x50, 0xa2, 0xa4, 0xa8, 0xb0, 0xe0, 0xa3, 0xff] {
        guest.start();
        assert!(!guest.send(bad), "{bad:#x}");
        // The device went back to idle: nothing that follows is ACKed.
        assert!(!guest.send(0x00), "{bad:#x}");
        assert_eq!(guest.serial.pins(), 0xff);
        guest.stop();
    }
    assert!(guest.image.dirty().is_none());
}

#[test]
fn first_scl_fall_after_start_is_not_a_data_clock() {
    let mut guest = Guest::new();
    guest.drive(true, true);
    guest.drive(true, false);
    // The first fall after START. If it were a data clock, the byte below
    // would complete after seven of its own bits.
    guest.drive(false, false);
    for n in (1..8).rev() {
        guest.bit(0xa0u8 >> n & 1 != 0);
        assert!(guest.serial.pins() & SDA != 0, "ACK before bit {n}");
    }
    guest.bit(false);
    assert!(
        guest.serial.pins() & SDA == 0,
        "no ACK after the eighth bit"
    );
    guest.drive(false, true);
    guest.drive(true, true);
    assert!(!guest.line());
    guest.drive(false, true);
    // The ACK clock's fall released the line.
    assert_eq!(guest.serial.pins(), 0xff);
}

#[test]
fn page_write_wraps_inside_the_64_byte_page_on_stop() {
    let mut guest = Guest::new();
    // 0x013e is offset 62 of the page 0x0100..=0x013f.
    guest.write(0x013e, &[0xaa, 0xbb, 0xcc, 0xdd]);
    assert_eq!(guest.bytes()[0x013e], 0xaa);
    assert_eq!(guest.bytes()[0x013f], 0xbb);
    assert_eq!(guest.bytes()[0x0100], 0xcc);
    assert_eq!(guest.bytes()[0x0101], 0xdd);
    // The next page was not touched.
    assert_eq!(guest.bytes()[0x0140], 0xff);
    assert_eq!(guest.bytes()[0x0102], 0xff);
    let changed = guest.bytes().iter().filter(|&&byte| byte != 0xff).count();
    assert_eq!(changed, 4);
}

#[test]
fn nothing_commits_before_stop() {
    let mut guest = Guest::new();
    assert!(guest.set_address(0x0040));
    assert!(guest.send(0x12));
    assert_eq!(guest.bytes()[0x0040], 0xff);
    assert!(guest.image.dirty().is_none());
    guest.stop();
    assert_eq!(guest.bytes()[0x0040], 0x12);
}

#[test]
fn write_cycle_ignores_start_until_the_timer_ends() {
    let mut guest = Guest::new();
    let commit = guest.write(0x0010, &[0x5a]);
    // One cycle short: the START is ignored, so nothing ACKs.
    guest.drive(false, true);
    guest.drive(true, true);
    guest.cycle = commit + BUSY - 1;
    guest.drive(true, false);
    assert!(!guest.send(0xa0));
    guest.stop();
    // Exactly BUSY cycles after the committing STOP the device answers.
    guest.drive(false, true);
    guest.drive(true, true);
    guest.cycle = commit + BUSY;
    guest.drive(true, false);
    assert!(guest.send(0xa0));
    guest.stop();
}

#[test]
fn random_read_returns_the_addressed_bytes() {
    let mut guest = patterned();
    let got = guest.random_read(0x1234, 4);
    assert_eq!(got, (0x1234..0x1238).map(pattern).collect::<Vec<_>>());
    assert!(guest.image.dirty().is_none());
}

#[test]
fn address_high_bit_is_a_dont_care() {
    let mut guest = Guest::new();
    guest.write(0x8100, &[0x42]);
    assert_eq!(guest.bytes()[0x0100], 0x42);
    let mut guest = patterned();
    assert_eq!(guest.random_read(0xa345, 1), [pattern(0x2345)]);
}

#[test]
fn current_address_starts_at_zero_and_follows_the_last_access() {
    let mut guest = patterned();
    guest.start();
    assert!(guest.send(0xa1));
    assert_eq!(guest.receive(true), pattern(0));
    assert_eq!(guest.receive(false), pattern(1));
    guest.stop();
    // The pointer advanced past the last byte read.
    guest.start();
    assert!(guest.send(0xa1));
    assert_eq!(guest.receive(false), pattern(2));
    guest.stop();
    // After a write commits it sits just past the last byte written.
    guest.write(0x0010, &[0x5a]);
    guest.cycle += BUSY;
    guest.start();
    assert!(guest.send(0xa1));
    assert_eq!(guest.receive(false), pattern(0x11));
    guest.stop();
    assert_eq!(guest.bytes()[0x0010], 0x5a);
}

#[test]
fn sequential_read_rolls_over_from_7fff_to_0000() {
    let mut guest = patterned();
    let got = guest.random_read(0x7ffe, 3);
    assert_eq!(got, [pattern(0x7ffe), pattern(0x7fff), pattern(0)]);
}

#[test]
fn master_ack_continues_and_nak_releases_the_line() {
    let mut guest = patterned();
    guest.start();
    assert!(guest.send(0xa1));
    assert_eq!(guest.receive(true), pattern(0));
    assert_eq!(guest.receive(true), pattern(1));
    assert_eq!(guest.receive(false), pattern(2));
    // After the NAK the device is idle and stays off the line.
    for _ in 0..16 {
        guest.drive(true, true);
        assert_eq!(guest.serial.pins(), 0xff);
        guest.drive(false, true);
        assert_eq!(guest.serial.pins(), 0xff);
    }
    guest.stop();
    assert!(guest.image.dirty().is_none());
}

#[test]
fn stop_in_the_middle_of_a_byte_discards_the_buffered_write() {
    let mut guest = Guest::new();
    assert!(guest.set_address(0x0200));
    assert!(guest.send(0x11));
    for value in [true, false, true] {
        guest.bit(value);
    }
    guest.stop();
    assert!(guest.image.dirty().is_none());
    // No write cycle was armed: the next START is accepted at once.
    guest.start();
    assert!(guest.send(0xa0));
    guest.stop();
}

#[test]
fn stop_with_an_address_and_no_data_discards_and_arms_no_timer() {
    let mut guest = Guest::new();
    assert!(guest.set_address(0x0300));
    guest.stop();
    assert!(guest.image.dirty().is_none());
    guest.start();
    assert!(guest.send(0xa0));
    guest.stop();
    assert!(guest.image.dirty().is_none());
}

#[test]
fn a_device_attached_on_held_lines_sees_no_start() {
    let mut guest = Guest::new();
    guest.serial = Serial::attached(SCL);
    guest.scl = true;
    guest.sda = false;
    assert!(!guest.send(0xa0));
    assert_eq!(guest.serial.pins(), 0xff);
}

#[test]
fn image_is_erased_to_ff_and_tracks_unconfirmed_changes() {
    let mut guest = Guest::new();
    assert_eq!(guest.bytes().len(), 32 * 1024);
    assert_eq!(EEPROM_LEN, 32 * 1024);
    assert!(guest.bytes().iter().all(|&b| b == 0xff));
    assert_eq!(
        guest.image.initial_hash,
        <[u8; 32]>::from(Sha256::digest(vec![0xff; 32 * 1024]))
    );
    assert!(guest.image.dirty().is_none());

    guest.write(0x0020, &[0x00]);
    let changed = guest.image.dirty().expect("dirty after a commit").to_vec();
    assert_eq!(changed[0x0020], 0x00);

    // Confirming the generation that was acknowledged clears it.
    guest.image.confirm(&changed);
    assert!(guest.image.dirty().is_none());

    // A rewound branch that restores the earlier bytes differs from what
    // was confirmed, so it is dirty again.
    assert!(guest.image.working.set(0x0020, 0xff));
    assert_eq!(
        guest.image.dirty().expect("dirty after rewind")[0x0020],
        0xff
    );
}

#[test]
fn image_starts_from_the_supplied_bytes() {
    let supplied: Vec<u8> = (0..EEPROM_LEN).map(pattern).collect();
    let guest = Guest::with_image(Some(supplied.clone().into_boxed_slice()));
    assert_eq!(guest.bytes(), supplied.as_slice());
    assert_eq!(
        guest.image.initial_hash,
        <[u8; 32]>::from(Sha256::digest(&supplied))
    );
    assert!(guest.image.dirty().is_none());
}

#[test]
fn image_identity_is_instance_path_7_0_0_0_key_1_volatile() {
    let guest = Guest::new();
    assert_eq!(PATH, [7, 0, 0, 0]);
    assert_eq!(
        guest.image.working.id(),
        MemId {
            path: [7, 0, 0, 0],
            key: 1
        }
    );
    assert_eq!(guest.image.working.class(), MemClass::Volatile);
}
