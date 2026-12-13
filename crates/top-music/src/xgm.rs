// SPDX-License-Identifier: MPL-2.0
//! Data-only XGM v1.01 (`.xgm` / gzip `.xgz`) and XGM2 v0x10 (unpacked
//! `.xgm`) export of the scheduled Mega Drive writes.
//!
//! This module is a data exporter only: it emits the sample data, the
//! per-frame command streams and a GD3 tag block described by the public
//! format specifications, and never embeds any third-party Z80 driver
//! binary. Playback of the produced files is left to an external driver.
//!
//! # XGM v1.01 layout (all multi-byte integers little-endian)
//!
//! | Offset | Size | Meaning |
//! |---:|---:|---|
//! | `$0000` | 4 | `"XGM "` magic |
//! | `$0004` | 252 | 63-entry sample ID table, 4 bytes per entry |
//! | `$0100` | 2 | `SLEN / 256` |
//! | `$0102` | 1 | version `$01` |
//! | `$0103` | 1 | flags: bit 0 PAL, bit 1 GD3 present, bit 2 single track = 0 |
//! | `$0104` | `SLEN` | sample data block (256-byte aligned entries) |
//! | then | 4 | `MLEN`, music data block byte length |
//! | then | `MLEN` | music data block |
//! | then | rest | GD3 1.00 tag block |
//!
//! Sample table entry `i` (play id `i + 1`) holds `u16` offset/256 and
//! `u16` size/256 relative to `$0104`; unused entries are exactly
//! `0xFFFF, 0x0001`. Music opcodes: `$00` frame wait; `$10|X` PSG chunk,
//! `$20|X` port A chunk, `$30|X` port B chunk, `$40|X` key on/off chunk
//! (`X = count - 1`, up to 16 writes); `$50 id` PCM play/stop on channel 0
//! (`0` = stop); `$7E` plus 24-bit LE loop offset; `$7F` end.
//!
//! # XGM2 v0x10 layout (all multi-byte integers little-endian)
//!
//! | Offset | Size | Meaning |
//! |---:|---:|---|
//! | `$0000` | 4 | `"XGM2"` magic |
//! | `$0004` | 1 | version `$10` |
//! | `$0005` | 1 | flags: bit 0 PAL, bit 1 single track = 0, bit 2 GD3, bit 3 unpacked = 0 |
//! | `$0006` | 2 | `SLEN / 256` |
//! | `$0008` | 2 | `FMLEN / 256` (block padded to a 256-byte multiple) |
//! | `$000A` | 2 | `PSGLEN / 256` (block padded to a 256-byte multiple) |
//! | `$000C` | 248 | 124-entry sample ID table ending at `$0104` |
//! | `$0104` | `SLEN` | `SDAT` sample block |
//! | then | `FMLEN` | `FMDAT` FM command stream |
//! | then | `PSGLEN` | `PSGDAT` PSG command stream |
//! | then | rest | `GDAT` GD3 1.00 tag block |
//!
//! With `N` samples, SID entries `0..N` hold each sample start offset/256,
//! entry `N` holds the dummy sentinel `SLEN / 256` (so sample `id` has size
//! `SID[id] - SID[id-1]`), and all remaining entries are `0xFFFF`; with no
//! samples every entry is `0xFFFF`. FMDAT opcodes: `$0x` short wait
//! (1..=15 frames), `$0F xx` long wait (16..=271), `$Ex` general register
//! chunk (`x = (port << 3) | (count - 1)`, up to 8 same-port writes),
//! `$F8` key on/off, `$F9` LFO (`$22`), `$FA`/`$FB` FM3 mode (`$27` bit 6),
//! `$FC`/`$FD` DAC enable (`$2B` bit 7), `$10 id` PCM play/stop, and `$FF`
//! plus a 24-bit LE loop offset (`FF FF FF` = no loop) at the end. PSGDAT
//! opcodes: `$0x` short wait (1..=14), `$0E xx` long wait (15..=270),
//! `$20..$2B yy` tone period for channels 0..2, `$2C + mode` noise register,
//! `$8x`/`$9x`/`$Ax`/`$Bx` volume (attenuation in `x`), and `$0F` plus a
//! 24-bit LE loop offset (`FF FF FF` = no loop), then zero padding.
//!
//! # Caveats and limits
//!
//! - Unexpanded Mega Drive songs only; other targets and expansions are rejected.
//! - In DAC mode (`1701` active) the `$2A`/`$2B` FM writes are omitted and
//!   triggered samples are emitted as one-shot PCM commands instead of the
//!   streamed DAC bytes. Sample volume, looping samples and pitch-shifted
//!   or pitch-bent playback have no XGM/XGM2 equivalent and are rejected.
//! - Referenced samples are resampled deterministically (nearest frame)
//!   to 14,000 Hz (XGM1) or 13,300 Hz (XGM2), converted from unsigned to
//!   signed 8-bit PCM and zero-padded to 256-byte boundaries. Sample ids
//!   follow first-trigger order, capped at 63 (XGM1) / 123 (XGM2).
//! - Loop offsets must fit 24 bits and padded block lengths must fit their
//!   16-bit `/256` header fields.
//!
//! # References
//!
//! Public format specifications `SGDK/bin/xgm.txt` (v1.01),
//! `SGDK/bin/xgm2.txt` (v0x10) and the GD3 1.00 tag format; the scheduled
//! writes come from [`crate::compiler::compile`]. No driver or tracker
//! source code was consulted.

