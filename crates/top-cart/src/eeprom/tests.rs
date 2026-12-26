// SPDX-License-Identifier: MPL-2.0
//! Synthetic I²C host using only the public two-line interface.

use top_state::{MemBlock, MemClass, MemId};

use crate::{Eeprom24c, Part};

struct Bus {
    chip: Eeprom24c,
    memory: MemBlock,
    at: u64,
}

impl Bus {
    fn new(part: Part, straps: u8, page_ticks: u32) -> Self {
        let id = MemId {
            path: [0; 4],
            key: 1,
        };
        let len = usize::from(part.capacity());
        let mut memory = MemBlock::new(id, MemClass::Durable, len);
        assert!(memory.fill(0, len, 0xff));
        Self {
            chip: Eeprom24c::new(part, straps, page_ticks).unwrap(),
            memory,
            at: 0,
        }
    }

    fn drive(&mut self, clock: bool, data: bool) -> bool {
        self.at += 1;
        self.chip.drive(clock, data, self.at, &mut self.memory)
    }

    fn start(&mut self) {
        self.drive(false, true);
        assert!(self.drive(true, true));
        assert!(!self.drive(true, false));
    }

    fn stop(&mut self) {
        self.drive(false, false);
        self.drive(true, false);
        assert!(self.drive(true, true));
    }

    fn send(&mut self, byte: u8) -> bool {
        for bit in (0..8).rev() {
            let high = byte & (1 << bit) != 0;
            self.drive(false, high);
            self.drive(true, high);
        }
        self.drive(false, true);
        let ack = !self.drive(true, true);
        self.drive(false, true);
        ack
    }

    fn read(&mut self, ack: bool) -> u8 {
        let mut byte = 0;
        for _ in 0..8 {
            byte = (byte << 1) | u8::from(self.drive(true, true));
            self.drive(false, true);
        }
        self.drive(false, !ack);
        self.drive(true, !ack);
        self.drive(false, true);
        byte
    }
}

#[test]
fn two_line_eeprom_checks_straps_and_part_address_bits() {
    assert!(Eeprom24c::new(Part::At24c02, 8, 1).is_none());
    assert!(Eeprom24c::new(Part::At24c02, 0, 0).is_none());
    for (part, selected) in [
        (Part::At24c02, false),
        (Part::At24c08, true),
        (Part::At24c16, true),
    ] {
        let mut bus = Bus::new(part, 4, 100);
        assert!(bus.chip.sda());
        bus.start();
        assert_eq!(bus.send(0xae), selected);
        bus.stop();
        bus.start();
        assert_eq!(bus.send(0xa6), part == Part::At24c16);
        bus.stop();
        assert_eq!(bus.chip.deadline(), None);
    }
}

#[test]
fn two_line_eeprom_programs_on_deadline_and_reads_across_array_end() {
    let mut bus = Bus::new(Part::At24c08, 4, 100);
    assert!(bus.memory.set(0, 0x9a));
    bus.start();
    for byte in [0xae, 0xff, 0x69, 0x5a] {
        assert!(bus.send(byte));
    }
    assert_eq!(bus.chip.deadline(), None);
    bus.stop();
    let due = bus.at + 100;
    assert_eq!(bus.chip.deadline(), Some(due));
    bus.start();
    assert!(!bus.send(0xae));
    bus.stop();
    bus.at = due - 1;
    bus.chip.advance(bus.at, &mut bus.memory);
    assert_eq!(bus.memory.get(0x3ff), Some(0xff));
    assert!(bus.drive(true, true));
    assert_eq!(bus.chip.deadline(), None);
    assert_eq!(bus.memory.get(0x3ff), Some(0x69));
    assert_eq!(bus.memory.get(0x3f0), Some(0x5a)); // Page wrap on write.

    bus.start();
    assert!(bus.send(0xae));
    assert!(bus.send(0xff));
    bus.start();
    assert!(bus.send(0xaf));
    assert_eq!(bus.read(true), 0x69);
    assert_eq!(bus.read(false), 0x9a); // Array wrap on sequential read.
    assert!(bus.chip.sda());
    bus.stop();
    assert_eq!(bus.chip.deadline(), None);
}

#[test]
fn two_line_eeprom_restores_a_24c256_page_and_refuses_a_smaller_part() {
    let mut bus = Bus::new(Part::C24c256, 0, 37);
    bus.start();
    for byte in [0xa0, 0x7f, 0xff, 0x3c, 0x56] {
        assert!(bus.send(byte));
    }
    bus.stop();
    let state = bus.chip.snapshot();
    let due = bus.at + 37;
    assert_eq!(state.deadline(), Some(due));
    assert_eq!(state.pins(), (true, true));

    let mut small = Eeprom24c::new(Part::At24c08, 0, 37).unwrap();
    let cold = small;
    assert!(small.restore(state).is_err());
    assert_eq!(small, cold);

    let mut resumed = Eeprom24c::new(Part::C24c256, 0, 37).unwrap();
    resumed.restore(state).unwrap();
    resumed.advance(due - 1, &mut bus.memory);
    assert_eq!(bus.memory.get(0x7fff), Some(0xff));
    resumed.advance(due, &mut bus.memory);
    assert_eq!(bus.memory.get(0x7fff), Some(0x3c));
    assert_eq!(bus.memory.get(0x7fc0), Some(0x56));
    assert_eq!(resumed.deadline(), None);
}

#[test]
fn two_line_eeprom_copy_resumes_each_cached_page_without_bus_activity() {
    let mut bus = Bus::new(Part::C24c65, 0, 17);
    bus.start();
    for byte in [0xa0, 0x1f, 0xff, 0x12, 0x34] {
        assert!(bus.send(byte));
    }
    bus.stop();
    let mut resumed = bus.chip;
    resumed.advance(bus.at + 17, &mut bus.memory);
    assert_eq!(bus.memory.get(0x1fff), Some(0x12));
    assert_eq!(bus.memory.get(0), Some(0xff));
    assert_eq!(resumed.deadline(), Some(bus.at + 34));
    resumed.advance(bus.at + 34, &mut bus.memory);
    assert_eq!(bus.memory.get(0), Some(0x34));
    assert_eq!(resumed.deadline(), None);
}
