// SPDX-License-Identifier: MPL-2.0
//! A host that follows the documented order of the handshake.

extern crate std;

use super::*;
use std::vec::Vec;

/// The host side: a shift register clocked from outside, and the wires.
#[derive(Default)]
#[expect(clippy::struct_excessive_bools, reason = "independent lines")]
struct Bench {
    register: u8,
    output: bool,
    clock: bool,
    bits: u8,
    flag: bool,
    treq: bool,
    /// What the desktop bus answers, and what it was asked.
    answer: Answer,
    commands: Vec<Vec<u8>>,
    wires: Vec<u8>,
    missing: bool,
}

const START: u8 = 0xF0;
const STOP: u8 = 0xF1;

impl Board for Bench {
    fn link(&mut self, pins: Pins) -> bool {
        self.treq = pins.treq;
        let mut level = pins.data;
        if self.output {
            if self.clock && !pins.clock {
                self.register = self.register.rotate_left(1);
            }
            level = self.register & 1 != 0;
        } else if !self.clock && pins.clock {
            self.register = self.register << 1 | u8::from(pins.data);
        }
        if !self.clock && pins.clock {
            self.bits += 1;
            if self.bits == 8 {
                self.bits = 0;
                self.flag = true;
            }
        }
        self.clock = pins.clock;
        level
    }

    fn desktop_bus(&mut self, command: u8, data: &[u8]) -> Answer {
        let mut bytes = Vec::from([command]);
        bytes.extend_from_slice(data);
        self.commands.push(bytes);
        self.answer
    }

    fn i2c_start(&mut self, address: u8) -> bool {
        self.wires.extend([START, address]);
        !self.missing
    }

    fn i2c_write(&mut self, data: u8) -> bool {
        self.wires.push(data);
        true
    }

    fn i2c_read(&mut self) -> u8 {
        self.wires.push(0);
        u8::try_from(self.wires.len()).unwrap_or(0)
    }

    fn i2c_stop(&mut self) {
        self.wires.push(STOP);
    }
}

struct Machine {
    cuda: Cuda,
    bench: Bench,
    clocks: u32,
}

impl Machine {
    fn new() -> Self {
        Self {
            cuda: Cuda::new(),
            bench: Bench {
                clock: true,
                treq: true,
                ..Bench::default()
            },
            clocks: 0,
        }
    }

    fn step(&mut self) {
        let clocks = self
            .cuda
            .clocks_to_event()
            .expect("Cuda waits for the host");
        self.cuda.run(clocks, &mut self.bench);
        self.clocks += clocks;
    }

    /// Runs to the interrupt and clears it.
    fn interrupt(&mut self) {
        for _ in 0..200 {
            if core::mem::take(&mut self.bench.flag) {
                return;
            }
            self.step();
        }
        panic!("no interrupt");
    }

    fn quiet(&self) {
        assert!(!self.bench.flag && self.bench.treq);
        assert_eq!(self.bench.bits, 0);
        assert_eq!(self.cuda.clocks_to_event(), None);
    }

    fn send(&mut self, packet: &[u8]) {
        let mut ack = true;
        self.bench.output = true;
        for (index, &byte) in packet.iter().enumerate() {
            self.bench.register = byte;
            if index > 0 {
                ack = !ack;
            }
            self.cuda.set_host(false, ack);
            self.interrupt();
            assert!(self.bench.treq);
        }
        self.bench.output = false;
        self.cuda.set_host(true, true);
    }

    /// Reads a packet, at most `limit` bytes.
    fn read(&mut self, limit: usize) -> Vec<u8> {
        assert!(!self.bench.treq);
        let mut packet = Vec::new();
        let mut ack = true;
        loop {
            self.cuda.set_host(false, ack);
            self.interrupt();
            packet.push(self.bench.register);
            if self.bench.treq || packet.len() == limit {
                break;
            }
            ack = !ack;
        }
        self.cuda.set_host(true, true);
        self.interrupt();
        assert!(self.bench.treq);
        packet
    }

    fn exchange(&mut self, packet: &[u8], limit: usize) -> Vec<u8> {
        self.send(packet);
        self.interrupt();
        self.read(limit)
    }

