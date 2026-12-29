// SPDX-License-Identifier: MPL-2.0
//! # Sample playback of a slot
//!
//! ## Overview
//!
//! [`Playback`] walks through the sample data of one slot: pitch, loop, the
//! three PCM formats and ADPCM. Its output is the 16-bit sample before the
//! filter, the envelope and the mixer. The noise source is not modelled: the
//! noise bit of the slot is not looked at.
//!
//! ## Sample data
//!
//! | Format | Sample `n` |
//! |---|---|
//! | PCM 16 | the 16-bit little-endian word `n` |
//! | PCM 8 | byte `n`, scaled to 16 bits |
//! | ADPCM | the low half of byte `n / 2` for an even `n`, the high half for an odd one |
//!
//! (official \[5] table 8-1, confidence high)
//!
//! ## ADPCM
//!
//! A code is a sign (bit 3) and a size (bits 2 to 0). The decoder keeps the
//! last value and a step width:
//!
//! - value += sign × (2 × size + 1) / 8 × width
//! - width × one of eight factors, then limited to `127..=24576`
//!
//! | Size | 0 to 3 | 4 | 5 | 6 | 7 |
//! |---|---|---|---|---|---|
//! | Factor × 256 | 230 | 307 | 409 | 512 | 614 |
//!
//! It starts from value 0 and width 127. (official \[5] §8.1.1.2, confidence
//! high. The document gives the factors as decimal fractions, which are these
//! numbers over 256.) Both divisions drop the fraction, and the value is
//! limited to 16 bits. (inferred, U-5252)
//!
//! ## Behaviour and quirks
//!
//! 1. **Pitch.** One output sample advances `2^octave × (1 + frequency /
//!    1024)` samples; the octave goes from -8 to 7. (official \[5] §8.1.1.4,
//!    confidence high)
//! 2. **Loop.** For PCM with start below end, play up to but excluding
//!    the end, then resume at the start. Interpolation uses that same
//!    neighbour. The loop flag rises when playback crosses the boundary.
//!    Sega \[5] §8.1.1.1 asks for matching endpoint values, which would
//!    hide the difference. On GD-ROM CHD SHA-1
//!    `991ba4a4b7eebdca178833e6daf380a23c67e28b`, stereo PCM buffers
//!    have 8192 samples, start 0 and end 8192. Including the end plays
//!    a word outside each buffer, causing a spike every 8192 samples.
//!    This supports the exclusive end in \[A] (inferred, medium confidence).
//!    One-shots still play through the end. ADPCM and invalid loop ranges
//!    still resume one sample after the start (provisional, U-5254).
//! 3. **ADPCM loops.** The decoder goes back to the value and width it had
//!    after the loop start. A long stream does not go back: it goes on with
//!    the state it has, because the program has put new data there. (inferred
//!    from \[5] §8.1.1.1, confidence medium, U-5254)
//! 4. **Between two samples** the output is on the straight line between
//!    them. (inferred from the SCSP, the older chip of the family, confidence
//!    medium, U-5254)
//! 5. **Alignment.** The low bit of a PCM 16 address and the low two bits of
//!    an ADPCM address must be zero (official \[5]); here they are ignored
//!    (inferred).
//! 6. **Wave RAM geometry.** Slot sample addresses carry all 23 address bits
//!    (`0000_0000..=007F_FFFF`). Under [`WaveRamGeometry::DREAMCAST`] fetches
//!    wrap at 2 MiB (`001F_FFFF`); under [`WaveRamGeometry::NAOMI`] they reach
//!    the full 8 MiB and wrap at `0080_0000`. Official \[5] §8.4.5,
//!    single-source \[7]\[8].
//!
//! ## Known unknowns
//!
//! U-5252 and U-5254.
//!
//! References are those of the crate header, plus:
//!
//! - \[A] Flycast at `6c97987589022eb883dcdc02c02ed69f1c44d247`,
//!   `core/hw/aica/sgc_if.cpp:798–805,1071–1074,1110–1136,1151–1206`
//!   (loop boundary, audited in R-04).

use top_state::pod_struct;

use crate::geometry::WaveRamGeometry;
use crate::slot::{SampleFormat, SlotRegs};

/// Bits of the position below one sample: octave -8 needs all of them.
const FRACTION_BITS: u32 = 18;
/// One sample.
const ONE: u32 = 1 << FRACTION_BITS;
/// Bits of the fraction that the interpolation uses.
const MIX_BITS: u32 = 14;

/// Smallest and first step width of the ADPCM decoder.
const WIDTH_MIN: i32 = 127;
/// Largest step width of the ADPCM decoder.
const WIDTH_MAX: i32 = 24_576;
/// Change of the step width by size, over 256.
const WIDTH_FACTOR: [i32; 8] = [230, 230, 230, 230, 307, 409, 512, 614];