use std::{
    fmt::{self, Write as _},
    io::{self, Write as _},
};

use flate2::{Compression, write::GzEncoder};
use top_sound_rig::Opn2Part;

use crate::{
    DacInstrument, Effect, Id, Note, Row, Sample, Song, compiler,
    driver::{Tick, Write},
};

const XGM1_RATE: u32 = 14_000;
const XGM2_RATE: u32 = 13_300;
const XGM1_MAX_SAMPLES: usize = 63;
const XGM2_MAX_SAMPLES: usize = 123;
const MAX_SAMPLE_BYTES: usize = 0xFFFF * 256;
const LOOP24_LIMIT: usize = 1 << 24;

/// Output dialect of [`export`].
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Format {
    /// XGM v1.01 data file (`.xgm`).
    Xgm,
    /// Gzip-compressed XGM v1.01 data (`.xgz`).
    Xgz,
    /// XGM2 v0x10 unpacked data file (`.xgm`).
    Xgm2,
}

/// Errors returned by [`export`].
#[derive(Debug)]
pub enum Error {
    /// The song does not compile for the Mega Drive driver format.
    Compile(compiler::Error),
    /// XGM/XGM2 export supports unexpanded Mega Drive (`System::Md`,
    /// `Expansion::None`) songs only.
    UnsupportedTarget,
    /// A `ext.metadata` value is not a NUL-free string (or the metadata
    /// table itself is malformed).
    Metadata(&'static str),
    /// A DAC usage has no one-shot fixed-rate PCM equivalent. The payload
    /// names the unsupported usage.
    UnsupportedDac(&'static str),
    /// A loop offset or block length exceeds the on-disk field width.
    StreamTooLarge,
    /// Gzip compression of the `.xgz` stream failed.
    Compression(io::Error),
}

impl fmt::Display for Error {
    fn fmt(&self, out: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Compile(error) => error.fmt(out),
            Self::UnsupportedTarget => {
                out.write_str("XGM export supports unexpanded Mega Drive songs only")
            }
            Self::Metadata(key) => {
                write!(out, "ext.metadata.{key} must be a string without NUL")
            }
            Self::UnsupportedDac(reason) => write!(out, "unsupported DAC usage: {reason}"),
            Self::StreamTooLarge => out.write_str("exported stream exceeds the format limits"),
            Self::Compression(error) => write!(out, "XGZ compression: {error}"),
        }
    }
}

impl std::error::Error for Error {}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum PcmEvent {
    Play(Id),
    Stop,
}

/// Compile a zero-based subsong and return XGM/XGM2 data bytes.
///
/// # Errors
/// Returns [`Error::UnsupportedTarget`] for non-Mega Drive songs, compiler
/// diagnostics (including an out-of-range subsong), metadata diagnostics,
/// unsupported DAC usages and stream-size overflows.
pub fn export(song: &Song, subsong: usize, format: Format) -> Result<Vec<u8>, Error> {
    if song.target != crate::System::Md || song.expansion != crate::Expansion::None {
        return Err(Error::UnsupportedTarget);
    }
    let compiled =
        compiler::compile(song, subsong, compiler::Options::default()).map_err(Error::Compile)?;
    let (target_rate, max_samples) = match format {
        Format::Xgm | Format::Xgz => (XGM1_RATE, XGM1_MAX_SAMPLES),
        Format::Xgm2 => (XGM2_RATE, XGM2_MAX_SAMPLES),
    };
    let uses_dac = compiled.driver.uses_dac();
    let tick_count = compiled.driver.ticks().len();
    let (pcm_frames, sample_ids) = if uses_dac {
        dac_walk(song, subsong, &compiled, max_samples)?
    } else {
        (vec![Vec::new(); tick_count], Vec::new())
    };
    let blobs = sample_blobs(song, &sample_ids, target_rate)?;
    let frames = build_frames(&compiled, &pcm_frames);
    let gd3 = gd3_block(song)?;
    match format {
        Format::Xgm => encode_xgm1(
            song,
            &compiled,
            &frames,
            &blobs,
            &sample_ids,
            &gd3,
            uses_dac,
        ),
        Format::Xgz => {
            let raw = encode_xgm1(
                song,
                &compiled,
                &frames,
                &blobs,
                &sample_ids,
                &gd3,
                uses_dac,
            )?;
            let mut gzip = GzEncoder::new(Vec::new(), Compression::default());
            gzip.write_all(&raw).map_err(Error::Compression)?;
            gzip.finish().map_err(Error::Compression)
        }
        Format::Xgm2 => encode_xgm2(
            song,
            &compiled,
            &frames,
            &blobs,
            &sample_ids,
            &gd3,
            uses_dac,
        ),
    }
}

struct Frame {
    writes: Vec<Write>,
    pcm: Vec<PcmEvent>,
}

fn build_frames(compiled: &compiler::Compiled, pcm_frames: &[Vec<PcmEvent>]) -> Vec<Frame> {
    compiled
        .driver
        .ticks()
        .iter()
        .enumerate()
        .map(|(index, tick)| {
            let mut writes = Vec::new();
            match tick {
                Tick::Plain(plain) => {
                    writes.extend(plain.iter().copied().filter(|w| !matches!(w, Write::Idle)));
                }
                Tick::Dac(slots) => {
                    writes.extend(
                        slots
                            .iter()
                            .map(|slot| slot.companion)
                            .filter(|w| !matches!(w, Write::Idle)),
                    );
                }
            }
            Frame {
                writes,
                pcm: pcm_frames[index].clone(),
            }
        })
        .collect()
}

const SEMITONE: i32 = 256;
const MAX_PITCH: i32 = 119 * SEMITONE;

#[derive(Clone, Copy, Default)]
struct Ch5Effects([Option<Effect>; 4]);

impl Ch5Effects {
    fn last(&self, command: u8) -> Option<u8> {
        self.0
            .iter()
            .flatten()
            .rfind(|effect| effect.command == command)
            .map(|effect| effect.value)
    }

