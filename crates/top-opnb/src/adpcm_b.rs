// SPDX-License-Identifier: MPL-2.0
//! YM2610 ADPCM-B, OPNB spec §8.3 and §8.4 (I-NG-OPNB2, #879).
//!
//! One variable-rate voice. It advances once per FM update (144 YM clocks) and
//! reads the cartridge's B bus. The contract is the Geolith column of the §8.4
//! table; the choices the spec leaves open are listed in §8.8.
use super::PcmFetch;
use top_state::pod_struct;

const ADDRESS_MASK: u32 = 0xff_ffff;
/// Minimum YM2610 ADPCM-B step size (OPNB spec §8.3).
pub const STEP_MIN: i32 = 127;
/// Maximum YM2610 ADPCM-B step size (OPNB spec §8.3).
pub const STEP_MAX: i32 = 24_576;
/// Step scale by magnitude, in 64ths (OPNB spec §8.3).
pub const STEP_SCALE: [i32; 8] = [57, 57, 57, 57, 77, 102, 128, 153];

#[inline]
fn step_in_range(accum: i16, step: i32, nibble: u8) -> (i16, i32) {
    let magnitude = usize::from(nibble & 7);
    let change = (2 * i32::from(nibble & 7) + 1) * step / 8;
    let accum = i32::from(accum) + if nibble & 8 == 0 { change } else { -change };
    (
        i16::try_from(accum.clamp(-32_768, 32_767)).unwrap_or(0),
        (step * STEP_SCALE[magnitude] / 64).clamp(STEP_MIN, STEP_MAX),
    )
}

/// Decode one ADPCM-B nibble, returning the next `(accum, step)`.
///
/// `step` is clamped to `STEP_MIN..=STEP_MAX` before decoding, only the low
/// four bits of `nibble` are used, `accum` saturates to `i16`, and the returned
/// `step` is clamped to `STEP_MIN..=STEP_MAX`.
#[must_use]
pub fn decode_nibble(accum: i16, step: i32, nibble: u8) -> (i16, i32) {
    step_in_range(accum, step.clamp(STEP_MIN, STEP_MAX), nibble)
}

/// The ADPCM-B engine of a cartridge board (§8.3). Neo Geo CD has none (§5).
#[allow(clippy::struct_excessive_bools)] // Repeat, playing, nibble half, flag and mask are independent latches.
#[derive(Clone, Copy)]
pub struct AdpcmB {
    // Registers.
    start: u16,
    end: u16,
    delta: u16,
    level: u8,
    pan: u8,
    repeat: bool,
    // Playback. `play_start` and `play_end` are the blocks latched by the
    // start write (§8.4: "start block read when $10 is written").
    active: bool,
    play_start: u16,
    play_end: u16,
    address: u32,
    low_next: bool,
    byte: u8,
    phase: u16,
    prev: i16,
    accum: i16,
    step: i32,
    output: i16,
    // `$06` D7 and its mask.
    flag: bool,
    masked: bool,
}

pod_struct!(AdpcmB {
    1 => start: u16, 2 => end: u16, 3 => delta: u16, 4 => level: u8, 5 => pan: u8,
    6 => repeat: bool, 7 => active: bool, 8 => play_start: u16, 9 => play_end: u16,
    10 => address: u32 => 0..0x100_0000, 11 => low_next: bool, 12 => byte: u8,
    13 => phase: u16, 14 => prev: i16, 15 => accum: i16, 16 => step: i32 => 127..24577,
    17 => output: i16, 18 => flag: bool, 19 => masked: bool,
});

fn set_low(word: &mut u16, data: u8) {
    *word = (*word & 0xff00) | u16::from(data);
}

fn set_high(word: &mut u16, data: u8) {
    *word = (*word & 0x00ff) | (u16::from(data) << 8);
}

impl AdpcmB {
    pub const RESET: Self = Self {
        start: 0,
        end: 0,
        delta: 0,
        level: 0,
        pan: 0,
        repeat: false,
        active: false,
        play_start: 0,
        play_end: 0,
        address: 0,
        low_next: false,
        byte: 0,
        phase: 0,
        prev: 0,
        accum: 0,
        step: STEP_MIN,
        output: 0,
        flag: false,
        masked: false,
    };

