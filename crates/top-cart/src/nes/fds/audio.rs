// SPDX-License-Identifier: MPL-2.0
//! RP2C33 wavetable and modulator. See S-NES-FDS §4 for register semantics,
//! fixed-point pitch rounding and the analog output calibration.

use top_state::Pod;

use super::CpuReadResult;

const PHASE_MASK: u8 = 63;
const MOD_STEPS: [i8; 8] = [0, 1, 2, 4, 0, -4, -2, -1];
const VOLUME_WEIGHTS: [u8; 4] = [36, 24, 17, 14];
// At Famicom M2, 459 / 65536 approximates a 2 kHz one-pole filter.
// Full scale is 12/5 of the mixer's 4895-unit single-pulse peak.
const FILTER_ALPHA: i64 = 459;
const FDS_PEAK: i32 = 11_748;
const FILTER_SHIFT: u32 = 16;

#[derive(Clone, Copy, Debug, Eq, PartialEq, Pod)]
struct Envelope {
    #[id(1)]
    control: u8,
    #[id(2)]
    gain: u8,
    #[id(3)]
    timer: u32,
}

impl Envelope {
    const fn cold() -> Self {
        Self {
            control: 0,
            gain: 0,
            timer: 8 * 0xe8,
        }
    }

    fn reload(&mut self, master: u8) {
        self.timer = 8 * (u32::from(self.control & 63) + 1) * u32::from(master);
    }

    fn write(&mut self, value: u8, master: u8) {
        self.control = value;
        if value & 0x80 != 0 {
            self.gain = value & 63;
        }
        self.reload(master);
    }

    fn tick(&mut self, master: u8) {
        if master == 0 || self.control & 0x80 != 0 {
            return;
        }
        self.timer = self.timer.saturating_sub(1);
        if self.timer == 0 {
            self.reload(master);
            if self.control & 0x40 == 0 {
                self.gain = self.gain.saturating_sub(1);
            } else if self.gain < 32 {
                self.gain += 1;
            }
        }
    }

    const fn valid_shape(self) -> bool {
        self.gain <= 63
            && self.timer <= 8 * 64 * 255
            && (self.control & 0x80 == 0 || self.gain == self.control & 63)
    }
}

/// Side-effect-free peek snapshot of one `RP2C33` FDS audio envelope.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct FdsEnvelopeDebug {
    pub control: u8,
    pub gain: u8,
    pub timer: u32,
}

/// Side-effect-free peek snapshot of the `RP2C33` FDS wavetable synthesizer.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct FdsAudioDebug {
    pub wave: [u8; 64],
    pub modulation: [u8; 64],
    pub wave_freq: u16,
    pub mod_freq: u16,
    pub wave_accum: u16,
    pub mod_accum: u16,
    pub wave_pos: u8,
    pub mod_pos: u8,
    pub mod_counter: i8,
    pub wave_control: u8,
    pub mod_halted: bool,
    pub volume_control: u8,
    pub master_speed: u8,
    pub volume: FdsEnvelopeDebug,
    pub depth: FdsEnvelopeDebug,
    pub effective_pitch: i32,
    pub dac: u8,
    pub filter: i32,
    pub sample: i16,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Pod)]
pub struct FdsAudio {
    #[id(1)]
    wave: [u8; 64],
    #[id(2)]
    modulation: [u8; 64],
    #[id(3)]
    wave_freq: u16,
    #[id(4)]
    mod_freq: u16,
    #[id(5)]
    wave_accum: u16,
    #[id(6)]
    mod_accum: u16,
    #[id(7)]
    wave_pos: u8,
    #[id(8)]
    mod_pos: u8,
    #[id(9)]
    mod_counter: i8,
    #[id(10)]
    wave_control: u8,
    #[id(11)]
    mod_halted: bool,
    #[id(12)]
    volume_control: u8,
    #[id(13)]
    master_speed: u8,
    #[id(14)]
    volume: Envelope,
    #[id(15)]
    depth: Envelope,
    #[id(16)]
    dac: u8,
    #[id(17)]
    filter: i32,
}

impl FdsAudio {
    /// Deterministic cold-boot `RP2C33` wavetable audio state.
    #[must_use]
    pub const fn cold() -> Self {
        Self {
            wave: [0; 64],
            modulation: [0; 64],
            wave_freq: 0,
            mod_freq: 0,
            wave_accum: 0,
            mod_accum: 0,
            wave_pos: 0,
            mod_pos: 0,
            mod_counter: 0,
            wave_control: 0x80,
            mod_halted: true,
            volume_control: 0,
            master_speed: 0xe8,
            volume: Envelope::cold(),
            depth: Envelope::cold(),
            dac: 0,
            filter: 0,
        }
    }

