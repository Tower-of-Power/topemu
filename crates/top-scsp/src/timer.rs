// SPDX-License-Identifier: MPL-2.0
//! Timers and the two interrupt systems. The rules are in the crate header,
//! quirks 7 and 8.

use crate::{Scsp, ScspState, dma, interrupt, reg};

/// Bit of `ScspState::reload` for a count that waits for the next clock.
const RELOAD_WAITS: u16 = 0x100;

const fn merge(old: u16, value: u16, lanes: u16) -> u16 {
    old & !lanes | value & lanes
}

impl ScspState {
    pub(super) fn common_mut(&mut self, offset: u32) -> &mut u16 {
        &mut self.common[(offset - reg::COMMON) as usize / 2]
    }

    /// Raise interrupt sources on both sides.
    pub(crate) fn raise(&mut self, sources: u16) {
        *self.common_mut(reg::SCIPD) |= sources;
        *self.common_mut(reg::MCIPD) |= sources;
    }

    /// One sample period of the timers.
    pub(crate) fn run_timers(&mut self) {
        for timer in 0..3 {
            let control = self.common[(reg::TIMER_A - reg::COMMON) as usize / 2 + timer] >> 8 & 7;
            if self.time & ((1 << control) - 1) != 0 {
                continue;
            }
            let [waits, value] = core::mem::take(&mut self.reload[timer]).to_be_bytes();
            self.timers[timer] = if waits == 0 {
                self.timers[timer].wrapping_add(1)
            } else {
                value
            };
            if self.timers[timer] == 0xFF {
                self.raise(interrupt::TIMER_A << timer);
            }
        }
        self.raise(interrupt::SAMPLE);
    }

    /// Write the bits `lanes` of a common register.
    pub(crate) fn write_common(&mut self, offset: u32, value: u16, lanes: u16) {
        let word = self.common_mut(offset);
        match offset {
            reg::MIDI_IN => {}
            reg::MIDI_OUT => {
                if lanes & 0xFF != 0 {
                    self.write_midi();
                }
            }
            reg::SCIPD | reg::MCIPD => *word |= value & lanes & interrupt::MANUAL,
            reg::SCIRE => *self.common_mut(reg::SCIPD) &= !(value & lanes),
            reg::MCIRE => *self.common_mut(reg::MCIPD) &= !(value & lanes),
            // The rest of the monitor register is written by the slots.
            reg::MONITOR => *word = merge(*word, value, lanes & 0xF800),
            reg::DMEAL | reg::DMEAH => *word = merge(*word, value, lanes) & dma::ADDRESS_BITS,
            reg::DGATE => *word = merge(*word, value, lanes) & dma::CONTROL_BITS,
            _ => *word = merge(*word, value, lanes),
        }
        if (reg::TIMER_A..=reg::TIMER_C).contains(&offset) && lanes & 0xFF != 0 {
            let timer = (offset - reg::TIMER_A) as usize / 2;
            self.reload[timer] = RELOAD_WAITS | self.common_at(offset) & 0xFF;
        }
    }

    /// The bits of a common register that can be read. The others read 0.
    /// Official \[1] p. 35 and the register descriptions.
    pub(crate) const fn read_common(&self, offset: u32) -> u16 {
        let readable = match offset {
            reg::MIDI_IN => return self.midi_status(),
            reg::MONITOR => 0x07FF,
            reg::DGATE => 0x7000,
            reg::SCIEB | reg::SCIPD | reg::MCIPD => interrupt::ALL,
            _ => 0,
        };
        self.common_at(offset) & readable
    }

    /// The interrupt level on the pins of the sound processor, 0 for none:
    /// the highest level of the enabled pending sources.
    #[must_use]
    pub fn sound_interrupt(&self) -> u16 {
        let pending = self.common_at(reg::SCIPD) & self.common_at(reg::SCIEB);
        (0..11)
            .filter(|bit| pending >> bit & 1 != 0)
            .map(|bit| self.sound_interrupt_level(bit))
            .max()
            .unwrap_or(0)
    }

    /// The sound request signal to the SCU: an enabled source is pending.
    #[must_use]
    pub const fn main_interrupt(&self) -> bool {
        self.common_at(reg::MCIPD) & self.common_at(reg::MCIEB) & interrupt::ALL != 0
    }

    const fn valid_reload(&self, index: usize, offset: u32) -> bool {
        let reload = self.reload[index];
        reload == 0 || (reload >> 8 == 1 && reload & 0xFF == self.common_at(offset) & 0xFF)
    }

    pub(super) const fn valid_timers_and_interrupts(&self) -> bool {
        self.common_at(reg::SCIPD) & !interrupt::ALL == 0
            && self.common_at(reg::MCIPD) & !interrupt::ALL == 0
            && self.common_at(reg::SCIRE) == 0
            && self.common_at(reg::MCIRE) == 0
            && self.valid_reload(0, reg::TIMER_A)
            && self.valid_reload(1, reg::TIMER_B)
            && self.valid_reload(2, reg::TIMER_C)
    }
}

impl Scsp {
    /// The interrupt level on the pins of the sound processor, 0 for none:
    /// the highest level of the enabled pending sources.
    #[must_use]
    pub fn sound_interrupt(&self) -> u16 {
        self.state().sound_interrupt()
    }

    /// The sound request signal to the SCU: an enabled source is pending.
    #[must_use]
    pub fn main_interrupt(&self) -> bool {
        self.state().main_interrupt()
    }

    /// Raise external sources (bits 0 to 2 of [`interrupt`]).
    pub fn external_interrupt(&mut self, sources: u16) {
        let external = interrupt::EXTERNAL0 | interrupt::EXTERNAL1 | interrupt::EXTERNAL2;
        self.state.raise(sources & external);
    }
}
