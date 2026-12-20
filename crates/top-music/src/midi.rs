// SPDX-License-Identifier: MPL-2.0
//! Standard MIDI File (SMF) 1.0 export and import for tracker songs.
//!
//! # Overview
//!
//! SMF 1.0 (Standard MIDI File 1.0, MIDI Manufacturers Association) is a
//! chunked big-endian container: an `MThd` header followed by `MTrk`
//! chunks of delta-timed events. This module converts between that
//! neutral interchange form and `TopEmu` tracker songs without any
//! floating-point arithmetic.
//!
//! # Timing mapping
//!
//! Export writes Format 1 with `PPQN = 480` and defines one quarter
//! note as 24 `VBlank` fields (four rows at the nominal speed of 6), so
//! one `VBlank` field is exactly 20 `MIDI` ticks. Row `f` of the rendered
//! arrangement therefore lands at MIDI tick `f * 20` with no rounding
//! drift, regardless of speed (`Fxx`), groove (`09xx`), note delay
//! (`EDxx`), note cut (`ECxx`) or arrangement jumps (`Bxx`/`Dxx`).
//! The initial tempo meta event (`FF 51 03`, microseconds per quarter
//! note) is derived from the song's render profile with exact integer
//! math: `us_per_qn = (24 * field_ticks * 1_000_000 + tick_hz / 2) /
//! tick_hz`, where `field_ticks` and `tick_hz` come from
//! [`RenderProfile`].
//!
//! Import converts ticks to microseconds through the tempo map (the
//! SMF default of 500,000 µs per quarter note applies before the first
//! tempo event), then to `VBlank` fields with nearest-tick rounding
//! `(2 * us * tick_hz + field_ticks * 1_000_000) /
//! (2 * field_ticks * 1_000_000)`, then to `(row, sub_tick)` through
//! the requested import speed.
//!
//! # Pitch mapping
//!
//! Tracker pitch `Note::Pitch(p)` (`0..=119`, `C-0 = 0`, `A-4 = 57`)
//! maps to MIDI note `p + 12` (`C-0 = 12`, `C-4 = 60`, `A-4 = 69`,
//! `G-9 = 127`). Tracker pitches `116..=119` exceed MIDI note 127 and
//! are rejected on export with [`Error::PitchOutOfRange`] when reached
//! during playback (rows skipped because `EDxx >= speed` or unreachable
//! rows are not evaluated, matching engine semantics). On import,
//! MIDI notes below 12 clamp to tracker pitch 0 and are counted in
//! [`ImportReport::notes_clamped_pitch`].
//!
//! # Channel mapping
//!
//! Track 0 is the conductor track: optional track name from
//! `ext.metadata.title`, the initial tempo, optional `loopStart` /
//! `loopEnd` text markers (`FF 06`) when the subsong loops, and the
//! end-of-track meta event. One further track per target/expansion
//! channel follows, named with the channel name from
//! [`Song::channel_names`], terminated by `FF 2F 00`.
//!
//! Melodic tracker channels take MIDI channels `0..=15` in order,
//! skipping channel 9; on layouts with more than 15 melodic channels
//! (such as Mega CD with 17 melodic channels) tracks past 15 wrap
//! across the 15 melodic MIDI channels while keeping separate `MTrk`
//! chunks. Percussion tracker channels (MD/SMS-family noise and the
//! five SMS-FM rhythm voices) use MIDI channel 9, the conventional
//! percussion channel, so their notes keep their tracker pitches.
//!
//! # Velocity scaling
//!
//! Channel volume `0..=vol_max` (`vol_max = 127` for MD FM/DAC, 255 for
//! Mega CD PCM, 15 elsewhere) scales to MIDI velocity `1..=127` on export
//! and back on import with the integer formulas in the code below. When
//! a row has no volume, the selected instrument's default volume (or the
//! channel maximum for FM/DAC/PCM/PWM) applies.
//!
//! # Caveats
//!
//! - Export loop detection keys on arrangement and tempo entry state
//!   `(order, row, speed, groove, groove_step)` rather than full chip
//!   voice, macro or slide state. Expanded loop passes are subject to the
//!   same 8,192-row / 32,768-field traversal caps.
//! - Export assigns GM program numbers matching instrument IDs `0..=127`
//!   and remaps IDs `128..=255` onto remaining unused `0..=127` slots in
//!   ascending ID order; if more than 128 distinct instruments are used,
//!   program changes for overflow instruments are omitted.
//! - Import reads only track name (`FF 03`) and tempo (`FF 51`) meta
//!   events and ignores loop markers (`FF 06`) and program changes
//!   (`0xC0`), so exported looping songs re-import as linear
//!   arrangements.
//! - Import is lossy by design: tracker playback is monophonic per
//!   channel, so simultaneous notes are spread over free compatible
//!   channels and overflow is reported, not preserved.
//! - Only Format 0 and Format 1 files are accepted; Format 2, SMPTE
//!   divisions and oversized or truncated inputs are rejected.
//! - Effects other than `EDxx`/`ECxx` timing are not represented in
//!   SMF; they are silently absent from the exported file.
//!
//! # References
//!
//! - Standard MIDI File 1.0 specification, MIDI Manufacturers
//!   Association (public SMF 1.0 document): `MThd`/`MTrk` chunks,
//!   variable-length quantities, running status and meta events.
//! - `TopEmu` `docs/specs/music/engine.md` (tracker time, effects and
//!   traversal limits) and `docs/specs/music/topsong-format.md`
//!   (song model, pitch and volume ranges).

use crate::{
    ENGINE, Effect, Expansion, FmInstrument, GB_DEFAULT_WAVE, GbInstrument, Id, Instrument, Layout,
    Note, Operator, PsgInstrument, RenderProfile, RhythmInstrument, Row, SCHEMA, Song, System,
    TiaInstrument, Ym2413Instrument, format,
};
use std::collections::BTreeMap;
use std::fmt;

pub const PPQN: u16 = 480;
const TICKS_PER_FIELD: u64 = 20;
const MAX_INPUT: usize = 16 * 1024 * 1024;
const MAX_ROWS: usize = 8_192;
const MAX_FIELDS: u64 = 32_768;
const DEFAULT_TEMPO_US: u32 = 500_000;

/// Options for [`export_smf`].
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct ExportOptions {
    /// Maximum number of loop passes to emit when a song loops
    /// (default: 1, i.e. intro plus one loop body). Must be at least 1.
    pub loops: u8,
}

