// SPDX-License-Identifier: MPL-2.0
//! Processor and board together, run by lines.

use alloc::boxed::Box;

use top_v30mz::{Chip, Cpu};
use top_wswan::{
    model::Model,
    timing,
    video::{LINE_DOTS, compose_line, line::RAM_BYTES},
};

use crate::board::Board;

/// A powered machine.
pub struct Machine {
    pub cpu: Cpu,
    pub board: Board,
    /// Processor clocks already consumed of the current line: an instruction
    /// that crosses a line boundary carries its remainder into the next line.
    pub line_clock: u32,
    /// The picture: 144 lines of 224 dots, top line first. Each value is a
    /// 4-bit shade in mono mode or a 12-bit colour word otherwise; turning
    /// either into light is the presentation's work (plan decision D10).
    pub frame: Box<[u16]>,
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
            frame: alloc::vec![0; LINE_DOTS * timing::VISIBLE_LINES as usize].into_boxed_slice(),
        }
    }

    /// Run one processor step and let its clocks pass for the board.
    pub fn step(&mut self) {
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

    /// Run the processor to the end of the current line, draw the line, then
    /// apply the events of the next line's start.
    pub fn run_line(&mut self) {
        while self.line_clock < timing::CLOCKS_PER_LINE {
            self.step();
        }
        self.draw_line();
        self.next_line();
    }

    /// Compose the current line into the picture from the registers as they
    /// stand at the end of the line's clocks (quirk 5 of the crate header).
    fn draw_line(&mut self) {
        let line = self.board.line;
        if u32::from(line) >= timing::VISIBLE_LINES {
            return;
        }
        let start = usize::from(line) * LINE_DOTS;
        let Ok(ram) = <&[u8; RAM_BYTES]>::try_from(&*self.board.ram) else {
            return;
        };
        let Ok(out) = <&mut [u16; LINE_DOTS]>::try_from(&mut self.frame[start..start + LINE_DOTS])
        else {
            return;
        };
        compose_line(
            &self.board.video_registers(),
            self.board.video_mode(),
            ram,
            &self.board.sprite_table,
            line,
            out,
        );
    }

    /// Run to the next start of line 0: 159 lines, unless the program changed
    /// the last line (port `0x16`).
    pub fn run_frame(&mut self) {
        loop {
            self.run_line();
            if self.board.line == 0 {
                break;
            }
        }
    }
}
