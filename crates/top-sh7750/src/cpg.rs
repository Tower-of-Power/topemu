// SPDX-License-Identifier: MPL-2.0
//! SH7750 clock generator, power-down registers and watchdog timer.
//!
//! # Overview
//!
//! **Official · \[2] chapters 9 and 10; high unless stated.** FRQCR divides
//! the output of PLL circuit 1 into the CPU, bus and peripheral clocks. STBCR
//! and STBCR2 say what SLEEP does and which modules have no clock. The watchdog
//! counts up; its overflow is a reset, an interrupt, or the end of a wait for
//! the clocks to settle.
//!
//! This model holds the registers and the counter. The owner applies the clock
//! ratios, stops the modules and carries out the resets. It advances the
//! watchdog in clocks of the divider input ([`Cpg::advance`]), which is the CPU
//! clock at ratio 1, and goes no further than [`Cpg::clocks_to_event`] says.
//!
//! # Register map
//!
//! | Register | Bits | Meaning |
//! |---|---|---|
//! | FRQCR (`FFC00000`) | 11, 10, 9 | CKOEN clock output, PLL1EN, PLL2EN |
//! | | 8:6, 5:3 | CPU, bus clock: 1, 1/2, 1/3, 1/4, 1/6, 1/8 |
//! | | 2:0 | peripheral clock: 1/2, 1/3, 1/4, 1/6, 1/8 |
//! | STBCR (`FFC00004`) | 7 | STBY: SLEEP enters standby |
//! | | 6, 5 | module pins float in standby, no pull-up |
//! | | 4, 3, 2, 1, 0 | no clock: DMAC, SCIF, TMU, RTC, SCI |
//! | WTCNT (`FFC00008`) | 7:0 | counter; write as `5Ahh` |
//! | WTCSR (`FFC0000C`) | 7, 6, 5 | TME run, WT/IT watchdog, RSTS manual reset; write as `A5hh` |
//! | | 4, 3 | WOVF, IOVF: overflow as watchdog, as interval timer |
//! | | 2:0 | clock / 32 · 2^n |
//! | STBCR2 (`FFC00010`) | 7, 6 | DSLP deep sleep, STHZ status pins |
//!
//! # Behaviour and quirks
//!
//! 1. **Keys.** WTCNT and WTCSR take a word whose upper byte is `5A` or `A5`.
//!    Any other write is ignored. They read as bytes.
//! 2. **Resets.** The RESET pin sets every register. A power-on reset from the
//!    watchdog sets only STBCR and STBCR2, so WOVF tells the program why it
//!    started again. A manual reset changes nothing here.
//! 3. **Overflow** sets WOVF and asks for a reset with WT/IT set, or sets IOVF
//!    and requests the ITI interrupt with it clear. The count goes on.
//! 4. **Settling.** Starting PLL circuit 1, or changing the bus ratio while PLL
//!    circuit 2 runs, stops the chip until WTCNT overflows once more; no flag is
//!    set and the counter stays at zero. PLL circuit 1 started with circuit 2
//!    on waits twice, from the same start value. Leaving standby waits once.
//! 5. **Other ratios** change at once, without a wait.
//! 6. **One prescaler** runs all the time, so the first count after a start can
//!    come early (**medium**, as for the TMU).
//!
//! # Known unknowns
//!
//! - U-5203 — STBCR2 bits 1 and 0 (no clock for the store queues and the user
//!   break controller) exist from the SH7750S on. They read zero here.
//! - The manual lets the counter stop at 0 or 1 after a wait; 0 here.
//! - The start of PLL circuit 2 alone is not described; it waits once here.
//! - The first revisions could take a false manual reset when WTCSR is written
//!   right after an overflow (\[2] §10.11.1). Not modelled.
//!
//! # References
//!
//! See the crate root header: \[2] chapters 9 and 10.
use top_state::pod_struct;

use crate::exception::Interrupt;
use crate::intc::Intc;
use crate::peripherals::cpg::{FRQCR, STBCR, STBCR2, WTCNT, WTCSR};

/// FRQCR after a reset, for the clock modes 0 to 5 of the pins MD2 to MD0.
const FRQCR_RESET: [u32; 6] = [0x0E1A, 0x0E23, 0x0E13, 0x0E13, 0x0E0A, 0x0E0A];
const FRQCR_WRITABLE: u32 = 0x0FFF;
const PLL1EN: u32 = 1 << 10;
const PLL2EN: u32 = 1 << 9;
const BFC: u32 = 0x7 << 3;

const STBY: u32 = 1 << 7;
const DSLP: u32 = 1 << 7;
const STBCR2_WRITABLE: u32 = 0xC0;