impl Default for ExportOptions {
    fn default() -> Self {
        Self { loops: 1 }
    }
}

/// Options for [`import_smf`].
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct ImportOptions {
    pub target: System,
    pub render_profile: RenderProfile,
    /// Ticks per row for the imported subsong, `1..=255`.
    pub speed: u8,
    /// Rows per pattern in the imported subsong, `1..=256`.
    pub rows_per_pattern: u16,
    /// When true, emit `EDxx` for sub-row offsets `1..speed`.
    pub quantize_delays: bool,
}

impl Default for ImportOptions {
    fn default() -> Self {
        Self {
            target: System::Md,
            render_profile: RenderProfile::Ntsc,
            speed: 6,
            rows_per_pattern: 64,
            quantize_delays: false,
        }
    }
}

/// Counters describing what an import dropped, clamped or truncated.
#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct ImportReport {
    pub notes_imported: usize,
    pub notes_dropped_polyphony: usize,
    pub notes_clamped_pitch: usize,
    pub truncated_orders: bool,
    pub tracks_read: usize,
}

/// The imported song plus its [`ImportReport`]. The song always passes
/// [`format::validate_song`].
#[derive(Clone, Debug, PartialEq)]
pub struct ImportResult {
    pub song: Song,
    pub report: ImportReport,
}

/// Errors returned by SMF export and import.
#[derive(Debug)]
pub enum Error {
    InvalidSong(format::Error),
    SubsongOutOfRange,
    InvalidLoops,
    /// A tracker pitch above 115 has no MIDI note (export only).
    PitchOutOfRange,
    InvalidTempo,
    BreakOutOfRange {
        order: usize,
        row: usize,
    },
    TraversalLimit,
    InvalidOptions(&'static str),
    TooLarge,
    BadHeader,
    UnsupportedFormat(u16),
    SmpteTimebase,
    ZeroDivision,
    Truncated,
    TrackCountMismatch,
    InvalidVlq,
    MissingRunningStatus,
    InvalidData,
}

impl fmt::Display for Error {
    fn fmt(&self, out: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::InvalidSong(error) => write!(out, "invalid song: {error}"),
            Self::SubsongOutOfRange => out.write_str("subsong out of range"),
            Self::InvalidLoops => out.write_str("ExportOptions.loops must be at least 1"),
            Self::PitchOutOfRange => out.write_str("tracker pitch above 115 exceeds MIDI note 127"),
            Self::InvalidTempo => out.write_str("initial tempo does not fit 24 bits"),
            Self::BreakOutOfRange { order, row } => {
                write!(out, "arrangement break to missing order {order} row {row}")
            }
            Self::TraversalLimit => out.write_str("arrangement traversal limit exceeded"),
            Self::InvalidOptions(reason) => write!(out, "invalid import options: {reason}"),
            Self::TooLarge => out.write_str("MIDI input exceeds 16 MiB"),
            Self::BadHeader => out.write_str("missing or malformed MThd header"),
            Self::UnsupportedFormat(format) => {
                write!(out, "unsupported SMF format {format} (only 0 and 1)")
            }
            Self::SmpteTimebase => out.write_str("SMPTE timebase is not supported"),
            Self::ZeroDivision => out.write_str("division (PPQN) must be nonzero"),
            Self::Truncated => out.write_str("truncated SMF chunk or event"),
            Self::TrackCountMismatch => out.write_str("SMF track count does not match MThd header"),
            Self::InvalidVlq => out.write_str("invalid variable-length quantity"),
            Self::MissingRunningStatus => out.write_str("data byte before any running status byte"),
            Self::InvalidData => out.write_str("invalid MIDI data byte"),
        }
    }
}

impl std::error::Error for Error {}

// ---------------------------------------------------------------------
// Shared helpers
// ---------------------------------------------------------------------

const MELODIC_MIDI: [u8; 15] = [0, 1, 2, 3, 4, 5, 6, 7, 8, 10, 11, 12, 13, 14, 15];

fn scale_volume_to_midi(volume: u8, vol_max: u8) -> u8 {
    let max = u32::from(vol_max.max(1));
    let scaled = (u32::from(volume) * 127 + max / 2) / max;
    u8::try_from(scaled).unwrap_or(127).clamp(1, 127)
}

fn scale_midi_to_volume(velocity: u8, vol_max: u8) -> u8 {
    let scaled = (u32::from(velocity.min(127)) * u32::from(vol_max) + 63) / 127;
    u8::try_from(scaled).unwrap_or(vol_max).min(vol_max)
}

/// The MIDI channel for a tracker channel: percussion channels take
/// channel 9, melodic channels take the remaining 15 channels in order
/// (wrapping only when a layout exceeds 15 melodic channels).
fn midi_channel(layout: Layout, channel: usize) -> u8 {
    if is_percussion_channel(layout.target, channel) {
        return 9;
    }
    let mut melodic = 0usize;
    for ch in 0..channel {
        if !is_percussion_channel(layout.target, ch) {
            melodic += 1;
        }
    }
    MELODIC_MIDI[melodic % MELODIC_MIDI.len()]
}

fn is_percussion_channel(target: System, channel: usize) -> bool {
    if channel >= target.channel_names().len() {
        return false;
    }
    match target {
        System::Md => channel == 9,
        System::Sms | System::Gg | System::Sg1000 | System::SmsFm => channel == 3,
        System::SmsFmRhythm => channel == 3 || channel >= 10,
        System::Ngcd | System::NeoGeo => channel >= 7,
        System::A2600 | System::Ngp => false,
        System::Gb => channel == 3,
    }
}

fn instrument_programs(song: &Song) -> BTreeMap<Id, u8> {
    let mut programs = BTreeMap::new();
    let mut used = [false; 128];
    for &id in song.instruments.keys() {
        if id.0 <= 127 {
            programs.insert(id, id.0);
            used[usize::from(id.0)] = true;
        }
    }
    let mut next_free = 0u8;
    for &id in song.instruments.keys() {
        if id.0 >= 128 {
            while usize::from(next_free) < used.len() && used[usize::from(next_free)] {
                next_free += 1;
            }
            if usize::from(next_free) < used.len() {
                used[usize::from(next_free)] = true;
                programs.insert(id, next_free);
                next_free += 1;
            }
        }
    }
    programs
}

