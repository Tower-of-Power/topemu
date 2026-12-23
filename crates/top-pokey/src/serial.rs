// SPDX-License-Identifier: MPL-2.0
//! Serial pin clocks, frame shifters and timer feedback.

use top_state::pod_struct;

use crate::in_init;

const RX_ASYNC: u8 = 0x10;
const TWO_TONE: u8 = 8;
const FORCE_BREAK: u8 = 0x80;

const SID: u8 = 1;
const EXTERNAL_CLOCK: u8 = 2;
const TIMER4_CLOCK: u8 = 4;
const TIMER2_CLOCK: u8 = 8;
const TWO_TONE_CLOCK: u8 = 16;
const TX_BIT: u8 = 32;
const ASYNC_RUNNING: u8 = 64;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) struct Serial {
    pub(crate) serin: u8,
    tx_queue: Option<u8>,
    tx_shift: u8,
    tx_cell: u8,
    tx_rising: u8,
    rx_shift: u8,
    rx_cell: u8,
    pins: u8,
}

pod_struct!(Serial {
    1 => serin: u8,
    2 => tx_queue: Option<u8>,
    3 => tx_shift: u8,
    4 => tx_cell: u8,
    5 => tx_rising: u8,
    6 => rx_shift: u8,
    7 => rx_cell: u8,
    8 => pins: u8,
});

const fn mode(skctl: u8) -> u8 {
    (skctl >> 4) & 7
}

impl Serial {
    /// All fields zero, for a scalar buffer that a save or load overwrites.
    pub(crate) const BLANK: Self = Self {
        serin: 0,
        tx_queue: None,
        tx_shift: 0,
        tx_cell: 0,
        tx_rising: 0,
        rx_shift: 0,
        rx_cell: 0,
        pins: 0,
    };

    /// Cold profile of quirk 1 (U-1935).
    pub(crate) const COLD: Self = Self {
        serin: 0,
        // SEROUT holds no byte, and INIT keeps both frame machines idle.
        tx_queue: None,
        tx_shift: 0,
        tx_cell: 0,
        tx_rising: 0,
        rx_shift: 0,
        rx_cell: 0,
        // SID is high. The external clock, the clock dividers and the stored
        // output bit are zero.
        pins: SID,
    };

    pub(crate) const fn write(&mut self, value: u8) {
        self.tx_queue = Some(value);
    }

    pub(crate) const fn hold_timers(&self, skctl: u8) -> bool {
        skctl & RX_ASYNC != 0 && self.pins & ASYNC_RUNNING == 0
    }

    pub(crate) const fn clock_output(&self, skctl: u8) -> Option<bool> {
        match mode(skctl) {
            2 | 6 => Some(self.pins & TIMER4_CLOCK != 0),
            _ => None,
        }
    }

    pub(crate) const fn output(&self, skctl: u8) -> bool {
        if skctl & TWO_TONE != 0 {
            self.pins & TWO_TONE_CLOCK != 0
        } else {
            skctl & FORCE_BREAK == 0 && self.pins & TX_BIT != 0
        }
    }

    pub(crate) fn control(&mut self, previous: u8, skctl: u8, irqst: &mut u8, skstat: &mut u8) {
        if skctl & TWO_TONE == 0 {
            self.pins &= !TWO_TONE_CLOCK;
        }
        if mode(skctl) == 0 {
            self.pins &= !(TIMER4_CLOCK | TIMER2_CLOCK);
            self.tx_rising = 0;
        }
        if in_init(skctl) {
            self.tx_cell = 0;
            self.tx_queue = None;
            self.tx_rising = 0;
            self.abort_receive(skstat);
            *irqst &= !8;
        } else if (previous ^ skctl) & RX_ASYNC != 0 {
            self.abort_receive(skstat);
        }
    }

    pub(crate) fn set_inputs(
        &mut self,
        sid: bool,
        clock: bool,
        skctl: u8,
        irqst: &mut u8,
        skstat: &mut u8,
        irqen: u8,
    ) {
        let previous = self.pins;
        self.pins = (self.pins & !(SID | EXTERNAL_CLOCK)) | u8::from(sid) | (u8::from(clock) << 1);
        *skstat = (*skstat & !0x10) | (u8::from(sid) << 4);
        if in_init(skctl) {
            return;
        }

        if !sid && previous & SID != 0 && self.hold_timers(skctl) {
            self.pins = (self.pins | ASYNC_RUNNING) & !TIMER4_CLOCK;
        }
        if (previous ^ self.pins) & EXTERNAL_CLOCK != 0 {
            if clock && mode(skctl) <= 1 {
                self.transmit(irqst, irqen);
            } else if !clock && matches!(mode(skctl), 0 | 4) {
                self.receive(irqst, skstat, irqen);
            }
        }
    }