    fn slide(self) -> Option<Effect> {
        self.0
            .into_iter()
            .flatten()
            .rfind(|effect| matches!(effect.command, 1..=3))
    }
}

fn resolve_ch5_effects(memory: &mut [u8; 6], row: &Row) -> Ch5Effects {
    let mut result = [None; 4];
    for (out, effect) in result.iter_mut().zip(&row.effects) {
        *out = effect.map(|mut fx| {
            if let Some(mem) = match fx.command {
                0..=4 => Some(usize::from(fx.command)),
                0xA => Some(5),
                _ => None,
            } {
                let old = memory[mem];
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
                memory[mem] = fx.value;
            }
            fx
        });
    }
    Ch5Effects(result)
}

fn dac_instrument(song: &Song, id: Option<Id>) -> Option<DacInstrument> {
    match id.and_then(|id| song.instruments.get(&id)) {
        Some(crate::Instrument::Dac(dac)) => Some(*dac),
        _ => None,
    }
}

fn channel5_row<'a>(
    sub: &'a crate::Subsong,
    location: &compiler::Location,
    blank: &'a Row,
) -> &'a Row {
    let pattern_id = sub.orders[location.order][5];
    sub.patterns[5]
        .get(&pattern_id)
        .and_then(|pattern| pattern.get(location.row))
        .unwrap_or(blank)
}

#[derive(Default)]
struct DacChannel {
    dac_mode: bool,
    selected: Option<Id>,
    instrument_id: Option<Id>,
    active: bool,
    key_on: bool,
    base_pitch: i32,
    target: Option<i32>,
    volume: Option<u8>,
    memory: [u8; 6],
    vibrato_phase: u8,
    sample_phase: u64,
    playing: Option<Id>,
    row_effects: Ch5Effects,
}

impl DacChannel {
    fn apply_mode_switch(&mut self, events: &mut Vec<PcmEvent>) -> usize {
        let Some(value) = self.row_effects.last(0x17) else {
            return 0;
        };
        let enabled = value != 0;
        if enabled == self.dac_mode {
            return 0;
        }
        self.dac_mode = enabled;
        self.active = false;
        self.key_on = false;
        self.target = None;
        self.sample_phase = 0;
        if self.playing.take().is_some() {
            events.push(PcmEvent::Stop);
        }
        if self.dac_mode { 2 } else { 0 }
    }

    fn apply_due(&mut self, song: &Song, row: &Row, events: &mut Vec<PcmEvent>) -> Option<Id> {
        if let Some(id) = row.instrument {
            self.selected = Some(id);
        }
        if row.note == Note::Off {
            self.active = false;
            self.key_on = false;
            self.target = None;
            if self.playing.take().is_some() {
                events.push(PcmEvent::Stop);
            }
        }
        let mut pending_trigger = None;
        if let Note::Pitch(note) = row.note {
            let note_pitch = i32::from(note) * SEMITONE;
            let portamento = self.active
                && self
                    .row_effects
                    .slide()
                    .is_some_and(|effect| effect.command == 3);
            if portamento {
                self.target = Some(note_pitch);
            } else {
                let id = self
                    .selected
                    .expect("compiled note has a selected instrument");
                self.target = None;
                if self.instrument_id != Some(id) || self.volume.is_none() {
                    self.volume = Some(match &song.instruments[&id] {
                        crate::Instrument::Psg(psg) => psg.volume,
                        crate::Instrument::Ym2413(opll) => opll.volume,
                        crate::Instrument::Rhythm(drum) => drum.volume,
                        _ => 127,
                    });
                }
                self.instrument_id = Some(id);
                self.active = true;
                self.key_on = true;
                self.base_pitch = note_pitch;
                self.vibrato_phase = 0;
                if let Some(dac) = dac_instrument(song, self.instrument_id) {
                    pending_trigger = Some(dac.sample);
                }
            }
        }
        if let Some(value) = row.volume {
            self.volume = Some(value);
        }
        pending_trigger
    }

    fn modulate(&mut self) {
        if let Some(fx) = self.row_effects.slide() {
            let step = i32::from(fx.value);
            self.base_pitch = match fx.command {
                1 => self.base_pitch + step,
                2 => self.base_pitch - step,
                _ => self.target.map_or(self.base_pitch, |target_pitch| {
                    self.base_pitch + (target_pitch - self.base_pitch).clamp(-step, step)
                }),
            }
            .clamp(0, MAX_PITCH);
        }
        self.vibrato_phase = self
            .vibrato_phase
            .wrapping_add(self.row_effects.last(4).unwrap_or(0) >> 4);
        if let Some(value) = self.row_effects.last(0xA) {
            let current = self.volume.unwrap_or(127);
            self.volume = Some(
                u8::try_from(
                    (i16::from(current) + i16::from(value >> 4) - i16::from(value & 15))
                        .clamp(0, 127),
                )
                .expect("clamped volume fits u8"),
            );
        }
    }