    pub(super) fn valid_shape(&self) -> bool {
        self.wave.iter().all(|&value| value <= 63)
            && self.modulation.iter().all(|&value| value <= 7)
            && self.wave_freq <= 0x0fff
            && self.mod_freq <= 0x0fff
            && self.wave_pos <= 63
            && self.mod_pos <= 63
            && (-64..=63).contains(&self.mod_counter)
            && self.wave_control & !0xc0 == 0
            && self.volume_control & !0x83 == 0
            && (self.wave_control & 0x80 == 0 || self.wave_pos == 0)
            && (!self.mod_halted || self.mod_accum == 0)
            && self.volume.valid_shape()
            && self.depth.valid_shape()
            && self.dac <= 63
            && (0..=FDS_PEAK << FILTER_SHIFT).contains(&self.filter)
    }

    /// Side-effect-free read of `$4040–$407F`, `$4090`, or `$4092`.
    #[must_use]
    pub fn peek(&self, addr: u16) -> CpuReadResult {
        let value = match addr {
            0x4040..=0x407f => {
                let index = if self.volume_control & 0x80 == 0 {
                    self.wave_pos & PHASE_MASK
                } else {
                    // The low byte contains the six-bit wave index without a narrowing cast.
                    addr.to_le_bytes()[0] & PHASE_MASK
                };
                self.wave[usize::from(index)]
            }
            0x4090 => self.volume.gain,
            0x4092 => self.depth.gain,
            _ => return CpuReadResult::OpenBus,
        };
        CpuReadResult::Partial { value, mask: 63 }
    }

    /// Apply an `RP2C33` audio register write (`$4040–$408A`).
    pub fn write(&mut self, addr: u16, value: u8) {
        match addr {
            0x4040..=0x407f if self.volume_control & 0x80 != 0 => {
                self.wave[usize::from(addr & 63)] = value & 63;
            }
            0x4080 => self.volume.write(value, self.master_speed),
            0x4082 => self.wave_freq = (self.wave_freq & 0x0f00) | u16::from(value),
            0x4083 => self.wave_control(value),
            0x4084 => self.depth.write(value, self.master_speed),
            0x4085 => self.mod_counter = signed_mod(value),
            0x4086 => self.mod_freq = (self.mod_freq & 0x0f00) | u16::from(value),
            0x4087 => {
                self.mod_freq = high_nibble(self.mod_freq, value);
                self.mod_halted = value & 0x80 != 0;
                if self.mod_halted {
                    self.mod_accum = 0;
                }
            }
            0x4088 if self.mod_halted => {
                self.modulation[usize::from(self.mod_pos & PHASE_MASK)] = value & 7;
                self.modulation[usize::from((self.mod_pos + 1) & PHASE_MASK)] = value & 7;
                self.mod_pos = (self.mod_pos + 2) & PHASE_MASK;
            }
            0x4089 => self.volume_control = value & 0x83,
            0x408a => {
                self.master_speed = value;
                self.reload_envelopes();
            }
            _ => {}
        }
    }

    fn wave_control(&mut self, value: u8) {
        self.wave_freq = high_nibble(self.wave_freq, value);
        self.wave_control = value & 0xc0;
        if value & 0x80 != 0 {
            self.wave_pos = 0;
            self.wave_accum = 0;
        }
        if value & 0xc0 != 0 {
            self.reload_envelopes();
        }
    }

    fn reload_envelopes(&mut self) {
        self.volume.reload(self.master_speed);
        self.depth.reload(self.master_speed);
    }

    fn step_modulator(&mut self) {
        if self.mod_halted {
            return;
        }
        let (phase, carry) = self.mod_accum.overflowing_add(self.mod_freq);
        self.mod_accum = phase;
        if carry {
            let code = usize::from(self.modulation[usize::from(self.mod_pos & PHASE_MASK)] & 7);
            self.mod_counter = if code == 4 {
                0
            } else {
                signed_mod(self.mod_counter.wrapping_add(MOD_STEPS[code]).to_le_bytes()[0])
            };
            self.mod_pos = (self.mod_pos + 1) & PHASE_MASK;
        }
    }

    fn pitch(&self) -> i32 {
        let product = i32::from(self.mod_counter) * i32::from(self.depth.gain);
        let mut scale = product >> 4;
        if product & 15 != 0 && scale & 0x80 == 0 {
            scale += if self.mod_counter < 0 { -1 } else { 2 };
        }
        let scale = (scale + 64).rem_euclid(256) - 64;
        let carrier = i32::from(self.wave_freq);
        carrier + ((carrier * scale + 32) >> 6)
    }

