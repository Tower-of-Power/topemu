// SPDX-License-Identifier: MPL-2.0
//! Supercharger fast load on the console (cartridge specification note 20,
//! issue #1098).
//!
//! The cartridge side, which needs no console, lives in
//! `top_a2600::cart::fastload` and the Supercharger board. This module finds
//! the instruction boundary where the BIOS loader would start, lets the board
//! stand in for the loader and its tape, and finishes the handoff on the chips
//! the board does not own: RIOT RAM and timer, the TIA and its audio, and the
//! 6507.
//!
//! A fast load happens only for a Supercharger on an NTSC console with the
//! option on. The loop that checks for it is a separate copy of the render
//! loop, chosen once per run, so no other console executes the check.
//!
//! Choices this module makes where note 20 leaves room, each recorded in the
//! unknown that owns it:
//!
//! - The RIOT timer runs the 64-cycle divider with `INTIM` $0A and 31 cycles
//!   left, the values the note cites (U-3101).
//! - The TIA registers are zeroed in one instant at the boundary, so every
//!   position reset lands on the beam position of that instant (U-3101).
//! - The accumulator is a byte of the session seed for the load that ran
//!   (U-3103). N, Z and C are left to the stub's compare.
//! - A multi-load keeps D as the guest had it. The note's reading that the
//!   loader needs D clear (medium) is not enforced.

use top_6502::{AccessKind, DebugRegister};
use top_state::file::PowerOn;

use super::cart::fastload::{self, Trigger};
use super::{Machine, Scheme, VideoStandard};

/// Path of the seed byte the accumulator takes.
const SEED_PATH: [u8; 4] = [10, 0, 0, 0];
/// A write to the 64-cycle timer register of $0B, then 34 CPU cycles: the first
/// counts it down to $0A and the other 33 leave 31 cycles of the 64 in the
/// interval.
const TIMER_WRITE: u16 = 0x296;
const TIMER_LOAD: u8 = 0x0b;
const TIMER_CYCLES: u32 = 34;
/// 6507 status bits.
const FLAG_V: u8 = 0x40;
const FLAG_D: u8 = 0x08;
const FLAG_I: u8 = 0x04;

impl Machine {
    /// Whether this console runs the fast load at all. The option is for a
    /// Supercharger and for the NTSC BIOS the note was written from.
    pub(super) const fn fast_load_armed(&self) -> bool {
        let config = &self.parameters.config;
        config.fast_tape_load
            && matches!(config.scheme, Scheme::Ar)
            && matches!(config.standard, VideoStandard::Ntsc)
    }

    /// The trigger the next opcode fetch makes, once the previous cycle has
    /// retired and before the fetch is granted. Nothing is due while the 6507
    /// is mid-instruction, in a reset or interrupt entry, held by WSYNC, or has
    /// a TIA write in flight: the real loader then runs.
    pub(super) fn fast_load_trigger(&self) -> Option<Trigger> {
        if !self.cpu.debug_between_instructions()
            || self.tia.timing.held()
            || self.board.tia_write.is_some()
        {
            return None;
        }
        let request = self.cpu.proposal()?;
        if request.kind != AccessKind::Opcode {
            return None;
        }
        self.cart.fast_load_trigger(request.pin_address)
    }

    /// Hand the game the state a finished load leaves, or leave the machine
    /// as it is when the cartridge declines the request. `at` is the tick of
    /// the boundary, with the TIA and its audio already run up to it.
    pub(super) fn fast_load(&mut self, trigger: Trigger, at: u64) {
        let config = self.parameters.config;
        let (entry, wanted) = {
            let ram = self.riot.ram.bytes();
            (ram[fastload::CONTROL_AT], ram[fastload::WANTED_AT])
        };
        let Ok(done) = self
            .cart
            .fast_load(trigger, wanted, entry, at, config.ticks_per_second())
        else {
            return;
        };

        let mut ram = [0; top_riot::RAM_LEN];
        ram.copy_from_slice(self.riot.ram.bytes());
        fastload::riot_ram(&mut ram, trigger, done.control, done.header.execution);
        assert!(self.riot.ram.write(0, &ram));

        self.riot.write(TIMER_WRITE, TIMER_LOAD);
        let pins = self.ports.digital();
        for _ in 0..TIMER_CYCLES {
            self.riot.clock(pins);
        }

        self.tia.zero_registers(config.revision);
        self.sound.chip.zero_registers();

        let status = self.cpu.registers().p;
        let status = match trigger {
            // The power-on path executes CLD and SEI.
            Trigger::First => (status & !(FLAG_V | FLAG_D)) | FLAG_I,
            Trigger::Loader => status & !FLAG_V,
        };
        let seed = PowerOn {
            seed: config.seed,
            ..PowerOn::default()
        };
        let key = u16::try_from(done.index).unwrap_or(u16::MAX);
        let accumulator = seed.byte(SEED_PATH, 2, key, 0);
        for (register, value) in [
            (DebugRegister::Pc, fastload::HANDOFF_PC),
            (DebugRegister::A, u16::from(accumulator)),
            (DebugRegister::X, u16::from(fastload::HANDOFF_X)),
            (DebugRegister::Y, u16::from(fastload::HANDOFF_Y)),
            (DebugRegister::S, u16::from(fastload::HANDOFF_S)),
            (DebugRegister::P, u16::from(status)),
        ] {
            self.cpu
                .debug_poke(register, u32::from(value))
                .expect("the 6507 stands between instructions at a fast load");
        }
    }
}
