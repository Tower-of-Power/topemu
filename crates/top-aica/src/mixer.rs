// SPDX-License-Identifier: MPL-2.0
//! # Voices and mixer
//!
//! ## Overview
//!
//! A [`Voice`] is what a slot remembers while it plays: its place in the
//! sample data, its two envelopes, its low-pass filter history and its
//! oscillator. [`mix`] runs all slots for one output sample and adds them to
//! the direct stereo output and to the 16 inputs of the DSP. [`master`] turns
//! the sum into the output of the chip.
//!
//! [`add_returns`] adds what comes back from the DSP and from the disc drive.
//!
//! Not modelled yet: the noise source.
//!
//! ## Volumes
//!
//! All volumes are attenuations, added up in steps of 6/64 dB:
//!
//! | Field | Attenuation |
//! |---|---|
//! | Envelope | 6/64 dB for each step |
//! | Total level | 24/64 dB for each step, 96 dB in all |
//! | Send, DSP input and master level | 0 is silence, 1 is -42 dB, then 3 dB less for each step up to 15 |
//! | Oscillator | see [`crate::lfo`] |
//! | Pan, bits 3 to 0 | 3 dB for each step, 15 is silence |
//!
//! Bit 4 of the pan chooses the side that gets softer: 0 the left, 1 the
//! right. (official \[5] tables 8-10 to 8-12, confidence high; adding the
//! volumes up before the multiplication is inferred, U-5256)
//!
//! ## Behaviour and quirks
//!
//! 1. **Key on execute** looks at the key-on bit of every slot. A slot in
//!    release starts when its bit is set; any other goes to release when its
//!    bit is clear; the rest go on. (official \[5] for all slots at once; that
//!    a playing slot does not start again is inferred from the SCSP)
//! 2. **End.** A slot is silent when its release has ended, or when its
//!    sample data has ended without a loop. (inferred)
//! 3. **Mono** ignores the pan: both sides get every slot in full. (official
//!    \[5], confidence high)
//! 4. **DSP inputs** add up without a limit; a program has to keep the sum
//!    below full scale. They have four bits more than a sample. (official \[5]
//!    for the first half, confidence high; the width is inferred)
//! 5. The output is limited to 16 bits after the master volume. (inferred,
//!    U-5256)
//! 6. **Filter and bypasses.** Each slot's 16-bit sample is shifted left by
//!    four bits to a 20-bit signal for [`LowPass`]. Direct sends discard 19
//!    product bits and DSP sends discard 15 (`single-source` \[6]). Register
//!    `28` bit 6 bypasses total level, amplitude envelope and amplitude LFO
//!    together while leaving sends and pan active (`single-source` \[6]).
//!
//! ## Known unknowns
//!
//! U-5252 (filter arithmetic), U-5253 (register `28` bit 6 attenuation
//! bypass), U-5256 (mixer precision).
//!
//! References are those of the crate header.

use top_state::pod_struct;

use crate::envelope::{Amplitude, Filter, RELEASE};
use crate::filter::{LowPass, SAMPLE_SHIFT, is_bypassed};
use crate::geometry::WaveRamGeometry;
use crate::lfo::Lfo;
use crate::play::Playback;
use crate::slot::{SLOTS, SlotRegs};

/// 3 dB in steps of the attenuation.
const THREE_DB: u32 = 32;
/// Attenuation that leaves nothing of a 16-bit sample.
const SILENCE: u32 = 0x400;
/// Bits of a DSP input below one step of a sample.
const INPUT_FRACTION: u32 = 4;
/// Inputs of the DSP that the slots feed.
pub const DSP_INPUTS: usize = 16;

/// 2^15 / 2^(n / 64), the gain of the first 6 dB.
#[rustfmt::skip]
const GAIN: [i32; 64] = [
    32_768, 32_415, 32_066, 31_720, 31_379, 31_041, 30_706, 30_376,
    30_048, 29_725, 29_405, 29_088, 28_774, 28_464, 28_158, 27_855,
    27_554, 27_258, 26_964, 26_674, 26_386, 26_102, 25_821, 25_543,
    25_268, 24_995, 24_726, 24_460, 24_196, 23_936, 23_678, 23_423,
    23_170, 22_921, 22_674, 22_430, 22_188, 21_949, 21_713, 21_479,
    21_247, 21_019, 20_792, 20_568, 20_347, 20_127, 19_911, 19_696,
    19_484, 19_274, 19_066, 18_861, 18_658, 18_457, 18_258, 18_061,
    17_867, 17_674, 17_484, 17_296, 17_109, 16_925, 16_743, 16_562,
];

