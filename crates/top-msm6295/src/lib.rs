// SPDX-License-Identifier: MPL-2.0
//! # OKI MSM6295GS-K / MSM6295GS-2K four-channel ADPCM synthesizer
//!
//! ## Used in
//!
//! Intended for Capcom CPS-1 and CPS Changer boards with OKI sound.
//!
//! ## Overview
//!
//! Four independent decoders share a 256 KiB external ROM and one 12-bit
//! DAC. The 44-pin package has A0–A17 and a busy read strobe. The smaller
//! VRS package lacks A17 and RD. Official \[1] pp. 59–60, 65, \[2] pp. 1–5.
//! Pin 7 (SS) selects 33 groups of four oscillator clocks when high (÷132)
//! or five when low (÷165). At 1 MHz these give about 7576 and 6061 Hz.
//! Official \[1] p. 73 and \[2] p. 5 (8 and 6.4 kHz at 1.056 MHz).
//!
//! ## Register / port map
//!
//! One CPU port, with channels numbered 0–3 here and 1–4 in \[1] pp. 66–68, 72.
//! The lowest bit of each channel field corresponds to channel 0.
//!
//! ```text
//!                  I7 I6 I5 I4 I3 I2 I1 I0
//! RD busy           -  -  -  - B3 B2 B1 B0
//! WR start first    1 P6 P5 P4 P3 P2 P1 P0
//! WR start second  C3 C2 C1 C0 V3 V2 V1 V0
//! WR stop           0 C3 C2 C1 C0  -  -  -
//! ```
//!
//! ## Behaviour and quirks
//!
//! 1. **Busy.** I0–I3 read high during playback. I4–I7 are inputs only
//!    (official \[1] pp. 65, 72, \[2] p. 5). Reading those bits as ones
//!    assumes bus pull-ups. A board can replace the upper nibble.
//! 2. **Commands.** The next write after a start is always its second byte,
//!    even with I7 high. P is 1–127. Only one C bit may be set for a start.
//!    A stop accepts any subset. Official \[1] pp. 66–68, 70, 72–73.
//!    No priority is specified for illegal combinations. Ignore starts for
//!    phrase zero, an empty or multiple selection, or a busy voice (U-6295).
//! 3. **Addressing.** The full directory occupies 0x00000..=0x003ff.
//!    At P × 8, bytes 0–2 and 3–5 are big-endian first and last byte
//!    addresses, masked to 18 bits. Bytes 6–7 are unused. Play the high
//!    nibble first and finish with the low nibble of the last byte, even
//!    at 0x3ffff. Official \[1] pp. 66, 68–69. Ignore reversed bounds.
//!    [`Rom`] resolves each directory byte and each nibble fetch against
//!    the board's current mapping. The board saves its own bank (U-6295).
//! 4. **Decoder.** Start at predictor and index zero. For step S, add S/8
//!    and the terms S, S/2, S/4 selected respectively by bits 2, 1, 0,
//!    truncating each separately. Bit 3 subtracts the difference instead.
//!    Clamp to −2048..=2047. Move the step index by
//!    `[-1, -1, -1, -1, 2, 4, 6, 8]` according to magnitude, clamping
//!    to 0–48. The 49 steps are floor(16 × 1.1^index), tabulated below.
//!    Official for Dialogic \[3] pp. 5–7, single-source for this chip
//!    and the saturation limits \[4]. Nibble format confirmed by \[1] p. 69.
//! 5. **Level and mix.** V = 0–8 selects roughly 3 dB steps. The actual
//!    nominal losses are 0, 3.2, 6, 9.2, 12, 14.5, 18, 20.5 and 24 dB
//!    (official \[1] p. 67). Round 32 × 10^(−loss/20) to get integer
//!    gains. Divide each scaled sample by 32 toward zero, then saturate
//!    the sum once to the signed 12-bit DAC range. Reserved codes 9–15
//!    keep time at zero gain. These are modelling choices (U-6295).
//! 6. **Timing scope.** Commands are completed transactions. Busy changes
//!    immediately on start or stop and the next sample reflects the change.
//!    This sample-level interface omits the internal busy and start delays
//!    in \[1] pp. 70–73 and analog filtering. Changing SS starts a fresh
//!    divider period without changing the decoders (U-6295).
//!
//! ## Known unknowns
//!
//! - U-6295 covers undocumented commands, gain rounding, bank fetch timing
//!   and SS changes within a period.
//!
//! ## References
//!
//! - \[1] OKI Semiconductor, *MSM6295 4-Channel Mixing ADPCM Voice Synthesis
//!   LSI*, pp. 59–74. <https://www.datasheetarchive.com/datasheet/MSM6295/OKI-Semiconductor?term=msm6295&version=1>
//! - \[2] OKI Semiconductor, *MSM6295 4-Channel Mixing ADPCM Voice Synthesis
//!   IC*. <https://www.datasheetarchive.com/datasheet/MSM6295GS-2K/OKI-Semiconductor?term=msm6295&version=1>
//! - \[3] Dialogic Corporation, *Dialogic ADPCM Algorithm* (1988), figure 2,
//!   tables 1–2 and initial conditions. <https://multimedia.cx/mirror/dialogic-adpcm.pdf>
//! - \[4] `MultimediaWiki`, *Dialogic IMA ADPCM*, revision 16086, decoder
//!   limits and hardware implementations. <https://wiki.multimedia.cx/index.php?title=Dialogic_IMA_ADPCM&oldid=16086>

