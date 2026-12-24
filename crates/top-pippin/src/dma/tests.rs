// SPDX-License-Identifier: MPL-2.0
//! Descriptor programs in a small memory of their own.

use alloc::vec::Vec;

use top_ppc::{Access, Bus, BusFault, Size};

use super::{Channel, Direction, Progress, register, status};

/// 4 KiB of memory; everything above it is a bus error.
struct Ram([u8; 0x1000]);

impl Ram {
    const fn new() -> Self {
        Self([0; 0x1000])
    }

    /// Place a descriptor: command, conditions, count, address, argument.
    fn descriptor(&mut self, at: usize, head: [u8; 2], count: u16, address: u32, argument: u32) {
        let [command, conditions] = head;
        self.0[at..at + 2].copy_from_slice(&count.to_le_bytes());
        self.0[at + 2] = conditions;
        self.0[at + 3] = command << 4;
        self.0[at + 4..at + 8].copy_from_slice(&address.to_le_bytes());
        self.0[at + 8..at + 12].copy_from_slice(&argument.to_le_bytes());
    }

    /// Residual count and status that the channel wrote.
    fn result(&self, at: usize) -> (u16, u16) {
        let half = |at: usize| u16::from_le_bytes([self.0[at], self.0[at + 1]]);
        (half(at + 12), half(at + 14))
    }
}

impl Bus for Ram {
    fn read(&mut self, address: u32, size: Size, _: Access) -> Result<u64, BusFault> {
        let at = address as usize;
        let bytes = self.0.get(at..at + size.bytes() as usize).ok_or(BusFault)?;
        Ok(bytes
            .iter()
            .fold(0, |all, &byte| all << 8 | u64::from(byte)))
    }

    fn write(&mut self, address: u32, size: Size, value: u64) -> Result<(), BusFault> {
        let (at, len) = (address as usize, size.bytes() as usize);
        let bytes = self.0.get_mut(at..at + len).ok_or(BusFault)?;
        bytes.copy_from_slice(&value.to_be_bytes()[8 - len..]);
        Ok(())
    }
}

const STARTED: u16 = status::RUN | status::ACTIVE;
const RAN: Progress = Progress::Ran { interrupt: false };

/// Control word that sets `set` and clears `clear`.
fn control(set: u16, clear: u16) -> u32 {
    u32::from(set | clear) << 16 | u32::from(set)
}

fn start(ram: &mut Ram, at: u32) -> Channel {
    let mut channel = Channel::new();
    assert_eq!(channel.write(ram, register::COMMAND, at), Some(false));
    let run = control(status::RUN, status::PAUSE);
    assert_eq!(channel.write(ram, register::CONTROL, run), Some(false));
    assert_eq!(channel.read(register::STATUS), Some(STARTED.into()));
    channel
}

/// Step until the channel does nothing more; count its interrupts.
fn settle(channel: &mut Channel, ram: &mut Ram) -> (Progress, u32) {
    let mut interrupts = 0;
    loop {
        match channel.step(ram) {
            Progress::Ran { interrupt } => interrupts += u32::from(interrupt),
            rest => return (rest, interrupts),
        }
    }
}

#[test]
fn output_goes_on_into_the_next_descriptor() {
    let mut ram = Ram::new();
    ram.0[0x200..0x205].copy_from_slice(b"abcde");
    ram.descriptor(0x100, [0, 0], 3, 0x200, 0);
    ram.descriptor(0x110, [1, 0x30], 2, 0x203, 0);
    ram.descriptor(0x120, [7, 0x3F], 0, 0, 0);
    let mut channel = start(&mut ram, 0x100);
    let mut sent = Vec::new();
    let mut interrupts = 0;
    loop {
        let (progress, more) = settle(&mut channel, &mut ram);
        interrupts += more;
        if progress != Progress::Transfer(Direction::ToDevice) {
            assert_eq!(progress, Progress::Idle);
            break;
        }
        assert!(!channel.put(&mut ram, 0), "wrong direction");
        sent.extend(channel.take(&mut ram));
    }
    assert_eq!(sent, b"abcde");
    assert_eq!(interrupts, 1);
    assert_eq!(ram.result(0x100), (0, STARTED));
    assert_eq!(ram.result(0x110), (0, STARTED));
    // A stop writes nothing, does not interrupt and keeps the pointer.
    assert_eq!(ram.result(0x120), (0, 0));
    assert_eq!(channel.read(register::COMMAND), Some(0x120));
    assert_eq!(channel.read(register::STATUS), Some(status::RUN.into()));
}