    fn pitch_now(&self, tick_in_row: usize) -> i32 {
        let arp = self.row_effects.last(0).unwrap_or(0);
        let offset = match tick_in_row % 3 {
            1 => arp >> 4,
            2 => arp & 15,
            _ => 0,
        };
        let depth = self.row_effects.last(4).unwrap_or(0) & 15;
        let phase = i32::from(self.vibrato_phase);
        let triangle = if phase < 128 {
            phase * 2 - 128
        } else {
            383 - phase * 2
        };
        let pitch_offset = i32::from(offset) * SEMITONE + triangle * i32::from(depth) * 16 / 128;
        (self.base_pitch + pitch_offset).clamp(0, MAX_PITCH)
    }

    fn step_field(
        &mut self,
        song: &Song,
        row: &Row,
        tick_in_row: usize,
        tick_slice: &Tick,
        sample_ids: &mut Vec<Id>,
    ) -> Result<Vec<PcmEvent>, Error> {
        let tick_u8 = u8::try_from(tick_in_row).ok();
        let mut events: Vec<PcmEvent> = Vec::new();
        let mut first_pcm_slot = 0usize;

        if tick_in_row == 0 {
            self.row_effects = resolve_ch5_effects(&mut self.memory, row);
            first_pcm_slot = self.apply_mode_switch(&mut events);
        }

        let mut pending_trigger = None;
        if tick_u8 == Some(self.row_effects.last(0xED).unwrap_or(0)) {
            pending_trigger = self.apply_due(song, row, &mut events);
        }
        if tick_in_row != 0 && self.active && !self.key_on {
            self.modulate();
        }
        if tick_u8.is_some_and(|tick| self.row_effects.last(0xEC) == Some(tick)) {
            self.active = false;
            self.target = None;
            pending_trigger = None;
            if self.playing.take().is_some() {
                events.push(PcmEvent::Stop);
            }
        }
        let pitch_now = self.pitch_now(tick_in_row);
        self.key_on = false;
        if pending_trigger.is_some() {
            self.sample_phase = 0;
        }
        if self.dac_mode && self.active {
            if let Some(dac) = dac_instrument(song, self.instrument_id) {
                self.advance_sounding(
                    song,
                    dac,
                    tick_slice,
                    first_pcm_slot,
                    pitch_now,
                    pending_trigger,
                    &mut events,
                    sample_ids,
                )?;
            }
        }
        Ok(events)
    }

    #[allow(clippy::too_many_arguments)]
    fn advance_sounding(
        &mut self,
        song: &Song,
        dac: DacInstrument,
        tick_slice: &Tick,
        first_pcm_slot: usize,
        pitch_now: i32,
        pending_trigger: Option<Id>,
        events: &mut Vec<PcmEvent>,
        sample_ids: &mut Vec<Id>,
    ) -> Result<(), Error> {
        let sample = song
            .samples
            .get(&dac.sample)
            .ok_or(Error::UnsupportedDac("DAC sample is missing"))?;
        if sample.loop_bounds.is_some() {
            return Err(Error::UnsupportedDac("looping DAC samples are unsupported"));
        }
        if sample.rate == 0 || sample.pcm.is_empty() {
            return Err(Error::UnsupportedDac("empty or zero-rate DAC sample"));
        }
        let dac_slots = match tick_slice {
            Tick::Dac(slots) => slots.len(),
            Tick::Plain(_) => 0,
        };
        let played_slots = dac_slots.saturating_sub(first_pcm_slot);
        if played_slots > 0 {
            if self.volume.unwrap_or(127) != 127 {
                return Err(Error::UnsupportedDac("DAC sample volume differs from 127"));
            }
            if pitch_now != i32::from(dac.root_note) * SEMITONE {
                return Err(Error::UnsupportedDac(
                    "pitch-shifted or pitch-bent DAC playback",
                ));
            }
        }
        if let Some(sample_id) = pending_trigger {
            events.push(PcmEvent::Play(sample_id));
            self.playing = Some(sample_id);
            if !sample_ids.contains(&sample_id) {
                sample_ids.push(sample_id);
            }
        }
        // Mirror compiler::pcm Q24 phase progression at root pitch.
        let step = (1u64 << 24)
            * u64::from(sample.rate)
            * crate::driver::timing::DAC_SLOT
            * crate::driver::timing::MCLK_PER_T
            / song.render_profile.mclk_hz();
        let next_phase = u128::from(self.sample_phase)
            + u128::from(step) * u128::try_from(played_slots).expect("slots fit u128");
        if (next_phase >> 24) >= u128::try_from(sample.pcm.len()).expect("sample length fits u128")
        {
            self.active = false;
            self.sample_phase = 0;
            self.playing = None;
        } else {
            self.sample_phase = u64::try_from(next_phase).expect("phase fits u64");
        }
        Ok(())
    }
}

