// SPDX-License-Identifier: MPL-2.0
//! The running sound unit: channel timers, Hyper Voice, mixer and ports
//! `0x64-0x6B` and `0x80-0x9E`.
//!
//! The unit works in windows of 128 processor clocks, one output sample each.
//! The channels count every clock. The rest has fixed places in the window,
//! `single-source (Mesen2)`:
//!
//! ```text
//! clock 117  sound DMA (the owner of the bus does it)
//! clock 123  Hyper Voice takes its next sample
//! clock 124  channels 1 to 4 read their wave, one per clock
//! clock 128  mixer
//! ```
//!
//! - A channel that is off keeps its timer and wave position, and gives zero.
//! - **Headphones**: the sum of the channels of a side, times 32, plus the
//!   Hyper Voice output of that side, clamped to 16 bits (U-4369).
//! - **Speaker**: both sides together, shifted right by port `0x91`, cut to
//!   eight bits without a clamp, times 128, times the main volume. Hyper Voice
//!   is not part of it (U-4365).
//! - The output has the offset the chip gives it: samples of the wave channels
//!   are never negative. Taking it out is the presentation's work.
//! - Of the test port `0x95`, bit 1 runs the sweep at every clock, bit 5 puts
//!   five times the channel 2 volume byte on both sides, bits 6 and 7 replace
//!   every wave sample with 2 and 4. The others are U-4379.
//!
//! ## Channel 3 sweep (ports `0x8C`, `0x8D`, `0x90`, `0x95`)
//!
//! 1. With channel 3 and sweep enabled, each period adds the signed step
//!    to the 11-bit pitch. For N in the low five bits of `0x8D`, the period
//!    is N + 1 ticks of 8192 clocks each (one clock in test mode) \[1]\[2].
//!    `consensus`.
//! 2. Every write to `0x8D`, even of the same value, restarts the counter.
//!    Rewriting zero once a line for 64 lines leaves pitch unchanged
//!    \[1]\[2]. `test-measured`. The reference only stores the period \[3].
//!    A full new period before the first step for nonzero values is
//!    `inferred` (U-4386).
//!
//! ## References
//!
//! 1. `WSdev`, "Sound Channel 3 Sweep Ticks", <https://ws.nesdev.org/w/index.php?title=Sound&oldid=751>
//! 2. Fredrik Ahlström, `WSHWTest` v0.2.3, `README.md:49-55`,
//!    `WSHWTest.asm:1753-1864,1914-1941,2014-2037`,
//!    <https://github.com/FluBBaOfWard/WSHWTest/tree/41f94fdab20d706b4ed17d3677e84862d45a6b6e>
//! 3. `ref: Mesen2@b9fa69dd:Core/WS/APU/WsApu.cpp:295-296`
//!
//! `ref: Mesen2@b9fa69dd:Core/WS/APU/WsApu.cpp:47-196`,
//! `ref: Mesen2@b9fa69dd:Core/WS/APU/WsApuCh3.h:20-52`,
//! `ref: Mesen2@b9fa69dd:Core/WS/APU/WsHyperVoice.h:17-139`.

use top_state::Pod;

use super::{
    ChannelControl, HyperVoiceControl, HyperVoiceLayout, NoiseControl, OutputControl, Registers,
    VoiceLevel, noise_output, noise_step, speaker_sample, sweep_step, voice_levels, wave_address,
    wave_period, wave_sample,
};
use crate::{
    dma::{SOUND_PHASE, SOUND_WINDOW, SoundTarget},
    model::Model,
    video::line::RAM_BYTES,
};

/// Output samples the unit holds: two for each line of the longest frame.
pub const SAMPLES: usize = 512;
/// Processor clocks between two ticks of the sweep, 375 Hz.
pub const SWEEP_CLOCKS: u16 = 0x2000;

const VOICE_PHASE: u32 = 123;

/// The sound unit.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Unit {
    regs: Registers,
    colour: bool,
    /// Headphones are plugged in: chooses the output, and port `0x91` bit 7.
    pub headphones: bool,
    /// Level of the speaker: the last value of port `0x9E` or of the sound
    /// button.
    main_volume: u8,
    timers: [u16; 4],
    steps: [u8; 4],
    sweep_clock: u16,
    sweep_timer: u8,
    /// Left and right output of the channels, up to 255 each.
    outputs: [[u16; 2]; 4],
    voice_samples: [u8; 2],
    voice_side: usize,
    voice_timer: u8,
    /// Clocks run of the current window.
    clock: u32,
    samples: [[i16; 2]; SAMPLES],
    count: usize,
}

