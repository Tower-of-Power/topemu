// SPDX-License-Identifier: MPL-2.0
//! Tests of the Copper sequencer: short lists, and the slot of each
//! register write. The expected slots are counted by hand from quirks 6
//! to 9 of the module header.

extern crate std;

use std::vec::Vec;

use super::*;
use crate::beam::Slot;
use crate::counter::{Counter, PAL, Totals};
use crate::slot::{Allocator, BPLEN, COPEN, DMAEN, Fetch, Owner, Requests, copper_turn};

const LIST_1: u16 = 0x1000;
const LIST_2: u16 = 0x2000;
const COPPER_ON: u16 = DMAEN | COPEN;
const MARK: u16 = 0x0180;
const NEXT: u16 = 0x0182;

/// Line, slot, register and value of a write.
type Write = (u16, u8, u16, u16);

struct Bench {
    counter: Counter,
    totals: Totals,
    allocator: Allocator,
    copper: CopperState,
    memory: Vec<(u32, u16)>,
    dmacon: u16,
    /// Slots of each line that the bit planes take.
    planes: core::ops::Range<u8>,
    /// Slot of line 0 at which the Blitter finishes.
    blitter_until: u8,
    owners: Vec<(u16, u8, Owner)>,
}

impl Bench {
    /// Just before the beam returns to line 0, with a list at `COP1LC`.
    fn new(beamcon0: u16, list: &[u16]) -> Self {
        let totals = Totals::fixed(beamcon0);
        let mut bench = Self {
            counter: Counter {
                clock: 0,
                line: totals.last_line,
                long_field: false,
                long_line: false,
            },
            totals,
            allocator: Allocator::default(),
            copper: CopperState::cold(),
            memory: Vec::new(),
            dmacon: COPPER_ON,
            planes: 0..0,
            blitter_until: 0,
            owners: Vec::new(),
        };
        assert!(bench.copper.write(Reg::COP1LCL, LIST_1));
        assert!(bench.copper.write(Reg::COP2LCL, LIST_2));
        bench.store(LIST_1, list);
        bench
    }

    fn store(&mut self, address: u16, words: &[u16]) {
        for (address, word) in (u32::from(address)..).step_by(2).zip(words) {
            self.memory.push((address, *word));
        }
    }

    /// Memory without a list holds the end of one.
    fn read(&self, address: u32) -> u16 {
        let word = self.memory.iter().find(|(at, _)| *at == address);
        word.map_or(0xFFFE | u16::from(address & 2 == 0), |(_, word)| *word)
    }

    /// One colour clock.
    fn step(&mut self) -> (Slot, u16, Option<Write>) {
        let edge = self.counter.step(self.totals, false);
        if edge.field {
            self.copper.start_field();
        }
        self.copper.tick();
        let slot = Slot::decided(&self.counter, self.totals);
        let [_, line_low] = self.counter.line.to_be_bytes();
        // The last slot of a line is decided after the number has changed.
        let line = if edge.field {
            self.totals.last_line
        } else {
            self.counter.line - u16::from(edge.vertical)
        };
        let requests = Requests {
            copper: self.copper.wants_bus(),
            fetch: if self.planes.contains(&slot.clock) {
                Fetch::Plane(0)
            } else {
                Fetch::Idle
            },
            ..Requests::default()
        };
        let turn = copper_turn(slot, self.dmacon, requests);
        let owner = self.allocator.grant(slot, self.dmacon, requests);
        let busy = line == 0 && slot.clock < self.blitter_until;
        let beam = Compare::beam(line_low, self.counter.clock);
        let address = self.copper.advance(turn, beam, busy);
        assert_eq!(address.is_some(), owner == Owner::Copper);
        self.owners.push((line, slot.clock, owner));
        let write = address
            .and_then(|address| self.copper.load(self.read(address), Revision::Aga))
            .map(|(reg, value)| {
                self.copper.write(reg, value);
                (line, slot.clock, reg.offset(), value)
            });
        (slot, line, write)
    }

    /// Runs to the end of line `last` and returns the writes.
    fn run(&mut self, last: u16) -> Vec<Write> {
        let mut writes = Vec::new();
        loop {
            let (slot, line, write) = self.step();
            writes.extend(write);
            if line == last && slot.clock == slot.last() {
                return writes;
            }
        }
    }

    /// Runs to the end of slot `clock` of line 0.
    fn run_to(&mut self, clock: u8) {
        while !matches!(self.step(), (slot, 0, _) if slot.clock == clock) {}
    }

    fn copper_slots(&self, line: u16) -> Vec<u8> {
        self.owners
            .iter()
            .filter(|entry| entry.0 == line && entry.2 == Owner::Copper)
            .map(|entry| entry.1)
            .collect()
    }
}

#[test]
fn a_field_starts_the_first_list_and_a_move_takes_two_slots() {
    let mut bench = Bench::new(PAL, &[MARK, 0x0111, NEXT, 0x0222, 0xFFFF, 0xFFFE]);
    assert_eq!(
        bench.run(0),
        [(0, 0x04, MARK, 0x0111), (0, 0x08, NEXT, 0x0222)]
    );
    // The dummy access, two moves and the wait that ends the list.
    assert_eq!(bench.copper_slots(0), [0, 2, 4, 6, 8, 0xA, 0xC]);
}

#[test]
fn a_wait_resumes_at_the_position() {
    let mut bench = Bench::new(PAL, &[0x0A41, 0xFFFE, MARK, 1]);
    // Compared in slot $3E, where the counter shows $41.
    assert_eq!(bench.run(20), [(10, 0x42, MARK, 1)]);
    assert_eq!(bench.copper_slots(10), [0x40, 0x42, 0x44, 0x46]);
}