#[test]
fn a_wake_reads_the_stop_descriptor_again() {
    let mut ram = Ram::new();
    ram.descriptor(0x100, [7, 0], 0, 0, 0);
    let mut channel = start(&mut ram, 0x100);
    assert_eq!(settle(&mut channel, &mut ram), (Progress::Idle, 0));
    ram.descriptor(0x100, [6, 0x30], 0, 0, 0);
    ram.descriptor(0x110, [7, 0], 0, 0, 0);
    // A second run without a fall of the bit is no start.
    channel.write(&mut ram, register::CONTROL, control(status::RUN, 0));
    assert_eq!(channel.step(&mut ram), Progress::Idle);
    channel.write(&mut ram, register::CONTROL, control(status::WAKE, 0));
    assert_eq!(settle(&mut channel, &mut ram), (Progress::Idle, 1));
    assert_eq!(channel.read(register::COMMAND), Some(0x110));
}

#[test]
fn input_ends_early_with_the_residual_count() {
    let mut ram = Ram::new();
    ram.descriptor(0x100, [3, 0], 8, 0x200, 0);
    let mut channel = start(&mut ram, 0x100);
    let waiting = (Progress::Transfer(Direction::ToMemory), 0);
    assert_eq!(settle(&mut channel, &mut ram), waiting);
    channel.end_of_record();
    assert_eq!(settle(&mut channel, &mut ram), waiting, "no data yet");
    for byte in *b"xyz" {
        assert!(channel.put(&mut ram, byte));
    }
    channel.write(&mut ram, register::CONTROL, control(status::FLUSH, 0));
    assert_eq!(ram.result(0x100), (5, STARTED));
    assert_eq!(channel.read(register::STATUS), Some(STARTED.into()));
    channel.end_of_record();
    assert_eq!(channel.step(&mut ram), RAN);
    assert_eq!(ram.result(0x100), (5, STARTED));
    assert_eq!(ram.0[0x200..0x204], *b"xyz\0");
    assert_eq!(channel.read(register::COMMAND), Some(0x110));
}

#[test]
fn store_and_load_move_little_endian_values() {
    let mut ram = Ram::new();
    ram.descriptor(0x100, [4, 0], 4, 0x203, 0x1122_3344);
    ram.descriptor(0x110, [4, 0], 2, 0x208, 0x1122_3344);
    ram.descriptor(0x120, [4, 0], 1, 0x20B, 0x1122_3344);
    ram.descriptor(0x130, [5, 0], 2, 0x200, 0xAAAA_AAAA);
    ram.descriptor(0x140, [7, 0], 0, 0, 0);
    let mut channel = start(&mut ram, 0x100);
    assert_eq!(settle(&mut channel, &mut ram), (Progress::Idle, 0));
    // The address of the first is rounded down to the size.
    assert_eq!(ram.0[0x200..0x204], [0x44, 0x33, 0x22, 0x11]);
    assert_eq!(ram.0[0x208..0x20C], [0x44, 0x33, 0, 0x44]);
    assert_eq!(ram.0[0x138..0x13C], [0x44, 0x33, 0xAA, 0xAA]);
    assert_eq!(ram.result(0x100), (4, STARTED));
}