const TME: u32 = 1 << 7;
const WATCHDOG: u32 = 1 << 6;
const RSTS: u32 = 1 << 5;
const WOVF: u32 = 1 << 4;
const IOVF: u32 = 1 << 3;
const CKS: u32 = 0x7;

const WTCNT_KEY: u16 = 0x5A;
const WTCSR_KEY: u16 = 0xA5;
/// Counts from zero to the overflow of WTCNT.
const FULL: u32 = 0x100;
/// Longest divider: the prescaler phase wraps there.
const PRESCALER_WRAP: u32 = 4096;

/// What resets the chip.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Reset {
    /// Power-on reset through the RESET pin.
    PowerOn,
    /// Power-on reset that the watchdog asked for.
    WatchdogPowerOn,
    /// Manual reset, from the pins or the watchdog.
    Manual,
}

/// What an overflow of the watchdog counter does beyond its flags.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Overflow {
    /// The interval timer requests its interrupt.
    Interval,
    /// The chip resets.
    Reset(Reset),
    /// The clocks are stable and the chip goes on.
    Settled,
}

/// What the SLEEP instruction enters.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum SleepMode {
    /// The core stops, the modules run.
    Sleep,
    /// Bus accesses and the DMA controller stop too.
    DeepSleep,
    /// All clocks stop but that of the RTC.
    Standby,
}

/// Modules whose clock STBCR can stop; the value is the bit.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
#[repr(u32)]
pub enum Block {
    /// Serial port without FIFO.
    Sci = 0,
    /// Real-time clock. Only its registers stop; the time goes on.
    Rtc = 1,
    /// Timer unit.
    Tmu = 2,
    /// Serial port with FIFOs.
    Scif = 3,
    /// Direct memory access controller.
    Dmac = 4,
}

/// Dividers of the output of PLL circuit 1.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Ratios {
    /// CPU clock.
    pub cpu: u32,
    /// Bus clock.
    pub bus: u32,
    /// Peripheral clock.
    pub peripheral: u32,
}

/// The clock generator.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Cpg {
    /// Level of the pins MD2 to MD0 at power-on.
    mode: u32,
    frqcr: u32,
    stbcr: u32,
    stbcr2: u32,
    wtcnt: u32,
    wtcsr: u32,
    /// Divider clocks modulo the longest divider.
    phase: u32,
    /// Overflows left before the clocks are stable.
    waits: u32,
    /// Counter value that each of these waits starts from.
    start: u32,
}
pod_struct!(Cpg {
    1 => mode: u32,
    2 => frqcr: u32,
    3 => stbcr: u32,
    4 => stbcr2: u32,
    5 => wtcnt: u32 => 0..FULL,
    6 => wtcsr: u32,
    7 => phase: u32 => 0..PRESCALER_WRAP,
    8 => waits: u32 => 0..3,
    9 => start: u32 => 0..FULL,
});

impl Cpg {
    /// State after a power-on reset with the clock mode `mode` on the pins MD2
    /// to MD0. The modes 6 and 7 do not exist and act as mode 5 here.
    #[must_use]
    pub const fn new(mode: u32) -> Self {
        let mode = if mode < 5 { mode } else { 5 };
        Self {
            mode,
            frqcr: FRQCR_RESET[mode as usize],
            stbcr: 0,
            stbcr2: 0,
            wtcnt: 0,
            wtcsr: 0,
            phase: 0,
            waits: 0,
            start: 0,
        }
    }

    /// Resets what this kind of reset covers.
    pub const fn reset(&mut self, reset: Reset) {
        match reset {
            Reset::PowerOn => *self = Self::new(self.mode),
            Reset::WatchdogPowerOn => {
                self.stbcr = 0;
                self.stbcr2 = 0;
            }
            Reset::Manual => {}
        }
    }

    /// Reads a register at its P4 address; `None` when there is none.
    #[must_use]
    #[allow(clippy::cast_possible_truncation)] // Registers hold 16 bits.
    pub const fn read(&self, address: u32) -> Option<u16> {
        Some(match address {
            FRQCR => self.frqcr,
            STBCR => self.stbcr,
            STBCR2 => self.stbcr2,
            WTCNT => self.wtcnt,
            WTCSR => self.wtcsr,
            _ => return None,
        } as u16)
    }

    /// Writes a register at its P4 address. False when there is none.
    pub const fn write(&mut self, address: u32, value: u16) -> bool {
        let key = value >> 8;
        let byte = value as u32 & 0xFF;
        match address {
            FRQCR => self.set_frequency(value as u32 & FRQCR_WRITABLE),
            STBCR => self.stbcr = byte,
            STBCR2 => self.stbcr2 = byte & STBCR2_WRITABLE,
            WTCNT if key == WTCNT_KEY => self.wtcnt = byte,
            WTCSR if key == WTCSR_KEY => self.wtcsr = byte,
            WTCNT | WTCSR => {}
            _ => return false,
        }
        true
    }

