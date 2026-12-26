// SPDX-License-Identifier: MPL-2.0
//! Tracker voice state and MD register projection.
//!
//! | Device | Register or latch | Tracker use |
//! |---|---|---|
//! | YM part A | $22, $27, $28 | LFO, FM3 mode, key control |
//! | YM part A | $2A, $2B | DAC data and enable (scheduled by the driver) |
//! | YM parts A/B | $30–$9F | Operator patch and TL |
//! | YM parts A/B | $A0–$AE | Pitch and FM3 split pitch |
//! | YM parts A/B | $B0–$B6 | Feedback, algorithm, pan and modulation |
//! | PSG | $80/$A0/$C0, $E0, $90/$B0/$D0/$F0 | Tone period, noise mode, attenuation |
//!
//! Register semantics follow crates/top-opn2/src/lib.rs and crates/top-psg/src/lib.rs.
//! The player dispatches the YM register/data pair at player.s:31–53 and
//! PSG bytes at player.s:61–72; see [`crate::driver`] for all slot offsets.
use super::{Write, fm_a};
use crate::{DacInstrument, Effect, Id, Instrument, Macro, MacroTarget, Note, Row, Song};
use std::collections::BTreeMap;
use top_sound_rig::Opn2Part;

const SEMITONE: i32 = 256;
const MAX_PITCH: i32 = 119 * SEMITONE;
const RATIO: [u64; 13] = [
    16_777_216, 17_774_841, 18_831_788, 19_951_585, 21_137_968, 22_394_897, 23_726_566, 25_137_421,
    26_632_170, 28_215_802, 29_893_600, 31_671_166, 33_554_432,
];
const MACROS: [MacroTarget; 8] = [
    MacroTarget::Volume,
    MacroTarget::Arp,
    MacroTarget::Pitch,
    MacroTarget::Noise,
    MacroTarget::Tl1,
    MacroTarget::Tl2,
    MacroTarget::Tl3,
    MacroTarget::Tl4,
];
const OP: [u8; 4] = [0, 8, 4, 12];

fn ratio_fraction(pitch: i32) -> u64 {
    let n = usize::try_from(pitch / SEMITONE).expect("octave interval");
    let fraction = u64::try_from(pitch % SEMITONE).expect("positive fraction");
    RATIO[n] + (RATIO[n + 1] - RATIO[n]) * fraction / 256
}

pub(super) fn pitch_ratio(pitch: i32) -> u64 {
    let octave = pitch.div_euclid(12 * SEMITONE);
    let ratio = ratio_fraction(pitch.rem_euclid(12 * SEMITONE));
    if octave < 0 {
        ratio >> -octave
    } else {
        ratio << octave
    }
}

pub(super) fn hz_q16(pitch: i32) -> u64 {
    (pitch_ratio(pitch) * 440 * 65_536) / (RATIO[9] << 4)
}

/// The pitch in 1/256 semitones whose frequency is nearest to `hz`, which
/// carries 16 fractional bits. The search runs from eight octaves below C0
/// (0.06 Hz) to C14 (268 kHz), the widest span `hz_q16` holds in 64 bits.
pub(super) fn nearest_pitch(hz: u64) -> i32 {
    let (mut low, mut high) = (-8 * 12 * SEMITONE, 14 * 12 * SEMITONE);
    while high - low > 1 {
        let middle = low + (high - low) / 2;
        if hz_q16(middle) <= hz {
            low = middle;
        } else {
            high = middle;
        }
    }
    if hz.abs_diff(hz_q16(low)) <= hz_q16(high).abs_diff(hz) {
        low
    } else {
        high
    }
}

fn fm_pitch(pitch: i32, mclk: u64) -> u16 {
    let frequency = hz_q16(pitch);
    let block = u16::try_from((pitch / (12 * SEMITONE)).min(7)).expect("nonnegative pitch");
    let denominator = (mclk << block) * 65_536;
    let fnum = ((frequency * 1008 * (1 << 21) + denominator / 2) / denominator).min(2047);
    (block << 11) | u16::try_from(fnum).expect("11-bit frequency")
}

