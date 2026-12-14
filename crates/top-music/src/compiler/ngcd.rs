// SPDX-License-Identifier: MPL-2.0
//! Tracker compilation for the Neo Geo CD YM2610 (OPNB).
//!
//! FM1..FM4 and SSG1..SSG3 reuse the shared [`super::voice::Voice`] state
//! machine (advancing it against a discarded Mega Drive write sink, as the
//! SMS compiler does) and project its state onto YM2610 registers; the
//! ADPCM-A voices keep a small dedicated state because they play packed
//! samples at the fixed hardware rate instead of a pitch. Hardware
//! register semantics follow `crates/top-opnb/src/{lib,fm,ssg,adpcm}.rs`:
//! FM channels live in banks A/B at suffixes 1 and 2 only, the SSG mixer
//! register `$07` uses active-low tone/noise disable bits, and ADPCM-A
//! voices are programmed on bank B.
//!
//! SSG noise rule: effect `0x20` selects the mode per voice (0 = tone,
//! 1 = noise, 2 = tone+noise, 3 = mute) and effect `0x22` sets the shared
//! noise period (0..=31). When a `noise` macro lane is present on an
//! active SSG voice, its value (0..=7, validated) is used as the shared
//! noise period for that tick and noise is enabled in the mixer in
//! addition to the mode's tone source, unless the mode is mute. As with
//! the other 8-bit/NGCD projections, channels processed later in the
//! same tick win the shared period register.

use std::collections::{BTreeMap, BTreeSet};

use top_sound_rig::{
    EventLog, TimedWrite,
    ngcd::{FIELD_TICKS, NgcdWrite, OpnbBank},
};

use super::{
    Error, Limit, Location, Options, slots, traverse,
    voice::{Effects, Voice, hz_q16},
};
use crate::{
    Id, Instrument, MacroTarget, Note, RenderProfile, Row, Song, System,
    adpcm_a::{self, AdpcmSpan},
    driver::Write,
};

/// Native Z80 T-states between consecutive NGCD strobes.
pub const Z80_TICK: u64 = 1_764;
/// Native Z80 T-states from the field marker to the first write,
/// measured on the NGCD core (`firmware/ngcd-sound/player.s`).
pub const FIRST_WRITE_T: u64 = 159;
/// Native Z80 T-states between output slots, measured on the NGCD
/// core. One strobe slot is `SLOT_T * Z80_TICK` NGCD ticks (152 YM
/// clocks), above the 83-clock busy wait between YM2610 register
/// accesses, and a multiple of four T so the HALT polling phase
/// repeats every field.
pub const SLOT_T: u64 = 76;

const SLOT_TICKS: u64 = SLOT_T * Z80_TICK;
const FIRST_TICKS: u64 = FIRST_WRITE_T * Z80_TICK;
/// Z80 T-states reserved outside the strobe window per field: NMI
/// entry/return, `wait:` checks and marker store (265 T), post-slot
/// footer and pre-HALT `wait:` checks (172 T), plus margin (203 T)
/// so a full-capacity field always reaches `HALT` before the next
/// `VBlank` NMI.
const FIELD_RESERVE_T: u64 = 640;
const RESERVE_TICKS: u64 = FIELD_RESERVE_T * Z80_TICK;
/// YM2610 input clock in Hz (`crates/top-opnb` grid).
const OPNB_CLOCK_HZ: u128 = 8_056_000;
/// FM phase-accumulator input clocks per period (`FM_PERIOD = 144`).
const FM_PERIOD: u128 = 144;
/// Musical operator order offsets within an FM register group.
const OP: [u8; 4] = [0, 8, 4, 12];
/// (bank, suffix, key code) for FM1..FM4. Suffixes 0 and 3 are ignored
/// by the YM2610 and are never written.
const FM_MAP: [(OpnbBank, u8, u8); 4] = [
    (OpnbBank::A, 1, 1),
    (OpnbBank::A, 2, 2),
    (OpnbBank::B, 1, 5),
    (OpnbBank::B, 2, 6),
];

/// A compiled Neo Geo CD subsong: strobe events, the packed PCM RAM image
/// they address, and the per-field write lists they were built from.
#[derive(Debug)]
pub struct CompiledNgcd {
    pub profile: RenderProfile,
    pub events: EventLog<NgcdWrite>,
    pub fields: Vec<Vec<NgcdWrite>>,
    pub pcm: Vec<u8>,
    pub loop_field: Option<usize>,
    pub rows: Vec<(Location, usize)>,
}