    const fn set_frequency(&mut self, frqcr: u32) {
        let changed = self.frqcr ^ frqcr;
        let started = changed & frqcr;
        self.frqcr = frqcr;
        let pll2 = frqcr & PLL2EN != 0;
        if started & PLL1EN != 0 {
            self.settle(if pll2 { 2 } else { 1 });
        } else if started & PLL2EN != 0 || pll2 && changed & BFC != 0 {
            self.settle(1);
        }
    }

    const fn settle(&mut self, waits: u32) {
        self.waits = waits;
        self.start = self.wtcnt;
    }

    /// The interrupt that ends standby has come: the chip starts again after
    /// the counter overflows.
    pub const fn wake(&mut self) {
        self.settle(1);
    }

    /// True while the chip stands still until its clocks are stable.
    #[must_use]
    pub const fn settling(&self) -> bool {
        self.waits != 0
    }

    /// What a SLEEP instruction enters now.
    #[must_use]
    pub const fn sleep_mode(&self) -> SleepMode {
        if self.stbcr & STBY != 0 {
            SleepMode::Standby
        } else if self.stbcr2 & DSLP != 0 {
            SleepMode::DeepSleep
        } else {
            SleepMode::Sleep
        }
    }

    /// True while the clock of a module is on.
    #[must_use]
    pub const fn clocked(&self, block: Block) -> bool {
        self.stbcr & (1 << block as u32) == 0
    }

    /// The dividers that FRQCR selects, or `None` for a prohibited setting.
    #[must_use]
    pub const fn ratios(&self) -> Option<Ratios> {
        const fn divider(field: u32) -> u32 {
            [1, 2, 3, 4, 6, 8, 0, 0][field as usize & 7]
        }
        let ratios = Ratios {
            cpu: divider(self.frqcr >> 6),
            bus: divider(self.frqcr >> 3),
            // The peripheral field starts at one half.
            peripheral: divider((self.frqcr & 7) + 1),
        };
        let valid = ratios.cpu != 0 && ratios.bus != 0 && ratios.peripheral != 0;
        if valid && self.frqcr & 7 != 7 {
            Some(ratios)
        } else {
            None
        }
    }

    const fn divider(&self) -> u32 {
        32 << (self.wtcsr & CKS)
    }

    const fn counting(&self) -> bool {
        self.settling() || self.wtcsr & TME != 0
    }

    /// Clocks of the divider input until the counter overflows, or `None` while
    /// it stands still.
    #[must_use]
    pub const fn clocks_to_event(&self) -> Option<u32> {
        if !self.counting() {
            return None;
        }
        let divider = self.divider();
        Some((FULL - self.wtcnt) * divider - self.phase % divider)
    }

    /// Advances by `clocks` clocks of the divider input. Returns what the last
    /// overflow asks for.
    pub const fn advance(&mut self, clocks: u32) -> Option<Overflow> {
        let divider = self.divider();
        let phase = self.phase % divider;
        let mut counts = clocks / divider + (clocks % divider + phase) / divider;
        self.phase = (self.phase + clocks % PRESCALER_WRAP) % PRESCALER_WRAP;
        let mut event = None;
        while self.counting() && counts != 0 {
            let left = FULL - self.wtcnt;
            if counts < left {
                self.wtcnt += counts;
                break;
            }
            counts -= left;
            self.wtcnt = 0;
            match self.overflow() {
                Some(overflow) => event = Some(overflow),
                None => self.wtcnt = self.start,
            }
        }
        event
    }

    /// The counter passed its end. `None` when another wait follows.
    const fn overflow(&mut self) -> Option<Overflow> {
        if self.settling() {
            self.waits -= 1;
            return if self.settling() {
                None
            } else {
                Some(Overflow::Settled)
            };
        }
        if self.wtcsr & WATCHDOG == 0 {
            self.wtcsr |= IOVF;
            return Some(Overflow::Interval);
        }
        self.wtcsr |= WOVF;
        Some(Overflow::Reset(if self.wtcsr & RSTS == 0 {
            Reset::WatchdogPowerOn
        } else {
            Reset::Manual
        }))
    }

    /// Drives the request line of the interrupt controller.
    pub const fn drive(&self, intc: &mut Intc) {
        intc.set_source(Interrupt::WdtIti, self.wtcsr & IOVF != 0);
    }
}
