// SPDX-License-Identifier: MPL-2.0
//! YM2413 digital pin model. One call to [`Ym2413::clock`] advances four
//! master clocks and returns the MO/RO latches at entry.
#![no_std]
#![forbid(unsafe_code)]
#![allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]

mod bus;
mod envelope;
mod rom;

use bus::Bus;
use envelope::Envelope;
use rom::{EXPONENT, INSTRUMENTS, LOG_SINE};
use top_state::pod_struct;

/// Number of operator steps in a native YM2413 sample.
pub const STEPS: u8 = 18;

/// Four master clocks are consumed per operator step.
pub const CLOCKS_PER_STEP: u8 = 4;

const PHASE_MASK: u32 = (1 << 19) - 1;
const CHANNEL: [usize; STEPS as usize] = [0, 1, 2, 0, 1, 2, 3, 4, 5, 3, 4, 5, 6, 7, 8, 6, 7, 8];

const fn carrier(slot: u8) -> bool {
    (slot / 3) & 1 != 0
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
struct Channel {
    low: u8,
    control: u8,
    instrument_volume: u8,
}

pod_struct!(Channel { 1 => low: u8, 2 => control: u8, 3 => instrument_volume: u8 });

#[derive(Clone, Copy, PartialEq, Eq)]
enum Voice {
    Modulator,
    Carrier,
    PercussionModulator,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
struct Patch {
    fnum: u16,
    block: u8,
    flags: u8,
    wave_feedback: u8,
    total_level: u8,
    ksl: u8,
    attack_decay: u8,
    sustain_release: u8,
}

pod_struct!(Patch {
    1 => fnum: u16, 2 => block: u8, 3 => flags: u8, 4 => wave_feedback: u8,
    5 => total_level: u8, 6 => ksl: u8, 7 => attack_decay: u8, 8 => sustain_release: u8,
});

impl Patch {
    fn capture(channel: Channel, bytes: [u8; 8], voice: Voice) -> Self {
        let carrier = voice == Voice::Carrier;
        let half = usize::from(carrier);
        let instrument = channel.instrument_volume >> 4;
        let volume = channel.instrument_volume & 15;
        Self {
            fnum: u16::from(channel.low) | (u16::from(channel.control & 1) << 8),
            block: (channel.control >> 1) & 7,
            flags: bytes[half],
            wave_feedback: bytes[3],
            total_level: if carrier {
                volume << 2
            } else if voice == Voice::PercussionModulator {
                instrument << 2
            } else {
                bytes[2] & 63
            },
            ksl: bytes[2 + half] >> 6,
            attack_decay: bytes[4 + half],
            sustain_release: bytes[6 + half],
        }
    }

    fn increment(self, position: u8) -> u32 {
        const TWICE_MUL: [u32; 16] = [1, 2, 4, 6, 8, 10, 12, 14, 16, 18, 20, 20, 24, 24, 30, 30];
        let mut w = u32::from(self.fnum) << 1;
        if self.flags & 0x40 != 0 {
            w = match position {
                1 | 3 => w + (w >> 8),
                2 => w + (w >> 7),
                5 | 7 => w - (w >> 8),
                6 => w - (w >> 7),
                _ => w,
            };
        }
        let scaled = (w << self.block) >> 1;
        (scaled * TWICE_MUL[usize::from(self.flags & 15)]) >> 1
    }

    const fn sustained(self) -> bool {
        self.flags & 0x20 != 0
    }

    fn valid(self) -> bool {
        self.fnum <= 511 && self.block <= 7 && self.total_level <= 63 && self.ksl <= 3
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
struct Lfo {
    am_word: u16,
    am_down: bool,
    am_carry: u8,
    am_step: bool,
    am_level: u8,
    sample: u16,
    vibrato: u8,
    noise: u32,
}

pod_struct!(Lfo {
    1 => am_word: u16, 2 => am_down: bool, 3 => am_carry: u8, 4 => am_step: bool,
    5 => am_level: u8, 6 => sample: u16, 7 => vibrato: u8, 8 => noise: u32,
});

impl Lfo {
    fn clock(&mut self, step: u8, test: u8) {
        let fast = test & 8 != 0;
        let reset = test & 2 != 0;
        let increment = (self.am_step || fast) && step <= 8 && (self.am_down || step == 0);
        if step == 0 {
            self.am_level = (self.am_word >> 3) as u8 & 15;
            if self.am_down {
                self.am_down = self.am_word & 0x7f != 0;
            } else {
                self.am_down = self.am_word & 0x69 == 0x69;
            }
        }
        if step >= 9 {
            self.am_carry = 0;
        }
        let sum = (self.am_word as u8 & 1) + u8::from(increment) + self.am_carry;
        self.am_word = (self.am_word >> 1) | (u16::from(sum & 1) << 8);
        self.am_carry = sum >> 1;
        if step == STEPS - 1 {
            self.sample = (self.sample + 1) & 1023;
            self.am_step = self.sample % 64 == 0;
            if fast || self.sample == 0 {
                self.vibrato = (self.vibrato + 1) & 7;
            }
        }
        let noise_in = if reset || self.noise == 0 {
            1
        } else {
            (self.noise ^ (self.noise >> 14)) & 1
        };
        self.noise = (self.noise >> 1) | (noise_in << 22);
        if reset {
            self.am_down = false;
            self.am_word &= 255;
            self.sample = 0;
            self.vibrato = 0;
        }
    }

    fn valid(self) -> bool {
        self.am_word <= 511
            && self.am_carry <= 1
            && self.am_level <= 15
            && self.sample <= 1023
            && self.vibrato <= 7
            && self.noise < 1 << 23
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
struct LogSample {
    code: u16,
    negative: bool,
    wave_bits: u8,
}

pod_struct!(LogSample { 1 => code: u16, 2 => negative: bool, 3 => wave_bits: u8 });

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
struct Exponent {
    mantissa: i16,
    shift: u8,
    negative: bool,
    wave_bits: u8,
    silent: bool,
}

pod_struct!(Exponent {
    1 => mantissa: i16, 2 => shift: u8, 3 => negative: bool, 4 => wave_bits: u8, 5 => silent: bool,
});

impl LogSample {
    fn new(index: u16, wave_bits: u8) -> Self {
        let low = index as u8;
        let quarter = if index & 0x100 == 0 { low } else { !low };
        Self {
            code: LOG_SINE[usize::from(quarter)],
            negative: index & 0x200 != 0,
            wave_bits,
        }
    }

    fn exponent(self, env: &Envelope) -> Exponent {
        let log = (self.code + (u16::from(env.attenuation) << 4)).min(4095);
        Exponent {
            mantissa: EXPONENT[usize::from(log & 255)],
            shift: (log >> 8) as u8,
            negative: self.negative,
            wave_bits: self.wave_bits,
            silent: env.silent,
        }
    }
}

impl Exponent {
    const fn linear(self, carrier_style: bool) -> i16 {
        let half_wave = self.wave_bits & (if carrier_style { 0x10 } else { 0x08 }) != 0;
        let shift = if self.silent || (self.negative && half_wave) {
            self.shift | 0x0c
        } else {
            self.shift
        };
        let value = self.mantissa >> shift;
        if self.negative && !self.silent {
            !value
        } else {
            value
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Rhythm {
    mode: u8,
    delay: u8,
    record: u8,
    hat_phase: u16,
    cymbal_phase: u16,
    replays: [i16; 5],
}

impl Default for Rhythm {
    fn default() -> Self {
        Self {
            mode: 0,
            delay: 0,
            record: 6,
            hat_phase: 0,
            cymbal_phase: 0,
            replays: [0; 5],
        }
    }
}

pod_struct!(Rhythm {
    1 => mode: u8, 2 => delay: u8, 3 => record: u8,
    4 => hat_phase: u16, 5 => cymbal_phase: u16, 6 => replays: [i16; 5],
});

impl Rhythm {
    fn age(&mut self, mode: Option<u8>, step: u8) {
        self.record = (self.record + 1).min(6);
        self.delay = (self.delay >> 1) | (self.delay & 0x80);
        if let Some(value) = mode {
            self.mode = value & 63;
            self.delay = (self.delay & 0x7f) | ((self.mode & 32) << 2);
        }
        if step == 11 && self.newest() {
            self.record = 0;
        }
    }

    const fn newest(self) -> bool {
        self.delay & 0x80 != 0
    }

    const fn older(self) -> bool {
        self.delay & 0x40 != 0
    }

    fn base(&mut self, phase: u16, step: u8, noise: u16) -> u16 {
        const HAT: u16 = (1 << 2) | (1 << 3) | (1 << 7) | (1 << 8);
        const CYMBAL: u16 = (1 << 3) | (1 << 5);
        if step == 13 {
            self.hat_phase = phase & HAT;
        }
        if !self.newest() {
            return phase;
        }
        if step == 17 {
            self.cymbal_phase = phase & CYMBAL;
        }
        let hh = self.hat_phase;
        let tc = self.cymbal_phase;
        let rm = ((hh >> 2 ^ hh >> 7) | (hh >> 3 ^ tc >> 5) | (tc >> 3 ^ tc >> 5)) & 1;
        match step {
            13 => (rm << 9) | if rm ^ noise == 1 { 0xd0 } else { 0x34 },
            16 => (hh & 0x100) << 1 | ((hh & 0x100) ^ (noise << 8)),
            17 => (rm << 9) | 0x100,
            _ => phase,
        }
    }

    fn code(&mut self, slot: u8, linear: i16) -> i16 {
        let shifted = linear >> 3;
        let first = match slot {
            13 => Some(0),
            14 => Some(1),
            15 => Some(2),
            16 => Some(3),
            17 => Some(4),
            _ => None,
        };
        if let Some(first) = first {
            self.replays[first] = shifted;
        }
        if carrier(slot) || (self.newest() && matches!(slot, 13 | 14)) {
            return shifted;
        }
        if self.newest() {
            match slot {
                0..=2 => return self.replays[usize::from(slot)],
                6..=7 => return self.replays[usize::from(slot - 3)],
                _ => (),
            }
        }
        0
    }

    fn pins(self, slot: u8, mut code: i16) -> [i16; 2] {
        let melody = carrier(slot) && (slot < 12 || !self.older());
        let rhythm = self.older() && matches!(slot, 0..=2 | 6..=7 | 13..=17);
        let mut idle = code >> 8;
        if code >= 0 {
            code += 1;
            idle += 1;
        }
        [
            if melody { code } else { idle },
            if rhythm { code } else { idle },
        ]
    }
}

/// Voice whose signal is currently present on the multiplexed output.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum OutputSource {
    /// Zero-based melody channel.
    Melody(u8),
    /// Bass drum, snare, tom, cymbal or high-hat in that order.
    Rhythm(u8),
}

/// The complete YM2413 image, including pending bus writes and all in-flight
/// pipeline values. Its [`top_state::Pod`] encoding supports mid-sample saves.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Ym2413 {
    step: u8,
    channels: [Channel; 9],
    user_patch: [u8; 8],
    test: u8,
    phase: [u32; STEPS as usize],
    phase_base: u32,
    increment: u32,
    patch: Patch,
    envelope: Envelope,
    lfo: Lfo,
    bus: Bus,
    log: Option<LogSample>,
    exponent: Exponent,
    linear: i16,
    feedback: [[i16; 2]; 9],
    feedback_sum: i16,
    modulator: u16,
    rhythm: Rhythm,
    drive: i16,
    pins: [i16; 2],
}

pod_struct!(Ym2413 {
    1 => step: u8, 2 => channels: [Channel; 9], 3 => user_patch: [u8; 8], 4 => test: u8,
    5 => phase: [u32; STEPS as usize], 6 => phase_base: u32, 7 => increment: u32,
    8 => patch: Patch, 9 => envelope: Envelope, 10 => lfo: Lfo, 11 => bus: Bus,
    12 => log: Option<LogSample>, 13 => exponent: Exponent, 14 => linear: i16, 15 => feedback: [[i16; 2]; 9],
    16 => feedback_sum: i16, 17 => modulator: u16, 18 => rhythm: Rhythm,
    19 => drive: i16, 20 => pins: [i16; 2],
});

impl Ym2413 {
    /// Install the cold digital image.
    pub fn reset(&mut self) {
        *self = Self::default();
    }

    /// The operator step due on the next clock call.
    #[must_use]
    pub const fn step(&self) -> u8 {
        self.step
    }

    /// Present an address strobe in the current operator step.
    pub fn write_address(&mut self, addr: u8) {
        self.bus.write(false, addr);
    }

    /// Present a data strobe in the current operator step.
    pub fn write_data(&mut self, data: u8) {
        self.bus.write(true, data);
    }

    /// Source of the pins that the next call to `clock` returns.
    #[must_use]
    pub fn output_source(&self) -> Option<OutputSource> {
        // The returned pins were produced on the preceding step, three
        // slots after the driving operator entered the output pipeline.
        let slot = (self.step + STEPS - 4) % STEPS;
        let rhythm = self.rhythm.older();
        if carrier(slot) && (slot < 12 || !rhythm) {
            return u8::try_from(CHANNEL[usize::from(slot)])
                .ok()
                .map(OutputSource::Melody);
        }
        let drum = match slot {
            2 | 15 => 0,
            6 | 16 => 1,
            1 | 14 => 2,
            7 | 17 => 3,
            0 | 13 => 4,
            _ => return None,
        };
        rhythm.then_some(OutputSource::Rhythm(drum))
    }

    /// Advance one operator step and return the pin pair latched at entry.
    pub fn clock(&mut self) -> [i16; 2] {
        let pins = self.pins;
        let step = self.step;
        let next = (step + 1) % STEPS;
        let mode = self.bus.mode_write();
        self.rhythm.age(
            mode.filter(|&(addr, _)| addr == 14).map(|(_, value)| value),
            step,
        );
        if let Some((addr, value)) = mode {
            match addr {
                0..=7 => self.user_patch[usize::from(addr)] = value,
                15 => self.test = value & 15,
                _ => (),
            }
        }

        let previous = (step + STEPS - 1) % STEPS;
        let linear_slot = (step + STEPS - 2) % STEPS;
        let driver_slot = (step + STEPS - 3) % STEPS;
        self.pins = self.rhythm.pins(driver_slot, self.drive);
        let linear_carrier =
            carrier(linear_slot) || (self.rhythm.newest() && matches!(linear_slot, 13 | 14));
        self.linear = self.exponent.linear(linear_carrier);
        self.drive = self.rhythm.code(linear_slot, self.linear);

        let accumulator = self.phase[usize::from(step)];
        self.phase[usize::from(previous)] = (self.phase_base + self.increment) & PHASE_MASK;
        let phase = (accumulator >> 9) as u16;
        let drum = self.rhythm.older() && matches!(step, 13 | 14);
        self.phase_base = if self.test & 4 != 0 || self.envelope.restart(carrier(step) || drum) {
            0
        } else {
            accumulator
        };
        self.increment = self.patch.increment(self.lfo.vibrato);

        let base = self.rhythm.base(phase, step, self.lfo.noise as u16 & 1);
        let fb = self.patch.wave_feedback & 7;
        let offset = if carrier(step) {
            if self.rhythm.older() && matches!(step, 16 | 17) {
                0
            } else {
                self.modulator << 1
            }
        } else if fb == 0 || drum {
            0
        } else {
            ((self.feedback_sum >> 1) >> (7 - fb)) as u16
        };
        // The cold latch has no producing operator until the first phase
        // read. U-0487: provisionally keep a zero exponent during pipeline fill.
        self.exponent = self
            .log
            .map_or_else(Exponent::default, |log| log.exponent(&self.envelope));
        self.log = Some(LogSample::new(
            base.wrapping_add(offset),
            self.patch.wave_feedback & 0x18,
        ));
        self.modulator = self.linear as u16 & 511;
        if !linear_carrier {
            let history = &mut self.feedback[CHANNEL[usize::from(linear_slot)]];
            *history = [self.linear, history[0]];
        }
        let history = self.feedback[CHANNEL[usize::from(next)]];
        self.feedback_sum = history[0] + history[1];

        self.lfo.clock(step, self.test);
        self.envelope.clock(
            step,
            self.patch,
            self.lfo.am_level,
            self.test,
            self.bus.byte,
        );
        self.capture(step, next);
        self.commit(step);
        self.bus.finish_step();
        self.step = next;
        pins
    }

    fn capture(&mut self, step: u8, next: u8) {
        const DRUM_KEYS: [u8; 6] = [16, 1, 4, 16, 8, 2];
        let ch = self.channels[CHANNEL[usize::from(next)]];
        let record = usize::from(self.rhythm.record);
        let instrument = usize::from(ch.instrument_volume >> 4);
        let (bytes, drum_key) = if record < 6 {
            (
                INSTRUMENTS[15 + record % 3],
                self.rhythm.mode & DRUM_KEYS[record] != 0,
            )
        } else if instrument == 0 {
            (self.user_patch, false)
        } else {
            (INSTRUMENTS[instrument - 1], false)
        };
        let voice = if carrier(next) {
            Voice::Carrier
        } else if matches!(record, 1 | 2) {
            Voice::PercussionModulator
        } else {
            Voice::Modulator
        };
        self.patch = Patch::capture(ch, bytes, voice);
        self.envelope.capture(
            step,
            self.patch,
            ch.control & 16 != 0 || drum_key,
            ch.control & 32 != 0,
            voice,
        );
    }

    fn commit(&mut self, step: u8) {
        if let Some((group, value)) = self.bus.channel_write(step) {
            let ch = &mut self.channels[usize::from(step % 9)];
            match group {
                1 => ch.low = value,
                2 => ch.control = value & 63,
                3 => ch.instrument_volume = value,
                _ => (),
            }
        }
    }

    /// Check bounds before installing a decoded image.
    #[must_use]
    pub fn valid(&self) -> bool {
        let linear_valid = |v: i16| (-2043..=2042).contains(&v);
        self.step < STEPS
            && self.channels.iter().all(|ch| ch.control <= 63)
            && self.test <= 15
            && self.phase.iter().all(|&p| p <= PHASE_MASK)
            && self.phase_base <= PHASE_MASK
            && self.increment < 1 << 21
            && self.patch.valid()
            && self.envelope.valid()
            && self.lfo.valid()
            && self.bus.valid()
            && self
                .log
                .is_none_or(|log| log.code <= 0x859 && log.wave_bits & !0x18 == 0)
            && (0..=0x7fa).contains(&self.exponent.mantissa)
            && self.exponent.shift <= 15
            && self.exponent.wave_bits & !0x18 == 0
            && linear_valid(self.linear)
            && self.feedback.iter().flatten().copied().all(linear_valid)
            && (-4086..=4084).contains(&self.feedback_sum)
            && self.modulator <= 511
            && self.rhythm.mode <= 63
            && self.rhythm.record <= 6
            && (-256..=255).contains(&self.drive)
            && self.rhythm.replays.iter().all(|v| (-256..=255).contains(v))
            && self.pins.iter().all(|v| (-256..=256).contains(v))
    }
}
