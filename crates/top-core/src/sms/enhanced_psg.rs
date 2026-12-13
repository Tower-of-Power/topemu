// SPDX-License-Identifier: MPL-2.0
//! X-SMS-DEGA revision 1. See docs/specs/sms/enhanced-psg.md.

use top_state::{Get, Pod, Put, StateError};

use super::enhanced_psg_sine::QUARTER;

pub(super) const TAG: [u8; 4] = *b"EPSG";
pub(super) const VERSION: u16 = 1;
pub(super) const REVISION: u16 = 1;
pub(super) const IDENTITY: &[u8] = b"X-SMS-DEGA/1";
const DELAY: usize = 4457;
const ATTACK: u16 = 240;
const TURN: u64 = 1 << 32;
const MAX_DRY: i16 = 750;
const MAX_RING: i16 = 1200;
const MAX_RETURN: i16 = 900;
const AMPLITUDES: [i64; 16] = [
    1000, 772, 622, 485, 382, 290, 229, 174, 132, 96, 72, 51, 34, 19, 9, 0,
];
const HARMONICS: [&[(u32, i64)]; 2] = [
    &[(1, 12), (2, 3), (3, 1)],
    &[(1, 6), (2, 8), (3, 1), (4, 1)],
];

#[derive(Clone, Copy)]
pub(super) struct EnhancedPsg {
    phase: [u32; 2],
    age: [u16; 2],
    bypass: [bool; 2],
    held: [i16; 2],
    cursor: u16,
    ring: [i16; DELAY],
    // A closing edge commits the old frame. A following positive span
    // evaluates the new interval after all coincident board events.
    pub(super) due: bool,
}

impl Default for EnhancedPsg {
    fn default() -> Self {
        Self::RESET
    }
}

impl EnhancedPsg {
    pub(super) const RESET: Self = Self {
        phase: [0; 2],
        age: [0; 2],
        bypass: [true; 2],
        held: [0; 2],
        cursor: 0,
        ring: [0; DELAY],
        due: true,
    };

    pub(super) fn observe_attenuation(&mut self, old: [u8; 4], new: [u8; 4]) {
        for channel in 0..2 {
            if old[channel].saturating_sub(new[channel]) >= 3 {
                self.phase[channel] = 0;
                self.age[channel] = 0;
            }
        }
    }

    pub(super) fn evaluate(&mut self, clock: (u64, u64), periods: [u16; 3], atten: [u8; 4]) {
        let input = core::array::from_fn(|channel| {
            let period = periods[channel];
            self.bypass[channel] = period <= 4;
            if self.bypass[channel] {
                return 0;
            }
            let divisor = if channel == 0 { 1 } else { 2 };
            let increment = TURN * clock.0 / (clock.1 * 32 * u64::from(period) * 48_000 * divisor);
            let phase = self.phase[channel];
            let sum: i64 = HARMONICS[channel]
                .iter()
                .filter(|&&(harmonic, _)| 2 * u64::from(harmonic) * increment < TURN)
                .map(|&(harmonic, weight)| weight * sine(phase.wrapping_mul(harmonic)))
                .sum();
            let level =
                AMPLITUDES[usize::from(atten[channel])] * sum * i64::from(self.age[channel])
                    / (16 * 32767 * i64::from(ATTACK));
            self.phase[channel] = phase.wrapping_add(u32::try_from(increment).unwrap());
            self.age[channel] = (self.age[channel] + 1).min(ATTACK);
            i16::try_from(level).unwrap()
        });
        self.slapback(input);
        self.due = false;
    }

    fn slapback(&mut self, input: [i16; 2]) {
        let [dry0, dry1] = input.map(|v| i32::from(v) * 3 / 4);
        let oldest = &mut self.ring[usize::from(self.cursor)];
        let returned = i32::from(*oldest) * 3 / 4;
        *oldest = i16::try_from((dry0 + dry1 + returned) / 2).unwrap();
        self.cursor = (self.cursor + 1) % u16::try_from(DELAY).unwrap();
        self.held = [dry0 + returned, dry1].map(|level| i16::try_from(level).unwrap());
    }

    pub(super) fn apply(&self, native: &mut [i16; 4]) {
        for (channel, level) in native[..2].iter_mut().enumerate() {
            *level = self.held[channel] + if self.bypass[channel] { *level } else { 0 };
        }
    }

    pub(super) fn valid(&self) -> bool {
        self.age.iter().all(|&age| age <= ATTACK)
            && usize::from(self.cursor) < DELAY
            && self
                .ring
                .iter()
                .all(|v| v.abs_diff(0) <= MAX_RING.unsigned_abs())
            && self.held[0].abs_diff(0) <= (MAX_DRY + MAX_RETURN).unsigned_abs()
            && self.held[1].abs_diff(0) <= MAX_DRY.unsigned_abs()
            && (!self.bypass[0] || self.held[0].abs_diff(0) <= MAX_RETURN.unsigned_abs())
            && (!self.bypass[1] || self.held[1] == 0)
    }
}

