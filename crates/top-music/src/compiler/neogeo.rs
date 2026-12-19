// SPDX-License-Identifier: MPL-2.0
//! Tracker compilation for the Neo Geo AES / MVS cartridge YM2610 (OPNB).
//!
//! Fourteen channels: FM1..FM4, SSG1..SSG3, ADPCM-A1..ADPCM-A6 and the
//! variable-rate ADPCM-B voice (channel 13). FM and SSG reuse [`super::voice::Voice`]
//! and project onto YM2610 registers using the selected board's exact YM2610
//! clock (`8_000_000` Hz on MVS, `8_055_943` Hz on AES). ADPCM-A samples are
//! packed into V-A (up to 16 MiB, keeping each sample inside one 1 MiB
//! hardware window) at `ym_hz / 432`; ADPCM-B samples are packed into V-B
//! (up to 16 MiB) at their native rate and played via `Delta-N` (`$19`/`$1A`).
//!
//! Hardware register semantics follow `crates/top-opnb/src/{lib,fm,ssg,adpcm,adpcm_b}.rs`
//! and `crates/top-cart/src/neogeo/pcm_buses.rs`.

use std::collections::{BTreeMap, BTreeSet};

use top_sound_rig::{
    EventLog, TimedWrite,
    neogeo::{Board, NeoGeoWrite, OpnbBank},
};

use super::{
    Error, Limit, Location, Options, slots, traverse,
    voice::{Effects, Voice, hz_q16, pitch_ratio},
};
use crate::{
    Id, Instrument, MacroTarget, Note, RenderProfile, Row, Song, System,
    adpcm_a::{self, AdpcmSpan},
    adpcm_b::{self, AdpcmBSpan},
    driver::Write,
};

/// Native Z80 T-states from the field marker store (`$F806`) to the first
/// YM2610 `OUT` in `firmware/neogeo-sound/player.s`.
pub const FIRST_WRITE_T: u64 = 114;

/// Native Z80 T-states between consecutive YM2610 `OUT` instructions in
/// `firmware/neogeo-sound/player.s` (152 YM2610 clocks, above the 83-clock
/// register busy wait).
pub const SLOT_T: u64 = 76;

/// Z80 T-states reserved outside the strobe window per field for NMI
/// entry/exit, command dispatch, NEO-ZMC bank select, and footer update.
const FIELD_RESERVE_T: u64 = 640;

/// FM and ADPCM-B update period in YM2610 input clocks (`FM_PERIOD = 144`).
const FM_PERIOD: u128 = 144;

/// Musical operator order offsets within an FM register group.
const OP: [u8; 4] = [0, 8, 4, 12];

/// `(bank, suffix, key_code)` for FM1..FM4. Suffixes 0 and 3 are ignored by
/// the YM2610 and are never written.
const FM_MAP: [(OpnbBank, u8, u8); 4] = [
    (OpnbBank::A, 1, 1),
    (OpnbBank::A, 2, 2),
    (OpnbBank::B, 1, 5),
    (OpnbBank::B, 2, 6),
];

/// A compiled Neo Geo cartridge subsong: timed YM2610 strobes, packed V-A and
/// V-B sample ROM images, and per-field write lists for `.neo` / M1 packing.
#[derive(Debug)]
pub struct CompiledNeoGeo {
    pub profile: RenderProfile,
    pub board: Board,
    pub events: EventLog<NeoGeoWrite>,
    pub fields: Vec<Vec<NeoGeoWrite>>,
    /// Packed ADPCM-A sample ROM bytes (256-byte pages; empty if no ADPCM-A
    /// samples are referenced).
    pub va: Vec<u8>,
    /// Packed ADPCM-B sample ROM bytes (256-byte pages; empty if no ADPCM-B
    /// samples are referenced).
    pub vb: Vec<u8>,
    pub loop_field: Option<usize>,
    pub rows: Vec<(Location, usize)>,
}

impl CompiledNeoGeo {
    #[must_use]
    pub fn end_time(&self) -> u64 {
        self.fields.len() as u64 * self.profile.field_ticks()
    }

    #[must_use]
    pub fn loop_time(&self) -> Option<u64> {
        self.loop_field
            .map(|field| field as u64 * self.profile.field_ticks())
    }
}

