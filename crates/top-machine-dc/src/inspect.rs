// SPDX-License-Identifier: MPL-2.0
//! # SH-4 debugger memory views (DBG-06)
//!
//! ## Overview
//!
//! The processor resolves logical addresses on a private copy of its modules.
//! The board supplies latched values and the actual memory at the cut. No
//! read advances time, changes a request line or writes a tracked page.
//!
//! ## Address map
//!
//! | Physical range | View |
//! |---|---|
//! | `00000000..0021FFFF` | Boot and flash, subject to drive DMA (quirk 3) |
//! | `005F6800..0071000B` | Board registers and holes |
//! | `00800000..009FFFFF` | Sound memory with the main-side inhibit |
//! | `04000000`, `05000000` | Wide and narrow texture paths |
//! | `0C000000..0FFFFFFF` | Four images of main RAM |
//!
//! ## Behaviour and quirks
//!
//! 1. Code and data use their respective TLBs. A pending step already has
//!    its first word, even if its backing storage changed. (model \[1], high)
//! 2. Use the board decoder for images and byte lanes. A flash status read
//!    toggles bits on a copy. Reading the drive or AICA leaves transfers,
//!    interrupts and the monitored loop latch alone. (model \[2], high)
//! 3. An address that goes through a cache shows the content of the boot ROM
//!    during the drive's DMA too, because the processor gets it (crate note
//!    21). Each of the eight regions of the address space decides this for
//!    itself, so a view that goes from P1 into P2 shows both correctly.
//!
//! ## Known unknowns
//!
//! Open bus and reserved addresses follow U-5211, U-5283 and U-5286.
//! The debugger displays zero for a data translation fault.
//!
//! ## References
//!
//! `TopEmu` at `a26a85a13742783f953901aeb85ffaaf7246885d`
//! 1. `crates/top-sh7750/src/chip.rs:635–731,779–807`,
//!    `crates/top-sh7750/src/cpu.rs:294–321`.
//! 2. `crates/top-dc/src/map.rs:72–114`, `crates/top-dc/src/board/access.rs:128–147,190–237`,
//!    `crates/top-dc/src/flash.rs:268–286`, `crates/top-aica/src/chip.rs:121–150`,
//!    `crates/top-gdrom/src/drive.rs:360–379`.

use top_dc::{Target, decode};
use top_holly::bus_dma::Channel;
use top_holly::vram::Path;
use top_sh7750::{Disassembly, FpuMode, regs::fpscr};

use crate::Machine;

/// Size of a region of logical addresses. Whether a cache covers an address
/// changes only between regions, for the addresses that reach the boot ROM.
const REGION: u32 = 0x2000_0000;

impl Machine {
    /// Logical data bytes, up to the end of the 32-bit address space.
    pub fn peek_sh4(&self, address: u32, out: &mut [u8]) {
        let processor = self.processor();
        let (mut start, mut rest) = (address, out);
        while !rest.is_empty() {
            let room = (REGION - start % REGION) as usize;
            let (part, after) = rest.split_at_mut(room.min(rest.len()));
            let cached = processor.on_chip.cached_read(start);
            processor.peek_data(start, part, |at| self.peek_board(at, cached));
            let Some(next) = (start | (REGION - 1)).checked_add(1) else {
                return;
            };
            (start, rest) = (next, after);
        }
    }

    /// The word at a logical instruction address, if accessible.
    #[must_use]
    pub fn sh4_opcode(&self, pc: u32) -> Option<u16> {
        let processor = self.processor();
        let cached = processor.on_chip.cached_fetch(pc);
        processor.peek_instruction(pc, |at| {
            u16::from_le_bytes([self.peek_board(at, cached), self.peek_board(at + 1, cached)])
        })
    }

    /// Physical main-RAM byte offset of a logical instruction address, if
    /// accessible and mapped into main RAM without changing TLB state.
    #[must_use]
    pub fn sh4_main_ram_pc(&self, pc: u32) -> Option<u32> {
        let external = self.processor().peek_instruction_address(pc)?;
        match decode(external) {
            Target::MainRam(offset) => Some(offset),
            _ => None,
        }
    }

    /// Interpret a word with the FPU mode at this cut.
    #[must_use]
    pub fn sh4_instruction(&self, address: u32, word: u16) -> Disassembly {
        let fpscr = self.processor().cpu.regs.fpscr;
        Disassembly {
            address,
            word,
            mode: FpuMode {
                double: fpscr & fpscr::PR != 0,
                pair: fpscr & fpscr::SZ != 0,
            },
        }
    }

    /// A byte of the board. `cached` says that the access goes through a cache.
    fn peek_board(&self, address: u32, cached: bool) -> u8 {
        let board = self.board();
        let shut = board.bus_dma.busy(Channel::Drive);
        match decode(address) {
            Target::MainRam(at) => self.main_memory()[at as usize],
            Target::Texture64(at) => self.texture_memory()[Path::Wide.place(at)],
            Target::Texture32(at) => self.texture_memory()[Path::Narrow.place(at)],
            Target::SoundRam(at) => board.sound.read_memory(at, self.sound_memory()),
            Target::BootRom(at) if cached || !shut => self.console.memory.boot[at as usize],
            Target::BootRom(_) | Target::Flash(_) if shut => 0,
            Target::Flash(at) => {
                let mut flash = board.flash;
                flash.read(board.now, at, self.flash())
            }
            target => board.peek_register(target).to_le_bytes()[address as usize & 3],
        }
    }
}
