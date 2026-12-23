// SPDX-License-Identifier: MPL-2.0
//! KR1/KR2 keyboard scanner and POT comparator/counter.

use top_state::pod_struct;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) struct Keyboard {
    pub(crate) code: u8,
    pub(crate) kbcode: u8,
    captured: u8,
    phase: u8,
    modifiers: u8,
}

pod_struct!(Keyboard {
    1 => code: u8,
    2 => kbcode: u8,
    3 => captured: u8,
    4 => phase: u8,
    5 => modifiers: u8,
});

const IDLE: u8 = 0;
const CONFIRM_PRESS: u8 = 1;
const HELD: u8 = 2;
const CONFIRM_RELEASE: u8 = 3;

impl Keyboard {
    /// Cold profile of quirk 1 (U-1935).
    pub(crate) const COLD: Self = Self {
        // SKCTL zero disables the scan, which holds the counter at zero and
        // the state machine idle (quirk 8).
        code: 0,
        phase: IDLE,
        // Written when a press is first seen, before it is compared.
        captured: 0,
        kbcode: 0,
        // Shift, Control and BREAK as last sampled: released.
        modifiers: 0,
    };

    pub(crate) fn disable(&mut self, status: &mut u8) {
        self.code = 0;
        self.phase = IDLE;
        *status |= 4;
    }

    pub(crate) fn sample(
        &mut self,
        kr1: bool,
        kr2: bool,
        debounce: bool,
        irqst: u8,
        status: &mut u8,
    ) -> u8 {
        let code = self.code;
        self.code = (code + 1) & 63;
        let mut irq = self.sample_modifier(code, kr2, status);
        let matches = !debounce || code == self.captured;
        match self.phase {
            IDLE if kr1 => {
                self.captured = code;
                self.phase = CONFIRM_PRESS;
            }
            CONFIRM_PRESS if matches && kr1 => {
                self.kbcode = code | (self.modifiers & 0xc0);
                self.phase = HELD;
                *status &= !4;
                if irqst & 0x40 == 0 {
                    *status &= !0x40;
                }
                irq |= 0x40;
            }
            CONFIRM_PRESS if matches || kr1 => self.phase = IDLE,
            HELD if matches && !kr1 => self.phase = CONFIRM_RELEASE,
            CONFIRM_RELEASE if matches && kr1 => self.phase = HELD,
            CONFIRM_RELEASE if matches => {
                self.phase = IDLE;
                *status |= 4;
            }
            _ => {}
        }
        irq
    }

    fn sample_modifier(&mut self, code: u8, asserted: bool, status: &mut u8) -> u8 {
        let mask = match code {
            0 => 0x80,
            0x10 => {
                *status = (*status & !8) | (u8::from(!asserted) << 3);
                0x40
            }
            0x30 => 1,
            _ => return 0,
        };
        let new_break = mask == 1 && asserted && self.modifiers & mask == 0;
        self.modifiers = (self.modifiers & !mask) | (u8::from(asserted) * mask);
        if new_break { 0x80 } else { 0 }
    }

    pub(crate) const fn valid(self) -> bool {
        self.code < 64
            && self.captured < 64
            && self.phase <= CONFIRM_RELEASE
            && self.modifiers & 0x3e == 0
    }
}

const POT_THRESHOLD: u32 = 0x4000_0000;
const POT_CAP: u32 = 0x9666_6666;
const DISCHARGE: u32 = 0x0393_6c71;
const GROUND: u32 = u32::MAX;
const LEVEL_LOW: u32 = u32::MAX - 1;
const LEVEL_HIGH: u32 = u32::MAX - 2;

/// Electrical input to one POT comparator.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum PotInput {
    /// No charging current.
    #[default]
    Open,
    /// Ground the input and immediately discharge its stored charge.
    Grounded,
    /// Charge units per input clock, capped at the comparator threshold.
    Charge(u32),
    /// Override the comparator level without imposing a charge.
    Level(bool),
}

/// Read-only snapshot of one pot input and its captured result.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct PotState {
    /// Stored charge in the chip's integer charge units.
    pub charge: u32,
    /// Current comparator level, including any external override.
    pub above_threshold: bool,
    /// Whether the register tracks the live counter.
    pub tracking: bool,
    /// Last completed conversion value, retained while tracking.
    pub latch: u8,
}

