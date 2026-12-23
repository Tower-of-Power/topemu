// SPDX-License-Identifier: MPL-2.0
//! The timer and interrupt logic that the 3851 and the 3853 share (see the
//! `psu` module header, quirks 3 to 6, for the behaviour and its sources).

use top_state::Pod;

/// Periods of Φ per timer shift.
const PRESCALE: u8 = 31;
/// The state outside the timer sequence: the timer does not run.
const TIMER_STOPPED: u8 = 0xff;
/// The state in which the time-out is decoded.
const TIMER_TIME_OUT: u8 = 0xfe;
/// Divider value after a timer load: the first shift comes two periods later
/// (U-4065).
const LOAD_PRESET: u8 = PRESCALE - 2;
const CONTROL_MASK: u8 = 0b11;
const CONTROL_EXTERNAL: u8 = 0b01;
const CONTROL_TIMER: u8 = 0b11;
/// Vector bit that tells the two sources apart: 0 timer, 1 external.
const VECTOR_SOURCE_BIT: u16 = 0x0080;

/// No source requests service.
pub const SOURCE_NONE: u8 = 0;
/// The timer latch requests service.
pub const SOURCE_TIMER: u8 = 1;
/// The external latch requests service.
pub const SOURCE_EXTERNAL: u8 = 2;

/// Timer, control port and the two interrupt latches of one device.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Pod)]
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
    #[id(4)]
    pub timer_latch: bool,
    #[id(5)]
    pub external_latch: bool,
    /// EXT INT as seen in the previous cycle, for the edge.
    #[id(6)]
    pub external_level: bool,
    /// The source being acknowledged between ROMC 0F and 13.
    #[id(7)]
    pub acknowledged: u8,
}

impl InterruptLogic {
    /// The state used at power-on. The real contents are not specified
    /// (U-4065): latches clear, both sources disabled, timer stopped.
    pub const POWER_ON: Self = Self {
        timer: TIMER_STOPPED,
        divider: 0,
        control: 0,
        timer_latch: false,
        external_latch: false,
        external_level: false,
        acknowledged: SOURCE_NONE,
    };

    /// The source that requests service now: the one the control port
    /// enables, if its latch is set.
    #[must_use]
    pub const fn pending(self) -> u8 {
        match self.control & CONTROL_MASK {
            CONTROL_TIMER if self.timer_latch => SOURCE_TIMER,
            CONTROL_EXTERNAL if self.external_latch => SOURCE_EXTERNAL,
            _ => SOURCE_NONE,
        }
    }

    /// The device pulls INT REQ.
    #[must_use]
    pub const fn int_req(self) -> bool {
        self.pending() != SOURCE_NONE
    }

    /// The vector a device with this programmed value presents for a source.
    #[must_use]
    pub const fn vector(programmed: u16, source: u8) -> u16 {
        let base = programmed & !VECTOR_SOURCE_BIT;
        if source == SOURCE_EXTERNAL {
            base | VECTOR_SOURCE_BIT
        } else {
            base
        }
    }

    /// Advances the timer by one machine cycle of `phi` clock periods.
    pub(crate) fn run_timer(&mut self, phi: u8) {
        let mut count = self.divider.saturating_add(phi);
        while count >= PRESCALE {
            count -= PRESCALE;
            let timer = self.timer;
            if timer == TIMER_STOPPED {
                continue;
            }
            let feedback = !((timer >> 7) ^ (timer >> 5) ^ (timer >> 4) ^ (timer >> 3)) & 1;
            self.timer = (timer << 1) | feedback;
            if self.timer == TIMER_TIME_OUT {
                self.timer_latch = true;
            }
        }
        self.divider = count;
    }

    /// A write to the interrupt control port.
    pub(crate) fn write_control(&mut self, data: u8) {
        self.control = data & CONTROL_MASK;
        self.external_latch = false;
    }

    /// A write to the timer port.
    pub(crate) fn load_timer(&mut self, data: u8) {
        self.timer = data;
        self.divider = LOAD_PRESET;
        self.timer_latch = false;
    }

    /// ROMC 0F: remembers the source being served, if this device is the
    /// one that answers.
    pub(crate) fn begin_acknowledge(&mut self, priority_in: bool) {
        self.acknowledged = if priority_in {
            self.pending()
        } else {
            SOURCE_NONE
        };
    }

    /// ROMC 13: clears the latch that was served.
    pub(crate) fn end_acknowledge(&mut self) {
        match self.acknowledged {
            SOURCE_TIMER => self.timer_latch = false,
            SOURCE_EXTERNAL => self.external_latch = false,
            _ => {}
        }
        self.acknowledged = SOURCE_NONE;
    }

    /// Samples EXT INT at the end of a cycle: a falling edge sets the
    /// external latch while that source is enabled.
    pub(crate) fn sample_external(&mut self, ext_int: bool) {
        let enabled = self.control & CONTROL_MASK == CONTROL_EXTERNAL;
        if enabled && ext_int && !self.external_level {
            self.external_latch = true;
        }
        self.external_level = ext_int;
    }
}
