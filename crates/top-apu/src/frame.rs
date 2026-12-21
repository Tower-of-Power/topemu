// SPDX-License-Identifier: MPL-2.0
//! Frame sequencer and shared length counters (S-NES-APU §§5–6).

use top_state::{Pod, StateError};

/// Hardware 32-entry APU length counter lookup table (`S-NES-APU` §5.1).
const LENGTH_TABLE: [u8; 32] = [
    10, 254, 20, 2, 40, 4, 80, 6, 160, 8, 60, 10, 14, 12, 26, 14, 12, 16, 24, 18, 48, 20, 96, 22,
    192, 24, 72, 26, 16, 28, 32, 30,
];

/// NTSC / Dendy 4-step frame counter CPU-cycle milestones (`S-NES-APU` §6.1).
const NTSC_4STEP: [u16; 6] = [7_457, 14_913, 22_371, 29_828, 29_829, 29_830];
/// NTSC / Dendy 5-step frame counter CPU-cycle milestones (`S-NES-APU` §6.1).
const NTSC_5STEP: [u16; 6] = [7_457, 14_913, 22_371, 29_829, 37_281, 37_282];
/// PAL `RP2A07` 4-step frame counter CPU-cycle milestones (`S-NES-APU` §6.1).
const PAL_4STEP: [u16; 6] = [8_313, 16_627, 24_939, 33_252, 33_253, 33_254];
/// PAL `RP2A07` 5-step frame counter CPU-cycle milestones (`S-NES-APU` §6.1).
const PAL_5STEP: [u16; 6] = [8_313, 16_627, 24_939, 33_253, 41_565, 41_566];

pub(crate) const FLAG_MODE_5STEP: u8 = 1 << 0;
pub(crate) const FLAG_IRQ_INHIBIT: u8 = 1 << 1;
pub(crate) const FLAG_FRAME_IRQ: u8 = 1 << 2;
pub(crate) const FLAG_FRAME_IRQ_LINE: u8 = 1 << 3;
pub(crate) const FLAG_PENDING_MODE_5STEP: u8 = 1 << 4;
pub(crate) const FLAG_HAS_PENDING_MODE: u8 = 1 << 5;

/// Serializable scalar state of the APU frame counter and shared length counters.
///
/// Deliberately does NOT implement `Default` (ADR-0007 C6).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Pod)]
pub struct FrameState {
    #[id(1)]
    pub cycle_counter: u16,
    #[id(2)]
    pub flags: u8,
    #[id(3)]
    pub write_delay: u8,
    #[id(4)]
    pub clock_lockout: u8,
    #[id(5)]
    pub clear_irq_delay: u8,
    #[id(6)]
    pub channel_enable: u8,
    #[id(7)]
    pub length_halt: u8,
    #[id(8)]
    pub length_counter: [u8; 4],
}

impl FrameState {
    /// Deterministic cold power-on APU frame-counter state (`S-NES-APU` §6.5).
    #[must_use]
    pub const fn cold() -> Self {
        Self {
            cycle_counter: 0,
            flags: FLAG_HAS_PENDING_MODE,
            write_delay: 3,
            clock_lockout: 0,
            clear_irq_delay: 0,
            channel_enable: 0,
            length_halt: 0,
            length_counter: [0; 4],
        }
    }

    /// Warm reset preserves `$4017` mode bit 7, clears inhibit and frame IRQ,
    /// disables channels, and restarts the sequencer (`S-NES-APU` §6.5).
    pub fn reset_warm(&mut self) {
        let mode_5step = self.mode_5step();
        self.cycle_counter = 0;
        self.flags = FLAG_HAS_PENDING_MODE
            | if mode_5step {
                FLAG_MODE_5STEP | FLAG_PENDING_MODE_5STEP
            } else {
                0
            };
        self.write_delay = 3;
        self.clock_lockout = 0;
        self.clear_irq_delay = 0;
        self.channel_enable = 0;
        self.length_counter = [0; 4];
    }

