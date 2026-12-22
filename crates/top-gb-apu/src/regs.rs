// SPDX-License-Identifier: MPL-2.0

use super::{Apu, BusContext, CONTROLS, ENVELOPES, Variant};

const READ_OR: [u8; 22] = [
    0x80, 0x3f, 0x00, 0xff, 0xbf, 0xff, 0x3f, 0x00, 0xff, 0xbf, 0x7f, 0xff, 0x9f, 0xff, 0xbf, 0xff,
    0xff, 0x00, 0x00, 0xbf, 0x00, 0x00,
];
const STORED: [u8; 22] = [
    0x7f, 0xc0, 0xff, 0xff, 0x47, 0x00, 0xc0, 0xff, 0xff, 0x47, 0x80, 0x00, 0x60, 0xff, 0x47, 0x00,
    0x00, 0xff, 0xff, 0x40, 0xff, 0xff,
];
const LENGTH_LOAD: [usize; 4] = [1, 6, 11, 16];
pub(super) const LENGTH_MAX: [u16; 4] = [64, 64, 256, 64];

impl Apu {
    /// Seed the deterministic handover with the board's observable register latches.
    /// Write-only frequency, length and phase latches are initialized by the shared trigger path.
    #[must_use]
    pub fn from_gb_handover(variant: Variant, wave_ram: [u8; 16], readback: [u8; 23]) -> Self {
        let mut apu = Self::power_on(variant, wave_ram);
        apu.write_power(readback[22] & 0x80 != 0);
        let context = BusContext::default();
        for (reg, (&value, mask)) in readback.iter().zip(READ_OR).enumerate() {
            if let Ok(offset) = u8::try_from(reg) {
                apu.write_gb_reg(0x10 + offset, value & !mask, context);
            }
        }
        for (channel, reg) in CONTROLS.into_iter().enumerate() {
            if readback[22] & (1 << channel) != 0 {
                apu.write_control(channel, apu.regs[reg] | 0x80);
            }
        }
        apu
    }

    pub(super) const fn dac(&self, channel: usize) -> bool {
        match channel {
            0 => self.regs[2] & 0xf8 != 0,
            1 => self.regs[7] & 0xf8 != 0,
            2 => self.regs[10] & 0x80 != 0,
            _ => self.regs[17] & 0xf8 != 0,
        }
    }

    fn wave_access(&self, offset: u8) -> Option<usize> {
        if !self.voices[2].active {
            Some(usize::from(offset & 15))
        } else if self.variant.agb() || self.variant.monochrome() && !self.wave.fetch_window {
            None
        } else {
            Some(self.wave.byte_index())
        }
    }

    #[must_use]
    pub fn peek_gb_reg(&self, offset: u8) -> u8 {
        match offset {
            0x10..=0x25 => {
                let reg = usize::from(offset - 0x10);
                self.regs[reg] | READ_OR[reg]
            }
            0x26 => 0x70 | (u8::from(self.powered) << 7) | self.active_mask(),
            0x30..=0x3f => self
                .wave_access(offset)
                .map_or(0xff, |index| self.wave_ram[index]),
            0x76 => self.pcm(0),
            0x77 => self.pcm(2),
            _ => 0xff,
        }
    }

    #[must_use]
    pub fn read_gb_reg(&mut self, offset: u8, _context: BusContext) -> u8 {
        self.peek_gb_reg(offset)
    }

    fn pcm(&self, first: usize) -> u8 {
        if self.variant.monochrome() || self.variant == Variant::AgbNative {
            return 0xff;
        }
        let outputs = self.digital_outputs();
        (outputs[first + 1] << 4) | outputs[first]
    }

    #[must_use]
    pub fn read_pcm12(&mut self) -> u8 {
        self.pcm(0)
    }

    #[must_use]
    pub fn read_pcm34(&mut self) -> u8 {
        self.pcm(2)
    }

    pub fn write_gb_reg(&mut self, offset: u8, value: u8, _context: BusContext) {
        match offset {
            0x10..=0x25 => self.write_sound(usize::from(offset - 0x10), value),
            0x26 => self.write_power(value & 0x80 != 0),
            0x30..=0x3f => {
                if let Some(index) = self.wave_access(offset) {
                    self.wave_ram[index] = value;
                }
            }
            _ => {}
        }
    }

    fn write_power(&mut self, on: bool) {
        if on == self.powered {
            return;
        }
        if on {
            self.powered = true;
            self.skip_edge = self.divider_high;
        } else {
            let previous = *self;
            self.hard_reset(previous.wave_ram);
            self.set_div_apu_level(previous.divider_high);
            self.set_stopped(previous.stopped);
            self.set_double_speed(previous.double_speed);
            if self.variant.monochrome() {
                for (voice, old) in self.voices.iter_mut().zip(previous.voices) {
                    voice.length = old.length;
                }
            }
        }
    }

