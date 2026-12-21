// SPDX-License-Identifier: MPL-2.0
//! Tracker compilation for the Atari Lynx Mikey audio channels.
//!
//! Mikey provides four independent 12-bit XNOR LFSR channels (`AUD0`–`AUD3`,
//! `$FD20`–`$FD3F`) clocked from a shared 10-bit prescaler (`1`, `2`, `4`,
//! `8`, `16`, `32`, or `64` us per step) with 8-bit reload counters
//! (`AUDcTBACK`) and signed 8-bit volume registers (`AUDcVOL`, `0..=127`).
//! On Atari Lynx II (`RenderProfile::Lynx2V1`), `$FD40`–`$FD44` (`ATTEN_A`–
//! `ATTEN_D`, `MPAN`) provide independent 4-bit left/right attenuation per
//! channel; Atari Lynx I (`RenderProfile::Lynx1V1`) sums all four channels
//! equally to mono and ignores `$FD40`–`$FD50`.

use top_sound_rig::{
    EventLog, TimedWrite,
    lynx::{Board, FIELD_TICKS, LynxChannel, LynxWrite, MPAN, TICKS_PER_SECOND},
};

use super::{
    Error, Limit, Location, Options, slots, traverse,
    voice::{Voice, hz_q16},
};
use crate::{Instrument, MacroTarget, RenderProfile, Row, Song, System, driver::Write};

/// Maximum Mikey audio register writes allowed in one 60 Hz field.
pub const MAX_WRITES: usize = 48;
/// Master ticks from field start to write slot 0 in the rig schedule.
pub const FIRST_WRITE_OFFSET: u64 = 160;
/// Master ticks between consecutive writes in one field in the rig schedule.
pub const SLOT_STRIDE: u64 = 128;

const CTL_RELOAD_COUNT: u8 = 0x18;
const CTL_INTEGRATE: u8 = 0x20;
const CTL_TAP7: u8 = 0x80;

/// A compiled Atari Lynx subsong.
#[derive(Debug)]
pub struct CompiledLynx {
    pub profile: RenderProfile,
    pub board: Board,
    pub events: EventLog<LynxWrite>,
    /// The Mikey audio writes of each 60 Hz field in emission order.
    pub fields: Vec<Vec<LynxWrite>>,
    pub loop_field: Option<usize>,
    pub rows: Vec<(Location, usize)>,
}

impl CompiledLynx {
    #[must_use]
    pub fn end_time(&self) -> u64 {
        self.fields.len() as u64 * FIELD_TICKS
    }

    #[must_use]
    pub fn loop_time(&self) -> Option<u64> {
        self.loop_field.map(|field| field as u64 * FIELD_TICKS)
    }
}

/// Prescaler selector (`0..=6`) and reload counter (`0..=255`) for one note.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Tuning {
    /// Prescaler clock selector (`0` = 1 us .. `6` = 64 us).
    pub prescaler: u8,
    /// `AUDcTBACK` reload value (`0..=255`).
    pub backup: u8,
}

/// Rig tick of write `slot` in `field`.
#[must_use]
pub const fn slot_tick(field: usize, slot: usize) -> u64 {
    field as u64 * FIELD_TICKS + FIRST_WRITE_OFFSET + slot as u64 * SLOT_STRIDE
}

/// Split the 9-bit packed feedback mask into `(AUDcSHFTFB, AUDcCTL & 0x80)`.
#[must_use]
pub const fn feedback_regs(feedback: u16) -> (u8, u8) {
    let masked = feedback & 0x01ff;
    let shftfb = (masked & 0x003f).to_le_bytes()[0] | ((masked & 0x0180) >> 1).to_le_bytes()[0];
    let tap7 = if masked & 0x0040 != 0 { CTL_TAP7 } else { 0 };
    (shftfb, tap7)
}

/// Expand the 9-bit packed feedback mask into Mikey's 12-bit LFSR tap mask.
#[must_use]
const fn taps_mask(feedback: u16) -> u16 {
    (feedback & 0x003f) | ((feedback & 0x0040) << 1) | ((feedback & 0x0180) << 3)
}

/// Fundamental output period in LFSR shifts (`2..=32`) for a periodic waveform,
/// or `2` for long noise sequences / DC so pitches smoothly sweep the shift rate.
#[must_use]
pub fn lfsr_cycle_shifts(feedback: u16, shift_init: u16) -> u16 {
    let taps = taps_mask(feedback);
    let mut lfsr = shift_init & 0x0fff;
    let mut step = || -> bool {
        let data_in = ((lfsr & taps).count_ones() & 1) == 0;
        lfsr = ((lfsr << 1) & 0x0ffe) | u16::from(data_in);
        data_in
    };
    for _ in 0..16 {
        let _ = step();
    }
    let mut bits = 0u64;
    for i in 0..64 {
        if step() {
            bits |= 1u64 << i;
        }
    }
    let low = bits & 0xffff_ffff;
    if low == 0 || low == 0xffff_ffff {
        return 2;
    }
    for period in 2u16..=32 {
        if (bits ^ (bits >> period)).trailing_zeros() >= 32 {
            return period;
        }
    }
    2
}

