// SPDX-License-Identifier: MPL-2.0
//! Tracker compilation for the Neo Geo Pocket T6W28 and direct DACs.
//!
//! A driver field is [`FIELD_TICKS`] scheduler ticks. The first write of a
//! field is [`FIRST_TICK`] ticks after the field starts, and later writes are
//! [`SLOT_TICKS`] apart. Those offsets are the editor's schedule. The Z80
//! player's wait loop is a pad and is not locked to them.
//!
//! A stable T6W28 period `N` toggles every `N + 1` visits. Visits are 192 kHz,
//! and a cycle is two toggles, so the tone frequency is `96_000 / (N + 1)`.

use top_sound_rig::{
    EventLog, TimedWrite,
    ngp::{FIELD_TICKS, NgpWrite, Port, TICKS_PER_SECOND},
};

use super::{
    Error, Limit, Location, Options, slots, traverse,
    voice::{Voice, hz_q16},
};
use crate::{Instrument, MacroTarget, Row, Sample, Song, System};

/// Writes one field may carry. The stream count is seven bits, and 96 leaves
/// room for the player's per-write instructions inside the field.
pub const MAX_WRITES: usize = 96;
/// Scheduler ticks from the start of a field to its first write.
pub const FIRST_TICK: u64 = 256;
/// Scheduler ticks between writes in one field.
pub const SLOT_TICKS: u64 = 192;
/// Tone frequency numerator: half of the 192 kHz visit rate.
const TONE_HZ: u128 = 96_000;

/// A compiled Pocket subsong.
#[derive(Debug)]
pub struct CompiledNgp {
    /// The profile the stream was compiled for.
    pub profile: crate::RenderProfile,
    /// Effect-time writes for the rig.
    pub events: EventLog<NgpWrite>,
    /// The writes of each field, in the order the player stores them.
    pub fields: Vec<Vec<NgpWrite>>,
    /// First field of the loop, when the arrangement jumps backwards.
    pub loop_field: Option<usize>,
    /// Each visited row and the first field compiled from it.
    pub rows: Vec<(Location, usize)>,
}

impl CompiledNgp {
    /// Exclusive end of the last field, in scheduler ticks.
    #[must_use]
    pub fn end_time(&self) -> u64 {
        self.fields.len() as u64 * FIELD_TICKS
    }

    /// Tick of [`Self::loop_field`], when the arrangement loops.
    #[must_use]
    pub fn loop_time(&self) -> Option<u64> {
        self.loop_field.map(|field| field as u64 * FIELD_TICKS)
    }
}

/// The T6W28 period nearest to `pitch` in 1/256 semitones.
///
/// The result is clamped to 0..=1023. A note whose ideal period is outside
/// that range uses the nearest end.
#[must_use]
#[allow(clippy::cast_possible_truncation, reason = "clamped to 0..=1023")]
pub fn tone_period(pitch: i32) -> u16 {
    let hz = u128::from(hz_q16(pitch).max(1));
    let steps = (TONE_HZ * 65_536 + hz / 2) / hz;
    let clamped = steps.clamp(1, 1024);
    (clamped - 1) as u16
}

/// Compile a shared-RAM stream for a Pocket subsong.
///
/// # Errors
/// Returns row diagnostics for an invalid song, a conflicting voice, or a
/// field that exceeds [`MAX_WRITES`].
///
/// # Panics
/// Panics if the generated strobe keys are not unique.
pub fn compile(song: &Song, subsong: usize, _options: Options) -> Result<CompiledNgp, Error> {
    if song.target != System::Ngp || !song.render_profile.is_ngp() {
        return Err(Error::Target);
    }
    let mut strobes = 0;
    let (fields, rows, loop_field) = traverse(
        song,
        subsong,
        State::default(),
        |state, mut at, speed, rows, fields| {
            let effects: Vec<_> = state
                .voices
                .iter_mut()
                .zip(rows)
                .map(|(voice, row)| voice.effects(row))
                .collect();
            for tick in 0..speed {
                at.tick = tick;
                slots(at, Limit::Fields, fields.len() + 1, super::MAX_TICKS)?;
                let writes = state.field(song, at, rows, &effects)?;
                slots(at, Limit::PlainSlots, writes.len(), MAX_WRITES)?;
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
                tick: start + FIRST_TICK + slot as u64 * SLOT_TICKS,
                seq: events.len() as u64,
                write,
            });
        }
    }
    Ok(CompiledNgp {
        profile: song.render_profile,
        events: EventLog::new(events).expect("unique sequence per strobe"),
        fields,
        loop_field,
        rows,
    })
}