/// Strobes that fit inside one field while keeping [`FIELD_RESERVE_T`] free
/// for NMI dispatch, bank switching and footer bookkeeping.
#[must_use]
pub fn capacity(profile: RenderProfile) -> usize {
    let Some(board) = profile.neogeo_board() else {
        return 0;
    };
    let field = board.field_ticks();
    let z80 = board.z80_tick();
    let overhead = (FIRST_WRITE_T + FIELD_RESERVE_T) * z80;
    let slot = SLOT_T * z80;
    if field <= overhead {
        0
    } else {
        usize::try_from((field - overhead) / slot + 1).unwrap_or(0)
    }
}

const fn pan_bits(value: u8) -> u8 {
    match value {
        0 => 0x00,
        1 => 0x40,
        2 => 0x80,
        _ => 0xc0,
    }
}

fn last_raw(row: &Row, command: u8) -> Option<u8> {
    row.effects
        .iter()
        .flatten()
        .filter(|fx| fx.command == command)
        .map(|fx| fx.value)
        .next_back()
}

/// Exact YM2610 FM pitch (`block << 11 | fnum`) for `ym_hz`.
fn fm_pitch(pitch: i32, ym_hz: u32) -> u16 {
    let block = u128::from(u32::try_from(pitch.div_euclid(12 * 256).clamp(0, 7)).unwrap_or(0));
    let den = (u128::from(ym_hz) << block) * 65_536;
    let fnum = ((u128::from(hz_q16(pitch)) * FM_PERIOD * (1u128 << 21) + den / 2) / den).min(2047);
    u16::try_from((block << 11) | fnum).unwrap_or(0)
}

/// Exact YM2610 SSG tone period for `ym_hz` (counter steps at `ym_hz / 64`),
/// clamped to `1..=4095`.
fn ssg_period(pitch: i32, ym_hz: u32) -> u16 {
    let den = u128::from(hz_q16(pitch)) * 64;
    if den == 0 {
        return 4095;
    }
    let num = u128::from(ym_hz) * 65_536;
    u16::try_from(((num + den / 2) / den).clamp(1, 4095)).unwrap_or(4095)
}

/// Exact YM2610 ADPCM-B `Delta-N` (`1..=65535`) for a sample recorded at
/// `sample_rate` Hz played at `delta_pitch` (in 1/256 semitone units relative
/// to `root_note * 256`) on a board with YM2610 clock `ym_hz`.
///
/// Nibble rate is `delta_n / 65536 * (ym_hz / 144)`, and `pitch_ratio` is Q24,
/// so `delta_n = round(sample_rate * ratio * 144 / (ym_hz * 256))`.
#[must_use]
pub fn adpcm_b_delta_n(sample_rate: u32, delta_pitch: i32, ym_hz: u32) -> u16 {
    let ratio = pitch_ratio(delta_pitch);
    let num = u128::from(sample_rate) * u128::from(ratio) * FM_PERIOD;
    let den = u128::from(ym_hz) * 256;
    if den == 0 {
        return 1;
    }
    u16::try_from(((num + den / 2) / den).clamp(1, 65_535)).unwrap_or(65_535)
}

