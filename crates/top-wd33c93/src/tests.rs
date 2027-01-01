// SPDX-License-Identifier: MPL-2.0
//! The controller with a target that follows a script.

use alloc::{vec, vec::Vec};

use top_scsi::bus::ScsiTarget;

use super::*;
use crate::sequence::{ARBITRATION, BYTE, SELECTION, TIME_OUT_UNIT};

const ID: u8 = 1;
/// More clocks than any command here takes without a time-out.
const LONG: u32 = 10_000;
const TEST_UNIT_READY: [u8; 6] = [0; 6];
const READ: [u8; 10] = [0x28, 0, 0, 0, 0, 0x10, 0, 0, 1, 0];

type Script = Vec<(ScsiPhase, Vec<u8>)>;

/// Phases in order, each with the bytes it sends or as many as it takes.
struct Target {
    script: Script,
    /// Entry of the script, and byte in it.
    at: (usize, usize),
    on: bool,
    req: bool,
    acknowledged: bool,
    /// Bytes from the host, with the level of ATN.
    taken: Vec<(ScsiPhase, u8, bool)>,
    /// What the host drives.
    host: ScsiInitiator,
}

impl Target {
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
        self.host = host;
        if !self.on {
            self.on = host.sel && host.data.is_some_and(|data| data & 1 << ID != 0);
            return;
        }
        if host.sel {
            return;
        }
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
        self.req = self.on;
    }
}

/// The controller with its bus, and a program that uses both.
struct Host {
    chip: Wd33c93,
    target: Target,
}

impl Host {
    /// A controller with ID 7, its first interrupt read.
    fn new(script: Script) -> Self {
        let mut host = Self {
            chip: Wd33c93::new(),
            target: Target {
                script,
                at: (0, 0),
                on: false,
                req: false,
                acknowledged: false,
                taken: Vec::new(),
                host: ScsiInitiator::default(),
            },
        };
        assert_eq!(host.status(), 0);
        host.write(register::OWN_ID, 7);
        host.write(register::COMMAND, 0);
        assert_eq!(host.status(), 0);
        host.write(register::DESTINATION, ID);
        host
    }

    fn auxiliary(&self) -> u8 {
        self.chip.auxiliary(&self.target)
    }

    fn read(&mut self, number: u8) -> u8 {
        self.chip.select(number);
        let value = self.chip.read(&mut self.target);
        assert!(self.chip.is_valid());
        value
    }

    fn write(&mut self, number: u8, value: u8) {
        self.write_all(number, &[value]);
    }

    fn write_all(&mut self, number: u8, values: &[u8]) {
        self.chip.select(number);
        for &value in values {
            self.chip.write(value, &mut self.target);
            assert!(self.chip.is_valid());
        }
    }

    fn run(&mut self, clocks: u32) {
        self.chip.run(clocks, &mut self.target);
        assert!(self.chip.is_valid());
    }

    /// Takes the interrupt that must be there.
    fn status(&mut self) -> u8 {
        assert!(self.chip.interrupt());
        assert_ne!(self.auxiliary() & auxiliary::INTERRUPT, 0);
        self.read(register::STATUS)
    }

    fn count(&mut self, count: u32) {
        self.write_all(register::COUNT, &count.to_be_bytes()[1..]);
    }

    fn left(&mut self) -> u32 {
        self.chip.select(register::COUNT);
        (0..3).fold(0, |count, _| {
            count << 8 | u32::from(self.chip.read(&mut self.target))
        })
    }

    /// Gives select and transfer without ATN for a command block.
    fn command(&mut self, block: &[u8], count: u32) {
        self.write_all(register::COMMAND_BLOCK, block);
        self.count(count);
        self.write(register::COMMAND, 9);
    }

    /// Reads the data register until the interrupt.
    fn drain(&mut self) -> Vec<u8> {
        let mut bytes = Vec::new();
        loop {
            self.run(LONG);
            let auxiliary = self.auxiliary();
            if auxiliary & auxiliary::DATA_READY == 0 {
                assert_eq!(auxiliary, auxiliary::INTERRUPT);
                return bytes;
            }
            assert_eq!(auxiliary & auxiliary::INTERRUPT, 0);
            bytes.push(self.read(register::DATA));
        }
    }

    fn taken(&self, phase: ScsiPhase) -> Vec<u8> {
        let taken = self.target.taken.iter();
        taken
            .filter(|entry| entry.0 == phase)
            .map(|entry| entry.1)
            .collect()
    }
}