#![no_std]
#![forbid(unsafe_code)]
#![deny(clippy::float_arithmetic)]

use top_state::{MemBlock, StateError, Stateful, pod_struct};

#[cfg(test)]
mod tests;

/// External sample ROM. The board maps each 18-bit byte address to storage.
pub trait Rom {
    fn read(&mut self, address: u32) -> u8;
}

impl<F: FnMut(u32) -> u8> Rom for F {
    fn read(&mut self, address: u32) -> u8 {
        self(address)
    }
}

/// Oscillator clocks per output sample for the given level of pin 7.
#[must_use]
pub const fn divider(ss_high: bool) -> u8 {
    if ss_high { 132 } else { 165 }
}

const STEPS: [i16; 49] = [
    16, 17, 19, 21, 23, 25, 28, 31, 34, 37, 41, 45, 50, 55, 60, 66, 73, 80, 88, 97, 107, 118, 130,
    143, 157, 173, 190, 209, 230, 253, 279, 307, 337, 371, 408, 449, 494, 544, 598, 658, 724, 796,
    876, 963, 1060, 1166, 1282, 1411, 1552,
];
const ADJUST: [i8; 8] = [-1, -1, -1, -1, 2, 4, 6, 8];
const GAIN: [i32; 16] = [32, 22, 16, 11, 8, 6, 4, 3, 2, 0, 0, 0, 0, 0, 0, 0];

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
struct Voice {
    // Half-open nibble interval. Idle voices have both bounds zero.
    cursor: u32,
    limit: u32,
    predictor: i16,
    index: u8,
    level: u8,
}

pod_struct!(Voice {
    1 => cursor: u32 => 0..0x8_0000,
    2 => limit: u32 => 0..0x8_0001,
    3 => predictor: i16 => (-2048)..2048,
    4 => index: u8 => 0..49,
    5 => level: u8 => 0..16,
});

impl Voice {
    const IDLE: Self = Self {
        cursor: 0,
        limit: 0,
        predictor: 0,
        index: 0,
        level: 0,
    };

    fn valid(&self) -> bool {
        *self == Self::IDLE
            || (self.cursor < self.limit
                && self.limit <= 0x8_0000
                && self.limit & 1 == 0
                && (-2048..=2047).contains(&self.predictor)
                && self.index < 49
                && self.level < 16)
    }

    fn start(&mut self, phrase: u8, level: u8, rom: &mut impl Rom) {
        if self.limit != 0 || phrase == 0 {
            return;
        }
        let base = u32::from(phrase) * 8;
        let mut address = |offset: u32| {
            let at = base + offset;
            u32::from_be_bytes([0, rom.read(at) & 3, rom.read(at + 1), rom.read(at + 2)])
        };
        let first = address(0);
        let last = address(3);
        if first <= last {
            self.cursor = first * 2;
            self.limit = (last + 1) * 2;
            self.level = level;
        }
    }

    fn decode(&mut self, code: u8) {
        let step = STEPS[usize::from(self.index)];
        let magnitude = code & 7;
        let mut delta = step / 8;
        for shift in 0..3 {
            if magnitude & (4 >> shift) != 0 {
                delta += step >> shift;
            }
        }
        let signed = if code & 8 == 0 { delta } else { -delta };
        self.predictor = (self.predictor + signed).clamp(-2048, 2047);
        self.index = self
            .index
            .saturating_add_signed(ADJUST[usize::from(magnitude)])
            .min(48);
    }

    fn sample(&mut self, rom: &mut impl Rom) -> i16 {
        if self.limit == 0 {
            return 0;
        }
        let byte = rom.read(self.cursor / 2);
        self.decode(if self.cursor & 1 == 0 {
            byte >> 4
        } else {
            byte & 15
        });
        let scaled = i32::from(self.predictor) * GAIN[usize::from(self.level)] / 32;
        self.cursor += 1;
        if self.cursor == self.limit {
            *self = Self::IDLE;
        }
        // Gain never exceeds unity.
        i16::try_from(scaled).expect("attenuation preserves the signed 12-bit range")
    }
}