impl PotInput {
    /// Convert a position expressed in 1/65536 of a slow tick to a charge rate.
    #[must_use]
    pub fn from_position(position: u32) -> Self {
        let rate = (u64::from(POT_THRESHOLD) * 65536) / (114 * u64::from(position.max(1)));
        Self::Charge(u32::try_from(rate.min(u64::from(POT_THRESHOLD))).unwrap_or(POT_THRESHOLD))
    }

    fn encode(self) -> u32 {
        match self {
            Self::Open => 0,
            Self::Grounded => GROUND,
            Self::Charge(rate) => rate.min(POT_THRESHOLD),
            Self::Level(false) => LEVEL_LOW,
            Self::Level(true) => LEVEL_HIGH,
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) struct Pots {
    inputs: [u32; 8],
    charges: [u32; 8],
    latches: [u8; 8],
    pub(crate) tracking: u8,
    count: u8,
    active: bool,
    fast: bool,
    mode_delay: u8,
    requested_fast: bool,
    start_delay: u8,
}

pod_struct!(Pots {
    1 => inputs: [u32; 8],
    2 => charges: [u32; 8],
    3 => latches: [u8; 8],
    4 => tracking: u8,
    5 => count: u8,
    6 => active: bool,
    7 => fast: bool,
    8 => mode_delay: u8,
    9 => requested_fast: bool,
    10 => start_delay: u8,
});

// Derived from the saved inputs and charges at a cut.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct PotClock {
    moving: u8,
    below: u8,
}

impl PotClock {
    pub(crate) fn new(pots: &Pots) -> Self {
        let mut clock = Self::default();
        for i in 0..8 {
            clock.below |= u8::from(pots.below_threshold(i)) << i;
        }
        clock.select_moving(pots);
        clock
    }

    pub(crate) fn select_moving(&mut self, pots: &Pots) {
        let discharge = pots.discharge();
        self.moving = 0;
        for (i, (&charge, &input)) in pots.charges.iter().zip(&pots.inputs).enumerate() {
            let moving = if discharge {
                charge != 0
            } else {
                // Even a zero-rate input clamps a loaded charge above the cap.
                input <= POT_THRESHOLD && (charge > POT_CAP || input != 0 && charge < POT_CAP)
            };
            self.moving |= u8::from(moving) << i;
        }
    }
}

impl Pots {
    /// Cold profile of quirk 1 (U-1935).
    pub(crate) const COLD: Self = Self {
        // `PotInput::Open` on every line until the board publishes its pins.
        inputs: [0; 8],
        // Idle in slow mode keeps the discharge switch on (quirk 9).
        charges: [0; 8],
        latches: [0; 8],
        // ALLPOT reads zero: no scan has started.
        tracking: 0,
        count: 0,
        active: false,
        start_delay: 0,
        // SKCTL[2] is zero, with no mode change in progress.
        fast: false,
        requested_fast: false,
        mode_delay: 0,
    };

    pub(crate) fn state(&self) -> [PotState; 8] {
        core::array::from_fn(|i| PotState {
            charge: self.charges[i],
            above_threshold: !self.below_threshold(i),
            tracking: self.tracking & (1 << i) != 0,
            latch: self.latches[i],
        })
    }

    pub(crate) const fn discharge(&self) -> bool {
        !self.active && !self.fast
    }

    pub(crate) const fn select_fast(&mut self, fast: bool) {
        self.mode_delay = 2;
        self.requested_fast = fast;
    }

    pub(crate) fn set_inputs(&mut self, inputs: [PotInput; 8]) {
        self.inputs = inputs.map(PotInput::encode);
        for (i, &input) in self.inputs.iter().enumerate() {
            if input == GROUND {
                self.charges[i] = 0;
                if self.active {
                    self.tracking |= 1 << i;
                }
            }
        }
    }

    fn below_threshold(&self, channel: usize) -> bool {
        match self.inputs[channel] {
            GROUND | LEVEL_LOW => true,
            LEVEL_HIGH => false,
            _ => self.charges[channel] < POT_THRESHOLD,
        }
    }

    pub(crate) fn start(&mut self) {
        self.active = true;
        self.count = 0;
        self.start_delay = 2;
        self.tracking = 0;
        self.sample();
    }

    pub(crate) fn read(&self, channel: usize, before_tap: bool) -> u8 {
        if self.tracking & (1 << channel) == 0 {
            self.latches[channel]
        } else if (self.fast && self.start_delay == 0)
            || (!self.fast && self.count < 228 && before_tap)
        {
            self.count & (self.count + 1)
        } else {
            self.count
        }
    }

    pub(crate) fn quiet_without_tap(&self) -> bool {
        self.mode_delay == 0 && (!self.active || !self.fast && self.count < 228)
    }

