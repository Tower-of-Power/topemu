// SPDX-License-Identifier: MPL-2.0
//! The controller with a target that follows a script.

use alloc::{vec, vec::Vec};

use top_scsi::bus::ScsiTarget;

use super::*;
use crate::sequence::{ARBITRATION, BYTE, SELECTION, TIME_OUT_UNIT};

const ID: u8 = 3;

#[expect(clippy::struct_excessive_bools, reason = "independent signals")]
/// Phases in order, each with the bytes it sends or as many as it takes.
struct Target {
    script: Vec<(ScsiPhase, Vec<u8>)>,
    /// Entry of the script, and byte in it.
    at: (usize, usize),
    on: bool,
    selecting: bool,
    req: bool,
    acknowledged: bool,
    /// The target does not ask for a byte until this is false.
    slow: bool,
    /// Bytes from the host, with the level of ATN.
    taken: Vec<(ScsiPhase, u8, bool)>,
}

impl Target {
    fn new(script: Vec<(ScsiPhase, Vec<u8>)>) -> Self {
        Self {
            script,
            at: (0, 0),
            on: false,
            selecting: false,
            req: false,
            acknowledged: false,
            slow: false,
            taken: Vec::new(),
        }
    }

    fn input(phase: ScsiPhase) -> bool {
        phase.code() & 1 != 0
    }
}

impl ScsiBus for Target {
    fn target(&self) -> ScsiTarget {
        if !self.on {
            return ScsiTarget::default();
        }
        let (phase, bytes) = &self.script[self.at.0];
        ScsiTarget {
            phase: *phase,
            req: self.req,
            data: Self::input(*phase).then(|| bytes[self.at.1]),
        }
    }

    fn drive(&mut self, host: ScsiInitiator) {
        if host.rst {
            self.on = false;
            return;
        }
        if !self.on {
            if host.sel && host.data.is_some_and(|data| data & 1 << ID != 0) {
                (self.on, self.selecting) = (true, true);
            }
            return;
        }
        if host.sel {
            return;
        }
        self.selecting = false;
        if host.ack {
            if self.req {
                (self.req, self.acknowledged) = (false, true);
                let phase = self.script[self.at.0].0;
                if !Self::input(phase) {
                    self.taken.push((phase, host.data.unwrap(), host.atn));
                }
            }
            return;
        }
        if self.acknowledged {
            self.acknowledged = false;
            self.at.1 += 1;
            if self.at.1 == self.script[self.at.0].1.len() {
                self.at = (self.at.0 + 1, 0);
                self.on = self.at.0 < self.script.len();
            }
        }
        self.req = self.on && !self.slow;
    }
}

/// The controller with its bus, and a program that uses both.
struct Host {
    mesh: Mesh,
    target: Target,
}

impl Host {
    fn new(script: Vec<(ScsiPhase, Vec<u8>)>) -> Self {
        let mut mesh = Mesh::new(DISCRETE_ID);
        mesh.mask = interrupt::ALL;
        Self {
            mesh,
            target: Target::new(script),
        }
    }

    fn read(&mut self, register: Register) -> u8 {
        self.mesh.read(register, &mut self.target)
    }

    fn write(&mut self, register: Register, value: u8) {
        self.mesh.write(register, value, &mut self.target);
        assert!(self.mesh.is_valid());
    }

    fn run(&mut self, clocks: u32) {
        self.mesh.run(clocks, &mut self.target);
        assert!(self.mesh.is_valid());
    }

    /// Takes back every interrupt and gives a command.
    fn command(&mut self, sequence: u8) {
        self.write(Register::Interrupt, interrupt::ALL);
        self.write(Register::Sequence, sequence);
    }

    fn count(&mut self, count: u16) {
        let [low, high] = count.to_le_bytes();
        self.write(Register::CountLow, low);
        self.write(Register::CountHigh, high);
    }

    /// Wins the bus and selects the target.
    fn select(&mut self, atn: u8) {
        self.command(1);
        self.run(ARBITRATION);
        assert_eq!(self.mesh.pending(), interrupt::DONE);
        assert_eq!(self.read(Register::BusStatus1), BSY);
        self.write(Register::Destination, ID);
        self.command(2 | atn);
        assert_eq!(self.read(Register::BusStatus1), BSY | SEL);
        self.run(SELECTION);
        assert_eq!(self.mesh.pending(), interrupt::DONE);
        assert_eq!(self.read(Register::BusStatus1), BSY);
    }
}

