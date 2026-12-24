// SPDX-License-Identifier: MPL-2.0
//! The timer and interrupt logic that the 3851 and the 3853 share (see the
//! `psu` module header, quirks 3 to 8, for the behaviour and its sources).

use top_state::{Pod, StateError};

use crate::romc::Romc;

/// Periods of Φ per timer shift.
const PRESCALE: u8 = 31;
/// The state outside the timer sequence: the timer does not run.
const TIMER_STOPPED: u8 = 0xff;
/// The state in which the time-out is decoded.
const TIMER_TIME_OUT: u8 = 0xfe;
/// Divider value after a timer load: the first shift comes two periods later.
const LOAD_PRESET: u8 = PRESCALE - 2;
const CONTROL_MASK: u8 = 0b11;
const CONTROL_EXTERNAL: u8 = 0b01;
const CONTROL_TIMER: u8 = 0b11;
/// Vector bit that tells the two sources apart: 0 timer, 1 external.
const VECTOR_SOURCE_BIT: u16 = 0x0080;

/// Timer, control port and the interrupt flip-flops of one device.
///
/// An event passes three flip-flops, one per machine cycle: the
/// synchronising one, the interrupt latch of its source and the service
/// request.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Pod)]
#[allow(clippy::struct_excessive_bools)] // One field per flip-flop of the chip.
pub struct InterruptLogic {
    /// The timer shift register.
    #[id(1)]
    pub timer: u8,
    /// Periods of Φ counted towards the next shift, 0 to 30.
    #[id(2)]
    pub divider: u8,
    /// Interrupt control, two bits.
    #[id(3)]
    pub control: u8,
    /// A time-out happened in the previous cycle.
    #[id(4)]
    pub timer_sync: bool,
    /// The timer interrupt flip-flop.
    #[id(5)]
    pub timer_latch: bool,
    /// EXT INT as seen in the previous cycle, for the edge.
    #[id(6)]
    pub external_level: bool,
    /// EXT INT fell in the previous cycle.
    #[id(7)]
    pub external_sync: bool,
    /// The external interrupt flip-flop.
    #[id(8)]
    pub external_latch: bool,
    /// The service request flip-flop.
    #[id(9)]
    pub service_request: bool,
    /// An acknowledge is in progress on the bus, for this device or another:
    /// from ROMC 10 to ROMC 13 the service request cannot become set.
    #[id(10)]
    pub frozen: bool,
}

impl InterruptLogic {
    /// The state used at power-on. The real contents are not specified
    /// (U-4065): flip-flops clear, both sources disabled, timer stopped.
    pub const POWER_ON: Self = Self {
        timer: TIMER_STOPPED,
        divider: 0,
        control: 0,
        timer_sync: false,
        timer_latch: false,
        external_level: false,
        external_sync: false,
        external_latch: false,
        service_request: false,
        frozen: false,
    };

    /// # Errors
    /// Rejects a divider or a control value the chip cannot hold.
    pub(crate) const fn validate(self) -> Result<(), StateError> {
        if self.divider >= PRESCALE || self.control & !CONTROL_MASK != 0 {
            return Err(StateError::InvalidScalar);
        }
        Ok(())
    }

    /// The device pulls INT REQ: it has a service request and no device
    /// earlier in the chain has one.
    #[must_use]
    pub const fn int_req(self, priority_in: bool) -> bool {
        priority_in && self.service_request
    }

    /// The PRI OUT pin, which is PRI IN of the next device in the chain.
    #[must_use]
    pub const fn priority_out(self, priority_in: bool) -> bool {
        priority_in && !self.service_request
    }

    /// The vector a device with this programmed value presents. The control
    /// port supplies bit 7: 0 while it selects the timer, 1 otherwise.
    #[must_use]
    pub const fn vector(self, programmed: u16) -> u16 {
        if self.control & CONTROL_MASK == CONTROL_TIMER {
            programmed & !VECTOR_SOURCE_BIT
        } else {
            programmed | VECTOR_SOURCE_BIT
        }
    }

    /// The source the control port enables has its flip-flop set.
    const fn enabled_latch(self) -> bool {
        match self.control & CONTROL_MASK {
            CONTROL_TIMER => self.timer_latch,
            CONTROL_EXTERNAL => self.external_latch,
            _ => false,
        }
    }

    /// Ends one machine cycle of `phi` clock periods with this ROMC state.
    /// Port writes of the same cycle follow, through
    /// [`Self::write_control`] and [`Self::load_timer`].
    pub(crate) fn end_cycle(&mut self, romc: Romc, phi: u8, ext_int: bool, priority_in: bool) {
        let before = *self;
        if matches!(romc, Romc::FreezeInterrupt) {
            self.frozen = true;
        }
        self.service_request |= before.enabled_latch() && !self.frozen;
        self.timer_latch |= before.timer_sync;
        self.external_latch |=
            before.external_sync && before.control & CONTROL_MASK == CONTROL_EXTERNAL;
        self.external_sync = ext_int && !before.external_level;
        self.external_level = ext_int;
        self.timer_sync = self.run_timer(phi);

        if matches!(romc, Romc::InterruptVectorHigh) {
            self.frozen = false;
            if before.int_req(priority_in) {
                self.service_request = false;
                match before.control & CONTROL_MASK {
                    CONTROL_TIMER => self.timer_latch = false,
                    _ => self.external_latch = false,
                }
            }
        }
    }

    /// Advances the timer; true when it reached the time-out state.
    fn run_timer(&mut self, phi: u8) -> bool {
        let mut time_out = false;
        let mut count = self.divider.saturating_add(phi);
        while count >= PRESCALE {
            count -= PRESCALE;
            let timer = self.timer;
            if timer == TIMER_STOPPED {
                continue;
            }
            let feedback = !((timer >> 7) ^ (timer >> 5) ^ (timer >> 4) ^ (timer >> 3)) & 1;
            self.timer = (timer << 1) | feedback;
            time_out |= self.timer == TIMER_TIME_OUT;
        }
        self.divider = count;
        time_out
    }

    /// A write to the interrupt control port.
    pub(crate) fn write_control(&mut self, data: u8) {
        self.control = data & CONTROL_MASK;
        self.external_latch = false;
        self.service_request = false;
    }

    /// A write to the timer port. A time-out still in the synchronising
    /// flip-flop is dropped too (U-4065). The service request stays.
    pub(crate) fn load_timer(&mut self, data: u8) {
        self.timer = data;
        self.divider = LOAD_PRESET;
        self.timer_sync = false;
        self.timer_latch = false;
    }
}
