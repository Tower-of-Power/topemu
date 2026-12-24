// SPDX-License-Identifier: MPL-2.0
//! Processor and board together, run by lines.

use alloc::boxed::Box;

use top_v30mz::{Chip, Cpu};
use top_wswan::{model::Model, timing};

use crate::{Cartridge, board::Board, boot};

/// A powered machine.
pub struct Machine {
    pub cpu: Cpu,
    pub board: Board,
    /// Processor clocks already consumed of the current line: an instruction
    /// that crosses a line boundary carries its remainder into the next line.
    pub line_clock: u32,
}

impl Machine {
    /// Power on with a cartridge. Without a boot ROM image the machine starts
    /// at the reset vector inside the cartridge, in the state the boot ROM
    /// leaves ([`crate::boot`]).
    #[must_use]
    pub fn new(model: Model, cartridge: Cartridge, boot_rom: Option<Box<[u8]>>) -> Self {
        let chip = match model {
            Model::Aswan => Chip::Aswan,
            Model::Sphinx | Model::Sphinx2 => Chip::Sphinx,
        };
        let mut cpu = Cpu::new(chip);
        let board = Board::new(model, cartridge, boot_rom);
        if board.boot_rom.is_none() {
            cpu.regs = boot::leave_registers(&board);
        }
        Self {
            cpu,
            board,
            line_clock: 0,
        }
    }

    /// Run one processor step and let its clocks pass for the board.
    pub fn step(&mut self) {
        self.board.step_clock = self.line_clock;
        let irq = self.board.interrupt_line();
        let step = self.cpu.step(&mut self.board, irq);
        let before = self.line_clock;
        self.line_clock += step.clocks;
        self.board.advance(step.clocks);
        if before < timing::HBLANK_CLOCK && self.line_clock >= timing::HBLANK_CLOCK {
            self.board.horizontal_blank();
        }
    }

    /// Leave a line whose clocks have run. A step longer than a line, such as
    /// a DMA transfer, is already past the events of the next one.
    pub fn next_line(&mut self) {
        self.line_clock -= timing::CLOCKS_PER_LINE;
        self.board.begin_line();
        if self.line_clock >= timing::HBLANK_CLOCK {
            self.board.horizontal_blank();
        }
    }

    /// Run the processor to the end of the current line, then apply the
    /// events of the next line's start.
    pub fn run_line(&mut self) {
        while self.line_clock < timing::CLOCKS_PER_LINE {
            self.step();
        }
        self.next_line();
    }

    /// Run to the next start of line 0: 159 lines, unless the program changed
    /// the last line (port `0x16`). The sound samples of the frame before are
    /// dropped.
    pub fn run_frame(&mut self) {
        self.board.sound.clear_samples();
        loop {
            self.run_line();
            if self.board.line == 0 {
                break;
            }
        }
    }
}