    /// Validate scalar invariants.
    ///
    /// # Errors
    /// Returns [`StateError::InvalidScalar`] if counters or flags are out of range.
    pub fn validate(&self, pal_tables: bool) -> Result<(), StateError> {
        let wrap = self.steps(pal_tables)[5];
        let pending = self.flags & FLAG_HAS_PENDING_MODE != 0;
        if self.cycle_counter >= wrap
            || self.flags & 0xc0 != 0
            || self.write_delay > 4
            || pending != (self.write_delay != 0)
            || (!pending && self.flags & FLAG_PENDING_MODE_5STEP != 0)
            || (self.irq_inhibit() && self.irq_asserted())
            || self.clock_lockout > 2
            || self.clear_irq_delay > 2
            || self.channel_enable & !0x1f != 0
            || self.length_halt & !0x0f != 0
            || self.length_counter.contains(&u8::MAX)
        {
            return Err(StateError::InvalidScalar);
        }
        Ok(())
    }

    #[must_use]
    pub const fn mode_5step(&self) -> bool {
        (self.flags & FLAG_MODE_5STEP) != 0
    }

    #[must_use]
    pub const fn irq_inhibit(&self) -> bool {
        (self.flags & FLAG_IRQ_INHIBIT) != 0
    }

    #[must_use]
    pub const fn frame_irq_flag(&self) -> bool {
        (self.flags & FLAG_FRAME_IRQ) != 0
    }

    /// Whether the APU is currently asserting `/IRQ` low.
    #[must_use]
    pub const fn irq_asserted(&self) -> bool {
        (self.flags & FLAG_FRAME_IRQ_LINE) != 0
    }

    /// Advance the standalone Core1 frame-counter fixture by one CPU cycle.
    pub fn tick_cpu_cycle(&mut self, pal_tables: bool) {
        self.tick(pal_tables);
    }

    /// Advance the APU frame counter by one CPU cycle (`S-NES-APU` §6).
    pub(crate) fn tick(&mut self, pal_tables: bool) -> FrameClock {
        let mut clock = FrameClock::None;
        if self.clock_lockout > 0 {
            self.clock_lockout -= 1;
        }

        // Scheduled $4015 read-clear lands at the start of the next APU cycle
        // (+1 CPU cycle on GET, +2 on PUT). Step 3/4/5 sets below override it
        // if they coincide with this cycle (S-NES-APU §6.4).
        if self.clear_irq_delay > 0 {
            self.clear_irq_delay -= 1;
            if self.clear_irq_delay == 0 {
                self.flags &= !FLAG_FRAME_IRQ;
            }
        }

        self.cycle_counter = self.cycle_counter.wrapping_add(1);
        let steps = self.steps(pal_tables);

        if self.cycle_counter == steps[0] || self.cycle_counter == steps[2] {
            clock = FrameClock::Quarter;
            self.clock_lockout = 2;
        } else if self.cycle_counter == steps[1] {
            clock = FrameClock::Half;
            self.clock_lockout = 2;
        } else if self.cycle_counter == steps[3] {
            if !self.mode_5step() {
                self.flags |= FLAG_FRAME_IRQ;
                if !self.irq_inhibit() {
                    self.flags |= FLAG_FRAME_IRQ_LINE;
                }
            }
        } else if self.cycle_counter == steps[4] {
            clock = FrameClock::Half;
            self.clock_lockout = 2;
            if !self.mode_5step() {
                self.flags |= FLAG_FRAME_IRQ;
                if !self.irq_inhibit() {
                    self.flags |= FLAG_FRAME_IRQ_LINE;
                }
            }
        } else if self.cycle_counter >= steps[5] {
            if !self.mode_5step() {
                if self.irq_inhibit() {
                    self.flags &= !(FLAG_FRAME_IRQ | FLAG_FRAME_IRQ_LINE);
                } else {
                    self.flags |= FLAG_FRAME_IRQ | FLAG_FRAME_IRQ_LINE;
                }
            }
            self.cycle_counter = 0;
        }

        if self.write_delay > 0 {
            self.write_delay -= 1;
            if self.write_delay == 0 {
                if (self.flags & FLAG_HAS_PENDING_MODE) != 0 {
                    let next_5step = (self.flags & FLAG_PENDING_MODE_5STEP) != 0;
                    if next_5step {
                        self.flags |= FLAG_MODE_5STEP;
                    } else {
                        self.flags &= !FLAG_MODE_5STEP;
                    }
                    self.flags &= !(FLAG_HAS_PENDING_MODE | FLAG_PENDING_MODE_5STEP);
                }
                self.cycle_counter = 0;
                if self.mode_5step() && self.clock_lockout == 0 {
                    clock = FrameClock::Half;
                }
            }
        }
        if clock == FrameClock::Half {
            self.clock_half_frame();
            self.clock_lockout = 2;
        }
        clock
    }

