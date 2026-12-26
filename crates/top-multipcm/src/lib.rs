// SPDX-License-Identifier: MPL-2.0
//! # Yamaha YMW-258-F `MultiPCM` (Sega 315-5560)
//!
//! ## Used in
//!
//! Sega Multi 32 (one) and Model 1 (two on the combined sound boards).
//!
//! ## Overview
//!
//! A chip mixes 28 linear PCM voices into one stereo frame every 224 input
//! clocks. Both boards supply 10 MHz. Each instance has its own byte bus,
//! with every address resolved by the board at fetch time. Single-source
//! \[1]\[2]\[3]. The interface models completed writes and frame boundaries.
//!
//! ## Register / port map
//!
//! Single-source \[3]. Reads return zero. Write port 1 selects a slot,
//! port 2 selects a register, port 0 writes the selected byte.
//!
//! ```text
//! reg   bits 7..0
//! 00    PPPPssss  pan, external effect send (latched only)
//! 01    iiiiiiii  instrument low byte, load descriptor
//! 02    FFFFFF-i  FNS low six bits, instrument bit 8
//! 03    OOOOFFFF  octave, FNS high four bits
//! 04    K-------  start / release
//! 05    LLLLLLLI  total attenuation, immediate (otherwise ramp)
//! 06    --fffvvv  LFO frequency, vibrato depth
//! 07    AAAADDDD  attack, first decay
//! 08    SSSSdddd  sustain attenuation, second decay
//! 09    CCCCrrrr  rate correction, release
//! 0A    -----ttt  tremolo depth
//! ```
//!
//! ## Behaviour and quirks
//!
//! 1. **Selection.** Four groups of eight slot codes each address seven
//!    consecutive voices. Ignore data through holes 07/0F/17/1F, unknown
//!    ports and registers above 0A. Use the extended map \[3] throughout,
//!    pending measurement. The older account \[5] aliases 07 and higher
//!    to tremolo. Single-source, U-5792.
//! 2. **Directory.** At 12 times the instrument number, read a big-endian
//!    24-bit field (ignore bit 23, packed flag 22, start address 21..0),
//!    then two big-endian words, loop start and 65536 minus sample count.
//!    The last five bytes initialise 06..0A. An active voice restarts on
//!    load. Key-on resets position, interpolation history, envelope and
//!    ramp to its target. Release F stops immediately. Single-source \[3]\[4].
//!    Model choice for missing descriptors or loops outside the sample:
//!    keep the voice silent (U-5741).
//! 3. **Playback.** Signed bytes or pairs of signed 12-bit samples. In
//!    a triple the outer bytes carry the high bits and the middle byte
//!    supplies the low nibble first, high nibble second. Interpolate from
//!    the last sample fetched before an integer crossing to the current
//!    sample. Advance by (1 + FNS/1024) × 2^signed4(O−1), before vibrato.
//!    Keep fractional and whole overshoot modulo the loop span. Model with
//!    18 fractional bits so even the lowest unmodulated pitch is exact.
//!    Single-source \[2]\[4], multiple wraps provisional (U-5741).
//! 4. **Envelope.** Single-source \[4]. Use 96 dB per 1024 steps, starting
//!    672 steps down. Attack closes the gap exponentially, then linear
//!    attenuation advances to 64 × S and continues at the second decay
//!    rate. Release runs to silence. Rates 0/F select hold/maximum.
//!    Otherwise add twice the sum of signed octave and correction plus
//!    FNS bit 9 to four times the rate, clamped to 0..63. Correction F
//!    disables this addition. Provisional fit to the timing observations
//!    in \[4]: about 274432 frames at index 4, doubling speed every four
//!    codes with linear intermediate speeds and a 20-frame floor. Decay
//!    and release take about 14.33 times the nominal attack interval.
//! 5. **Modulation and mix.** Single-source \[4]. Separate triangle
//!    phases run while their depths are enabled. Interpret frequency as
//!    multiples of 44100/262144 Hz, vibrato as a bipolar pitch ratio
//!    and tremolo as additional attenuation (up to 24 dB). Total level
//!    steps are 0.375 dB. Model a 128-step sweep in 3449 frames toward
//!    louder and twice that toward quieter. Pan 0 centres, 1..7 attenuate
//!    left and F..9 right by 3 dB per step with the last step silent.
//!    Pan 8 mutes both. Allow two bits of headroom per voice and saturate
//!    once after summing. The curves and rounding are provisional.
//!
//! ## Known unknowns
//!
//! - U-5792 covers extensions, flags, envelope and modulation rates, key
//!   edges and the register 07 conflict.
//! - U-5741 covers invalid slots, address sampling and interpolation timing.
//!
//! ## References
//!
//! - \[1] TopEmu, Model 1 sound, `docs/research/model1/README.md:590-642`
//!   at `5d041a182d526f2fabdcc9899374c330a3fc3519`.
//! - \[2] TopEmu, Multi 32 sound, `docs/research/system32/README.md:537-574`
//!   at the same revision.
//! - \[3] Miguel Angel Horna, MAME, `src/devices/sound/multipcm.cpp:9-36,48-215`.
//!   <https://github.com/mamedev/mame/blob/163c0f30944484b8689670514e2d4e06ffbf1f40/src/devices/sound/multipcm.cpp>
//! - \[4] Miguel Angel Horna, MAME, `src/devices/sound/gew.cpp:14-176,185-318,348-434,555-645`.
//!   <https://github.com/mamedev/mame/blob/163c0f30944484b8689670514e2d4e06ffbf1f40/src/devices/sound/gew.cpp>
//! - \[5] Miguel Angel Horna, MAME, `src/devices/sound/multipcm.cpp:139-171`.
//!   <https://github.com/mamedev/mame/blob/ec9abd86c6c9029f67e9cf4908ef5426b78d3eab/src/devices/sound/multipcm.cpp>

