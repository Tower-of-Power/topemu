// SPDX-License-Identifier: MPL-2.0
//! # Philips SCC68070 microprocessor
//!
//! ## Used in
//!
//! Philips CD-i players (every Philips board generation up to Mono-IV). Not
//! wired into a machine yet.
//!
//! ## Overview
//!
//! The SCC68070 runs MC68000 object code on the MC68000 programming model
//! (eight data and eight address registers, two stack pointers, PC, SR) and
//! adds an MMU, a UART, an I²C interface, three timers, two DMA channels and
//! an interrupt controller on the chip. Official \[1] §5.1–5.2, §6.
//!
//! This crate models what the chip has around the processor. The processor
//! itself is the machine's `top-m68000`, and the points where the two differ
//! are listed under "Needs the 68070 profile". The areas at a glance:
//!
//! | Area | MC68000 | SCC68070 | Module |
//! |---|---|---|---|
//! | Instruction times | 4 clocks for the shortest | 7 clocks for the shortest; own table | [`timing`] |
//! | Exception frame | 3 words, 7 for group 0 | 4 words with a format word; 17 for bus and address error | [`frame`] |
//! | `RTE` | pops 3 words | reads the format; unknown format raises vector 14 | [`frame`] |
//! | Bus error | not restartable | the long frame allows a rerun | [`frame`] |
//! | Address space | 24-bit | 32-bit internal, 16 MB external; on-chip space at bits 31–30 = `10` in supervisor mode | [`map`] |
//! | Interrupts | three encoded lines | decoded pins, latched inputs, programmable on-chip levels | [`interrupts`] |
//! | On-chip devices | none | timer, UART, I²C, DMA, MMU | [`timer`], [`serial`], [`dma`] |
//!
//! ## What this crate holds today
//!
//! The on-chip address decode and the on-chip register files with their
//! documented side effects, all as saved state. [`frame`], [`timing`] and
//! [`decode`] state the processor differences as constants and pure
//! functions; nothing executes them.
//!
//! ## Needs the 68070 profile
//!
//! The machine starts with plain MC68000 behaviour. Each line below is a
//! known difference that a processor profile in `top-m68000` has to supply.
//! All are official \[1] unless marked.
//!
//! | # | Difference | Source |
//! |---|---|---|
//! | P1 | Every exception except bus and address error pushes four words: SR, PC, and a format word `vector * 4` with format `0` | \[1] §5.9, Fig. 14; [`frame`] |
//! | P2 | Bus and address error push 17 words with format `F` and the special status word, not the MC68000's seven | \[1] §5.10, Fig. 14, Table 4; [`frame`]; internal words [U-4600] |
//! | P3 | `RTE` reads the format word: `0` pops 4 words, `F` pops 17, any other raises vector 14 | \[1] §5.9; [`frame`] |
//! | P4 | `RTE` from format `F` reruns the faulted cycle unless bit 15 of the status word is set | \[1] §5.10; [`frame`] |
//! | P5 | `BERR` with `HALT` reruns a cycle without an exception | \[1] §5.6, §5.10; [`frame`] quirk 4 |
//! | P6 | Own clock count per instruction and addressing mode; 7 clocks for the shortest instruction, constant `MULS`, `MULU` and `DIVU` | \[1] Tables 11–23; [`timing`]; gaps [U-4603] |
//! | P7 | Own exception times: interrupt 65, `TRAP` 52, illegal, privilege and trace 55, address error 158, zero divide 64 + EA | \[1] Tables 11–23; [`timing`] |
//! | P8 | `CLR` to memory does not read first | inferred from its time in \[1]; [`timing`] |
//! | P9 | One clock more per external bus cycle while the MMU is enabled | \[1]; [`timing`] quirk 1 |
//! | P10 | `RESET` takes 154 clocks, holds the pin for 146, and resets the on-chip devices | \[1] §5.9; [`timing`] |
//! | P11 | 32-bit addresses inside the chip: bits 31–30 = `10` in supervisor mode select the on-chip devices, so the upper byte of an address must reach the bus owner | \[1] §5.12; [`map`] |
//! | P12 | Autovectors of the external pins are 25–31 as on the MC68000, but on-chip sources use `56 + level` without an external acknowledge cycle | \[1] §5.7; [`interrupts`] |
//!
//! Not known: where the bus cycles sit inside an instruction's time
//! ([U-4601]) and whether `MOVE` from SR is privileged ([U-4602]). No
//! difference was found in instruction results, flags, vector numbers below
//! 56 other than 14, or the encodings; the specification claims object code
//! compatibility (\[1] §6).
//!
//! ## Behaviour and quirks
//!
//! 1. **Reset.** The supervisor stack pointer is loaded from address 0 and
//!    the PC from address 4, the interrupt mask is set to 7 and the MMU is
//!    disabled. The `RESET` instruction also resets the on-chip peripherals.
//!    Official \[1] §5.9.
//! 2. **No vector base register.** None is listed, and no function code
//!    registers or added instructions. Inferred from their absence.
//! 3. **`MOVE` from SR.** Listed as an ordinary instruction; nothing read
//!    marks it privileged ([U-4602]).
//! 4. **Status register.** The implemented bits are the MC68000's: trace,
//!    supervisor, three mask bits and five condition codes.
//! 5. **On-chip requests.** In [`Peripherals`] a device condition latches a
//!    pending bit in the interrupt controller. Whether a condition that is
//!    still true latches again after a pending reset is part of [U-4604];
//!    here it does, at the next refresh.
//!
//! ## Known unknowns
//!
//! - [U-4600]: long frame internal words, `RW` polarity.
//! - [U-4601]: bus cycle positions inside an instruction.
//! - [U-4602]: privilege of `MOVE` from SR.
//! - [U-4603]: gaps in the time table.
//! - [U-4604]: spurious interrupt on a level change.
//! - [U-4606]: UART external clock source on CD-i boards.
//! - [U-4607]: I²C clock base.
//! - [U-4608]: mirrors and holes of the on-chip space.
//!
//! ## References
//!
//! - \[1] Philips Semiconductors, *SCC68070 Product specification*, April
//!   1993 (103 pages), distributed in <https://icdia.co.uk/docs/scc68070.zip>.
//! - \[2] Philips, *SCC68070* advance data, November 1985.
//! - Project research note: `docs/research/cdi/scc68070.md`.
//!
//! [U-4600]: ../../../docs/unknowns/U-4600-cdi-scc68070-long-frame-internals.md
//! [U-4601]: ../../../docs/unknowns/U-4601-cdi-scc68070-bus-cycle-placement.md
//! [U-4602]: ../../../docs/unknowns/U-4602-cdi-scc68070-move-from-sr.md
//! [U-4603]: ../../../docs/unknowns/U-4603-cdi-scc68070-timing-table-gaps.md
//! [U-4604]: ../../../docs/unknowns/U-4604-cdi-scc68070-spurious-interrupt.md
//! [U-4606]: ../../../docs/unknowns/U-4606-cdi-scc68070-uart-external-clock.md
//! [U-4607]: ../../../docs/unknowns/U-4607-cdi-scc68070-i2c-clock-base.md
//! [U-4608]: ../../../docs/unknowns/U-4608-cdi-scc68070-on-chip-mirrors.md

