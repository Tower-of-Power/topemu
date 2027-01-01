// SPDX-License-Identifier: MPL-2.0
//! DL-3329 PCM channels and stereo sample hold.
//!
//! # Register / port map
//! 040E0000 + 20h per voice. Words 04/06 start low/high, 0A loop
//! enable, 0C step, 0E/12 loop low/high, 14/16 end low/high, 18/1A
//! second end, 1C/1E signed gains. Gate bits at 040E0200.
//!
//! # Behaviour and quirks
//! 1. Only a rising gate edge resets the cursor. Sample before advancing
//!    by step / 4096. Keep fractional carry and wrap loop overshoot.
//! 2. PCM swaps byte lanes on the shared data pair. Sum signed products
//!    first, then scale by 32768 / 2^23 with saturation, A left, B right.
//! 3. Crystal / 1152 drives the hold. On a grid of 9600 units per crystal
//!    period, the 48 kHz interval is exactly 8590909 units.
//!
//! # Known unknowns
//! U-5700/5701. Routing and clipping are provisional. Stop on invalid
//! loops. Preserve the second end for readback.
//!
//! # References
//! - `docs/research/cps3/README.md:70–91,481–519` (single-source),
//!   MAME ec9abd86c6c9029f67e9cf4908ef5426b78d3eab,
//!   `src/mame/capcom/cps3_a.cpp:39–50,58–134,137–185` and
//!   src/mame/capcom/cps3.cpp:2350–2379,2507–2512.
//! - `crates/top-audio/src/pcm.rs:179–256` (box projection).

use crate::{CRYSTAL_HZ, Event, GRID_HZ, flash::Storage};
use top_audio::StereoBox;
use top_state::Pod;

const UNITS: u64 = 9600;
const PERIOD: u64 = CRYSTAL_HZ as u64 / 5;
pub(super) const SCALE: u64 = (CRYSTAL_HZ as u64 * UNITS).div_ceil(GRID_HZ as u64);

/// Grid ticks for each output sample, as a reduced fraction.
const SAMPLE: [u64; 2] = [21_875, 6];
const _: () = assert!(
    SAMPLE[0] * CRYSTAL_HZ as u64 * UNITS == PERIOD * SAMPLE[1] * GRID_HZ as u64,
    "48 kHz on the grid"
);
/// Crystal periods for each PCM strobe.
const STROBE: u64 = 1152;

fn cut(tick: u64) -> u64 {
    let n = u128::from(tick) * u128::from(CRYSTAL_HZ) * u128::from(UNITS);
    u64::try_from(n.div_ceil(u128::from(GRID_HZ))).unwrap_or(u64::MAX)
}

#[derive(Clone, Copy, Pod)]
struct Voice {
    #[id(1)]
    words: [u16; 16],
    #[id(2)]
    position: u32,
    #[id(3)]
    fraction: u16,
    #[id(4)]
    stopped: bool,
}

impl Voice {
    const OFF: Self = Self {
        words: [0; 16],
        position: 0,
        fraction: 0,
        stopped: true,
    };

    fn address(&self, lo: usize, hi: usize) -> u32 {
        u32::from(self.words[lo]) | u32::from(self.words[hi]) << 16
    }

    fn sample(&mut self, flash: &Storage, sum: &mut [i32; 2]) {
        if self.stopped {
            return;
        }
        let end = self.address(10, 11);
        if self.position >= end {
            let start = self.address(7, 9);
            if self.words[5] & 1 == 0 || start >= end {
                self.stopped = true;
                return;
            }
            self.position = start + (self.position - end) % (end - start);
        }
        let pcm = i32::from(i8::from_ne_bytes([flash.data(self.position ^ 1)]));
        for (acc, gain) in sum.iter_mut().zip(&self.words[14..]) {
            *acc += pcm * i32::from(i16::from_be_bytes(gain.to_be_bytes()));
        }
        let next = u32::from(self.fraction) + u32::from(self.words[6]);
        self.fraction = u16::try_from(next & 4095).unwrap_or(0);
        self.position = self.position.saturating_add(next >> 12);
    }
}