/// A [`Unit`] in a state. The waiting samples are output, not state.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Pod)]
pub struct State {
    #[id(1)]
    regs: Registers,
    #[id(2)]
    headphones: bool,
    #[id(3)]
    main_volume: u8,
    #[id(4)]
    timers: [u16; 4],
    #[id(5)]
    steps: [u8; 4],
    #[id(6)]
    sweep_clock: u16,
    #[id(7)]
    sweep_timer: u8,
    #[id(8)]
    outputs: [[u16; 2]; 4],
    #[id(9)]
    voice_samples: [u8; 2],
    #[id(10)]
    voice_side: u8,
    #[id(11)]
    voice_timer: u8,
    #[id(12)]
    clock: u32,
}

impl State {
    /// Whether a unit can be in this state.
    #[must_use]
    pub fn valid(&self) -> bool {
        self.regs.frequency.iter().all(|&value| value < 0x800)
            && self.main_volume < 4
            && self.steps.iter().all(|&step| step < 32)
            && self.sweep_clock < SWEEP_CLOCKS
            && self.outputs.iter().flatten().all(|&output| output < 0x100)
            && self.voice_side < 2
            && self.clock < SOUND_WINDOW
    }
}

impl Unit {
    /// The unit at power-on: silent, with the main volume at its loudest.
    #[must_use]
    pub fn new(model: Model) -> Self {
        let mut unit = Self {
            regs: Registers::default(),
            colour: model.is_colour(),
            headphones: false,
            main_volume: 0,
            timers: [0; 4],
            steps: [0; 4],
            sweep_clock: 0,
            sweep_timer: 0,
            outputs: [[0; 2]; 4],
            voice_samples: [0; 2],
            voice_side: 0,
            voice_timer: 0,
            clock: 0,
            samples: [[0; 2]; SAMPLES],
            count: 0,
        };
        unit.main_volume = unit.loudest();
        unit.regs.speaker_volume = unit.main_volume;
        unit
    }

    #[must_use]
    pub const fn state(&self) -> State {
        State {
            regs: self.regs,
            headphones: self.headphones,
            main_volume: self.main_volume,
            timers: self.timers,
            steps: self.steps,
            sweep_clock: self.sweep_clock,
            sweep_timer: self.sweep_timer,
            outputs: self.outputs,
            voice_samples: self.voice_samples,
            voice_side: self.voice_side as u8,
            voice_timer: self.voice_timer,
            clock: self.clock,
        }
    }

    /// Continues from a [valid](State::valid) state of the same model, with
    /// no samples waiting.
    pub fn restore(&mut self, state: &State) {
        self.regs = state.regs;
        self.headphones = state.headphones;
        self.main_volume = state.main_volume;
        self.timers = state.timers;
        self.steps = state.steps;
        self.sweep_clock = state.sweep_clock;
        self.sweep_timer = state.sweep_timer;
        self.outputs = state.outputs;
        self.voice_samples = state.voice_samples;
        self.voice_side = state.voice_side.into();
        self.voice_timer = state.voice_timer;
        self.clock = state.clock;
    }

    const fn loudest(&self) -> u8 {
        if self.colour { 3 } else { 2 }
    }

    /// The registers as stored.
    #[must_use]
    pub const fn registers(&self) -> &Registers {
        &self.regs
    }

    /// Output samples since the last [`Self::clear_samples`], left and right,
    /// at 24 000 Hz. When [`SAMPLES`] are waiting, new ones are lost.
    #[must_use]
    pub fn samples(&self) -> &[[i16; 2]] {
        &self.samples[..self.count]
    }

    pub const fn clear_samples(&mut self) {
        self.count = 0;
    }

    /// Processor clocks of the open window that have passed. The last sample
    /// ended that long ago.
    #[must_use]
    pub const fn window_clock(&self) -> u32 {
        self.clock
    }

