// SPDX-License-Identifier: MPL-2.0
//! SH7750 bus state controller: area settings and the refresh timer.
//!
//! # Overview
//!
//! **Official · \[2] §13.2; high unless stated.** The controller tells the bus
//! how wide and how slow the memory of each area is. This model keeps those
//! settings, runs the refresh timer and hands the settings to the owner, who
//! accounts for the bus time. The refresh timer counts the bus clock; programs
//! also use it to measure short times.
//!
//! The owner advances the timer in bus clocks ([`Bsc::advance`]) and may go as
//! far as [`Bsc::clocks_to_event`] says without missing an interrupt.
//!
//! # Register map
//!
//! | Register | Bits | Meaning |
//! |---|---|---|
//! | BCR1 (`FF800000`) | 31, 30, 29 | little endian, slave, area 0 is MPX: from the pins, read only |
//! | | rest | pull-ups, memory types, burst lengths |
//! | BCR2 (`FF800004`) | 15:14 | width of area 0, from the pins, read only |
//! | | 13:2, 0 | width of the areas 6 to 1, PORTEN |
//! | WCR1, WCR2, WCR3 (08, 0C, 10) | | idle cycles, waits, setup and hold |
//! | MCR (14) | | DRAM timing and refresh mode; 8:7 bus width |
//! | PCR (18) | | PCMCIA timing |
//! | RTCSR (1C) | 7, 6 | CMF: RTCNT reached RTCOR, CMIE |
//! | | 5:3 | clock: off, / 4, 16, 64, 256, 1024, 2048, 4096 |
//! | | 2, 1, 0 | OVF: RFCR passed its limit, OVIE, LMTS limit 512, not 1024 |
//! | RTCNT, RTCOR (20, 24) | 7:0 | refresh counter, its end |
//! | RFCR (28) | 9:0 | refreshes |
//! | SDMR2, SDMR3 (`FF90xxxx`, `FF94xxxx`) | | the address is the mode of the SDRAM |
//!
//! # Behaviour and quirks
//!
//! 1. **Keys.** The four refresh registers take words. RTCSR, RTCNT and RTCOR
//!    need `A5` in the upper byte, RFCR needs binary 101001 in its upper six
//!    bits. Other writes are ignored.
//! 2. **The refresh counter** goes back to zero as soon as it reaches RTCOR,
//!    so a period is RTCOR counts (\[2] figure 13.39: the highest value it shows
//!    is RTCOR - 1). RTCOR = 0 gives 256 counts.
//! 3. **CMF and OVF** clear when zero is written. A written one keeps them.
//! 4. **Every period counts in RFCR**, whatever MCR says about refreshing.
//! 5. **RFCR** goes back to zero with OVF at the limit. The manual says "exceeds
//!    the limit", but ten bits cannot hold 1024, so the limit is taken as the
//!    number of refreshes in a round (**medium** for 512).
//! 6. **Resets.** Only a power-on reset sets the registers.
//!
//! # Known unknowns
//!
//! - RTCNT is compared when it counts. The manual calls the comparison
//!   constant; a program that writes the value of RTCOR to it is not described.
//! - BCR3, BCR4 and some bits of BCR1 and WCR3 exist in the SH7750R only and
//!   are absent here.
//!
//! # References
//!
//! See the crate root header: \[2] §13.2, §13.3.4 and §13.3.5.
use top_state::pod_struct;

use crate::exception::Interrupt;
use crate::intc::Intc;
use crate::peripherals::bsc::{
    BCR1, BCR2, MCR, PCR, RFCR, RTCNT, RTCOR, RTCSR, SDMR2, SDMR3, WCR1, WCR2, WCR3,
};

const BCR1_WRITABLE: u32 = 0x033E_FFFD;
const BCR2_RESET: u32 = 0x3FFC;
const BCR2_WRITABLE: u32 = 0x3FFD;
/// WCR1 and WCR3 reset to all their implemented bits, as does WCR2.
const WCR1_WRITABLE: u32 = 0x7777_7777;
const WCR2_WRITABLE: u32 = 0xFFFE_EFFF;
const WCR3_WRITABLE: u32 = 0x0777_7777;
const MCR_WRITABLE: u32 = 0xF8BB_FFFF;

