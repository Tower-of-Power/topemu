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
//! | CCR | 7 C-Int-Inh, 4 C-Clk-Sel (1 = external clock), 2 C-Start (write), 1 C-Stat (read); bits 6, 5, 3, 2 and 0 read as set |
//! | CCSR | 7 CC-Int-Inh, 4 CC-Int-Lev, 3 CC-Sig, 2 CC-Smp (read), 1 CC-Wr, 0 CC-Rd (read); bits 6 and 5 read as set |
//! | CDTR | byte to send |
//! | CDRR | byte received (read) |
//!
//! # Behaviour and quirks
//!
//! From \[1]:
//!
//! 1. Writing C-Start begins an exchange, and C-Stat reads set until it
//!    ends. A start while one runs has no effect, and nothing cancels it.
//!    With the internal clock it ends after 3,200 processor clocks. With the
//!    external clock it waits for the other console; alone, it never ends.
//!    Changing the clock selection does not abort it.
//! 2. The byte received with no console connected is undefined. The project
//!    choice is `0xFF`, an idle line that is high.
//! 3. The end of an exchange requests interrupt level 3 unless C-Int-Inh
//!    is set; setting C-Int-Inh releases that request.
//! 4. The auxiliary signal behaves as if the other console had the same
//!    settings: CC-Rd reads CC-Wr, and the end of an exchange sets CC-Smp to
//!    CC-Sig and CC-Rd.
//! 5. If CC-Smp then equals CC-Int-Lev and CC-Int-Inh is clear, that is a
//!    second request on level 3, released by setting CC-Int-Inh.
//! 6. After reset the fields of CCR are zero and those of CCSR are set.
//!
//! # References
//!
//! 1. Guy Perfect, *Virtual Boy Sacred Tech Scroll*, section
//!    "Communication Port".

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
/// Bits of CCR that always read as set.
const CCR_READ_SET: u8 = 0x69 | START;

/// CCSR bit 0, read: the signal now.
pub const SIGNAL_READ: u8 = 1 << 0;
/// CCSR bit 1: the signal this console sets.
pub const SIGNAL_WRITE: u8 = 1 << 1;
/// CCSR bit 2, read: the signal sampled at the end of an exchange.
pub const SIGNAL_SAMPLE: u8 = 1 << 2;
/// CCSR bit 3: the signal to use at the end of an exchange.
pub const SIGNAL_AT_END: u8 = 1 << 3;
/// CCSR bit 4: the sample that requests an interrupt.
pub const SIGNAL_LEVEL: u8 = 1 << 4;

const CCSR_STORED: u8 = INTERRUPT_INHIBIT | SIGNAL_LEVEL | SIGNAL_AT_END | SIGNAL_WRITE;
/// Bits of CCSR that always read as set.
const CCSR_READ_SET: u8 = 0x60;

/// The port.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Link {
    /// The stored bits of CCR.
    control: u8,
    /// The stored bits of CCSR and CC-Smp.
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
    /// The signal interrupt request.
    signal_request: bool,
}

pod_struct!(Link {
    1 => control: u8,
    2 => auxiliary: u8,
    3 => transmit: u8,
    4 => receive: u8,
    5 => busy: bool,
    6 => left: u16 => 0..3_201,
    7 => request: bool,
    8 => signal_request: bool,
});

impl Default for Link {
    fn default() -> Self {
        Self::RESET
    }
}

impl Link {
    /// Reset state (behaviour 6).
    pub const RESET: Self = Self {
        control: 0,
        auxiliary: CCSR_STORED | SIGNAL_SAMPLE,
        transmit: 0,
        receive: 0,
        busy: false,
        left: 0,
        request: false,
        signal_request: false,
    };

    /// CCR.
    #[must_use]
    pub const fn read_control(self) -> u8 {
        self.control | CCR_READ_SET | if self.busy { BUSY } else { 0 }
    }

    /// CCSR (behaviour 4).
    #[must_use]
    pub const fn read_auxiliary(self) -> u8 {
        self.auxiliary | CCSR_READ_SET | self.signal()
    }

    /// CC-Rd: the signal this console sets, as if echoed (behaviour 4).
    const fn signal(self) -> u8 {
        if self.auxiliary & SIGNAL_WRITE != 0 {
            SIGNAL_READ
        } else {
            0
        }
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
        self.auxiliary = (self.auxiliary & SIGNAL_SAMPLE) | (value & CCSR_STORED);
        if value & INTERRUPT_INHIBIT != 0 {
            self.signal_request = false;
        }
    }

    /// A write to CDTR.
    pub fn write_transmit(&mut self, value: u8) {
        self.transmit = value;
    }

    /// The level of the interrupt request line (behaviours 3 and 5).
    #[must_use]
    pub const fn interrupt(self) -> bool {
        self.request || self.signal_request
    }

    /// Whether an exchange is currently running, for the debugger.
    #[must_use]
    pub const fn is_busy(self) -> bool {
        self.busy
    }

    /// Processor clocks left in an internal-clock exchange, for the debugger.
    #[must_use]
    pub const fn clocks_to_end(self) -> Option<u16> {
        if self.busy && self.control & EXTERNAL_CLOCK == 0 {
            Some(self.left)
        } else {
            None
        }
    }

    /// Whether the exchange-complete interrupt is asserted, for the debugger.
    #[must_use]
    pub const fn exchange_interrupt(self) -> bool {
        self.request
    }

    /// Whether the auxiliary-signal interrupt is asserted, for the debugger.
    #[must_use]
    pub const fn signal_interrupt(self) -> bool {
        self.signal_request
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
            if self.control & INTERRUPT_INHIBIT == 0 {
                self.request = true;
            }
            self.sample_signal();
        } else {
            // `clocks` is below `left` here, so it fits.
            self.left -= u16::try_from(clocks).unwrap_or(0);
        }
    }

    /// The end of an exchange samples the signal (behaviours 4 and 5).
    const fn sample_signal(&mut self) {
        let high = self.auxiliary & SIGNAL_AT_END != 0 && self.signal() != 0;
        if high {
            self.auxiliary |= SIGNAL_SAMPLE;
        } else {
            self.auxiliary &= !SIGNAL_SAMPLE;
        }
        let matches = high == (self.auxiliary & SIGNAL_LEVEL != 0);
        if matches && self.auxiliary & INTERRUPT_INHIBIT == 0 {
            self.signal_request = true;
        }
    }
}