/// Walk the compiled rows on channel 5 (FM6) mirroring the compiler's
/// voice and DAC phase state machine, recovering per-frame PCM events and
/// rejecting unsupported DAC volumes, pitch shifts/bends, or loops while
/// a sample is actually sounding.
fn dac_walk(
    song: &Song,
    subsong: usize,
    compiled: &compiler::Compiled,
    max_samples: usize,
) -> Result<(Vec<Vec<PcmEvent>>, Vec<Id>), Error> {
    let sub = &song.subsongs[subsong];
    let blank = Row::default();
    let ticks = compiled.driver.ticks();
    let mut frames: Vec<Vec<PcmEvent>> = Vec::with_capacity(ticks.len());
    let mut sample_ids: Vec<Id> = Vec::new();
    let mut channel = DacChannel::default();
    let mut row_index = 0usize;

    for (field, tick_slice) in ticks.iter().enumerate() {
        while row_index + 1 < compiled.rows.len() && compiled.rows[row_index + 1].1 <= field {
            row_index += 1;
        }
        let Some((location, row_start)) = compiled.rows.get(row_index) else {
            frames.push(Vec::new());
            continue;
        };
        let row = channel5_row(sub, location, &blank);
        let events =
            channel.step_field(song, row, field - row_start, tick_slice, &mut sample_ids)?;
        frames.push(events);
    }
    if sample_ids.len() > max_samples {
        return Err(Error::UnsupportedDac("too many DAC samples"));
    }
    Ok((frames, sample_ids))
}

fn resample(sample: &Sample, target_rate: u32) -> Result<Vec<u8>, Error> {
    if sample.rate == 0 || sample.pcm.is_empty() {
        return Err(Error::UnsupportedDac("empty or zero-rate DAC sample"));
    }
    let source_len = u64::try_from(sample.pcm.len()).expect("sample length fits u64");
    let dest_len = usize::try_from(
        source_len
            .saturating_mul(u64::from(target_rate))
            .div_ceil(u64::from(sample.rate)),
    )
    .map_err(|_| Error::UnsupportedDac("DAC sample is too large"))?;
    let mut bytes: Vec<u8> = (0..dest_len)
        .map(|i| {
            let index = usize::try_from(
                u64::try_from(i).expect("index fits u64") * u64::from(sample.rate)
                    / u64::from(target_rate),
            )
            .expect("resampled index inside the source sample");
            sample.pcm[index].wrapping_sub(128)
        })
        .collect();
    let aligned = dest_len.div_ceil(256) * 256;
    bytes.resize(aligned, 0);
    Ok(bytes)
}

fn sample_blobs(song: &Song, ids: &[Id], target_rate: u32) -> Result<Vec<Vec<u8>>, Error> {
    let mut blobs = Vec::with_capacity(ids.len());
    let mut total = 0usize;
    for id in ids {
        let sample = song
            .samples
            .get(id)
            .ok_or(Error::UnsupportedDac("DAC sample is missing"))?;
        if sample.loop_bounds.is_some() {
            return Err(Error::UnsupportedDac("looping DAC samples are unsupported"));
        }
        let blob = resample(sample, target_rate)?;
        total = total
            .checked_add(blob.len())
            .ok_or(Error::UnsupportedDac("DAC sample data is too large"))?;
        if total > MAX_SAMPLE_BYTES {
            return Err(Error::UnsupportedDac("DAC sample data is too large"));
        }
        blobs.push(blob);
    }
    Ok(blobs)
}

fn sample_entry(ids: &[Id], id: Id) -> u8 {
    let index = ids
        .iter()
        .position(|candidate| *candidate == id)
        .expect("triggered sample was collected by the DAC walk");
    u8::try_from(index + 1).expect("sample id fits u8")
}

fn gd3_block(song: &Song) -> Result<Vec<u8>, Error> {
    let metadata = match song.ext.get("metadata") {
        None => None,
        Some(value) => Some(value.as_table().ok_or(Error::Metadata("metadata"))?),
    };
    let field = |key: &'static str| -> Result<&str, Error> {
        match metadata.and_then(|table| table.get(key)) {
            None => Ok(""),
            Some(value) => value
                .as_str()
                .filter(|value| !value.contains('\0'))
                .ok_or(Error::Metadata(key)),
        }
    };
    let mut notes = field("notes")?.to_owned();
    if !notes.is_empty() {
        notes.push('\n');
    }
    write!(
        notes,
        "render_profile={}\nengine={}",
        song.render_profile.as_str(),
        song.engine
    )
    .expect("writing to a String succeeds");
    let fields: [&str; 11] = [
        field("title")?,
        field("title_ja")?,
        field("game")?,
        field("game_ja")?,
        "Sega Mega Drive / Genesis",
        "セガ メガドライブ",
        field("author")?,
        field("author_ja")?,
        field("date")?,
        field("creator")?,
        &notes,
    ];
    let mut bytes = Vec::new();
    bytes.extend(b"Gd3 ");
    bytes.extend(0x0000_0100u32.to_le_bytes());
    let length_at = bytes.len();
    bytes.extend([0; 4]);
    for value in fields {
        for unit in value.encode_utf16().chain([0]) {
            bytes.extend(unit.to_le_bytes());
        }
    }
    let payload_len =
        u32::try_from(bytes.len() - length_at - 4).map_err(|_| Error::StreamTooLarge)?;
    bytes[length_at..length_at + 4].copy_from_slice(&payload_len.to_le_bytes());
    Ok(bytes)
}