fn sine(phase: u32) -> i64 {
    let index = (phase >> 20) as usize;
    let offset = index & 1023;
    i64::from(match index >> 10 {
        0 => QUARTER[offset],
        1 => QUARTER[1024 - offset],
        2 => -QUARTER[offset],
        _ => -QUARTER[1024 - offset],
    })
}

impl Pod for EnhancedPsg {
    const WIRE_LEN: usize = 8935;

    fn put<W: Put>(&self, w: &mut W) {
        for value in self.phase {
            w.put(&value.to_le_bytes());
        }
        for value in self.age {
            w.put(&value.to_le_bytes());
        }
        self.bypass.put(w);
        for value in self.held {
            w.put(&value.to_le_bytes());
        }
        w.put(&self.cursor.to_le_bytes());
        for value in self.ring {
            w.put(&value.to_le_bytes());
        }
        self.due.put(w);
    }

    fn get<R: Get>(&mut self, r: &mut R) -> Result<(), StateError> {
        for value in &mut self.phase {
            *value = u32::from_le_bytes(r.get()?);
        }
        for value in &mut self.age {
            *value = u16::from_le_bytes(r.get()?);
        }
        self.bypass.get(r)?;
        for value in &mut self.held {
            *value = i16::from_le_bytes(r.get()?);
        }
        self.cursor = u16::from_le_bytes(r.get()?);
        for value in &mut self.ring {
            *value = i16::from_le_bytes(r.get()?);
        }
        self.due.get(r)
    }

    fn describe<W: Put>(w: &mut W) {
        w.put(b"[u32le;2][u16le;2][bool;2][i16le;2]u16le;[i16le;4457]bool;");
    }
}

#[cfg(test)]
mod tests {
    extern crate std;

    use sha2::{Digest, Sha256};
    use top_audio::{PsgMixer, grid_tick};

    use super::*;
    use crate::sms::{TICK_RATE, audio::Audio};

    #[test]
    fn procedural_voice_acceptance_hashes() {
        let clock = (3_686_400, 1);
        for (channel, expected) in [
            "71289d8cf5501b2f5e1b958459c5994ba9a60c684e01a1d1a4b8d0e248f5a981",
            "73fd9a456e87e20450f3132c472200a0f60a25f3693775aca4aac61dcde6760f",
        ]
        .into_iter()
        .enumerate()
        {
            let mut effect = EnhancedPsg::RESET;
            let mut mixer = PsgMixer::SILENT;
            assert_eq!(mixer.sample(clock.0), [0; 2]);
            let mut periods = [0; 3];
            periods[channel] = 256;
            let mut atten = [15; 4];
            let mut hash = Sha256::new();
            for interval in 0..10_000 {
                if let Some(new) = match interval {
                    0 => Some(6),
                    200 | 260 => Some(if interval == 200 { 4 } else { 6 }),
                    300 => Some(3),
                    390 => Some(0),
                    800 => Some(15),
                    _ => None,
                } {
                    let old = atten;
                    atten[channel] = new;
                    effect.observe_attenuation(old, atten);
                }
                if interval == 410 {
                    periods[channel] = 128;
                }
                effect.evaluate(clock, periods, atten);
                mixer.hold_until(mixer.next_tick(clock.0), effect.held);
                for side in mixer.sample(clock.0) {
                    hash.update(side.to_le_bytes());
                }
            }
            let actual = alloc::format!("{:x}", hash.finalize());
            std::println!("Tone {channel} {actual}");
            assert_eq!(actual, expected);
        }
    }