/// Compile one Neo Geo cartridge subsong from reset.
///
/// ADPCM-A samples referenced on channels `7..13` are packed into V-A in
/// deterministic instrument ID order; ADPCM-B samples referenced on channel
/// `13` are packed into V-B in deterministic instrument ID order.
///
/// # Errors
/// Returns row diagnostics for invalid songs, conflicting voices, V-A/V-B ROM
/// overflow or strobe budget violations.
///
/// # Panics
/// Panics if the generated strobe ordering contains duplicate keys.
#[allow(clippy::too_many_lines)]
pub fn compile(song: &Song, subsong: usize, options: Options) -> Result<CompiledNeoGeo, Error> {
    if song.target != System::NeoGeo {
        return Err(Error::Target);
    }
    let board = song.render_profile.neogeo_board().ok_or(Error::Target)?;
    crate::format::validate_song(song).map_err(|error| Error::InvalidSong { error, at: None })?;
    let sub = song.subsongs.get(subsong).ok_or(Error::Subsong(subsong))?;

    let mut ref_a = BTreeSet::new();
    let mut ref_b = BTreeSet::new();
    for order in &sub.orders {
        for (ch, pat_id) in order.iter().enumerate() {
            if let Some(rows) = sub.patterns[ch].get(pat_id) {
                for row in rows {
                    if let Some(id) = row.instrument {
                        if (7..13).contains(&ch) {
                            ref_a.insert(id);
                        } else if ch == 13 {
                            ref_b.insert(id);
                        }
                    }
                }
            }
        }
    }

    let ym_hz = board.ym_hz();
    let mut packer_a = adpcm_a::CartridgePacker::new(ym_hz);
    let mut spans_a: BTreeMap<Id, AdpcmSpan> = BTreeMap::new();
    for (id, instrument) in &song.instruments {
        if !ref_a.contains(id) {
            continue;
        }
        let Instrument::AdpcmA(dac) = instrument else {
            continue;
        };
        if spans_a.contains_key(&dac.sample) {
            continue;
        }
        let sample = &song.samples[&dac.sample];
        let used = packer_a.bytes().len() / adpcm_a::PAGE_SIZE;
        let pages = adpcm_a::output_nibbles_for_ym_hz(sample.rate, sample.pcm.len(), ym_hz)
            .div_ceil(2 * adpcm_a::PAGE_SIZE);
        match packer_a.pack(sample) {
            Ok(span) => {
                spans_a.insert(dac.sample, span);
            }
            Err(_) => {
                return Err(Error::Budget {
                    at: Location {
                        subsong,
                        order: 0,
                        row: 0,
                        tick: 0,
                    },
                    limit: Limit::PcmRam,
                    required: used + pages,
                    available: adpcm_a::CART_MAX_PAGES,
                });
            }
        }
    }
    let image_a = packer_a.finish();

    let mut packer_b = adpcm_b::Packer::new();
    let mut spans_b: BTreeMap<Id, AdpcmBSpan> = BTreeMap::new();
    for (id, instrument) in &song.instruments {
        if !ref_b.contains(id) {
            continue;
        }
        let Instrument::AdpcmB(dac) = instrument else {
            continue;
        };
        if spans_b.contains_key(&dac.sample) {
            continue;
        }
        let sample = &song.samples[&dac.sample];
        let used = packer_b.bytes().len() / adpcm_b::PAGE_SIZE;
        let pages = adpcm_b::pages_for_nibbles(sample.pcm.len());
        match packer_b.pack(sample) {
            Ok(span) => {
                spans_b.insert(dac.sample, span);
            }
            Err(_) => {
                return Err(Error::Budget {
                    at: Location {
                        subsong,
                        order: 0,
                        row: 0,
                        tick: 0,
                    },
                    limit: Limit::AdpcmBRom,
                    required: used + pages,
                    available: adpcm_b::MAX_PAGES,
                });
            }
        }
    }
    let image_b = packer_b.finish();

    let limit = capacity(song.render_profile).saturating_sub(options.host_reserve);
    let mut strobes = 0usize;
    let mut dummy: Vec<Write> = Vec::new();
    let (fields, rows, loop_field) = traverse(
        song,
        subsong,
        State::default(),
        |state, mut at, speed, rows, fields| {
            let mut effects: Vec<Effects> = state
                .voices
                .iter_mut()
                .zip(rows.iter().take(7))
                .map(|(voice, row)| voice.effects(row))
                .collect();
            let adpcm_b_fx = state.adpcm_b_pitch.effects(rows[13]);
            effects.push(adpcm_b_fx);
            for tick in 0..speed {
                at.tick = tick;
                slots(at, Limit::Fields, fields.len() + 1, super::MAX_TICKS)?;
                let writes = state.field(
                    song, ym_hz, &spans_a, &spans_b, at, rows, &effects, &mut dummy,
                )?;
                slots(at, Limit::PlainSlots, writes.len(), limit)?;
                strobes += writes.len();
                slots(at, Limit::Strobes, strobes, super::MAX_STROBES)?;
                fields.push(writes);
            }
            Ok(())
        },
    )?;

    let field_ticks = board.field_ticks();
    let z80_tick = board.z80_tick();
    let first_ticks = FIRST_WRITE_T * z80_tick;
    let slot_ticks = SLOT_T * z80_tick;
    let mut events = Vec::with_capacity(strobes);
    for (field, writes) in fields.iter().enumerate() {
        let start = field as u64 * field_ticks;
        for (slot, &write) in writes.iter().enumerate() {
            events.push(TimedWrite {
                tick: start + first_ticks + slot as u64 * slot_ticks,
                seq: events.len() as u64,
                write,
            });
        }
    }
    Ok(CompiledNeoGeo {
        profile: song.render_profile,
        board,
        events: EventLog::new(events).expect("unique sequence per strobe"),
        fields,
        va: image_a.bytes,
        vb: image_b.bytes,
        loop_field,
        rows,
    })
}