fn loop24(offset: usize) -> Result<[u8; 3], Error> {
    if offset >= LOOP24_LIMIT {
        return Err(Error::StreamTooLarge);
    }
    let bytes = u32::try_from(offset)
        .expect("checked offset fits u32")
        .to_le_bytes();
    Ok([bytes[0], bytes[1], bytes[2]])
}

#[derive(Clone, Copy, Eq, PartialEq)]
enum Xgm1Category {
    Psg,
    KeyA,
    FmA,
    FmB,
}

fn xgm1_category(write: Write, uses_dac: bool) -> Option<Xgm1Category> {
    match write {
        Write::Psg(_) => Some(Xgm1Category::Psg),
        Write::Idle => None,
        Write::Fm { part, reg, .. } => {
            if uses_dac && part == Opn2Part::A && matches!(reg, 0x2a | 0x2b) {
                None
            } else if part == Opn2Part::A && reg == 0x28 {
                Some(Xgm1Category::KeyA)
            } else if part == Opn2Part::A {
                Some(Xgm1Category::FmA)
            } else {
                Some(Xgm1Category::FmB)
            }
        }
    }
}

fn flush_xgm1_group(music: &mut Vec<u8>, category: Xgm1Category, group: &[Write]) {
    if group.is_empty() {
        return;
    }
    let count = u8::try_from(group.len() - 1).expect("chunk count fits u8");
    match category {
        Xgm1Category::Psg => {
            music.push(0x10 | count);
            for write in group {
                match write {
                    Write::Psg(value) => music.push(*value),
                    _ => unreachable!("grouped writes match their category"),
                }
            }
        }
        Xgm1Category::KeyA => {
            music.push(0x40 | count);
            for write in group {
                match write {
                    Write::Fm { value, .. } => music.push(*value),
                    _ => unreachable!("grouped writes match their category"),
                }
            }
        }
        Xgm1Category::FmA | Xgm1Category::FmB => {
            music.push(
                (if category == Xgm1Category::FmA {
                    0x20
                } else {
                    0x30
                }) | count,
            );
            for write in group {
                match write {
                    Write::Fm { reg, value, .. } => music.extend([*reg, *value]),
                    _ => unreachable!("grouped writes match their category"),
                }
            }
        }
    }
}

fn encode_xgm1_music(
    compiled: &compiler::Compiled,
    frames: &[Frame],
    sample_ids: &[Id],
    uses_dac: bool,
) -> Result<Vec<u8>, Error> {
    let mut music: Vec<u8> = Vec::new();
    let mut loop_offset: Option<usize> = None;
    for (index, frame) in frames.iter().enumerate() {
        if compiled.driver.loop_tick() == Some(index) {
            loop_offset = Some(music.len());
        }
        let mut group: Vec<Write> = Vec::new();
        let mut group_category: Option<Xgm1Category> = None;
        for &write in &frame.writes {
            let Some(category) = xgm1_category(write, uses_dac) else {
                continue;
            };
            if group_category != Some(category) || group.len() == 16 {
                if let Some(current) = group_category {
                    flush_xgm1_group(&mut music, current, &group);
                }
                group.clear();
                group_category = Some(category);
            }
            group.push(write);
        }
        if let Some(current) = group_category {
            flush_xgm1_group(&mut music, current, &group);
        }
        for event in &frame.pcm {
            music.push(0x50);
            music.push(match event {
                PcmEvent::Stop => 0,
                PcmEvent::Play(id) => sample_entry(sample_ids, *id),
            });
        }
        music.push(0x00);
    }
    if let Some(offset) = loop_offset {
        music.push(0x7e);
        music.extend(loop24(offset)?);
    }
    music.push(0x7f);
    Ok(music)
}

fn encode_xgm1(
    song: &Song,
    compiled: &compiler::Compiled,
    frames: &[Frame],
    blobs: &[Vec<u8>],
    sample_ids: &[Id],
    gd3: &[u8],
    uses_dac: bool,
) -> Result<Vec<u8>, Error> {
    let music = encode_xgm1_music(compiled, frames, sample_ids, uses_dac)?;
    let sample_bytes: usize = blobs.iter().map(Vec::len).sum();
    let sample_data_len = u16::try_from(sample_bytes / 256).map_err(|_| Error::StreamTooLarge)?;
    let music_len = u32::try_from(music.len()).map_err(|_| Error::StreamTooLarge)?;
    let mut out: Vec<u8> = Vec::new();
    out.extend(b"XGM ");
    let mut offset = 0usize;
    for blob in blobs {
        out.extend(
            u16::try_from(offset / 256)
                .map_err(|_| Error::StreamTooLarge)?
                .to_le_bytes(),
        );
        out.extend(
            u16::try_from(blob.len() / 256)
                .map_err(|_| Error::StreamTooLarge)?
                .to_le_bytes(),
        );
        offset += blob.len();
    }
    for _ in blobs.len()..XGM1_MAX_SAMPLES {
        out.extend(0xffffu16.to_le_bytes());
        out.extend(0x0001u16.to_le_bytes());
    }
    out.extend(sample_data_len.to_le_bytes());
    out.push(0x01);
    let mut flags: u8 = 0x02;
    if song.render_profile.is_pal() {
        flags |= 0x01;
    }
    out.push(flags);
    for blob in blobs {
        out.extend(blob);
    }
    out.extend(music_len.to_le_bytes());
    out.extend(&music);
    out.extend(gd3);
    Ok(out)
}