/// Choose Mikey prescaler (`0..=6`) and `AUDcTBACK` (`0..=255`) for a pitch in
/// `1/256` semitones. The resulting borrow period is always `>= 32` master ticks
/// so Mikey's ultrasonic cutoff never mutes a tuned note.
///
/// # Panics
/// Never in practice: the reload divider is clamped to `1..=256`.
#[must_use]
pub fn tuning(feedback: u16, shift_init: u16, pitch: i32) -> Tuning {
    let cycle = u128::from(lfsr_cycle_shifts(feedback, shift_init));
    let denom = cycle * u128::from(hz_q16(pitch).max(1));
    let target = (u128::from(TICKS_PER_SECOND) * 65_536 + denom / 2) / denom;
    let clamped = target.clamp(32, 262_144);
    let mut prescaler = 6u8;
    for candidate in 0u8..=6 {
        let max_ticks = 256u128 * (16u128 << candidate);
        if clamped <= max_ticks {
            prescaler = candidate;
            break;
        }
    }
    let step = 16u128 << prescaler;
    let min_div = if prescaler == 0 { 2 } else { 1 };
    let div = ((clamped + step / 2) / step).clamp(min_div, 256);
    Tuning {
        prescaler,
        backup: u8::try_from(div - 1).expect("8-bit backup fits in u8"),
    }
}

/// Compile a Mikey schedule for an Atari Lynx subsong.
///
/// # Errors
/// Returns row diagnostics for invalid songs, voice errors, or budget overflow.
///
/// # Panics
/// Panics if the generated strobe ordering contains duplicate keys.
pub fn compile(song: &Song, subsong: usize, _options: Options) -> Result<CompiledLynx, Error> {
    let Some(board) = song.render_profile.lynx_board() else {
        return Err(Error::Target);
    };
    if song.target != System::Lynx {
        return Err(Error::Target);
    }
    let mut strobes = 0usize;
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
                let writes = state.field(song, board, at, rows, &effects)?;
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
        for (slot, &write) in writes.iter().enumerate() {
            events.push(TimedWrite {
                tick: slot_tick(field, slot),
                seq: events.len() as u64,
                write,
            });
        }
    }
    Ok(CompiledLynx {
        profile: song.render_profile,
        board,
        events: EventLog::new(events).expect("unique sequence per strobe"),
        fields,
        loop_field,
        rows,
    })
}

#[derive(Clone, Copy, Default, Eq, Ord, PartialEq, PartialOrd)]
struct ChannelState {
    vol: u8,
    shftfb: u8,
    tback: u8,
    ctl: u8,
    atten: u8,
    pan_override: Option<u8>,
    out_nonzero: bool,
}

#[derive(Clone, Copy, Default, Eq, Ord, PartialEq, PartialOrd)]
struct State {
    voices: [Voice; 4],
    channels: [ChannelState; 4],
    mpan: u8,
}

impl State {
    fn field(
        &mut self,
        song: &Song,
        board: Board,
        at: Location,
        rows: &[&Row],
        effects: &[super::voice::Effects],
    ) -> Result<Vec<LynxWrite>, Error> {
        let mut writes = Vec::new();
        for (channel, (row, effects)) in rows.iter().zip(effects).enumerate() {
            let mut unused: Vec<Write> = Vec::new();
            self.voices[channel]
                .advance(song, row, effects, channel, at.tick, &mut unused)
                .map_err(|reason| Error::Voice {
                    at,
                    channel,
                    reason,
                })?;
            let voice = &mut self.voices[channel];
            voice.update_pitch(song);
            let ch = LynxChannel::from_index(u8::try_from(channel).expect("four channels"))
                .expect("valid channel");
            let regs = &mut self.channels[channel];
            if at.tick == 0 {
                apply_pan_effects(regs, effects);
            }
            if voice.active()
                && let Some(Instrument::Lynx(lynx)) = voice.instrument(song)
            {
                emit_active(song, voice, lynx, ch, regs, &mut writes);
                if board.is_lynx_ii() {
                    let want_pan = regs.pan_override.unwrap_or(lynx.pan);
                    emit_stereo(ch, regs, &mut self.mpan, want_pan, &mut writes);
                }
            } else {
                emit_silence(ch, regs, &mut writes);
            }
            voice.finish_tick(song);
        }
        Ok(writes)
    }
}

fn apply_pan_effects(regs: &mut ChannelState, effects: &super::voice::Effects) {
    if let Some(pan) = effects.last(8) {
        regs.pan_override = Some(pan);
    } else if let Some(pan2) = effects.last(0x21) {
        regs.pan_override = Some(match pan2 {
            0 => 0x00,
            1 => 0x0f,
            2 => 0xf0,
            _ => 0xff,
        });
    }
}