#[derive(Clone, Copy, Eq, Ord, PartialEq, PartialOrd)]
struct AdpcmAVoice {
    selected: Option<Id>,
    patch: Option<Id>,
    active: bool,
    volume: u8,
    pan: u8,
    level_pan: Option<u8>,
    slide_memory: u8,
}

impl Default for AdpcmAVoice {
    fn default() -> Self {
        Self {
            selected: None,
            patch: None,
            active: false,
            volume: 31,
            pan: 3,
            level_pan: None,
            slide_memory: 0,
        }
    }
}

#[derive(Clone, Copy, Eq, Ord, PartialEq, PartialOrd)]
struct AdpcmBVoice {
    selected: Option<Id>,
    patch: Option<Id>,
    volume: u8,
    pan: u8,
    slide_memory: u8,
    last_delta: Option<u16>,
    last_level: Option<u8>,
    last_pan: Option<u8>,
}

impl Default for AdpcmBVoice {
    fn default() -> Self {
        Self {
            selected: None,
            patch: None,
            volume: 255,
            pan: 3,
            slide_memory: 0,
            last_delta: None,
            last_level: None,
            last_pan: None,
        }
    }
}

#[derive(Clone, Copy, Eq, Ord, PartialEq, PartialOrd)]
struct State {
    voices: [Voice; 7],
    adpcm_a: [AdpcmAVoice; 6],
    adpcm_b_pitch: Voice,
    adpcm_b: AdpcmBVoice,
    started: bool,
    fm_pitch: [Option<u16>; 4],
    fm_levels: [[Option<u8>; 4]; 4],
    fm_fb_alg: [Option<u8>; 4],
    fm_pan: [u8; 4],
    fm_lfo: Option<u8>,
    ssg_period: [Option<u16>; 3],
    ssg_volume: [u8; 3],
    ssg_mode: [u8; 3],
    ssg_mixer: u8,
    noise_period: Option<u8>,
}

impl Default for State {
    fn default() -> Self {
        Self {
            voices: [Voice::default(); 7],
            adpcm_a: [AdpcmAVoice::default(); 6],
            adpcm_b_pitch: Voice::default(),
            adpcm_b: AdpcmBVoice::default(),
            started: false,
            fm_pitch: [None; 4],
            fm_levels: [[None; 4]; 4],
            fm_fb_alg: [None; 4],
            fm_pan: [0xc0; 4],
            fm_lfo: None,
            ssg_period: [None; 3],
            ssg_volume: [0; 3],
            ssg_mode: [0; 3],
            ssg_mixer: 0x3f,
            noise_period: None,
        }
    }
}

fn push_reg(writes: &mut Vec<NeoGeoWrite>, bank: OpnbBank, reg: u8, value: u8) {
    writes.push(NeoGeoWrite::OpnbAddress { bank, reg });
    writes.push(NeoGeoWrite::OpnbData { bank, value });
}

