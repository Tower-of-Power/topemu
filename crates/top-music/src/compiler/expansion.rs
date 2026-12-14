// SPDX-License-Identifier: MPL-2.0
//! Expansion samples and their timed RF5C164 and PWM writes.

use std::{collections::BTreeMap, ops::Range};
use top_sound_rig::{
    MdWrite,
    expansion::{PcmWrite, PwmPort},
};

use super::{Error, Limit, Location, pwm_center, slots, voice::pitch_ratio};
use crate::{CHANNELS, DEFAULT_PWM_RATE, Expansion, Id, Instrument, Note, Row, Song};

const RAM: usize = 0x1_0000;
const MARKERS: usize = 32;
const CD_REGISTER_TICKS: u64 = 5124;
const Q24: u64 = 1 << 24;
const SH_TICKS: u64 = 7;

#[derive(Clone, Copy, Default, Eq, Ord, PartialEq, PartialOrd)]
struct Voice {
    instrument: Option<Id>,
    sample: Option<Id>,
    position: u64,
    pitch_step: u64,
    volume: Option<u8>,
}

#[derive(Clone, Copy, Default, Eq, Ord, PartialEq, PartialOrd)]
pub(super) struct Voices([Voice; 8]);

#[derive(Default)]
pub(super) struct Schedule {
    wave: Vec<u8>,
    addresses: BTreeMap<Id, (u16, u16)>,
    pwm_period: u16,
    pwm_next: u64,
}

impl Schedule {
    pub(super) fn new(song: &Song, at: Location) -> Result<Self, Error> {
        let mut schedule = Self::default();
        match song.expansion {
            Expansion::MegaCd => {
                for sample in song
                    .instruments
                    .values()
                    .filter_map(|instrument| match instrument {
                        Instrument::Pcm(patch) => Some(patch.sample),
                        _ => None,
                    })
                {
                    if schedule.addresses.contains_key(&sample) {
                        continue;
                    }
                    let data = &song.samples[&sample];
                    let length = data
                        .loop_bounds
                        .map_or(data.pcm.len(), |bounds| bounds.end as usize);
                    let base = schedule.wave.len().next_multiple_of(256);
                    let limit = base + length + MARKERS;
                    slots(at, Limit::WaveRam, limit, RAM)?;
                    let loop_at = base
                        + data
                            .loop_bounds
                            .map_or(length, |bounds| bounds.start as usize);
                    schedule
                        .addresses
                        .insert(sample, (word(base), word(loop_at)));
                    schedule.wave.resize(base, 0x80);
                    schedule.wave.extend(data.pcm[..length].iter().map(|&byte| {
                        if byte >= 128 {
                            byte.min(254)
                        } else {
                            (128 - byte).min(127)
                        }
                    }));
                    // A step can move by up to 32 bytes. Pad so every path out
                    // of the sample fetches a marker, including fast pitches.
                    schedule.wave.resize(limit, 0xff);
                }
            }
            Expansion::X32 => {
                let rate = u64::from(song.pwm_rate.unwrap_or(DEFAULT_PWM_RATE));
                schedule.pwm_period = u16::try_from(
                    (song.render_profile.tick_hz() + (rate * SH_TICKS) / 2) / (rate * SH_TICKS),
                )
                .expect("validated PWM clock");
                schedule.pwm_next = u64::from(schedule.pwm_period) * SH_TICKS / 2;
            }
            Expansion::None => (),
        }
        Ok(schedule)
    }