    /// Advance the `RP2C33` wavetable, modulator, envelopes, and 2 kHz filter by one `M2` cycle.
    pub fn tick(&mut self) {
        if self.wave_control == 0 {
            self.volume.tick(self.master_speed);
            self.depth.tick(self.master_speed);
        }
        self.step_modulator();
        if self.wave_control & 0x80 == 0
            && let Ok(step) = u16::try_from(self.pitch())
        {
            let (phase, carry) = self.wave_accum.overflowing_add(step);
            self.wave_accum = phase;
            self.wave_pos = (self.wave_pos + u8::from(carry)) & PHASE_MASK;
        }
        if self.volume_control & 0x80 == 0 {
            let sample = u32::from(self.wave[usize::from(self.wave_pos & PHASE_MASK)]);
            let weight = u32::from(VOLUME_WEIGHTS[usize::from(self.volume_control & 3)]);
            let gain = u32::from(self.volume.gain.min(32));
            self.dac = u8::try_from(sample * weight * gain / 1152).unwrap_or(0);
        }
        let target = (i32::from(self.dac) * FDS_PEAK / 63) << FILTER_SHIFT;
        let diff = i64::from(target - self.filter);
        let step = (diff * FILTER_ALPHA).div_euclid(1 << FILTER_SHIFT);
        self.filter += i32::try_from(step).unwrap_or(0);
    }

    /// Current filtered signed Q15 FDS expansion-audio sample (`0..=11_748`).
    #[must_use]
    pub fn sample(&self) -> i16 {
        i16::try_from((self.filter + (1 << (FILTER_SHIFT - 1))) >> FILTER_SHIFT).unwrap_or(0)
    }

    pub(super) fn debug_snapshot(&self) -> FdsAudioDebug {
        FdsAudioDebug {
            wave: self.wave,
            modulation: self.modulation,
            wave_freq: self.wave_freq,
            mod_freq: self.mod_freq,
            wave_accum: self.wave_accum,
            mod_accum: self.mod_accum,
            wave_pos: self.wave_pos,
            mod_pos: self.mod_pos,
            mod_counter: self.mod_counter,
            wave_control: self.wave_control,
            mod_halted: self.mod_halted,
            volume_control: self.volume_control,
            master_speed: self.master_speed,
            volume: FdsEnvelopeDebug {
                control: self.volume.control,
                gain: self.volume.gain,
                timer: self.volume.timer,
            },
            depth: FdsEnvelopeDebug {
                control: self.depth.control,
                gain: self.depth.gain,
                timer: self.depth.timer,
            },
            effective_pitch: self.pitch(),
            dac: self.dac,
            filter: self.filter,
            sample: self.sample(),
        }
    }
}

fn high_nibble(register: u16, value: u8) -> u16 {
    (register & 0x00ff) | (u16::from(value & 15) << 8)
}

fn signed_mod(value: u8) -> i8 {
    i8::from_ne_bytes([value << 1]) >> 1
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn wavetable_hold_and_modulation_step_use_live_phase() {
        let mut audio = FdsAudio::cold();
        audio.write(0x4089, 0x80);
        audio.write(0x4040, 0xff);
        audio.write(0x4041, 0x1f);
        assert_eq!(audio.peek(0x4041).resolve(0x80), 0x9f);
        for _ in 0..32 {
            audio.write(0x4088, 3);
        }
        audio.write(0x4084, 0xa0);
        audio.write(0x4085, 0x7f);
        audio.write(0x4082, 0xff);
        audio.write(0x4083, 0x0f);
        audio.write(0x4086, 0xff);
        audio.write(0x4087, 0x0f);
        audio.write(0x4080, 0xbf);
        assert_eq!(audio.peek(0x4090).resolve(0), 63);
        for _ in 0..17 {
            audio.tick();
        }
        assert_eq!(audio.mod_counter, 3);
        assert_ne!(audio.pitch(), i32::from(audio.wave_freq));
        assert_eq!(audio.dac, 0);
        audio.write(0x4089, 0);
        audio.tick();
        assert_eq!(
            audio.peek(0x407f).resolve(0),
            audio.wave[usize::from(audio.wave_pos)]
        );
        assert_eq!(audio.dac, audio.wave[usize::from(audio.wave_pos)]);
        assert!(audio.sample() > 0);
    }
}