impl CompiledNgcd {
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

/// Strobes that fit inside one field while keeping [`FIELD_RESERVE_T`]
/// free for NMI entry, `wait:` flag checks and field-footer dispatch.
#[must_use]
pub fn capacity(profile: RenderProfile) -> usize {
    let field = profile.field_ticks();
    let overhead = FIRST_TICKS + RESERVE_TICKS;
    if field <= overhead {
        0
    } else {
        usize::try_from((field - overhead) / SLOT_TICKS + 1).unwrap_or(0)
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

/// Exact YM2610 FM pitch: 3-bit block and 11-bit F-number packed as
/// `block << 11 | fnum`, computed with wide integer arithmetic.
fn fm_pitch(pitch: i32) -> u16 {
    let block = u128::from(u32::try_from(pitch.div_euclid(12 * 256).clamp(0, 7)).unwrap_or(0));
    let den = (OPNB_CLOCK_HZ << block) * 65_536;
    let fnum = ((u128::from(hz_q16(pitch)) * FM_PERIOD * (1u128 << 21) + den / 2) / den).min(2047);
    u16::try_from((block << 11) | fnum).unwrap_or(0)
}

/// Exact SSG tone period: the SSG counters step at the YM clock divided
/// by 64 (`8_056_000 / 64 = 125_875`), clamped to 1..=4095.
fn ssg_period(pitch: i32) -> u16 {
    let den = u128::from(hz_q16(pitch));
    if den == 0 {
        return 4095;
    }
    u16::try_from(((125_875u128 * 65_536 + den / 2) / den).clamp(1, 4095)).unwrap_or(4095)
}

/// Compile one subsong from reset.
///
/// Only ADPCM-A samples referenced on ADPCM-A channels (`7..13`) by the
/// compiled subsong's orders are packed into PCM RAM, in deterministic
/// instrument ID order; `Sample::loop_bounds` is ignored because YM2610
/// ADPCM-A playback is hardware one-shot.
///
/// # Errors
/// Returns row diagnostics for invalid songs, conflicting voices, PCM RAM
/// overflow (`Limit::PcmRam`) or strobe budget violations.
///
/// # Panics
/// Panics if the generated strobe ordering contains duplicate keys.
pub fn compile(song: &Song, subsong: usize, options: Options) -> Result<CompiledNgcd, Error> {
    if song.target != System::Ngcd {
        return Err(Error::Target);
    }
    crate::format::validate_song(song).map_err(|error| Error::InvalidSong { error, at: None })?;
    let sub = song.subsongs.get(subsong).ok_or(Error::Subsong(subsong))?;
    let mut referenced = BTreeSet::new();
    for order in &sub.orders {
        for (ch, pat_id) in order.iter().enumerate().skip(7) {
            if let Some(rows) = sub.patterns[ch].get(pat_id) {
                for row in rows {
                    if let Some(id) = row.instrument {
                        referenced.insert(id);
                    }
                }
            }
        }
    }
    // Pre-pack every sample referenced by an active ADPCM-A instrument in
    // this subsong, in deterministic instrument ID order, packing each
    // sample once.
    let mut packer = adpcm_a::Packer::new();
    let mut spans: BTreeMap<Id, AdpcmSpan> = BTreeMap::new();
    for (id, instrument) in &song.instruments {
        if !referenced.contains(id) {
            continue;
        }
        let Instrument::AdpcmA(dac) = instrument else {
            continue;
        };
        if spans.contains_key(&dac.sample) {
            continue;
        }
        let sample = &song.samples[&dac.sample];
        let used = packer.bytes().len() / adpcm_a::PAGE_SIZE;
        let pages =
            adpcm_a::output_nibbles(sample.rate, sample.pcm.len()).div_ceil(2 * adpcm_a::PAGE_SIZE);
        match packer.pack(sample) {
            Ok(span) => {
                spans.insert(dac.sample, span);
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
                    available: adpcm_a::MAX_PAGES,
                });
            }
        }
    }
    let image = packer.finish();

    let limit = capacity(song.render_profile).saturating_sub(options.host_reserve);
    let mut strobes = 0usize;
    let mut dummy: Vec<Write> = Vec::new();
    let (fields, rows, loop_field) = traverse(
        song,
        subsong,
        State::default(),
        |state, mut at, speed, rows, fields| {
            let effects: Vec<Effects> = state
                .voices
                .iter_mut()
                .zip(rows.iter().take(7))
                .map(|(voice, row)| voice.effects(row))
                .collect();
            for tick in 0..speed {
                at.tick = tick;
                slots(at, Limit::Fields, fields.len() + 1, super::MAX_TICKS)?;
                let writes = state.field(song, &spans, at, rows, &effects, &mut dummy)?;
                slots(at, Limit::PlainSlots, writes.len(), limit)?;
                strobes += writes.len();
                slots(at, Limit::Strobes, strobes, super::MAX_STROBES)?;
                fields.push(writes);
            }
            Ok(())
        },
    )?;
    let mut events = Vec::with_capacity(strobes);
    for (field, writes) in fields.iter().enumerate() {
        let start = field as u64 * FIELD_TICKS;
        for (slot, &write) in writes.iter().enumerate() {
            events.push(TimedWrite {
                tick: start + FIRST_TICKS + slot as u64 * SLOT_TICKS,
                seq: events.len() as u64,
                write,
            });
        }
    }
    Ok(CompiledNgcd {
        profile: song.render_profile,
        events: EventLog::new(events).expect("unique sequence per strobe"),
        fields,
        pcm: image.bytes,
        loop_field,
        rows,
    })
}

#[derive(Clone, Copy, Eq, Ord, PartialEq, PartialOrd)]
struct AdpcmVoice {
    selected: Option<Id>,
    patch: Option<Id>,
    active: bool,
    volume: u8,
    pan: u8,
    level_pan: Option<u8>,
    slide_memory: u8,
}

impl Default for AdpcmVoice {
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
struct State {
    voices: [Voice; 7],
    adpcm: [AdpcmVoice; 6],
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
            adpcm: [AdpcmVoice::default(); 6],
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

fn push_reg(writes: &mut Vec<NgcdWrite>, bank: OpnbBank, reg: u8, value: u8) {
    writes.push(NgcdWrite::OpnbAddress { bank, reg });
    writes.push(NgcdWrite::OpnbData { bank, value });
}

impl State {
    // One tick of all thirteen channels: advance, then project FM, SSG
    // and ADPCM-A registers in channel order.
    #[allow(
        clippy::too_many_arguments,
        clippy::too_many_lines,
        clippy::needless_range_loop
    )]
    fn field(
        &mut self,
        song: &Song,
        spans: &BTreeMap<Id, AdpcmSpan>,
        at: Location,
        rows: &[&Row],
        effects: &[Effects],
        dummy: &mut Vec<Write>,
    ) -> Result<Vec<NgcdWrite>, Error> {
        dummy.clear();
        // Advance phase: shared voices 0..7 (FM1..FM4, SSG1..SSG3 mapped
        // onto the PSG voice indices 6..8), then the ADPCM-A voices.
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
        let mut adpcm_trigger = [false; 6];
        let mut adpcm_cut = [false; 6];
        let mut adpcm_was_active = [false; 6];
        for v in 0..6 {
            let ch = 7 + v;
            let row = rows[ch];
            let av = &mut self.adpcm[v];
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
            if at.tick != 0 && av.active && !adpcm_trigger[v] {
                if let Some(slide) = slide {
                    av.volume = u8::try_from(
                        (i16::from(av.volume) + i16::from(slide >> 4) - i16::from(slide & 15))
                            .clamp(0, 31),
                    )
                    .unwrap_or(31);
                }
            }
            if last_raw(row, 0xEC) == Some(at.tick) {
                if adpcm_was_active[v] || av.active {
                    adpcm_cut[v] = true;
                }
                adpcm_trigger[v] = false;
                av.active = false;
            }
        }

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
            if at.tick == 0 {
                if let Some(value) = fx.last(0x10) {
                    let lfo = (value >> 1 & 8) | (value & 7);
                    if self.fm_lfo != Some(lfo) {
                        self.fm_lfo = Some(lfo);
                        push_reg(&mut writes, OpnbBank::A, 0x22, lfo);
                    }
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
                let packed = fm_pitch(pitch_now);
                push_reg(
                    &mut writes,
                    bank,
                    0xa4 + suffix,
                    u8::try_from(packed >> 8).unwrap_or(0),
                );
                push_reg(&mut writes, bank, 0xa0 + suffix, (packed & 0xff) as u8);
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
                let packed = fm_pitch(pitch_now);
                if self.fm_pitch[ch] != Some(packed) {
                    push_reg(
                        &mut writes,
                        bank,
                        0xa4 + suffix,
                        u8::try_from(packed >> 8).unwrap_or(0),
                    );
                    push_reg(&mut writes, bank, 0xa0 + suffix, (packed & 0xff) as u8);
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
                let period = ssg_period(voice.pitch());
                if self.ssg_period[i] != Some(period) {
                    push_reg(&mut writes, OpnbBank::A, 2 * index, (period & 0xff) as u8);
                    push_reg(
                        &mut writes,
                        OpnbBank::A,
                        2 * index + 1,
                        u8::try_from(period >> 8).unwrap_or(0),
                    );
                    self.ssg_period[i] = Some(period);
                }
            }
            let tone_enabled = active && (mode == 0 || mode == 2);
            let noise_enabled =
                active && mode != 3 && (mode == 1 || mode == 2 || macro_noise.is_some());
            // Active-low disable bits: a cleared bit enables the source.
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

        // ADPCM-A1..ADPCM-A6 (bank B only; never bank A $10..=$1B).
        for v in 0..6 {
            let ch = 7 + v;
            let index = u8::try_from(v).expect("ADPCM-A index");
            let av = &mut self.adpcm[v];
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
                        Instrument::AdpcmA(dac) => spans.get(&dac.sample).copied(),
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
        Ok(writes)
    }
}
