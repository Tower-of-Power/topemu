// SPDX-License-Identifier: MPL-2.0
//! The Virtual Boy link port, with nothing connected.
//!
//! # Overview
//!
//! A serial port that exchanges one byte in 160 µs, eight bits at 50 kHz,
//! with a clock supplied by this console or by the other one, plus one
//! auxiliary line (COMCNT). The cable was never sold. This model is the
//! port of a console alone (plan D11) \[1].
//!
//! # Register / port map
//!
//! | Register | Bits |
//! |---|---|
//! | CCR | 7 C-Int-Inh, 4 C-Clk-Sel (1 = external clock), 2 C-Start (write), 1 C-Stat (read) |
//! | CCSR | 7 CC-Int-Inh, 4 CC-Int-Lev, 3 CC-Sig, 2 CC-Smp (read), 1 CC-Wr, 0 CC-Rd (read) |
//! | CDTR | byte to send |
//! | CDRR | byte received (read) |
//!
//! # Behaviour and quirks
//!
//! All `doc-recalled` \[1]; ticket VB-LINK re-reads the section.
//!
//! 1. Writing C-Start begins an exchange and C-Stat reads set until it
//!    ends. With the internal clock it ends after 3,200 processor clocks.
//!    With the external clock it waits for the other console; alone, it
//!    never ends.
//! 2. With nothing connected the data input idles high, so a finished
//!    exchange receives `0xFF`, and the COMCNT input reads high.
//! 3. The end of an exchange requests interrupt level 3 unless C-Int-Inh
//!    is set; writing C-Int-Inh set releases the request.
//! 4. The COMCNT interrupt needs a level change on the input, which never
//!    happens alone.
//!
//! # References
//!
//! 1. Guy Perfect, *Virtual Boy Sacred Tech Scroll*, section
//!    "Communication".

use top_state::pod_struct;

/// Processor clocks of one exchange on the internal clock.
pub const EXCHANGE_CLOCKS: u16 = 3_200;

/// CCR bit 1, read: an exchange is running.
pub const BUSY: u8 = 1 << 1;
/// CCR bit 2, write: start an exchange.
pub const START: u8 = 1 << 2;
/// CCR bit 4: use the other console's clock.
pub const EXTERNAL_CLOCK: u8 = 1 << 4;
/// CCR bit 7: inhibit and release the exchange interrupt.
pub const INTERRUPT_INHIBIT: u8 = 1 << 7;

const CCR_STORED: u8 = EXTERNAL_CLOCK | INTERRUPT_INHIBIT;
const CCSR_STORED: u8 = 0x9a;
/// CCSR bits 2 and 0: the COMCNT input, high with nothing connected.
const CCSR_INPUT_HIGH: u8 = 0x05;

/// The port.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Link {
    /// The stored bits of CCR.
    control: u8,
    /// The stored bits of CCSR.
    auxiliary: u8,
    /// CDTR.
    transmit: u8,
    /// CDRR.
    receive: u8,
    /// An exchange is running.
    busy: bool,
    /// Processor clocks left of an internal-clock exchange.
    left: u16,
    /// The exchange interrupt request.
    request: bool,
}

pod_struct!(Link {
    1 => control: u8,
    2 => auxiliary: u8,
    3 => transmit: u8,
    4 => receive: u8,
    5 => busy: bool,
    6 => left: u16 => 0..3_201,
    7 => request: bool,
});

impl Default for Link {
    fn default() -> Self {
        Self::RESET
    }
}

impl Link {
    /// Reset state: idle, interrupts not inhibited.
    pub const RESET: Self = Self {
        control: 0,
        auxiliary: 0,
        transmit: 0,
        receive: 0,
        busy: false,
        left: 0,
        request: false,
    };

    /// CCR.
    #[must_use]
    pub const fn read_control(self) -> u8 {
        self.control | if self.busy { BUSY } else { 0 }
    }

    /// CCSR (behaviour 2).
    #[must_use]
    pub const fn read_auxiliary(self) -> u8 {
        self.auxiliary | CCSR_INPUT_HIGH
    }

    /// CDTR.
    #[must_use]
    pub const fn read_transmit(self) -> u8 {
        self.transmit
    }

    /// CDRR.
    #[must_use]
    pub const fn read_receive(self) -> u8 {
        self.receive
    }

    /// A write to CCR (behaviours 1 and 3).
    pub fn write_control(&mut self, value: u8) {
        self.control = value & CCR_STORED;
        if value & INTERRUPT_INHIBIT != 0 {
            self.request = false;
        }
        if value & START != 0 && !self.busy {
            self.busy = true;
            self.left = EXCHANGE_CLOCKS;
        }
    }

    /// A write to CCSR.
    pub fn write_auxiliary(&mut self, value: u8) {
        self.auxiliary = value & CCSR_STORED;
    }

    /// A write to CDTR.
    pub fn write_transmit(&mut self, value: u8) {
        self.transmit = value;
    }

    /// The level of the interrupt request line (behaviour 3).
    #[must_use]
    pub const fn interrupt(self) -> bool {
        self.request
    }

    /// Advance by processor clocks.
    pub fn advance(&mut self, clocks: u32) {
        if !self.busy || self.control & EXTERNAL_CLOCK != 0 {
            return;
        }
        if clocks >= u32::from(self.left) {
            self.left = 0;
            self.busy = false;
            self.receive = 0xff;
            self.request = self.control & INTERRUPT_INHIBIT == 0;
        } else {
            // `clocks` is below `left` here, so it fits.
            self.left -= u16::try_from(clocks).unwrap_or(0);
        }
    }
}