#![no_std]
#![forbid(unsafe_code)]

pub mod decode;
pub mod dma;
pub mod frame;
pub mod interrupts;
pub mod map;
pub mod serial;
pub mod timer;
pub mod timing;

#[cfg(test)]
mod tests;

use dma::{DmaChannel, Mmu};
use interrupts::{Interrupts, PriorityRegister, Source};
use map::{Register, TimerRegister};
use serial::{I2c, Uart};
use timer::Timer;
use top_state::pod_struct;

/// Status register bits (quirk 4).
pub const SR_TRACE: u16 = 0x8000;
pub const SR_SUPERVISOR: u16 = 0x2000;
pub const SR_INTERRUPT_MASK: u16 = 0x0700;
pub const SR_CONDITION_CODES: u16 = 0x001f;
pub const SR_MASK: u16 = 0xa71f;

/// Reset vector addresses (quirk 1).
pub const RESET_SSP_ADDRESS: u32 = 0;
pub const RESET_PC_ADDRESS: u32 = 4;

/// The programming model.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Registers {
    pub d: [u32; 8],
    /// A0–A6. A7 is `usp` or `ssp` by the supervisor bit.
    pub a: [u32; 7],
    pub usp: u32,
    pub ssp: u32,
    pub pc: u32,
    pub sr: u16,
}