/// State of the ADPCM decoder.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Adpcm {
    /// The last decoded value.
    pub value: i32,
    /// The step width for the next code.
    pub width: i32,
}

pod_struct!(Adpcm {
    1 => value: i32 => (-0x8000)..0x8000,
    2 => width: i32 => WIDTH_MIN..(WIDTH_MAX + 1),
});

impl Adpcm {
    /// The state at key on.
    pub const START: Self = Self {
        value: 0,
        width: WIDTH_MIN,
    };

    /// Decodes the low four bits of `code`.
    pub fn decode(&mut self, code: u8) -> i16 {
        let size = code & 7;
        let change = self.width * (2 * i32::from(size) + 1) / 8;
        let value = if code & 8 == 0 {
            self.value + change
        } else {
            self.value - change
        };
        let value = value.clamp(i32::from(i16::MIN), i32::from(i16::MAX));
        let width = self.width * WIDTH_FACTOR[usize::from(size)] / 256;
        *self = Self {
            value,
            width: width.clamp(WIDTH_MIN, WIDTH_MAX),
        };
        i16::try_from(value).unwrap_or_default()
    }
}

/// The place of a slot in its sample data.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Playback {
    /// The slot plays.
    active: bool,
    /// Playback has crossed the loop boundary since the last look.
    looped: bool,
    /// Number of the sample in `current`.
    position: u32,
    /// Part of a sample already played.
    fraction: u32,
    /// The sample that plays, and the one after it.
    current: i16,
    next: i16,
    /// The decoder after `next`.
    decoder: Adpcm,
    /// The decoder after the sample at the loop start.
    loop_decoder: Adpcm,
}

pod_struct!(Playback {
    1 => active: bool,
    2 => looped: bool,
    3 => position: u32 => 0..0x1_0000,
    4 => fraction: u32 => 0..(1 << 29),
    5 => current: i16,
    6 => next: i16,
    7 => decoder: Adpcm,
    8 => loop_decoder: Adpcm,
});

impl Playback {
    /// A slot that does not play.
    pub const SILENT: Self = Self {
        active: false,
        looped: false,
        position: 0,
        fraction: 0,
        current: 0,
        next: 0,
        decoder: Adpcm::START,
        loop_decoder: Adpcm::START,
    };

    /// Key on: plays from the first sample. `memory` is the sound memory,
    /// wrapping modulo `memory.len()`.
    #[must_use]
    pub fn start(regs: &SlotRegs, memory: &[u8]) -> Self {
        Self::start_inner(regs, memory, None)
    }

    /// Key on: plays from the first sample with an explicit physical
    /// [`WaveRamGeometry`].
    #[must_use]
    pub fn start_with(regs: &SlotRegs, memory: &[u8], geometry: WaveRamGeometry) -> Self {
        Self::start_inner(regs, memory, Some(geometry))
    }

    fn start_inner(regs: &SlotRegs, memory: &[u8], geometry: Option<WaveRamGeometry>) -> Self {
        let mut play = Self {
            active: true,
            ..Self::SILENT
        };
        play.current = play.fetch(regs, memory, 0, geometry);
        play.next = play.following(regs, memory, geometry);
        play
    }

    /// Whether the slot still plays.
    #[must_use]
    pub const fn active(&self) -> bool {
        self.active
    }

    /// Ends the playback, for the end of the release.
    pub const fn stop(&mut self) {
        self.active = false;
    }

    /// Number of the sample that plays, as the monitor register shows it.
    #[must_use]
    pub const fn position(&self) -> u32 {
        self.position
    }

    /// The loop-end latch without the monitor register's read side effect.
    #[must_use]
    pub const fn loop_end_seen(&self) -> bool {
        self.looped
    }

    /// Whether the loop end has been passed. Looking clears the flag.
    /// (official \[5], confidence high)
    pub const fn take_looped(&mut self) -> bool {
        let looped = self.looped;
        self.looped = false;
        looped
    }

    /// The output for one output sample; then moves on by the pitch.
    pub fn step(&mut self, regs: &SlotRegs, memory: &[u8]) -> i16 {
        self.step_bent(regs, memory, 0)
    }

    /// As [`Self::step`], wrapping wave RAM addresses with an explicit
    /// [`WaveRamGeometry`].
    pub fn step_with(&mut self, regs: &SlotRegs, memory: &[u8], geometry: WaveRamGeometry) -> i16 {
        self.step_bent_with(regs, memory, 0, geometry)
    }

    /// As [`Self::step`], with the pitch raised by `bend` parts of 1024.
    pub fn step_bent(&mut self, regs: &SlotRegs, memory: &[u8], bend: i32) -> i16 {
        self.step_bent_inner(regs, memory, bend, None)
    }