    fn ask(&mut self, packet: &[u8]) -> Vec<u8> {
        self.exchange(packet, 100)
    }
}

#[test]
fn the_start_up_sequence_of_a_driver() {
    let mut machine = Machine::new();
    machine.quiet();
    assert_eq!(machine.ask(&[1, 0x1B, 1]), [1, 0, 0x1B]);
    machine.cuda.set_host(true, false);
    machine.interrupt();
    assert!(!machine.bench.treq);
    machine.cuda.set_host(true, true);
    machine.interrupt();
    // The sync also stopped the packets of the seconds.
    machine.quiet();
}

#[test]
fn a_byte_takes_the_time_of_the_reference() {
    let mut machine = Machine::new();
    machine.bench.output = true;
    machine.cuda.set_host(false, true);
    machine.interrupt();
    assert_eq!(machine.clocks, clocks_from_us(71));
    assert_eq!(machine.cuda.clocks_to_event(), None);
}

#[test]
fn clock_and_parameters() {
    let mut machine = Machine::new();
    assert_eq!(machine.ask(&[1, 9, 1, 2, 3, 0xFF]), [1, 0, 9]);
    machine.cuda.run(CLOCK_HZ, &mut machine.bench);
    assert_eq!(machine.ask(&[1, 3]), [1, 0, 3, 1, 2, 4, 0]);
    assert_eq!(machine.cuda.seconds(), 0x0102_0400);
    // Through the memory of the controller.
    assert_eq!(machine.exchange(&[1, 2, 0, 0xAB], 7), [1, 0, 2, 1, 2, 4, 0]);

    assert_eq!(machine.ask(&[1, 0x0C, 0, 0xFE, 7, 8, 9]), [1, 0, 0x0C]);
    assert_eq!(machine.cuda.parameters()[0xFF], 8);
    assert_eq!(machine.exchange(&[1, 7, 0, 0xFE], 7), [1, 0, 7, 7, 8, 9, 0]);
    assert_eq!(machine.ask(&[1, 8, 1, 0x10, 5]), [1, 0, 8]);
    assert_eq!(machine.exchange(&[1, 2, 1, 0x0F], 5), [1, 0, 2, 0, 5]);
    assert_eq!(machine.ask(&[1, 7, 1, 0]), [2, 4, 1, 7]);
    assert_eq!(
        machine.exchange(&[1, 2, 0x0F, 0], 10),
        [1, 0, 2, 0, 0, 0x19, 0, 2, 0, 0x28]
    );
    machine.quiet();

    machine.cuda.reset();
    assert_eq!(machine.cuda.parameters()[0xFF], 8);
    assert_eq!(machine.cuda.seconds(), 0x0102_0400);
}

#[test]
fn a_whole_page_in_one_command() {
    let mut machine = Machine::new();
    let mut packet = Vec::from([1, 0x0C, 0, 0]);
    packet.extend((0..=255_u8).map(|value| value ^ 0x5A));
    packet.push(0xEE);
    assert_eq!(machine.ask(&packet), [1, 0, 0x0C]);
    assert_eq!(machine.cuda.parameters()[..], packet[4..260]);
}

#[test]
fn errors() {
    let mut machine = Machine::new();
    assert_eq!(machine.ask(&[1]), [2, 3, 1, 0]);
    assert_eq!(machine.ask(&[7, 5]), [2, 1, 7, 5]);
    assert_eq!(machine.ask(&[1, 0x55]), [2, 2, 1, 0x55]);
}

#[test]
fn settings_read_back() {
    let mut machine = Machine::new();
    assert_eq!(machine.ask(&[1, 0x16]), [1, 0, 0x16, 11]);
    assert_eq!(machine.ask(&[1, 0x14, 20]), [1, 0, 0x14]);
    assert_eq!(machine.ask(&[1, 0x16]), [1, 0, 0x16, 20]);
    assert_eq!(machine.ask(&[1, 0x19, 0x12, 0x34]), [1, 0, 0x19]);
    assert_eq!(machine.ask(&[1, 0x1A]), [1, 0, 0x1A, 0x12, 0x34]);
    assert_eq!(machine.ask(&[1, 0x13, 1]), [1, 0, 0x13]);
    assert!(machine.cuda.file_server());
    assert_eq!(machine.ask(&[1, 0x0B, 0, 0, 1, 0]), [1, 0, 0x0B]);
    assert_eq!(machine.cuda.power_up_time(), 256);
}

