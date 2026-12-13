// SPDX-License-Identifier: MPL-2.0
//! Tracker compilation for the three 8-bit Sega console families.

use top_sound_rig::{EventLog, TimedWrite, sms::SmsWrite};

use super::{
    Error, Limit, Location, Options, slots, traverse,
    voice::{Voice, hz_q16},
};
use crate::{Instrument, RenderProfile, Row, Song, System, driver::Write};

/// Native Z80 T-states between consecutive output slot effects.
pub const SLOT_T: u64 = 88;
/// Native Z80 T-states from the field marker to the first output effect.
pub const FIRST_WRITE_T: u64 = 86;
const REF_TICKS_PER_T: u64 = 45;
const DRUM_BITS: [u8; 5] = [16, 8, 4, 2, 1];
const DRUM_REG: [usize; 5] = [0, 1, 2, 2, 1];
const DRUM_SHIFT: [u8; 5] = [0, 0, 4, 0, 4];

#[derive(Debug)]
pub struct CompiledSms {
    pub profile: RenderProfile,
    pub events: EventLog<SmsWrite>,
    pub fields: Vec<Vec<SmsWrite>>,
    pub loop_field: Option<usize>,
    pub rows: Vec<(Location, usize)>,
}

impl CompiledSms {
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

/// Reserve the tail for advancing the stream and handing off to HALT.
#[must_use]
pub fn capacity(profile: RenderProfile) -> usize {
    usize::try_from((profile.field_ticks() / REF_TICKS_PER_T).saturating_sub(256) / SLOT_T)
        .unwrap_or(0)
        .min(254)
}

/// Compile a cartridge-oriented stream for an 8-bit subsong.
///
/// # Errors
/// Returns row diagnostics for invalid songs, conflicting voices or budgets.
///
/// # Panics
/// Panics if the generated strobe ordering contains duplicate keys.
pub fn compile(song: &Song, subsong: usize, options: Options) -> Result<CompiledSms, Error> {
    let board = song.render_profile.sms_board().ok_or(Error::Target)?;
    let limit = capacity(song.render_profile).saturating_sub(options.host_reserve);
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
        let start = field as u64 * song.render_profile.field_ticks();
        for (slot, &write) in writes.iter().enumerate() {
            events.push(TimedWrite {
                tick: start + (FIRST_WRITE_T + slot as u64 * SLOT_T) * REF_TICKS_PER_T,
                seq: events.len() as u64,
                write,
            });
        }
    }
    debug_assert_eq!(board.has_fm(), song.target.has_opll());
    Ok(CompiledSms {
        profile: song.render_profile,
        events: EventLog::new(events).expect("unique sequence per strobe"),
        fields,
        loop_field,
        rows,
    })
}

#[derive(Clone, Copy, Eq, Ord, PartialEq, PartialOrd)]
struct State {
    voices: [Voice; 15],
    started: bool,
    stereo: u8,
    custom: Option<[u8; 8]>,
    pitch: [Option<u16>; 9],
    volume: [Option<u8>; 9],
    keys: u16,
    drum_vol: [u8; 3],
    drum_keys: u8,
}