    /// Current main speaker volume level (0..=2 on ASWAN, 0..=3 on colour).
    #[must_use]
    pub const fn main_volume(&self) -> u8 {
        self.main_volume
    }

    /// Running wave period counters of channels 1..4.
    #[must_use]
    pub const fn channel_timers(&self) -> [u16; 4] {
        self.timers
    }

    /// Current wave table step (0..31) of channels 1..4.
    #[must_use]
    pub const fn channel_steps(&self) -> [u8; 4] {
        self.steps
    }

    /// Most recently latched `[left, right]` outputs of channels 1..4.
    #[must_use]
    pub const fn channel_outputs(&self) -> [[u16; 2]; 4] {
        self.outputs
    }

    /// Processor clocks elapsed toward the next sweep tick.
    #[must_use]
    pub const fn sweep_clock(&self) -> u16 {
        self.sweep_clock
    }

    /// Sweep ticks remaining before the next frequency step.
    #[must_use]
    pub const fn sweep_timer(&self) -> u8 {
        self.sweep_timer
    }

    /// Pending Hyper Voice `[left, right]` input sample bytes.
    #[must_use]
    pub const fn hyper_voice_samples(&self) -> [u8; 2] {
        self.voice_samples
    }

    /// Next stereo side (0 left, 1 right) for Hyper Voice input.
    #[must_use]
    pub const fn hyper_voice_side(&self) -> u8 {
        self.voice_side as u8
    }

    /// Sample clocks remaining until the next Hyper Voice output update.
    #[must_use]
    pub const fn hyper_voice_timer(&self) -> u8 {
        self.voice_timer
    }

    /// Sum of all four channel outputs for one side (`0` left, `1` right).
    #[must_use]
    pub fn side_sum(&self, side: usize) -> u16 {
        self.side(side)
    }

    /// The sound button of the console: one level down, and from silence back
    /// to the loudest. It does nothing while the headphones are in, and port
    /// `0x9E` does not show it.
    pub const fn volume_button(&mut self) {
        if self.headphones {
            return;
        }
        self.main_volume = match self.main_volume {
            0 => self.loudest(),
            level => level - 1,
        };
    }

    /// The two volume segments of the panel, bits 3..2 of port `0x1A`.
    #[must_use]
    pub const fn volume_segments(&self) -> u8 {
        match (self.colour, self.main_volume) {
            (_, 0) => 0,
            (_, 1) => 2,
            (true, 2) => 1,
            _ => 3,
        }
    }

    /// Runs up to `clocks` processor clocks. It stops early after the clock
    /// of the sound DMA: the result is the number of clocks run, and whether
    /// the DMA unit has its turn now.
    pub fn run(&mut self, clocks: u32, ram: &[u8; RAM_BYTES]) -> (u32, bool) {
        let mut left = clocks;
        while left != 0 {
            let next = if self.clock < SOUND_PHASE {
                SOUND_PHASE
            } else if self.clock < VOICE_PHASE {
                VOICE_PHASE
            } else {
                self.clock + 1
            };
            let part = left.min(next - self.clock);
            for channel in 0..4 {
                self.run_channel(channel, part);
            }
            left -= part;
            self.clock += part;
            match self.clock {
                SOUND_PHASE => return (clocks - left, true),
                VOICE_PHASE => self.voice_clock(),
                124..=127 => self.update_output(self.clock as usize - 124, ram),
                SOUND_WINDOW => {
                    self.mix();
                    self.clock = 0;
                }
                _ => {}
            }
        }
        (clocks, false)
    }

    fn run_channel(&mut self, channel: usize, clocks: u32) {
        let control = ChannelControl(self.regs.channel_control);
        if !control.enabled(channel as u8) {
            return;
        }
        if channel != 2 || !control.sweep() {
            self.run_timer(channel, clocks);
            return;
        }
        let mut left = clocks;
        while left != 0 {
            let tick = if self.regs.test & 0x02 != 0 {
                1
            } else {
                u32::from(SWEEP_CLOCKS - self.sweep_clock)
            };
            if left < tick {
                self.sweep_clock += left as u16;
                self.run_timer(channel, left);
                return;
            }
            // The clock of the tick already counts with the new frequency.
            self.run_timer(channel, tick - 1);
            self.sweep_clock = 0;
            if self.sweep_timer == 0 {
                self.sweep_timer = self.regs.sweep_time;
                let frequency = &mut self.regs.frequency[channel];
                *frequency = sweep_step(*frequency, self.regs.sweep_step);
            } else {
                self.sweep_timer -= 1;
            }
            self.run_timer(channel, 1);
            left -= tick;
        }
    }