#[test]
fn a_command_from_arbitration_to_bus_free() {
    let data: Vec<u8> = (0..40).collect();
    let mut host = Host::new(vec![
        (ScsiPhase::MessageOut, vec![0]),
        (ScsiPhase::Command, vec![0; 6]),
        (ScsiPhase::DataIn, data.clone()),
        (ScsiPhase::Status, vec![0]),
        (ScsiPhase::MessageIn, vec![0]),
    ]);
    host.select(0x20);
    assert_eq!(host.read(Register::BusStatus0), REQ | ATN | 6);

    // The last byte of a message goes out without ATN.
    host.count(1);
    host.command(0x27);
    host.run(100);
    assert_eq!(host.mesh.pending(), 0);
    host.command(0x07);
    host.write(Register::Fifo, 0x80);
    host.run(BYTE);
    assert_eq!(host.mesh.pending(), interrupt::DONE);
    assert_eq!(host.read(Register::BusStatus0), ACK | 6);

    let block = [0x08, 0, 0, 0, 1, 0];
    host.count(6);
    host.command(3);
    assert_eq!(host.read(Register::BusStatus0), REQ | 2);
    for byte in block {
        host.write(Register::Fifo, byte);
    }
    assert_eq!(host.read(Register::FifoCount), 6);
    host.run(6 * BYTE - 1);
    assert_eq!(host.mesh.pending(), 0);
    host.run(1);
    assert_eq!(host.mesh.pending(), interrupt::DONE);
    let taken: Vec<_> = host.target.taken.iter().map(|byte| byte.1).collect();
    assert_eq!(taken[..], [&[0x80][..], &block].concat());
    assert!(host.target.taken.iter().all(|byte| !byte.2));

    // DMA empties the FIFO, which is full after 16 bytes.
    host.count(40);
    host.command(0x86);
    host.run(100 * BYTE);
    assert_eq!(host.read(Register::FifoCount), 16);
    assert_eq!(host.read(Register::CountLow), 24);
    let mut got = Vec::new();
    while let Some(byte) = host.mesh.dma_read(&mut host.target) {
        got.push(byte);
        assert_eq!(host.mesh.pending() != 0, got.len() == 40);
        host.run(BYTE);
    }
    assert_eq!(got, data);
    assert_eq!(host.mesh.pending(), interrupt::DONE);

    for (sequence, expected) in [(4, 0), (8, 0)] {
        host.count(1);
        host.command(sequence);
        host.run(BYTE);
        assert_eq!(host.mesh.pending(), interrupt::DONE);
        assert_eq!(host.read(Register::FifoCount), 1);
        assert_eq!(host.read(Register::Fifo), expected);
    }
    // The target goes when the bus free command drops ACK.
    assert!(host.target.on);
    host.command(9);
    assert_eq!(host.mesh.pending(), interrupt::DONE);
    assert_eq!(host.read(Register::BusStatus1), 0);
}

#[test]
fn a_selection_without_an_answer_times_out() {
    let mut host = Host::new(Vec::new());
    host.write(Register::Destination, ID + 1);
    host.write(Register::TimeOut, 2);
    host.command(0x22);
    host.run(2 * TIME_OUT_UNIT - 1);
    assert!(!host.mesh.interrupt());
    host.run(1);
    assert!(host.mesh.interrupt());
    assert_eq!(host.read(Register::Exception), exception::TIME_OUT);
    assert_eq!(host.read(Register::Interrupt), 3);
    assert_eq!(host.read(Register::BusStatus1), 0);
    assert_eq!(host.read(Register::BusStatus0), 0);
}