fn psg_period(pitch: i32, mclk: u64) -> u16 {
    let denominator = hz_q16(pitch) * 480;
    let period = ((mclk * 65_536 + denominator / 2) / denominator).clamp(1, 1023);
    u16::try_from(period).expect("10-bit period")
}

#[derive(Clone, Copy)]
pub(super) struct Effects([Option<Effect>; 4]);

impl Effects {
    pub(super) fn last(&self, command: u8) -> Option<u8> {
        self.0
            .iter()
            .flatten()
            .rfind(|fx| fx.command == command)
            .map(|fx| fx.value)
    }

    fn slide(self) -> Option<Effect> {
        self.0
            .into_iter()
            .flatten()
            .rfind(|fx| matches!(fx.command, 1..=3))
    }
}

#[derive(Clone, Copy, Default, Eq, Ord, PartialEq, PartialOrd)]
pub(super) struct Voice {
    selected: Option<Id>,
    patch: Option<Id>,
    active: bool,
    key_on: bool,
    base_pitch: i32,
    pitch_now: i32,
    target: Option<i32>,
    volume: Option<u8>,
    memory: [u8; 6],
    vibrato_phase: u8,
    macro_steps: [u16; 8],
    pitch_offset: i32,
    algorithm: u8,
    feedback: u8,
    tl_override: [Option<u8>; 4],
    noise_mode: u8,
    levels: [Option<u8>; 4],
    last_pitch: Option<u16>,
    last_noise: Option<u8>,
}

impl Voice {
    pub(super) fn effects(&mut self, row: &Row) -> Effects {
        let mut result = [None; 4];
        for (out, effect) in result.iter_mut().zip(&row.effects) {
            *out = effect.map(|mut fx| {
                if let Some(mem) = match fx.command {
                    0..=4 => Some(usize::from(fx.command)),
                    0xA => Some(5),
                    _ => None,
                } {
                    let old = self.memory[mem];
                    fx.value = match (fx.command, fx.value) {
                        (4, value) => {
                            let rate = value & 0xf0;
                            let depth = value & 15;
                            let rate = if rate == 0 { old & 0xf0 } else { rate };
                            let depth = if depth == 0 { old & 15 } else { depth };
                            rate | depth
                        }
                        (_, 0) => old,
                        (_, value) => value,
                    };
                    self.memory[mem] = fx.value;
                }
                fx
            });
        }
        Effects(result)
    }

    pub(super) const fn active(&self) -> bool {
        self.active
    }

    /// True on the tick that started the current note.
    pub(super) const fn triggered(&self) -> bool {
        self.key_on
    }
    pub(super) const fn pitch(&self) -> i32 {
        self.pitch_now
    }
    pub(super) fn volume(&self) -> u8 {
        self.volume.unwrap_or(127)
    }

    pub(super) fn sample(&self, song: &Song) -> Option<DacInstrument> {
        match self.instrument(song)? {
            Instrument::Dac(sample) => Some(*sample),
            _ => None,
        }
    }

    pub(super) fn finish_sample(&mut self) {
        self.active = false;
    }

    pub(super) fn invalidate_pitch(&mut self) {
        self.last_pitch = None;
    }