impl State {
    #[allow(
        clippy::too_many_arguments,
        clippy::too_many_lines,
        clippy::needless_range_loop
    )]
    fn field(
        &mut self,
        song: &Song,
        ym_hz: u32,
        spans_a: &BTreeMap<Id, AdpcmSpan>,
        spans_b: &BTreeMap<Id, AdpcmBSpan>,
        at: Location,
        rows: &[&Row],
        effects: &[Effects],
        dummy: &mut Vec<Write>,
    ) -> Result<Vec<NeoGeoWrite>, Error> {
        dummy.clear();
        let mut prev_active = [false; 7];
        let mut triggers = [false; 7];
        for ch in 0..7 {
            let voice = &mut self.voices[ch];
            prev_active[ch] = voice.active();
            let mapped = if ch < 4 { ch } else { 6 + (ch - 4) };
            triggers[ch] = voice
                .advance(song, rows[ch], &effects[ch], mapped, at.tick, dummy)
                .map_err(|reason| Error::Voice {
                    at,
                    channel: ch,
                    reason,
                })?;
        }

        // Advance ADPCM-A1..ADPCM-A6.
        let mut adpcm_trigger = [false; 6];
        let mut adpcm_cut = [false; 6];
        let mut adpcm_was_active = [false; 6];
        for v in 0..6 {
            let ch = 7 + v;
            let row = rows[ch];
            let av = &mut self.adpcm_a[v];
            adpcm_was_active[v] = av.active;
            if at.tick == 0
                && let Some(pan) = last_raw(row, 0x21)
            {
                av.pan = pan.min(3);
            }
            let slide =
                last_raw(row, 0xA).map(|value| if value == 0 { av.slide_memory } else { value });
            if at.tick == 0
                && let Some(value) = slide
            {
                av.slide_memory = value;
            }
            let due = at.tick == last_raw(row, 0xED).unwrap_or(0);
            if due {
                if let Some(id) = row.instrument {
                    av.selected = Some(id);
                }
                if row.note == Note::Off && av.active {
                    adpcm_cut[v] = true;
                    av.active = false;
                }
                if let Note::Pitch(_) = row.note {
                    let id = av.selected.ok_or(Error::Voice {
                        at,
                        channel: ch,
                        reason: "note has no selected instrument",
                    })?;
                    if av.patch != Some(id) {
                        av.volume = 31;
                        av.patch = Some(id);
                        av.level_pan = None;
                    }
                    adpcm_trigger[v] = true;
                    av.active = true;
                }
                if let Some(volume) = row.volume {
                    av.volume = volume.min(31);
                }
            }
            if at.tick != 0
                && av.active
                && !adpcm_trigger[v]
                && let Some(slide) = slide
            {
                av.volume = u8::try_from(
                    (i16::from(av.volume) + i16::from(slide >> 4) - i16::from(slide & 15))
                        .clamp(0, 31),
                )
                .unwrap_or(31);
            }
            if last_raw(row, 0xEC) == Some(at.tick) {
                if adpcm_was_active[v] || av.active {
                    adpcm_cut[v] = true;
                }
                adpcm_trigger[v] = false;
                av.active = false;
            }
        }

        // Advance ADPCM-B (channel 13): pitch state via Voice, 0..=255 level & pan in AdpcmBVoice.
        let b_row = rows[13];
        let b_fx = &effects[7];
        let b_was_active = self.adpcm_b_pitch.active();
        let b_trigger = self
            .adpcm_b_pitch
            .advance(song, b_row, b_fx, 5, at.tick, dummy)
            .map_err(|reason| Error::Voice {
                at,
                channel: 13,
                reason,
            })?;
        if at.tick == 0
            && let Some(pan) = last_raw(b_row, 0x21)
        {
            self.adpcm_b.pan = pan.min(3);
        }
        let b_slide = last_raw(b_row, 0xA).map(|value| {
            if value == 0 {
                self.adpcm_b.slide_memory
            } else {
                value
            }
        });
        if at.tick == 0
            && let Some(value) = b_slide
        {
            self.adpcm_b.slide_memory = value;
        }
        let b_due = at.tick == last_raw(b_row, 0xED).unwrap_or(0);
        if b_due {
            if let Some(id) = b_row.instrument {
                self.adpcm_b.selected = Some(id);
            }
            if b_trigger {
                let id = self.adpcm_b.selected;
                if self.adpcm_b.patch != id {
                    self.adpcm_b.volume = 255;
                    self.adpcm_b.patch = id;
                    self.adpcm_b.last_level = None;
                    self.adpcm_b.last_pan = None;
                }
            }
            if let Some(volume) = b_row.volume {
                self.adpcm_b.volume = volume;
            }
        }
        if at.tick != 0
            && self.adpcm_b_pitch.active()
            && !b_trigger
            && let Some(slide) = b_slide
        {
            self.adpcm_b.volume = u8::try_from(
                (i16::from(self.adpcm_b.volume) + i16::from(slide >> 4) - i16::from(slide & 15))
                    .clamp(0, 255),
            )
            .unwrap_or(255);
        }
        let b_ec = b_fx.last(0xEC) == Some(at.tick);

        let mut writes = Vec::new();
        if !self.started {
            self.started = true;
            push_reg(&mut writes, OpnbBank::B, 0x01, 0x3f);
            push_reg(&mut writes, OpnbBank::A, 0x07, 0x3f);
            for i in 0..3 {
                push_reg(
                    &mut writes,
                    OpnbBank::A,
                    0x08 + u8::try_from(i).expect("SSG index"),
                    0,
                );
            }
            push_reg(&mut writes, OpnbBank::A, 0x1c, 0x00);
            push_reg(&mut writes, OpnbBank::A, 0x10, 0x01);
        }

        // FM1..FM4.
        for ch in 0..4 {
            let (bank, suffix, key_code) = FM_MAP[ch];
            let voice = &mut self.voices[ch];
            voice.update_pitch(song);
            let patch = match voice.instrument(song) {
                Some(Instrument::Fm(fm)) => Some(fm.clone()),
                _ => None,
            };
            let active = voice.active();
            let algorithm = voice.algorithm();
            let feedback = voice.feedback();
            let volume = voice.volume();
            let pitch_now = voice.pitch();
            let tl_override = [0, 1, 2, 3].map(|i| voice.tl_override(i));
            let tl_macros = MacroTarget::TL.map(|target| voice.macro_value(song, target));
            let fx = &effects[ch];
            if at.tick == 0
                && let Some(value) = fx.last(0x10)
            {
                let lfo = (value >> 1 & 8) | (value & 7);
                if self.fm_lfo != Some(lfo) {
                    self.fm_lfo = Some(lfo);
                    push_reg(&mut writes, OpnbBank::A, 0x22, lfo);
                }
            }
            let mut pan_changed = false;
            if at.tick == 0
                && let Some(value) = fx.last(0x21)
            {
                let bits = pan_bits(value.min(3));
                if bits != self.fm_pan[ch] {
                    self.fm_pan[ch] = bits;
                    pan_changed = true;
                }
            }
            let fb_alg = (feedback << 3) | algorithm;
            let ec = fx.last(0xEC) == Some(at.tick);
            let computed_tl = |i: usize, fm: &crate::FmInstrument| -> u8 {
                let mut tl = tl_override[i]
                    .or_else(|| tl_macros[i].map(|v| u8::try_from(v).unwrap_or(127)))
                    .unwrap_or(fm.operators[i].tl);
                if crate::FM_CARRIERS[usize::from(algorithm)] & (1 << i) != 0 {
                    tl = tl.saturating_add(127 - volume.min(127)).min(127);
                }
                tl
            };
            if triggers[ch]
                && let Some(fm) = &patch
            {
                if prev_active[ch] {
                    push_reg(&mut writes, OpnbBank::A, 0x28, key_code);
                }
                for (i, op) in fm.operators.iter().enumerate() {
                    let base = suffix + OP[i];
                    for (reg, value) in [
                        (0x30, (op.detune << 4) | op.multiplier),
                        (0x50, (op.rate_scale << 6) | op.attack),
                        (0x60, (u8::from(op.am) << 7) | op.decay),
                        (0x70, op.sustain_rate),
                        (0x80, (op.sustain_level << 4) | op.release),
                        (0x90, op.ssg_eg),
                    ] {
                        push_reg(&mut writes, bank, reg + base, value);
                    }
                }
                push_reg(&mut writes, bank, 0xb0 + suffix, fb_alg);
                self.fm_fb_alg[ch] = Some(fb_alg);
                push_reg(
                    &mut writes,
                    bank,
                    0xb4 + suffix,
                    self.fm_pan[ch] | (fm.ams << 4) | fm.fms,
                );
                let packed = fm_pitch(pitch_now, ym_hz);
                let [lo, hi] = packed.to_le_bytes();
                push_reg(&mut writes, bank, 0xa4 + suffix, hi);
                push_reg(&mut writes, bank, 0xa0 + suffix, lo);
                self.fm_pitch[ch] = Some(packed);
                for i in 0..4 {
                    let tl = computed_tl(i, fm);
                    push_reg(&mut writes, bank, 0x40 + OP[i] + suffix, tl);
                    self.fm_levels[ch][i] = Some(tl);
                }
                push_reg(&mut writes, OpnbBank::A, 0x28, 0xf0 | key_code);
            } else if ec {
                push_reg(&mut writes, OpnbBank::A, 0x28, key_code);
                for i in 0..4 {
                    push_reg(&mut writes, bank, 0x40 + OP[i] + suffix, 127);
                    self.fm_levels[ch][i] = Some(127);
                }
            } else if active && let Some(fm) = &patch {
                let packed = fm_pitch(pitch_now, ym_hz);
                if self.fm_pitch[ch] != Some(packed) {
                    let [lo, hi] = packed.to_le_bytes();
                    push_reg(&mut writes, bank, 0xa4 + suffix, hi);
                    push_reg(&mut writes, bank, 0xa0 + suffix, lo);
                    self.fm_pitch[ch] = Some(packed);
                }
                if self.fm_fb_alg[ch] != Some(fb_alg) {
                    push_reg(&mut writes, bank, 0xb0 + suffix, fb_alg);
                    self.fm_fb_alg[ch] = Some(fb_alg);
                }
                if pan_changed {
                    push_reg(
                        &mut writes,
                        bank,
                        0xb4 + suffix,
                        self.fm_pan[ch] | (fm.ams << 4) | fm.fms,
                    );
                }
                for i in 0..4 {
                    let tl = computed_tl(i, fm);
                    if self.fm_levels[ch][i] != Some(tl) {
                        push_reg(&mut writes, bank, 0x40 + OP[i] + suffix, tl);
                        self.fm_levels[ch][i] = Some(tl);
                    }
                }
            } else if prev_active[ch] {
                push_reg(&mut writes, OpnbBank::A, 0x28, key_code);
            }
            voice.finish_tick(song);
        }

        // SSG1..SSG3.
        let mut mixer_bits = [(true, true); 3];
        for i in 0..3 {
            let ch = 4 + i;
            let voice = &mut self.voices[ch];
            voice.update_pitch(song);
            let active = voice.active();
            let fx = &effects[ch];
            if at.tick == 0 {
                if let Some(mode) = fx.last(0x20) {
                    self.ssg_mode[i] = mode.min(3);
                }
                if let Some(period) = fx.last(0x22) {
                    let period = period.min(31);
                    if self.noise_period != Some(period) {
                        push_reg(&mut writes, OpnbBank::A, 0x06, period);
                        self.noise_period = Some(period);
                    }
                }
            }
            let mode = self.ssg_mode[i];
            let macro_noise = if active {
                voice.macro_value(song, MacroTarget::Noise)
            } else {
                None
            };
            if let Some(value) = macro_noise {
                let period = u8::try_from(value.clamp(0, 31)).unwrap_or(31);
                if self.noise_period != Some(period) {
                    push_reg(&mut writes, OpnbBank::A, 0x06, period);
                    self.noise_period = Some(period);
                }
            }
            let volume_value = if active && mode != 3 {
                voice.macro_value(song, MacroTarget::Volume).map_or_else(
                    || voice.volume().min(15),
                    |v| u8::try_from(v.clamp(0, 15)).unwrap_or(15),
                )
            } else {
                0
            };
            let index = u8::try_from(i).expect("SSG index");
            if volume_value != self.ssg_volume[i] {
                push_reg(&mut writes, OpnbBank::A, 0x08 + index, volume_value);
                self.ssg_volume[i] = volume_value;
            }
            if active && mode != 3 {
                let period = ssg_period(voice.pitch(), ym_hz);
                if self.ssg_period[i] != Some(period) {
                    let [lo, hi] = period.to_le_bytes();
                    push_reg(&mut writes, OpnbBank::A, 2 * index, lo);
                    push_reg(&mut writes, OpnbBank::A, 2 * index + 1, hi);
                    self.ssg_period[i] = Some(period);
                }
            }
            let tone_enabled = active && (mode == 0 || mode == 2);
            let noise_enabled =
                active && mode != 3 && (mode == 1 || mode == 2 || macro_noise.is_some());
            mixer_bits[i] = (!tone_enabled, !noise_enabled);
            voice.finish_tick(song);
        }
        let mut mixer = 0x3fu8;
        for (i, (tone_disabled, noise_disabled)) in mixer_bits.iter().enumerate() {
            if !tone_disabled {
                mixer &= !(1 << i);
            }
            if !noise_disabled {
                mixer &= !(1 << (3 + i));
            }
        }
        if mixer != self.ssg_mixer {
            push_reg(&mut writes, OpnbBank::A, 0x07, mixer);
            self.ssg_mixer = mixer;
        }

        // ADPCM-A1..ADPCM-A6 (bank B).
        for v in 0..6 {
            let ch = 7 + v;
            let index = u8::try_from(v).expect("ADPCM-A index");
            let av = &mut self.adpcm_a[v];
            if adpcm_trigger[v] {
                if adpcm_was_active[v] {
                    push_reg(&mut writes, OpnbBank::B, 0x00, 0x80 | (1 << index));
                }
                let level = pan_bits(av.pan) | av.volume.min(31);
                push_reg(&mut writes, OpnbBank::B, 0x08 + index, level);
                av.level_pan = Some(level);
                let Some(id) = av.selected else {
                    return Err(Error::Voice {
                        at,
                        channel: ch,
                        reason: "note has no selected instrument",
                    });
                };
                let span = song
                    .instruments
                    .get(&id)
                    .and_then(|inst| match inst {
                        Instrument::AdpcmA(dac) => spans_a.get(&dac.sample).copied(),
                        _ => None,
                    })
                    .ok_or(Error::Voice {
                        at,
                        channel: ch,
                        reason: "ADPCM-A instrument has no packed sample",
                    })?;
                let [start_lo, start_hi] = span.start_page.to_le_bytes();
                let [end_lo, end_hi] = span.end_page.to_le_bytes();
                push_reg(&mut writes, OpnbBank::B, 0x10 + index, start_lo);
                push_reg(&mut writes, OpnbBank::B, 0x18 + index, start_hi);
                push_reg(&mut writes, OpnbBank::B, 0x20 + index, end_lo);
                push_reg(&mut writes, OpnbBank::B, 0x28 + index, end_hi);
                push_reg(&mut writes, OpnbBank::B, 0x00, 1 << index);
            } else if adpcm_cut[v] {
                push_reg(&mut writes, OpnbBank::B, 0x00, 0x80 | (1 << index));
            } else if av.active {
                let level = pan_bits(av.pan) | av.volume.min(31);
                if av.level_pan != Some(level) {
                    push_reg(&mut writes, OpnbBank::B, 0x08 + index, level);
                    av.level_pan = Some(level);
                }
            }
        }

        // ADPCM-B (channel 13, bank A registers $10..=$1B).
        self.adpcm_b_pitch.update_pitch(song);
        let b_active = self.adpcm_b_pitch.active();
        let b_pitch = self.adpcm_b_pitch.pitch();
        let b_patch = match self.adpcm_b_pitch.instrument(song) {
            Some(Instrument::AdpcmB(dac)) => Some(*dac),
            _ => None,
        };
        if b_trigger && let Some(dac) = b_patch {
            let span = spans_b.get(&dac.sample).copied().ok_or(Error::Voice {
                at,
                channel: 13,
                reason: "ADPCM-B instrument has no packed sample",
            })?;
            if b_was_active {
                push_reg(&mut writes, OpnbBank::A, 0x10, 0x01);
            }
            let [start_lo, start_hi] = span.start_page.to_le_bytes();
            let [end_lo, end_hi] = span.end_page.to_le_bytes();
            let delta = adpcm_b_delta_n(span.rate, b_pitch - i32::from(dac.root_note) * 256, ym_hz);
            let [delta_lo, delta_hi] = delta.to_le_bytes();
            let pan = pan_bits(self.adpcm_b.pan);
            let level = self.adpcm_b.volume;
            push_reg(&mut writes, OpnbBank::A, 0x12, start_lo);
            push_reg(&mut writes, OpnbBank::A, 0x13, start_hi);
            push_reg(&mut writes, OpnbBank::A, 0x14, end_lo);
            push_reg(&mut writes, OpnbBank::A, 0x15, end_hi);
            push_reg(&mut writes, OpnbBank::A, 0x19, delta_lo);
            push_reg(&mut writes, OpnbBank::A, 0x1a, delta_hi);
            push_reg(&mut writes, OpnbBank::A, 0x1b, level);
            push_reg(&mut writes, OpnbBank::A, 0x11, pan);
            push_reg(
                &mut writes,
                OpnbBank::A,
                0x10,
                if span.repeat { 0x90 } else { 0x80 },
            );
            self.adpcm_b.last_delta = Some(delta);
            self.adpcm_b.last_level = Some(level);
            self.adpcm_b.last_pan = Some(pan);
        } else if b_ec || (!b_active && b_was_active) {
            push_reg(&mut writes, OpnbBank::A, 0x10, 0x01);
            self.adpcm_b.last_delta = None;
        } else if b_active && let Some(dac) = b_patch {
            if let Some(span) = spans_b.get(&dac.sample).copied() {
                let delta =
                    adpcm_b_delta_n(span.rate, b_pitch - i32::from(dac.root_note) * 256, ym_hz);
                if self.adpcm_b.last_delta != Some(delta) {
                    let [delta_lo, delta_hi] = delta.to_le_bytes();
                    push_reg(&mut writes, OpnbBank::A, 0x19, delta_lo);
                    push_reg(&mut writes, OpnbBank::A, 0x1a, delta_hi);
                    self.adpcm_b.last_delta = Some(delta);
                }
            }
            let level = self.adpcm_b.volume;
            if self.adpcm_b.last_level != Some(level) {
                push_reg(&mut writes, OpnbBank::A, 0x1b, level);
                self.adpcm_b.last_level = Some(level);
            }
            let pan = pan_bits(self.adpcm_b.pan);
            if self.adpcm_b.last_pan != Some(pan) {
                push_reg(&mut writes, OpnbBank::A, 0x11, pan);
                self.adpcm_b.last_pan = Some(pan);
            }
        }
        self.adpcm_b_pitch.finish_tick(song);

        Ok(writes)
    }
}