#[test]
fn conditions_test_the_general_bits() {
    // Mask bit 7, data bit 7.
    let select = 0x0080_0080;
    for (field, level, branches) in [
        (0, true, false),
        (1, true, true),
        (1, false, false),
        (2, true, false),
        (2, false, true),
        (3, false, true),
    ] {
        let mut ram = Ram::new();
        ram.descriptor(0x100, [6, field << 2 | field << 4], 9, 0, 0x300);
        ram.0[0x10C] = 0x77;
        let mut channel = start(&mut ram, 0x100);
        channel.write(&mut ram, register::BRANCH_SELECT, select);
        channel.write(&mut ram, register::INTERRUPT_SELECT, select);
        channel.drive_status(7, level);
        assert_eq!(channel.step(&mut ram), RAN);
        let interrupt = branches;
        assert_eq!(channel.step(&mut ram), Progress::Ran { interrupt });
        let next = if branches { 0x300 } else { 0x110 };
        assert_eq!(channel.read(register::COMMAND), Some(next));
        let taken = if branches { status::BRANCH } else { 0 };
        let general = u16::from(level) << 7;
        // "No operation" leaves the count alone.
        assert_eq!(ram.result(0x100), (0x77, STARTED | taken | general));
        assert_eq!(
            channel.read(register::STATUS),
            Some((STARTED | general).into())
        );
    }
}

#[test]
fn a_wait_ends_with_the_status_bit_or_a_wake() {
    for wake in [false, true] {
        let mut ram = Ram::new();
        ram.descriptor(0x100, [6, 1], 0, 0, 0);
        ram.descriptor(0x110, [7, 0], 0, 0, 0);
        let mut channel = start(&mut ram, 0x100);
        channel.write(&mut ram, register::WAIT_SELECT, 0x0020_0020);
        channel.drive_status(5, true);
        assert_eq!(settle(&mut channel, &mut ram), (Progress::Waiting, 0));
        // Software cannot change a bit that the device drives.
        channel.write(&mut ram, register::CONTROL, control(0, 0x20));
        assert_eq!(channel.step(&mut ram), Progress::Waiting);
        if wake {
            channel.write(&mut ram, register::CONTROL, control(status::WAKE, 0));
        } else {
            channel.drive_status(5, false);
        }
        assert_eq!(settle(&mut channel, &mut ram), (Progress::Idle, 0));
        assert_eq!(channel.read(register::COMMAND), Some(0x110));
    }
}

#[test]
fn pause_holds_a_transfer_and_clearing_run_ends_it() {
    let mut ram = Ram::new();
    ram.descriptor(0x100, [2, 0x30], 4, 0x200, 0);
    let mut channel = start(&mut ram, 0x100);
    settle(&mut channel, &mut ram);
    assert!(channel.put(&mut ram, 1));
    channel.write(&mut ram, register::CONTROL, control(status::PAUSE, 0));
    assert!(!channel.put(&mut ram, 2));
    assert_eq!(channel.step(&mut ram), Progress::Idle);
    channel.write(&mut ram, register::CONTROL, control(0, status::PAUSE));
    assert!(channel.put(&mut ram, 3));
    // The pointer cannot move under an active channel.
    channel.write(&mut ram, register::COMMAND, 0x300);
    assert_eq!(channel.read(register::COMMAND), Some(0x100));
    let stop = control(0, status::RUN);
    assert_eq!(
        channel.write(&mut ram, register::CONTROL, stop),
        Some(true),
        "the interrupt condition is tested"
    );
    assert_eq!(ram.result(0x100), (2, status::ACTIVE));
    assert_eq!(channel.read(register::STATUS), Some(0));
    assert_eq!(ram.0[0x200..0x203], [1, 3, 0]);
}

#[test]
fn a_reserved_command_or_a_bus_error_kills_the_channel() {
    let mut ram = Ram::new();
    ram.descriptor(0x100, [8, 0], 0, 0, 0);
    ram.descriptor(0x110, [1, 0], 1, 0x8000, 0);
    let dead = Some(u32::from(status::RUN | status::DEAD));
    let mut channel = start(&mut ram, 0x100);
    assert_eq!(settle(&mut channel, &mut ram), (Progress::Idle, 0));
    assert_eq!(channel.read(register::STATUS), dead);
    // Clearing run revives it.
    channel.write(&mut ram, register::CONTROL, control(0, status::RUN));
    assert_eq!(channel.read(register::STATUS), Some(0));
    channel = start(&mut ram, 0x8000);
    assert_eq!(settle(&mut channel, &mut ram), (Progress::Idle, 0));
    assert_eq!(channel.read(register::STATUS), dead);
    channel = start(&mut ram, 0x110);
    settle(&mut channel, &mut ram);
    assert_eq!(channel.take(&mut ram), None);
    assert_eq!(channel.read(register::STATUS), dead);
}