#[test]
fn desktop_bus_packets() {
    let mut machine = Machine::new();
    machine.bench.answer = Answer {
        data: [0x80, 0x81, 0, 0, 0, 0, 0, 0],
        length: 2,
        service: true,
        clocks: 5000,
    };
    machine.send(&[0, 0x3C]);
    let before = machine.clocks;
    machine.interrupt();
    assert!(machine.clocks - before > 5000);
    assert_eq!(machine.read(100), [0, 0x81, 0x3C, 0x80, 0x81]);
    machine.bench.answer = Answer::default();
    assert_eq!(machine.ask(&[0, 0x3F]), [0, 0x82, 0x3F]);
    assert_eq!(machine.ask(&[0, 0x3B, 1, 2]), [0, 0x80, 0x3B]);
    assert_eq!(machine.bench.commands.last().unwrap()[..], [0x3B, 1, 2]);
}

#[test]
fn polling_finds_the_device_that_asks() {
    let mut machine = Machine::new();
    machine.ask(&[1, 0x19, 0, 0x0C]);
    machine.bench.answer.service = true;
    machine.bench.answer.clocks = 100;
    machine.ask(&[1, 1, 1]);
    while machine.bench.commands.len() < 3 {
        machine.step();
    }
    assert_eq!(machine.bench.commands, [[0x3C], [0x2C], [0x3C]]);
    machine.bench.answer.length = 2;
    machine.interrupt();
    assert_eq!(machine.read(100), [0, 0xC1, 0x2C, 0, 0]);

    // One poll in each period, with the default of 11 ms.
    machine.bench.answer = Answer::default();
    machine.bench.commands.clear();
    machine
        .cuda
        .run(clocks_from_us(110_000), &mut machine.bench);
    assert_eq!(machine.bench.commands.len(), 10);
    machine.ask(&[1, 1, 0]);
    machine.quiet();
}

#[test]
fn a_collision_repeats_the_packet() {
    // The host starts at any moment of the call, and reacts fast or slowly.
    for (start, slow) in [(1, 0), (1, 100), (30, 0), (90, 0), (90, 100), (90, 300)] {
        let mut machine = Machine::new();
        machine.ask(&[1, 1, 1]);
        machine.bench.answer.length = 2;
        while machine.bench.treq {
            machine.step();
        }
        machine.cuda.run(start, &mut machine.bench);
        machine.bench.output = true;
        machine.bench.register = 1;
        machine.cuda.set_host(false, true);
        machine.interrupt();
        assert!(!machine.bench.treq);
        machine.cuda.run(slow, &mut machine.bench);
        // The handler reads the shift register before it lets go.
        machine.bench.flag = false;
        machine.cuda.set_host(true, true);
        machine.interrupt();
        machine.bench.output = false;
        assert_eq!(machine.read(100), [0, 0xC0, 0x3C, 0, 0]);
    }
}

#[test]
fn seconds() {
    let mut machine = Machine::new();
    machine.ask(&[1, 9, 0, 0, 0, 0]);
    machine.ask(&[1, 0x1B, 3]);
    let mut packets = Vec::new();
    for _ in 0..5 {
        machine.interrupt();
        packets.push(machine.read(100));
    }
    assert_eq!(packets[0], [1, 0, 3, 0, 0, 0, 1]);
    assert_eq!(packets[1], [3]);
    assert_eq!(packets[2], [3]);
    assert_eq!(packets[3], [1, 0, 3, 0, 0, 0, 4]);
    assert_eq!(packets[4], [3]);
    // A host that does not listen misses packets.
    machine.interrupt();
    machine.cuda.run(3 * CLOCK_HZ, &mut machine.bench);
    assert_eq!(machine.read(100), [3]);
    machine.interrupt();
    assert_eq!(machine.read(100), [1, 0, 3, 0, 0, 0, 9]);
    machine.ask(&[1, 0x1B, 2]);
    machine.interrupt();
    machine.read(100);
    machine.interrupt();
    assert_eq!(machine.read(100), [1, 0, 3]);
    machine.ask(&[1, 0]);
    machine.quiet();
}