    #[test]
    fn slapback_delay_and_current_stereo_mask() {
        for polarity in [-1, 1] {
            let board = crate::sms::SmsBoard::GameGear3155378Ntsc;
            let mut audio = Audio::power_on(board, true);
            audio.output = Some(alloc::vec::Vec::new());
            audio.advance_through(0, [1, 2], false, 0);
            let effect = audio.enhanced.as_mut().unwrap();
            effect.slapback([0, 512 * polarity]);
            effect.due = false;
            assert_eq!(effect.held, [0, 384 * polarity]);
            let first = grid_tick(4457, TICK_RATE);
            let next = grid_tick(4458, TICK_RATE);
            audio.advance_through(first, [1, 2], false, 0);
            let mask_change = u64::midpoint(first, next);
            audio.advance_through(mask_change, [1, 2], false, 0);
            assert_eq!(audio.enhanced.as_ref().unwrap().held, [144 * polarity, 0]);
            assert_eq!(audio.mono_level(), 144 * i32::from(polarity));
            audio.advance_through(next, [0, 1], false, 0);
            let pcm = audio.output.as_ref().unwrap();
            let scaled = |level: i64, elapsed: u64| -> i16 {
                (level * i64::try_from(elapsed).unwrap() * 32767
                    / (i64::try_from(next - first).unwrap() * 48000))
                    .try_into()
                    .unwrap()
            };
            assert_eq!(pcm[1], [0, 262 * polarity]);
            assert!(pcm[2..4458].iter().all(|frame| *frame == [0; 2]));
            assert_eq!(
                pcm[4458],
                [
                    scaled(144 * i64::from(polarity), mask_change - first),
                    scaled(144 * i64::from(polarity), next - mask_change),
                ]
            );
            audio.advance_through(grid_tick(8914, TICK_RATE) + 1, [1, 2], false, 0);
            assert_eq!(audio.enhanced.as_ref().unwrap().held, [54 * polarity, 0]);
        }
    }

    #[test]
    fn reset_keeps_only_the_old_signal_before_its_tick() {
        let board = crate::sms::SmsBoard::GameGear3155378Ntsc;
        let closing = grid_tick(1, TICK_RATE);
        for at in [closing / 2, closing] {
            let mut audio = Audio::power_on(board, true);
            audio.output = Some(alloc::vec::Vec::new());
            audio.advance_through(0, [1, 2], false, 0);
            let effect = audio.enhanced.as_mut().unwrap();
            effect.slapback([0, 512]);
            effect.due = false;

            audio.advance_through(at - 1, [1, 2], false, 0);
            audio.reset(board, [1, 2], false, at);
            let effect = audio.enhanced.as_ref().unwrap();
            assert!(effect.ring.iter().all(|&entry| entry == 0));
            assert_eq!(effect.held, [0; 2]);
            assert_eq!(effect.due, at == closing);
            audio.advance_through(grid_tick(2, TICK_RATE), [1, 2], false, at);
            let before_reset = i16::try_from(384 * at * 32767 / (closing * 48000)).unwrap();
            assert_eq!(audio.output.unwrap(), [[0; 2], [0, before_reset], [0; 2]]);
        }
    }

    #[test]
    fn bypass_uses_live_stems_and_freezes_articulation() {
        let clock = (3_686_400, 1);
        let mut effect = EnhancedPsg::RESET;
        effect.evaluate(clock, [4, 4, 100], [6; 4]);
        for mut stems in [[32, 90, 101, 193], [2, 200, 101, 0]] {
            let expected = stems;
            effect.apply(&mut stems);
            assert_eq!(stems, expected);
        }
        effect.evaluate(clock, [5, 4, 100], [6; 4]);
        let phase = effect.phase;
        assert_eq!(effect.age, [1, 0]);
        assert_ne!(phase[0], 0);
        effect.evaluate(clock, [4, 4, 100], [6; 4]);
        assert_eq!(effect.phase, phase);
        assert_eq!(effect.age, [1, 0]);
        effect.observe_attenuation([6; 4], [4; 4]);
        assert_eq!(effect.phase, phase);
        effect.observe_attenuation([4; 4], [1; 4]);
        assert_eq!(effect.phase, [0; 2]);
        effect.evaluate(clock, [5, 4, 100], [1; 4]);
        assert_eq!(effect.held, [0; 2]);
        assert_eq!(effect.age, [1, 0]);
    }

    #[test]
    fn snapshot_is_packed_and_validates_canonical_fields() {
        struct Sink(alloc::vec::Vec<u8>);
        impl Put for Sink {
            fn put(&mut self, bytes: &[u8]) {
                self.0.extend_from_slice(bytes);
            }
        }
        let mut snapshot = EnhancedPsg::RESET;
        snapshot.phase = [0x1234_5678, 0x90ab_cdef];
        snapshot.age = [23, 240];
        snapshot.cursor = 4456;
        snapshot.ring[4456] = -144;
        let mut sink = Sink(alloc::vec::Vec::new());
        snapshot.put(&mut sink);
        let mut wire = sink.0;
        assert_eq!(wire.len(), 8935);
        assert_eq!(
            &wire[..12],
            &[
                0x78, 0x56, 0x34, 0x12, 0xef, 0xcd, 0xab, 0x90, 23, 0, 240, 0
            ]
        );
        assert_eq!(&wire[wire.len() - 3..], &[0x70, 0xff, 1]);
        for index in [12, 8934] {
            let old = core::mem::replace(&mut wire[index], 2);
            assert_eq!(
                snapshot.get(&mut wire.as_slice()),
                Err(StateError::InvalidScalar)
            );
            wire[index] = old;
        }
    }
}