#[test]
fn a_reached_wait_takes_four_slots() {
    let mut bench = Bench::new(PAL, &[0x0001, 0xFFFE, MARK, 1]);
    assert_eq!(bench.run(0), [(0, 0x0C, MARK, 1)]);
}

#[test]
fn a_wait_for_a_line_sees_its_number_late() {
    // Counts 0 and 1 of the line still show the old number.
    let mut bench = Bench::new(PAL, &[0x0501, 0xFFFE, MARK, 1]);
    assert_eq!(bench.run(6), [(5, 0x04, MARK, 1)]);
}

#[test]
fn a_short_line_loses_a_slot_at_its_end_and_a_long_one_does_not() {
    let list = [0x0ADF, 0xFFFE, MARK, 1, NEXT, 2];
    let mut pal = Bench::new(PAL, &list);
    assert_eq!(
        pal.run(12),
        [(10, 0xE1, MARK, 1), (11, 0x02, NEXT, 2)],
        "$E0 is lost to the first move"
    );
    assert!(pal.owners.contains(&(10, 0xE0, Owner::CopperLost)));

    let mut ntsc = Bench::new(0, &list);
    // Line 0 is long, and so are the other even ones.
    ntsc.counter.long_line = true;
    assert_eq!(
        ntsc.run(12),
        [(10, 0xE0, MARK, 1), (11, 0x00, NEXT, 2)],
        "both words of the first move before $E2, where the second begins"
    );
    assert!(!ntsc.owners.contains(&(10, 0xE0, Owner::CopperLost)));
}

#[test]
fn a_skip_drops_the_write_of_the_next_move_only() {
    let mut not_reached = Bench::new(PAL, &[0xFF01, 0xFF01, MARK, 1, NEXT, 2]);
    assert_eq!(not_reached.run(0), [(0, 0x0C, MARK, 1), (0, 0x10, NEXT, 2)]);
    let mut reached = Bench::new(PAL, &[0x0001, 0xFF01, MARK, 1, NEXT, 2]);
    assert_eq!(reached.run(0), [(0, 0x10, NEXT, 2)]);
    // A skipped wait still waits.
    let mut wait = Bench::new(PAL, &[0x0001, 0xFF01, 0x0501, 0xFFFE, MARK, 1]);
    assert_eq!(wait.run(6), [(5, 0x04, MARK, 1)]);
}

#[test]
fn a_jump_costs_one_dropped_word_and_one_dummy_access() {
    let mut bench = Bench::new(PAL, &[0x008A, 0, MARK, 1]);
    bench.store(LIST_2, &[NEXT, 2]);
    assert_eq!(bench.run(0), [(0, 0x04, 0x008A, 0), (0, 0x0C, NEXT, 2)]);
    assert_eq!(bench.copper_slots(0), [0, 2, 4, 6, 8, 0xA, 0xC, 0xE, 0x10]);
}

#[test]
fn a_strobe_by_the_processor_restarts_a_waiting_list() {
    let mut bench = Bench::new(PAL, &[0xFFFF, 0xFFFE]);
    bench.store(LIST_2, &[NEXT, 2]);
    bench.run_to(0x41);
    bench.copper.write(Reg::COPJMP2, 0);
    assert_eq!(bench.run(0), [(0, 0x48, NEXT, 2)]);
    assert_eq!(bench.copper_slots(0)[3..5], [0x44, 0x46]);
}

#[test]
fn a_protected_move_stops_the_copper_until_the_next_field() {
    let list = [0x0058, 1, MARK, 1];
    let mut bench = Bench::new(PAL, &list);
    assert!(bench.run(310).is_empty());
    assert_eq!(bench.copper.phase(), Phase::Stopped);
    bench.copper.write(Reg::COPCON, CDANG);
    assert_eq!(bench.run(0), [(0, 0x04, 0x0058, 1), (0, 0x08, MARK, 1)]);
}

#[test]
fn the_copper_stands_still_while_a_fetch_has_the_bus() {
    let mut bench = Bench::new(PAL, &[0x0A41, 0xFFFE, MARK, 1]);
    bench.planes = 0x40..0x50;
    bench.dmacon |= BPLEN;
    assert_eq!(bench.run(11), [(10, 0x52, MARK, 1)]);
}

#[test]
fn a_wait_can_include_the_end_of_the_blitter() {
    let mut bench = Bench::new(PAL, &[0x0001, 0x7FFE, MARK, 1]);
    bench.blitter_until = 0x30;
    assert_eq!(bench.run(0), [(0, 0x34, MARK, 1)]);
}

#[test]
fn a_restart_waits_for_the_dma_and_reads_the_address_then() {
    let mut bench = Bench::new(PAL, &[MARK, 1]);
    bench.store(LIST_2, &[NEXT, 2]);
    bench.dmacon = DMAEN;
    bench.run_to(0x21);
    assert_eq!(bench.copper.phase(), Phase::Jump);
    bench.copper.write(Reg::COP1LCL, LIST_2);
    bench.dmacon = COPPER_ON;
    assert_eq!(bench.run(0), [(0, 0x26, NEXT, 2)]);
}

#[test]
fn location_registers_keep_the_bits_of_chip_ram() {
    let mut copper = CopperState::cold();
    copper.write(Reg::COP2LCH, 0xFFFF);
    copper.write(Reg::COP2LCL, 0x1235);
    assert_eq!(copper.location, [0, 0x1F_1234]);
    assert!(!copper.write(Reg::COLOR00, 0));
    for bits in 0..Phase::COUNT {
        assert_eq!(Phase::from_bits(bits).map(Phase::to_bits), Some(bits));
    }
    assert_eq!(Phase::from_bits(Phase::COUNT), None);
}