    fn write_sound(&mut self, reg: usize, value: u8) {
        let length_channel = (self.powered || self.variant.monochrome())
            .then(|| LENGTH_LOAD.iter().position(|&addr| addr == reg))
            .flatten();
        if let Some(ch) = length_channel {
            let maximum = LENGTH_MAX[ch];
            self.voices[ch].length = maximum - (u16::from(value) & (maximum - 1));
        }
        if !self.powered {
            return;
        }

        let old = self.regs[reg];
        if let Some(ch) = CONTROLS.iter().position(|&addr| addr == reg) {
            self.write_control(ch, value);
            return;
        }
        self.regs[reg] = value & STORED[reg];
        match reg {
            0 if old & 8 != 0 && value & 8 == 0 && self.sweep.subtracted => {
                self.voices[0].active = false;
            }
            2 => self.write_envelope(0, old, value),
            7 => self.write_envelope(1, old, value),
            17 => self.write_envelope(2, old, value),
            10 if !self.dac(2) => self.voices[2].active = false,
            _ => {}
        }
        self.stop_disabled_timers();
    }

    fn write_envelope(&mut self, index: usize, old: u8, new: u8) {
        let (ch, _) = ENVELOPES[index];
        if !self.dac(ch) {
            self.voices[ch].active = false;
            if ch < 2 {
                self.pulses[ch].remaining = 0;
            }
        } else if self.voices[ch].active && self.variant != Variant::AgbNative {
            // Native writes only change the envelope parameters (U-2654).
            self.envelopes[index].write_live(old, new, self.variant.early_envelope());
        }
    }

    fn write_control(&mut self, ch: usize, value: u8) {
        let reg = CONTROLS[ch];
        let old = self.regs[reg];
        let was_active = self.voices[ch].active;
        let dac = self.dac(ch);
        let extra = self.step & 1 != 0;
        if extra && self.variant.early_length() && ch < 3 && (old | value) & 0x40 == 0 {
            self.voices[ch].clock_length();
        }
        self.voices[ch].control(LENGTH_MAX[ch], old, value, extra, dac);
        self.regs[reg] = value & STORED[reg];
        if value & 0x80 != 0 {
            self.trigger(ch, was_active, dac);
        }
        self.stop_disabled_timers();
    }

    fn trigger(&mut self, ch: usize, was_active: bool, dac: bool) {
        match ch {
            0 | 1 => {
                let frequency = self.frequency(ch);
                if dac {
                    self.pulses[ch].trigger(2 * (2048 - frequency), was_active, self.phase);
                }
                let volume_reg = ENVELOPES[ch].1;
                self.envelopes[ch].trigger(self.regs[volume_reg]);
                if ch == 0 {
                    self.sweep
                        .trigger(self.regs[0], frequency, &mut self.voices[0]);
                }
            }
            2 => {
                if self.variant.monochrome() && was_active && self.wave.remaining == 1 {
                    self.wave
                        .corrupt_on_trigger(&mut self.wave_ram, self.variant == Variant::Mgb);
                }
                self.wave.position = 0;
                self.wave.remaining = 2051 - self.frequency(2);
                self.wave.fetch_window = false;
            }
            _ => {
                self.envelopes[2].trigger(self.regs[17]);
                let control = self.regs[18];
                self.noise.trigger(control);
                if self.variant == Variant::Dmg
                    && was_active
                    && control.trailing_zeros() >= 3
                    && self.phase == 3
                {
                    self.noise.shift_register = 0x0055;
                }
            }
        }
    }

    pub(super) fn valid(&self, variant: Variant) -> bool {
        if self.variant != variant
            || self.step > 7
            || self.phase > 3
            || self
                .regs
                .iter()
                .zip(STORED)
                .any(|(&reg, mask)| reg & !mask != 0)
            || self
                .voices
                .iter()
                .zip(LENGTH_MAX)
                .enumerate()
                .any(|(channel, (voice, max))| {
                    voice.length > max || voice.active && !self.dac(channel)
                })
        {
            return false;
        }
        if !self.powered {
            let mut off = Self::power_on(variant, self.wave_ram);
            off.set_div_apu_level(self.divider_high);
            off.set_double_speed(self.double_speed);
            off.set_stopped(self.stopped);
            if self.variant.monochrome() {
                for (empty, saved) in off.voices.iter_mut().zip(self.voices) {
                    empty.length = saved.length;
                }
            }
            return self == &off;
        }
        (!self.skip_edge || self.step == 0)
            && self
                .pulses
                .iter()
                .zip(self.voices)
                .all(|(pulse, voice)| pulse.valid() && (!voice.active || pulse.remaining != 0))
            && self.envelopes.iter().all(|env| env.valid())
            && self.sweep.shadow < 2048
            && self.sweep.remaining <= 8
            && self.wave.position < 32
            && self.wave.remaining <= 2051
            && (self.wave.remaining != 0) == self.voices[2].active
            && (!self.wave.fetch_window || self.voices[2].active)
            && self.noise.counter < 0x4000
            && self.noise.shift_register < 0x8000
            && self.noise.remaining <= 28
            && (self.noise.remaining != 0) == self.voices[3].active
    }
}