    pub(crate) const fn quiet_without_pulses(&self, skctl: u8) -> bool {
        self.tx_rising == 0 || in_init(skctl)
    }

    pub(crate) fn clock(
        &mut self,
        pulses: [bool; 4],
        skctl: u8,
        irqst: &mut u8,
        skstat: &mut u8,
        irqen: u8,
    ) -> bool {
        // Mode zero has no internal source, but a loaded transmit pipeline can still drain.
        if (self.tx_rising != 0 || skctl & 0x70 != 0 && (pulses[1] || pulses[3])) && !in_init(skctl)
        {
            self.clock_internal(pulses, skctl, irqst, skstat, irqen);
        }
        let resync = skctl & TWO_TONE != 0
            && (pulses[1] || (pulses[0] && skctl & FORCE_BREAK == 0 && self.pins & TX_BIT != 0));
        if resync {
            self.pins ^= TWO_TONE_CLOCK;
        }
        resync
    }

    fn clock_internal(
        &mut self,
        pulses: [bool; 4],
        skctl: u8,
        irqst: &mut u8,
        skstat: &mut u8,
        irqen: u8,
    ) {
        if self.tx_rising & 1 != 0 {
            self.transmit(irqst, irqen);
        }
        self.tx_rising >>= 1;

        let mode = mode(skctl);
        if pulses[1] && mode >= 6 {
            self.pins ^= TIMER2_CLOCK;
            if self.pins & TIMER2_CLOCK != 0 {
                self.tx_rising |= 2;
            }
        }
        if pulses[3] && mode != 0 && !self.hold_timers(skctl) {
            self.pins ^= TIMER4_CLOCK;
            let rising = self.pins & TIMER4_CLOCK != 0;
            if rising && (2..=5).contains(&mode) {
                self.tx_rising |= 2;
            }
            match mode {
                2 | 6 if !rising => self.receive(irqst, skstat, irqen),
                1 | 3 | 5 | 7 if rising => self.receive(irqst, skstat, irqen),
                _ => {}
            }
        }
    }

    fn transmit(&mut self, irqst: &mut u8, irqen: u8) {
        match self.tx_cell {
            0 | 10 => {
                if let Some(byte) = self.tx_queue.take() {
                    self.tx_shift = byte;
                    self.tx_cell = 1;
                    self.pins &= !TX_BIT;
                    *irqst = (*irqst | 8) & !(irqen & 0x10);
                } else {
                    self.tx_cell = 0;
                    *irqst &= !8;
                }
            }
            9 => {
                self.tx_cell = 10;
                self.pins |= TX_BIT;
            }
            _ => {
                self.tx_cell += 1;
                self.pins = (self.pins & !TX_BIT) | ((self.tx_shift & 1) << 5);
                self.tx_shift >>= 1;
            }
        }
    }

    fn receive(&mut self, irqst: &mut u8, skstat: &mut u8, irqen: u8) {
        let sid = self.pins & SID != 0;
        match self.rx_cell {
            0 if sid => self.abort_receive(skstat),
            0 => {
                self.rx_shift = 0;
                self.rx_cell = 1;
                *skstat &= !2;
            }
            9 => {
                self.serin = self.rx_shift;
                if !sid {
                    *skstat &= !0x80;
                }
                if *irqst & 0x20 == 0 {
                    *skstat &= !0x20;
                }
                *irqst &= !(irqen & 0x20);
                self.abort_receive(skstat);
            }
            _ => {
                self.rx_shift = (self.rx_shift >> 1) | (u8::from(sid) << 7);
                self.rx_cell += 1;
            }
        }
    }

    fn abort_receive(&mut self, skstat: &mut u8) {
        self.rx_cell = 0;
        self.pins &= !ASYNC_RUNNING;
        *skstat |= 2;
    }

    pub(crate) const fn valid(&self) -> bool {
        self.tx_cell <= 10 && self.rx_cell <= 9 && self.tx_rising <= 3 && self.pins < 128
    }
}

#[cfg(test)]
mod reference {
    use super::*;

    impl Serial {
        pub(crate) fn reference_clock(
            &mut self,
            pulses: [bool; 4],
            skctl: u8,
            irqst: &mut u8,
            skstat: &mut u8,
            irqen: u8,
        ) -> bool {
            if !in_init(skctl) {
                self.clock_internal(pulses, skctl, irqst, skstat, irqen);
            }
            let resync = skctl & TWO_TONE != 0
                && (pulses[1]
                    || (pulses[0] && skctl & FORCE_BREAK == 0 && self.pins & TX_BIT != 0));
            if resync {
                self.pins ^= TWO_TONE_CLOCK;
            }
            resync
        }
    }
}
