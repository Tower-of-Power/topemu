// SPDX-License-Identifier: MPL-2.0
//! Processor and board together. [`crate::run`] puts them on the kernel.

use alloc::boxed::Box;

use top_time::Time;
use top_v30mz::{Chip, Cpu};
use top_wswan::{keys::Held, model::Model, timing, video::beam};

use crate::{
    Cartridge,
    board::Board,
    boot,
    output::Output,
    state::{Parameters, Scalars},
};

/// Ticks of the machine in a processor clock (ADR-0051 §2).
pub const TICKS_PER_CLOCK: u64 = timing::CPU_DIVIDER as u64;

/// A powered machine.
pub struct Machine {
    pub cpu: Cpu,
    pub board: Board,
    pub(crate) params: Parameters,
    /// The state at power-on, for [`Self::reset`].
    cold: Box<Scalars>,
}

pub(crate) const fn chip(model: Model) -> Chip {
    match model {
        Model::Aswan => Chip::Aswan,
        Model::Sphinx | Model::Sphinx2 => Chip::Sphinx,
    }
}

impl Machine {
    /// Power on with a cartridge and the headphones in (plan decision D11).
    /// Without a boot ROM image the machine starts at the reset vector inside
    /// the cartridge, in the state the boot ROM leaves ([`crate::boot`]).
    #[must_use]
    pub fn new(model: Model, cartridge: Cartridge, boot_rom: Option<Box<[u8]>>) -> Self {
        Self::from_board(Board::new(model, cartridge, boot_rom))
    }

    pub(crate) fn from_board(mut board: Board) -> Self {
        let params = Parameters::new(board.model, &board.cartridge, board.boot_rom.as_deref());
        let mut cpu = Cpu::new(chip(board.model));
        board.sound.headphones = true;
        if board.boot_rom.is_none() {
            cpu.regs = boot::leave_registers(&board);
        }
        let cold = Box::new(Scalars::of(&cpu, &board));
        Self {
            cpu,
            board,
            params,
            cold,
        }
    }

    /// Processor clocks since power-on, at a step boundary.
    #[must_use]
    pub const fn clock(&self) -> u64 {
        self.board.clock()
    }

    /// The time of the step boundary the machine is at.
    #[must_use]
    pub const fn now(&self) -> Time {
        Time::ngp(self.clock() * TICKS_PER_CLOCK)
    }

    /// When the field before the current one ended (ADR-0051 §6).
    #[must_use]
    pub const fn field_start(&self) -> Time {
        Time::ngp(self.board.field_start * TICKS_PER_CLOCK)
    }

    /// When the last two fields ended. The second is the start of the current
    /// one, unless the machine is ahead of a cut before it.
    #[must_use]
    pub const fn field_ends(&self) -> [Time; 2] {
        [
            Time::ngp(self.board.field_before * TICKS_PER_CLOCK),
            self.field_start(),
        ]
    }

    /// Runs one step in the order of ADR-0051 §4 and returns its clocks.
    pub fn step(&mut self) -> u32 {
        self.step_with(&mut ())
    }

    /// [`Self::step`] that hands out the fields it ends.
    pub(crate) fn step_with(&mut self, output: &mut impl Output) -> u32 {
        let clocks = if self.board.transferring() {
            self.board.transfer_step()
        } else {
            let irq = self.board.interrupt_line();
            self.cpu.step(&mut self.board, irq).clocks
        };
        self.board.pass(clocks, output);
        clocks
    }

    /// Runs to the first step boundary at or after the end of the line.
    pub fn run_line(&mut self) {
        let left = timing::CLOCKS_PER_LINE - self.board.line_clock;
        let end = self.clock() + u64::from(left);
        while self.clock() < end {
            self.step();
        }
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

    /// What the player holds from now on.
    pub fn set_keys(&mut self, held: Held) {
        self.board.held = held;
    }

    /// Power off and on (ADR-0051 §4). The console's EEPROM, the save memory
    /// and the clock chip keep their contents, the player keeps the keys and
    /// the headphones, and time goes on.
    pub fn reset(&mut self) {
        let board = &mut self.board;
        board.settle_sound();
        let clock = board.clock();
        let (held, headphones) = (board.held, board.sound.headphones);
        let chip = board.cartridge.rtc.clock;
        self.cold.restore(&mut self.cpu, board);
        board.cartridge.now = clock;
        board.field_start = clock;
        board.field_before = clock;
        board.held = held;
        board.sound.headphones = headphones;
        if let Some(mut chip) = chip {
            // Power drops chip select. The retained chip is already at this
            // step, so rebase the new port before connecting it.
            chip.set_pins(false, true, true);
            board.cartridge.rtc.clock = None;
            board.cartridge.rtc.run(clock);
            board.cartridge.rtc.clock = Some(chip);
        }
        let cleared = board.ram.fill(0, board.ram.len(), 0);
        debug_assert!(cleared);
        if board.boot_rom.is_none() {
            boot::leave_ram(board);
        }
        beam::whiten(&mut board.picture, 0);
    }
}