/// A command with these phases between the command block and the status.
fn script(block: usize, data: Option<(ScsiPhase, Vec<u8>)>, status: u8) -> Script {
    let mut script = vec![(ScsiPhase::Command, vec![0; block])];
    script.extend(data);
    script.push((ScsiPhase::Status, vec![status]));
    script.push((ScsiPhase::MessageIn, vec![0]));
    script
}

fn counting(bytes: u8) -> Vec<u8> {
    (1..=bytes).collect()
}

#[test]
fn a_reset_reports_the_mode_and_clears_the_registers() {
    let mut host = Host::new(Vec::new());
    host.write(register::CONTROL, 8);
    host.write(register::OWN_ID, 0x0F);
    host.write(register::COMMAND, 0);
    assert_eq!(host.status(), 1);
    assert_eq!(host.read(register::CONTROL), 0);
    assert_eq!(host.read(register::OWN_ID), 0x0F);
}

#[test]
fn registers_follow_each_other_except_command_and_data() {
    let mut host = Host::new(Vec::new());
    host.write_all(register::COMMAND_BLOCK, &counting(12));
    host.chip.select(register::COMMAND_BLOCK);
    for expected in 1..=12 {
        assert_eq!(host.chip.read(&mut host.target), expected);
    }
    host.count(0x12_3456);
    assert_eq!(host.left(), 0x12_3456);
    assert_eq!(host.read(register::DATA), 0);
    assert_eq!(host.chip.selected, register::DATA);
    host.chip.select(register::COMMAND);
    host.chip.read(&mut host.target);
    assert_eq!(host.chip.selected, register::COMMAND);
}

#[test]
fn a_command_without_data_reports_its_end_and_then_the_disconnection() {
    let mut host = Host::new(script(6, None, 2));
    host.command(&TEST_UNIT_READY, 0);
    assert_eq!(host.auxiliary(), auxiliary::BUSY);
    host.run(ARBITRATION + SELECTION + 8 * BYTE - 1);
    assert_eq!(host.auxiliary(), auxiliary::BUSY);
    host.run(1);
    assert_eq!(host.auxiliary(), auxiliary::INTERRUPT);
    assert_eq!(host.status(), 0x16);
    assert_eq!(host.status(), 0x85);
    assert!(!host.chip.interrupt());
    assert_eq!(host.read(register::TARGET_STATUS), 2);
    assert_eq!(host.read(register::PHASE), 0x60);
    assert_eq!(host.taken(ScsiPhase::Command), TEST_UNIT_READY);
}

#[test]
fn a_command_can_report_its_end_with_the_disconnection() {
    let mut host = Host::new(script(6, None, 0));
    host.write(register::CONTROL, 8);
    host.command(&TEST_UNIT_READY, 0);
    host.run(LONG);
    assert!(!host.target.on);
    assert_eq!(host.status(), 0x16);
    assert!(!host.chip.interrupt());
}

#[test]
fn the_steps_do_not_depend_on_how_the_clocks_are_divided() {
    let mut whole = Host::new(script(6, None, 0));
    whole.command(&TEST_UNIT_READY, 0);
    let mut parts = Host::new(script(6, None, 0));
    parts.command(&TEST_UNIT_READY, 0);
    for clocks in 1..12 {
        whole.run(clocks);
        for _ in 0..clocks {
            parts.run(1);
        }
        assert_eq!(whole.chip, parts.chip);
    }
}

#[test]
fn data_in_goes_through_the_fifo() {
    let data = counting(40);
    let mut host = Host::new(script(10, Some((ScsiPhase::DataIn, data.clone())), 0));
    host.command(&READ, 40);
    host.run(LONG);
    assert_eq!(host.auxiliary(), auxiliary::BUSY | auxiliary::DATA_READY);
    assert_eq!(host.target.at, (1, FIFO_BYTES));
    assert_eq!(host.drain(), data);
    assert_eq!(host.taken(ScsiPhase::Command), READ);
    assert_eq!(host.left(), 0);
    assert_eq!(host.status(), 0x16);
}

#[test]
fn bytes_left_in_the_fifo_hold_the_interrupt_back() {
    let data = counting(4);
    let mut host = Host::new(script(10, Some((ScsiPhase::DataIn, data.clone())), 0));
    host.command(&READ, 4);
    for byte in data {
        host.run(LONG);
        assert_eq!(host.auxiliary(), auxiliary::BUSY | auxiliary::DATA_READY);
        assert_eq!(host.read(register::DATA), byte);
    }
    assert_eq!(host.auxiliary(), auxiliary::BUSY);
    host.run(2 * BYTE);
    assert_eq!(host.status(), 0x16);
}

