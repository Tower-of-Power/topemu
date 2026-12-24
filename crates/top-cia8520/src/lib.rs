// SPDX-License-Identifier: MPL-2.0
//! MOS Technology 8520 complex interface adapter (CIA).
//!
//! # Used in
//!
//! Commodore Amiga CD32: two units, CIA-A at `$BFE001` (odd addresses,
//! interrupt to level 2) and CIA-B at `$BFD000` (even addresses,
//! interrupt to level 6). Secondary sources say part of this logic sits
//! inside Akiko on the console board; the programming model is the same
//! (`U-4904`).
//!
//! # Overview
//!
//! Two 8-bit ports with data direction registers, two 16-bit down
//! counters with latches, a 24-bit binary event counter with an alarm, an
//! 8-bit serial shift register and an interrupt control register. The
//! timers count the `E` clock, one tenth of the 7 MHz system clock
//! (master crystal / 40). CIA-A's event counter counts vertical sync and
//! CIA-B's counts horizontal sync. (Official \[1] appendix F.)
//!
//! # Register map
//!
//! Sixteen registers selected by `RS3..RS0`; on the board they are 256
//! bytes apart (`A11..A8`).
//!
//! ```text
//! 0 PRA    port A data            8 TODLO  event counter bits 7-0
//! 1 PRB    port B data            9 TODMID event counter bits 15-8
//! 2 DDRA   port A direction       A TODHI  event counter bits 23-16
//! 3 DDRB   port B direction       B -      not connected
//! 4 TALO   timer A low            C SDR    serial data
//! 5 TAHI   timer A high           D ICR    interrupt control
//! 6 TBLO   timer B low            E CRA    control A
//! 7 TBHI   timer B high           F CRB    control B
//!
//! CRA  7 -      6 SPMODE 5 INMODE 4 LOAD 3 RUNMODE 2 OUTMODE 1 PBON 0 START
//! CRB  7 ALARM  6-5 INMODE        4 LOAD 3 RUNMODE 2 OUTMODE 1 PBON 0 START
//! ICR  7 IR / SET-CLR   4 FLG  3 SP  2 ALRM  1 TB  0 TA
//! ```
//!
//! # Behaviour and quirks
//!
//! 1. A direction bit of 1 makes the pin an output. A read of a port
//!    returns the pin levels, not the output latch. (Official \[1].)
//! 2. Writing a timer register writes the latch. The counter is loaded
//!    from the latch on underflow, on a `LOAD` strobe, and on a write to
//!    the high byte while the timer is stopped. In one-shot mode a write
//!    to the high byte always loads the counter and starts the timer.
//!    (Official \[1].) An underflow is the count after zero, so a latch of
//!    `n` gives a period of `n + 1`; the manual says "counts down past 0".
//! 3. Timer B can count `E` clocks, `CNT` pulses, timer A underflows, or
//!    timer A underflows while `CNT` is high. (Official \[1].)
//! 4. The event counter is binary, not BCD as in the 6526. Reading the
//!    high byte latches all three bytes until the low byte is read;
//!    writing the middle or the high byte stops the counter until the low
//!    byte is written. With `ALARM` set in `CRB`, writes go to the alarm.
//!    (Official \[1].)
//! 5. Reading `ICR` returns the pending sources with bit 7 set when an
//!    enabled source is pending, and clears them. Writing sets or clears
//!    mask bits according to bit 7. (Official \[1].)
//! 6. With `PBON` set the timer drives its port B pin (6 for A, 7 for B)
//!    whatever the direction bit says: either a pulse one clock long at
//!    each underflow or a level that toggles, which starting the timer
//!    sets high. (Official \[1].)
//! 7. The serial register sends and receives the most significant bit
//!    first. Input shifts on the rising edge of `CNT`. Output changes `CNT`
//!    at every timer A underflow, puts a new bit on `SP` at the falling
//!    edge, and requests an interrupt after the eighth rising edge; a byte
//!    written before that follows without a gap. Both outputs are open
//!    drain. (Official \[1].)
//! 8. The chip is accessed synchronously to the `E` clock, so a
//!    processor access is stretched until the right `E` phase. It takes
//!    48 to 86 crystal periods when it starts on a processor clock, and two
//!    accesses in a row are 80 apart. [`access`] has the model, which
//!    rests on one emulator (`U-4964`).
//!
//! # Known unknowns
//!
//! - `U-4904`: port bit wiring on the console board and whether both
//!   units are discrete parts.
//! - `U-4961`: behaviour at the level of single clocks that the manual
//!   leaves open. Here every register write acts at once.
//! - `U-4964`: the `E` phases of an access on this board.
//!
//! The `PC` handshake output is not modelled: the console has no parallel
//! port to use it.
//!
//! # References
//!
//! - \[1] Commodore-Amiga, *Amiga Hardware Reference Manual*, 3rd
//!   edition, appendix F "8520 Complex Interface Adapters", and chapter 8.
//! - \[2] `WinUAE`, `cia.cpp:113-121` (phases), `cia.cpp:775-793` and
//!   `cia.cpp:2503-2575` (waits), `cfgfile.cpp:9978-9985` (CD32 preset), at the
//!   revision pinned in `docs/research/cd32/references.md`.
//!
//! Research provenance: the manufacturer manual; `WinUAE` was read for quirk
//! 8 only.
#![no_std]
#![forbid(unsafe_code)]
#![deny(clippy::float_arithmetic)]

