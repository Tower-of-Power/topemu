// SPDX-License-Identifier: MPL-2.0
//! The first CPU-space access to an absent peripheral on the CD32.
//!
//! 1. Invalid F-line forms trap without a bus access. ID zero never
//!    selects an external coprocessor. Its PMMU commands in user mode
//!    and valid user `cpSAVE`/`cpRESTORE` instructions take privilege
//!    violation. Both exceptions stack the opcode PC in a four-word
//!    frame. (Official \[1] §§6.1.5–6.1.6, pp. 6-7–6-8, §7.1.3,
//!    pp. 7-3–7-4 and §§7.5.2.2–7.5.2.3, pp. 7-54–7-55.)
//! 2. The initial register access uses CPU space type 2 and the ID
//!    on A15–A13. General and conditional instructions write the
//!    command or condition. `cpSAVE` reads the save register before EA
//!    calculation. `cpRESTORE` fetches the format word from memory before
//!    writing the restore register. BERR on this first access takes
//!    vector 11. (Official \[1] figs. 5-31, 7-4–7-5, §§7.2–7.3.7,
//!    pp. 7-7–7-26 and §7.5.2.8, p. 7-57.)
//!
//! # Known limits
//!
//! Neither the access controller nor a coprocessor is fitted here.
//! The failed CPU-space cycle spends the provisional bus minimum
//! (U-4908) in the sequencer. It cannot be granted by a memory device.
//!
//! # References
//!
//! - \[1] Motorola, *MC68020 / MC68EC020 Microprocessors User's Manual*,
//!   M68020UM/AD Rev. 2.

use super::{
    BusUnit, CPU_READ_BERR, CPU_WRITE_BERR, Cpu, EXECUTE, Mode, PLACE_DISPATCH, READ_OPERAND,
    RESUME_RESPONSE, Size,
};
use crate::bus::{FC_CPU, Transfer};
use crate::decode::Operand;
use crate::exception::{Frame, Vector};

enum FirstAccess {
    Invalid,
    Pmmu,
    Command,
    Condition,
    Branch,
    Save,
    Restore(Mode),
}

fn register_base(op: u16) -> u32 {
    0x2_0000 | (u32::from(op & 0x0e00) << 4)
}

fn first_access(op: u16) -> FirstAccess {
    let kind = (op >> 6) & 7;
    if op & 0x0e00 == 0 {
        return if kind == 0 {
            FirstAccess::Pmmu
        } else {
            FirstAccess::Invalid
        };
    }
    match (kind, Mode::decode(op)) {
        (0, _) => FirstAccess::Command,
        // cpScc, cpDBcc and the three cpTRAPcc encodings.
        (1, _) if op & 0x3f <= 0x3c => FirstAccess::Condition,
        (2 | 3, _) => FirstAccess::Branch,
        (4, Some(mode)) if Operand::StoreMultiple.allows(mode) => FirstAccess::Save,
        (5, Some(mode)) if Operand::LoadMultiple.allows(mode) => FirstAccess::Restore(mode),
        _ => FirstAccess::Invalid,
    }
}

pub(super) fn prefix_words(op: u16) -> u8 {
    match first_access(op) {
        FirstAccess::Command | FirstAccess::Condition => 2,
        _ => 1,
    }
}

pub(super) fn privileged(op: u16) -> bool {
    matches!(
        first_access(op),
        FirstAccess::Pmmu | FirstAccess::Save | FirstAccess::Restore(_)
    )
}

pub(super) fn restore_mode(op: u16) -> Option<Mode> {
    match first_access(op) {
        // The transfer aborts before any context can be consumed.
        FirstAccess::Restore(Mode::PostIncrement(reg)) => Some(Mode::Indirect(reg)),
        FirstAccess::Restore(mode) => Some(mode),
        _ => None,
    }
}

impl Cpu {
    pub(super) fn line_f(&mut self, op: u16) {
        let base = register_base(op);
        let extension = u32::from(self.sequencer.words[1]);
        let write =
            |offset: u32, data| BusUnit::write_request(base + offset, Size::Word, FC_CPU, data);
        let cycle = match first_access(op) {
            FirstAccess::Invalid | FirstAccess::Pmmu => {
                let pc = self.pending.instruction_address;
                self.take_exception(Vector::LINE_F, Frame::Short, pc, pc);
                return;
            }
            FirstAccess::Command => write(0x0a, extension),
            FirstAccess::Condition => write(0x0e, extension),
            FirstAccess::Branch => write(0x0e, u32::from(op)),
            FirstAccess::Save => BusUnit::read_request(base + 4, Size::Word, FC_CPU),
            FirstAccess::Restore(_) if self.sequencer.mode_field == EXECUTE => {
                self.read_operand(
                    self.sequencer.address,
                    Size::Word,
                    self.operand_space(op),
                    READ_OPERAND,
                );
                return;
            }
            FirstAccess::Restore(_) => write(6, self.sequencer.operand),
        };
        self.start_unanswered_cycle(cycle);
    }

    /// CPU-space pins during a cycle that ends in BERR on this board.
    /// Unlike a waiting transfer this has no device to grant it. In
    /// particular a command write must never reach RAM at the same address.
    #[must_use]
    pub fn unanswered_cpu_cycle(&self) -> Option<Transfer> {
        let step = &self.sequencer;
        if step.place != PLACE_DISPATCH {
            return None;
        }
        if step.mode_field == RESUME_RESPONSE {
            let base = register_base(step.words[0]);
            let mut read = BusUnit::read_request(base, Size::Word, FC_CPU);
            read.clocks_left = step.clocks_left;
            return Some(read);
        }
        if !matches!(step.mode_field, CPU_READ_BERR | CPU_WRITE_BERR) {
            return None;
        }
        Some(Transfer {
            address: step.address,
            write: step.mode_field == CPU_WRITE_BERR,
            data: step.operand,
            function_code: FC_CPU,
            size: step.size,
            bytes_left: step.size,
            clocks_left: step.clocks_left,
            ..Transfer::default()
        })
    }

    pub(super) fn start_unanswered_cycle(&mut self, cycle: Transfer) {
        let step = &mut self.sequencer;
        step.mode_field = if cycle.write {
            CPU_WRITE_BERR
        } else {
            CPU_READ_BERR
        };
        step.address = cycle.address;
        step.operand = cycle.data;
        step.size = cycle.size;
        step.clocks_left = cycle.clocks_left;
    }

    pub(super) fn tick_unanswered_cycle(&mut self) {
        self.sequencer.clocks_left = self.sequencer.clocks_left.saturating_sub(1);
        if self.sequencer.clocks_left == 0 {
            if self.sequencer.mode_field == RESUME_RESPONSE {
                self.response_bus_error(register_base(self.sequencer.words[0]));
                return;
            }
            let pc = self.pending.instruction_address;
            let vector = if self.sequencer.address >> 16 == 1 {
                Vector::FORMAT_ERROR
            } else {
                Vector::LINE_F
            };
            self.take_exception(vector, Frame::Short, pc, pc);
        }
    }
}
