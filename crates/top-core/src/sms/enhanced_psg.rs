// SPDX-License-Identifier: MPL-2.0
//! Enhanced PSG for Master System and Game Gear — X-SMS-DEGA, behaviour revision 1.
//!
//! # Used in
//!
//! An optional, machine-altering enhancement on the native SMS-family composition (`crates/top-core/src/sms/mod.rs`), including its FM-equipped boards. Its identity is independent of the selected board and its audio model. It replaces two square-wave voices with a warm lead and an octave-doubled bass voice, then adds a short echo; it changes canonical PCM and adds machine state.
//!
//! # Overview
//!
//! Dega v1.16 uses two embedded sampled instruments, restarts an instrument on a volume increase of at least three steps and feeds both voices into a 4,095-sample echo returned on tone 0; at its 44.1 kHz setting the delay is about 92.86 ms. Confidence is single-source, describing that software only. All synthesis rules below are Tower of Power design decisions: generate every waveform from the mathematical definition. Dega sample bytes, transcriptions, resamplings, reconstructions from recordings and fitted tables are excluded from both the implementation and its fixtures; stage 2 can use this document and synthetic inputs alone (clean-room policy).
//!
//! # Register / port map
//!
//! No hardware registers: this is a post-chip stage. Its version-1 state payload is exactly 8,935 bytes, packed little-endian in the order described under persistence below (phases, ages, bypass flags, held contributions, cursor, ring, evaluation flag).
//!
//! # Behaviour and quirks
//!
//! ### Signal path and timing
//!
//! Run the accurate PSG continuously. Observe effective, decoded tone-period and attenuation changes on channels 0 and 1, including both latch and continuation writes. The post-chip stage substitutes their contributions **before** board routing, integration, FM summation and final PCM conversion. Tone 2 and noise always supply their native stems, including tone-2-clocked noise. FM never enters the echo. Off selects the existing audio path directly and has no enhancement state or effect on baseline hashes. The shared PSG reference describes tone periods and attenuation (consensus for stable Sega tone timing). The SMS board spec supplies the regional clock and routing. `PSG` (`crates/top-psg/src/lib.rs`), `SMS sound integration` (`crates/top-core/src/sms/mod.rs`).
//!
//! Use the board mixer's power-on-anchored 48,000 Hz grid. Its zero-duration startup frame is silent and performs no synthesis step. For each positive-duration interval, integrate the previous interval through its closing edge first. At the opening of the new interval process all due chip edges and writes in normal board order, then evaluate the following rules once and hold the result through that interval. A write strictly inside the interval affects synthesis at the *next* opening. Observe each effective attenuation change individually even between openings. A trigger resets phase and attack immediately for the next evaluation. Multiple triggers with no intervening evaluation have the same effect as one. Chip edges precede simultaneous port writes under the SMS tie policy. `ADR-0015, Q3` (`docs/adr/0015-sms-gg-family.md`).
//!
//! Tone 0 and tone 1 each choose a path at interval opening. At periods 0 through 4 use the **live native stem** for that whole interval, preserving sub-sample volume-DAC activity. Its synth input to the echo is zero. While bypassed, a qualifying attenuation write still resets phase and attack age immediately. Neither advances during bypass, so after such a reset the first synthesized interval uses phase zero and age zero. At period 5 and above suppress the native stem and use the synth below. A previously pending echo still returns on tone 0 in either path. A period change alone preserves phase and attack, including entry to and exit from bypass.
//!
//! ### Procedural instruments
//!
//! Use mathematical integers, with enough intermediate width to avoid overflow. Write `tz(x/y)` for signed division truncated toward zero. Phase is unsigned Q0.32 turns, with modulus `M = 4294967296`. The two independent phases and attack ages start at zero. For an effective attenuation change from `old` to `new`, reset both fields of that voice to zero exactly when `old − new ≥ 3`. Use the chip's actual prior attenuation, including its boot value. Smaller increases in loudness, decreases in loudness, repeated writes and pitch slides leave articulation continuous.
//!
//! 1. For period `N ≥ 5`, take the profile PSG input clock in Hz as an exact rational `C/D` before the chip's divide-by-16. Set `d = floor(M × C / (D × 32 × N × 48000 × b))`. The base divisor `b` and harmonic weights are given below. Keep all factors until the single division.
//! 2. Define a universal sine table of 4096 signed integers. Entry `i` is the nearest integer to `32767 × sin(2πi/4096)`, ties to even. This is a mathematical constant table, suitable for offline generation with certified precision. The four axis entries in order are 0, 32767, 0, −32767. Runtime synthesis uses only integer lookup and arithmetic.
//! 3. For each harmonic number `k` with weight `w`, include it only if `2 × k × d < M` (strictly below Nyquist). Add `w × table[floor(((k × phase) mod M) / 1048576)]` to a sum initially zero. Use the same normalization even when a partial drops out.
//! 4. Let `A` be the amplitude at the current attenuation before oscillator gating. Revision 1 adopts the YM7101 reference curve in board milli-levels (1000 at full scale) so either synth voice can feed the SMS/GG mixer in its native units. Only synthesized voices use this fixed curve. A bypassed voice takes its level directly from the selected board's native PSG stem. The YM7101 coefficients have **single-source** provenance. Their use here is an enhancement design choice. `Shared PSG attenuation profiles` (`crates/top-psg/src/lib.rs`). In attenuation order 0 through 15 the v1 scale is `1000, 772, 622, 485, 382, 290, 229, 174, 132, 96, 72, 51, 34, 19, 9, 0`. The signed voice input is `x = tz(A × sum × age / (16 × 32767 × 240))`. Then set `phase = (phase + d) mod M` and `age = min(age + 1, 240)`, including when muted. Thus the attack reaches full level after 5 ms.
//!
//! We chose the harmonic weights below by listening to the character of Dega’s audible output. The weights are our design choices. We neither copied waveform data nor fitted coefficients to samples or recordings.
//!
//! | Voice | b | Harmonics (k, w) | Musical result |
//! |---|---:|---|---|
//! | Tone 0 | 1 | (1, 12), (2, 3), (3, 1) | Lead at written pitch, with two softer upper partials |
//! | Tone 1 | 2 | (1, 6), (2, 8), (3, 1), (4, 1) | Strong written pitch over a sub-octave fundamental |
//!
//! ### Slapback and board output
//!
//! Use one zero-filled ring of **4,457 signed milli-levels**. This is the nearest whole interval to the reference time at 48 kHz. At each synthesis step read the oldest value `e`, form dry levels `s0 = tz(3 × x0 / 4)`, `s1 = tz(3 × x1 / 4)` and return `r = tz(3 × e / 4)`. Replace that oldest value with `tz((s0 + s1 + r) / 2)` and advance the cursor by one modulo 4457. Each repeat travels 4,457 intervals at nominal loop gain 3/8. Signed truncation lets a quiet tail reach zero. Keep intermediate sums wide and apply the board's normal PCM clamp only at output.
//!
//! Supply `s0 + r` on route 0 and `s1` on route 1, adding the live native stem on each bypassed route. The ring runs even when all board routes are muted. SMS sends the mono sum to both sides. GG headphones apply the **current** $06 enables independently to each held or live contribution, including mid-interval pan changes. Bit 4/0 routes tone 0 left/right and bit 5/1 routes tone 1. The mono speaker ignores this mask. Thus a right-only tone 1 can have a left-only echo when tone 0 is routed left. FM selection and PSG mute retain their board-level effect after routing. `System §§5.1 and 6.2` (`crates/top-core/src/sms/mod.rs`) (official for GG headphone and speaker routing, board-specific confidence for FM).
//!
//! ### Settings, integrity and persistence
//!
//! Show **Enhanced PSG (Enhancement)** under Audio → Enhancements on desktop and in libretro options. Help text reads “Give two tone channels synth voices and a short echo. This sound is not hardware-accurate. Applies at the next game start.” The default global choice is **Use game setting**. Set the per-game toggle in Game Properties → Audio → Enhancements on desktop or in the current game's libretro core options. Each game's opt-in defaults to off and is keyed by resolved content identity, so a soundtrack preference follows that game across renames. **On for all games** and **Off for all games** override the saved choices without editing them. Resolve once at cold start and show the effective choice in the running session. With a global override active, show both the saved per-game choice and the effective global On or Off value in the per-game view. An explicit global override gives listeners a way to audition several games without making the feature a board default.
//!
//! Record the effective identity (absent/off or X-SMS-DEGA/1 enabled) in the machine configuration, movie header and netplay handshake. Revision 1 has no adjustable synth parameters. An accuracy session requires off. Refuse an enabled configuration for `RetroAchievements` Hardcore, ranked netplay and verified replay through the common integrity gate. If the effect is on when the user requests one of those modes, prompt them to switch Enhanced PSG off and cold boot. Entering those modes requires a clean eligible cold boot. Casual netplay and ordinary movies permit the effect with matching identities and behaviour epochs. Reject incompatible replay, state or peer configuration before execution and identify the differing option. Local preferences cannot override the recorded session. `ADR-0005 §§8–10` (`docs/adr/0005-presentation-enhancement-integrity.md`).
//!
//! When enabled, include a required version-1 enhancement block in File saves, Positional state and rollback slots. The v1 payload is exactly **8,935 bytes**, packed in the following order with little-endian multibyte fields: phases (two u32, channel order), ages (two u16, 0–240), bypass flags (two u8, 0 or 1), held enhanced contributions including return (two i16), oldest-entry cursor (u16, 0–4456), ring in physical index order (4457 i16), evaluation flag (u8, 1 for due or 0 for committed). Clear these fields at cold boot and board reset, with both bypass flags set until the first evaluation. On a mid-interval reset integrate the old mix to the reset tick, clear the effect immediately and resume evaluation at the next opening. At an opening reset before evaluation. Keep the existing mixer's grid index, partial routed area and any pre-reset held mix, with bounds allowing the enhanced mix. At an opening, restore the position indicated by the evaluation flag exactly, including any pending ordinary board events. The chip state already holds the last effective registers. Derive increments and table entries on demand.
//!
//! Include the block in enabled state hashes. Legacy states without an enhancement identity resolve to off and retain their existing representation. Reject a missing enabled block, extraneous disabled block, invalid scalar or unsupported revision before changing live state. Version a layout change in the affected block and Positional schema. A change to generated sound, timing or routing requires a new behaviour revision and epoch. Preserve the supported old revision for replay or report incompatibility. `Family state contract` (`docs/adr/0015-sms-gg-family.md`), `state model` (`docs/adr/0003-state-model.md`).
//!
//! ### Synthetic acceptance vectors
//!
//! The golden fixture feeds decoded register events into the stage on the 48 kHz grid. Use a synthetic PSG input clock of 3,686,400 Hz, GG mask $12 (tone 0 left, tone 1 right), empty ring, all attenuations 15, and silent native/FM stems. Run each voice alone for 10,000 positive-duration intervals, numbered from 0. Before interval 0 set the selected voice's period to 256. At openings 0, 200, 260, 300, 390 and 800 set its attenuation to 6, 4, 6, 3, 0 and 15 respectively. At opening 410 set period to 128. These events exercise a two-step increase, two three-step attacks, a pitch slide and a tail on a muted voice.
//!
//! Hash only the 10,000 closing PCM frames, excluding the zero-duration startup frame. Frame i converts the level held through interval i. On each side compute `tz(level × 32767 / 48000)` and clamp to [−32768, 32767]. All fixture frames fall within those bounds. Pack signed 16-bit little-endian left then right, without header. Acceptance requires exact SHA-256 equality, with zero sample or scheduling tolerance.
//!
//! A throwaway reference implementation written from this spec produced the two hashes below and was then discarded. The reviewer independently implemented the fixture from the spec text and reproduced both hashes. review.
//!
//! | Active voice | SHA-256 of 40,000 bytes |
//! |---|---|
//! | Tone 0 | `71289d8cf5501b2f5e1b958459c5994ba9a60c684e01a1d1a4b8d0e248f5a981` |
//! | Tone 1 | `73fd9a456e87e20450f3132c472200a0f60a25f3693775aca4aac61dcde6760f` |
//!
//! For the delay probe, start with an empty ring and silent native/FM stems. Inject directly at the slapback inputs after the oscillators and attack envelopes, before dry-level scaling. Set `x1 = +512` at interval 0 and zero thereafter. Keep `x0 = 0` throughout. With GG mask $12 the dry level is 384 on route 1 (right) at interval 0. The first two returns on route 0 (left) are 144 at interval 4457 and 54 at 8914, in milli-levels before PCM conversion. Repeat with negative polarity. Split a render immediately before a return, and save/restore halfway through a routed interval during the attack and tail. Require identical subsequent PCM and state hashes under different host batch sizes. Exercise a mask write halfway through the return, periods 4 → 5 → 4, tone-2-clocked noise, FM-only output, and a cold run with the option off against the baseline. Dega recordings, perceptual similarity and commercial game soundtracks are outside the acceptance criteria.
//!
//! # Known unknowns
//!
//! - None recorded for this enhancement. The Dega behaviour it replaces is single-source (see Overview); the synthesis rules are project design decisions, not hardware claims.
//!
//! # References
//!
//! 1. Dega v1.16 instrument selection: <https://github.com/Plombo/dega/blob/1b08ac75b429732454992d088c1eadb913961559/mast/samp.cpp#L37-L46>
//! 2. Dega v1.16 retrigger and echo: <https://github.com/Plombo/dega/blob/1b08ac75b429732454992d088c1eadb913961559/mast/dpsg.cpp#L95-L200>
//! 3. Tower of Power, ADR-0015 (SMS/GG family) and ADR-0005 (presentation, enhancement and integrity) in `docs/adr/`.
//! 4. Tower of Power, shared Sega PSG in `crates/top-psg/src/lib.rs` and SMS sound integration in `crates/top-core/src/sms/mod.rs`.
//!
//!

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