fn melodic_channels(target: System) -> Vec<usize> {
    (0..target.channel_names().len())
        .filter(|&ch| !is_percussion_channel(target, ch))
        .collect()
}

fn percussion_channels(target: System) -> Vec<usize> {
    (0..target.channel_names().len())
        .filter(|&ch| is_percussion_channel(target, ch))
        .collect()
}

fn u32_len(length: usize) -> u32 {
    u32::try_from(length).unwrap_or(u32::MAX)
}

fn pattern_id(order: usize) -> Id {
    Id(u8::try_from(order).unwrap_or(255))
}

fn write_vlq(out: &mut Vec<u8>, mut value: u32) {
    let mut bytes = [0u8; 4];
    let mut count = 0;
    loop {
        bytes[3 - count] = (value & 0x7F) as u8;
        value >>= 7;
        count += 1;
        if value == 0 {
            break;
        }
    }
    for (index, byte) in bytes[4 - count..].iter().enumerate() {
        let last = index + 1 == count;
        out.push(if last { *byte } else { byte | 0x80 });
    }
}

fn instrument_default_volume(instrument: &Instrument, vol_max: u8) -> u8 {
    match instrument {
        Instrument::Fm(_)
        | Instrument::Dac(_)
        | Instrument::Pcm(_)
        | Instrument::Pwm(_)
        | Instrument::AdpcmA(_)
        | Instrument::AdpcmB(_) => vol_max,
        Instrument::Psg(psg) => psg.volume.min(vol_max),
        Instrument::Ym2413(opll) => opll.volume.min(vol_max),
        Instrument::Rhythm(rhythm) => rhythm.volume.min(vol_max),
        Instrument::Tia(tia) => tia.volume.min(vol_max),
        Instrument::Gb(gb) => gb.volume.min(vol_max),
    }
}

fn last_effect(rows: &[Row], channel: usize, command: u8) -> Option<u8> {
    rows[channel]
        .effects
        .iter()
        .flatten()
        .filter(|effect| effect.command == command)
        .map(|effect| effect.value)
        .next_back()
}

// ---------------------------------------------------------------------
// Export
// ---------------------------------------------------------------------

#[derive(Clone, Copy, Eq, Ord, PartialEq, PartialOrd)]
struct TempoState {
    speed: u8,
    groove: Option<Id>,
    groove_step: usize,
}

#[derive(Default)]
struct RowControl {
    jump: Option<u8>,
    pattern_break: Option<u8>,
    timing: Option<Effect>,
}

impl RowControl {
    fn read(rows: &[Row]) -> Self {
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

    fn speed(&self, state: &mut TempoState, grooves: &BTreeMap<Id, Vec<u8>>) -> u8 {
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
            let speeds = &grooves[&groove];
            let speed = speeds[state.groove_step];
            state.groove_step = (state.groove_step + 1) % speeds.len();
            speed
        } else {
            state.speed
        }
    }

    fn next(&self, order: usize, row: usize, rows: usize) -> (usize, usize) {
        if self.jump.is_some() || self.pattern_break.is_some() {
            (
                self.jump.map_or(order + 1, usize::from),
                self.pattern_break.map_or(0, usize::from),
            )
        } else if row + 1 == rows {
            (order + 1, 0)
        } else {
            (order, row + 1)
        }
    }
}

struct VisitedRow {
    field: u64,
    speed: u8,
    rows: Vec<Row>,
}