use top_state::pod_struct;

#[cfg(test)]
mod tests;

pub mod access;
mod run;

/// Control A and B: timer running.
pub const CR_START: u8 = 0x01;
/// Control A and B: timer output appears on port B (bit 6 for A, 7 for B).
pub const CR_PBON: u8 = 0x02;
/// Control A and B: port B output toggles (1) or pulses (0).
pub const CR_OUTMODE: u8 = 0x04;
/// Control A and B: one-shot (1) or continuous (0).
pub const CR_RUNMODE: u8 = 0x08;
/// Control A and B: strobe that loads the counter from the latch. Reads
/// as zero.
pub const CR_LOAD: u8 = 0x10;
/// Control A: timer A counts `CNT` pulses (1) or `E` clocks (0).
pub const CRA_INMODE: u8 = 0x20;
/// Control A: serial port shifts out (1) or in (0).
pub const CRA_SPMODE: u8 = 0x40;
/// Control B: the two input-mode bits (quirk 3).
pub const CRB_INMODE: u8 = 0x60;
/// Control B: event counter writes set the alarm.
pub const CRB_ALARM: u8 = 0x80;

/// Interrupt source: timer A underflow.
pub const ICR_TA: u8 = 0x01;
/// Interrupt source: timer B underflow.
pub const ICR_TB: u8 = 0x02;
/// Interrupt source: event counter equals the alarm.
pub const ICR_ALARM: u8 = 0x04;
/// Interrupt source: serial register full or empty.
pub const ICR_SP: u8 = 0x08;
/// Interrupt source: negative edge on `FLAG`.
pub const ICR_FLAG: u8 = 0x10;
/// The five source bits.
pub const ICR_SOURCES: u8 = 0x1F;
/// Read: an enabled source is pending. Write: set (1) or clear (0) the
/// mask bits written as ones.
pub const ICR_IR: u8 = 0x80;

/// A register, in select order.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Register {
    /// Port A data.
    Pra,
    /// Port B data.
    Prb,
    /// Port A direction.
    Ddra,
    /// Port B direction.
    Ddrb,
    /// Timer A low byte.
    Talo,
    /// Timer A high byte.
    Tahi,
    /// Timer B low byte.
    Tblo,
    /// Timer B high byte.
    Tbhi,
    /// Event counter bits 7 to 0.
    TodLow,
    /// Event counter bits 15 to 8.
    TodMid,
    /// Event counter bits 23 to 16.
    TodHigh,
    /// Not connected.
    Unused,
    /// Serial data.
    Sdr,
    /// Interrupt control.
    Icr,
    /// Control A.
    Cra,
    /// Control B.
    Crb,
}

impl Register {
    /// The register `RS3..RS0` selects; higher bits are ignored.
    #[must_use]
    pub const fn from_select(select: u8) -> Self {
        match select & 0x0F {
            0x0 => Self::Pra,
            0x1 => Self::Prb,
            0x2 => Self::Ddra,
            0x3 => Self::Ddrb,
            0x4 => Self::Talo,
            0x5 => Self::Tahi,
            0x6 => Self::Tblo,
            0x7 => Self::Tbhi,
            0x8 => Self::TodLow,
            0x9 => Self::TodMid,
            0xA => Self::TodHigh,
            0xB => Self::Unused,
            0xC => Self::Sdr,
            0xD => Self::Icr,
            0xE => Self::Cra,
            _ => Self::Crb,
        }
    }
}

/// What timer B counts (quirk 3).
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum TimerBInput {
    /// `E` clocks.
    Clock,
    /// Positive `CNT` transitions.
    Count,
    /// Timer A underflows.
    TimerA,
    /// Timer A underflows while `CNT` is high.
    TimerAGated,
}

impl TimerBInput {
    /// The input control B selects.
    #[must_use]
    pub const fn from_control(crb: u8) -> Self {
        match (crb & CRB_INMODE) >> 5 {
            0 => Self::Clock,
            1 => Self::Count,
            2 => Self::TimerA,
            _ => Self::TimerAGated,
        }
    }
}