#[derive(Clone, Copy, Pod)]
pub struct Audio {
    #[id(1)]
    voices: [Voice; 16],
    #[id(2)]
    gates: u16,
    #[id(3)]
    crystal: u64,
    #[id(4)]
    mixer: StereoBox,
}

impl Audio {
    pub(super) fn new() -> Self {
        Self {
            voices: [Voice::OFF; 16],
            gates: 0,
            crystal: 0,
            mixer: StereoBox::default(),
        }
    }

    pub(super) fn valid(&self, tick: u64, crystal: u64) -> bool {
        self.crystal == crystal
            && self.mixer.valid_at(cut(tick), PERIOD)
            && self.voices.iter().all(|v| v.fraction < 4096)
    }

    pub(super) fn read(&self, a: usize, floating: u8) -> u8 {
        let w = match a {
            0..=511 => self.voices[a >> 5].words[(a >> 1) & 15],
            512..=513 => self.gates,
            _ => return floating,
        };
        w.to_be_bytes()[a & 1]
    }

    pub(super) fn write(&mut self, a: usize, b: u8) {
        let word = match a {
            0..=511 => &mut self.voices[a >> 5].words[(a >> 1) & 15],
            512..=513 => &mut self.gates,
            _ => return,
        };
        let old = *word;
        let mut bytes = old.to_be_bytes();
        bytes[a & 1] = b;
        *word = u16::from_be_bytes(bytes);
        if a >= 512 {
            let edges = self.gates & !old;
            for (i, v) in self.voices.iter_mut().enumerate() {
                if edges & (1 << i) != 0 {
                    v.position = v.address(2, 3);
                    v.fraction = 0;
                    v.stopped = false;
                }
            }
        }
    }

    pub(super) fn clock(&mut self, at: u64, flash: &Storage, emit: &mut impl FnMut(u64, Event)) {
        self.crystal += 1;
        if self.crystal % STROBE != 0 {
            return;
        }
        self.advance(at, self.crystal * UNITS, emit);
        let mut sum = [0; 2];
        for (i, v) in self.voices.iter_mut().enumerate() {
            if self.gates & (1 << i) != 0 {
                v.sample(flash, &mut sum);
            }
        }
        emit(at, Event::Pcm(sum));
        self.mixer.hold(
            sum.map(|x| i16::try_from(x / 256).unwrap_or(if x < 0 { i16::MIN } else { i16::MAX })),
        );
    }

    fn advance(&mut self, at: u64, end: u64, emit: &mut impl FnMut(u64, Event)) {
        let deadline = self.mixer.deadline(PERIOD);
        if deadline < end {
            self.mixer.advance(deadline);
            emit(at, Event::Audio(self.mixer.close(PERIOD).1));
        }
        self.mixer.advance(end);
    }

    pub(super) fn project(&mut self, at: u64, emit: &mut impl FnMut(u64, Event)) {
        self.advance(at, cut(at + 1), emit);
    }

    /// Crystal periods up to and including the next PCM strobe.
    pub(super) fn strobe_left(&self) -> u32 {
        u32::try_from(STROBE - self.crystal % STROBE).unwrap_or(1)
    }

    /// Tick whose projection ends the open output sample.
    pub(super) fn next_output(&self) -> u64 {
        self.mixer.deadline(PERIOD) / PERIOD * SAMPLE[0] / SAMPLE[1]
    }

    /// Pass crystal periods that have no strobe.
    pub(super) fn coast(&mut self, periods: u64) {
        self.crystal += periods;
    }

    /// Integrate the held level up to a cut that precedes the next output.
    pub(super) fn settle(&mut self, tick: u64) {
        self.mixer.advance(cut(tick));
    }
}