#![no_std]
#![forbid(unsafe_code)]
#![deny(clippy::float_arithmetic)]

use top_state::{MemBlock, StateError, Stateful, pod_struct};

mod dynamics;
pub use dynamics::Stage;
#[cfg(test)]
mod tests;

/// External sample storage, including the instrument directory.
pub trait SampleBus {
    /// Resolve a 22-bit byte address using the current mapping.
    fn read_sample(&mut self, addr: u32) -> u8;
}

impl<F: FnMut(u32) -> u8> SampleBus for F {
    fn read_sample(&mut self, addr: u32) -> u8 {
        self(addr)
    }
}

/// Input clocks per native stereo frame.
pub const DIVIDER: u8 = 224;
pub const VOICES: usize = 28;
const UNIT: u64 = 1 << 18;
const ADDRESS_MASK: u32 = 0x3f_ffff;

/// Non-consuming view of a voice. Position is in source samples (Q18).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Voice {
    pub registers: [u8; 11],
    /// Original descriptor. Later register writes leave it intact.
    pub descriptor: [u8; 12],
    pub position: u64,
    pub previous: i16,
    pub stage: Stage,
    /// Attenuation in 96/1024 dB steps (Q16).
    pub envelope: u32,
    /// Attenuation in 0.375 dB steps, in units of 1/6898 of a step.
    pub level: u32,
    /// Vibrato and tremolo phases, one turn per 2^32.
    pub phases: [u32; 2],
    pub loaded: bool,
}

pod_struct!(Voice {
    1 => registers: [u8; 11],
    2 => descriptor: [u8; 12],
    3 => position: u64,
    4 => previous: i16,
    5 => stage: Stage,
    6 => envelope: u32,
    7 => level: u32,
    8 => phases: [u32; 2],
    9 => loaded: bool,
});

impl Voice {
    const IDLE: Self = Self {
        registers: [0; 11],
        descriptor: [0; 12],
        position: 0,
        previous: 0,
        stage: Stage::Off,
        envelope: 0,
        level: 0,
        phases: [0; 2],
        loaded: false,
    };