/// All mutable chip state. ROM mapping belongs to the board.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct State {
    voices: [Voice; 4],
    pending: Option<u8>,
    ss_high: bool,
    phase: u8,
}

pod_struct!(State {
    1 => voices: [Voice; 4],
    2 => pending: Option<u8>,
    3 => ss_high: bool,
    4 => phase: u8 => 0..165,
});

impl State {
    /// Idle at the beginning of a sample period.
    #[must_use]
    pub const fn reset(ss_high: bool) -> Self {
        Self {
            voices: [Voice::IDLE; 4],
            pending: None,
            ss_high,
            phase: 0,
        }
    }

    /// Check bounds and cross-field invariants when embedded by a board.
    #[must_use]
    pub fn valid(&self) -> bool {
        self.phase < divider(self.ss_high)
            && self.pending.is_none_or(|phrase| phrase < 128)
            && self.voices.iter().all(Voice::valid)
    }
}

/// Four voices, command port and SS clock divider.
pub struct Msm6295 {
    state: State,
}

impl Msm6295 {
    /// Power on with the given SS level.
    #[must_use]
    pub const fn new(ss_high: bool) -> Self {
        Self {
            state: State::reset(ss_high),
        }
    }

    /// Clear playback, the command latch and divider phase, retaining SS.
    pub fn reset(&mut self) {
        self.state = State::reset(self.state.ss_high);
    }

    /// Set pin 7. A transition starts a new sample period.
    pub fn set_ss(&mut self, high: bool) {
        if self.state.ss_high != high {
            self.state.ss_high = high;
            self.state.phase = 0;
        }
    }

    /// Oscillator clocks left before the next sample.
    #[must_use]
    pub const fn clocks_until_sample(&self) -> u8 {
        divider(self.state.ss_high) - self.state.phase
    }

    /// Active-high busy flags with pull-ups on the four input-only lines.
    #[must_use]
    pub fn status(&self) -> u8 {
        let mut status = 0xf0;
        for (channel, voice) in self.state.voices.iter().enumerate() {
            if voice.limit != 0 {
                status |= 1 << channel;
            }
        }
        status
    }

    /// Latch one byte. A complete start reads the directory through the board.
    pub fn write(&mut self, data: u8, rom: &mut impl Rom) {
        if let Some(phrase) = self.state.pending.take() {
            let mask = data >> 4;
            if mask.is_power_of_two() {
                let channel = mask.trailing_zeros() as usize;
                self.state.voices[channel].start(phrase, data & 15, rom);
            }
        } else if data & 0x80 != 0 {
            self.state.pending = Some(data & 0x7f);
        } else {
            for (channel, voice) in self.state.voices.iter_mut().enumerate() {
                if data & (8 << channel) != 0 {
                    *voice = Voice::IDLE;
                }
            }
        }
    }

    /// Advance one oscillator clock. Returns a sample only on a divider edge.
    pub fn clock(&mut self, rom: &mut impl Rom) -> Option<i16> {
        self.state.phase += 1;
        if self.state.phase == divider(self.state.ss_high) {
            Some(self.next_sample(rom))
        } else {
            None
        }
    }

    /// Advance directly to the next divider edge and return signed 12-bit PCM.
    pub fn next_sample(&mut self, rom: &mut impl Rom) -> i16 {
        self.state.phase = 0;
        // Four signed 12-bit samples fit in i16 before the final clamp.
        self.state
            .voices
            .iter_mut()
            .map(|voice| voice.sample(rom))
            .sum::<i16>()
            .clamp(-2048, 2047)
    }
}

impl Stateful for Msm6295 {
    type Scalars = State;
    type Config = ();
    const CHUNK: [u8; 4] = *b"M629";
    const VERSION: u16 = 1;

    fn config(&self) -> &Self::Config {
        &()
    }

    fn save_scalars(&self, out: &mut State) {
        *out = self.state;
    }

    fn load_scalars(&mut self, source: &State) {
        self.state = *source;
    }

    fn validate(state: &State, (): &()) -> Result<(), StateError> {
        if state.valid() {
            Ok(())
        } else {
            Err(StateError::InvalidScalar)
        }
    }

    fn blocks<F: FnMut(&MemBlock)>(&self, _: F) {}
    fn blocks_mut<F: FnMut(&mut MemBlock)>(&mut self, _: F) {}
}