    /// Whether a sample is playing.
    #[must_use]
    pub const fn active(&self) -> bool {
        self.active
    }

    /// The last interpolated level, before the level register and pan.
    #[must_use]
    pub const fn output(&self) -> i16 {
        self.output
    }

    /// Re-initialise the decoder at the latched start block.
    fn rewind(&mut self) {
        self.address = u32::from(self.play_start) << 8;
        self.low_next = false;
        self.prev = 0;
        self.accum = 0;
        self.step = STEP_MIN;
    }

    /// The sample ended without repeat: the decoder and its output are cleared.
    fn finish(&mut self) {
        self.active = false;
        self.phase = 0;
        self.output = 0;
        self.flag = true;
        self.rewind();
    }

    fn control(&mut self, data: u8) {
        self.repeat = data & 0x10 != 0;
        if data & 1 != 0 {
            // D0 resets the channel: no flag, and the registers stay.
            self.active = false;
            self.phase = 0;
            self.output = 0;
            self.rewind();
        } else if data & 0x80 != 0 {
            self.play_start = self.start;
            self.play_end = self.end;
            self.rewind();
            self.phase = 0;
            self.flag = false;
            self.active = true;
        } else {
            // A stop holds the last interpolated level (§8.4).
            self.active = false;
        }
    }

    /// A write to the ADPCM-B register `addr` (`$10` to `$1B`). The prescale
    /// and CPU data registers do nothing in external mode (§8.3).
    pub(super) fn write(&mut self, addr: u8, data: u8) {
        match addr {
            0x10 => self.control(data),
            0x11 => self.pan = data & 0xc0,
            0x12 => set_low(&mut self.start, data),
            0x13 => set_high(&mut self.start, data),
            0x14 => set_low(&mut self.end, data),
            0x15 => set_high(&mut self.end, data),
            0x19 => set_low(&mut self.delta, data),
            0x1a => set_high(&mut self.delta, data),
            0x1b => self.level = data,
            _ => {}
        }
    }

    /// `$1C` D7: mask flag B and clear it. A clear D7 unmasks and keeps a
    /// latched flag, so an end that came while masked becomes visible (§8.3).
    pub(super) fn mask(&mut self, data: u8) {
        self.masked = data & 0x80 != 0;
        if self.masked {
            self.flag = false;
        }
    }

    /// `$06` D7.
    pub(super) fn status(&self) -> u8 {
        u8::from(self.flag && !self.masked) << 7
    }

    /// One FM update: add Delta-N to the phase and, on a carry, decode a nibble.
    pub(super) fn clock<F: PcmFetch>(&mut self, pcm: &mut F) {
        if !self.active {
            return;
        }
        let sum = u32::from(self.phase) + u32::from(self.delta);
        self.phase = u16::try_from(sum & 0xffff).unwrap_or(0);
        if sum > 0xffff && !self.nibble(pcm) {
            return;
        }
        let phase = i64::from(self.phase);
        let mixed = (i64::from(self.prev) * (65_536 - phase) + i64::from(self.accum) * phase) >> 16;
        self.output = i16::try_from(mixed).unwrap_or(0);
    }

    /// One nibble event. `false` when the sample ended without repeat.
    fn nibble<F: PcmFetch>(&mut self, pcm: &mut F) -> bool {
        let nibble = if self.low_next {
            if self.address == (u32::from(self.play_end) << 8) | 0xff {
                // The end block's last byte is spent: its low nibble is dropped.
                if self.repeat {
                    self.rewind();
                    return true;
                }
                self.finish();
                return false;
            }
            self.address = self.address.wrapping_add(1) & ADDRESS_MASK;
            self.low_next = false;
            self.byte & 15
        } else {
            self.byte = pcm.fetch_b(self.address);
            self.low_next = true;
            self.byte >> 4
        };
        self.prev = self.accum;
        (self.accum, self.step) = step_in_range(self.accum, self.step, nibble);
        true
    }

