// SPDX-License-Identifier: MPL-2.0
//! The native AGB PSG, [`Variant::AgbNative`]. Its register, Wave RAM and stem
//! contract is "Cross-plan contract with M-GBA (#462)" in the crate header.
//!
//! [`AgbApu`] drives the shared register, length, sweep and envelope logic of
//! [`Apu`] and adds what the Game Boy face lacks: two Wave RAM banks, native
//! duty phase, signed stems and the free-running frame sequencer. Its state is
//! a chunk of its own, so the Game Boy `Apu` layout does not move.

use top_state::{StateError, Stateful, pod_struct};

use super::{Apu, ApuInspection, BusContext, PsgStems, Variant};

/// APU ticks per frame-sequencer falling edge (16,777,216 Hz / 32,768).
const FRAME_PERIOD: u16 = 4096;
const FRAME_HALF: u16 = FRAME_PERIOD / 2;
/// `SOUND3CNT_L` bit 5 plays both banks as one 64-sample wave.
const WAVE_DIMENSION: u8 = 0x20;
/// `SOUND3CNT_L` bit 6 selects the playing bank.
const WAVE_BANK: u8 = 0x40;
/// The centred nibble: a channel that has not fetched yet is silent.
const WAVE_CENTRE: u8 = 8;
/// High steps of the four native duty patterns, counted from phase 0.
const DUTY_HIGH_STEPS: [u8; 4] = [1, 2, 4, 6];
/// CH3 gain by `SOUND3CNT_H[14:13]`, in quarters.
const WAVE_GAIN: [u8; 4] = [0, 4, 2, 1];
/// CH3 gain while `SOUND3CNT_H` bit 15 forces 75%.
const WAVE_FORCED_GAIN: u8 = 3;

/// The four PSG generators as a native GBA program sees them.
///
/// Register offsets are byte offsets from `0x0400_0000`, `0x60..=0x9F`.
/// Time is in 2,097,152 Hz APU ticks, one per eight GBA master cycles.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct AgbApu {
    core: Apu,
    wave_banks: [[u8; 16]; 2],
    /// The stored `SOUND3CNT_L` bank and dimension bits.
    wave_control: u8,
    force_volume: bool,
    /// The next nibble to fetch from the playing bank.
    wave_index: u8,
    wave_nibble: u8,
    /// Sign of the last shifted-out LFSR bit, zero before the first clock.
    noise_level: i8,
    /// Position in the frame-sequencer period, in APU ticks.
    divider: u16,
}

pod_struct!(AgbApu {
    1 => core: Apu, 2 => wave_banks: [[u8; 16]; 2], 3 => wave_control: u8,
    4 => force_volume: bool, 5 => wave_index: u8, 6 => wave_nibble: u8,
    7 => noise_level: i8, 8 => divider: u16,
});

/// The shared register behind a native byte offset.
const fn gb_offset(offset: u8) -> Option<u8> {
    Some(match offset {
        0x60 => 0x10,
        0x62 => 0x11,
        0x63 => 0x12,
        0x64 => 0x13,
        0x65 => 0x14,
        0x68 => 0x16,
        0x69 => 0x17,
        0x6c => 0x18,
        0x6d => 0x19,
        0x70 => 0x1a,
        0x72 => 0x1b,
        0x73 => 0x1c,
        0x74 => 0x1d,
        0x75 => 0x1e,
        0x78 => 0x20,
        0x79 => 0x21,
        0x7c => 0x22,
        0x7d => 0x23,
        0x80 => 0x24,
        0x81 => 0x25,
        0x84 => 0x26,
        _ => return None,
    })
}

/// Bits of the shared register that a native read returns.
const fn read_mask(offset: u8) -> u8 {
    match offset {
        0x63 | 0x69 | 0x79 | 0x7c | 0x81 => 0xff,
        0x60 => 0x7f,
        0x62 | 0x68 => 0xc0,
        0x65 | 0x6d | 0x75 | 0x7d => 0x40,
        0x70 => 0x80,
        0x73 => 0x60,
        0x80 => 0x77,
        _ => 0,
    }
}

