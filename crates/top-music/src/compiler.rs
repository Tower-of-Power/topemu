// SPDX-License-Identifier: MPL-2.0
//! Engine v1 row traversal, effects and scheduling.
pub mod a7800;
mod expansion;
pub mod gb;
pub mod lynx;
pub mod neogeo;
pub mod ngcd;
pub mod ngp;
pub mod pokey;
pub mod sms;
pub mod tia;
mod voice;

use crate::driver::{self, DriverStream, Tick, Write};
use crate::{CHANNELS, Effect, Id, Row, Song, Subsong, System, format};
use std::collections::{BTreeMap, BTreeSet};
use top_sound_rig::{EventLog, MdWrite, Opn2Part, TimedWrite};
use voice::{Voice, pitch_ratio};

const MAX_ROWS: usize = 8192;
const MAX_TICKS: usize = 32_768;
const MAX_STROBES: usize = 2_000_000;

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct Options {
    /// Whole slots removed from each idle-68k field budget.
    pub host_reserve: usize,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Location {
    pub subsong: usize,
    pub order: usize,
    pub row: usize,
    pub tick: u8,
}

impl std::fmt::Display for Location {
    fn fmt(&self, out: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(
            out,
            "Subsong {:02X} · Order {:02X} · Row {:02X} · Tick {}",
            self.subsong.saturating_add(1),
            self.order,
            self.row,
            self.tick
        )
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Limit {
    PlainSlots,
    DacCompanions,
    DacSlots,
    Rows,
    Fields,
    Strobes,
    WaveRam,
    PcmRam,
    AdpcmBRom,
}

#[derive(Debug)]
pub enum Error {
    Target,
    InvalidSong {
        error: format::Error,
        at: Option<Location>,
    },
    Subsong(usize),
    Break {
        at: Location,
        order: usize,
        row: usize,
    },
    Voice {
        at: Location,
        channel: usize,
        reason: &'static str,
    },
    Budget {
        at: Location,
        limit: Limit,
        required: usize,
        available: usize,
    },
}

impl std::fmt::Display for Error {
    fn fmt(&self, out: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Target => out.write_str("unsupported target for this compiler"),
            Self::InvalidSong { error, at } => {
                if let Some(at) = at {
                    write!(out, "{at} · ")?;
                }
                error.fmt(out)
            }
            Self::Subsong(subsong) => write!(out, "subsong {subsong}: index out of range"),
            Self::Break { at, order, row } => {
                write!(out, "{at} · Break to missing row {order}:{row}")
            }
            Self::Voice {
                at,
                channel,
                reason,
            } => write!(out, "{at} · Channel {} · {reason}", channel + 1),
            Self::Budget {
                at,
                limit,
                required,
                available,
            } => {
                write!(
                    out,
                    "{at} · {limit:?} requires {required}, {available} available"
                )
            }
        }
    }
}

impl std::error::Error for Error {}

#[derive(Debug)]
pub struct Compiled {
    pub events: EventLog,
    pub driver: DriverStream,
    /// Location of each visited row and its first field in the compiled stream.
    pub rows: Vec<(Location, usize)>,
}

#[derive(Clone, Copy, Default, Eq, Ord, PartialEq, PartialOrd)]
struct State {
    voices: [Voice; CHANNELS],
    dac: bool,
    sample_phase: u64,
    split: bool,
    expansion: expansion::Voices,
}

#[derive(Clone, Copy, Eq, Ord, PartialEq, PartialOrd)]
struct Tempo {
    speed: u8,
    groove: Option<Id>,
    groove_step: usize,
}

struct Field {
    at: Location,
    writes: Vec<Write>,
    pcm: Option<Vec<u8>>,
}

#[derive(Default)]
struct RowControl {
    jump: Option<u8>,
    pattern_break: Option<u8>,
    timing: Option<Effect>,
}

impl RowControl {
    fn read(rows: &[&Row]) -> Self {
        let mut control = Self::default();
        for effect in rows.iter().flat_map(|row| row.effects.iter().flatten()) {
            match effect.command {
                9 | 0xF => control.timing = Some(*effect),
                0xB => control.jump = Some(effect.value),
                0xD => control.pattern_break = Some(effect.value),
                _ => {}
            }
        }
        control
    }

    fn speed(&self, state: &mut Tempo, sub: &Subsong) -> u8 {
        if let Some(effect) = self.timing {
            state.groove_step = 0;
            if effect.command == 9 {
                state.groove = Some(Id(effect.value));
            } else {
                state.speed = effect.value;
                state.groove = None;
            }
        }
        if let Some(groove) = state.groove {
            let speeds = &sub.grooves[&groove];
            let speed = speeds[state.groove_step];
            state.groove_step = (state.groove_step + 1) % speeds.len();
            speed
        } else {
            state.speed
        }
    }

    fn next(&self, at: Location, rows: usize) -> (usize, usize) {
        if self.jump.is_some() || self.pattern_break.is_some() {
            (
                self.jump.map_or(at.order + 1, usize::from),
                self.pattern_break.map_or(0, usize::from),
            )
        } else if at.row + 1 == rows {
            (at.order + 1, 0)
        } else {
            (at.order, at.row + 1)
        }
    }
}

fn slots(at: Location, limit: Limit, required: usize, available: usize) -> Result<(), Error> {
    if required > available {
        Err(Error::Budget {
            at,
            limit,
            required,
            available,
        })
    } else {
        Ok(())
    }
}

/// Compile one subsong from reset. Traversal stops at the end or the first
/// repeated row-entry state. The stream records the repeated field as a loop point.
///
/// # Errors
/// Returns diagnostics for invalid input, resource conflicts or budget violations.
///
/// # Panics
/// Panics if the driver projection produces duplicate event ordering keys.
pub fn compile(song: &Song, subsong: usize, options: Options) -> Result<Compiled, Error> {
    if song.target != System::Md {
        return Err(Error::Target);
    }
    let dac_slots =
        driver::capacity(song.render_profile, true).saturating_sub(options.host_reserve);
    let mut schedule = None;
    let mut extra = Vec::new();
    let (fields, row_starts, loop_tick) = traverse(
        song,
        subsong,
        State::default(),
        |state, mut at, speed, rows, fields| {
            let (base, expanded) = rows.split_at(CHANNELS);
            let base: &[&Row; CHANNELS] = base.try_into().expect("MD channel layout");
            let effects = std::array::from_fn(|ch| state.voices[ch].effects(base[ch]));
            if schedule.is_none() && !expanded.is_empty() {
                let initial = expansion::Schedule::new(song, at)?;
                extra.extend(initial.prelude());
                schedule = Some(initial);
            }
            for tick in 0..speed {
                at.tick = tick;
                slots(at, Limit::Fields, fields.len() + 1, MAX_TICKS)?;
                if let Some(schedule) = &mut schedule {
                    let field = song.render_profile.field_ticks();
                    let start = fields.len() as u64 * field;
                    let writes = schedule.field(
                        song,
                        &mut state.expansion,
                        expanded,
                        at,
                        start..start + field,
                    )?;
                    slots(at, Limit::Strobes, extra.len() + writes.len(), MAX_STROBES)?;
                    extra.extend(writes);
                }
                fields.push(state.field(song, base, &effects, at, dac_slots)?);
            }
            Ok(())
        },
    )?;

    let dac = fields.iter().any(|field| field.pcm.is_some());
    let available = driver::capacity(song.render_profile, dac).saturating_sub(options.host_reserve);
    let mut strobes = usize::from(dac) + extra.len();
    let ticks = fields
        .into_iter()
        .map(|field| field.schedule(dac, available, &mut strobes))
        .collect::<Result<_, _>>()?;
    let driver = DriverStream {
        profile: song.render_profile,
        dac,
        ticks,
        loop_tick,
    };
    let events = driver.event_log().expect("unique sequence per strobe");
    let events = if extra.is_empty() {
        events
    } else {
        EventLog::new(
            extra
                .into_iter()
                .enumerate()
                .map(|(seq, (tick, write)): (_, (u64, MdWrite))| TimedWrite {
                    tick,
                    seq: seq as u64,
                    write,
                })
                .chain(events.as_slice().iter().map(|event| TimedWrite {
                    seq: event.seq + MAX_STROBES as u64,
                    ..*event
                }))
                .collect(),
        )
        .expect("disjoint sequence ranges")
    };
    Ok(Compiled {
        events,
        driver,
        rows: row_starts,
    })
}

type Traversal<T> = (Vec<T>, Vec<(Location, usize)>, Option<usize>);

fn traverse<S: Copy + Ord, T>(
    song: &Song,
    subsong: usize,
    mut state: S,
    mut visit: impl FnMut(&mut S, Location, u8, &[&Row], &mut Vec<T>) -> Result<(), Error>,
) -> Result<Traversal<T>, Error> {
    format::validate_song(song).map_err(|error| {
        let at = error
            .row()
            .filter(|row| row.subsong == subsong)
            .and_then(|row| locate_invalid_row(&song.subsongs[subsong], row));
        Error::InvalidSong { error, at }
    })?;
    let sub = song.subsongs.get(subsong).ok_or(Error::Subsong(subsong))?;
    let mut at = Location {
        subsong,
        order: 0,
        row: 0,
        tick: 0,
    };
    let mut tempo = Tempo {
        speed: sub.speed,
        groove: None,
        groove_step: 0,
    };
    let mut visited = BTreeMap::new();
    let mut fields = Vec::new();
    let mut row_starts = Vec::new();
    let mut loop_tick = None;
    let blank = Row::default();

    while let Some(order) = sub.orders.get(at.order) {
        let patterns: Vec<_> = order
            .iter()
            .zip(&sub.patterns)
            .map(|(id, patterns)| &patterns[id])
            .collect();
        let length = patterns
            .iter()
            .map(|pattern| pattern.len())
            .max()
            .unwrap_or(0);
        if at.row >= length {
            return Err(Error::Break {
                at,
                order: at.order,
                row: at.row,
            });
        }
        let key = (at.order, at.row, state, tempo);
        if let Some(&field) = visited.get(&key) {
            loop_tick = Some(field);
            break;
        }
        slots(at, Limit::Rows, visited.len() + 1, MAX_ROWS)?;
        visited.insert(key, fields.len());
        row_starts.push((at, fields.len()));
        let rows: Vec<_> = patterns
            .iter()
            .map(|pattern| pattern.get(at.row).unwrap_or(&blank))
            .collect();
        let control = RowControl::read(&rows);
        let speed = control.speed(&mut tempo, sub);
        visit(&mut state, at, speed, &rows, &mut fields)?;
        (at.order, at.row) = control.next(at, length);
        at.tick = 0;
    }

    Ok((fields, row_starts, loop_tick))
}

// Validation runs before voice state exists. B/D traversal uses only row
// fields, so it can locate an invalid row without interpreting its effects.
fn locate_invalid_row(sub: &Subsong, invalid: format::RowLocation) -> Option<Location> {
    let mut at = Location {
        subsong: invalid.subsong,
        order: 0,
        row: 0,
        tick: 0,
    };
    let mut seen = BTreeSet::new();
    let empty = Row::default();
    while let Some(order) = sub.orders.get(at.order) {
        if !seen.insert((at.order, at.row)) {
            break;
        }
        let patterns: Vec<_> = order
            .iter()
            .zip(&sub.patterns)
            .map(|(id, patterns)| patterns.get(id))
            .collect();
        let length = patterns.iter().flatten().map(|rows| rows.len()).max()?;
        if at.row >= length {
            break;
        }
        if order.get(invalid.channel) == Some(&invalid.pattern) && at.row == invalid.row {
            return Some(at);
        }
        let rows: Vec<_> = patterns
            .iter()
            .map(|rows| rows.and_then(|rows| rows.get(at.row)).unwrap_or(&empty))
            .collect();
        (at.order, at.row) = RowControl::read(&rows).next(at, length);
    }
    None
}

impl Field {
    fn schedule(self, dac: bool, available: usize, strobes: &mut usize) -> Result<Tick, Error> {
        let count = self.writes.len();
        if dac {
            slots(self.at, Limit::DacSlots, 1, available)?;
            slots(
                self.at,
                Limit::DacCompanions,
                count,
                available.saturating_sub(driver::DAC_TAIL),
            )?;
        } else {
            slots(self.at, Limit::PlainSlots, count.max(1), available)?;
        }
        *strobes += self
            .writes
            .iter()
            .map(|write| match write {
                Write::Fm { .. } => {
                    if dac {
                        3
                    } else {
                        2
                    }
                }
                Write::Psg(_) => 1,
                Write::Idle => 0,
            })
            .sum::<usize>()
            + if dac { available } else { 0 };
        slots(self.at, Limit::Strobes, *strobes, MAX_STROBES)?;
        if dac {
            let mut writes = self.writes.into_iter();
            let pcm = self.pcm.unwrap_or_else(|| vec![128; available]);
            Ok(Tick::Dac(
                pcm.into_iter()
                    .map(|pcm| driver::DacSlot {
                        pcm,
                        companion: writes.next().unwrap_or(Write::Idle),
                    })
                    .collect(),
            ))
        } else {
            Ok(Tick::Plain(self.writes))
        }
    }
}

impl State {
    fn field(
        &mut self,
        song: &Song,
        rows: &[&Row; CHANNELS],
        effects: &[voice::Effects; CHANNELS],
        at: Location,
        dac_slots: usize,
    ) -> Result<Field, Error> {
        let mut writes = Vec::new();
        let mut first_pcm_slot = 0;
        if at.tick == 0 {
            if let Some(value) = effects[5].last(0x17) {
                let enabled = value != 0;
                if enabled != self.dac {
                    self.dac = enabled;
                    self.voices[5].stop(song, 5, &mut writes);
                    self.sample_phase = 0;
                    if self.dac {
                        writes.push(Write::Fm {
                            part: Opn2Part::B,
                            reg: 0xb6,
                            value: 0xc0,
                        });
                        writes.push(fm_a(0x2b, 0x80));
                        first_pcm_slot = writes.len();
                    } else {
                        writes.push(fm_a(0x2b, 0));
                    }
                }
            }
            if let Some(value) = effects[2].last(0x18) {
                let split = value != 0;
                if split != self.split {
                    self.split = split;
                    self.voices[2].invalidate_pitch();
                    writes.push(fm_a(0x27, value << 6));
                }
            }
        }
        let mut sample_trigger = false;
        for (channel, (voice, effect)) in self.voices.iter_mut().zip(effects).enumerate() {
            let trigger = voice
                .advance(song, rows[channel], effect, channel, at.tick, &mut writes)
                .map_err(|reason| Error::Voice {
                    at,
                    channel,
                    reason,
                })?;
            if channel == 5 {
                let sample = voice.sample(song).is_some();
                if voice.active() && sample != self.dac {
                    return Err(Error::Voice {
                        at,
                        channel,
                        reason: "FM6 note conflicts with the selected FM/DAC mode",
                    });
                }
                sample_trigger = trigger && sample;
            }
        }

        let borrow = self.voices[9].active() && self.voices[9].noise(song) & 3 == 3;
        if borrow && self.voices[8].active() {
            return Err(Error::Voice {
                at,
                channel: 8,
                reason: "PSG noise requires the tone-3 period",
            });
        }
        for (channel, voice) in self.voices.iter_mut().enumerate() {
            voice.emit(
                song,
                channel,
                channel == 2 && self.split,
                borrow,
                &mut writes,
            );
        }

        if sample_trigger {
            self.sample_phase = 0;
        }
        let pcm = if self.dac {
            Some(self.pcm(song, dac_slots, first_pcm_slot))
        } else {
            None
        };
        Ok(Field { at, writes, pcm })
    }

    fn pcm(&mut self, song: &Song, available: usize, first_pcm_slot: usize) -> Vec<u8> {
        let mut pcm = vec![128; available];
        let voice = &mut self.voices[5];
        let Some(instrument) = voice.sample(song).filter(|_| voice.active()) else {
            return pcm;
        };
        let sample = &song.samples[&instrument.sample];
        // Q24 nearest-neighbor source position. Keep a fixed rate across the
        // structural VBlank gap and preserve fractional phase on looping.
        let step = pitch_ratio(voice.pitch() - i32::from(instrument.root_note) * 256)
            * u64::from(sample.rate)
            * driver::timing::DAC_SLOT
            * driver::timing::MCLK_PER_T
            / song.render_profile.mclk_hz();
        let phase = &mut self.sample_phase;
        for dst in pcm.iter_mut().skip(first_pcm_slot) {
            let index = (*phase >> 24) as usize;
            let level = i32::from(sample.pcm[index]) - 128;
            *dst = u8::try_from(128 + level * i32::from(voice.volume()) / 127).expect("PCM byte");
            *phase += step;
            if let Some(bounds) = sample.loop_bounds {
                let start = u64::from(bounds.start) << 24;
                let end = u64::from(bounds.end) << 24;
                if *phase >= end {
                    *phase = start + (*phase - end) % (end - start);
                }
            } else if (*phase >> 24) as usize >= sample.pcm.len() {
                voice.finish_sample();
                self.sample_phase = 0;
                break;
            }
        }
        pcm
    }
}

// Keep W-1 in the physical duty range and raw W below the canonical
// reconstruction's signed wrap. At low rates this caps positive duty swing.
pub(crate) fn pwm_center(period: u16) -> u16 {
    (period / 2).min(1023) + 1
}

fn fm_a(reg: u8, value: u8) -> Write {
    Write::Fm {
        part: Opn2Part::A,
        reg,
        value,
    }
}