#[test]
fn the_date_of_the_session() {
    use top_time::civil::Civil;

    let date = |year| Civil {
        year,
        month: 1,
        day: 1,
        weekday: 0,
        hour: 0,
        minute: 0,
        second: 0,
    };
    let mut machine = Machine::new();
    let cuda = &mut machine.cuda;
    // The start of 1996 is 92 years with 23 leap days after that of 1904.
    cuda.set_date(CivilTime::from_civil(&date(1996)).unwrap());
    assert_eq!(cuda.seconds(), (92 * 365 + 23) * 86_400);
    cuda.advance(86_401);
    assert_eq!(cuda.seconds(), (92 * 365 + 24) * 86_400 + 1);
    // 2^32 seconds end on the sixth of February 2040, 06:28:16.
    cuda.set_date(CivilTime::from_civil(&date(2040)).unwrap());
    cuda.advance(36 * 86_400 + 6 * 3_600 + 28 * 60 + 16);
    assert_eq!(cuda.seconds(), 0);
    assert_eq!(cuda.date_writes(), 0);
    machine.ask(&[1, 9, 0, 0, 1, 0]);
    machine.ask(&[1, 0x0C, 0, 7, 0x55]);
    assert_eq!(machine.cuda.date_writes(), 1);
    let kept = machine.cuda.kept();
    assert_eq!((kept.seconds, kept.parameters[7]), (256, 0x55));
    let mut other = Cuda::new();
    other.restore(&kept);
    assert_eq!(other.kept(), kept);
}

#[test]
fn i2c_transfers() {
    let mut machine = Machine::new();
    assert_eq!(machine.ask(&[1, 0x22, 0x50, 7, 8]), [1, 0, 0x22]);
    assert_eq!(machine.bench.wires, [START, 0x50, 7, 8, STOP]);
    machine.bench.wires.clear();
    assert_eq!(machine.ask(&[1, 0x25, 0x50, 9, 0x50, 8]), [1, 0, 0x25]);
    assert_eq!(machine.bench.wires, [START, 0x50, 9, 8, STOP]);
    machine.bench.wires.clear();
    assert_eq!(
        machine.exchange(&[1, 0x25, 0x50, 9, 0x51], 5),
        [1, 0, 0x25, 6, 7]
    );
    assert_eq!(
        machine.bench.wires,
        [START, 0x50, 9, START, 0x51, 0, 0, STOP]
    );
    machine.bench.missing = true;
    assert_eq!(machine.ask(&[1, 0x22, 0x50, 7]), [2, 5, 1, 0x22]);
    assert_eq!(machine.ask(&[1, 0x25, 0x50, 9, 0x61]), [2, 5, 1, 0x25]);
}

#[test]
fn the_power_switch() {
    let mut machine = Machine::new();
    for (command, power) in [(0x0A, Power::Off), (0x11, Power::Restart)] {
        assert_eq!(machine.cuda.take_power(), None);
        machine.send(&[1, command]);
        machine.step();
        machine.quiet();
        assert_eq!(machine.cuda.take_power(), Some(power));
    }
}

#[test]
fn any_division_of_the_time_gives_the_same() {
    let mut whole = Machine::new();
    whole.ask(&[1, 1, 1]);
    whole.ask(&[1, 0x1B, 1]);
    whole.bench.answer.clocks = 3000;
    let mut parts = Machine::new();
    parts.cuda = whole.cuda;
    parts.bench.answer.clocks = 3000;
    whole.cuda.run(3 * CLOCK_HZ / 2, &mut whole.bench);
    let mut left = 3 * CLOCK_HZ / 2;
    let mut size = 1;
    while left > 0 {
        let clocks = left.min(size);
        parts.cuda.run(clocks, &mut parts.bench);
        left -= clocks;
        size = size * 7 % 1009;
    }
    assert_eq!(whole.cuda, parts.cuda);
}