#[test]
fn data_out_comes_from_the_program() {
    let data = counting(20);
    let mut host = Host::new(script(10, Some((ScsiPhase::DataOut, vec![0; 20])), 0));
    host.command(&READ, 20);
    host.run(LONG);
    for &byte in &data {
        assert_eq!(host.auxiliary(), auxiliary::BUSY | auxiliary::DATA_READY);
        host.write(register::DATA, byte);
        host.run(BYTE);
    }
    host.run(LONG);
    assert_eq!(host.status(), 0x16);
    assert_eq!(host.taken(ScsiPhase::DataOut), data);
}

#[test]
fn the_program_cannot_give_more_bytes_than_the_count() {
    let mut host = Host::new(script(10, Some((ScsiPhase::DataOut, vec![0; 2])), 0));
    host.command(&READ, 2);
    host.run(LONG);
    host.write_all(register::DATA, &[1, 2]);
    assert_eq!(host.auxiliary(), auxiliary::BUSY);
    host.write(register::DATA, 3);
    host.run(LONG);
    assert_eq!(host.status(), 0x16);
    assert_eq!(host.taken(ScsiPhase::DataOut), [1, 2]);
}

#[test]
fn an_early_status_stops_the_command_and_the_program_goes_on() {
    let mut host = Host::new(script(10, Some((ScsiPhase::DataIn, counting(3))), 2));
    host.command(&READ, 8);
    assert_eq!(host.drain(), counting(3));
    assert_eq!(host.status(), 0x4B);
    assert!(!host.chip.interrupt());
    assert_eq!(host.left(), 5);
    host.count(0);
    host.write(register::PHASE, 0x46);
    host.write(register::COMMAND, 9);
    host.run(LONG);
    assert_eq!(host.status(), 0x16);
    assert_eq!(host.read(register::TARGET_STATUS), 2);
}

#[test]
fn data_beyond_the_count_stops_the_command_and_the_program_goes_on() {
    let data = counting(9);
    let mut host = Host::new(script(10, Some((ScsiPhase::DataIn, data.clone())), 0));
    host.command(&READ, 5);
    assert_eq!(host.drain(), data[..5]);
    assert_eq!(host.status(), 0x49);
    assert_eq!(host.read(register::PHASE), 0x46);
    host.count(4);
    host.write(register::PHASE, 0x45);
    host.write(register::COMMAND, 9);
    assert_eq!(host.drain(), data[5..]);
    assert_eq!(host.status(), 0x16);
}

#[test]
fn advanced_features_take_the_length_of_the_block_from_the_program() {
    let mut host = Host::new(script(7, None, 0));
    host.write(register::OWN_ID, 0x0F);
    host.write(register::COMMAND, 0);
    assert_eq!(host.status(), 1);
    host.write(register::DESTINATION, ID);
    host.write(register::OWN_ID, 7);
    host.command(&[0xC0, 1, 2, 3, 4, 5, 6], 0);
    host.run(LONG);
    assert_eq!(host.status(), 0x16);
    assert_eq!(host.taken(ScsiPhase::Command), [0xC0, 1, 2, 3, 4, 5, 6]);
}

#[test]
fn a_selection_without_an_answer_times_out() {
    let mut host = Host::new(script(6, None, 0));
    host.write(register::DESTINATION, 4);
    host.write(register::TIME_OUT, 2);
    host.command(&TEST_UNIT_READY, 0);
    host.run(ARBITRATION);
    assert!(host.target.host.sel);
    assert_eq!(host.target.host.data, Some(0x90));
    host.run(2 * TIME_OUT_UNIT - 1);
    assert!(!host.chip.interrupt());
    host.run(1);
    assert_eq!(host.status(), 0x42);
    assert_eq!(host.target.host, ScsiInitiator::default());
    assert!(!host.chip.interrupt());
}

#[test]
fn an_abort_ends_a_selection() {
    let mut host = Host::new(Vec::new());
    host.write(register::DESTINATION, 4);
    host.write(register::COMMAND, 7);
    host.run(LONG);
    host.write(register::COMMAND, 1);
    assert_eq!(host.status(), 0x22);
    assert!(!host.target.host.sel);
}