    /// Counts a wave timer down. The clock after it reads zero loads it and
    /// moves the wave, and the noise register with it.
    fn run_timer(&mut self, channel: usize, clocks: u32) {
        let timer = u32::from(self.timers[channel]);
        if clocks <= timer {
            self.timers[channel] = (timer - clocks) as u16;
            return;
        }
        let period = u32::from(wave_period(self.regs.frequency[channel]));
        let past = clocks - timer - 1;
        let steps = 1 + past / period;
        self.timers[channel] = (period - 1 - past % period) as u16;
        self.steps[channel] = ((u32::from(self.steps[channel]) + steps) & 31) as u8;
        let noise = NoiseControl(self.regs.noise_control);
        if channel == 3 && noise.enable() {
            for _ in 0..steps {
                self.regs.noise = noise_step(self.regs.noise, noise.tap_mode());
            }
        }
    }

    fn wave(&self, channel: usize, ram: &[u8; RAM_BYTES]) -> u16 {
        if self.regs.test & 0x80 != 0 {
            return 4;
        }
        if self.regs.test & 0x40 != 0 {
            return 2;
        }
        let at = usize::from(wave_address(self.regs.wave_base, channel as u8));
        let mut wave = [0; 16];
        wave.copy_from_slice(&ram[at..at + 16]);
        u16::from(wave_sample(wave, self.steps[channel]))
    }

    fn update_output(&mut self, channel: usize, ram: &[u8; RAM_BYTES]) {
        let control = ChannelControl(self.regs.channel_control);
        let volume = u16::from(self.regs.volume[channel]);
        self.outputs[channel] = if channel == 1 && control.voice() {
            let level = |level| match level {
                VoiceLevel::Off => 0,
                VoiceLevel::Half => volume >> 1,
                VoiceLevel::Full => volume,
            };
            let (left, right) = voice_levels(self.regs.voice_volume);
            [level(left), level(right)]
        } else if control.enabled(channel as u8) {
            let sample = if channel == 3 && control.noise() {
                u16::from(noise_output(self.regs.noise))
            } else {
                self.wave(channel, ram)
            };
            [(volume >> 4) * sample, (volume & 0x0F) * sample]
        } else {
            [0; 2]
        };
    }

    fn voice_clock(&mut self) {
        let control = HyperVoiceControl(self.regs.hyper_voice_control);
        if !control.enable() {
            return;
        }
        if self.voice_timer == 0 {
            self.voice_timer = control.divisor() - 1;
            self.regs.hyper_voice_left = control.extend(self.voice_samples[0]);
            self.regs.hyper_voice_right = control.extend(self.voice_samples[1]);
        } else {
            self.voice_timer -= 1;
        }
    }

    /// Sum of the channels of a side: 0 left, 1 right.
    fn side(&self, side: usize) -> u16 {
        self.outputs.iter().map(|output| output[side]).sum()
    }

    fn mix(&mut self) {
        let control = OutputControl(self.regs.output_control);
        let mut sides = [self.side(0), self.side(1)];
        if self.regs.test & 0x20 != 0 {
            sides = [(u16::from(self.regs.volume[1]) * 5) & 0x3FF; 2];
        }
        let sample = if self.headphones {
            if control.headphones() {
                let voice = if HyperVoiceControl(self.regs.hyper_voice_control).enable() {
                    [self.regs.hyper_voice_left, self.regs.hyper_voice_right]
                } else {
                    [0; 2]
                };
                [0, 1].map(|side| ((sides[side] << 5) as i16).saturating_add(voice[side]))
            } else {
                [0; 2]
            }
        } else if control.speaker() {
            let full = i32::from(speaker_sample(sides[0] + sides[1], control)) << 7;
            let level = i32::from(self.main_volume);
            [(full * level / i32::from(self.loudest())) as i16; 2]
        } else {
            [0; 2]
        };
        if let Some(slot) = self.samples.get_mut(self.count) {
            *slot = sample;
            self.count += 1;
        }
    }