#[test]
fn another_phase_ends_a_transfer() {
    let mut host = Host::new(vec![
        (ScsiPhase::DataIn, vec![1, 2, 3]),
        (ScsiPhase::Status, vec![2]),
    ]);
    host.select(0);
    host.count(10);
    host.command(0x86);
    host.run(100);
    assert_eq!(host.mesh.pending(), interrupt::DONE | interrupt::EXCEPTION);
    assert_eq!(host.read(Register::Exception), exception::PHASE);
    assert_eq!(host.read(Register::CountLow), 7);
    assert_eq!(host.read(Register::BusStatus0), REQ | 3);
    // DMA still gets the bytes, and the program does not.
    assert_eq!(host.read(Register::Fifo), 0);
    for byte in 1..4 {
        assert_eq!(host.mesh.dma_read(&mut host.target), Some(byte));
    }
    assert_eq!(host.mesh.dma_request(), None);
    // No command starts before the exception is taken back.
    host.write(Register::Sequence, 4);
    assert_eq!(host.read(Register::Error), error::SEQUENCE);
    assert_eq!(host.read(Register::Sequence), 0x86);
    host.count(1);
    host.command(4);
    host.run(BYTE);
    assert_eq!(host.mesh.pending(), interrupt::DONE);
    assert_eq!(host.read(Register::Fifo), 2);
}

#[test]
fn a_target_that_leaves_is_an_error() {
    let mut host = Host::new(vec![(ScsiPhase::Status, vec![0])]);
    host.select(0);
    host.count(1);
    host.command(4);
    host.run(BYTE);
    // Dropping ACK for the next phase lets the target go.
    host.command(8);
    assert_eq!(host.read(Register::Error), error::DISCONNECTED);
    assert_eq!(host.mesh.pending(), interrupt::DONE | interrupt::ERROR);
    host.write(Register::Error, error::DISCONNECTED);
    assert_eq!(host.mesh.pending(), interrupt::DONE);
}

#[test]
fn bus_free_reports_a_target_that_stays() {
    let mut host = Host::new(vec![(ScsiPhase::Status, vec![0])]);
    host.select(0);
    host.command(9);
    assert_eq!(host.read(Register::Exception), exception::PHASE);
}

#[test]
fn an_output_with_dma() {
    let mut host = Host::new(vec![(ScsiPhase::DataOut, vec![0; 30])]);
    host.target.slow = true;
    host.select(0);
    host.count(30);
    host.command(0x85);
    let mut next = 0;
    while host.mesh.dma_request() == Some(Direction::ToController) {
        assert!(host.mesh.dma_write(next, &mut host.target));
        next += 1;
    }
    assert!(!host.mesh.dma_write(0, &mut host.target));
    // What is left is in the count and in the FIFO.
    assert_eq!((next, host.read(Register::CountLow)), (16, 14));
    assert_eq!(host.read(Register::FifoCount), 16);
    host.run(1_000);
    assert_eq!(host.target.taken.len(), 0);
    // The target asks, and the owner tells the controller.
    (host.target.slow, host.target.req) = (false, true);
    host.run(0);
    while next < 30 {
        host.run(BYTE);
        assert!(host.mesh.dma_write(next, &mut host.target));
        next += 1;
    }
    assert_eq!(host.mesh.pending(), 0);
    host.run(16 * BYTE);
    assert_eq!(host.mesh.pending(), interrupt::DONE);
    let taken = host.target.taken.iter().map(|byte| byte.1);
    assert!(taken.eq(0..30));
}

#[test]
fn a_count_of_zero_is_the_longest() {
    let mut host = Host::new(vec![(ScsiPhase::DataIn, vec![7; 20])]);
    host.select(0);
    host.command(6);
    assert_eq!(host.mesh.count, 0x1_0000);
    assert_eq!(host.read(Register::CountHigh), 0);
    host.run(BYTE);
    assert_eq!(host.read(Register::CountHigh), 0xFF);
    assert_eq!(host.read(Register::CountLow), 0xFF);
}

#[test]
fn a_program_that_clears_the_count_ends_an_input() {
    for (sequence, wait) in [(6, 0), (6, BYTE - 1), (0x86, 0)] {
        let mut host = Host::new(vec![(ScsiPhase::DataIn, vec![7; 20])]);
        host.select(0);
        host.count(5);
        host.command(sequence);
        host.run(2 * BYTE + wait);
        host.count(0);
        host.run(BYTE);
        assert_eq!((host.mesh.count, host.mesh.held), (0, 2));
        if sequence & 0x80 != 0 {
            assert_eq!(host.mesh.pending(), 0);
            while host.mesh.dma_read(&mut host.target).is_some() {}
        }
        assert_eq!(host.mesh.pending(), interrupt::DONE);
    }
}