    /// As [`Self::step_bent`], wrapping wave RAM addresses with an explicit
    /// [`WaveRamGeometry`].
    pub fn step_bent_with(
        &mut self,
        regs: &SlotRegs,
        memory: &[u8],
        bend: i32,
        geometry: WaveRamGeometry,
    ) -> i16 {
        self.step_bent_inner(regs, memory, bend, Some(geometry))
    }

    fn step_bent_inner(
        &mut self,
        regs: &SlotRegs,
        memory: &[u8],
        bend: i32,
        geometry: Option<WaveRamGeometry>,
    ) -> i16 {
        if !self.active {
            return 0;
        }
        let from = i32::from(self.current);
        let mix = self.fraction >> (FRACTION_BITS - MIX_BITS);
        let mix = i32::try_from(mix).unwrap_or_default();
        let output = from + (((i32::from(self.next) - from) * mix) >> MIX_BITS);
        let scale = u64::from(1024_u32.saturating_add_signed(bend));
        let move_by = (u64::from(pitch(regs)) * scale) >> 10;
        // Below 2^28: the bend is at most an eighth.
        self.fraction += u32::try_from(move_by).unwrap_or(ONE);
        while self.fraction >= ONE && self.active {
            self.fraction -= ONE;
            self.advance(regs, memory, geometry);
        }
        // Between two 16-bit values.
        i16::try_from(output).unwrap_or_default()
    }

    /// Moves to the next sample.
    fn advance(&mut self, regs: &SlotRegs, memory: &[u8], geometry: Option<WaveRamGeometry>) {
        let (position, crossed) = after(regs, self.position);
        if crossed {
            self.looped = true;
            if !regs.looped() {
                self.active = false;
                return;
            }
        }
        self.position = position;
        self.current = self.next;
        self.next = self.following(regs, memory, geometry);
    }

    /// Reads the sample that follows `position`.
    fn following(
        &mut self,
        regs: &SlotRegs,
        memory: &[u8],
        geometry: Option<WaveRamGeometry>,
    ) -> i16 {
        let (position, crossed) = after(regs, self.position);
        if crossed {
            if !regs.looped() {
                // Nothing follows: hold the last value.
                return self.current;
            }
            if regs.format() == SampleFormat::Adpcm {
                self.decoder = self.loop_decoder;
            }
        }
        self.fetch(regs, memory, position, geometry)
    }

    /// Reads and decodes sample `at`.
    fn fetch(
        &mut self,
        regs: &SlotRegs,
        memory: &[u8],
        at: u32,
        geometry: Option<WaveRamGeometry>,
    ) -> i16 {
        let start = regs.sample_address();
        match regs.format() {
            SampleFormat::Pcm16 => {
                let address = (start & !1).wrapping_add(2 * at);
                i16::from_le_bytes([
                    byte(memory, address, geometry),
                    byte(memory, address.wrapping_add(1), geometry),
                ])
            }
            SampleFormat::Pcm8 => {
                i16::from_le_bytes([0, byte(memory, start.wrapping_add(at), geometry)])
            }
            SampleFormat::Adpcm | SampleFormat::AdpcmStream => {
                let pair = byte(memory, (start & !3).wrapping_add(at / 2), geometry);
                let code = if at % 2 == 0 { pair } else { pair >> 4 };
                let value = self.decoder.decode(code);
                if at == u32::from(regs.loop_start()) {
                    self.loop_decoder = self.decoder;
                }
                value
            }
        }
    }
}

/// Next index and whether the step crosses the boundary. Lookahead uses
/// the same index as playback but leaves the loop flag alone (quirk 2).
fn after(regs: &SlotRegs, position: u32) -> (u32, bool) {
    let start = u32::from(regs.loop_start());
    let end = u32::from(regs.loop_end());
    let pcm_loop = regs.looped()
        && start < end
        && matches!(regs.format(), SampleFormat::Pcm16 | SampleFormat::Pcm8);
    if pcm_loop && position + 1 >= end {
        (start, true)
    } else if position >= end {
        (start + 1, true)
    } else {
        (position + 1, false)
    }
}

/// How far one output sample moves (quirk 1).
fn pitch(regs: &SlotRegs) -> u32 {
    // Flipping the sign bit of the octave turns -8..=7 into 0..=15.
    let octave = u32::from(regs.octave() ^ 8);
    (1024 + u32::from(regs.frequency_number())) << octave
}

/// A byte of the sound memory, wrapped to `geometry` when given or to
/// `memory.len()` otherwise.
fn byte(memory: &[u8], address: u32, geometry: Option<WaveRamGeometry>) -> u8 {
    let at = match geometry {
        Some(geometry) => geometry.wrap(address) as usize,
        None => address as usize % memory.len().max(1),
    };
    memory.get(at).copied().unwrap_or(0)
}
