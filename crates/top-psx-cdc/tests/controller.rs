// SPDX-License-Identifier: MPL-2.0
//! The commands of a console without a disc, seen through the four
//! addresses.

use top_psx_cdc::{Area, Cdc, Controller, Identity, SECTOR_MEMORY_LEN, SectorMemory};
use top_state::MemId;

const IDENTITY: Identity = Identity {
    version: [0x97, 0x01, 0x10, 0xc2],
    area: Area::Europe,
};

struct Bench {
    host: Cdc,
    controller: Controller,
    memory: SectorMemory,
}

fn memory() -> SectorMemory {
    let id = MemId {
        path: [4, 0, 0, 0],
        key: 1,
    };
    let memory = SectorMemory::new(id);
    assert_eq!(memory.block().bytes().len(), SECTOR_MEMORY_LEN);
    memory
}

impl Bench {
    fn new() -> Self {
        Self {
            host: Cdc::new(),
            controller: Controller::new(IDENTITY, false),
            memory: memory(),
        }
    }

    fn step(&mut self, clocks: u32) {
        self.controller
            .step(clocks, &mut self.host, &mut self.memory, None);
    }

    fn read(&mut self, port: u8) -> u8 {
        self.host.read(port, &self.memory)
    }

    fn write(&mut self, bank: u8, port: u8, value: u8) {
        self.host.write(0, bank);
        self.host.write(port, value);
        self.step(0);
    }

    fn send(&mut self, number: u8, parameters: &[u8]) {
        for &value in parameters {
            self.write(0, 2, value);
        }
        self.write(0, 1, number);
    }

    /// Runs to the next response and acknowledges it. Returns the clocks
    /// that passed, the response type and its bytes.
    fn answer(&mut self) -> Option<(u32, u8, Vec<u8>)> {
        let mut clocks = 0;
        while !self.host.pending() {
            let wait = self.controller.wait(&self.host)?;
            self.step(wait);
            clocks += wait;
        }
        self.host.write(0, 1);
        let kind = self.read(3) & 7;
        let mut bytes = Vec::new();
        while self.host.status() & 0x20 != 0 {
            bytes.push(self.read(1));
        }
        self.write(1, 3, 0x07);
        Some((clocks, kind, bytes))
    }

    fn ask(&mut self, number: u8, parameters: &[u8]) -> (u8, Vec<u8>) {
        self.send(number, parameters);
        let (_, kind, bytes) = self.answer().expect("a response");
        (kind, bytes)
    }
}

/// Note 8.
#[test]
fn a_command_keeps_the_interface_busy_until_its_response() {
    let mut bench = Bench::new();
    bench.send(0x01, &[]);
    assert_eq!(bench.host.status() & 0x80, 0x80);
    assert_eq!(bench.answer(), Some((0x5cf4, 3, vec![0])));
    assert_eq!(bench.host.status() & 0x80, 0);
    assert_eq!(bench.answer(), None);
}

/// Note 10.
#[test]
fn bad_commands_are_refused() {
    let mut bench = Bench::new();
    assert_eq!(bench.ask(0x00, &[]), (5, vec![0x01, 0x40]));
    assert_eq!(bench.ask(0x17, &[]), (5, vec![0x01, 0x40]));
    assert_eq!(bench.ask(0x02, &[1]), (5, vec![0x01, 0x20]));
    assert_eq!(bench.ask(0x02, &[0, 0x60, 0]), (5, vec![0x01, 0x10]));
    assert_eq!(bench.ask(0x02, &[0, 0x0a, 0]), (5, vec![0x01, 0x10]));
    assert_eq!(bench.ask(0x02, &[0x99, 0x59, 0x74]), (3, vec![0]));
}

#[test]
fn settings_read_back_and_initialisation_resets_the_mode() {
    let mut bench = Bench::new();
    assert_eq!(bench.ask(0x0e, &[0xc8]), (3, vec![0]));
    assert_eq!(bench.ask(0x0d, &[4, 9]), (3, vec![0]));
    assert_eq!(bench.ask(0x0f, &[]), (3, vec![0, 0xc8, 0, 4, 9]));
    bench.ask(0x0b, &[]);
    assert!(bench.controller.muted());

    bench.send(0x0a, &[]);
    assert_eq!(bench.answer(), Some((0x1_3cce, 3, vec![0])));
    assert_eq!(bench.answer(), Some((70_000, 2, vec![0])));
    assert!(!bench.controller.muted());
    assert_eq!(bench.ask(0x0f, &[]), (3, vec![0, 0x20, 0, 4, 9]));
}

