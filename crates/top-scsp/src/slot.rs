// SPDX-License-Identifier: MPL-2.0
//! Playback of a slot: phase, loops, samples and the envelope. The rules are
//! in the crate header, quirks 1 to 5 and 9 to 11.

use top_state::pod_struct;

use crate::{Loop, SLOTS, SOUND_RAM_BYTES, Scsp, ScspState, SlotRegisters, Source, reg};

/// The highest attenuation: silence.
pub const LEVEL_MAX: u16 = 0x3FF;
/// The attenuation at key on.
const LEVEL_ATTACK: u16 = 0x280;
/// From this attenuation on a slot stops reading sound RAM.
const LEVEL_SILENT: u16 = 0x3C0;
/// Fraction bits of the phase, and those that the interpolation uses.
const PHASE_BITS: u32 = 14;
const BLEND_BITS: u32 = 6;

/// Envelope stage, in the coding of the slot monitor register.
pub mod stage {
    pub const ATTACK: u8 = 0;
    pub const DECAY_1: u8 = 1;
    pub const DECAY_2: u8 = 2;
    pub const RELEASE: u8 = 3;
}

/// Playback state of one slot.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct SlotState {
    /// Sample number from the start address.
    pub address: u16,
    /// Fraction of the way to the next sample, 14 bits. In a backward loop it
    /// counts towards the sample before.
    pub phase: u16,
    /// The loop start was reached once.
    pub in_loop: bool,
    pub backward: bool,
    /// The slot reads sound RAM.
    pub playing: bool,
    /// Envelope stage, see [`stage`].
    pub stage: u8,
    /// Envelope attenuation, 10 bits.
    pub level: u16,
    /// The output of the last sample period.
    pub output: i16,
}

pod_struct!(SlotState {
    1 => address: u16,
    2 => phase: u16,
    3 => in_loop: bool,
    4 => backward: bool,
    5 => playing: bool,
    6 => stage: u8,
    7 => level: u16,
    8 => output: i16,
});

impl SlotState {
    pub const SILENT: Self = Self {
        address: 0,
        phase: 0,
        in_loop: false,
        backward: false,
        playing: false,
        stage: stage::RELEASE,
        level: LEVEL_MAX,
        output: 0,
    };

    pub(crate) const fn valid(&self) -> bool {
        self.stage <= stage::RELEASE
            && self.level <= LEVEL_MAX
            && self.phase >> PHASE_BITS == 0
            && (!self.backward || self.in_loop)
    }

    fn key(&mut self, registers: &SlotRegisters) {
        if (self.stage == stage::RELEASE) != registers.key_on() {
            return;
        }
        if registers.key_on() {
            let fastest = registers.rates().0 + registers.rate_scaling() >= 0x20;
            *self = Self {
                playing: true,
                stage: stage::ATTACK,
                level: if fastest { 0 } else { LEVEL_ATTACK },
                output: self.output,
                ..Self::SILENT
            };
        } else {
            self.stage = stage::RELEASE;
        }
    }

    /// One sample period of the envelope. `time` counts the periods.
    fn run_envelope(&mut self, registers: &SlotRegisters, time: u32) {
        let (attack, decay_1, decay_2, release) = registers.rates();
        let set = match self.stage {
            stage::ATTACK => attack,
            stage::DECAY_1 => decay_1,
            stage::DECAY_2 => decay_2,
            _ => release,
        };
        let sum = set + registers.rate_scaling();
        let before = self.level;
        let held = self.stage == stage::ATTACK && sum >= 0x20;
        if set != 0
            && !held
            && let Some(shift) = envelope_step(sum.min(0x1F), time)
        {
            self.level = if self.stage == stage::ATTACK {
                before - ((before >> shift) + 1).min(before)
            } else {
                (before + (0x10 >> shift)).min(LEVEL_MAX)
            };
        }
        let (decay_level, _) = registers.decay_level_and_scaling();
        let link = registers.attack_ends_at_loop();
        match self.stage {
            stage::DECAY_1 if before >> 5 == decay_level => self.stage = stage::DECAY_2,
            stage::ATTACK if (link && self.in_loop) || (!link && before == 0) => {
                self.stage = stage::DECAY_1;
            }
            _ => {}
        }
    }