    pub(super) fn prelude(&self) -> impl Iterator<Item = (u64, MdWrite)> + '_ {
        let wave = self.wave.iter().enumerate().map(|(address, &value)| {
            (
                0,
                MdWrite::Pcm(PcmWrite::Wave {
                    address: word(address),
                    value,
                }),
            )
        });
        let pwm = (self.pwm_period != 0)
            .then_some([
                (0, pwm(PwmPort::Cycle, self.pwm_period + 1)),
                (0, pwm(PwmPort::Control, 5)),
            ])
            .into_iter()
            .flatten();
        wave.chain(pwm)
    }

    pub(super) fn field(
        &mut self,
        song: &Song,
        state: &mut Voices,
        rows: &[&Row],
        at: Location,
        range: Range<u64>,
    ) -> Result<Vec<(u64, MdWrite)>, Error> {
        let mut events = Vec::new();
        let mut off = state.off();
        for (channel, (&row, voice)) in rows.iter().zip(&mut state.0).enumerate() {
            if at.tick == 0 {
                voice.instrument = row.instrument.or(voice.instrument);
            }
            let old_volume = voice.volume;
            let tick_of = |command| {
                row.effects
                    .iter()
                    .rev()
                    .flatten()
                    .find(|f| f.command == command)
                    .map(|f| f.value)
            };
            let trigger = at.tick == tick_of(0xed).unwrap_or(0);
            let note = if trigger { row.note } else { Note::Empty };
            if let Some(volume) = row.volume.filter(|_| at.tick == 0) {
                voice.volume = Some(volume);
            }
            let n = u8::try_from(channel).expect("eight expansion voices");
            let mask = 1 << n;
            if let Note::Pitch(pitch) = note {
                let (Instrument::Pcm(patch) | Instrument::Pwm(patch)) = voice
                    .instrument
                    .and_then(|id| song.instruments.get(&id))
                    .ok_or(Error::Voice {
                        at,
                        channel: CHANNELS + channel,
                        reason: "note has no selected instrument",
                    })?
                else {
                    unreachable!("validated expansion instrument")
                };
                if row.volume.is_none() && voice.sample != Some(patch.sample) {
                    voice.volume = None;
                }
                voice.sample = Some(patch.sample);
                voice.position = 0;
                let sample = &song.samples[&patch.sample];
                voice.pitch_step =
                    pitch_ratio((i32::from(pitch) - i32::from(patch.root_note)) * 256)
                        * u64::from(sample.rate);
                if song.expansion == Expansion::MegaCd {
                    let step = (u128::from(voice.pitch_step) * 384 * 2048)
                        .div_ceil(u128::from(Q24) * 12_500_000);
                    let step = u16::try_from(step).map_err(|_| Error::Voice {
                        at,
                        channel: CHANNELS + channel,
                        reason: "pitch exceeds the RF5C164 address step",
                    })?;
                    let (base, loop_at) = self.addresses[&patch.sample];
                    let [step_lo, step_hi] = step.to_le_bytes();
                    let [loop_lo, loop_hi] = loop_at.to_le_bytes();
                    off |= mask;
                    events.extend([
                        reg(8, off),
                        reg(7, 0xc0 | n),
                        reg(0, voice.volume.unwrap_or(255)),
                        reg(1, 0xff),
                        reg(2, step_lo),
                        reg(3, step_hi),
                        reg(4, loop_lo),
                        reg(5, loop_hi),
                        reg(6, base.to_be_bytes()[0]),
                    ]);
                    off &= !mask;
                    events.push(reg(8, off));
                }
            } else if song.expansion == Expansion::MegaCd
                && voice.sample.is_some()
                && voice.volume != old_volume
            {
                events.extend([reg(7, 0xc0 | n), reg(0, voice.volume.unwrap_or(255))]);
            }
            if note == Note::Off || tick_of(0xec) == Some(at.tick) {
                voice.sample = None;
                voice.position = 0;
                voice.pitch_step = 0;
                if song.expansion == Expansion::MegaCd && off & mask == 0 {
                    off |= mask;
                    events.push(reg(8, off));
                }
            }
        }
        if song.expansion == Expansion::MegaCd {
            return Ok(events
                .into_iter()
                .enumerate()
                .map(|(i, event)| (range.start + (i as u64 + 1) * CD_REGISTER_TICKS, event))
                .collect());
        }
        Ok(self.pwm_field(song, state, range.end))
    }

    fn pwm_field(&mut self, song: &Song, state: &mut Voices, end: u64) -> Vec<(u64, MdWrite)> {
        let period = u64::from(self.pwm_period) * SH_TICKS;
        let hz = song.render_profile.tick_hz();
        let center = pwm_center(self.pwm_period);
        let mut events = Vec::new();
        while self.pwm_next < end {
            let at = self.pwm_next;
            let [left, right] = core::array::from_fn(|i| state.0[i].pwm(song, period, hz, center));
            if left == right {
                events.push((at, pwm(PwmPort::Mono, left)));
            } else {
                events.extend([
                    (at, pwm(PwmPort::Left, left)),
                    (at, pwm(PwmPort::Right, right)),
                ]);
            }
            self.pwm_next += period;
        }
        events
    }
}

impl Voices {
    fn off(self) -> u8 {
        self.0.iter().enumerate().fold(0, |mask, (n, voice)| {
            mask | (u8::from(voice.sample.is_none()) << n)
        })
    }
}

impl Voice {
    fn pwm(&mut self, song: &Song, period: u64, hz: u64, center: u16) -> u16 {
        let Some(id) = self.sample else { return center };
        let sample = &song.samples[&id];
        let index = usize::try_from(self.position / Q24).expect("sample index");
        let value = i32::from(sample.pcm[index]) - 128;
        let center = i32::from(center);
        let output =
            center + value * (center - 1) * i32::from(self.volume.unwrap_or(15)) / (128 * 15);
        self.position +=
            u64::try_from(u128::from(self.pitch_step) * u128::from(period) / u128::from(hz))
                .expect("bounded pitch step");
        if let Some(bounds) = sample.loop_bounds {
            let end = u64::from(bounds.end) * Q24;
            let start = u64::from(bounds.start) * Q24;
            if self.position >= end {
                self.position = start + (self.position - end) % (end - start);
            }
        } else if self.position / Q24 >= sample.pcm.len() as u64 {
            self.sample = None;
            self.position = 0;
        }
        u16::try_from(output).expect("positive PWM width")
    }
}

fn word(value: usize) -> u16 {
    u16::try_from(value).expect("wave RAM address")
}

fn reg(reg: u8, value: u8) -> MdWrite {
    MdWrite::Pcm(PcmWrite::Register { reg, value })
}

fn pwm(port: PwmPort, value: u16) -> MdWrite {
    MdWrite::Pwm { port, value }
}
