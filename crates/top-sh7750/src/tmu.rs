// SPDX-License-Identifier: MPL-2.0
//! SH7750 timer unit (TMU): three 32-bit down counters.
//!
//! # Overview
//!
//! **Official · \[5] chapter 8; high unless stated.** Each channel counts down
//! on the clock its TCR selects while its TSTR bit is set. The count after zero
//! is the underflow: it sets TCR.UNF and loads TCNT from TCOR, so the period is
//! TCOR + 1 counts. Channel 2 can also copy its counter into TCPR2 on an edge of
//! the TCLK pin.
//!
//! The owner advances the unit in peripheral clocks ([`Tmu::advance`]) and may
//! go as far as [`Tmu::clocks_to_event`] says without missing an interrupt.
//!
//! # Register map
//!
//! | Register | Bits | Meaning |
//! |---|---|---|
//! | TOCR (`FFD80000`) | 0 | TCOE: the TCLK pin is an output |
//! | TSTR (`FFD80004`) | 2:0 | run bits of channels 2 to 0 |
//! | TCORn, TCNTn | 31:0 | reload value, counter |
//! | TCRn | 9 | ICPF: capture happened (channel 2) |
//! | | 8 | UNF: underflow happened |
//! | | 7:6 | ICPE: capture off (0), on (2), on with interrupt (3) (channel 2) |
//! | | 5 | UNIE: underflow interrupt enable |
//! | | 4:3 | CKEG: rising, falling, both edges of TCLK |
//! | | 2:0 | TPSC: clock / 4, 16, 64, 256, 1024; 6 the RTC clock; 7 TCLK |
//! | TCPR2 (`FFD8002C`) | 31:0 | captured counter, read only |
//!
//! # Behaviour and quirks
//!
//! 1. **Flags** clear when zero is written to them; writing one does nothing.
//! 2. **Interrupts** are the AND of a flag and its enable, so an uncleared flag
//!    keeps requesting.
//! 3. **TPSC = 3** divides by 256. The bit table of \[5] prints 64 twice; its
//!    description of the count timing, and \[2], say 256.
//! 4. **One prescaler** serves all channels and never stops, so the first count
//!    after a start comes within one period of the divided clock, not after a
//!    whole one (**medium**: \[5] figure 26 shows the divided clocks coming from
//!    outside the channels; the phase itself is not described).
//! 5. **Capture** needs ICPF clear; a second edge before the program clears it
//!    is lost. The DMA request of a capture belongs to the DMAC and is not
//!    modelled.
//! 6. **Reset** sets TCOR and TCNT to `FFFFFFFF` and clears the rest. TCPR2
//!    keeps its value.
//! 7. **Writes while counting** are forbidden by \[5]. This model lets them act
//!    at once.
//!
//! # Known unknowns
//!
//! - TPSC = 5 is reserved; the channel does not count here.
//! - ICPE = 1 is reserved; no capture happens here.
//!
//! # References
//!
//! See the crate root header: \[2] TMU chapter, \[5] chapter 8.
use top_state::pod_struct;

use crate::exception::Interrupt;
use crate::intc::Intc;
use crate::peripherals::tmu::{
    CHANNEL_STRIDE, CHANNELS, COUNTER_RESET, TCNT0, TCOR0, TCPR2, TCR_ICPE, TCR_ICPF, TCR_TPSC,
    TCR_UNF, TCR_UNIE, TCR0, TOCR, TSTR, prescaler,
};

/// Longest divider: the prescaler phase wraps there.
const PRESCALER_WRAP: u32 = 1024;
/// TPSC value of the RTC output clock.
const TPSC_RTC: u32 = 6;
/// TPSC value of the TCLK pin.
const TPSC_TCLK: u32 = 7;
/// TOCR.TCOE.
const TCOE: u32 = 1;
const UNF: u32 = TCR_UNF as u32;
const UNIE: u32 = TCR_UNIE as u32;
const ICPF: u32 = TCR_ICPF as u32;
const ICPE: u32 = TCR_ICPE as u32;
/// Writable bits of TCR0 and TCR1, without the flag.
const TCR_WRITABLE: u32 = 0x3F;

