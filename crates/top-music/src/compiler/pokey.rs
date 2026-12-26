// SPDX-License-Identifier: MPL-2.0
//! Note-to-register mapping for the Atari POKEY.
//!
//! The chip's register model is the one in `top-pokey` (*Register / port
//! map*, quirks 2, 3 and 6), and the periods come from its decoder
//! [`top_sound_rig::pokey::channel`], so this module restates no hardware.
//!
//! # What a channel can play
//!
//! AUDCTL decides the clock and the width of each of the four dividers:
//!
//! | AUDCTL | Effect on pitch |
//! |---|---|
//! | bit 0 | every slow divider counts the ÷114 tap (about 15.7 kHz) instead of the ÷28 tap (about 63.9 kHz) |
//! | bit 6, bit 5 | channel 1, channel 3 counts the input clock (about 1.79 MHz) |
//! | bit 4, bit 3 | channels 1+2, 3+4 join into one 16-bit divider. The pair sounds on the high channel (2 or 4) and the low channel has no period of its own |
//! | bit 2, bit 1 | channel 1, channel 2 is sampled by the divider of channel 3, channel 4 (the high-pass), which does not change the divider of either |
//! | bit 7 | the long polynomial is 9 bits instead of 17: a noise colour, not a pitch |
//!
//! With N the divider value, the pulses of a channel are
//!
//! ```text
//! (N + 1) × 28 or (N + 1) × 114   input clocks apart on a slow clock
//! N + 4                           on the input clock, 8 bits
//! N + 7                           on the input clock, 16 bits
//! ```
//!
//! A pure tone (AUDC bits 7 and 5 set) toggles once per pulse, so its
//! frequency is `input_hz / (2 × period)`. The 8-bit slow dividers are
//! coarse: at 64 kHz the notes above the fourth octave are tens of cents
//! off, and [`tuning`] reports the error so the editor can show it. The
//! input-clock and 16-bit selections are close to equal temperament over the
//! whole range.
//!
//! The gated tone and the polynomial distortions (AUDC bits 7–5 other than
//! `101` and `111`) have no nominal pitch here: the divider is the one of the
//! pure tone at the same note, and what the ear hears depends on how the
//! period divides the polynomial lengths. That table is an open unknown.
//!
//! # Input clock
//!
//! `input_hz` is the board's Φ2 rate: 1,789,772 Hz on an NTSC machine and
//! 1,773,447 Hz on a PAL one. On the Atari 7800 the chip counts one clock
//! per CPU cycle, and a cycle that addresses the TIA or the RIOT is half as
//! long again (`top-a7800::sound` quirk 9), so a program that touches them
//! often plays a little flat. The figure reported here is for fast cycles.

use top_sound_rig::pokey::{DividerClock, PokeyRegister, PokeyWrite, channel};

use super::voice::{hz_q16, nearest_pitch};

/// A quarter tone in 1/256 semitones.
const QUARTER_TONE: i32 = 128;

/// Where a note falls on one channel.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Tuning {
    /// The divider value N: the channel's AUDF, or for a joined pair the low
    /// channel's AUDF plus 256 times the high channel's.
    pub divider: u16,
    /// The channel is the high byte of a 16-bit pair.
    pub joined: bool,
    /// Input clocks between two pulses of the divider.
    pub period: u32,
    /// The pitch of the pure tone minus the note, in 1/256 semitones
    /// (2.56 per cent). Negative is flat.
    pub error: i32,
    /// Whether the error is within a quarter tone, so the note is inside the
    /// range of the divider.
    pub in_range: bool,
}

impl Tuning {
    /// The AUDF bytes: the channel's own, and the low channel's for a pair.
    #[must_use]
    pub const fn audf(self) -> (u8, Option<u8>) {
        let [low, high] = self.divider.to_le_bytes();
        if self.joined {
            (high, Some(low))
        } else {
            (low, None)
        }
    }
}

