// SPDX-License-Identifier: MPL-2.0
//! Inspection without side effects, debugger events and stops.
//!
//! # Events
//!
//! The Z80A is master [`CPU`](crate::board::CPU). Its events have the tick at
//! which they happen on the board:
//!
//! - `Insn` when an instruction starts, before its first fetch.
//! - `Before` when a bus cycle starts, and `After` when the byte moves.
//! - A stack boundary at the end of each instruction and interrupt entry, for
//!   an observer that asks for them. It says whether that was a call or a
//!   return.
//!
//! A cut is exclusive, so a stop at an instruction leaves it not started. When
//! the instruction before ends with a memory or port cycle, its last byte
//! moves at the tick where the next one starts. The cut is then one tick
//! later: the next instruction has asked for its first fetch, and has changed
//! nothing yet. A stop at an access that moved its byte is one tick after it.
//!
//! A port address has all 16 bits of the bus. The board decodes the low eight.

use alloc::vec::Vec;

use top_bus::{Observer, av::Retain};
use top_coleco::memory::{self, Region};
use top_core::{
    Execution, Inspect, Rewind, RuleMatch, RunFault,
    run::{Pass, StopPlan},
};
use top_time::Time;

use crate::{
    Board, Cartridge, Coleco, ControllerMode, ControllerPort, Machine, board::ONE_SHOT_TICKS,
    output::Batches, run::valid_cut,
};

pub use top_z80::{DebugPokeError, DebugRegister, Registers};

#[allow(clippy::cast_possible_truncation)] // Four.
const ACTIVISION_BANKS: u8 = top_coleco::cart::ACTIVISION_BANKS as u8;

/// A memory of the console.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Storage {
    /// The 1 KiB of the console.
    Ram,
    /// The 32 KiB of the Super Game Module.
    ModuleRam,
    /// The 16 KiB behind the video chip.
    Video,
    /// The whole cartridge image.
    Cartridge,
}

impl Board {
    /// The byte a memory read would get, without its side effects. `None`
    /// where nothing drives the bus.
    #[must_use]
    pub fn peek_memory(&self, address: u16) -> Option<u8> {
        match self.decode(address) {
            Region::Firmware(offset) => Some(self.memory().firmware(offset)),
            Region::Ram(offset) => Some(self.memory().read_ram(offset)),
            Region::Expansion(_) => None,
            Region::ModuleRam(address) => self.module().map(|module| module.read_ram(address)),
            Region::Cartridge(address) => {
                let byte = self.cartridge().peek(address)?;
                if address == top_coleco::cart::Activision::EEPROM_READ
                    && let Some(data) = self.eeprom_line()
                {
                    return Some((byte & 0xfe) | u8::from(data));
                }
                Some(byte)
            }
        }
    }

    fn decode(&self, address: u16) -> Region {
        memory::decode(
            address,
            self.module().map(top_coleco::sgm::SuperGameModule::state),
        )
    }

    /// The RAM byte that answers at an address.
    #[must_use]
    pub fn ram_at(&self, address: u16) -> Option<(Storage, usize)> {
        match self.decode(address) {
            Region::Ram(offset) => Some((Storage::Ram, offset.into())),
            Region::ModuleRam(address) => Some((Storage::ModuleRam, address.into())),
            Region::Firmware(_) | Region::Expansion(_) | Region::Cartridge(_) => None,
        }
    }

    /// Bank that the cartridge shows at `$C000-$FFFF`, and how many it has.
    /// `None` for a board without banks.
    #[must_use]
    pub const fn cartridge_bank(&self) -> Option<(u8, u8)> {
        match self.cartridge() {
            Cartridge::Empty | Cartridge::Standard(_) => None,
            Cartridge::MegaCart(board) => Some((board.state().bank(), board.banks())),
            Cartridge::Activision(board) => Some((board.state().bank(), ACTIVISION_BANKS)),
        }
    }

    /// The byte a read of a connector would get at a tick with the
    /// controllers switched to `mode`.
    #[must_use]
    pub fn controller_byte(&self, port: ControllerPort, mode: ControllerMode, tick: u64) -> u8 {
        self.controllers()
            .lines(port, mode)
            .byte(self.one_shot(port, tick))
    }

    /// Whether the one-shot of a connector holds D7 high at a tick.
    #[must_use]
    pub fn one_shot(&self, port: ControllerPort, tick: u64) -> bool {
        self.fired(port)
            .is_some_and(|fired| tick < fired.saturating_add(ONE_SHOT_TICKS))
    }

    /// Selected register and registers of the module's sound chip.
    #[must_use]
    pub fn module_sound_registers(&self) -> Option<(u8, [u8; 16])> {
        let chip = self.module_chip()?.snapshot();
        Some((chip.selector, chip.regs))
    }

    /// The bytes of a memory. `None` when it is not fitted.
    #[must_use]
    pub fn storage(&self, storage: Storage) -> Option<&[u8]> {
        match storage {
            Storage::Ram => Some(self.memory().ram().bytes()),
            Storage::ModuleRam => Some(self.module()?.ram().bytes()),
            Storage::Video => Some(self.video().vram()),
            Storage::Cartridge => self.cartridge().rom(),
        }
    }
}

impl Machine {
    /// Whether the reset button holds the reset line.
    #[must_use]
    pub const fn reset_held(&self) -> bool {
        self.reset.held()
    }
}

/// The board's part of the kernel's stoppable driver.
pub(crate) struct Stops<'a, S> {
    pub(crate) sink: &'a mut S,
}

impl<O, R, S> StopPlan<Coleco, O, R> for Stops<'_, S>
where
    O: Observer<Reason = Vec<RuleMatch<R>>> + Rewind,
    S: Retain,
{
    type OutputMark = S::Mark;

    fn mark_output(&mut self) -> S::Mark {
        self.sink.mark()
    }

    fn rewind_output(&mut self, mark: &S::Mark) {
        self.sink.resume(*mark);
    }

    fn execute(
        &mut self,
        machine: &mut Machine,
        run: &mut Execution<'_, Inspect<O>>,
        _: Time,
        _: Time,
    ) -> Result<(), (Time, RunFault)> {
        if run.pass() == Pass::Ties {
            machine.advance(run, &mut ());
        } else {
            let mut batches = Batches::new(self.sink);
            machine.advance(run, &mut batches);
            batches.finish();
        }
        Ok(())
    }

    fn equality_target(&self, _: &Machine, cut: Time) -> Option<Time> {
        let next = Time::md(cut.edge + 1);
        valid_cut(next).then_some(next)
    }
}