/// Export one subsong as an SMF 1.0 Format 1 file.
///
/// # Errors
/// Returns an error for an invalid song, an out-of-range subsong,
/// `loops == 0`, tracker pitches above 115, a tempo outside 24 bits,
/// an arrangement break into a missing row, or traversal-limit
/// overflow (8,192 row entries / 32,768 fields, including expanded loop
/// passes).
#[allow(clippy::too_many_lines)]
pub fn export_smf(song: &Song, subsong: usize, options: ExportOptions) -> Result<Vec<u8>, Error> {
    format::validate_song(song).map_err(Error::InvalidSong)?;
    let sub = song.subsongs.get(subsong).ok_or(Error::SubsongOutOfRange)?;
    if options.loops == 0 {
        return Err(Error::InvalidLoops);
    }
    let tempo_us = initial_tempo_us(song.render_profile)?;

    // Deterministic arrangement walk with loop detection keyed on
    // arrangement and tempo entry state `(order, row, speed, groove,
    // groove_step)` (not full voice/macro/slide state).
    let layout = song.layout();
    let channels = layout.channel_names().len();
    let program_map = instrument_programs(song);
    let blank = Row::default();
    let mut tempo = TempoState {
        speed: sub.speed,
        groove: None,
        groove_step: 0,
    };
    let mut visited: BTreeMap<(usize, usize, TempoState), usize> = BTreeMap::new();
    let mut rows: Vec<VisitedRow> = Vec::new();
    let mut loop_row: Option<usize> = None;
    let mut order = 0usize;
    let mut row = 0usize;
    let mut field: u64 = 0;
    while let Some(order_ids) = sub.orders.get(order) {
        let patterns: Vec<&Vec<Row>> = order_ids
            .iter()
            .zip(&sub.patterns)
            .map(|(id, patterns)| &patterns[id])
            .collect();
        let length = patterns
            .iter()
            .map(|pattern| pattern.len())
            .max()
            .unwrap_or(0);
        if row >= length {
            return Err(Error::BreakOutOfRange { order, row });
        }
        let key = (order, row, tempo);
        if let Some(&index) = visited.get(&key) {
            loop_row = Some(index);
            break;
        }
        if rows.len() >= MAX_ROWS {
            return Err(Error::TraversalLimit);
        }
        visited.insert(key, rows.len());
        let current: Vec<Row> = patterns
            .iter()
            .map(|pattern| pattern.get(row).unwrap_or(&blank).clone())
            .collect();
        let control = RowControl::read(&current);
        let speed = control.speed(&mut tempo, &sub.grooves);
        if field + u64::from(speed) > MAX_FIELDS {
            return Err(Error::TraversalLimit);
        }
        rows.push(VisitedRow {
            field,
            speed,
            rows: current,
        });
        field += u64::from(speed);
        (order, row) = control.next(order, row, length);
    }

    // Expanded timeline: intro once, then the loop body `loops` times.
    let mut timeline: Vec<(u64, usize)> = Vec::new(); // (field start, visited index)
    let (loop_start_field, total_fields) = if let Some(index) = loop_row {
        let loop_start = rows[index].field;
        let loop_len = field - loop_start;
        let body_rows = rows.len() - index;
        let expanded_rows =
            index.saturating_add(usize::from(options.loops).saturating_mul(body_rows));
        let total = loop_start.saturating_add(u64::from(options.loops).saturating_mul(loop_len));
        if expanded_rows > MAX_ROWS || total > MAX_FIELDS {
            return Err(Error::TraversalLimit);
        }
        for (i, entry) in rows.iter().enumerate().take(index) {
            timeline.push((entry.field, i));
        }
        for pass in 0..u64::from(options.loops) {
            let base = loop_start + pass * loop_len;
            for (i, entry) in rows.iter().enumerate().skip(index) {
                timeline.push((base + (entry.field - loop_start), i));
            }
        }
        (Some(loop_start), total)
    } else {
        for (i, entry) in rows.iter().enumerate() {
            timeline.push((entry.field, i));
        }
        (None, field)
    };
    let total_tick = total_fields * TICKS_PER_FIELD;

    // Conductor track.
    let mut conductor: Vec<(u64, u64, Vec<u8>)> = Vec::new();
    let mut seq = 0u64;
    if let Some(title) = song_title(song) {
        let mut event = vec![0xFF, 0x03];
        write_vlq(&mut event, u32_len(title.len()));
        event.extend_from_slice(&title);
        conductor.push((0, seq, event));
        seq += 1;
    }
    conductor.push((
        0,
        seq,
        vec![
            0xFF,
            0x51,
            0x03,
            tempo_us.to_be_bytes()[1],
            tempo_us.to_be_bytes()[2],
            tempo_us.to_be_bytes()[3],
        ],
    ));
    seq += 1;
    if let Some(start_field) = loop_start_field {
        let start_tick = start_field * TICKS_PER_FIELD;
        let body_fields = field - start_field;
        conductor.push((start_tick, seq, text_marker(b"loopStart")));
        seq += 1;
        conductor.push((
            start_tick + body_fields * TICKS_PER_FIELD,
            seq,
            text_marker(b"loopEnd"),
        ));
    }

    let mut tracks: Vec<Vec<u8>> = Vec::new();
    tracks.push(build_track(&conductor, total_tick));
    for channel in 0..channels {
        let mut events: Vec<(u64, u64, Vec<u8>)> = Vec::new();
        let mut channel_seq = 0u64;
        let midi_ch = midi_channel(layout, channel);
        let vol_max = layout.volume_max(channel);
        let mut active: Option<u8> = None;
        let mut current_instrument: Option<Id> = None;
        let mut current_volume: Option<u8> = None;
        for &(row_field, index) in &timeline {
            let visited_row = &rows[index];
            let row = &visited_row.rows[channel];
            let speed = visited_row.speed;
            let delay = last_effect(&visited_row.rows, channel, 0xED).unwrap_or(0);
            let cut = last_effect(&visited_row.rows, channel, 0xEC).filter(|&tick| tick < speed);
            // Sub-actions in tick order; a cut at the delay tick runs
            // after the delayed fields, as in the engine.
            let mut actions: Vec<(u8, u8)> = Vec::new(); // (tick, kind) kind 0 = due, 1 = cut
            if delay < speed {
                actions.push((delay, 0));
            }
            if let Some(tick) = cut {
                actions.push((tick, 1));
            }
            actions.sort_unstable();
            for (sub_tick, kind) in actions {
                let at = (row_field + u64::from(sub_tick)) * TICKS_PER_FIELD;
                if kind == 1 {
                    if let Some(pitch) = active.take() {
                        events.push((at, channel_seq, vec![0x80 | midi_ch, pitch, 64]));
                        channel_seq += 1;
                    }
                    continue;
                }
                if let Some(id) = row.instrument {
                    if current_instrument != Some(id) {
                        current_instrument = Some(id);
                        if let Some(&program) = program_map.get(&id) {
                            events.push((at, channel_seq, vec![0xC0 | midi_ch, program]));
                            channel_seq += 1;
                        }
                        if row.volume.is_none() {
                            if let Some(instrument) = song.instruments.get(&id) {
                                current_volume =
                                    Some(instrument_default_volume(instrument, vol_max));
                            }
                        }
                    }
                }
                if let Some(volume) = row.volume {
                    current_volume = Some(volume);
                }
                match row.note {
                    Note::Pitch(pitch) => {
                        if pitch > 115 {
                            return Err(Error::PitchOutOfRange);
                        }
                        let midi_pitch = pitch + 12;
                        if let Some(old) = active.take() {
                            events.push((at, channel_seq, vec![0x80 | midi_ch, old, 64]));
                            channel_seq += 1;
                        }
                        let raw_volume = row.volume.or(current_volume).unwrap_or(vol_max);
                        let velocity = scale_volume_to_midi(raw_volume, vol_max);
                        events.push((at, channel_seq, vec![0x90 | midi_ch, midi_pitch, velocity]));
                        channel_seq += 1;
                        active = Some(midi_pitch);
                    }
                    Note::Off => {
                        if let Some(old) = active.take() {
                            events.push((at, channel_seq, vec![0x80 | midi_ch, old, 64]));
                            channel_seq += 1;
                        }
                    }
                    Note::Empty => {}
                }
            }
        }
        if let Some(pitch) = active.take() {
            events.push((total_tick, channel_seq, vec![0x80 | midi_ch, pitch, 64]));
        }
        let mut named: Vec<(u64, u64, Vec<u8>)> = Vec::new();
        let mut name = Vec::new();
        name.push(0xFF);
        name.push(0x03);
        let channel_name = layout.channel_names()[channel].as_bytes();
        write_vlq(&mut name, u32_len(channel_name.len()));
        name.extend_from_slice(channel_name);
        named.push((0, 0, name));
        named.extend(events);
        tracks.push(build_track(&named, total_tick));
    }

    let mut out = Vec::new();
    out.extend_from_slice(b"MThd");
    out.extend_from_slice(&6u32.to_be_bytes());
    out.extend_from_slice(&1u16.to_be_bytes());
    out.extend_from_slice(
        &u16::try_from(tracks.len())
            .unwrap_or(u16::MAX)
            .to_be_bytes(),
    );
    out.extend_from_slice(&PPQN.to_be_bytes());
    for track in &tracks {
        out.extend_from_slice(b"MTrk");
        out.extend_from_slice(&u32_len(track.len()).to_be_bytes());
        out.extend_from_slice(track);
    }
    Ok(out)
}