/// Input clocks between the pulses of channel `index` (0..=3) with divider
/// value `divider`, or `None` for the low channel of a joined pair.
#[must_use]
pub fn period(audctl: u8, index: usize, divider: u16) -> Option<u32> {
    let index = index & 3;
    let [low, high] = divider.to_le_bytes();
    let mut reload = [0; 4];
    if channel(reload, [0; 4], audctl, index).clock == DividerClock::Linked {
        reload[index - 1] = low;
        reload[index] = high;
    } else {
        reload[index] = low;
    }
    channel(reload, [0; 4], audctl, index).period
}

/// The pitch of a pure tone with `period` input clocks between pulses, in
/// 1/256 semitones.
#[must_use]
pub fn sounding_pitch(input_hz: u32, period: u32) -> i32 {
    nearest_pitch((u64::from(input_hz) << 16) / (2 * u64::from(period.max(1))))
}

/// Choose the divider of channel `index` (0..=3) for a pitch in 1/256
/// semitones under `audctl`. The low channel of a joined pair returns `None`:
/// the note belongs on the high channel.
///
/// # Panics
/// Never in practice: every channel that is not the low byte of a pair has a
/// period, and the divider is clamped to its width first.
#[must_use]
pub fn tuning(input_hz: u32, audctl: u8, index: usize, pitch: i32) -> Option<Tuning> {
    let index = index & 3;
    let base = period(audctl, index, 0)?;
    let step = period(audctl, index, 1)? - base;
    let joined = channel([0; 4], [0; 4], audctl, index).clock == DividerClock::Linked;
    let max: u32 = if joined { 0xFFFF } else { 0xFF };
    // A pure tone takes two pulses per cycle. `hz_q16` carries 16 fractional
    // bits, and the period is linear in the divider: base + N × step.
    let wanted = (u64::from(input_hz) << 16) / (2 * hz_q16(pitch).max(1));
    let below = wanted.saturating_sub(u64::from(base)) / u64::from(step);
    let low = u32::try_from(below.min(u64::from(max))).expect("at most 16 bits");
    let high = (low + 1).min(max);
    let (divider, period, error) = [low, high]
        .into_iter()
        .map(|divider| {
            let period = base + divider * step;
            (divider, period, sounding_pitch(input_hz, period) - pitch)
        })
        .min_by_key(|&(_, _, error)| error.abs())
        .expect("two candidates");
    Some(Tuning {
        divider: u16::try_from(divider).expect("at most 16 bits"),
        joined,
        period,
        error,
        in_range: error.abs() <= QUARTER_TONE,
    })
}

/// What one channel sounds during a frame.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Voice {
    /// The note, in 1/256 semitones.
    pub pitch: i32,
    /// AUDC bits 7–4: the distortion and the volume-only bit. `0xA0` is the
    /// pure tone. The low four bits are ignored.
    pub control: u8,
    /// The volume, 0..=15. Zero still programs the divider, which is how a
    /// muted channel 3 or 4 clocks the high-pass of channel 1 or 2.
    pub volume: u8,
}

/// The audio registers as the replay routine last wrote them, in
/// [`PokeyRegister`] order. A song compiler keeps one and asks it for the
/// writes of each frame, so a frame carries only the registers that change.
#[derive(Clone, Copy, Debug, Default, Eq, Ord, PartialEq, PartialOrd)]
pub struct Registers([u8; 9]);

impl Registers {
    /// The state after the routine's `ts_init`: every audio register zero.
    pub const INIT: Self = Self([0; 9]);

    /// The value last written to `register`.
    #[must_use]
    pub const fn get(self, register: PokeyRegister) -> u8 {
        self.0[register.index() as usize]
    }