#[derive(Clone, Copy, Eq, Ord, PartialEq, PartialOrd)]
struct State {
    voices: [Voice; 6],
    /// Last tone or noise period written, so a hold does not repeat it.
    period: [Option<u16>; 4],
    /// Last attenuation per voice and side. The cold chip is silent (15).
    atten: [[u8; 2]; 4],
    /// Per-voice stereo mask for the four PSG voices: bit 0 right, bit 1 left.
    pan: [u8; 4],
    noise: Option<u8>,
    /// `true` after a `$55` source select. Power-on is the DAC pair.
    source_psg: bool,
    hold: [u8; 2],
    cursor: [u32; 2],
}

impl Default for State {
    fn default() -> Self {
        Self {
            voices: [Voice::default(); 6],
            period: [None; 4],
            atten: [[15; 2]; 4],
            pan: [3; 4],
            noise: None,
            source_psg: false,
            hold: [0; 2],
            cursor: [0; 2],
        }
    }
}

impl State {
    fn field(
        &mut self,
        song: &Song,
        at: Location,
        rows: &[&Row],
        effects: &[super::voice::Effects],
    ) -> Result<Vec<NgpWrite>, Error> {
        for (channel, (row, effect)) in rows.iter().zip(effects).enumerate() {
            let mut unused = Vec::new();
            self.voices[channel]
                .advance(song, row, effect, 6 + channel, at.tick, &mut unused)
                .map_err(|reason| Error::Voice {
                    at,
                    channel,
                    reason,
                })?;
            debug_assert!(unused.is_empty(), "Pocket voices do not emit YM writes");
            if channel < 4
                && at.tick == 0
                && let Some(pan) = effect.last(0x21)
            {
                self.pan[channel] = pan;
            }
            self.voices[channel].update_pitch(song);
        }
        let mut writes = Vec::new();
        self.select_source(&mut writes);
        for voice in 0..3 {
            self.emit_tone(song, voice, &mut writes);
        }
        self.emit_noise(song, &mut writes);
        self.emit_dacs(song, at, &mut writes)?;
        for voice in &mut self.voices {
            voice.finish_tick(song);
        }
        Ok(writes)
    }

    fn select_source(&mut self, writes: &mut Vec<NgpWrite>) {
        let dac = self.voices[4].active() || self.voices[5].active();
        let psg = (0..4).any(|voice| self.voices[voice].active());
        let want_psg = psg && !dac;
        if want_psg != self.source_psg {
            self.source_psg = want_psg;
            writes.push(NgpWrite::Source(if want_psg { 0x55 } else { 0xAA }));
        }
    }

    fn emit_tone(&mut self, song: &Song, voice: usize, writes: &mut Vec<NgpWrite>) {
        let active = self.voices[voice].active();
        if active {
            let period = tone_period(self.voices[voice].pitch());
            let selection = u8::try_from(voice).expect("three tones") * 2;
            emit_period(
                writes,
                Port::Left,
                selection,
                period,
                &mut self.period[voice],
            );
        } else {
            self.period[voice] = None;
        }
        let code = attenuation(&self.voices[voice], song);
        emit_atten(writes, voice, code, self.pan[voice], &mut self.atten[voice]);
    }

    fn emit_noise(&mut self, song: &Song, writes: &mut Vec<NgpWrite>) {
        let active = self.voices[3].active();
        let noise = self.voices[3].noise(song) & 7;
        let pitch = self.voices[3].pitch();
        if active {
            if self.noise != Some(noise) {
                self.noise = Some(noise);
                writes.push(NgpWrite::Psg {
                    port: Port::Right,
                    byte: 0xE0 | noise,
                });
            }
            if noise & 3 == 3 {
                emit_period(
                    writes,
                    Port::Right,
                    4,
                    tone_period(pitch),
                    &mut self.period[3],
                );
            }
        } else {
            self.noise = None;
            self.period[3] = None;
        }
        let code = attenuation(&self.voices[3], song);
        emit_atten(writes, 3, code, self.pan[3], &mut self.atten[3]);
    }