/// Note 13.
#[test]
fn an_empty_drive_has_no_identity_and_cannot_read() {
    let mut bench = Bench::new();
    bench.send(0x1a, &[]);
    assert_eq!(bench.answer(), Some((0x5cf4, 3, vec![0])));
    let missing = vec![0x08, 0x40, 0, 0, 0, 0, 0, 0];
    assert_eq!(bench.answer(), Some((0x4a00, 5, missing)));
    for number in [
        0x03, 0x04, 0x05, 0x06, 0x07, 0x08, 0x09, 0x10, 0x11, 0x13, 0x15, 0x16, 0x1b,
    ] {
        assert_eq!(bench.ask(number, &[]), (5, vec![0x01, 0x80]), "{number:#x}");
        assert_eq!(bench.answer(), None);
    }
}

/// Note 14.
#[test]
fn the_lid_reports_itself_and_stays_in_the_status() {
    let mut bench = Bench::new();
    bench.controller.set_lid(true, false);
    bench.step(0);
    assert_eq!(bench.answer(), Some((0, 5, vec![0x11, 0x08])));
    assert_eq!(bench.ask(0x1a, &[]), (5, vec![0x11, 0x80]));
    assert_eq!(bench.ask(0x01, &[]), (3, vec![0x10]));
    assert_eq!(bench.ask(0x01, &[]), (3, vec![0x10]));

    bench.controller.set_lid(false, false);
    assert_eq!(bench.ask(0x0c, &[]), (3, vec![0x10]));
    assert_eq!(bench.ask(0x01, &[]), (3, vec![0x10]));
    assert_eq!(bench.ask(0x01, &[]), (3, vec![0]));
}

/// Notes 11 and 12.
#[test]
fn a_command_between_two_responses() {
    let mut bench = Bench::new();
    bench.ask(0x1a, &[]);
    assert_eq!(bench.ask(0x01, &[]), (3, vec![0]));
    assert_eq!(bench.answer(), None, "the second response is gone");

    bench.ask(0x0a, &[]);
    bench.send(0x0a, &[]);
    // The first command's response falls due while the second is in work.
    let only = bench.answer();
    assert_eq!(only, Some((0x1_3cce, 2, vec![0])), "one response in all");
    assert_eq!(bench.host.status() & 0x80, 0);
    assert_eq!(bench.answer(), None);
}

/// Notes 2 and 9: the second response waits for the acknowledge of the first.
#[test]
fn a_second_response_waits_for_the_program() {
    let mut bench = Bench::new();
    bench.send(0x0a, &[]);
    bench.step(0x1_3cce);
    assert!(bench.host.pending());
    bench.step(70_000);
    bench.step(1_000);
    bench.host.write(0, 1);
    assert_eq!(bench.read(3) & 7, 3);
    bench.write(1, 3, 0x07);
    assert_eq!(bench.controller.wait(&bench.host), Some(2_000));
    bench.step(1_999);
    assert!(!bench.host.pending());
    bench.step(1);
    assert_eq!(bench.read(3) & 7, 2);
}

/// Note 15.
#[test]
fn the_test_command_names_the_controller() {
    let mut bench = Bench::new();
    assert_eq!(bench.ask(0x19, &[0x20]), (3, vec![0x97, 0x01, 0x10, 0xc2]));
    assert_eq!(bench.ask(0x19, &[0x22]), (3, b"for Europe".to_vec()));
    assert_eq!(bench.ask(0x19, &[0x21]), (3, vec![1]));
    assert_eq!(bench.ask(0x19, &[0x7f]), (5, vec![0x01, 0x10]));
    assert_eq!(bench.ask(0x19, &[0x23]), (3, b"CXD2545Q".to_vec()));
    assert_eq!(bench.ask(0x19, &[0x25]), (3, b"CXD1815Q".to_vec()));
    assert_eq!(bench.ask(0x19, &[0x11]), (3, vec![0]));
    assert_eq!(bench.ask(0x19, &[0x50]), (5, vec![0x01, 0x20]));
    assert_eq!(bench.ask(0x19, &[0x50, 0x20]), (3, vec![0]));
    let first = Identity {
        version: [0x94, 0x09, 0x19, 0xc0],
        area: Area::Unnamed,
    };
    bench.controller = Controller::new(first, false);
    assert_eq!(bench.ask(0x19, &[0x22]), (5, vec![0x01, 0x10]));
    assert_eq!(bench.ask(0x19, &[0x24]), (5, vec![0x01, 0x10]));
}

#[test]
fn a_restored_controller_goes_on_with_its_command() {
    let mut bench = Bench::new();
    bench.send(0x1a, &[]);
    bench.step(1_000);
    let (state, drive) = bench.controller.state();
    let (state, drive) = (*state, *drive);
    let mut copy = Bench {
        host: bench.host.clone(),
        controller: Controller::new(IDENTITY, false),
        memory: memory(),
    };
    copy.controller.restore(&state, &drive).unwrap();
    for _ in 0..3 {
        assert_eq!(copy.answer(), bench.answer());
    }
}