    #[must_use]
    pub fn length(&self) -> u32 {
        65536 - u32::from(u16::from_be_bytes([self.descriptor[5], self.descriptor[6]]))
    }

    #[must_use]
    pub fn loop_start(&self) -> u16 {
        u16::from_be_bytes([self.descriptor[3], self.descriptor[4]])
    }

    #[must_use]
    pub fn start_address(&self) -> u32 {
        let [a, b, c, ..] = self.descriptor;
        u32::from_be_bytes([0, a, b, c]) & ADDRESS_MASK
    }

    fn playable(&self) -> bool {
        self.loaded && u32::from(self.loop_start()) < self.length()
    }

    fn valid(&self) -> bool {
        self.position < u64::from(self.length()) * UNIT
            && self.level <= 127 * dynamics::LEVEL_UNIT
            && self.envelope <= dynamics::SILENCE
            && (self.stage == Stage::Off || self.playable())
            && (self.loaded || self.descriptor == [0; 12])
    }

    fn restart(&mut self) {
        self.position = 0;
        self.previous = 0;
        self.level = self.target();
        self.envelope = 672 << 16;
        self.stage = if self.playable() {
            Stage::Attack
        } else {
            Stage::Off
        };
    }

    fn write(&mut self, register: u8, data: u8, bus: &mut impl SampleBus) {
        let Some(byte) = self.registers.get_mut(usize::from(register)) else {
            return;
        };
        *byte = data;
        match register {
            1 => {
                let index = u16::from_be_bytes([self.registers[2] & 1, data]);
                let base = u32::from(index) * 12;
                for (offset, byte) in (0..12).zip(&mut self.descriptor) {
                    *byte = bus.read_sample(base + offset);
                }
                self.loaded = true;
                self.registers[6..].copy_from_slice(&self.descriptor[7..]);
                self.position = 0;
                if self.stage != Stage::Off {
                    self.restart();
                }
            }
            4 if data & 0x80 != 0 => self.restart(),
            4 if self.stage != Stage::Off => {
                self.stage = if self.registers[9] & 15 == 15 {
                    Stage::Off
                } else {
                    Stage::Release
                };
            }
            5 if data & 1 != 0 => self.level = self.target(),
            _ => {}
        }
    }

    fn fetch(&self, bus: &mut impl SampleBus) -> i16 {
        let index = u32::try_from(self.position / UNIT).expect("sample index fits in 16 bits");
        let mut read = |offset| bus.read_sample((self.start_address() + offset) & ADDRESS_MASK);
        let bytes = if self.descriptor[0] & 0x40 == 0 {
            [read(index), 0]
        } else {
            let pair = index / 2 * 3;
            if index & 1 == 0 {
                [read(pair), read(pair + 1) << 4]
            } else {
                [read(pair + 2), read(pair + 1) & 0xf0]
            }
        };
        i16::from_be_bytes(bytes)
    }

    fn advance(&mut self, step: u64, sample: i16) {
        let next = self.position + step;
        if next / UNIT != self.position / UNIT {
            self.previous = sample;
        }
        let end = u64::from(self.length()) * UNIT;
        self.position = if next < end {
            next
        } else {
            let start = u64::from(self.loop_start()) * UNIT;
            start + (next - end) % (end - start)
        };
    }

    fn mix(&mut self, bus: &mut impl SampleBus, hz: u32) -> [i32; 2] {
        let current = self.fetch(bus);
        let fraction = i64::try_from(self.position % UNIT).expect("18-bit fraction");
        let previous = i64::from(self.previous);
        let interpolated = previous + (((i64::from(current) - previous) * fraction) >> 18);
        let (step, tremolo) = self.modulate(hz);
        self.advance(step, current);
        self.update_envelope();
        let stereo = self.pan(interpolated, tremolo);
        self.ramp();
        stereo
    }
}

/// Chip scalars, including the input clock and partially elapsed frame.
/// The board owns the sample bus and saves its own page selectors.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct State {
    voices: [Voice; VOICES],
    hz: u32,
    elapsed: u8,
    slot: u8,
    register: u8,
}