/// The gain of an attenuation, over 2^15.
#[must_use]
pub fn gain(attenuation: u32) -> i32 {
    if attenuation >= SILENCE {
        0
    } else {
        GAIN[(attenuation % 64) as usize] >> (attenuation / 64)
    }
}

/// The attenuation of a four-bit level (see the table of volumes).
fn level(field: u16) -> u32 {
    if field == 0 {
        SILENCE
    } else {
        (15 - u32::from(field & 0xF)) * THREE_DB
    }
}

/// The attenuation of the left and the right side.
fn pan(field: u16) -> [u32; 2] {
    let steps = u32::from(field & 0xF);
    let softer = if steps == 0xF {
        SILENCE
    } else {
        steps * THREE_DB
    };
    if field & 0x10 == 0 {
        [softer, 0]
    } else {
        [0, softer]
    }
}

/// What a slot remembers while it plays.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Voice {
    pub play: Playback,
    pub amplitude: Amplitude,
    pub filter: Filter,
    pub lfo: Lfo,
    pub low_pass: LowPass,
}

pod_struct!(Voice {
    1 => play: Playback,
    2 => amplitude: Amplitude,
    3 => filter: Filter,
    4 => lfo: Lfo,
    5 => low_pass: LowPass,
});

impl Voice {
    /// A slot that does not play.
    pub const SILENT: Self = Self {
        play: Playback::SILENT,
        amplitude: Amplitude::SILENT,
        filter: Filter::RESET,
        lfo: Lfo::START,
        low_pass: LowPass::RESET,
    };

    /// Applies the key-on bit (quirk 1).
    fn key(&mut self, regs: &SlotRegs, memory: &[u8], geometry: Option<WaveRamGeometry>) {
        let released = self.amplitude.stage() == RELEASE;
        if regs.key_on() && released {
            self.play = match geometry {
                Some(geometry) => Playback::start_with(regs, memory, geometry),
                None => Playback::start(regs, memory),
            };
            self.amplitude.key_on();
            self.filter.key_on(regs);
            self.low_pass = LowPass::RESET;
            self.lfo = Lfo::START;
        } else if !regs.key_on() && !released {
            self.amplitude.key_off();
            self.filter.key_off();
        }
    }

    /// The 20-bit sample of the slot and its attenuation, before the envelopes
    /// move on.
    fn step(
        &mut self,
        regs: &SlotRegs,
        memory: &[u8],
        geometry: Option<WaveRamGeometry>,
    ) -> (i32, u32) {
        let attenuation = if regs.attenuation_off() {
            0
        } else {
            u32::from(self.amplitude.level())
                + u32::from(regs.total_level()) * 4
                + self.lfo.attenuation(regs)
        };
        let bend = self.lfo.bend(regs);
        let decoded = match geometry {
            Some(geometry) => self.play.step_bent_with(regs, memory, bend, geometry),
            None => self.play.step_bent(regs, memory, bend),
        };
        let raw = i32::from(decoded) << SAMPLE_SHIFT;
        let bypassed = is_bypassed(regs);
        let sample = if bypassed {
            raw
        } else {
            self.low_pass
                .step(raw, self.filter.level(), regs.resonance())
        };
        self.lfo.step(regs);
        let at_loop_start = self.play.position() >= u32::from(regs.loop_start());
        self.amplitude.step(regs, at_loop_start);
        if !bypassed {
            self.filter.step(regs);
        }
        if self.amplitude.finished() {
            self.play.stop();
        }
        if !self.play.active() {
            *self = Self {
                play: self.play,
                ..Self::SILENT
            };
        }
        (sample, attenuation)
    }
}

/// Scales a signed 20-bit sample by a 15-bit gain and discards `shift` low bits
/// (rounding toward negative infinity).
fn scaled_shift(sample: i32, gain: i32, shift: u32) -> i32 {
    let product = (i64::from(sample) * i64::from(gain)) >> shift;
    i32::try_from(product).unwrap_or_default()
}