    const fn steps(&self, pal_tables: bool) -> &'static [u16; 6] {
        match (pal_tables, self.mode_5step()) {
            (false, false) => &NTSC_4STEP,
            (false, true) => &NTSC_5STEP,
            (true, false) => &PAL_4STEP,
            (true, true) => &PAL_5STEP,
        }
    }

    fn clock_half_frame(&mut self) {
        for (channel, counter) in self.length_counter.iter_mut().enumerate() {
            if self.length_halt & (1 << channel) == 0 {
                *counter = counter.saturating_sub(1);
            }
        }
    }

    /// Write an APU control register (`$4000–$4013`, `$4015`, `$4017`).
    ///
    /// `is_put` is `false` on a GET (even) CPU cycle and `true` on a PUT (odd) CPU cycle.
    pub fn write_reg(&mut self, addr: u16, value: u8, is_put: bool) {
        match addr {
            0x4015 => {
                self.channel_enable = value & 0x1f;
                for (channel, counter) in self.length_counter.iter_mut().enumerate() {
                    if self.channel_enable & (1 << channel) == 0 {
                        *counter = 0;
                    }
                }
            }
            0x4017 => {
                // Bit 6 (IRQ inhibit) applies immediately (S-NES-APU §6.3).
                if (value & 0x40) != 0 {
                    self.flags |= FLAG_IRQ_INHIBIT;
                    self.flags &= !(FLAG_FRAME_IRQ | FLAG_FRAME_IRQ_LINE);
                    self.clear_irq_delay = 0;
                } else {
                    self.flags &= !FLAG_IRQ_INHIBIT;
                }
                // Bit 7 (mode) + counter reset applies after +3 on GET (even) / +4 on PUT (odd)
                // CPU cycles (S-NES-APU §6.2, ADR-0029 §4.1).
                self.flags |= FLAG_HAS_PENDING_MODE;
                if (value & 0x80) != 0 {
                    self.flags |= FLAG_PENDING_MODE_5STEP;
                } else {
                    self.flags &= !FLAG_PENDING_MODE_5STEP;
                }
                self.write_delay = if is_put { 4 } else { 3 };
            }
            _ => {}
        }
    }

    /// Read `$4015` status (including dummy reads!).
    ///
    /// Preserves bit 5 from `internal_open_bus`, releases `/IRQ` immediately,
    /// and schedules clearing the bit-6 status latch on the next APU cycle
    /// (`+1` on GET, `+2` on PUT; `S-NES-APU` §6.4).
    pub fn read_status(&mut self, internal_open_bus: u8, is_put: bool) -> u8 {
        let status = self.peek_status(internal_open_bus);
        self.flags &= !FLAG_FRAME_IRQ_LINE;
        if self.frame_irq_flag() {
            self.clear_irq_delay = if is_put { 2 } else { 1 };
        }
        status
    }

    /// Side-effect-free peek of `$4015` status.
    #[must_use]
    pub const fn peek_status(&self, internal_open_bus: u8) -> u8 {
        let mut status = internal_open_bus & 0x20;
        if self.length_counter[0] > 0 {
            status |= 0x01;
        }
        if self.length_counter[1] > 0 {
            status |= 0x02;
        }
        if self.length_counter[2] > 0 {
            status |= 0x04;
        }
        if self.length_counter[3] > 0 {
            status |= 0x08;
        }
        if self.frame_irq_flag() {
            status |= 0x40;
        }
        status
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum FrameClock {
    None,
    Quarter,
    Half,
}

pub(crate) fn length_reload(value: u8) -> u8 {
    LENGTH_TABLE[usize::from(value >> 3)]
}

pub(crate) fn valid_length_reload(value: u8) -> bool {
    LENGTH_TABLE.contains(&value)
}