#[test]
fn an_abort_stops_data_in_and_the_program_goes_on() {
    let data = counting(20);
    let mut host = Host::new(script(10, Some((ScsiPhase::DataIn, data.clone())), 0));
    host.command(&READ, 20);
    host.run(LONG);
    host.write(register::COMMAND, 1);
    // The bytes of a full FIFO are still for the program.
    assert_eq!(host.auxiliary(), auxiliary::BUSY | auxiliary::DATA_READY);
    assert_eq!(host.drain(), data[..FIFO_BYTES]);
    assert_eq!(host.status(), 0x29);
    assert!(!host.chip.interrupt());
    assert_eq!(host.left(), 8);
    host.write(register::COMMAND, 9);
    assert_eq!(host.drain(), data[FIFO_BYTES..]);
    assert_eq!(host.status(), 0x16);
}

#[test]
fn an_abort_sends_the_bytes_that_the_program_has_given() {
    let mut host = Host::new(script(10, Some((ScsiPhase::DataOut, vec![0; 5])), 0));
    host.command(&READ, 5);
    host.run(LONG);
    host.write_all(register::DATA, &[1, 2]);
    host.write(register::COMMAND, 1);
    assert_eq!(host.auxiliary(), auxiliary::BUSY);
    host.run(2 * BYTE);
    assert_eq!(host.status(), 0x28);
    assert_eq!(host.taken(ScsiPhase::DataOut), [1, 2]);
    assert_eq!(host.left(), 3);
}

#[test]
fn an_abort_after_the_answer_of_a_target_keeps_the_target() {
    for (command, status) in [(7, 0x11), (9, 0x2A)] {
        let mut host = Host::new(script(6, None, 0));
        host.write(register::COMMAND, command);
        host.run(ARBITRATION);
        host.write(register::COMMAND, 1);
        assert_eq!(host.auxiliary(), auxiliary::BUSY);
        host.run(SELECTION);
        assert_eq!(host.status(), status);
        assert!(host.target.on);
        assert!(host.target.taken.is_empty());
    }
}

#[test]
fn an_abort_without_a_command_does_nothing() {
    let mut host = Host::new(Vec::new());
    host.write(register::COMMAND, 1);
    host.run(LONG);
    assert_eq!(host.auxiliary(), 0);
}

#[test]
fn a_selection_without_a_time_out_waits_for_ever() {
    let mut host = Host::new(Vec::new());
    host.write(register::DESTINATION, 4);
    host.write(register::COMMAND, 7);
    host.run(u32::MAX);
    assert_eq!(host.auxiliary(), auxiliary::BUSY);
    assert_eq!(host.chip.clocks_to_event(), None);
}

#[test]
fn a_step_that_takes_time_is_refused_without_it() {
    let mut host = Host::new(script(6, None, 0));
    host.command(&TEST_UNIT_READY, 0);
    for (step, clocks) in [
        (Step::Arbitrate, ARBITRATION),
        (Step::Answered, SELECTION),
        (Step::Byte, BYTE),
    ] {
        assert_eq!(host.chip.step, step);
        let mut stopped = host.chip;
        stopped.timer = 0;
        assert!(!stopped.is_valid());
        host.run(clocks);
    }
}

#[test]
fn the_reset_line_keeps_what_the_program_wrote() {
    let mut host = Host::new(script(6, None, 0));
    host.write(register::TIME_OUT, 2);
    host.write(register::SOURCE, 0x83);
    host.command(&TEST_UNIT_READY, 0x1234);
    host.run(ARBITRATION);
    host.chip.reset(&mut host.target);
    assert!(host.chip.is_valid());
    assert_eq!(host.target.host, ScsiInitiator::default());
    assert_eq!(host.status(), 0);
    assert_eq!(host.read(register::OWN_ID), 0);
    assert_eq!(host.read(register::TIME_OUT), 2);
    assert_eq!(host.read(register::SOURCE), 3);
    assert_eq!(host.read(register::COMMAND), 9);
    assert_eq!(host.left(), 0x1234);
}

#[test]
fn a_message_in_stops_after_its_last_byte() {
    let mut host = Host::new(vec![(ScsiPhase::MessageIn, vec![1, 2, 3])]);
    host.write(register::COMMAND, 7);
    host.run(LONG);
    assert_eq!(host.status(), 0x11);
    assert_eq!(host.status(), 0x8F);
    host.count(2);
    host.write(register::COMMAND, 0x20);
    assert_eq!(host.drain(), [1, 2]);
    assert_eq!(host.status(), 0x20);
    assert!(host.target.host.ack);
}