    fn emit_dacs(
        &mut self,
        song: &Song,
        at: Location,
        writes: &mut Vec<NgpWrite>,
    ) -> Result<(), Error> {
        let ports = [Port::Left, Port::Right];
        // Silence inactive sides first so active streaming cannot starve a release.
        for (side, port) in ports.into_iter().enumerate() {
            if !self.voices[4 + side].active() && self.hold[side] != 0 {
                self.hold[side] = 0;
                writes.push(NgpWrite::Dac { port, code: 0 });
            }
        }
        let mut active: [Option<(&Sample, usize)>; 2] = [None; 2];
        let mut active_count = 0usize;
        for (side, slot) in active.iter_mut().enumerate() {
            let channel = 4 + side;
            if self.voices[channel].active() {
                if self.voices[channel].triggered() {
                    self.cursor[side] = 0;
                }
                let Some(Instrument::Dac(dac)) = self.voices[channel].instrument(song) else {
                    continue;
                };
                let sample = &song.samples[&dac.sample];
                *slot = Some((sample, bytes_this_field(sample.rate)));
                active_count += 1;
            }
        }
        if active_count == 0 {
            return Ok(());
        }
        if MAX_WRITES.saturating_sub(writes.len()) < active_count {
            return Err(Error::Budget {
                at,
                limit: Limit::PlainSlots,
                required: writes.len() + active_count,
                available: MAX_WRITES,
            });
        }
        // Interleave active sides round-robin so both DAC channels share the field budget.
        loop {
            let mut progressed = false;
            for side in 0..2 {
                if writes.len() >= MAX_WRITES {
                    return Ok(());
                }
                let Some((sample, remaining)) = active[side].as_mut() else {
                    continue;
                };
                if *remaining == 0 {
                    continue;
                }
                *remaining -= 1;
                progressed = true;
                let code = next_sample(sample, &mut self.cursor[side]);
                if self.hold[side] != code {
                    self.hold[side] = code;
                    writes.push(NgpWrite::Dac {
                        port: ports[side],
                        code,
                    });
                }
            }
            if !progressed {
                break;
            }
        }
        Ok(())
    }
}

fn emit_period(
    writes: &mut Vec<NgpWrite>,
    port: Port,
    selection: u8,
    period: u16,
    last: &mut Option<u16>,
) {
    if *last == Some(period) {
        return;
    }
    *last = Some(period);
    let low = u8::try_from(period & 15).expect("nibble");
    let high = u8::try_from(period >> 4).expect("six bits");
    writes.push(NgpWrite::Psg {
        port,
        byte: 0x80 | (selection << 4) | low,
    });
    writes.push(NgpWrite::Psg { port, byte: high });
}

fn emit_atten(writes: &mut Vec<NgpWrite>, voice: usize, code: u8, pan: u8, last: &mut [u8; 2]) {
    let selection = u8::try_from(voice).expect("four voices") * 2 + 1;
    let sides = [
        (Port::Left, if pan & 2 != 0 { code } else { 15 }),
        (Port::Right, if pan & 1 != 0 { code } else { 15 }),
    ];
    for (side, (port, atten)) in sides.into_iter().enumerate() {
        if last[side] != atten {
            last[side] = atten;
            writes.push(NgpWrite::Psg {
                port,
                byte: 0x80 | (selection << 4) | atten,
            });
        }
    }
}

fn attenuation(voice: &Voice, song: &Song) -> u8 {
    if !voice.active() {
        return 15;
    }
    let loud = voice.macro_value(song, MacroTarget::Volume).map_or_else(
        || u16::from(voice.volume()),
        |value| u16::try_from(value.clamp(0, 15)).expect("nibble"),
    );
    15 - u8::try_from(loud.min(15)).expect("nibble")
}

fn bytes_this_field(rate: u32) -> usize {
    let want = u128::from(rate) * u128::from(FIELD_TICKS) / u128::from(TICKS_PER_SECOND);
    usize::try_from(want).unwrap_or(usize::MAX).max(1)
}

fn next_sample(sample: &Sample, cursor: &mut u32) -> u8 {
    let len = u32::try_from(sample.pcm.len()).expect("sample fits the cursor");
    if let Some(bounds) = sample.loop_bounds {
        if *cursor < bounds.start || *cursor >= bounds.end {
            *cursor = bounds.start;
        }
    } else if *cursor >= len {
        return sample.pcm[usize::try_from(len - 1).expect("nonempty sample")];
    }
    let index = usize::try_from(*cursor).expect("cursor");
    let byte = sample.pcm[index];
    *cursor = cursor.saturating_add(1);
    if let Some(bounds) = sample.loop_bounds
        && *cursor >= bounds.end
    {
        *cursor = bounds.start;
    }
    byte
}