    pub(crate) const fn needs_tap(&self) -> bool {
        self.active
    }

    pub(crate) fn advance_quiet(&mut self, mut clocks: u8, clock: &mut PotClock) {
        if self.active && self.tracking != clock.below {
            // A pin write or loaded cut can leave tracking behind the comparators.
            self.clock(false, clock);
            clocks -= 1;
            if clocks == 0 {
                return;
            }
        }
        if clock.moving != 0 {
            self.advance_charges(clocks, clock);
        }
        if self.active {
            // With a fixed scan count, every falling tracking bit captures the same value.
            self.capture_completed(clock.below);
        }
        self.start_delay = self.start_delay.saturating_sub(clocks);
    }

    pub(crate) fn clock(&mut self, tap: bool, clock: &mut PotClock) {
        if clock.moving != 0 {
            self.advance_charges(1, clock);
        }

        if self.active {
            self.capture_completed(clock.below);
            self.clock_counter(tap);
            if self.discharge() {
                clock.select_moving(self);
            }
        }
        self.start_delay = self.start_delay.saturating_sub(1);
        if self.mode_delay != 0 {
            self.mode_delay -= 1;
            if self.mode_delay == 0 {
                self.fast = self.requested_fast;
                clock.select_moving(self);
            }
        }
    }

    fn capture_completed(&mut self, below: u8) {
        let mut completed = self.tracking & !below;
        while completed != 0 {
            let i = completed.trailing_zeros() as usize;
            self.latches[i] = self.count;
            completed &= completed - 1;
        }
        self.tracking = below;
    }

    #[inline]
    fn advance_charges(&mut self, clocks: u8, clock: &mut PotClock) {
        let discharge = self.discharge();
        let settled_charge = if discharge { 0 } else { POT_CAP };
        let mut moving = clock.moving;
        while moving != 0 {
            let i = moving.trailing_zeros() as usize;
            let bit = 1 << i;
            moving &= moving - 1;
            let charge = if discharge {
                self.charges[i].saturating_sub(DISCHARGE.saturating_mul(u32::from(clocks)))
            } else {
                self.charges[i]
                    .saturating_add(self.inputs[i].saturating_mul(u32::from(clocks)))
                    .min(POT_CAP)
            };
            self.charges[i] = charge;
            if charge == settled_charge {
                clock.moving &= !bit;
            }
            clock.below = (clock.below & !bit) | (u8::from(self.below_threshold(i)) << i);
        }
    }

    fn clock_counter(&mut self, tap: bool) {
        if self.count >= 228 {
            if self.fast {
                self.count = 229;
            }
            for (i, latch) in self.latches.iter_mut().enumerate() {
                if self.tracking & (1 << i) != 0 {
                    *latch = self.count;
                }
            }
            self.tracking = 0;
            self.active = false;
        } else if (self.fast && self.start_delay == 0) || (!self.fast && tap) {
            self.count += 1;
        }
    }

    fn sample(&mut self) {
        for i in 0..8 {
            let bit = 1 << i;
            if self.below_threshold(i) {
                self.tracking |= bit;
            } else if self.tracking & bit != 0 {
                self.latches[i] = self.count;
                self.tracking &= !bit;
            }
        }
    }

    pub(crate) fn valid(&self) -> bool {
        self.inputs
            .iter()
            .all(|&input| input <= POT_THRESHOLD || input >= LEVEL_HIGH)
            && self.charges.iter().all(|&charge| charge <= POT_CAP)
            && self.count <= 229
            && self.latches.iter().all(|&latch| latch <= 229)
            && self.mode_delay <= 2
            && self.start_delay <= 2
            && (self.active || self.tracking == 0)
    }
}

#[cfg(test)]
mod reference {
    use super::*;

    impl Pots {
        pub(crate) fn reference_clock(&mut self, tap: bool) {
            let discharge = self.discharge();
            for (i, charge) in self.charges.iter_mut().enumerate() {
                *charge = if discharge {
                    charge.saturating_sub(DISCHARGE)
                } else if self.inputs[i] <= POT_THRESHOLD {
                    charge.saturating_add(self.inputs[i]).min(POT_CAP)
                } else {
                    *charge
                };
            }

            if self.active {
                self.sample();
                self.clock_counter(tap);
            }
            self.start_delay = self.start_delay.saturating_sub(1);
            if self.mode_delay != 0 {
                self.mode_delay -= 1;
                if self.mode_delay == 0 {
                    self.fast = self.requested_fast;
                }
            }
        }
    }
}
