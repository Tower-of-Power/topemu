// SPDX-License-Identifier: MPL-2.0
//! SVP cartridge and SSP1601. IROM is supplied separately when available.
#![no_std]
#![forbid(unsafe_code)]

extern crate alloc;

use alloc::borrow::Cow;

mod board;
mod dsp;
mod state;

#[cfg(test)]
mod spec_rows;
#[cfg(test)]
mod tests;

use top_bus::CycleKind;
use top_state::{MemBlock, MemClass, MemId};
use top_time::Time;

pub use board::HostResponse;
pub use state::Scalars;
use state::{Phase, Pipeline};

/// Nominal PAL-derived clock hypothesis, one DSP clock per seven MD ticks.
pub const DSP_TICKS: u64 = 7;
pub const IROM_BYTES: usize = 2048;

/// HACK-0021: deterministic SSP clock enhancement, relative to `DSP_TICKS`.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
#[repr(u8)]
pub enum ClockMultiplier {
    #[default]
    Hardware = 2,
    OneAndHalf = 3,
    Double = 4,
    Triple = 6,
    Quadruple = 8,
}

impl ClockMultiplier {
    /// Clock edges are `ceil(k * 14 / multiplier_in_halves)` MD ticks.
    /// The absolute tick encodes the fractional phase, including on restore.
    /// Hardware retains the original origin-relative seven-tick cadence.
    pub(crate) const fn after(self, at: u64) -> u64 {
        if matches!(self, Self::Hardware) {
            return at.saturating_add(DSP_TICKS);
        }
        let halves = self as u64;
        let remaining = 14 - (at % 14 * halves) % 14;
        at.saturating_add(remaining.div_ceil(halves))
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Halt {
    ExactWord,
    LowNibble,
    Ignore,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum PmcReadback {
    RotateWord,
    DuplicateMiddleNibble,
    SwapByteNibbles,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ConditionZero {
    Never,
    Always,
    Unresolved,
}

/// Explicit choices for unresolved hardware behavior. Record these choices
/// and both media identities in the composition's machine identity.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
#[allow(clippy::struct_excessive_bools)] // Independent hardware hypotheses.
pub struct Config {
    pub clock_multiplier: ClockMultiplier,
    pub halt: Halt,
    pub pmc_readback: PmcReadback,
    /// Condition selector 0 when F=1. F=0 always passes. The baseline
    /// follows HF's tentative hardware reading and F (always); ares uses
    /// never (U-0191).
    pub condition_zero: ConditionZero,
    /// Permit direct storage in r3/r7 (short indirection is unaffected).
    pub direct_short_storage: bool,
    /// Use RB=0 short addressing even when RB is nonzero. Otherwise surface
    /// an unresolved instruction for those addressing forms.
    pub ignore_rb: bool,
    /// Apply the RPL window on first-indirect stores.
    pub store_rpl: bool,
    /// Interpret upper-only stores as wired into the host DRAM interface.
    pub host_upper_dram_write: bool,
    /// Preserve the bus-side bit when a PM cursor crosses a 20-bit boundary.
    pub preserve_pm_bus_bit: bool,
    /// Expose IRAM to programmable reads as well as writes.
    pub pm_iram_reads: bool,
    /// Apply raster stepping to DRAM reads as well as writes.
    pub pm_raster_reads: bool,

    /// Use either ST output for EXT0–3 instead of the split-pin baseline.
    pub either_pm_pin: bool,
    /// Use suppression instead of saturation on protected ADD/SUB overflow.
    pub suppress_overflow: bool,
    /// Programmable ordinary step 7 instead of the fixed 128-word model.
    pub custom_step: bool,
    /// Apply the delayed DMA source response to the cell aliases.
    pub dma_cells: bool,
    /// Retain board state and RAM on RESET. Cold construction always zeros RAM.
    pub retain_on_reset: bool,
    /// Set from the supplied media by the constructor. Determines the
    /// valid pipeline durations for the HACK-0010 program mapping.
    pub cartridge_boot: bool,
}

impl Config {
    pub const BASELINE: Self = Self {
        clock_multiplier: ClockMultiplier::Hardware,
        halt: Halt::ExactWord,
        pmc_readback: PmcReadback::RotateWord,
        condition_zero: ConditionZero::Always,
        direct_short_storage: false,
        ignore_rb: false,
        store_rpl: true,
        host_upper_dram_write: true,
        preserve_pm_bus_bit: false,
        pm_iram_reads: true,
        pm_raster_reads: false,

        either_pm_pin: false,
        suppress_overflow: true,
        custom_step: false,
        dma_cells: false,
        retain_on_reset: true,
        cartridge_boot: false,
    };
}

/// Physical cartridge resource presented to the composition for arbitration.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Resource {
    Rom,
    /// A cartridge program read in the missing internal ROM overlay.
    RomOverlay,
    Dram,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Request {
    pub resource: Resource,
    pub kind: CycleKind,
    pub word: u32,
    pub data: u16,
    pub at: Time,
}

/// Result of servicing one nominal DSP edge.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Event {
    /// The next edge was outside the exclusive bound or time is exhausted.
    Outside,
    /// Clock or pipeline progress without instruction retirement.
    Running,
    Halted,
    Waiting(Request),
    Reset,
    Interrupt(u8),
    MissingIrom {
        address: u16,
        kind: CycleKind,
    },
    Instruction {
        opcode: u16,
        slots: u8,
    },
    /// Canonically unallocated opcode or operand with unresolved semantics.
    Unresolved(u16),
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct InvalidIrom;

pub struct Svp<'a> {
    config: Config,
    rom: Cow<'a, [u8]>,
    irom: Option<Cow<'a, [u8; IROM_BYTES]>>,
    s: Scalars,
    data: MemBlock,
    iram: MemBlock,
    dram: MemBlock,
}

impl<'a> Svp<'a> {
    /// Origin is an MD reference tick. The first DSP effect can occur one
    /// clock later (at hardware speed), or at the next accelerated grid
    /// edge. Both media images use big-endian words.
    ///
    /// # Errors
    /// Returns an error if the IROM image length is incorrect.
    pub fn new(
        config: Config,
        rom: &'a [u8],
        irom: &'a [u8],
        path: [u8; 4],
        origin: u64,
    ) -> Result<Self, InvalidIrom> {
        let irom: &[u8; IROM_BYTES] = irom.try_into().map_err(|_| InvalidIrom)?;
        Ok(Self::with_media(
            config,
            Cow::Borrowed(rom),
            Some(Cow::Borrowed(irom)),
            path,
            origin,
        ))
    }

    /// Supplies owned immutable media to a machine which owns its devices.
    #[must_use]
    pub fn owned(
        config: Config,
        rom: alloc::vec::Vec<u8>,
        irom: [u8; IROM_BYTES],
        path: [u8; 4],
        origin: u64,
    ) -> Svp<'static> {
        Svp::with_media(
            config,
            Cow::Owned(rom),
            Some(Cow::Owned(irom)),
            path,
            origin,
        )
    }

    /// Selects the HACK-0010 reset path without supplying internal ROM data.
    #[must_use]
    pub fn without_irom(
        config: Config,
        rom: alloc::vec::Vec<u8>,
        path: [u8; 4],
        origin: u64,
    ) -> Svp<'static> {
        Svp::with_media(config, Cow::Owned(rom), None, path, origin)
    }

    #[must_use]
    pub const fn using_cartridge_boot(&self) -> bool {
        self.irom.is_none()
    }

    fn with_media(
        config: Config,
        rom: Cow<'a, [u8]>,
        irom: Option<Cow<'a, [u8; IROM_BYTES]>>,
        path: [u8; 4],
        origin: u64,
    ) -> Self {
        let ram = |key, bytes| MemBlock::new(MemId { path, key }, MemClass::Volatile, bytes);
        Self {
            config: Config {
                cartridge_boot: irom.is_none(),
                ..config
            },
            rom,
            irom,
            s: Scalars::power(config.clock_multiplier.after(origin)),
            data: ram(1, 1024),
            iram: ram(2, 2048),
            dram: ram(3, 131_072),
        }
    }

    #[must_use]
    pub const fn next_edge(&self) -> Time {
        Time::md(self.s.next)
    }

    #[must_use]
    pub const fn scalar_seed(origin: u64) -> Scalars {
        Scalars::power(origin.saturating_add(DSP_TICKS))
    }

    #[must_use]
    pub const fn scalars(&self) -> Scalars {
        self.s
    }

    /// Assert RESET before the next DSP edge. The supplied IROM performs
    /// the boot routine after the vector fetch.
    pub fn reset(&mut self) {
        if self.config.retain_on_reset {
            self.s.st &= !dsp::IE;
            self.s.pending = 0;
            self.s.halted = false;
            self.s.halt_word = 0;
            self.s.pipe = Pipeline::at(Phase::Reset);
        } else {
            self.s = Scalars::power(self.s.next);
            for block in [&mut self.data, &mut self.iram, &mut self.dram] {
                let _ = block.fill(0, block.len(), 0);
            }
        }
    }

    /// Latch already-qualified interrupt edges (bits 0–2). The board
    /// source wiring and synchronization are a composition responsibility.
    pub fn interrupt(&mut self, lines: u8) {
        self.s.pending |= lines & 7;
    }

    /// Set the sampled levels used for ST readback and conditions.
    pub fn set_user_inputs(&mut self, pins: u8) {
        self.s.inputs = pins & 3;
    }
}

fn word(bytes: &[u8], index: usize) -> u16 {
    let i = index * 2;
    match bytes.get(i..i + 2) {
        Some([hi, lo]) => u16::from_be_bytes([*hi, *lo]),
        _ => 0xffff,
    }
}