    /// Follow the loop points.
    fn run_loop(&mut self, registers: &SlotRegisters) {
        let (start, end) = registers.loop_points();
        let mode = registers.loop_mode();
        let next = self.address.wrapping_add(1);
        if !self.in_loop {
            if next > start {
                self.in_loop = true;
                if mode == Loop::Reverse {
                    // Turn at the start point and go on from the end point.
                    self.address = start.wrapping_add(end).wrapping_sub(next);
                    self.backward = true;
                }
            }
            return;
        }
        let turns = matches!(mode, Loop::Reverse | Loop::Alternating);
        let past = if self.backward {
            next <= if turns { start } else { end }
        } else {
            next > end
        };
        if !past {
            return;
        }
        if mode == Loop::Off {
            self.playing = false;
        }
        if mode == Loop::Alternating {
            // Reflect at the point that was passed.
            let point = if self.backward { start } else { end };
            self.address = point.wrapping_mul(2).wrapping_sub(next);
            self.backward = !self.backward;
        } else if self.backward && turns {
            self.address = self.address.wrapping_add(end).wrapping_sub(start);
        } else {
            self.address = self.address.wrapping_add(start).wrapping_sub(end);
        }
    }

    fn fraction(&self) -> i32 {
        let fraction = i32::from(self.phase >> (PHASE_BITS - BLEND_BITS));
        if self.backward {
            fraction ^ 0x3F
        } else {
            fraction
        }
    }

    /// FM moves the two fetches independently. Only the carrier's
    /// fraction weights their result.
    fn read(&self, registers: &SlotRegisters, sound_ram: &[u8], fm: i32, next: i32) -> i16 {
        let mask = registers.short_wave_mask();
        let sample = |base: u16, phase: i32| {
            // Sign-extend the eleven integer bits after the carry.
            let offset = ((phase >> BLEND_BITS) + 1024).rem_euclid(2048) - 1024;
            let index = (i32::from(base) + offset) & i32::from(mask);
            let number = u32::try_from(index).unwrap_or_default();
            let base = registers.start_address();
            let byte = |address: u32| {
                // Sound RAM fills the lower half of the 20-bit space.
                let address = address as usize & 0xF_FFFF;
                if address < SOUND_RAM_BYTES {
                    sound_ram[address]
                } else {
                    0
                }
            };
            let word = if registers.pcm8() {
                u16::from_be_bytes([byte(base + number), 0])
            } else {
                let at = (base & !1) + 2 * number;
                u16::from_be_bytes([byte(at), byte(at + 1)])
            };
            i32::from(signed(word ^ registers.reversed_bits()))
        };
        let phase = self.fraction() + fm;
        let near = sample(self.address, phase);
        let far = sample(self.address.wrapping_add(1), next + fm);
        let blend = phase & 0x3F;
        let sum = near * (0x40 - blend) + far * blend;
        // A mean of two 16-bit values.
        i16::try_from(sum >> BLEND_BITS).unwrap_or_default()
    }

    fn advance(&mut self, step: u32) {
        let phase = u32::from(self.phase) + step;
        let [_, _, high, low] = (phase & ((1 << PHASE_BITS) - 1)).to_be_bytes();
        self.phase = u16::from_be_bytes([high, low]);
        // Even at maximum positive modulation the step is under 288 samples.
        let samples = u16::try_from(phase >> PHASE_BITS).unwrap_or_default();
        self.address = if self.backward {
            self.address.wrapping_sub(samples)
        } else {
            self.address.wrapping_add(samples)
        };
    }

    /// The envelope attenuation that takes part in the output.
    fn audible_level(&self, registers: &SlotRegisters) -> u16 {
        let held = self.stage == stage::ATTACK && registers.attack_hold();
        if held || registers.envelope_off() {
            0
        } else {
            self.level
        }
    }

