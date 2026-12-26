// SPDX-License-Identifier: MPL-2.0
//! Tracker compilation for the Atari 2600 TIA.
//!
//! The TIA has two audio channels with three registers each: AUDC picks one
//! of sixteen waveforms, AUDF divides the audio clock by 1–32 and AUDV sets
//! the level. A tracker note becomes an AUDC/AUDF pair and a volume. There
//! are no envelopes or key-on events, so a field (one video frame) writes
//! only the registers whose value changed.
//!
//! # Pitch
//!
//! One waveform shift takes AUDF + 1 audio dividers, and a divider is 114
//! colour clocks on average (`top_tia::audio::DIVIDER_CLOCKS`). A waveform has
//! a mean cycle of a whole or fractional number of shifts
//! (`top_tia::audio::MEAN_CYCLE`), so
//!
//! ```text
//! frequency = colour_clock_rate / (114 × (AUDF + 1) × cycle)
//! ```
//!
//! The compiler picks the AUDF whose frequency is nearest to the note and
//! clamps it to 0..=31. Divide-by-two cannot reach the lower octaves, and
//! divide-by-93 cannot reach the upper ones. Use [`tuning`] to read the range.
//!
//! # Driver schedule
//!
//! The export driver (`firmware/a2600-sound/player.s`) runs one field per
//! video frame and writes one register on each of six consecutive scanlines.
//! The write is the first instruction after a WSYNC release, so it takes
//! effect at a fixed colour clock of its line. Time zero is the start of the
//! first field's scanline 0.
//!
//! | Field line | Event |
//! |---:|---|
//! | 0–2 | VSYNC |
//! | 3 | VSYNC off, header decode |
//! | 4 + k | write slot k (k = 0..=5) |
//! | 10 … | pad to the frame length |

use top_sound_rig::{
    EventLog, TimedWrite,
    a2600::{CLOCK_TICKS, DIVIDER_CLOCKS, LINE_TICKS, TiaRegister, TiaWrite, mean_cycle},
};

use super::{
    Error, Limit, Location, Options, slots, traverse,
    voice::{Voice, hz_q16, nearest_pitch},
};
use crate::{Instrument, MacroTarget, RenderProfile, Row, Song, System, driver::Write};

/// Write slots in one field: one per audio register.
pub const SLOTS: usize = 6;
/// Scanline of a field in which slot 0 writes.
pub const FIRST_WRITE_LINE: u64 = 4;
/// Colour clocks from the start of the line to the effect of a write that is
/// the first instruction after WSYNC: a four-cycle `STA zp,X` completes in CPU
/// cycle 4 and affects clock 12 (ADR-0020, one bus cycle and its ties).
pub const WRITE_CLOCK: u64 = 12;

/// A compiled TIA subsong.
#[derive(Debug)]
pub struct CompiledTia {
    pub profile: RenderProfile,
    pub events: EventLog<TiaWrite>,
    /// The writes of each field in slot order.
    pub fields: Vec<Vec<TiaWrite>>,
    pub loop_field: Option<usize>,
    pub rows: Vec<(Location, usize)>,
}

impl CompiledTia {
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

/// The rig tick of write slot `slot` of field `field`.
#[must_use]
pub fn slot_tick(profile: RenderProfile, field: usize, slot: usize) -> u64 {
    field as u64 * profile.field_ticks()
        + (FIRST_WRITE_LINE + slot as u64) * LINE_TICKS
        + WRITE_CLOCK * CLOCK_TICKS
}

/// Where a note falls on one waveform.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Tuning {
    /// The divider register (0..=31).
    pub audf: u8,
    /// Whether the note is within a quarter tone of the register's pitch
    /// before clamping, so the note is not out of the waveform's range.
    pub in_range: bool,
}

fn colour_ticks(profile: RenderProfile) -> u64 {
    if profile.is_a7800() {
        top_sound_rig::a7800::COLOUR_TICKS
    } else {
        CLOCK_TICKS
    }
}

/// Choose AUDF for a pitch in 1/256 semitones on waveform `audc`. A waveform
/// without a rising edge (AUDC 0 and 11) returns `None`.
///
/// # Panics
/// Never in practice: the divisor is clamped to the five-bit register first.
#[must_use]
pub fn tuning(profile: RenderProfile, audc: u8, pitch: i32) -> Option<Tuning> {
    let cycle = u128::from(mean_cycle(audc)?);
    let hz = u128::from(profile.tick_hz());
    // divisor = AUDF + 1 = colour rate / (114 * cycle * f), with the cycle in
    // 1/128 shifts. The colour rate is hz / ticks per colour clock and `hz_q16` carries 16
    // fractional bits.
    let numerator = hz * 65_536 * 128;
    let denominator = u128::from(colour_ticks(profile))
        * u128::from(DIVIDER_CLOCKS)
        * cycle
        * u128::from(hz_q16(pitch).max(1));
    let divisor = (numerator + denominator / 2) / denominator;
    let clamped = divisor.clamp(1, 32);
    // Compare the register's pitch with the note: within a quarter tone is
    // within 2^(1/24) of the requested divisor, about 3 %.
    let in_range = divisor == clamped || divisor.abs_diff(clamped) * 100 <= clamped * 3;
    Some(Tuning {
        audf: u8::try_from(clamped - 1).expect("5-bit divider"),
        in_range,
    })
}