impl Default for State {
    fn default() -> Self {
        Self {
            voices: [Voice::default(); 15],
            started: false,
            stereo: 0xff,
            custom: None,
            pitch: [None; 9],
            volume: [None; 9],
            keys: 0,
            drum_vol: [0xff; 3],
            drum_keys: 0,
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
    ) -> Result<Vec<SmsWrite>, Error> {
        let mut writes = Vec::new();
        if !self.started {
            self.started = true;
            if song.target.has_opll() {
                writes.push(SmsWrite::FmControl { value: 3 });
            }
            if song.target == System::SmsFmRhythm {
                for (reg, value) in [
                    (0x16, 0x20),
                    (0x17, 0x50),
                    (0x18, 0xc0),
                    (0x26, 5),
                    (0x27, 5),
                    (0x28, 1),
                    (0x36, 0xff),
                    (0x37, 0xff),
                    (0x38, 0xff),
                    (0x0e, 0x20),
                ] {
                    ym(&mut writes, reg, value);
                }
            }
        }

        let mut psg = Vec::new();
        let mut triggers = 0u16;
        let mut stereo = self.stereo;
        for (channel, (row, effects)) in rows.iter().zip(effects).enumerate() {
            // Voice uses MD indices 6–9 for PSG semantics. OPLL shares the
            // common row effects and the 0–15 volume range without MD writes.
            let voice_channel = 6 + channel.min(3);
            let trigger = self.voices[channel]
                .advance(song, row, effects, voice_channel, at.tick, &mut psg)
                .map_err(|reason| Error::Voice {
                    at,
                    channel,
                    reason,
                })?;
            triggers |= u16::from(trigger) << channel;
            if at.tick == 0
                && let Some(pan) = effects.last(0x21)
            {
                let mask = 1 << channel;
                stereo = (stereo & !(mask | mask << 4))
                    | ((pan & 1) * mask)
                    | (((pan >> 1) * mask) << 4);
            }
        }
        let borrow = self.voices[3].active() && self.voices[3].noise(song) & 3 == 3;
        if borrow && self.voices[2].active() {
            return Err(Error::Voice {
                at,
                channel: 2,
                reason: "PSG noise requires the tone-3 period",
            });
        }
        if stereo != self.stereo {
            self.stereo = stereo;
            writes.push(SmsWrite::GgStereo { value: stereo });
        }
        for (ch, voice) in self.voices[..4].iter_mut().enumerate() {
            voice.emit(song, 6 + ch, false, borrow, &mut psg);
        }
        writes.extend(psg.into_iter().map(|write| match write {
            Write::Psg(value) => SmsWrite::PsgWrite { value },
            _ => unreachable!("8-bit voice emitted an MD command"),
        }));

        if song.target.has_opll() {
            let n = if song.target == System::SmsFmRhythm {
                6
            } else {
                9
            };
            self.melody(song, at, n, triggers >> 4, &mut writes)?;
            if song.target == System::SmsFmRhythm {
                self.rhythm(triggers >> 10, &mut writes);
            }
        }
        Ok(writes)
    }

    fn melody(
        &mut self,
        song: &Song,
        at: Location,
        n: usize,
        triggers: u16,
        writes: &mut Vec<SmsWrite>,
    ) -> Result<(), Error> {
        let mut custom = None;
        for (ch, voice) in self.voices[4..4 + n].iter().enumerate() {
            if voice.active()
                && let Some(Instrument::Ym2413(patch)) = voice.instrument(song)
                && let Some(bytes) = patch.custom
            {
                if custom.is_some_and(|active| active != bytes) {
                    return Err(Error::Voice {
                        at,
                        channel: ch + 4,
                        reason: "YM2413 voices require different shared custom patches",
                    });
                }
                custom = Some(bytes);
            }
        }
        // Release old notes before installing a new shared patch.
        for ch in 0..n {
            let key = 1 << ch;
            if self.keys & key != 0 && (!self.voices[ch + 4].active() || triggers & key != 0) {
                let high = self.pitch[ch].unwrap_or(0).to_le_bytes()[1];
                ym(writes, 0x20 + index(ch), high);
                self.keys &= !key;
            }
        }
        if let Some(bytes) = custom.filter(|&bytes| self.custom != Some(bytes)) {
            for (reg, value) in bytes.into_iter().enumerate() {
                ym(writes, index(reg), value);
            }
            self.custom = Some(bytes);
        }
        for ch in 0..n {
            let voice = &mut self.voices[ch + 4];
            if voice.active()
                && let Some(Instrument::Ym2413(patch)) = voice.instrument(song)
            {
                voice.update_pitch(song);
                let pitch = opll_pitch(voice.pitch(), song.render_profile);
                let [low, high] = pitch.to_le_bytes();
                let previous = self.pitch[ch].map(u16::to_le_bytes);
                let volume = (patch.preset << 4) | (15 - voice.volume());
                if self.volume[ch] != Some(volume) {
                    ym(writes, 0x30 + index(ch), volume);
                    self.volume[ch] = Some(volume);
                }
                if previous.is_none_or(|old| old[0] != low) {
                    ym(writes, 0x10 + index(ch), low);
                }
                let key = 1 << ch;
                if self.keys & key == 0 || previous.is_none_or(|old| old[1] != high) {
                    ym(writes, 0x20 + index(ch), high | 0x10);
                }
                self.keys |= key;
                self.pitch[ch] = Some(pitch);
            }
            voice.finish_tick(song);
        }
        Ok(())
    }

    fn rhythm(&mut self, triggers: u16, writes: &mut Vec<SmsWrite>) {
        let mut keys = 0;
        let mut retrigger = 0;
        let mut volumes = self.drum_vol;
        for (ch, voice) in self.voices[10..].iter_mut().enumerate() {
            if voice.active() {
                keys |= DRUM_BITS[ch];
                if triggers & (1 << ch) != 0 {
                    retrigger |= DRUM_BITS[ch];
                }
                let shift = DRUM_SHIFT[ch];
                let volume = &mut volumes[DRUM_REG[ch]];
                *volume = (*volume & !(15 << shift)) | ((15 - voice.volume()) << shift);
            }
            voice.key_consumed();
        }
        if retrigger & self.drum_keys != 0 {
            self.drum_keys &= !retrigger;
            ym(writes, 0x0e, 0x20 | self.drum_keys);
        }
        for (reg, value) in volumes.into_iter().enumerate() {
            if self.drum_vol[reg] != value {
                ym(writes, 0x36 + index(reg), value);
            }
        }
        self.drum_vol = volumes;
        if keys != self.drum_keys {
            self.drum_keys = keys;
            ym(writes, 0x0e, 0x20 | keys);
        }
    }
}

fn index(index: usize) -> u8 {
    u8::try_from(index).expect("OPLL register index")
}

fn ym(writes: &mut Vec<SmsWrite>, reg: u8, value: u8) {
    writes.extend([
        SmsWrite::Ym2413Address { reg },
        SmsWrite::Ym2413Data { value },
    ]);
}

fn opll_pitch(pitch: i32, profile: RenderProfile) -> u16 {
    // OPLL phase increment is F-number * 2^block (multiplier 1) units per native sample.
    // The sample clock is the chip clock divided by 72, and phase wraps at 2^19.
    let numerator = u128::from(hz_q16(pitch)) * 72 * (1 << 19);
    let den = u128::from(profile.chip_hz()) * 65_536;
    for block in 0..8 {
        let divisor = den << block;
        let fnum = (numerator + divisor / 2) / divisor;
        if fnum <= 511 || block == 7 {
            return (block << 9) | u16::try_from(fnum.min(511)).expect("nine-bit F-number");
        }
    }
    unreachable!()
}