impl AgbApu {
    /// Cold state with the sound circuit off and the two Wave RAM banks seeded.
    #[must_use]
    pub fn power_on(wave_banks: [[u8; 16]; 2]) -> Self {
        Self {
            core: Apu::power_on(Variant::AgbNative, [0; 16]),
            wave_banks,
            wave_control: 0,
            force_volume: false,
            wave_index: 0,
            wave_nibble: WAVE_CENTRE,
            noise_level: 0,
            divider: 0,
        }
    }

    pub fn hard_reset(&mut self, wave_banks: [[u8; 16]; 2]) {
        *self = Self::power_on(wave_banks);
    }

    /// `SOUNDCNT_X` bit 7.
    #[must_use]
    pub const fn enabled(&self) -> bool {
        self.core.powered
    }

    #[must_use]
    pub const fn wave_banks(&self) -> &[[u8; 16]; 2] {
        &self.wave_banks
    }

    fn playing_bank(&self) -> usize {
        usize::from(self.wave_control & WAVE_BANK != 0)
    }

    /// The bank behind `0x90..=0x9F`, opposite the playing one.
    fn window_bank(&self) -> usize {
        self.playing_bank() ^ 1
    }

    /// Read one register byte without side effects. Unused bits read zero.
    #[must_use]
    pub fn peek_reg(&self, offset: u8) -> u8 {
        if (0x90..=0x9f).contains(&offset) {
            return self.wave_banks[self.window_bank()][usize::from(offset & 15)];
        }
        if offset == 0x84 {
            return u8::from(self.core.powered) << 7 | self.active_mask();
        }
        let stored = gb_offset(offset)
            .and_then(|register| self.core.regs.get(usize::from(register - 0x10)))
            .map_or(0, |&value| value & read_mask(offset));
        match offset {
            0x70 => stored | self.wave_control,
            0x73 => stored | u8::from(self.force_volume) << 7,
            _ => stored,
        }
    }

    /// Write one register byte at the current tick.
    pub fn write_reg(&mut self, offset: u8, value: u8) {
        if (0x90..=0x9f).contains(&offset) {
            let bank = self.window_bank();
            self.wave_banks[bank][usize::from(offset & 15)] = value;
            return;
        }
        let Some(register) = gb_offset(offset) else {
            return;
        };
        let was_powered = self.core.powered;
        self.core
            .write_gb_reg(register, value, BusContext::default());
        let trigger = value & 0x80 != 0;
        match offset {
            0x84 if was_powered && !self.core.powered => self.clear_native_latches(),
            _ if !was_powered => {}
            0x65 => self.restart_duty(0, trigger),
            0x6d => self.restart_duty(1, trigger),
            0x70 => self.wave_control = value & (WAVE_DIMENSION | WAVE_BANK),
            0x73 => self.force_volume = value & 0x80 != 0,
            0x75 if trigger && self.core.voices[2].active => self.restart_wave(),
            0x7d if trigger => self.noise_level = 0,
            _ => {}
        }
    }

    fn clear_native_latches(&mut self) {
        self.wave_control = 0;
        self.force_volume = false;
        self.wave_index = 0;
        self.wave_nibble = WAVE_CENTRE;
        self.noise_level = 0;
    }

    fn restart_duty(&mut self, channel: usize, trigger: bool) {
        if trigger {
            let pulse = &mut self.core.pulses[channel];
            pulse.position = 0;
            pulse.latch = true;
        }
    }

    /// The first fetch is nibble 0, one period after the trigger. A 64-sample
    /// wave restarts in bank 0. The latched nibble is held until then.
    fn restart_wave(&mut self) {
        self.core.wave.remaining = 2048 - self.core.frequency(2);
        self.wave_index = 0;
        if self.wave_control & WAVE_DIMENSION != 0 {
            self.wave_control &= !WAVE_BANK;
        }
    }