#[test]
fn select_with_atn_and_transfer_sends_an_identify_message() {
    let mut phases = script(6, None, 0);
    phases.insert(0, (ScsiPhase::MessageOut, vec![0]));
    let mut host = Host::new(phases);
    host.write(register::SOURCE, 0x80);
    host.write(register::TARGET_STATUS, 2);
    host.write_all(register::COMMAND_BLOCK, &TEST_UNIT_READY);
    host.write(register::COMMAND, 8);
    host.run(LONG);
    assert_eq!(host.status(), 0x16);
    assert_eq!(host.target.taken[0], (ScsiPhase::MessageOut, 0xC2, false));
}

#[test]
fn a_program_can_do_each_phase_by_itself() {
    let mut host = Host::new(script(6, Some((ScsiPhase::DataIn, vec![7, 8])), 2));
    host.write(register::COMMAND, 7);
    host.run(LONG);
    assert_eq!(host.status(), 0x11);
    assert_eq!(host.status(), 0x8A);
    host.count(6);
    host.write(register::COMMAND, 0x20);
    host.write_all(register::DATA, &[3, 0, 0, 0, 2, 0]);
    host.run(LONG);
    assert_eq!(host.status(), 0x19);
    host.count(2);
    host.write(register::COMMAND, 0x20);
    assert_eq!(host.drain(), [7, 8]);
    assert_eq!(host.status(), 0x1B);
    host.write(register::COMMAND, 0xA0);
    assert_eq!(host.drain(), [2]);
    assert_eq!(host.status(), 0x1F);
    host.write(register::COMMAND, 0x20);
    assert_eq!(host.drain(), [0]);
    assert_eq!(host.status(), 0x20);
    assert!(host.target.host.ack);
    assert!(!host.chip.interrupt());
    host.write(register::COMMAND, 3);
    assert!(!host.target.on);
    assert_eq!(host.status(), 0x85);
    assert_eq!(host.taken(ScsiPhase::Command), [3, 0, 0, 0, 2, 0]);
}

#[test]
fn a_program_can_ask_to_send_a_message() {
    let mut host = Host::new(script(6, Some((ScsiPhase::MessageOut, vec![0])), 0));
    host.command(&TEST_UNIT_READY, 0);
    host.run(ARBITRATION + SELECTION);
    host.write(register::COMMAND, 2);
    host.run(LONG);
    assert_eq!(host.status(), 0x4E);
    assert!(host.target.host.atn);
    host.write(register::COMMAND, 0xA0);
    host.write(register::DATA, 6);
    host.run(LONG);
    assert_eq!(host.status(), 0x1B);
    let message = host.target.taken.last();
    assert_eq!(message, Some(&(ScsiPhase::MessageOut, 6, false)));
}

#[test]
fn a_target_that_leaves_in_the_middle_is_reported() {
    let mut host = Host::new(vec![
        (ScsiPhase::Command, vec![0; 10]),
        (ScsiPhase::DataIn, vec![1, 2]),
    ]);
    host.command(&READ, 8);
    assert_eq!(host.drain(), [1, 2]);
    assert_eq!(host.status(), 0x41);
    assert!(!host.chip.interrupt());
}

#[test]
fn commands_that_cannot_run_are_ignored_or_refused() {
    let mut host = Host::new(script(6, None, 0));
    host.write(register::COMMAND, 0x20);
    host.write(register::COMMAND, 9);
    let pending = auxiliary::INTERRUPT | auxiliary::IGNORED;
    assert_eq!(host.auxiliary(), pending);
    assert_eq!(host.status(), 0x40);
    host.command(&TEST_UNIT_READY, 0);
    assert_eq!(host.auxiliary(), auxiliary::BUSY);
    host.write(register::COMMAND, 9);
    assert_eq!(host.auxiliary(), auxiliary::BUSY | auxiliary::IGNORED);
    host.run(LONG);
    assert_eq!(host.status(), 0x16);
}

#[test]
fn a_disconnect_command_forgets_the_target() {
    let mut host = Host::new(script(6, None, 0));
    host.write(register::COMMAND, 7);
    host.run(LONG);
    assert_eq!(host.status(), 0x11);
    assert_eq!(host.status(), 0x8A);
    host.write(register::COMMAND, 4);
    host.run(LONG);
    assert_eq!(host.auxiliary(), 0);
    host.write(register::COMMAND, 0x20);
    assert_eq!(host.status(), 0x40);
}
