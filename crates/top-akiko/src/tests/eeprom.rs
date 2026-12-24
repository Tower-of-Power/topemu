// SPDX-License-Identifier: MPL-2.0
//! Whole transactions as a master makes them, from the datasheet \[4].

extern crate std;

use std::vec::Vec;

use crate::EEPROM_BYTES;
use crate::eeprom::Eeprom;

/// A master, the chip and its array.
struct Bus {
    chip: Eeprom,
    memory: [u8; EEPROM_BYTES],
}

impl Bus {
    fn new() -> Self {
        let mut memory = [0; EEPROM_BYTES];
        for (index, cell) in memory.iter_mut().enumerate() {
            *cell = u8::try_from(index % 251).expect("below 251");
        }
        Self {
            chip: Eeprom::new(),
            memory,
        }
    }

    fn set(&mut self, clock: bool, data: bool) {
        self.chip.lines(clock, data, &self.memory);
    }

    /// Works from an idle bus and as a repeated START.
    fn start(&mut self) {
        self.set(false, true);
        self.set(true, true);
        self.set(true, false);
        self.set(false, false);
    }

    fn stop(&mut self) {
        self.set(false, false);
        self.set(true, false);
        self.set(true, true);
    }

    /// One clock with `data` from the master; returns the wire level.
    fn clock(&mut self, data: bool) -> bool {
        self.set(false, data);
        self.set(true, data);
        let wire = data && !self.chip.pulls_low();
        self.set(false, data);
        wire
    }

    /// Sends a byte and returns true when it was acknowledged.
    fn send(&mut self, byte: u8) -> bool {
        for bit in (0..8).rev() {
            self.clock((byte >> bit) & 1 != 0);
        }
        !self.clock(true)
    }

    fn receive(&mut self, acknowledge: bool) -> u8 {
        let byte = (0..8).fold(0, |byte, _| (byte << 1) | u8::from(self.clock(true)));
        self.clock(!acknowledge);
        byte
    }

    /// Everything but the STOP of a write.
    fn write(&mut self, address: u16, data: &[u8]) {
        let [block, low] = address.to_be_bytes();
        self.start();
        assert!(self.send(0xA0 | (block << 1)));
        assert!(self.send(low));
        for &byte in data {
            assert!(self.send(byte));
        }
    }

    fn read(&mut self, address: u16, count: usize) -> Vec<u8> {
        self.write(address, &[]);
        self.start();
        let [block, _] = address.to_be_bytes();
        assert!(self.send(0xA1 | (block << 1)));
        let bytes = (1..=count).map(|n| self.receive(n < count)).collect();
        self.stop();
        bytes
    }
}

#[test]
fn a_write_is_kept_after_its_write_time() {
    let mut bus = Bus::new();
    let before = bus.memory;
    bus.write(0x234, &[0x81, 0x7E]);
    bus.stop();
    assert!(bus.chip.writing());
    assert_eq!(bus.memory, before);
    // The chip answers nothing while it writes, and polling does no harm.
    bus.start();
    assert!(!bus.send(0xA0));
    bus.stop();
    assert!(bus.chip.writing());
    bus.chip.finish_write(&mut bus.memory);
    assert!(!bus.chip.writing());
    let mut expected = before;
    expected[0x234] = 0x81;
    expected[0x235] = 0x7E;
    assert_eq!(bus.memory, expected);
    assert_eq!(bus.read(0x234, 2), [0x81, 0x7E]);
}

#[test]
fn a_write_during_the_write_time_is_ignored() {
    let mut bus = Bus::new();
    let mut expected = bus.memory;
    bus.write(0x120, &[0x55]);
    bus.stop();
    bus.start();
    for byte in [0xA6, 0x40, 0xAA] {
        assert!(!bus.send(byte));
    }
    bus.stop();
    bus.chip.finish_write(&mut bus.memory);
    expected[0x120] = 0x55;
    assert_eq!(bus.memory, expected);
}

#[test]
fn a_write_wraps_inside_its_page() {
    let mut bus = Bus::new();
    let mut expected = bus.memory;
    let data: Vec<u8> = (0xC0..0xD2).collect();
    bus.write(0x1FE, &data);
    bus.stop();
    bus.chip.finish_write(&mut bus.memory);
    // 18 bytes from offset 14: the last two replace the first two.
    expected[0x1FE] = 0xD0;
    expected[0x1FF] = 0xD1;
    expected[0x1F0..0x1FE].copy_from_slice(&data[2..16]);
    assert_eq!(bus.memory, expected);
}

#[test]
fn a_read_runs_through_blocks_and_wraps_at_the_end() {
    let mut bus = Bus::new();
    let expected = [
        bus.memory[0x3FE],
        bus.memory[0x3FF],
        bus.memory[0],
        bus.memory[1],
    ];
    assert_eq!(bus.read(0x3FE, 4), expected);
    assert_eq!(bus.read(0x0FF, 2), [bus.memory[0x0FF], bus.memory[0x100]]);
    // Without an address byte the read goes on where the last one ended.
    bus.start();
    assert!(bus.send(0xA3));
    assert_eq!(bus.receive(false), bus.memory[0x101]);
    // The refused byte ended the read: the line is free.
    assert!(bus.clock(true));
    bus.stop();
}

#[test]
fn an_unfinished_write_is_dropped() {
    let mut bus = Bus::new();
    // A repeated START instead of the STOP.
    bus.write(0x010, &[0xFF]);
    bus.start();
    bus.stop();
    assert!(!bus.chip.writing());
    // A STOP inside the next byte.
    bus.write(0x010, &[0xFF]);
    for _ in 0..3 {
        bus.clock(false);
    }
    bus.stop();
    assert!(!bus.chip.writing());
    // An address alone writes nothing.
    bus.write(0x010, &[]);
    bus.stop();
    assert!(!bus.chip.writing());
}

#[test]
fn other_control_bytes_are_not_answered() {
    let mut bus = Bus::new();
    for control in 0..=0xFF {
        bus.start();
        assert_eq!(bus.send(control), control & 0xF8 == 0xA0, "{control:#04X}");
        // Leave a read before the STOP.
        if control & 0xF9 == 0xA1 {
            bus.receive(false);
        }
        bus.stop();
    }
}