    pub(super) fn instrument<'a>(&self, song: &'a Song) -> Option<&'a Instrument> {
        self.patch.and_then(|id| song.instruments.get(&id))
    }

    fn macros<'a>(&self, song: &'a Song) -> Option<&'a BTreeMap<MacroTarget, Macro>> {
        match self.instrument(song)? {
            Instrument::Fm(fm) => Some(&fm.macros),
            Instrument::Psg(psg) => Some(&psg.macros),
            Instrument::Tia(tia) | Instrument::Pokey(tia) => Some(&tia.macros),
            Instrument::Gb(gb) => Some(&gb.macros),
            Instrument::Lynx(lynx) => Some(&lynx.macros),
            Instrument::Dac(_)
            | Instrument::Pcm(_)
            | Instrument::Pwm(_)
            | Instrument::AdpcmA(_)
            | Instrument::AdpcmB(_)
            | Instrument::Ym2413(_)
            | Instrument::Rhythm(_) => None,
        }
    }

    fn lane(&self, song: &Song, target: MacroTarget) -> Option<i16> {
        let lane = self.macros(song)?.get(&target)?;
        let index = MACROS.iter().position(|&item| item == target)?;
        lane.values
            .get(usize::from(self.macro_steps[index]))
            .copied()
    }

    pub(super) const fn algorithm(&self) -> u8 {
        self.algorithm
    }

    pub(super) const fn feedback(&self) -> u8 {
        self.feedback
    }

    pub(super) const fn tl_override(&self, index: usize) -> Option<u8> {
        self.tl_override[index]
    }

    pub(super) fn macro_value(&self, song: &Song, target: MacroTarget) -> Option<i16> {
        self.lane(song, target)
    }

    pub(super) fn noise(&self, song: &Song) -> u8 {
        if self.active {
            self.lane(song, MacroTarget::Noise)
                .map_or(self.noise_mode, byte)
        } else {
            self.noise_mode
        }
    }

    pub(super) fn stop(&mut self, song: &Song, channel: usize, writes: &mut Vec<Write>) {
        if self.active && channel < 6 && !self.key_on && self.sample(song).is_none() {
            writes.push(fm_a(0x28, key_channel(channel)));
        }
        self.active = false;
        self.key_on = false;
        self.target = None;
    }

    pub(super) fn advance(
        &mut self,
        song: &Song,
        row: &Row,
        effects: &Effects,
        channel: usize,
        tick: u8,
        writes: &mut Vec<Write>,
    ) -> Result<bool, &'static str> {
        let due = tick == effects.last(0xED).unwrap_or(0);
        if due {
            if let Some(id) = row.instrument {
                self.selected = Some(id);
            }
            if row.note == Note::Off {
                self.stop(song, channel, writes);
            }
            if let Note::Pitch(note) = row.note {
                let pitch = i32::from(note) * SEMITONE;
                if self.active && effects.slide().is_some_and(|fx| fx.command == 3) {
                    self.target = Some(pitch);
                } else {
                    self.start(song, channel, pitch, writes)?;
                }
            }
            if let Some(volume) = row.volume {
                self.volume = Some(volume);
            }
        }
        if tick == 0 || self.key_on {
            self.controls(song, channel, effects, tick == 0, writes);
        }
        if tick != 0 && self.active && !self.key_on {
            self.modulate(channel, *effects);
        }
        if effects.last(0xEC) == Some(tick) {
            self.stop(song, channel, writes);
            if matches!(self.instrument(song), Some(Instrument::Fm(_))) {
                for offset in OP {
                    writes.push(fm_write(channel, 0x40 + offset, 127));
                }
                self.levels = [Some(127); 4];
            }
        }

        let arp = effects.last(0).unwrap_or(0);
        let offset = match tick % 3 {
            1 => arp >> 4,
            2 => arp & 15,
            _ => 0,
        };
        let depth = effects.last(4).unwrap_or(0) & 15;
        let phase = i32::from(self.vibrato_phase);
        let triangle = if phase < 128 {
            phase * 2 - 128
        } else {
            383 - phase * 2
        };
        self.pitch_offset = i32::from(offset) * SEMITONE + triangle * i32::from(depth) * 16 / 128;
        Ok(self.key_on)
    }

    fn modulate(&mut self, channel: usize, effects: Effects) {
        if let Some(fx) = effects.slide() {
            let step = i32::from(fx.value);
            self.base_pitch = match fx.command {
                1 => self.base_pitch + step,
                2 => self.base_pitch - step,
                _ => self.target.map_or(self.base_pitch, |target| {
                    self.base_pitch + (target - self.base_pitch).clamp(-step, step)
                }),
            }
            .clamp(0, MAX_PITCH);
        }
        self.vibrato_phase = self
            .vibrato_phase
            .wrapping_add(effects.last(4).unwrap_or(0) >> 4);
        if let Some(value) = effects.last(0xA) {
            let max = if channel < 6 { 127 } else { 15 };
            let current = self.volume.unwrap_or(max);
            self.volume = Some(byte(
                (i16::from(current) + i16::from(value >> 4) - i16::from(value & 15))
                    .clamp(0, i16::from(max)),
            ));
        }
    }

    fn start(
        &mut self,
        song: &Song,
        channel: usize,
        pitch: i32,
        writes: &mut Vec<Write>,
    ) -> Result<(), &'static str> {
        let id = self.selected.ok_or("note has no selected instrument")?;
        self.stop(song, channel, writes);
        if self.patch != Some(id) || self.volume.is_none() {
            self.volume = Some(match &song.instruments[&id] {
                Instrument::Psg(psg) => psg.volume,
                Instrument::Tia(tia) | Instrument::Pokey(tia) => tia.volume,
                Instrument::Gb(gb) => gb.volume,
                Instrument::Lynx(lynx) => lynx.volume,
                Instrument::Ym2413(opll) => opll.volume,
                Instrument::Rhythm(drum) => drum.volume,
                _ => 127,
            });
        }
        self.patch = Some(id);
        self.active = true;
        self.key_on = true;
        self.base_pitch = pitch;
        self.vibrato_phase = 0;
        self.macro_steps = [0; 8];
        if let Instrument::Fm(fm) = &song.instruments[&id] {
            self.algorithm = fm.algorithm;
            self.feedback = fm.feedback;
            self.tl_override = [None; 4];
            self.levels = [None; 4];
            for (op, offset) in fm.operators.iter().zip(OP) {
                for (reg, value) in [
                    (0x30, (op.detune << 4) | op.multiplier),
                    (0x50, (op.rate_scale << 6) | op.attack),
                    (0x60, (u8::from(op.am) << 7) | op.decay),
                    (0x70, op.sustain_rate),
                    (0x80, (op.sustain_level << 4) | op.release),
                    (0x90, op.ssg_eg),
                ] {
                    writes.push(fm_write(channel, reg + offset, value));
                }
            }
            writes.push(fm_write(channel, 0xb4, 0xc0 | (fm.ams << 4) | fm.fms));
        }
        Ok(())
    }

    fn controls(
        &mut self,
        song: &Song,
        channel: usize,
        effects: &Effects,
        row_start: bool,
        writes: &mut Vec<Write>,
    ) {
        if let Some(value) = effects.last(0x10).filter(|_| row_start) {
            writes.push(fm_a(0x22, (value >> 1 & 8) | (value & 7)));
        }
        if let Some(value) = effects.last(0x11) {
            self.feedback = value;
        }
        if let Some(value) = effects.last(0x61) {
            self.algorithm = value;
        }
        for (index, tl) in (0x12..=0x15).zip(&mut self.tl_override) {
            if let Some(value) = effects.last(index) {
                *tl = Some(value);
            }
        }
        if self.sample(song).is_none()
            && (self.key_on && channel < 6
                || effects.last(0x11).is_some()
                || effects.last(0x61).is_some())
        {
            writes.push(fm_write(channel, 0xb0, self.feedback << 3 | self.algorithm));
        }
        if let Some(value) = effects.last(0x20).filter(|_| row_start) {
            self.noise_mode = (value & 1) << 2 | value >> 4;
        }
    }

    pub(super) fn emit(
        &mut self,
        song: &Song,
        channel: usize,
        split: bool,
        borrow: bool,
        writes: &mut Vec<Write>,
    ) {
        self.update_pitch(song);
        match self.instrument(song) {
            Some(Instrument::Fm(fm)) if self.active => {
                let pitch = fm_pitch(self.pitch_now, song.render_profile.mclk_hz());
                if self.last_pitch != Some(pitch) {
                    self.last_pitch = Some(pitch);
                    let [low, high] = pitch.to_le_bytes();
                    if split {
                        for reg in 0xa8..=0xaa {
                            writes.extend([fm_a(reg + 4, high), fm_a(reg, low)]);
                        }
                    }
                    writes.extend([fm_write(channel, 0xa4, high), fm_write(channel, 0xa0, low)]);
                }
                for (i, target) in MacroTarget::TL.into_iter().enumerate() {
                    let mut tl = self.tl_override[i]
                        .or_else(|| self.lane(song, target).map(byte))
                        .unwrap_or(fm.operators[i].tl);
                    if crate::FM_CARRIERS[usize::from(self.algorithm)] & (1 << i) != 0 {
                        tl = tl.saturating_add(127 - self.volume()).min(127);
                    }
                    if self.levels[i] != Some(tl) {
                        self.levels[i] = Some(tl);
                        writes.push(fm_write(channel, 0x40 + OP[i], tl));
                    }
                }
                if self.key_on {
                    writes.push(fm_a(0x28, 0xf0 | key_channel(channel)));
                }
            }
            _ if channel >= 6 => self.emit_psg(song, channel, borrow, writes),
            _ => {}
        }
        self.finish_tick(song);
    }

    pub(super) fn update_pitch(&mut self, song: &Song) {
        self.pitch_now = (self.base_pitch
            + self.pitch_offset
            + i32::from(self.lane(song, MacroTarget::Arp).unwrap_or(0)) * SEMITONE
            + i32::from(self.lane(song, MacroTarget::Pitch).unwrap_or(0)))
        .clamp(0, MAX_PITCH);
    }

    pub(super) fn key_consumed(&mut self) {
        self.key_on = false;
    }

    pub(super) fn finish_tick(&mut self, song: &Song) {
        self.key_on = false;
        if self.active {
            if let Some(lanes) = self.macros(song) {
                for (index, name) in MACROS.into_iter().enumerate() {
                    if let Some(lane) = lanes.get(&name) {
                        let step = self.macro_steps[index] + 1;
                        self.macro_steps[index] = if usize::from(step) < lane.values.len() {
                            step
                        } else {
                            lane.loop_start.unwrap_or(step - 1)
                        };
                    }
                }
            }
        }
    }

    fn emit_psg(&mut self, song: &Song, channel: usize, borrow: bool, writes: &mut Vec<Write>) {
        let index = u8::try_from(channel - 6).expect("PSG channel");
        if channel == 9 {
            let noise = self.noise(song);
            if self.last_noise.unwrap_or(0) != noise {
                self.last_noise = Some(noise);
                writes.push(Write::Psg(0xe0 | noise));
            }
        }
        let attenuation = if self.active {
            15 - self
                .lane(song, MacroTarget::Volume)
                .map_or(self.volume.unwrap_or(15), byte)
        } else {
            15
        };

        let tone =
            self.active && (channel < 8 || channel == 8 && !borrow || channel == 9 && borrow);
        if tone {
            let period = psg_period(self.pitch_now, song.render_profile.mclk_hz());
            if self.last_pitch != Some(period) {
                self.last_pitch = Some(period);
                let tone = index.min(2) << 5;
                let [low, _] = period.to_le_bytes();
                writes.extend([
                    Write::Psg(0x80 | tone | (low & 15)),
                    Write::Psg(u8::try_from(period >> 4).expect("6-bit period")),
                ]);
            }
        } else if channel >= 8 {
            self.last_pitch = None;
        }
        if self.levels[0].unwrap_or(15) != attenuation {
            self.levels[0] = Some(attenuation);
            writes.push(Write::Psg(0x90 | (index << 5) | attenuation));
        }
    }
}

fn byte(value: i16) -> u8 {
    u8::try_from(value).expect("validated byte")
}

fn key_channel(channel: usize) -> u8 {
    u8::try_from(channel + usize::from(channel >= 3)).expect("FM channel")
}

fn fm_write(channel: usize, reg: u8, value: u8) -> Write {
    Write::Fm {
        part: if channel < 3 {
            Opn2Part::A
        } else {
            Opn2Part::B
        },
        reg: reg + u8::try_from(channel % 3).expect("FM channel offset"),
        value,
    }
}