    /// The writes that bring the chip to `audctl` and `voices` (channels 1 to
    /// 4), AUDCTL first and then each channel's AUDF and AUDC. A channel
    /// without a voice keeps its divider and distortion and drops to volume
    /// zero. So does the low channel of a joined pair, whose AUDF belongs to
    /// the voice of the high channel.
    pub fn frame(
        &mut self,
        input_hz: u32,
        audctl: u8,
        voices: [Option<Voice>; 4],
    ) -> Vec<PokeyWrite> {
        let mut want = self.0;
        want[usize::from(PokeyRegister::Audctl.index())] = audctl;
        for (index, voice) in voices.into_iter().enumerate() {
            let divider_at = usize::from(PokeyRegister::audf(index).index());
            let control_at = usize::from(PokeyRegister::audc(index).index());
            let placed = voice.and_then(|voice| {
                tuning(input_hz, audctl, index, voice.pitch).map(|tuning| (voice, tuning))
            });
            if let Some((voice, tuning)) = placed {
                let (own, low) = tuning.audf();
                want[divider_at] = own;
                if let Some(low) = low {
                    want[divider_at - 2] = low;
                }
                want[control_at] = (voice.control & 0xF0) | (voice.volume & 0x0F);
            } else {
                want[control_at] &= 0xF0;
            }
        }
        let order = [PokeyRegister::Audctl]
            .into_iter()
            .chain(PokeyRegister::ALL.into_iter().take(8));
        let mut writes = Vec::new();
        for register in order {
            let index = usize::from(register.index());
            if self.0[index] != want[index] {
                self.0[index] = want[index];
                writes.push(PokeyWrite {
                    register,
                    value: want[index],
                });
            }
        }
        writes
    }
}

#[cfg(test)]
mod tests {
    use top_sound_rig::pokey::NTSC_INPUT_HZ;

    use super::*;

    const A4: i32 = 57 * 256;

    fn write(register: PokeyRegister, value: u8) -> PokeyWrite {
        PokeyWrite { register, value }
    }

    #[test]
    fn a_frame_writes_only_what_changes() {
        let tone = |pitch, volume| {
            Some(Voice {
                pitch,
                control: 0xA0,
                volume,
            })
        };
        let mut registers = Registers::INIT;
        // A joined pair on the input clock (voice on channel 2) and an 8-bit
        // voice on channel 3. A voice on the pair's low channel has no pitch.
        let first = registers.frame(
            NTSC_INPUT_HZ,
            0x50,
            [tone(A4, 9), tone(A4, 8), tone(A4, 6), None],
        );
        let solo = tuning(NTSC_INPUT_HZ, 0x50, 2, A4)
            .unwrap()
            .divider
            .to_le_bytes()[0];
        assert_eq!(
            first,
            [
                write(PokeyRegister::Audctl, 0x50),
                write(PokeyRegister::Audf1, 0xEB),
                write(PokeyRegister::Audf2, 0x07),
                write(PokeyRegister::Audc2, 0xA8),
                write(PokeyRegister::Audf3, solo),
                write(PokeyRegister::Audc3, 0xA6),
            ]
        );
        assert_eq!(registers.get(PokeyRegister::Audc1), 0);
        // The same frame again writes nothing.
        let voices = [None, tone(A4, 8), tone(A4, 6), None];
        assert!(registers.frame(NTSC_INPUT_HZ, 0x50, voices).is_empty());
        // A volume step and a release each cost one register. The released
        // channel keeps its distortion and its divider.
        let voices = [None, tone(A4, 7), None, None];
        assert_eq!(
            registers.frame(NTSC_INPUT_HZ, 0x50, voices),
            [
                write(PokeyRegister::Audc2, 0xA7),
                write(PokeyRegister::Audc3, 0xA0),
            ]
        );
        assert_eq!(registers.get(PokeyRegister::Audf3), solo);
        // A muted voice on channel 3 still programs the divider that clocks
        // the high-pass of channel 1.
        let filter = registers.frame(
            NTSC_INPUT_HZ,
            0x04,
            [tone(A4, 8), None, tone(A4 - 256, 0), None],
        );
        let own = tuning(NTSC_INPUT_HZ, 0x04, 0, A4)
            .unwrap()
            .divider
            .to_le_bytes()[0];
        let clock = tuning(NTSC_INPUT_HZ, 0x04, 2, A4 - 256)
            .unwrap()
            .divider
            .to_le_bytes()[0];
        assert_eq!(
            filter,
            [
                write(PokeyRegister::Audctl, 0x04),
                write(PokeyRegister::Audf1, own),
                write(PokeyRegister::Audc1, 0xA8),
                write(PokeyRegister::Audc2, 0xA0),
                write(PokeyRegister::Audf3, clock),
            ]
        );
    }