fn initial_tempo_us(profile: RenderProfile) -> Result<u32, Error> {
    let tick_hz = u128::from(profile.tick_hz());
    let field_ticks = u128::from(profile.field_ticks());
    let us_per_qn = (24 * field_ticks * 1_000_000 + tick_hz / 2) / tick_hz;
    u32::try_from(us_per_qn)
        .ok()
        .filter(|&us| (1..=0x00FF_FFFF).contains(&us))
        .ok_or(Error::InvalidTempo)
}

fn song_title(song: &Song) -> Option<Vec<u8>> {
    let metadata = song.ext.get("metadata")?.as_table()?;
    let title = metadata.get("title")?.as_str()?;
    let bytes: Vec<u8> = title.bytes().take_while(|&byte| byte != 0).collect();
    (!bytes.is_empty()).then_some(bytes)
}

fn text_marker(text: &[u8]) -> Vec<u8> {
    let mut event = vec![0xFF, 0x06];
    write_vlq(&mut event, u32_len(text.len()));
    event.extend_from_slice(text);
    event
}

/// Serialize sorted `(tick, seq, payload)` events with delta times and
/// a final `FF 2F 00` end-of-track at `total_tick`.
fn build_track(events: &[(u64, u64, Vec<u8>)], total_tick: u64) -> Vec<u8> {
    let mut sorted: Vec<&(u64, u64, Vec<u8>)> = events.iter().collect();
    sorted.sort_by_key(|event| (event.0, event.1));
    let mut out = Vec::new();
    let mut last = 0u64;
    for (tick, _, payload) in &sorted {
        write_vlq(&mut out, u32::try_from(*tick - last).unwrap_or(u32::MAX));
        out.extend_from_slice(payload);
        last = *tick;
    }
    write_vlq(
        &mut out,
        u32::try_from(total_tick - last).unwrap_or(u32::MAX),
    );
    out.extend_from_slice(&[0xFF, 0x2F, 0x00]);
    out
}

// ---------------------------------------------------------------------
// Import
// ---------------------------------------------------------------------

#[derive(Clone, Copy)]
struct RawNote {
    start_tick: u64,
    end_tick: u64,
    pitch: u8,
    velocity: u8,
    midi_channel: u8,
    track: usize,
    seq: usize,
}

#[derive(Clone, Copy)]
struct TempoEvent {
    tick: u64,
    us_per_qn: u32,
    seq: usize,
}

struct ParsedSmf {
    notes: Vec<RawNote>,
    tempos: Vec<TempoEvent>,
    track_names: Vec<Option<String>>,
    tracks_read: usize,
    ppqn: u16,
    format: u16,
}

struct PendingNote {
    start_field: u64,
    end_field: u64,
    pitch: u8,
    clamped: bool,
    velocity: u8,
    midi_channel: u8,
    track: usize,
    seq: usize,
}

#[derive(Clone, Copy)]
struct ChannelBusy {
    start_row: u64,
    end_row: u64,
    end_field: u64,
}

struct PlacedNote {
    channel: usize,
    start_row: u64,
    sub_tick: u64,
    end_row: u64,
    end_sub: u64,
    pitch: u8,
    volume: u8,
}

