// SPDX-License-Identifier: MPL-2.0
//! Atari 7800 tracker. Both chips share a single traversal, including tempo,
//! jumps and loop detection. TIA occupies columns 0–1, POKEY columns 2–5.
//! Effect 20xx in POKEY 1 sets the global AUDCTL before the row's first tick.
//! The low byte of a joined pair belongs to the high voice (see [`super::pokey`]).
//!
//! Preview dates each call at the start of a MARIA field. The routine's
//! nominal write offsets include the two slow cycles per TIA store. Page
//! crossings, host code and DMA stalls depend on the linked program.

use top_sound_rig::{
    EventLog, TimedWrite,
    a7800::{A7800Write, CPU_TICKS, TIA_STORE_DELAY},
    pokey::{NTSC_INPUT_HZ, PAL_INPUT_HZ, PokeyRegister},
};

use super::{
    Error, Limit, Location, Options, pokey, slots, tia, traverse,
    voice::{Effects, Voice},
};
use crate::{
    Instrument, MacroTarget, RenderProfile, Row, Song, System,
    rom::a7800::{Frame, pokey_write_cycle, tia_write_cycle},
};

#[derive(Debug)]
pub struct Compiled {
    pub profile: RenderProfile,
    pub fields: Vec<Frame>,
    pub events: EventLog<A7800Write>,
    pub loop_field: Option<usize>,
    pub rows: Vec<(Location, usize)>,
}

impl Compiled {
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

#[derive(Clone, Copy, Default, Eq, Ord, PartialEq, PartialOrd)]
struct State {
    tia: tia::State,
    voices: [Voice; 4],
    registers: pokey::Registers,
}

impl State {
    fn field(
        &mut self,
        song: &Song,
        at: Location,
        rows: &[&Row],
        effects: &[Effects],
    ) -> Result<Frame, Error> {
        let tia = self.tia.field(song, at, &rows[..2], &effects[..2])?;
        let control = effects[2]
            .last(0x20)
            .unwrap_or_else(|| self.registers.get(PokeyRegister::Audctl));
        let mut voices = [None; 4];
        for (index, voice) in self.voices.iter_mut().enumerate() {
            let channel = index + 2;
            // The common voice engine uses indices 6 and up for 4-bit volume.
            voice
                .advance(
                    song,
                    rows[channel],
                    &effects[channel],
                    index + 6,
                    at.tick,
                    &mut Vec::new(),
                )
                .map_err(|reason| Error::Voice {
                    at,
                    channel,
                    reason,
                })?;
            voice.update_pitch(song);
            if voice.active()
                && let Some(Instrument::Pokey(patch)) = voice.instrument(song)
            {
                if pokey::period(control, index, 0).is_none() {
                    return Err(Error::Voice {
                        at,
                        channel,
                        reason: "a joined POKEY pair plays on its high channel",
                    });
                }
                let waveform = voice
                    .macro_value(song, MacroTarget::Noise)
                    .map_or(patch.waveform, tia::clamp4);
                voices[index] = Some(pokey::Voice {
                    pitch: voice.pitch(),
                    control: waveform << 4,
                    volume: voice
                        .macro_value(song, MacroTarget::Volume)
                        .map_or(voice.volume(), tia::clamp4),
                });
            }
            voice.finish_tick(song);
        }
        let hz = if song.render_profile.is_pal() {
            PAL_INPUT_HZ
        } else {
            NTSC_INPUT_HZ
        };
        Ok(Frame {
            pokey: self.registers.frame(hz, control, voices),
            tia,
        })
    }
}

/// Compile a six-column 7800 subsong for the replay routine and editor.
///
/// # Errors
/// Returns row diagnostics for invalid songs, voice conflicts or budget overruns.
///
/// # Panics
/// Only if generated strobes reuse a sequence number.
pub fn compile(song: &Song, subsong: usize, _options: Options) -> Result<Compiled, Error> {
    if song.target != System::A7800 || !song.render_profile.is_a7800() {
        return Err(Error::Target);
    }
    let mut events = Vec::new();
    let (fields, rows, loop_field) = traverse(
        song,
        subsong,
        State::default(),
        |state, mut at, speed, rows, fields| {
            let mut effects = state.tia.effects(rows);
            effects.extend(
                state
                    .voices
                    .iter_mut()
                    .zip(&rows[2..])
                    .map(|(v, row)| v.effects(row)),
            );
            for tick in 0..speed {
                at.tick = tick;
                slots(at, Limit::Fields, fields.len() + 1, super::MAX_TICKS)?;
                let frame = state.field(song, at, rows, &effects)?;
                let start = fields.len() as u64 * song.render_profile.field_ticks();
                let mut push = |offset, write| {
                    events.push(TimedWrite {
                        tick: start + offset,
                        seq: events.len() as u64,
                        write,
                    });
                };
                for (i, &write) in frame.pokey.iter().enumerate() {
                    push(pokey_write_cycle(i) * CPU_TICKS, A7800Write::Pokey(write));
                }
                for (i, &write) in frame.tia.iter().enumerate() {
                    // The routine counts CPU cycles. Convert to board ticks,
                    // allowing for each slow STA through the current one.
                    let cycles = tia_write_cycle(frame.pokey.len(), i);
                    let delay = (i as u64 + 1) * TIA_STORE_DELAY;
                    push(cycles * CPU_TICKS + delay, A7800Write::Tia(write));
                }
                slots(at, Limit::Strobes, events.len(), super::MAX_STROBES)?;
                fields.push(frame);
            }
            Ok(())
        },
    )?;
    Ok(Compiled {
        profile: song.render_profile,
        fields,
        events: EventLog::new(events).expect("unique sequence per write"),
        loop_field,
        rows,
    })
}