/// Key on execute: applies the key-on bits of all slots.
pub fn execute_keys(voices: &mut [Voice; SLOTS], slots: &[SlotRegs; SLOTS], memory: &[u8]) {
    execute_keys_inner(voices, slots, memory, None);
}

/// Key on execute with an explicit physical [`WaveRamGeometry`].
pub fn execute_keys_with(
    voices: &mut [Voice; SLOTS],
    slots: &[SlotRegs; SLOTS],
    memory: &[u8],
    geometry: WaveRamGeometry,
) {
    execute_keys_inner(voices, slots, memory, Some(geometry));
}

fn execute_keys_inner(
    voices: &mut [Voice; SLOTS],
    slots: &[SlotRegs; SLOTS],
    memory: &[u8],
    geometry: Option<WaveRamGeometry>,
) {
    for (voice, regs) in voices.iter_mut().zip(slots) {
        voice.key(regs, memory, geometry);
    }
}

/// The sums of one output sample.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct Mix {
    /// Left and right direct output, in steps of a sample.
    pub direct: [i32; 2],
    /// The inputs of the DSP, with four bits below one step of a sample.
    pub inputs: [i32; DSP_INPUTS],
}

/// Runs every slot for one output sample. `mono` is bit 15 of the master
/// register.
pub fn mix(
    voices: &mut [Voice; SLOTS],
    slots: &[SlotRegs; SLOTS],
    memory: &[u8],
    mono: bool,
) -> Mix {
    mix_inner(voices, slots, memory, mono, None)
}

/// As [`mix`], wrapping wave RAM sample fetches with an explicit
/// [`WaveRamGeometry`].
pub fn mix_with(
    voices: &mut [Voice; SLOTS],
    slots: &[SlotRegs; SLOTS],
    memory: &[u8],
    mono: bool,
    geometry: WaveRamGeometry,
) -> Mix {
    mix_inner(voices, slots, memory, mono, Some(geometry))
}

fn mix_inner(
    voices: &mut [Voice; SLOTS],
    slots: &[SlotRegs; SLOTS],
    memory: &[u8],
    mono: bool,
    geometry: Option<WaveRamGeometry>,
) -> Mix {
    let mut mix = Mix::default();
    for (voice, regs) in voices.iter_mut().zip(slots) {
        if !voice.play.active() {
            continue;
        }
        let (sample, attenuation) = voice.step(regs, memory, geometry);
        let sides = if mono { [0, 0] } else { pan(regs.pan()) };
        for (sum, side) in mix.direct.iter_mut().zip(sides) {
            let weight = gain(attenuation + level(regs.send_level()) + side);
            *sum += scaled_shift(sample, weight, 15 + SAMPLE_SHIFT);
        }
        let weight = gain(attenuation + level(regs.dsp_level()));
        mix.inputs[usize::from(regs.dsp_input())] +=
            scaled_shift(sample, weight, 15 + SAMPLE_SHIFT - INPUT_FRACTION);
    }
    mix
}

/// Sources that come back to the direct output: the 16 outputs of the DSP and
/// the two sides of the disc drive.
pub const RETURNS: usize = 18;

/// Adds the outputs of the DSP and the disc drive to the direct output. `regs`
/// are the registers `2000..=2047`: the send level in bits 11 to 8, the pan in
/// bits 4 to 0. (official \[5] §8.4.5, confidence high)
pub fn add_returns(
    direct: &mut [i32; 2],
    outputs: &[i16; 16],
    external: [i16; 2],
    regs: &[u16; RETURNS],
    mono: bool,
) {
    for (&sample, &reg) in outputs.iter().chain(&external).zip(regs) {
        let sides = if mono { [0, 0] } else { pan(reg) };
        for (sum, side) in direct.iter_mut().zip(sides) {
            *sum += (i32::from(sample) * gain(level((reg >> 8) & 0xF) + side)) >> 15;
        }
    }
}

/// The output of the chip from the sum of one side. `master` is the master
/// register.
#[must_use]
pub fn master(sum: i32, master: u16) -> i16 {
    let limit = i32::from(i16::MAX);
    // 64 slots and the returns of the DSP need more than 32 bits here.
    let product = (i64::from(sum) * i64::from(gain(level(master & 0xF)))) >> 15;
    let output = product.clamp(i64::from(-limit - 1), i64::from(limit));
    i16::try_from(output).unwrap_or_default()
}
