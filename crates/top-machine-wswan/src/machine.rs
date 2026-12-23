// SPDX-License-Identifier: MPL-2.0
//! Processor and board together, run by lines.

use alloc::boxed::Box;

use top_v30mz::{Chip, Cpu};
use top_wswan::{model::Model, timing};

use crate::board::Board;

/// A powered machine.
pub struct Machine {
    pub cpu: Cpu,
    pub board: Board,
    /// Processor clocks already consumed of the current line: an instruction
    /// that crosses a line boundary carries its remainder into the next line.
    pub line_clock: u32,
}

impl Machine {
    /// Power on with a cartridge. Without a boot ROM image the processor
    /// starts at the reset vector inside the cartridge; the documented state
    /// the boot ROM leaves is not applied yet (plan decision D6).
    #[must_use]
    pub fn new(
        model: Model,
        rom: Box<[u8]>,
        save_bytes: usize,
        boot_rom: Option<Box<[u8]>>,
    ) -> Self {
        let chip = match model {
            Model::Aswan => Chip::Aswan,
            Model::Sphinx | Model::Sphinx2 => Chip::Sphinx,
        };
        Self {
            cpu: Cpu::new(chip),
            board: Board::new(model, rom, save_bytes, boot_rom),
            line_clock: 0,
        }
    }

    /// Run the processor to the end of the current line, then apply the
    /// events of the next line's start.
    pub fn run_line(&mut self) {
        while self.line_clock < timing::CLOCKS_PER_LINE {
            let irq = self.board.interrupt_line();
            let step = self.cpu.step(&mut self.board, irq);
            self.line_clock += step.clocks;
        }
        self.line_clock -= timing::CLOCKS_PER_LINE;
        self.board.begin_line();
    }

    /// Run one frame of 159 lines.
    pub fn run_frame(&mut self) {
        for _ in 0..timing::LINES_PER_FRAME {
            self.run_line();
        }
    }
}