/// Import an SMF 1.0 Format 0 or 1 file as a one-subsong tracker song.
///
/// # Errors
/// Returns an error for oversized input, a bad `MThd` header,
/// unsupported format, SMPTE or zero division, truncated chunks or
/// events, invalid or overlong VLQs, a missing first running status,
/// invalid options, or an imported song that fails validation.
#[allow(clippy::too_many_lines)]
pub fn import_smf(bytes: &[u8], options: ImportOptions) -> Result<ImportResult, Error> {
    if bytes.len() > MAX_INPUT {
        return Err(Error::TooLarge);
    }
    if options.speed == 0 {
        return Err(Error::InvalidOptions("speed must be 1..=255"));
    }
    if options.rows_per_pattern == 0 || options.rows_per_pattern > 256 {
        return Err(Error::InvalidOptions("rows_per_pattern must be 1..=256"));
    }
    if !options.render_profile.matches_target(options.target) {
        return Err(Error::InvalidOptions(
            "render_profile does not match target",
        ));
    }
    let mut parsed = parse_smf(bytes)?;
    parsed.tempos.sort_by_key(|tempo| (tempo.tick, tempo.seq));

    let speed = u64::from(options.speed);
    let rows_per_pattern = u64::from(options.rows_per_pattern);
    let target = options.target;
    let channels = target.channel_names().len();
    // Neo Geo CD import allocates every note to the seven melodic
    // FM/SSG channels; the ADPCM-A channels stay unused so no dummy
    // sample instrument is needed to pass validation. Pocket import
    // uses the four PSG columns for the same reason: a DAC column needs
    // a sample.
    let percussion = if matches!(target, System::Ngcd | System::NeoGeo | System::Ngp) {
        Vec::new()
    } else {
        percussion_channels(target)
    };
    let melodic = if target == System::Ngp {
        (0..4).collect()
    } else {
        melodic_channels(target)
    };

    // Convert ticks through the tempo map into VBlank fields.
    let mut pending: Vec<PendingNote> = Vec::new();
    for note in &parsed.notes {
        let start_us = tick_to_us(note.start_tick, &parsed.tempos, parsed.ppqn);
        let end_us = tick_to_us(note.end_tick, &parsed.tempos, parsed.ppqn);
        let (pitch, clamped) = if note.pitch < 12 {
            (0u8, true)
        } else {
            (note.pitch - 12, false)
        };
        pending.push(PendingNote {
            start_field: us_to_field(start_us, options.render_profile),
            end_field: us_to_field(end_us, options.render_profile),
            pitch,
            clamped,
            velocity: note.velocity.max(1),
            midi_channel: note.midi_channel,
            track: note.track,
            seq: note.seq,
        });
    }
    pending.sort_by_key(|note| {
        (
            note.start_field,
            note.end_field,
            note.pitch,
            note.midi_channel,
            note.track,
            note.seq,
        )
    });

    // Instruments: one default per channel kind, IDs from 1 in
    // first-use channel order.
    let mut instruments: BTreeMap<Id, Instrument> = BTreeMap::new();
    let mut instrument_ids: BTreeMap<u8, Id> = BTreeMap::new(); // kind tag -> Id
    let mut channel_instrument: Vec<Id> = Vec::with_capacity(channels);
    for channel in 0..channels {
        let (tag, instrument) = default_instrument(target, channel);
        let id = *instrument_ids.entry(tag).or_insert_with(|| {
            let id = Id(u8::try_from(instruments.len() + 1).unwrap_or(255));
            instruments.insert(id, instrument);
            id
        });
        channel_instrument.push(id);
    }

    let max_rows_total = 256 * rows_per_pattern;
    let mut report = ImportReport {
        tracks_read: parsed.tracks_read,
        ..ImportReport::default()
    };
    let mut channel_state: Vec<Option<ChannelBusy>> = vec![None; channels];
    let mut placed: Vec<PlacedNote> = Vec::new();
    for note in &pending {
        if note.clamped {
            report.notes_clamped_pitch += 1;
        }
        let start_row = note.start_field / speed;
        let sub_tick = note.start_field % speed;
        let end_row = note.end_field / speed;
        let end_sub = note.end_field % speed;
        if start_row >= max_rows_total {
            report.truncated_orders = true;
            continue;
        }
        let pool = if note.midi_channel == 9 && !percussion.is_empty() {
            &percussion
        } else {
            &melodic
        };
        // In Format 1 files each track conventionally carries one
        // part, and our own exporter writes one track per tracker
        // channel after the conductor, so track `t` prefers channel
        // `t - 1` when that channel is in the pool and free. This
        // keeps a part on one tracker channel (and its volume scale)
        // instead of collapsing sequential parts onto channel 0.
        let preferred = if parsed.format == 1 && note.track >= 1 {
            let candidate = note.track - 1;
            (candidate < channels && pool.contains(&candidate)).then_some(candidate)
        } else {
            None
        };
        let is_free = |ch: usize| -> bool {
            let Some(last) = channel_state[ch] else {
                return true;
            };
            last.end_field <= note.start_field
                && last.start_row < start_row
                && (last.end_field == note.start_field || last.end_row < start_row)
        };
        let chosen = preferred
            .filter(|&ch| is_free(ch))
            .or_else(|| pool.iter().copied().find(|&ch| is_free(ch)));
        let Some(channel) = chosen else {
            report.notes_dropped_polyphony += 1;
            continue;
        };
        channel_state[channel] = Some(ChannelBusy {
            start_row,
            end_row,
            end_field: note.end_field,
        });
        report.notes_imported += 1;
        placed.push(PlacedNote {
            channel,
            start_row,
            sub_tick,
            end_row,
            end_sub,
            pitch: note.pitch,
            volume: scale_midi_to_volume(note.velocity, target.volume_max(channel)),
        });
    }

    let mut total_rows: u64 = placed
        .iter()
        .map(|note| {
            if note.end_row > note.start_row {
                note.end_row + 1
            } else {
                note.start_row + 1
            }
        })
        .max()
        .unwrap_or(1)
        .clamp(1, max_rows_total);
    // Notes beyond the 256-order cap were dropped above; emit the
    // full capped arrangement so the truncation is visible in the song.
    if report.truncated_orders {
        total_rows = max_rows_total;
    }
    let orders_count = usize::try_from(total_rows.div_ceil(rows_per_pattern))
        .unwrap_or(256)
        .clamp(1, 256);
    if total_rows > 256 * rows_per_pattern {
        report.truncated_orders = true;
    }
    let rows_per_pattern_usize = usize::try_from(rows_per_pattern).unwrap_or(256);
    let pattern_len = |order: usize| -> usize {
        let start = u64::try_from(order).unwrap_or(u64::MAX) * rows_per_pattern;
        if start + rows_per_pattern <= total_rows {
            rows_per_pattern_usize
        } else {
            usize::try_from(total_rows - start).unwrap_or(0)
        }
    };
    let orders: Vec<Vec<Id>> = (0..orders_count)
        .map(|order| (0..channels).map(|_| pattern_id(order)).collect())
        .collect();
    let mut patterns: Vec<BTreeMap<Id, Vec<Row>>> = (0..channels)
        .map(|_| {
            (0..orders_count)
                .map(|order| (pattern_id(order), vec![Row::default(); pattern_len(order)]))
                .collect()
        })
        .collect();

    for note in &placed {
        let order = usize::try_from(note.start_row / rows_per_pattern).unwrap_or(usize::MAX);
        let in_order = usize::try_from(note.start_row % rows_per_pattern).unwrap_or(usize::MAX);
        let Some(pattern) = patterns[note.channel]
            .get_mut(&pattern_id(order))
            .and_then(|pattern| pattern.get_mut(in_order))
        else {
            continue;
        };
        let mut effects = vec![None];
        if options.quantize_delays && note.sub_tick > 0 {
            effects[0] = Some(Effect {
                command: 0xED,
                value: u8::try_from(note.sub_tick).unwrap_or(0),
            });
        }
        *pattern = Row {
            note: Note::Pitch(note.pitch),
            instrument: Some(channel_instrument[note.channel]),
            volume: Some(note.volume),
            effects,
        };
    }
    for note in &placed {
        if note.end_row <= note.start_row {
            continue;
        }
        let order = usize::try_from(note.end_row / rows_per_pattern).unwrap_or(usize::MAX);
        if order >= orders_count {
            continue;
        }
        let in_order = usize::try_from(note.end_row % rows_per_pattern).unwrap_or(usize::MAX);
        let Some(cell) = patterns[note.channel]
            .get_mut(&pattern_id(order))
            .and_then(|pattern| pattern.get_mut(in_order))
        else {
            continue;
        };
        if cell.note == Note::Empty {
            cell.note = Note::Off;
            if options.quantize_delays && note.end_sub > 0 {
                cell.effects[0] = Some(Effect {
                    command: 0xED,
                    value: u8::try_from(note.end_sub).unwrap_or(0),
                });
            }
        }
    }

    let mut ext = toml::Table::new();
    if let Some(Some(title)) = parsed.track_names.first() {
        let title: String = title.chars().take_while(|&ch| ch != '\0').collect();
        if !title.trim().is_empty() {
            let mut metadata = toml::Table::new();
            metadata.insert("title".to_owned(), toml::Value::String(title));
            ext.insert("metadata".to_owned(), toml::Value::Table(metadata));
        }
    }

    let song = Song {
        version: SCHEMA,
        engine: ENGINE,
        render_profile: options.render_profile,
        target,
        expansion: Expansion::None,
        pwm_rate: None,
        instruments,
        samples: BTreeMap::new(),
        subsongs: vec![crate::Subsong {
            speed: options.speed,
            grooves: BTreeMap::new(),
            orders,
            patterns,
        }],
        ext,
    };
    format::validate_song(&song).map_err(Error::InvalidSong)?;
    Ok(ImportResult { song, report })
}