const CMF: u32 = 1 << 7;
const CMIE: u32 = 1 << 6;
const OVF: u32 = 1 << 2;
const OVIE: u32 = 1 << 1;
const LMTS: u32 = 1 << 0;

const KEY: u32 = 0xA5;
const RFCR_KEY: u32 = 0b10_1001;

/// Longest divider: the prescaler phase wraps there.
const PRESCALER_WRAP: u32 = 4096;

/// The bus state controller.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Bsc {
    /// Levels of the pins MD7 to MD0 at power-on.
    mode: u32,
    bcr1: u32,
    bcr2: u32,
    /// WCR1 to WCR3.
    wcr: [u32; 3],
    mcr: u32,
    pcr: u32,
    rtcsr: u32,
    rtcnt: u32,
    rtcor: u32,
    rfcr: u32,
    /// Low address bits of the last writes to SDMR2 and SDMR3.
    sdmr: [u32; 2],
    /// Bus clocks modulo the longest divider.
    phase: u32,
}
pod_struct!(Bsc {
    1 => mode: u32,
    2 => bcr1: u32,
    3 => bcr2: u32,
    4 => wcr: [u32; 3],
    5 => mcr: u32,
    6 => pcr: u32,
    7 => rtcsr: u32,
    8 => rtcnt: u32 => 0..0x100,
    9 => rtcor: u32 => 0..0x100,
    10 => rfcr: u32 => 0..0x400,
    11 => sdmr: [u32; 2],
    12 => phase: u32 => 0..PRESCALER_WRAP,
});

impl Bsc {
    /// State after a power-on reset. `mode` holds the levels of the pins MD7
    /// to MD0, one bit each; MD7 to MD3 matter here.
    #[must_use]
    pub const fn new(mode: u32) -> Self {
        const fn pin(mode: u32, n: u32) -> u32 {
            mode >> n & 1
        }
        Self {
            mode,
            // MD6 and MD7 are inverted, MD5 is not.
            bcr1: pin(mode, 5) << 31 | (pin(mode, 7) ^ 1) << 30 | (pin(mode, 6) ^ 1) << 29,
            bcr2: pin(mode, 4) << 15 | pin(mode, 3) << 14 | BCR2_RESET,
            wcr: [WCR1_WRITABLE, WCR2_WRITABLE, WCR3_WRITABLE],
            mcr: 0,
            pcr: 0,
            rtcsr: 0,
            rtcnt: 0,
            rtcor: 0,
            rfcr: 0,
            sdmr: [0; 2],
            phase: 0,
        }
    }

    /// A power-on reset. A manual reset does nothing here, and the refresh
    /// timer runs through it.
    pub const fn reset(&mut self) {
        *self = Self::new(self.mode);
    }

    /// Reads a register at its P4 address; `None` when there is none that can
    /// be read.
    #[must_use]
    pub const fn read(&self, address: u32) -> Option<u32> {
        Some(match address {
            BCR1 => self.bcr1,
            BCR2 => self.bcr2,
            WCR1 => self.wcr[0],
            WCR2 => self.wcr[1],
            WCR3 => self.wcr[2],
            MCR => self.mcr,
            PCR => self.pcr,
            RTCSR => self.rtcsr,
            RTCNT => self.rtcnt,
            RTCOR => self.rtcor,
            RFCR => self.rfcr,
            _ => return None,
        })
    }

    /// Writes a register at its P4 address. False when there is none.
    pub const fn write(&mut self, address: u32, value: u32) -> bool {
        let keyed = value >> 8 & 0xFF == KEY;
        let byte = value & 0xFF;
        match address {
            BCR1 => self.bcr1 = self.bcr1 & !BCR1_WRITABLE | value & BCR1_WRITABLE,
            BCR2 => self.bcr2 = self.bcr2 & !BCR2_WRITABLE | value & BCR2_WRITABLE,
            WCR1 => self.wcr[0] = value & WCR1_WRITABLE,
            WCR2 => self.wcr[1] = value & WCR2_WRITABLE,
            WCR3 => self.wcr[2] = value & WCR3_WRITABLE,
            MCR => self.mcr = value & MCR_WRITABLE,
            PCR => self.pcr = value & 0xFFFF,
            RTCSR if keyed => {
                let flags = CMF | OVF;
                self.rtcsr = byte & !flags | self.rtcsr & byte & flags;
            }
            RTCNT if keyed => self.rtcnt = byte,
            RTCOR if keyed => self.rtcor = byte,
            RFCR if value >> 10 & 0x3F == RFCR_KEY => self.rfcr = value & 0x3FF,
            RTCSR | RTCNT | RTCOR | RFCR => {}
            _ => match address & 0xFFFF_0000 {
                SDMR2 => self.sdmr[0] = address & 0xFFFF,
                SDMR3 => self.sdmr[1] = address & 0xFFFF,
                _ => return false,
            },
        }
        true
    }