    /// What the monitor register shows of this slot.
    fn monitor(&self, registers: &SlotRegisters) -> u16 {
        let page = if self.playing { self.address >> 12 } else { 0 };
        page << 7 | u16::from(self.stage) << 5 | self.audible_level(registers) >> 5
    }

    /// Combine the envelope, total level and amplitude LFO before clipping.
    fn attenuate(&self, registers: &SlotRegisters, sample: i16, modulation: u16) -> i16 {
        if registers.direct() {
            return sample;
        }
        let level = self.audible_level(registers) + registers.total_level() * 4 + modulation;
        let level = level.min(LEVEL_MAX);
        // 6 dB per 40h, straight lines in between.
        let scaled = i32::from(sample) * i32::from(level & 0x3F ^ 0x7F);
        i16::try_from(scaled >> ((level >> 6) + 7)).unwrap_or_default()
    }
}

/// Whether the envelope moves in period `time` at `rate` (1 to 1Fh), and the
/// shift of its step: 10h >> shift in the decays.
fn envelope_step(rate: u16, time: u32) -> Option<u32> {
    let rate = u32::from(rate);
    let half = rate & 1;
    if rate >= 0x18 {
        // Every second period; odd rates mix two step sizes.
        let base = (0x20 - rate.min(0x1E)) / 2;
        let slower = if rate < 0x1E { half & time >> 1 } else { 0 };
        return (time & 1 == 0).then_some(base + slower);
    }
    // Each two rates less take twice as long. An odd rate has three steps in
    // the time in which the even one below has two.
    let period = (0x18 - rate) / 2;
    let zeros = time.trailing_zeros();
    let due = if half == 0 {
        zeros == period
    } else {
        zeros == period + 1 || zeros == period + 2
    };
    due.then_some(4)
}

fn signed(word: u16) -> i16 {
    i16::from_be_bytes(word.to_be_bytes())
}

impl SlotRegisters {
    /// The attack ends at the loop start and not at level 0 (LPSLNK).
    #[must_use]
    pub const fn attack_ends_at_loop(&self) -> bool {
        self.words[5] & 0x4000 != 0
    }

    /// The envelope is replaced by no attenuation. The bit is not in \[1].
    /// Reading of \[3].
    #[must_use]
    pub const fn envelope_off(&self) -> bool {
        self.words[5] & 0x8000 != 0
    }

    /// The attack stage plays at full level (EGHOLD).
    #[must_use]
    pub const fn attack_hold(&self) -> bool {
        self.words[4] & 0x20 != 0
    }

    /// The sample skips the envelope and the total level (SDIR).
    #[must_use]
    pub const fn direct(&self) -> bool {
        self.words[6] & 0x100 != 0
    }

    /// The bits that SBCTL reverses.
    #[must_use]
    pub const fn reversed_bits(&self) -> u16 {
        match self.words[0] >> 9 & 3 {
            0 => 0,
            1 => 0x7FFF,
            2 => 0x8000,
            _ => 0xFFFF,
        }
    }

    /// What KRS and OCT add to the rates, 0 to Fh.
    #[must_use]
    pub fn rate_scaling(&self) -> u16 {
        let (_, scaling) = self.decay_level_and_scaling();
        if scaling == 0xF {
            return 0;
        }
        scaling
            .saturating_add_signed(self.pitch().0.into())
            .min(0xF)
    }

    /// Unmodulated phase step in 1/4000h samples.
    #[must_use]
    pub fn phase_step(&self) -> u32 {
        self.modulated_step(0)
    }

    fn modulated_step(&self, pitch: i32) -> u32 {
        // Bit 10 is not in \[1]; it takes away the leading one.
        let mantissa = i32::from(self.words[8] & 0x7FF ^ 0x400);
        // Round a negative displacement down before scaling by OCT.
        let delta = ((mantissa >> 4) * pitch) >> 6;
        let octave = u32::from(self.words[8] >> 11 & 0xF ^ 8);
        u32::try_from(mantissa + delta).unwrap_or_default() << octave >> 4
    }