fn flush_fm_wait(out: &mut Vec<u8>, pending: &mut usize) {
    while *pending > 0 {
        if *pending <= 15 {
            out.push(u8::try_from(*pending - 1).expect("short wait fits u8"));
            *pending = 0;
        } else {
            let chunk = (*pending).min(271);
            out.push(0x0f);
            out.push(u8::try_from(chunk - 16).expect("long wait fits u8"));
            *pending -= chunk;
        }
    }
}

fn flush_psg_wait(out: &mut Vec<u8>, pending: &mut usize) {
    while *pending > 0 {
        if *pending <= 14 {
            out.push(u8::try_from(*pending - 1).expect("short wait fits u8"));
            *pending = 0;
        } else {
            let chunk = (*pending).min(270);
            out.push(0x0e);
            out.push(u8::try_from(chunk - 15).expect("long wait fits u8"));
            *pending -= chunk;
        }
    }
}

fn flush_xgm2_group(out: &mut Vec<u8>, part: Option<Opn2Part>, group: &[(u8, u8)]) {
    if group.is_empty() {
        return;
    }
    let part = part.expect("non-empty group has a port");
    let port_number = u8::from(part == Opn2Part::B);
    let count = u8::try_from(group.len() - 1).expect("chunk count fits u8");
    out.push(0xe0 | (port_number << 3) | count);
    for (reg, value) in group {
        out.extend([*reg, *value]);
    }
}

fn encode_xgm2_fm(
    compiled: &compiler::Compiled,
    frames: &[Frame],
    sample_ids: &[Id],
    uses_dac: bool,
) -> Result<Vec<u8>, Error> {
    let mut out: Vec<u8> = Vec::new();
    let mut pending = 0usize;
    let mut loop_offset: Option<usize> = None;
    for (index, frame) in frames.iter().enumerate() {
        if compiled.driver.loop_tick() == Some(index) {
            flush_fm_wait(&mut out, &mut pending);
            loop_offset = Some(out.len());
        }
        let ops: Vec<(Opn2Part, u8, u8)> = frame
            .writes
            .iter()
            .filter_map(|write| match write {
                Write::Fm { part, reg, value } => Some((*part, *reg, *value)),
                _ => None,
            })
            .filter(|(part, reg, _)| {
                !(uses_dac && *part == Opn2Part::A && matches!(reg, 0x2a | 0x2b))
            })
            .collect();
        if ops.is_empty() && frame.pcm.is_empty() {
            pending += 1;
            continue;
        }
        flush_fm_wait(&mut out, &mut pending);
        let mut group: Vec<(u8, u8)> = Vec::new();
        let mut group_part: Option<Opn2Part> = None;
        for (part, reg, value) in ops {
            let special = if part == Opn2Part::A && reg == 0x22 {
                Some([0xf9, value])
            } else if part == Opn2Part::A && reg == 0x27 && value & !0x40 == 0 {
                Some([if value & 0x40 != 0 { 0xfa } else { 0xfb }, 0])
            } else if part == Opn2Part::A && reg == 0x28 {
                Some([0xf8, value])
            } else if part == Opn2Part::A && reg == 0x2b && value & !0x80 == 0 && !uses_dac {
                Some([if value & 0x80 != 0 { 0xfc } else { 0xfd }, 0])
            } else {
                None
            };
            if let Some([opcode, operand]) = special {
                flush_xgm2_group(&mut out, group_part, &group);
                group.clear();
                group_part = None;
                out.push(opcode);
                if matches!(reg, 0x22 | 0x28) {
                    out.push(operand);
                }
                continue;
            }
            if group_part != Some(part) || group.len() == 8 {
                flush_xgm2_group(&mut out, group_part, &group);
                group.clear();
                group_part = Some(part);
            }
            group.push((reg, value));
        }
        flush_xgm2_group(&mut out, group_part, &group);
        for event in &frame.pcm {
            out.push(0x10);
            out.push(match event {
                PcmEvent::Stop => 0,
                PcmEvent::Play(id) => sample_entry(sample_ids, *id),
            });
        }
        pending = 1;
    }
    flush_fm_wait(&mut out, &mut pending);
    out.push(0xff);
    match loop_offset {
        Some(offset) => out.extend(loop24(offset)?),
        None => out.extend([0xff, 0xff, 0xff]),
    }
    while out.len() % 256 != 0 {
        out.push(0);
    }
    if out.len() / 256 > 0xffff {
        return Err(Error::StreamTooLarge);
    }
    Ok(out)
}

#[derive(Clone, Copy, PartialEq)]
enum PsgLatch {
    Tone(usize),
    Volume(usize),
    Noise,
}

#[derive(Default)]
struct PsgEncoder {
    latch: Option<PsgLatch>,
    known_period: [u16; 3],
    pending_low: Option<(usize, u8)>,
}

impl PsgEncoder {
    fn flush_pending_tone(&mut self, out: &mut Vec<u8>) {
        if let Some((channel, low)) = self.pending_low.take() {
            let period = (self.known_period[channel] & 0x3f0) | u16::from(low);
            self.known_period[channel] = period;
            out.push(
                0x20 | u8::try_from((channel << 2) | usize::from((period >> 8) as u8 & 0x03))
                    .expect("tone opcode fits u8"),
            );
            out.push(u8::try_from(period & 0xff).expect("period low byte fits u8"));
        }
    }