fn default_instrument(target: System, channel: usize) -> (u8, Instrument) {
    // Kind tags: 0 = FM, 1 = PSG, 2 = YM2413, 3 = rhythm, 4 = TIA,
    // 5 = GB pulse, 6 = GB wave, 7 = GB noise.
    match target {
        System::A2600 => (
            4,
            Instrument::Tia(TiaInstrument {
                waveform: 12,
                volume: 15,
                macros: BTreeMap::new(),
            }),
        ),
        System::Gb => default_gb(channel),
        System::Md => {
            if channel < 6 {
                (0, Instrument::Fm(default_fm()))
            } else {
                (
                    1,
                    Instrument::Psg(PsgInstrument {
                        volume: 15,
                        macros: BTreeMap::new(),
                    }),
                )
            }
        }
        System::Sms | System::Gg | System::Sg1000 | System::Ngp => (
            1,
            Instrument::Psg(PsgInstrument {
                volume: 15,
                macros: BTreeMap::new(),
            }),
        ),
        System::SmsFm => {
            if channel < 4 {
                (
                    1,
                    Instrument::Psg(PsgInstrument {
                        volume: 15,
                        macros: BTreeMap::new(),
                    }),
                )
            } else {
                (
                    2,
                    Instrument::Ym2413(Ym2413Instrument {
                        preset: 1,
                        volume: 15,
                        custom: None,
                    }),
                )
            }
        }
        System::Ngcd | System::NeoGeo => {
            if channel < 4 {
                (0, Instrument::Fm(default_fm()))
            } else {
                // SSG channels and the unused ADPCM-A channels share the
                // PSG default; imported notes never land on ADPCM-A.
                (
                    1,
                    Instrument::Psg(PsgInstrument {
                        volume: 15,
                        macros: BTreeMap::new(),
                    }),
                )
            }
        }
        System::SmsFmRhythm => {
            if channel < 4 {
                (
                    1,
                    Instrument::Psg(PsgInstrument {
                        volume: 15,
                        macros: BTreeMap::new(),
                    }),
                )
            } else if channel < 10 {
                (
                    2,
                    Instrument::Ym2413(Ym2413Instrument {
                        preset: 1,
                        volume: 15,
                        custom: None,
                    }),
                )
            } else {
                (3, Instrument::Rhythm(RhythmInstrument { volume: 15 }))
            }
        }
    }
}

fn default_gb(channel: usize) -> (u8, Instrument) {
    let (tag, duty, env_pace, wave) = match channel {
        2 => (6, 0, 0, Some(GB_DEFAULT_WAVE)),
        3 => (7, 0, 2, None),
        _ => (5, 2, 0, None),
    };
    (
        tag,
        Instrument::Gb(GbInstrument {
            duty,
            volume: 15,
            env_pace,
            env_up: false,
            length: None,
            sweep: 0,
            noise_short: false,
            wave,
            macros: BTreeMap::new(),
        }),
    )
}

fn default_fm() -> FmInstrument {
    let operator = |tl: u8| Operator {
        detune: 0,
        multiplier: 1,
        tl,
        rate_scale: 0,
        attack: 31,
        am: false,
        decay: 4,
        sustain_rate: 0,
        sustain_level: 2,
        release: 8,
        ssg_eg: 0,
    };
    FmInstrument {
        algorithm: 7,
        feedback: 0,
        ams: 0,
        fms: 0,
        operators: [operator(127), operator(127), operator(127), operator(10)],
        macros: BTreeMap::new(),
    }
}

fn tick_to_us(tick: u64, tempos: &[TempoEvent], ppqn: u16) -> u128 {
    // Accumulate tick * (us per quarter note) over each tempo segment
    // and divide by PPQN once; final division floors to the integer
    // microsecond.
    let mut numerator: u128 = 0;
    let mut prev_tick: u64 = 0;
    let mut current: u128 = u128::from(DEFAULT_TEMPO_US);
    for tempo in tempos {
        if tempo.tick >= tick {
            break;
        }
        numerator += u128::from(tempo.tick - prev_tick) * current;
        prev_tick = tempo.tick;
        current = u128::from(tempo.us_per_qn.max(1));
    }
    numerator += u128::from(tick - prev_tick) * current;
    numerator / u128::from(ppqn.max(1))
}

fn us_to_field(us: u128, profile: RenderProfile) -> u64 {
    let tick_hz = u128::from(profile.tick_hz());
    let field_ticks = u128::from(profile.field_ticks());
    let numerator = 2 * us * tick_hz + field_ticks * 1_000_000;
    let denominator = 2 * field_ticks * 1_000_000;
    u64::try_from(numerator / denominator).unwrap_or(u64::MAX)
}