    /// Add the voice into `stereo`: the level, the mix shift, then the pan. A
    /// disabled voice leaves the sum alone and never touches the engine.
    pub(super) fn mix(&self, stereo: &mut [i32; 2], enabled: bool) {
        if !enabled {
            return;
        }
        let scaled = (i32::from(self.output) * i32::from(self.level)) >> 9;
        if self.pan & 0x80 != 0 {
            stereo[0] += scaled;
        }
        if self.pan & 0x40 != 0 {
            stereo[1] += scaled;
        }
    }

    /// Read-only inspection snapshot of the ADPCM-B voice.
    #[must_use]
    pub fn inspect(&self) -> crate::inspect::AdpcmBSnapshot {
        crate::inspect::AdpcmBSnapshot {
            active: self.active,
            repeat: self.repeat,
            pan: [self.pan & 0x80 != 0, self.pan & 0x40 != 0],
            level: self.level,
            delta_n: self.delta,
            start_addr: u32::from(self.start) << 8,
            end_addr: (u32::from(self.end) << 8) | 0xff,
            play_start_addr: u32::from(self.play_start) << 8,
            play_end_addr: (u32::from(self.play_end) << 8) | 0xff,
            current_addr: self.address,
            output: self.output,
            step: self.step,
            end_flag: self.flag,
            masked: self.masked,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn legacy_decode_nibble(accum: i16, step: i32, nibble: u8) -> (i16, i32) {
        let step = step.clamp(STEP_MIN, STEP_MAX);
        let magnitude = usize::from(nibble & 7);
        let change = (2 * i32::from(nibble & 7) + 1) * step / 8;
        let raw = i32::from(accum) + if nibble & 8 == 0 { change } else { -change };
        let next_accum = i16::try_from(raw.clamp(-32_768, 32_767)).unwrap_or(0);
        let next_step = (step * STEP_SCALE[magnitude] / 64).clamp(STEP_MIN, STEP_MAX);
        (next_accum, next_step)
    }

    #[test]
    fn decode_nibble_matches_engine_and_legacy_formula() {
        for accum in [i16::MIN, -32_767, -1000, -1, 0, 1, 1000, 32_766, i16::MAX] {
            for step in [STEP_MIN, 128, 500, 5_000, 24_575, STEP_MAX] {
                for nibble in 0_u8..16 {
                    let expected = legacy_decode_nibble(accum, step, nibble);
                    assert_eq!(decode_nibble(accum, step, nibble), expected);
                    let mut engine = AdpcmB {
                        active: true,
                        play_end: 1,
                        accum,
                        step,
                        ..AdpcmB::RESET
                    };
                    assert!(engine.nibble(&mut [nibble << 4].as_slice()));
                    assert_eq!((engine.accum, engine.step), expected);
                }
            }
        }
        for (accum, step, nibble) in [
            (0_i16, i32::MIN, 0x07),
            (0, -5, 0xff),
            (1234, STEP_MIN - 1, 0x08),
            (-1234, STEP_MAX + 1, 0x0f),
            (i16::MAX, i32::MAX, 0x07),
        ] {
            assert_eq!(
                decode_nibble(accum, step, nibble),
                legacy_decode_nibble(accum, step, nibble)
            );
        }

        let stream: [u8; 8] = [0x77, 0x77, 0xf7, 0x08, 0x5a, 0xc3, 0x00, 0x7f];
        let mut engine = AdpcmB {
            active: true,
            play_end: 1,
            ..AdpcmB::RESET
        };
        let (mut accum, mut step) = (0_i16, STEP_MIN);
        for byte in stream {
            for nibble in [byte >> 4, byte & 15] {
                let expected = legacy_decode_nibble(accum, step, nibble);
                (accum, step) = decode_nibble(accum, step, nibble);
                assert_eq!((accum, step), expected);
                assert!(engine.nibble(&mut stream.as_slice()));
                assert_eq!((engine.accum, engine.step), expected);
            }
        }
    }
}