    /// The mode that the program set in the SDRAM of area 2 or 3, as the chip
    /// sees it: its address pins start at A3 on a bus of 64 bits and at A2 on
    /// one of 32 bits.
    #[must_use]
    pub const fn sdram_mode(&self, area: usize) -> u32 {
        let shift = if self.mcr & 0x180 == 0 { 3 } else { 2 };
        self.sdmr[(area == 3) as usize] >> shift
    }

    /// Divider of the bus clock, or `None` while the counter is off.
    const fn divider(&self) -> Option<u32> {
        match self.rtcsr >> 3 & 7 {
            0 => None,
            1 => Some(4),
            2 => Some(16),
            3 => Some(64),
            4 => Some(256),
            5 => Some(1024),
            6 => Some(2048),
            _ => Some(4096),
        }
    }

    /// Counts in a full period.
    const fn period(&self) -> u32 {
        if self.rtcor == 0 { 0x100 } else { self.rtcor }
    }

    /// Counts until the counter reaches RTCOR. A counter beyond it goes round.
    const fn until_match(&self) -> u32 {
        let left = self.rtcor.wrapping_sub(self.rtcnt) & 0xFF;
        if left == 0 { 0x100 } else { left }
    }

    /// Refreshes in a round of RFCR.
    const fn limit(&self) -> u32 {
        if self.rtcsr & LMTS == 0 { 1024 } else { 512 }
    }

    /// Refreshes until OVF; one from a count beyond the limit.
    const fn until_overflow(&self) -> u32 {
        if self.rfcr < self.limit() {
            self.limit() - self.rfcr
        } else {
            1
        }
    }

    /// Advances by `clocks` bus clocks.
    pub const fn advance(&mut self, clocks: u32) {
        if let Some(divider) = self.divider() {
            let phase = self.phase % divider;
            self.count(clocks / divider + (clocks % divider + phase) / divider);
        }
        self.phase = (self.phase + clocks % PRESCALER_WRAP) % PRESCALER_WRAP;
    }

    const fn count(&mut self, counts: u32) {
        let first = self.until_match();
        if counts < first {
            self.rtcnt = (self.rtcnt + counts) & 0xFF;
            return;
        }
        let past = counts - first;
        self.rtcnt = past % self.period();
        self.rtcsr |= CMF;
        let refreshes = past / self.period() + 1;
        let overflow = self.until_overflow();
        if refreshes < overflow {
            self.rfcr += refreshes;
        } else {
            self.rfcr = (refreshes - overflow) % self.limit();
            self.rtcsr |= OVF;
        }
    }

    /// Bus clocks until a flag raises a new interrupt request, or `None` when
    /// none can.
    #[must_use]
    pub const fn clocks_to_event(&self) -> Option<u32> {
        let Some(divider) = self.divider() else {
            return None;
        };
        let refreshes = if self.rtcsr & (CMF | CMIE) == CMIE {
            1
        } else if self.rtcsr & (OVF | OVIE) == OVIE {
            self.until_overflow()
        } else {
            return None;
        };
        let counts = self.until_match() + (refreshes - 1) * self.period();
        Some(counts * divider - self.phase % divider)
    }

    /// Drives the two request lines of the interrupt controller.
    pub const fn drive(&self, intc: &mut Intc) {
        let compare = CMF | CMIE;
        let overflow = OVF | OVIE;
        intc.set_source(Interrupt::RefRcmi, self.rtcsr & compare == compare);
        intc.set_source(Interrupt::RefRovi, self.rtcsr & overflow == overflow);
    }
}