    /// The mask on sample numbers: with bit 15 of the pitch word a slot
    /// repeats a wave of 80h, 100h, 200h or 400h samples by the lowest set bit
    /// of LEA bits 10..7. The bit is not in \[1]. Reading of \[3].
    #[must_use]
    pub const fn short_wave_mask(&self) -> u16 {
        let size = self.words[3] & 0x780;
        if self.words[8] & 0x8000 == 0 || size == 0 {
            return 0xFFFF;
        }
        (1 << size.trailing_zeros()) - 1
    }
}

impl ScspState {
    /// Scale the full signed sum, then round down to 1/32 sample.
    /// The result in 64ths therefore has bit zero clear (rule 5).
    fn displacement(&self, position: usize, control: u16) -> i32 {
        let depth = control >> 12;
        if depth <= 4 {
            return 0;
        }
        let input = |selector: u16| {
            let index = (position + usize::from(selector & 0x3F)) % self.stack.len();
            i32::from(signed(self.stack[index]))
        };
        let sum = input(control >> 6) + input(control);
        // Even two minimum words scaled by 2^15 fit in i32.
        ((sum << depth) >> 11) * 2
    }

    /// Reads precede the write four slots behind. During slots 0..3
    /// the last four outputs still belong to the previous period.
    fn write_stack(&mut self, position: usize) {
        let index = (position + self.stack.len() - 4) % self.stack.len();
        let producer = index % SLOTS;
        if self.slots[producer].words[6] & 0x200 == 0 {
            self.stack[index] = u16::from_be_bytes(self.playback[producer].output.to_be_bytes());
        }
    }
}

impl Scsp {
    /// One sample period of all slots.
    pub(crate) fn run_slots(&mut self) {
        let sound_ram = self.sound_ram.bytes();
        let s = &mut *self.state;
        let keys = core::mem::take(&mut s.key_execute);
        for (slot, registers) in s.playback.iter_mut().zip(&s.slots) {
            slot.playing &= slot.level < LEVEL_SILENT || registers.envelope_off();
            slot.run_envelope(registers, s.time);
            if keys {
                slot.key(registers);
            }
            slot.run_loop(registers);
        }
        let monitor = &mut s.common[(reg::MONITOR - reg::COMMON) as usize / 2];
        let monitored = usize::from(*monitor >> 11);
        *monitor = *monitor & 0xF800 | s.playback[monitored].monitor(&s.slots[monitored]);
        for number in 0..SLOTS {
            let position = (s.time as usize & 1) * SLOTS + number;
            let registers = &s.slots[number];
            let slot = &s.playback[number];
            let control = registers.words[9];
            let noise = s.noise.to_le_bytes()[0];
            let mut sample = match registers.source() {
                Source::Noise => signed(u16::from_be_bytes([noise, 0]) ^ registers.reversed_bits()),
                _ => signed(registers.reversed_bits()),
            };
            if slot.playing && registers.source() == Source::SoundRam {
                let fm = s.displacement(position, registers.words[7]);
                let next = s.playback[(number + 1) % SLOTS].fraction();
                sample = slot.read(registers, sound_ram, fm, next);
            }
            let slot = &mut s.playback[number];
            let lfo = &mut s.lfo[number];
            if slot.playing {
                slot.advance(registers.modulated_step(lfo.pitch(control, noise)));
            }
            lfo.advance(control);
            // A shift register of 17 bits, one step per slot.
            let feedback = (s.noise >> 5 ^ s.noise) & 1;
            s.noise = s.noise >> 1 | feedback << 16;
            let modulation = lfo.amplitude(control, s.noise.to_le_bytes()[0]);
            slot.output = slot.attenuate(registers, sample, modulation);
            s.write_stack(position);
        }
    }
}