pod_struct!(Registers {
    1 => d: [u32; 8],
    2 => a: [u32; 7],
    3 => usp: u32,
    4 => ssp: u32,
    5 => pc: u32,
    6 => sr: u16,
});

impl Default for Registers {
    fn default() -> Self {
        Self::POWER_ON
    }
}

impl Registers {
    /// Before the reset exception has read its vectors: supervisor state,
    /// interrupts masked. The data and address registers are not defined by
    /// the reset; zero here keeps runs repeatable.
    pub const POWER_ON: Self = Self::after_reset(0, 0);

    /// State after the reset exception has read its two vectors (quirk 1).
    #[must_use]
    pub const fn after_reset(ssp: u32, pc: u32) -> Self {
        Self {
            d: [0; 8],
            a: [0; 7],
            usp: 0,
            ssp,
            pc,
            sr: SR_SUPERVISOR | SR_INTERRUPT_MASK,
        }
    }

    #[must_use]
    pub const fn supervisor(&self) -> bool {
        self.sr & SR_SUPERVISOR != 0
    }

    /// Current interrupt mask, 0–7.
    #[must_use]
    pub const fn interrupt_mask(&self) -> u8 {
        ((self.sr & SR_INTERRUPT_MASK) >> 8) as u8
    }

    /// The active stack pointer.
    #[must_use]
    pub const fn sp(&self) -> u32 {
        if self.supervisor() {
            self.ssp
        } else {
            self.usp
        }
    }

    /// Writes SR, keeping only the implemented bits.
    pub const fn set_sr(&mut self, value: u16) {
        self.sr = value & SR_MASK;
    }
}

/// Every on-chip peripheral register file.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Peripherals {
    pub interrupts: Interrupts,
    pub timer: Timer,
    pub i2c: I2c,
    pub uart: Uart,
    pub dma: [DmaChannel; 2],
    pub mmu: Mmu,
}

pod_struct!(Peripherals {
    1 => interrupts: Interrupts,
    2 => timer: Timer,
    3 => i2c: I2c,
    4 => uart: Uart,
    5 => dma: [DmaChannel; 2],
    6 => mmu: Mmu,
});

impl Peripherals {
    /// The peripherals after a reset pin or a `RESET` instruction.
    #[must_use]
    pub const fn reset() -> Self {
        Self {
            interrupts: Interrupts::RESET,
            timer: Timer::RESET,
            i2c: I2c::reset(),
            uart: Uart::reset(),
            dma: [DmaChannel::RESET; 2],
            mmu: Mmu::RESET,
        }
    }

    /// Reads an on-chip byte without side effects. `None` when no register
    /// decodes at `address` ([U-4608]).
    ///
    /// [U-4608]: ../../../docs/unknowns/U-4608-cdi-scc68070-on-chip-mirrors.md
    #[must_use]
    pub fn peek(&self, address: u32) -> Option<u8> {
        Some(match Register::decode(address)? {
            Register::Lir => self.interrupts.read(PriorityRegister::Lir),
            Register::Picr1 => self.interrupts.read(PriorityRegister::Picr1),
            Register::Picr2 => self.interrupts.read(PriorityRegister::Picr2),
            Register::I2c(register) => self.i2c.peek(register),
            Register::Uart(register) => self.uart.peek(register),
            Register::Timer(register) => self.peek_timer(register),
            Register::Dma { channel, offset } => {
                self.dma[usize::from(channel & 1)].read(channel, offset)
            }
            Register::MmuStatus => self.mmu.status(),
            Register::MmuControl => self.mmu.control(),
            Register::MmuDescriptor { index, offset } => self.mmu.read_descriptor(index, offset),
        })
    }