#[test]
fn a_target_that_changes_its_mind_gets_no_byte() {
    let mut host = Host::new(vec![
        (ScsiPhase::DataIn, vec![7]),
        (ScsiPhase::Status, vec![2]),
    ]);
    host.select(0);
    host.count(1);
    host.command(6);
    host.run(BYTE - 1);
    host.target.at = (1, 0);
    host.run(1);
    assert_eq!((host.mesh.exception, host.mesh.held), (exception::PHASE, 0));
}

#[test]
fn some_commands_report_nothing() {
    let mut host = Host::new(Vec::new());
    host.write(Register::Fifo, 1);
    for sequence in [0, 10, 11, 12, 13] {
        host.command(sequence);
        host.run(1_000);
        assert_eq!((host.mesh.pending(), host.mesh.held), (0, 1));
    }
    host.command(15);
    assert_eq!((host.mesh.pending(), host.mesh.held), (0, 0));
    // Target mode does not exist.
    host.command(0x41);
    assert_eq!(host.read(Register::Error), error::SEQUENCE);
    host.write(Register::Source, 6);
    host.write(Register::Sequence, 14);
    assert_eq!(host.mesh.pending(), interrupt::DONE);
    assert!(!host.mesh.interrupt());
    assert_eq!(host.read(Register::Source), 6);
    assert_eq!(host.read(Register::ChipId), 0xE2);
}

#[test]
fn the_program_can_drive_lines() {
    let script = vec![(ScsiPhase::Status, vec![0; 2])];
    let mut host = Host::new(script);
    host.select(0);
    host.write(Register::BusStatus0, ATN);
    host.count(1);
    host.command(0x24);
    assert_eq!(host.read(Register::BusStatus0), REQ | ATN | 3);
    // The command keeps ATN.
    host.write(Register::BusStatus0, 0);
    assert_eq!(host.read(Register::BusStatus0), REQ | ATN | 3);
    host.write(Register::BusStatus1, RST);
    assert_eq!(host.read(Register::BusStatus1), RST);
    assert!(!host.target.on);
    host.run(1_000);
    assert_eq!(host.mesh.pending(), 0);
    host.write(Register::BusStatus1, 0);
    assert_eq!(host.read(Register::BusStatus1), 0);
}

#[test]
fn stopping_at_every_clock_changes_nothing() {
    let run = |step: u32| {
        let mut host = Host::new(vec![(ScsiPhase::DataIn, vec![9; 20])]);
        host.select(0);
        host.count(12);
        host.command(6);
        for _ in 0..115 / step {
            host.run(step);
        }
        host.mesh
    };
    let whole = run(115);
    assert_eq!((whole.held, whole.timer), (11, BYTE - 5));
    assert_eq!(run(1), whole);
    assert_eq!(run(5), whole);
}

#[test]
fn a_state_that_cannot_be_is_refused() {
    let mut host = Host::new(vec![(ScsiPhase::DataIn, vec![9; 20])]);
    host.select(0);
    host.command(6);
    let good = host.mesh;
    assert!(good.is_valid() && good.step == Step::Byte);
    let bad = |change: fn(&mut Mesh)| {
        let mut mesh = good;
        change(&mut mesh);
        !mesh.is_valid()
    };
    assert!(bad(|mesh| mesh.held = 17));
    assert!(bad(|mesh| mesh.count = 0x1_0001));
    assert!(bad(|mesh| mesh.sequence = 1));
    assert!(bad(|mesh| mesh.timer = 0));
    assert!(bad(|mesh| mesh.timer = BYTE + 1));
    assert!(bad(|mesh| {
        mesh.stop();
        mesh.exception = 0x04;
    }));
    assert!(bad(|mesh| mesh.step = Step::Transfer));
    assert!(bad(|mesh| mesh.step = Step::Drain));
    assert!(bad(|mesh| mesh.done = true));
    assert!(bad(|mesh| mesh.source = 8));
    assert!(bad(|mesh| mesh.manual[0] = REQ));
}