/// The pitch waveform `audc` sounds at divider `audf` (0..=31), in 1/256
/// semitones. The 32 values of one waveform are its whole pitch set. A
/// waveform without a rising edge (AUDC 0 and 11) returns `None`.
///
/// # Panics
/// Never in practice: an audio frequency fits 48 bits with its fraction.
#[must_use]
#[allow(clippy::similar_names)]
pub fn sounding_pitch(profile: RenderProfile, audc: u8, audf: u8) -> Option<i32> {
    let cycle = u128::from(mean_cycle(audc)?);
    let numerator = u128::from(profile.tick_hz()) * 65_536 * 128;
    let denominator = u128::from(colour_ticks(profile))
        * u128::from(DIVIDER_CLOCKS)
        * cycle
        * (u128::from(audf & 31) + 1);
    Some(nearest_pitch(
        u64::try_from(numerator / denominator).expect("an audio frequency"),
    ))
}

/// The tuning error of a note on waveform `audc`: the pitch of the register
/// [`tuning`] picks minus the note, in 1/256 semitones. Negative is flat.
#[must_use]
pub fn tuning_error(profile: RenderProfile, audc: u8, pitch: i32) -> Option<i32> {
    let chosen = tuning(profile, audc, pitch)?;
    Some(sounding_pitch(profile, audc, chosen.audf)? - pitch)
}

/// Compile a cartridge-oriented stream for a TIA subsong.
///
/// # Errors
/// Returns row diagnostics for invalid songs or conflicting voices.
///
/// # Panics
/// Panics if the generated strobe ordering contains duplicate keys.
pub fn compile(song: &Song, subsong: usize, _options: Options) -> Result<CompiledTia, Error> {
    if !song.render_profile.is_a2600() || song.target != System::A2600 {
        return Err(Error::Target);
    }
    let mut strobes = 0;
    let (fields, rows, loop_field) = traverse(
        song,
        subsong,
        State::default(),
        |state, mut at, speed, rows, fields| {
            let effects = state.effects(rows);
            for tick in 0..speed {
                at.tick = tick;
                slots(at, Limit::Fields, fields.len() + 1, super::MAX_TICKS)?;
                let writes = state.field(song, at, rows, &effects)?;
                slots(at, Limit::PlainSlots, writes.len(), SLOTS)?;
                strobes += writes.len();
                slots(at, Limit::Strobes, strobes, super::MAX_STROBES)?;
                fields.push(writes);
            }
            Ok(())
        },
    )?;
    let mut events = Vec::with_capacity(strobes);
    for (field, writes) in fields.iter().enumerate() {
        for (slot, &write) in writes.iter().enumerate() {
            events.push(TimedWrite {
                tick: slot_tick(song.render_profile, field, slot),
                seq: events.len() as u64,
                write,
            });
        }
    }
    Ok(CompiledTia {
        profile: song.render_profile,
        events: EventLog::new(events).expect("unique sequence per strobe"),
        fields,
        loop_field,
        rows,
    })
}

#[derive(Clone, Copy, Default, Eq, Ord, PartialEq, PartialOrd)]
pub(super) struct State {
    voices: [Voice; 2],
    /// Values the driver has written, in [`TiaRegister`] order. The driver
    /// zeroes every audio register at power-on.
    registers: [u8; 6],
}

impl State {
    pub(super) fn effects(&mut self, rows: &[&Row]) -> Vec<super::voice::Effects> {
        self.voices
            .iter_mut()
            .zip(rows)
            .map(|(voice, row)| voice.effects(row))
            .collect()
    }

    pub(super) fn field(
        &mut self,
        song: &Song,
        at: Location,
        rows: &[&Row],
        effects: &[super::voice::Effects],
    ) -> Result<Vec<TiaWrite>, Error> {
        let mut writes = Vec::new();
        for (channel, (row, effects)) in rows.iter().zip(effects).enumerate() {
            // Voice uses MD indices 6.. for PSG semantics: volume 0–15 and no
            // YM writes.
            let mut unused: Vec<Write> = Vec::new();
            self.voices[channel]
                .advance(song, row, effects, 6 + channel, at.tick, &mut unused)
                .map_err(|reason| Error::Voice {
                    at,
                    channel,
                    reason,
                })?;
            debug_assert!(unused.is_empty());
            let voice = &mut self.voices[channel];
            voice.update_pitch(song);
            let mut want = [None; 3];
            if voice.active()
                && let Some(Instrument::Tia(tia)) = voice.instrument(song)
            {
                let audc = voice
                    .macro_value(song, MacroTarget::Noise)
                    .map_or(tia.waveform, clamp4);
                want[0] = Some(audc);
                want[1] = tuning(song.render_profile, audc, voice.pitch()).map(|t| t.audf);
                let volume = voice
                    .macro_value(song, MacroTarget::Volume)
                    .map_or(voice.volume(), clamp4);
                want[2] = Some(volume);
            } else {
                // A silent voice keeps its waveform and divider.
                want[2] = Some(0);
            }
            voice.finish_tick(song);
            let channel_index = u8::try_from(channel).expect("two channels");
            for (first, value) in [TiaRegister::Audc0, TiaRegister::Audf0, TiaRegister::Audv0]
                .into_iter()
                .zip(want)
            {
                let register = TiaRegister::from_index(first.index() + channel_index)
                    .expect("six audio registers");
                if let Some(value) = value
                    && self.registers[usize::from(register.index())] != value
                {
                    self.registers[usize::from(register.index())] = value;
                    writes.push(TiaWrite { register, value });
                }
            }
        }
        Ok(writes)
    }
}

pub(super) fn clamp4(value: i16) -> u8 {
    u8::try_from(value.clamp(0, 15)).expect("four-bit value")
}