    /// Ticks until the next internal transition, frame sequencer included.
    #[must_use]
    pub fn next_transition_apu_ticks(&self) -> u64 {
        let frame = FRAME_HALF - self.divider % FRAME_HALF;
        if !self.core.powered {
            return u64::from(frame);
        }
        [
            self.core.pulses[0].remaining,
            self.core.pulses[1].remaining,
            self.core.wave.remaining,
            self.core.noise.remaining,
        ]
        .into_iter()
        .filter(|&remaining| remaining != 0)
        .fold(frame, u16::min)
        .into()
    }

    /// Advance while publishing the levels held before each transition.
    pub fn advance_apu_ticks(&mut self, mut ticks: u64, mut on_span: impl FnMut(u64, PsgStems)) {
        while ticks != 0 {
            let elapsed = ticks.min(self.next_transition_apu_ticks());
            on_span(elapsed, self.current_stems());
            self.elapse(u16::try_from(elapsed).unwrap_or(FRAME_HALF));
            ticks -= elapsed;
        }
    }

    /// Advance without collecting spans.
    pub fn advance(&mut self, mut ticks: u64) {
        while ticks != 0 {
            let elapsed = ticks.min(self.next_transition_apu_ticks());
            self.elapse(u16::try_from(elapsed).unwrap_or(FRAME_HALF));
            ticks -= elapsed;
        }
    }

    /// `ticks` never crosses a transition.
    fn elapse(&mut self, ticks: u16) {
        if self.core.powered {
            self.core.phase = (self.core.phase + ticks.to_le_bytes()[0] % 4) % 4;
            self.elapse_pulse(0, ticks, self.core.regs[1] >> 6);
            self.elapse_pulse(1, ticks, self.core.regs[6] >> 6);
            self.elapse_wave(ticks);
            let control = self.core.regs[18];
            if let Some(bit) = self.core.noise.elapse(ticks, control, false) {
                self.noise_level = if bit { 1 } else { -1 };
            }
        }
        self.divider += ticks;
        if self.divider == FRAME_HALF {
            self.core.div_apu_rising_edge();
        } else if self.divider == FRAME_PERIOD {
            self.divider = 0;
            self.core.div_apu_falling_edge();
        }
    }

    fn elapse_pulse(&mut self, channel: usize, ticks: u16, duty: u8) {
        let period = 2 * (2048 - self.core.frequency(channel));
        let pulse = &mut self.core.pulses[channel];
        let before = pulse.position;
        pulse.elapse(ticks, period, duty);
        if pulse.position != before {
            pulse.latch = pulse.position < DUTY_HIGH_STEPS[usize::from(duty)];
        }
    }

    fn elapse_wave(&mut self, ticks: u16) {
        if self.core.wave.remaining == 0 {
            return;
        }
        self.core.wave.remaining -= ticks;
        if self.core.wave.remaining != 0 {
            return;
        }
        self.core.wave.remaining = 2048 - self.core.frequency(2);
        let byte = self.wave_banks[self.playing_bank()][usize::from(self.wave_index >> 1)];
        self.wave_nibble = if self.wave_index & 1 == 0 {
            byte >> 4
        } else {
            byte & 15
        };
        self.wave_index = (self.wave_index + 1) & 31;
        if self.wave_index == 0 && self.wave_control & WAVE_DIMENSION != 0 {
            self.wave_control ^= WAVE_BANK;
        }
    }

    #[must_use]
    pub fn active_mask(&self) -> u8 {
        self.core.active_mask()
    }

    #[must_use]
    pub fn dac_enabled_mask(&self) -> u8 {
        self.core.dac_enabled_mask()
    }

    fn wave_gain(&self) -> u8 {
        if self.force_volume {
            WAVE_FORCED_GAIN
        } else {
            WAVE_GAIN[usize::from((self.core.regs[12] >> 5) & 3)]
        }
    }

    /// Unsigned 4-bit levels after volume, zero for an inactive channel.
    #[must_use]
    pub fn digital_outputs(&self) -> [u8; 4] {
        let core = &self.core;
        let mut levels = [
            core.envelopes[0].volume * u8::from(core.pulses[0].latch),
            core.envelopes[1].volume * u8::from(core.pulses[1].latch),
            self.wave_nibble * self.wave_gain() / 4,
            core.envelopes[2].volume * u8::from(self.noise_level > 0),
        ];
        for (level, voice) in levels.iter_mut().zip(core.voices) {
            *level *= u8::from(voice.active);
        }
        levels
    }