    /// A byte from the sound DMA unit.
    pub const fn dma_write(&mut self, target: SoundTarget, value: u8) {
        match target {
            SoundTarget::Channel2 => self.regs.volume[1] = value,
            SoundTarget::HyperVoice => {
                match HyperVoiceControl(self.regs.hyper_voice_control).layout() {
                    HyperVoiceLayout::Stereo => self.voice_input(value),
                    HyperVoiceLayout::Left => self.voice_samples[0] = value,
                    HyperVoiceLayout::Right => self.voice_samples[1] = value,
                    HyperVoiceLayout::Both => self.voice_samples = [value; 2],
                }
            }
        }
    }

    const fn voice_input(&mut self, value: u8) {
        self.voice_samples[self.voice_side] = value;
        self.voice_side ^= 1;
    }

    /// Reads a port the owner has checked to exist and to be readable.
    #[must_use]
    pub fn read(&self, index: u8) -> u8 {
        let regs = &self.regs;
        let pair = |value: u16| value.to_le_bytes()[usize::from(index & 1)];
        match index {
            0x6A | 0x6B => pair(regs.hyper_voice_control),
            0x80..=0x87 => pair(regs.frequency[usize::from((index - 0x80) >> 1)]),
            0x88..=0x8B => regs.volume[usize::from(index - 0x88)],
            0x8C => regs.sweep_step as u8,
            0x8D => regs.sweep_time,
            0x8E => regs.noise_control,
            0x8F => regs.wave_base,
            0x90 => regs.channel_control,
            0x91 => regs.output_control | u8::from(self.headphones) << 7,
            0x92 | 0x93 => pair(regs.noise),
            0x94 => regs.voice_volume,
            0x95 => regs.test,
            0x96 | 0x97 => pair(self.side(1)),
            0x98 | 0x99 => pair(self.side(0)),
            0x9A | 0x9B => pair(self.side(0) + self.side(1)),
            0x9E => regs.speaker_volume,
            _ => 0,
        }
    }

    /// Writes a port. Bits without a function are not kept.
    pub const fn write(&mut self, index: u8, value: u8) {
        const fn replace(word: u16, index: u8, value: u8) -> u16 {
            if index & 1 == 0 {
                (word & 0xFF00) | value as u16
            } else {
                (word & 0x00FF) | ((value as u16) << 8)
            }
        }
        let regs = &mut self.regs;
        match index {
            0x64 | 0x65 => {
                regs.hyper_voice_left = replace(regs.hyper_voice_left as u16, index, value) as i16;
            }
            0x66 | 0x67 => {
                regs.hyper_voice_right =
                    replace(regs.hyper_voice_right as u16, index, value) as i16;
            }
            // The layout counts for the sound DMA only.
            0x69 => self.voice_input(value),
            0x6A => {
                regs.hyper_voice_control = replace(regs.hyper_voice_control, index, value);
            }
            0x6B => {
                if value & 0x10 != 0 {
                    self.voice_side = 0;
                }
                regs.hyper_voice_control = replace(regs.hyper_voice_control, index, value & 0x6F);
            }
            0x80..=0x87 => {
                let frequency = &mut regs.frequency[((index - 0x80) >> 1) as usize];
                *frequency = replace(*frequency, index, value) & 0x07FF;
            }
            0x88..=0x8B => regs.volume[(index - 0x88) as usize] = value,
            0x8C => regs.sweep_step = value as i8,
            0x8D => {
                regs.sweep_time = value & 0x1F;
                self.sweep_timer = regs.sweep_time;
                self.sweep_clock = 0;
            }
            0x8E => {
                if NoiseControl(value).reset() {
                    regs.noise = 0;
                }
                regs.noise_control = value & 0x17;
            }
            0x8F => regs.wave_base = value,
            0x90 => regs.channel_control = value & 0xEF,
            0x91 => regs.output_control = value & 0x0F,
            0x94 => regs.voice_volume = value & 0x0F,
            0x95 => regs.test = value,
            0x9E => {
                regs.speaker_volume = value & 0x03;
                self.main_volume = value & 0x03;
            }
            _ => {}
        }
    }
}