    #[test]
    fn periods_follow_the_decoder() {
        assert_eq!(period(0x00, 0, 72), Some(73 * 28));
        assert_eq!(period(0x01, 3, 7), Some(8 * 114));
        assert_eq!(period(0x40, 0, 200), Some(204));
        assert_eq!(period(0x20, 2, 31), Some(35));
        assert_eq!(period(0x50, 1, 0x0140), Some(0x0147));
        assert_eq!(period(0x10, 1, 0x0105), Some(0x0106 * 28));
        assert_eq!(period(0x50, 0, 3), None);
        assert_eq!(period(0x08, 2, 3), None);
    }

    #[test]
    fn an_eight_bit_slow_divider_reports_its_error() {
        // 1,789,772 / (2 × 28 × 73) = 437.81 Hz, 8.6 cents flat of A4.
        let found = tuning(NTSC_INPUT_HZ, 0x00, 0, A4).unwrap();
        assert_eq!((found.divider, found.joined), (72, false));
        assert_eq!(found.period, 73 * 28);
        assert!((-24..=-20).contains(&found.error), "{}", found.error);
        assert!(found.in_range);
        assert_eq!(found.audf(), (72, None));
    }

    #[test]
    fn a_joined_pair_on_the_input_clock_is_nearly_exact() {
        // 1,789,772 / (2 × 2034) = 439.96 Hz.
        for (audctl, index) in [(0x50, 1), (0x28, 3)] {
            let found = tuning(NTSC_INPUT_HZ, audctl, index, A4).unwrap();
            assert_eq!((found.divider, found.joined), (2027, true));
            assert_eq!(found.period, 2034);
            assert!(found.error.abs() <= 1, "{}", found.error);
            assert_eq!(found.audf(), (0x07, Some(0xEB)));
        }
        assert_eq!(tuning(NTSC_INPUT_HZ, 0x50, 0, A4), None);
    }

    #[test]
    fn a_note_outside_the_divider_is_flagged() {
        // The 15 kHz clock cannot go below 1,789,772 / (2 × 114 × 256) = 30.7 Hz,
        // and the 8-bit input clock cannot go below 3,455 Hz.
        let low = tuning(NTSC_INPUT_HZ, 0x01, 0, 0).unwrap();
        assert_eq!(low.divider, 255);
        assert!(!low.in_range && low.error > 0);
        let fast = tuning(NTSC_INPUT_HZ, 0x40, 0, A4).unwrap();
        assert_eq!(fast.divider, 255);
        assert!(!fast.in_range && fast.error > 12 * 256);
        // Above the top of the slow clock the divider clamps at zero.
        let top = tuning(NTSC_INPUT_HZ, 0x01, 1, 130 * 256).unwrap();
        assert_eq!(top.divider, 0);
        assert!(!top.in_range && top.error < 0);
    }

    #[test]
    fn the_chosen_divider_is_the_nearest_in_pitch() {
        for audctl in [0x00, 0x01, 0x40, 0x50] {
            let index = usize::from(audctl == 0x50);
            for note in 24..96 {
                let pitch = note * 256;
                let found = tuning(NTSC_INPUT_HZ, audctl, index, pitch).unwrap();
                for other in [found.divider.wrapping_sub(1), found.divider.wrapping_add(1)] {
                    if !found.joined && other > 0xFF {
                        continue;
                    }
                    let period = period(audctl, index, other).unwrap();
                    let error = sounding_pitch(NTSC_INPUT_HZ, period) - pitch;
                    assert!(found.error.abs() <= error.abs(), "{audctl:#04x} {note}");
                }
            }
        }
    }
}