    /// The signed levels at the GBA mixer input, before routing, side volume
    /// and PSG ratio. An inactive channel or a closed DAC gate gives zero.
    #[must_use]
    pub fn stem_levels(&self) -> [i16; 4] {
        let core = &self.core;
        let amplitude = |index: usize| 8 * i16::from(core.envelopes[index].volume);
        let square = |high: bool, level: i16| if high { level } else { -level };
        let levels = [
            square(core.pulses[0].latch, amplitude(0)),
            square(core.pulses[1].latch, amplitude(1)),
            (i16::from(self.wave_nibble) - i16::from(WAVE_CENTRE))
                * 4
                * i16::from(self.wave_gain()),
            i16::from(self.noise_level) * amplitude(2),
        ];
        let open = self.active_mask() & self.dac_enabled_mask();
        core::array::from_fn(|channel| {
            if open & (1 << channel) == 0 {
                0
            } else {
                levels[channel]
            }
        })
    }

    /// The #462 stem interface. Both positions of `channels[ch]` carry the same
    /// unscaled level; the board applies `routing` and `volumes` once.
    #[must_use]
    pub fn current_stems(&self) -> PsgStems {
        let master = self.core.regs[20];
        PsgStems {
            digital: self.digital_outputs(),
            dac_enabled: self.dac_enabled_mask(),
            active: self.active_mask(),
            routing: self.core.regs[21],
            volumes: [((master >> 4) & 7) + 1, (master & 7) + 1],
            channels: self.stem_levels().map(|level| [level; 2]),
            vin: [0; 2],
        }
    }

    /// Side-effect-free view. `wave_ram` is the playing bank and
    /// `wave_position` the next nibble to fetch from it.
    #[must_use]
    pub fn inspect(&self) -> ApuInspection {
        let mut view = self.core.inspect();
        for (channel, digital) in view.channels.iter_mut().zip(self.digital_outputs()) {
            channel.digital = digital;
        }
        if self.wave_control & WAVE_DIMENSION != 0 {
            view.channels[2].frequency_millihz /= 2;
        }
        view.wave_ram = self.wave_banks[self.playing_bank()];
        view.wave_position = self.wave_index;
        view
    }

    fn valid(&self) -> bool {
        let core = &self.core;
        core.valid(Variant::AgbNative)
            && core.wave_ram == [0; 16]
            && !core.double_speed
            && !core.stopped
            && !core.wave.fetch_window
            && self.divider < FRAME_PERIOD
            && core.divider_high == (self.divider >= FRAME_HALF)
            && self.wave_control & !(WAVE_DIMENSION | WAVE_BANK) == 0
            && self.wave_index < 32
            && self.wave_nibble < 16
            && (-1..=1).contains(&self.noise_level)
            && (core.powered
                || (self.wave_control == 0
                    && !self.force_volume
                    && self.wave_index == 0
                    && self.wave_nibble == WAVE_CENTRE
                    && self.noise_level == 0))
    }
}

impl Stateful for AgbApu {
    type Scalars = AgbApu;
    type Config = ();
    const CHUNK: [u8; 4] = *b"AGBP";
    const VERSION: u16 = 1;

    fn config(&self) -> &() {
        &()
    }

    fn save_scalars(&self, out: &mut Self) {
        *out = *self;
    }

    fn load_scalars(&mut self, src: &Self) {
        *self = *src;
    }

    fn blocks<F: FnMut(&top_state::MemBlock)>(&self, _f: F) {}

    fn blocks_mut<F: FnMut(&mut top_state::MemBlock)>(&mut self, _f: F) {}

    fn validate(s: &Self, (): &()) -> Result<(), StateError> {
        if s.valid() {
            Ok(())
        } else {
            Err(StateError::InvalidScalar)
        }
    }
}

#[cfg(test)]
mod tests;