fn parse_smf(bytes: &[u8]) -> Result<ParsedSmf, Error> {
    if bytes.len() < 14 || &bytes[0..4] != b"MThd" {
        return Err(Error::BadHeader);
    }
    let header_len = u32::from_be_bytes([bytes[4], bytes[5], bytes[6], bytes[7]]) as usize;
    if header_len < 6 {
        return Err(Error::BadHeader);
    }
    if bytes.len() < 8 + header_len {
        return Err(Error::Truncated);
    }
    let format = u16::from_be_bytes([bytes[8], bytes[9]]);
    if format > 1 {
        return Err(Error::UnsupportedFormat(format));
    }
    let declared_tracks = usize::from(u16::from_be_bytes([bytes[10], bytes[11]]));
    let division = u16::from_be_bytes([bytes[12], bytes[13]]);
    if division & 0x8000 != 0 {
        return Err(Error::SmpteTimebase);
    }
    if division == 0 {
        return Err(Error::ZeroDivision);
    }

    let mut notes: Vec<RawNote> = Vec::new();
    let mut tempos: Vec<TempoEvent> = Vec::new();
    let mut track_names: Vec<Option<String>> = Vec::new();
    let mut seq = 0usize;
    let mut pos = 8 + header_len;
    let mut track_index = 0usize;
    while pos < bytes.len() {
        if bytes.len() - pos < 8 {
            return Err(Error::Truncated);
        }
        let chunk_type = &bytes[pos..pos + 4];
        let chunk_len = u32::from_be_bytes([
            bytes[pos + 4],
            bytes[pos + 5],
            bytes[pos + 6],
            bytes[pos + 7],
        ]) as usize;
        pos += 8;
        if bytes.len() - pos < chunk_len {
            return Err(Error::Truncated);
        }
        if chunk_type == b"MTrk" {
            let name = parse_track(
                &bytes[pos..pos + chunk_len],
                track_index,
                &mut notes,
                &mut tempos,
                &mut seq,
            )?;
            track_names.push(name);
            track_index += 1;
        }
        pos += chunk_len;
    }
    if track_index == 0 || track_index != declared_tracks {
        return Err(Error::TrackCountMismatch);
    }
    Ok(ParsedSmf {
        notes,
        tempos,
        track_names,
        tracks_read: track_index,
        ppqn: division,
        format,
    })
}

struct Reader<'a> {
    data: &'a [u8],
    pos: usize,
}

impl Reader<'_> {
    fn byte(&mut self) -> Result<u8, Error> {
        let byte = *self.data.get(self.pos).ok_or(Error::Truncated)?;
        self.pos += 1;
        Ok(byte)
    }

    fn vlq(&mut self) -> Result<u32, Error> {
        let mut value: u32 = 0;
        for index in 0..4 {
            let byte = self.byte()?;
            value = (value << 7) | u32::from(byte & 0x7F);
            if byte & 0x80 == 0 {
                return Ok(value);
            }
            if index == 3 {
                return Err(Error::InvalidVlq);
            }
        }
        Err(Error::InvalidVlq)
    }

    fn data_byte(&mut self) -> Result<u8, Error> {
        let byte = self.byte()?;
        if byte >= 0x80 {
            return Err(Error::InvalidData);
        }
        Ok(byte)
    }

    fn skip(&mut self, count: usize) -> Result<(), Error> {
        if self.data.len() - self.pos < count {
            return Err(Error::Truncated);
        }
        self.pos += count;
        Ok(())
    }
}

#[allow(clippy::too_many_lines)]
fn parse_track(
    data: &[u8],
    track_index: usize,
    notes: &mut Vec<RawNote>,
    tempos: &mut Vec<TempoEvent>,
    seq: &mut usize,
) -> Result<Option<String>, Error> {
    let mut reader = Reader { data, pos: 0 };
    let mut tick: u64 = 0;
    let mut running: Option<u8> = None;
    let mut name: Option<String> = None;
    let mut active: BTreeMap<(u8, u8), (u64, u8, usize)> = BTreeMap::new();
    while reader.pos < data.len() {
        let delta = reader.vlq()?;
        tick = tick
            .checked_add(u64::from(delta))
            .ok_or(Error::InvalidVlq)?;
        let first = reader.byte()?;
        let (status, mut first_data) = if first < 0x80 {
            let status = running.ok_or(Error::MissingRunningStatus)?;
            (status, Some(first))
        } else {
            if first < 0xF0 {
                running = Some(first);
            } else {
                running = None;
            }
            (first, None)
        };
        let mut take_data = |reader: &mut Reader<'_>| -> Result<u8, Error> {
            match first_data.take() {
                Some(byte) => Ok(byte),
                None => reader.data_byte(),
            }
        };
        match status {
            0x80..=0x9F => {
                let channel = status & 0x0F;
                let pitch = take_data(&mut reader)?;
                let velocity = take_data(&mut reader)?;
                let key = (channel, pitch);
                if status >= 0x90 && velocity > 0 {
                    if let Some((start, vel, open_seq)) = active.remove(&key) {
                        notes.push(RawNote {
                            start_tick: start,
                            end_tick: tick,
                            pitch,
                            velocity: vel,
                            midi_channel: channel,
                            track: track_index,
                            seq: open_seq,
                        });
                    }
                    active.insert(key, (tick, velocity, *seq));
                    *seq += 1;
                } else if let Some((start, vel, open_seq)) = active.remove(&key) {
                    notes.push(RawNote {
                        start_tick: start,
                        end_tick: tick.max(start),
                        pitch,
                        velocity: vel,
                        midi_channel: channel,
                        track: track_index,
                        seq: open_seq,
                    });
                }
            }
            0xA0..=0xBF | 0xE0..=0xEF => {
                let _ = take_data(&mut reader)?;
                let _ = take_data(&mut reader)?;
            }
            0xC0..=0xDF => {
                let _ = take_data(&mut reader)?;
            }
            0xF0 | 0xF7 => {
                let length = reader.vlq()? as usize;
                reader.skip(length)?;
            }
            0xF1 | 0xF3 => {
                let _ = reader.data_byte()?;
            }
            0xF2 => {
                let _ = reader.data_byte()?;
                let _ = reader.data_byte()?;
            }
            0xFF => {
                let meta_type = reader.byte()?;
                let length = reader.vlq()? as usize;
                if data.len() - reader.pos < length {
                    return Err(Error::Truncated);
                }
                let payload = &data[reader.pos..reader.pos + length];
                match meta_type {
                    0x03 if name.is_none() => {
                        name = Some(String::from_utf8_lossy(payload).into_owned());
                    }
                    0x51 if length == 3 => {
                        tempos.push(TempoEvent {
                            tick,
                            us_per_qn: u32::from_be_bytes([0, payload[0], payload[1], payload[2]]),
                            seq: *seq,
                        });
                        *seq += 1;
                    }
                    0x2F => {
                        break;
                    }
                    _ => {}
                }
                reader.pos += length;
            }
            0xF6 | 0xF8..=0xFE => {}
            _ => return Err(Error::InvalidData),
        }
    }
    for ((channel, pitch), (start, velocity, open_seq)) in active {
        notes.push(RawNote {
            start_tick: start,
            end_tick: tick.max(start),
            pitch,
            velocity,
            midi_channel: channel,
            track: track_index,
            seq: open_seq,
        });
    }
    Ok(name)
}