pod_struct!(State {
    1 => voices: [Voice; 28],
    2 => hz: u32,
    3 => elapsed: u8 => 0..224,
    4 => slot: u8 => 0..32,
    5 => register: u8,
});

impl State {
    /// # Panics
    /// The input clock must be nonzero.
    #[must_use]
    pub const fn reset(hz: u32) -> Self {
        assert!(hz != 0);
        Self {
            voices: [Voice::IDLE; VOICES],
            hz,
            elapsed: 0,
            slot: 0,
            register: 0,
        }
    }

    #[must_use]
    pub fn valid(&self) -> bool {
        self.hz != 0
            && self.elapsed < DIVIDER
            && self.slot < 32
            && self.voices.iter().all(Voice::valid)
    }
}

/// One independent YMW-258-F.
pub struct MultiPcm {
    state: State,
}

impl MultiPcm {
    /// # Panics
    /// The input clock must be nonzero.
    #[must_use]
    pub const fn new(clock_hz: u32) -> Self {
        Self {
            state: State::reset(clock_hz),
        }
    }

    pub fn reset(&mut self) {
        self.state = State::reset(self.state.hz);
    }

    /// Exact output rate is this frequency divided by [`DIVIDER`].
    #[must_use]
    pub fn clock_hz(&self) -> u32 {
        self.state.hz
    }

    #[must_use]
    pub fn clocks_until_frame(&self) -> u8 {
        DIVIDER - self.state.elapsed
    }

    /// Inspect by contiguous voice number (0..28), without touching the bus.
    #[must_use]
    pub fn voice(&self, index: usize) -> Option<&Voice> {
        self.state.voices.get(index)
    }

    #[must_use]
    pub fn read(&self) -> u8 {
        0
    }

    /// Complete a strobe at the current clock. Advance elapsed clocks first.
    /// A write after a frame edge affects the following frame.
    pub fn write(&mut self, port: u8, data: u8, bus: &mut impl SampleBus) {
        match port {
            1 => self.state.slot = data & 31,
            2 => self.state.register = data,
            0 if self.state.slot & 7 != 7 => {
                let index = self.state.slot - self.state.slot / 8;
                self.state.voices[usize::from(index)].write(self.state.register, data, bus);
            }
            _ => {}
        }
    }

    /// One input clock. Frames are signed 16-bit `[left, right]`.
    pub fn clock(&mut self, bus: &mut impl SampleBus) -> Option<[i16; 2]> {
        self.state.elapsed += 1;
        (self.state.elapsed == DIVIDER).then(|| self.next_frame(bus))
    }

    /// Consume the remaining clocks through the next frame edge.
    pub fn next_frame(&mut self, bus: &mut impl SampleBus) -> [i16; 2] {
        self.state.elapsed = 0;
        let mut sum = [0_i32; 2];
        for voice in &mut self.state.voices {
            if voice.stage != Stage::Off {
                let [left, right] = voice.mix(bus, self.state.hz);
                sum[0] += left;
                sum[1] += right;
            }
        }
        sum.map(|v| i16::try_from(v).unwrap_or(if v < 0 { i16::MIN } else { i16::MAX }))
    }
}

impl Stateful for MultiPcm {
    type Scalars = State;
    type Config = u32;
    const CHUNK: [u8; 4] = *b"MPCM";
    const VERSION: u16 = 1;

    fn config(&self) -> &u32 {
        &self.state.hz
    }
    fn save_scalars(&self, out: &mut State) {
        *out = self.state;
    }
    fn load_scalars(&mut self, source: &State) {
        self.state = *source;
    }

    fn validate(state: &State, hz: &u32) -> Result<(), StateError> {
        if state.valid() && state.hz == *hz {
            Ok(())
        } else {
            Err(StateError::InvalidScalar)
        }
    }

    fn blocks<F: FnMut(&MemBlock)>(&self, _: F) {}
    fn blocks_mut<F: FnMut(&mut MemBlock)>(&mut self, _: F) {}
}