/// One counter.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Channel {
    tcor: u32,
    tcnt: u32,
    tcr: u32,
}
pod_struct!(Channel {
    1 => tcor: u32,
    2 => tcnt: u32,
    3 => tcr: u32,
});

impl Channel {
    const fn new() -> Self {
        Self {
            tcor: COUNTER_RESET,
            tcnt: COUNTER_RESET,
            tcr: 0,
        }
    }

    const fn clock(&self) -> u32 {
        self.tcr & TCR_TPSC as u32
    }

    /// Divider of the peripheral clock, or `None` for the other clocks.
    #[allow(clippy::cast_possible_truncation)] // Three bits.
    const fn divider(&self) -> Option<u32> {
        prescaler(self.clock() as u16)
    }

    /// Counts `counts` times.
    #[allow(clippy::cast_possible_truncation)] // A remainder below 2^32.
    const fn count(&mut self, counts: u32) {
        if counts <= self.tcnt {
            self.tcnt -= counts;
            return;
        }
        let past = (counts - self.tcnt - 1) as u64;
        self.tcnt = self.tcor - (past % (self.tcor as u64 + 1)) as u32;
        self.tcr |= UNF;
    }
}

/// The timer unit.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Tmu {
    tocr: u32,
    tstr: u32,
    channels: [Channel; CHANNELS],
    tcpr2: u32,
    /// Peripheral clocks modulo the longest divider.
    phase: u32,
    /// Level of the TCLK pin.
    tclk: u32,
}
pod_struct!(Tmu {
    1 => tocr: u32,
    2 => tstr: u32,
    3 => channels: [Channel; CHANNELS],
    4 => tcpr2: u32,
    5 => phase: u32 => 0..PRESCALER_WRAP,
    6 => tclk: u32,
});

/// What an address selects.
enum Register {
    Output,
    Start,
    Constant(usize),
    Counter(usize),
    Control(usize),
    Capture,
}

const fn register(address: u32) -> Option<Register> {
    let mut n = 0;
    while n < CHANNELS {
        #[allow(clippy::cast_possible_truncation)]
        let base = n as u32 * CHANNEL_STRIDE;
        if address == TCOR0 + base {
            return Some(Register::Constant(n));
        }
        if address == TCNT0 + base {
            return Some(Register::Counter(n));
        }
        if address == TCR0 + base {
            return Some(Register::Control(n));
        }
        n += 1;
    }
    match address {
        TOCR => Some(Register::Output),
        TSTR => Some(Register::Start),
        TCPR2 => Some(Register::Capture),
        _ => None,
    }
}

impl Tmu {
    /// State after a power-on reset. TCPR2 is undefined then; zero is a
    /// deterministic choice.
    #[must_use]
    pub const fn new() -> Self {
        Self {
            tocr: 0,
            tstr: 0,
            channels: [Channel::new(); CHANNELS],
            tcpr2: 0,
            phase: 0,
            tclk: 1,
        }
    }

    /// Either kind of reset. TCPR2, the prescaler and the pin keep their value.
    pub const fn reset(&mut self) {
        self.tocr = 0;
        self.tstr = 0;
        self.channels = [Channel::new(); CHANNELS];
    }

    /// Reads a register at its P4 address; `None` when there is none. The
    /// value is as wide as the register.
    #[must_use]
    pub const fn read(&self, address: u32) -> Option<u32> {
        Some(match register(address) {
            Some(Register::Output) => self.tocr,
            Some(Register::Start) => self.tstr,
            Some(Register::Constant(n)) => self.channels[n].tcor,
            Some(Register::Counter(n)) => self.channels[n].tcnt,
            Some(Register::Control(n)) => self.channels[n].tcr,
            Some(Register::Capture) => self.tcpr2,
            None => return None,
        })
    }