fn emit_active(
    song: &Song,
    voice: &Voice,
    lynx: &crate::LynxInstrument,
    ch: LynxChannel,
    regs: &mut ChannelState,
    writes: &mut Vec<LynxWrite>,
) {
    let feedback = voice
        .macro_value(song, MacroTarget::Noise)
        .map_or(lynx.feedback, clamp9);
    let (shftfb, tap7) = feedback_regs(feedback);
    let tuned = tuning(feedback, lynx.shift_init, voice.pitch());
    let vol = voice
        .macro_value(song, MacroTarget::Volume)
        .map_or(voice.volume(), clamp7);
    let ctl =
        tap7 | (u8::from(lynx.integrate) * CTL_INTEGRATE) | CTL_RELOAD_COUNT | tuned.prescaler;

    if voice.triggered() {
        if regs.ctl != 0 {
            writes.push(LynxWrite {
                reg: LynxWrite::channel_reg(ch, 5),
                value: 0,
            });
        }
        if regs.shftfb != shftfb {
            regs.shftfb = shftfb;
            writes.push(LynxWrite {
                reg: LynxWrite::channel_reg(ch, 1),
                value: shftfb,
            });
        }
        let [shift_low, shift_high] = lynx.shift_init.to_le_bytes();
        writes.push(LynxWrite {
            reg: LynxWrite::channel_reg(ch, 3),
            value: shift_low,
        });
        writes.push(LynxWrite {
            reg: LynxWrite::channel_reg(ch, 7),
            value: (shift_high & 0x0f) << 4,
        });
        writes.push(LynxWrite {
            reg: LynxWrite::channel_reg(ch, 2),
            value: 0,
        });
        regs.tback = tuned.backup;
        writes.push(LynxWrite {
            reg: LynxWrite::channel_reg(ch, 4),
            value: tuned.backup,
        });
        writes.push(LynxWrite {
            reg: LynxWrite::channel_reg(ch, 6),
            value: tuned.backup,
        });
        regs.vol = vol;
        writes.push(LynxWrite {
            reg: LynxWrite::channel_reg(ch, 0),
            value: vol,
        });
        regs.ctl = ctl;
        writes.push(LynxWrite {
            reg: LynxWrite::channel_reg(ch, 5),
            value: ctl,
        });
        regs.out_nonzero = true;
        return;
    }

    if regs.shftfb != shftfb {
        regs.shftfb = shftfb;
        writes.push(LynxWrite {
            reg: LynxWrite::channel_reg(ch, 1),
            value: shftfb,
        });
    }
    if regs.tback != tuned.backup {
        regs.tback = tuned.backup;
        writes.push(LynxWrite {
            reg: LynxWrite::channel_reg(ch, 4),
            value: tuned.backup,
        });
    }
    if regs.vol != vol {
        regs.vol = vol;
        writes.push(LynxWrite {
            reg: LynxWrite::channel_reg(ch, 0),
            value: vol,
        });
    }
    if regs.ctl != ctl {
        regs.ctl = ctl;
        writes.push(LynxWrite {
            reg: LynxWrite::channel_reg(ch, 5),
            value: ctl,
        });
    }
}

fn emit_stereo(
    ch: LynxChannel,
    regs: &mut ChannelState,
    mpan: &mut u8,
    want_pan: u8,
    writes: &mut Vec<LynxWrite>,
) {
    let mask = 0x11u8 << ch.index();
    if want_pan != 0xff || *mpan & mask != 0 {
        if regs.atten != want_pan {
            regs.atten = want_pan;
            writes.push(LynxWrite {
                reg: LynxWrite::atten_reg(ch),
                value: want_pan,
            });
        }
        let next_mpan = *mpan | mask;
        if *mpan != next_mpan {
            *mpan = next_mpan;
            writes.push(LynxWrite {
                reg: MPAN,
                value: next_mpan,
            });
        }
    }
}

fn emit_silence(ch: LynxChannel, regs: &mut ChannelState, writes: &mut Vec<LynxWrite>) {
    if regs.ctl != 0 {
        regs.ctl = 0;
        writes.push(LynxWrite {
            reg: LynxWrite::channel_reg(ch, 5),
            value: 0,
        });
    }
    if regs.vol != 0 {
        regs.vol = 0;
        writes.push(LynxWrite {
            reg: LynxWrite::channel_reg(ch, 0),
            value: 0,
        });
    }
    if regs.out_nonzero {
        regs.out_nonzero = false;
        writes.push(LynxWrite {
            reg: LynxWrite::channel_reg(ch, 2),
            value: 0,
        });
    }
}

fn clamp7(value: i16) -> u8 {
    u8::try_from(value.clamp(0, 127)).expect("7-bit volume")
}

fn clamp9(value: i16) -> u16 {
    u16::try_from(value.clamp(0, 511)).expect("9-bit feedback")
}