/// Complete register state of one unit. Two-element arrays are indexed by
/// port or timer, A first.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct CiaState {
    /// Port output latches.
    pub port: [u8; 2],
    /// Port direction registers.
    pub direction: [u8; 2],
    /// Timer counters.
    pub counter: [u16; 2],
    /// Timer latches.
    pub latch: [u16; 2],
    /// Control registers, without the `LOAD` strobe.
    pub control: [u8; 2],
    /// Event counter, 24 bits.
    pub tod: u32,
    /// Alarm, 24 bits.
    pub alarm: u32,
    /// Value held for reading while the read latch is closed.
    pub tod_latch: u32,
    /// A read of the high byte closed the read latch (quirk 4).
    pub tod_latched: bool,
    /// A write to an upper byte stopped the counter (quirk 4).
    pub tod_stopped: bool,
    /// Serial data register.
    pub serial: u8,
    /// Bits shifted so far of the current serial byte, 0 to 8.
    pub serial_bits: u8,
    /// Pending interrupt sources.
    pub pending: u8,
    /// Interrupt mask.
    pub mask: u8,
    /// Toggle output of each timer (quirk 6).
    pub toggle: [bool; 2],
    /// Pulse output of each timer, high for the clock of an underflow.
    pub pulse: [bool; 2],
    /// Serial shift register.
    pub shift: u8,
    /// Serial output progress.
    pub output: SerialOutput,
    /// Levels of the serial pins.
    pub lines: SerialLines,
}

/// Progress of the serial output (quirk 7).
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct SerialOutput {
    /// A byte is being shifted out.
    pub busy: bool,
    /// A further byte waits in the data register.
    pub queued: bool,
}

pod_struct!(SerialOutput {
    1 => busy: bool,
    2 => queued: bool,
});

impl SerialOutput {
    /// The state after reset.
    pub const RESET: Self = Self {
        busy: false,
        queued: false,
    };
}

impl Default for SerialOutput {
    fn default() -> Self {
        Self::RESET
    }
}

/// The `CNT` and `SP` pins. `true` is high; an open-drain output that is
/// high leaves the line to the other side.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct SerialLines {
    /// `CNT` as the outside drives it, then as this chip drives it.
    pub count: [bool; 2],
    /// `SP` as the outside drives it, then as this chip drives it.
    pub data: [bool; 2],
}

pod_struct!(SerialLines {
    1 => count: [bool; 2],
    2 => data: [bool; 2],
});

pod_struct!(CiaState {
    1 => port: [u8; 2],
    2 => direction: [u8; 2],
    3 => counter: [u16; 2],
    4 => latch: [u16; 2],
    5 => control: [u8; 2],
    6 => tod: u32 => 0..0x0100_0000,
    7 => alarm: u32 => 0..0x0100_0000,
    8 => tod_latch: u32 => 0..0x0100_0000,
    9 => tod_latched: bool,
    10 => tod_stopped: bool,
    11 => serial: u8,
    12 => serial_bits: u8 => 0..9,
    13 => pending: u8 => 0..0x20,
    14 => mask: u8 => 0..0x20,
    15 => toggle: [bool; 2],
    16 => pulse: [bool; 2],
    17 => shift: u8,
    18 => output: SerialOutput,
    19 => lines: SerialLines,
});

impl CiaState {
    /// State after reset: ports as inputs, timers stopped with latches of
    /// all ones, event counter zero, interrupts masked. (Official \[1].)
    #[must_use]
    pub const fn reset() -> Self {
        Self {
            port: [0; 2],
            direction: [0; 2],
            counter: [0xFFFF; 2],
            latch: [0xFFFF; 2],
            control: [0; 2],
            tod: 0,
            alarm: 0,
            tod_latch: 0,
            tod_latched: false,
            tod_stopped: false,
            serial: 0,
            serial_bits: 0,
            pending: 0,
            mask: 0,
            toggle: [false; 2],
            pulse: [false; 2],
            shift: 0,
            output: SerialOutput {
                busy: false,
                queued: false,
            },
            lines: SerialLines {
                count: [true; 2],
                data: [true, false],
            },
        }
    }

    /// The level the unit drives on port `index` pins, given the levels
    /// `external` that the board applies to the pins set as inputs
    /// (quirk 1). Timer outputs replace port B pins (quirk 6).
    #[must_use]
    pub const fn pins(&self, index: usize, external: u8) -> u8 {
        let direction = self.direction[index & 1];
        let mut pins = (self.port[index & 1] & direction) | (external & !direction);
        if index & 1 == 1 {
            let mut timer = 0;
            while timer < 2 {
                let control = self.control[timer];
                if control & CR_PBON != 0 {
                    let level = if control & CR_OUTMODE == 0 {
                        self.pulse[timer]
                    } else {
                        self.toggle[timer]
                    };
                    let bit = 0x40 << timer;
                    pins = if level { pins | bit } else { pins & !bit };
                }
                timer += 1;
            }
        }
        pins
    }

    /// True when the interrupt output is asserted.
    #[must_use]
    pub const fn interrupt(&self) -> bool {
        self.pending & self.mask != 0
    }

    /// A write to the interrupt control register (quirk 5).
    pub const fn write_mask(&mut self, value: u8) {
        if value & ICR_IR == 0 {
            self.mask &= !(value & ICR_SOURCES);
        } else {
            self.mask |= value & ICR_SOURCES;
        }
    }

    /// A read of the interrupt control register: the value returned, with
    /// the pending sources cleared (quirk 5).
    pub const fn read_pending(&mut self) -> u8 {
        let value = self.pending | if self.interrupt() { ICR_IR } else { 0 };
        self.pending = 0;
        value
    }
}