    /// Writes a register at its P4 address. False when there is none.
    pub const fn write(&mut self, address: u32, value: u32) -> bool {
        match register(address) {
            Some(Register::Output) => self.tocr = value & TCOE,
            Some(Register::Start) => self.tstr = value & 0x7,
            Some(Register::Constant(n)) => self.channels[n].tcor = value,
            Some(Register::Counter(n)) => self.channels[n].tcnt = value,
            Some(Register::Control(n)) => {
                let (writable, flags) = if n == 2 {
                    (TCR_WRITABLE | ICPE, UNF | ICPF)
                } else {
                    (TCR_WRITABLE, UNF)
                };
                let tcr = &mut self.channels[n].tcr;
                *tcr = (value & writable) | (*tcr & value & flags);
            }
            Some(Register::Capture) => {}
            None => return false,
        }
        true
    }

    const fn running(&self, n: usize) -> bool {
        self.tstr & (1 << n) != 0
    }

    /// Advances by `clocks` peripheral clocks.
    pub fn advance(&mut self, clocks: u32) {
        for n in 0..CHANNELS {
            if let (true, Some(divider)) = (self.running(n), self.channels[n].divider()) {
                // `divider` divides the wrap, so the phase inside it is exact.
                let phase = self.phase % divider;
                let counts = clocks / divider + (clocks % divider + phase) / divider;
                self.channels[n].count(counts);
            }
        }
        self.phase = (self.phase + clocks % PRESCALER_WRAP) % PRESCALER_WRAP;
    }

    /// Peripheral clocks until the next underflow that raises a new interrupt
    /// request, or `None` when none comes from the peripheral clock.
    #[must_use]
    pub fn clocks_to_event(&self) -> Option<u64> {
        (0..CHANNELS)
            .filter(|&n| self.running(n) && self.channels[n].tcr & (UNF | UNIE) == UNIE)
            .filter_map(|n| {
                let channel = &self.channels[n];
                channel.divider().map(|divider| {
                    (u64::from(channel.tcnt) + 1) * u64::from(divider)
                        - u64::from(self.phase % divider)
                })
            })
            .min()
    }

    /// One cycle of the RTC output clock.
    pub const fn rtc_clock(&mut self) {
        self.count_on(TPSC_RTC);
    }

    /// Sets the level of the TCLK pin. An edge counts, and captures the
    /// counter of channel 2, as the CKEG bits of each channel select. The
    /// input does nothing while TOCR.TCOE makes the pin an output.
    pub const fn set_tclk(&mut self, high: bool) {
        if high == (self.tclk != 0) {
            return;
        }
        self.tclk = high as u32;
        if self.tocr & TCOE != 0 {
            return;
        }
        let channel = &mut self.channels[2];
        if channel.tcr & ICPE >= 2 << 6 && channel.tcr & ICPF == 0 && edge(channel.tcr, high) {
            self.tcpr2 = channel.tcnt;
            channel.tcr |= ICPF;
        }
        let mut n = 0;
        while n < CHANNELS {
            if self.running(n)
                && self.channels[n].clock() == TPSC_TCLK
                && edge(self.channels[n].tcr, high)
            {
                self.channels[n].count(1);
            }
            n += 1;
        }
    }

    const fn count_on(&mut self, clock: u32) {
        let mut n = 0;
        while n < CHANNELS {
            if self.running(n) && self.channels[n].clock() == clock {
                self.channels[n].count(1);
            }
            n += 1;
        }
    }

    /// Drives the four request lines of the interrupt controller.
    pub fn drive(&self, intc: &mut Intc) {
        let underflow = [Interrupt::Tuni0, Interrupt::Tuni1, Interrupt::Tuni2];
        for (channel, source) in self.channels.iter().zip(underflow) {
            intc.set_source(source, channel.tcr & (UNF | UNIE) == UNF | UNIE);
        }
        let capture = ICPF | ICPE;
        intc.set_source(Interrupt::Ticpi2, self.channels[2].tcr & capture == capture);
    }
}

impl Default for Tmu {
    fn default() -> Self {
        Self::new()
    }
}

/// True when TCR.CKEG selects this edge of TCLK.
const fn edge(tcr: u32, rising: bool) -> bool {
    match (tcr >> 3) & 3 {
        0 => rising,
        1 => !rising,
        _ => true,
    }
}