    fn write(&mut self, byte: u8, out: &mut Vec<u8>) {
        if byte & 0x80 != 0 {
            self.flush_pending_tone(out);
            let register = (byte >> 4) & 7;
            if register % 2 == 1 {
                let channel = usize::from(register / 2);
                out.push(
                    0x80 + u8::try_from(channel * 0x10).expect("volume base fits u8")
                        + (byte & 0x0f),
                );
                self.latch = Some(PsgLatch::Volume(channel));
            } else if register == 6 {
                out.push(0x2c + (byte & 0x07));
                self.latch = Some(PsgLatch::Noise);
            } else {
                let channel = usize::from(register / 2);
                self.latch = Some(PsgLatch::Tone(channel));
                self.pending_low = Some((channel, byte & 0x0f));
            }
            return;
        }
        match self.latch {
            Some(PsgLatch::Volume(channel)) => {
                out.push(
                    0x80 + u8::try_from(channel * 0x10).expect("volume base fits u8")
                        + (byte & 0x0f),
                );
            }
            Some(PsgLatch::Noise) => out.push(0x2c + (byte & 0x07)),
            Some(PsgLatch::Tone(channel)) => {
                if let Some((pending_channel, low)) = self.pending_low.take() {
                    debug_assert_eq!(pending_channel, channel);
                    let period = (u16::from(byte & 0x3f) << 4) | u16::from(low);
                    self.known_period[channel] = period;
                    out.push(
                        0x20 | u8::try_from(
                            (channel << 2) | usize::from((period >> 8) as u8 & 0x03),
                        )
                        .expect("tone opcode fits u8"),
                    );
                    out.push(u8::try_from(period & 0xff).expect("period low byte fits u8"));
                }
            }
            None => {}
        }
    }
}

fn encode_xgm2_psg(compiled: &compiler::Compiled, frames: &[Frame]) -> Result<Vec<u8>, Error> {
    let mut out: Vec<u8> = Vec::new();
    let mut pending = 0usize;
    let mut loop_offset: Option<usize> = None;
    let mut encoder = PsgEncoder::default();
    for (index, frame) in frames.iter().enumerate() {
        if compiled.driver.loop_tick() == Some(index) {
            flush_psg_wait(&mut out, &mut pending);
            loop_offset = Some(out.len());
        }
        let mut commands: Vec<u8> = Vec::new();
        for write in &frame.writes {
            if let Write::Psg(byte) = write {
                encoder.write(*byte, &mut commands);
            }
        }
        // Invariant: `compiler::voice` always emits a PSG tone latch byte and
        // its matching data byte consecutively within a single field, so no
        // partial low nibble crosses a frame boundary.
        encoder.flush_pending_tone(&mut commands);
        if commands.is_empty() {
            pending += 1;
        } else {
            flush_psg_wait(&mut out, &mut pending);
            out.extend(commands);
            pending = 1;
        }
    }
    flush_psg_wait(&mut out, &mut pending);
    out.push(0x0f);
    match loop_offset {
        Some(offset) => out.extend(loop24(offset)?),
        None => out.extend([0xff, 0xff, 0xff]),
    }
    while out.len() % 256 != 0 {
        out.push(0);
    }
    if out.len() / 256 > 0xffff {
        return Err(Error::StreamTooLarge);
    }
    Ok(out)
}

fn encode_xgm2(
    song: &Song,
    compiled: &compiler::Compiled,
    frames: &[Frame],
    blobs: &[Vec<u8>],
    sample_ids: &[Id],
    gd3: &[u8],
    uses_dac: bool,
) -> Result<Vec<u8>, Error> {
    let fm = encode_xgm2_fm(compiled, frames, sample_ids, uses_dac)?;
    let psg = encode_xgm2_psg(compiled, frames)?;
    let sample_bytes: usize = blobs.iter().map(Vec::len).sum();
    let mut out: Vec<u8> = Vec::new();
    out.extend(b"XGM2");
    out.push(0x10);
    let mut flags: u8 = 0x04;
    if song.render_profile.is_pal() {
        flags |= 0x01;
    }
    out.push(flags);
    for length in [sample_bytes, fm.len(), psg.len()] {
        out.extend(
            u16::try_from(length / 256)
                .map_err(|_| Error::StreamTooLarge)?
                .to_le_bytes(),
        );
    }
    let mut sid: Vec<u16> = vec![0xffff; 124];
    if !blobs.is_empty() {
        let mut offset = 0usize;
        for (index, blob) in blobs.iter().enumerate() {
            sid[index] = u16::try_from(offset / 256).map_err(|_| Error::StreamTooLarge)?;
            offset += blob.len();
        }
        sid[blobs.len()] = u16::try_from(sample_bytes / 256).map_err(|_| Error::StreamTooLarge)?;
    }
    for entry in sid {
        out.extend(entry.to_le_bytes());
    }
    debug_assert_eq!(out.len(), 0x104);
    for blob in blobs {
        out.extend(blob);
    }
    out.extend(&fm);
    out.extend(&psg);
    out.extend(gd3);
    Ok(out)
}