    fn peek_timer(&self, register: TimerRegister) -> u8 {
        let [high, low_byte] = match register {
            TimerRegister::Status => return self.timer.status(),
            TimerRegister::Control => return self.timer.control(),
            TimerRegister::Reload { .. } => self.timer.reload().to_be_bytes(),
            TimerRegister::Counter { timer, .. } => self.timer.counter(timer).to_be_bytes(),
        };
        match register {
            TimerRegister::Reload { low: true } | TimerRegister::Counter { low: true, .. } => {
                low_byte
            }
            _ => high,
        }
    }

    /// A bus read of an on-chip byte, with its side effects.
    pub fn read(&mut self, address: u32) -> Option<u8> {
        let value = match Register::decode(address)? {
            Register::I2c(register) => self.i2c.read(register),
            Register::Uart(register) => self.uart.read(register),
            _ => self.peek(address)?,
        };
        self.refresh_requests();
        Some(value)
    }

    /// A bus write of an on-chip byte. Returns false when no register
    /// decodes at `address`.
    pub fn write(&mut self, address: u32, value: u8) -> bool {
        let Some(register) = Register::decode(address) else {
            return false;
        };
        match register {
            Register::Lir => self.interrupts.write(PriorityRegister::Lir, value),
            Register::Picr1 => self.interrupts.write(PriorityRegister::Picr1, value),
            Register::Picr2 => self.interrupts.write(PriorityRegister::Picr2, value),
            Register::I2c(register) => self.i2c.write(register, value),
            Register::Uart(register) => self.uart.write(register, value),
            Register::Timer(TimerRegister::Status) => self.timer.write_status(value),
            Register::Timer(TimerRegister::Control) => self.timer.write_control(value),
            Register::Timer(TimerRegister::Reload { low }) => self.timer.write_reload(low, value),
            Register::Timer(TimerRegister::Counter { timer, low }) => {
                self.timer.write_counter(timer, low, value);
            }
            Register::Dma { channel, offset } => {
                self.dma[usize::from(channel & 1)].write(channel, offset, value);
            }
            // The MMU status register is read-only.
            Register::MmuStatus => {}
            Register::MmuControl => self.mmu.write_control(value),
            Register::MmuDescriptor { index, offset } => {
                self.mmu.write_descriptor(index, offset, value);
            }
        }
        self.refresh_requests();
        true
    }

    /// One timer tick (every 96 processor clocks).
    pub fn tick_timer(&mut self) {
        self.timer.tick();
        self.refresh_requests();
    }

    /// Latches the pending bit of every device whose condition is true
    /// (quirk 5).
    pub fn refresh_requests(&mut self) {
        if self.timer.interrupt() {
            self.interrupts.request(Source::Timer);
        }
        if self.i2c.interrupt() {
            self.interrupts.request(Source::I2c);
        }
        if self.uart.receiver_ready() {
            self.interrupts.request(Source::UartReceive);
        }
        if self.uart.transmitter_ready() {
            self.interrupts.request(Source::UartTransmit);
        }
        if self.dma[0].interrupt() {
            self.interrupts.request(Source::Dma1);
        }
        if self.dma[1].interrupt() {
            self.interrupts.request(Source::Dma2);
        }
    }

    /// The on-chip request the processor would take next: level and source.
    /// The caller compares the level with the interrupt mask and with the
    /// external pins, which win inside one level.
    #[must_use]
    pub fn pending_interrupt(&self) -> Option<(u8, Source)> {
        self.interrupts
            .highest([self.dma[0].interrupt_level(), self.dma[1].interrupt_level()])
    }
}
