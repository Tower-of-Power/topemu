// SPDX-License-Identifier: MPL-2.0
//! Tracker compilation for the Game Boy / Game Boy Color 4-channel APU.
//!
//! # Timing and schedule
//!
//! The Game Boy family runs on a `16,777,216 Hz` (`2^24 Hz`) scheduler grid
//! (ADR-0025 §2). One nominal VBlank driver field is [`GB_FIELD_TICKS`]
//! (`280,896` ticks = `70,224` T-cycles = `35,112` APU ticks, `~59.7275 Hz`).
//! Field `f` starts at `f * GB_FIELD_TICKS`. The first register write lands at
//! [`FIRST_TICK`] (`512` ticks = `64` APU ticks) and each subsequent write is
//! [`SLOT_TICKS`] (`256` ticks = `32` APU ticks) later. Every write timestamp
//! is an exact multiple of 8 ticks (one 2,097,152 Hz APU step).
//!
//! # Pitch equations (pure integer arithmetic)
//!
//! From `crates/top-gb-apu/src/lib.rs`:
//! - **CH1 / CH2 (pulse):** `f = 131,072 / (2048 - X) Hz`, `X in 0..=2047`.
//! - **CH3 (wave):** `f = 65,536 / (2048 - X) Hz`, `X in 0..=2047`.
//! - **CH4 (noise LFSR):** `rate = 524,288 / (d * 2^S) Hz`, `S in 0..=13`
//!   (`S = 14, 15` freeze the LFSR), `d = 1` for `R = 0` else `2 * R`.
//!   [`noise_register`] selects `(S, R)` to tune 7-bit metallic noise
//!   (`rate / 127`) to the requested pitch and monotonically scale 15-bit
//!   white noise brightness across the note range.
//!
//! # Channel 3 Wave RAM safety
//!
//! On DMG/MGB, writing Wave RAM (`$FF30–$FF3F`) or retriggering CH3 while CH3
//! is active drops writes or corrupts Wave RAM (`top-gb-apu` §4.4–4.5). Before
//! updating Wave RAM or retriggering CH3, the compiler always disables CH3's
//! DAC (`NR30 = $00`), writes only changed Wave RAM bytes, then re-enables
//! `NR30 = $80` and triggers `NR34`.

use top_sound_rig::{EventLog, TimedWrite};

use super::{
    Error, Limit, Location, Options, slots, traverse,
    voice::{Voice, hz_q16},
};
use crate::{
    GB_DEFAULT_WAVE, GB_FIELD_TICKS, GbInstrument, Instrument, MacroTarget, RenderProfile, Row,
    Song, System,
};

/// Maximum APU register writes in one VBlank field.
pub const MAX_WRITES: usize = 64;
/// Scheduler ticks from the start of a field to its first register write.
pub const FIRST_TICK: u64 = 512;
/// Scheduler ticks between consecutive register writes in one field.
pub const SLOT_TICKS: u64 = 256;

/// One Game Boy APU register write (`$FF10–$FF3F`), identified by its low byte.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct GbWrite {
    /// Low byte of the `$FFxx` register address (`0x10..=0x3F`).
    pub reg: u8,
    /// Value written to the register.
    pub value: u8,
}

/// A compiled Game Boy subsong.
#[derive(Debug)]
pub struct CompiledGb {
    /// The profile (`gb-dmg-v1` or `gb-cgb-v1`) the stream was compiled for.
    pub profile: RenderProfile,
    /// Effect-time APU register writes for playback and VGM export.
    pub events: EventLog<GbWrite>,
    /// The writes of each VBlank field, in the order the SM83 player emits them.
    pub fields: Vec<Vec<GbWrite>>,
    /// First field of the loop when the arrangement jumps backwards.
    pub loop_field: Option<usize>,
    /// Each visited row and the first field compiled from it.
    pub rows: Vec<(Location, usize)>,
}

impl CompiledGb {
    /// Exclusive end of the last field, in `2^24 Hz` scheduler ticks.
    #[must_use]
    pub fn end_time(&self) -> u64 {
        self.fields.len() as u64 * GB_FIELD_TICKS
    }

    /// Tick of [`Self::loop_field`], when the arrangement loops.
    #[must_use]
    pub fn loop_time(&self) -> Option<u64> {
        self.loop_field.map(|field| field as u64 * GB_FIELD_TICKS)
    }
}

/// The 11-bit CH1/CH2 pulse period register `X` (`0..=2047`) nearest to `pitch`
/// in 1/256 semitones (`f = 131,072 / (2048 - X) Hz`).
#[must_use]
#[allow(clippy::cast_possible_truncation, reason = "clamped to 0..=2047")]
pub fn pulse_period(pitch: i32) -> u16 {
    let hz = u128::from(hz_q16(pitch).max(1));
    let steps = (131_072u128 * 65_536 + hz / 2) / hz;
    let clamped = steps.clamp(1, 2048);
    (2048 - clamped) as u16
}

/// The 11-bit CH3 wave period register `X` (`0..=2047`) nearest to `pitch`
/// in 1/256 semitones (`f = 65,536 / (2048 - X) Hz`).
#[must_use]
#[allow(clippy::cast_possible_truncation, reason = "clamped to 0..=2047")]
pub fn wave_period(pitch: i32) -> u16 {
    let hz = u128::from(hz_q16(pitch).max(1));
    let steps = (65_536u128 * 65_536 + hz / 2) / hz;
    let clamped = steps.clamp(1, 2048);
    (2048 - clamped) as u16
}

/// Map a 0–15 tracker volume onto CH3's `NR32` (`$FF1C`) output-level byte.
///
/// `0` -> `0x00` (0%), `1..=4` -> `0x60` (25%), `5..=10` -> `0x40` (50%),
/// `11..=15` -> `0x20` (100%).
#[must_use]
pub const fn wave_volume_reg(volume: u8) -> u8 {
    match volume {
        0 => 0x00,
        1..=4 => 0x60,
        5..=10 => 0x40,
        _ => 0x20,
    }
}

/// Choose `NR43` (`(S << 4) | (W << 3) | R`) for CH4 noise at `pitch` in 1/256
/// semitones. `S` is capped at `13` so the 14-bit LFSR prescaler never stalls.
#[must_use]
pub fn noise_register(pitch: i32, short_mode: bool, divisor_override: Option<u8>) -> u8 {
    let num = 524_288u128 * 65_536;
    let den = 127u128 * u128::from(hz_q16(pitch).max(1));
    let mut best_shift = 0u8;
    let mut best_div = divisor_override.map_or(0, |d| d & 7);
    let mut best_err = u128::MAX;
    let mut best_prod = 1u128;
    let div_range = match divisor_override {
        Some(code) => (code & 7)..=(code & 7),
        None => 0..=7,
    };
    for shift in 0u8..=13 {
        for div in div_range.clone() {
            let base = if div == 0 { 1u128 } else { 2 * u128::from(div) };
            let prod = base << shift;
            let err = num.abs_diff(den * prod);
            if best_err == u128::MAX || err * best_prod < best_err * prod {
                best_err = err;
                best_prod = prod;
                best_shift = shift;
                best_div = div;
            }
        }
    }
    (best_shift << 4) | (u8::from(short_mode) << 3) | best_div
}

/// Compile a Game Boy subsong into deterministic APU register writes.
///
/// # Errors
/// Returns row diagnostics for invalid songs, incompatible voices or budget limits.
///
/// # Panics
/// Panics if the generated strobe ordering contains duplicate keys.
pub fn compile(song: &Song, subsong: usize, _options: Options) -> Result<CompiledGb, Error> {
    if song.target != System::Gb || !song.render_profile.is_gb() {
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
        let start = field as u64 * GB_FIELD_TICKS;
        for (slot, &write) in writes.iter().enumerate() {
            events.push(TimedWrite {
                tick: start + FIRST_TICK + slot as u64 * SLOT_TICKS,
                seq: events.len() as u64,
                write,
            });
        }
    }
    Ok(CompiledGb {
        profile: song.render_profile,
        events: EventLog::new(events).expect("unique sequence per strobe"),
        fields,
        loop_field,
        rows,
    })
}

#[derive(Clone, Copy, Eq, Ord, PartialEq, PartialOrd)]
struct State {
    voices: [Voice; 4],
    started: bool,
    nr50: u8,
    nr51: u8,
    pan: [u8; 4],
    duty_override: [Option<u8>; 2],
    noise_short_override: Option<bool>,
    noise_div_override: Option<u8>,
    ch_active: u8,
    ch_period: [Option<u16>; 3],
    ch_duty: [Option<u8>; 2],
    ch_vol: [Option<u8>; 4],
    ch1_sweep: u8,
    ch4_poly: Option<u8>,
    wave_ram: Option<[u8; 16]>,
}

impl Default for State {
    fn default() -> Self {
        Self {
            voices: [Voice::default(); 4],
            started: false,
            nr50: 0x77,
            nr51: 0xFF,
            pan: [3; 4],
            duty_override: [None; 2],
            noise_short_override: None,
            noise_div_override: None,
            ch_active: 0,
            ch_period: [None; 3],
            ch_duty: [None; 2],
            ch_vol: [None; 4],
            ch1_sweep: 0,
            ch4_poly: None,
            wave_ram: None,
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
    ) -> Result<Vec<GbWrite>, Error> {
        let mut writes = Vec::new();
        if !self.started {
            self.started = true;
            push(&mut writes, 0x26, 0x80);
            push(&mut writes, 0x24, self.nr50);
            push(&mut writes, 0x25, self.nr51);
        }
        let mut want_nr50 = self.nr50;
        for (channel, (row, effect)) in rows.iter().zip(effects).enumerate() {
            let mut unused = Vec::new();
            self.voices[channel]
                .advance(song, row, effect, 6 + channel, at.tick, &mut unused)
                .map_err(|reason| Error::Voice {
                    at,
                    channel,
                    reason,
                })?;
            debug_assert!(unused.is_empty(), "Game Boy voices do not emit MD writes");
            if at.tick == 0 {
                if let Some(pan) = effect.last(0x21) {
                    self.pan[channel] = pan;
                }
                if let Some(master) = effect.last(0x22) {
                    want_nr50 = master & 0x77;
                }
                if let Some(mode) = effect.last(0x20) {
                    if channel < 2 {
                        self.duty_override[channel] = Some(mode & 3);
                    } else if channel == 3 {
                        self.noise_short_override = Some(mode & 1 != 0);
                        let div = mode >> 4;
                        self.noise_div_override = (div != 0).then_some(div);
                    }
                }
            }
            self.voices[channel].update_pitch(song);
        }
        if want_nr50 != self.nr50 {
            self.nr50 = want_nr50;
            push(&mut writes, 0x24, want_nr50);
        }
        let want_nr51 = encode_pan(self.pan);
        if want_nr51 != self.nr51 {
            self.nr51 = want_nr51;
            push(&mut writes, 0x25, want_nr51);
        }
        self.emit_pulse(song, 0, rows[0], effects[0], &mut writes);
        self.emit_pulse(song, 1, rows[1], effects[1], &mut writes);
        self.emit_wave(song, &mut writes);
        self.emit_noise(song, rows[3], effects[3], &mut writes);
        for voice in &mut self.voices {
            voice.finish_tick(song);
        }
        Ok(writes)
    }

    fn emit_pulse(
        &mut self,
        song: &Song,
        ch: usize,
        row: &Row,
        effect: super::voice::Effects,
        writes: &mut Vec<GbWrite>,
    ) {
        let base = if ch == 0 { 0x11u8 } else { 0x16u8 };
        let mask = 1u8 << ch;
        let voice = &self.voices[ch];
        let Some(Instrument::Gb(gb)) = voice.instrument(song) else {
            self.silence_pulse(ch, base, mask, writes);
            return;
        };
        if !voice.active() {
            self.silence_pulse(ch, base, mask, writes);
            return;
        }
        let duty = voice.macro_value(song, MacroTarget::Noise).map_or_else(
            || self.duty_override[ch].unwrap_or(gb.duty) & 3,
            |v| clamp4(v) & 3,
        );
        let vol_macro = voice.macro_value(song, MacroTarget::Volume).map(clamp4);
        let vol = vol_macro.unwrap_or_else(|| voice.volume().min(15));
        let period = pulse_period(voice.pitch());
        let len_bits = gb.length.map_or(0, |len| len & 0x3F);
        let len_flag = if gb.length.is_some() { 0x40u8 } else { 0 };
        let env_byte = envelope_byte(vol, gb);
        let [low, high] = period.to_le_bytes();

        if voice.triggered() {
            if ch == 0 {
                let sweep = gb.sweep & 0x7F;
                if sweep != self.ch1_sweep || sweep != 0 {
                    self.ch1_sweep = sweep;
                    push(writes, 0x10, sweep);
                }
            }
            push(writes, base, (duty << 6) | len_bits);
            push(writes, base + 1, env_byte);
            push(writes, base + 2, low);
            push(writes, base + 3, 0x80 | len_flag | (high & 7));
            self.ch_duty[ch] = Some(duty);
            self.ch_vol[ch] = Some(vol);
            self.ch_period[ch] = Some(period);
            if env_byte & 0xF8 != 0 {
                self.ch_active |= mask;
            } else {
                self.ch_active &= !mask;
            }
            return;
        }

        if self.ch_duty[ch] != Some(duty) {
            self.ch_duty[ch] = Some(duty);
            push(writes, base, (duty << 6) | len_bits);
        }
        let sw_vol = vol_macro.is_some()
            || row.volume.is_some()
            || effect.last(0xA).is_some()
            || gb.env_pace == 0;
        let mut retriggered = false;
        if sw_vol && self.ch_vol[ch] != Some(vol) {
            self.ch_vol[ch] = Some(vol);
            if env_byte & 0xF8 == 0 {
                push(writes, base + 1, 0x00);
                self.ch_active &= !mask;
                return;
            }
            push(writes, base + 1, env_byte);
            push(writes, base + 2, low);
            push(writes, base + 3, 0x80 | len_flag | (high & 7));
            self.ch_period[ch] = Some(period);
            self.ch_active |= mask;
            retriggered = true;
        }
        let hw_sweep = ch == 0 && (gb.sweep & 0x77) != 0;
        if !retriggered && self.ch_period[ch] != Some(period) && !hw_sweep {
            let prev = self.ch_period[ch].map(u16::to_le_bytes);
            if prev.is_none_or(|old| old[0] != low) {
                push(writes, base + 2, low);
            }
            if prev.is_none_or(|old| old[1] != high) {
                push(writes, base + 3, len_flag | (high & 7));
            }
            self.ch_period[ch] = Some(period);
        }
    }

    fn silence_pulse(&mut self, ch: usize, base: u8, mask: u8, writes: &mut Vec<GbWrite>) {
        if self.ch_active & mask != 0 {
            push(writes, base + 1, 0x00);
            self.ch_active &= !mask;
        }
        self.ch_duty[ch] = None;
        self.ch_vol[ch] = None;
        self.ch_period[ch] = None;
    }

    fn emit_wave(&mut self, song: &Song, writes: &mut Vec<GbWrite>) {
        let mask = 1u8 << 2;
        let voice = &self.voices[2];
        let Some(Instrument::Gb(gb)) = voice.instrument(song) else {
            self.silence_wave(mask, writes);
            return;
        };
        if !voice.active() {
            self.silence_wave(mask, writes);
            return;
        }
        let vol = voice
            .macro_value(song, MacroTarget::Volume)
            .map_or_else(|| voice.volume().min(15), clamp4);
        let nr32 = wave_volume_reg(vol);
        let period = wave_period(voice.pitch());
        let len_flag = if gb.length.is_some() { 0x40u8 } else { 0 };
        let [low, high] = period.to_le_bytes();

        if voice.triggered() {
            let want_wave = gb.wave.unwrap_or(GB_DEFAULT_WAVE);
            // Disable CH3 DAC before loading Wave RAM or triggering so DMG/MGB
            // never drops Wave RAM writes or triggers the Wave RAM corruption bug.
            push(writes, 0x1A, 0x00);
            match self.wave_ram {
                Some(current) if current == want_wave => {}
                Some(current) => {
                    for (index, (&old, &new)) in current.iter().zip(&want_wave).enumerate() {
                        if old != new {
                            let offset = u8::try_from(index).expect("16 wave bytes");
                            push(writes, 0x30 + offset, new);
                        }
                    }
                    self.wave_ram = Some(want_wave);
                }
                None => {
                    for (index, &byte) in want_wave.iter().enumerate() {
                        let offset = u8::try_from(index).expect("16 wave bytes");
                        push(writes, 0x30 + offset, byte);
                    }
                    self.wave_ram = Some(want_wave);
                }
            }
            push(writes, 0x1A, 0x80);
            if let Some(len) = gb.length {
                push(writes, 0x1B, len);
            }
            push(writes, 0x1C, nr32);
            push(writes, 0x1D, low);
            push(writes, 0x1E, 0x80 | len_flag | (high & 7));
            self.ch_vol[2] = Some(nr32);
            self.ch_period[2] = Some(period);
            self.ch_active |= mask;
            return;
        }

        if self.ch_vol[2] != Some(nr32) {
            self.ch_vol[2] = Some(nr32);
            push(writes, 0x1C, nr32);
        }
        if self.ch_period[2] != Some(period) {
            let prev = self.ch_period[2].map(u16::to_le_bytes);
            if prev.is_none_or(|old| old[0] != low) {
                push(writes, 0x1D, low);
            }
            if prev.is_none_or(|old| old[1] != high) {
                push(writes, 0x1E, len_flag | (high & 7));
            }
            self.ch_period[2] = Some(period);
        }
    }

    fn silence_wave(&mut self, mask: u8, writes: &mut Vec<GbWrite>) {
        if self.ch_active & mask != 0 {
            push(writes, 0x1A, 0x00);
            self.ch_active &= !mask;
        }
        self.ch_vol[2] = None;
        self.ch_period[2] = None;
    }

    fn emit_noise(
        &mut self,
        song: &Song,
        row: &Row,
        effect: super::voice::Effects,
        writes: &mut Vec<GbWrite>,
    ) {
        let mask = 1u8 << 3;
        let voice = &self.voices[3];
        let Some(Instrument::Gb(gb)) = voice.instrument(song) else {
            self.silence_noise(mask, writes);
            return;
        };
        if !voice.active() {
            self.silence_noise(mask, writes);
            return;
        }
        let noise_macro = voice.macro_value(song, MacroTarget::Noise).map(clamp4);
        let short_mode = noise_macro.map_or_else(
            || self.noise_short_override.unwrap_or(gb.noise_short),
            |value| value & 8 != 0,
        );
        let div_override = noise_macro
            .and_then(|value| {
                let div = value & 7;
                (div != 0).then_some(div)
            })
            .or(self.noise_div_override);
        let nr43 = noise_register(voice.pitch(), short_mode, div_override);
        let vol_macro = voice.macro_value(song, MacroTarget::Volume).map(clamp4);
        let vol = vol_macro.unwrap_or_else(|| voice.volume().min(15));
        let len_flag = if gb.length.is_some() { 0x40u8 } else { 0 };
        let env_byte = envelope_byte(vol, gb);

        if voice.triggered() {
            if let Some(len) = gb.length {
                push(writes, 0x20, len & 0x3F);
            }
            push(writes, 0x21, env_byte);
            push(writes, 0x22, nr43);
            push(writes, 0x23, 0x80 | len_flag);
            self.ch_vol[3] = Some(vol);
            self.ch4_poly = Some(nr43);
            if env_byte & 0xF8 != 0 {
                self.ch_active |= mask;
            } else {
                self.ch_active &= !mask;
            }
            return;
        }

        if self.ch4_poly != Some(nr43) {
            self.ch4_poly = Some(nr43);
            push(writes, 0x22, nr43);
        }
        let sw_vol = vol_macro.is_some()
            || row.volume.is_some()
            || effect.last(0xA).is_some()
            || gb.env_pace == 0;
        if sw_vol && self.ch_vol[3] != Some(vol) {
            self.ch_vol[3] = Some(vol);
            if env_byte & 0xF8 == 0 {
                push(writes, 0x21, 0x00);
                self.ch_active &= !mask;
            } else {
                push(writes, 0x21, env_byte);
                push(writes, 0x23, 0x80 | len_flag);
                self.ch_active |= mask;
            }
        }
    }

    fn silence_noise(&mut self, mask: u8, writes: &mut Vec<GbWrite>) {
        if self.ch_active & mask != 0 {
            push(writes, 0x21, 0x00);
            self.ch_active &= !mask;
        }
        self.ch_vol[3] = None;
        self.ch4_poly = None;
    }
}

fn push(writes: &mut Vec<GbWrite>, reg: u8, value: u8) {
    writes.push(GbWrite { reg, value });
}

const fn envelope_byte(volume: u8, gb: &GbInstrument) -> u8 {
    ((volume & 15) << 4) | (if gb.env_up { 8 } else { 0 }) | (gb.env_pace & 7)
}

fn encode_pan(pan: [u8; 4]) -> u8 {
    let mut nr51 = 0u8;
    for (channel, &mask) in pan.iter().enumerate() {
        if mask & 1 != 0 {
            nr51 |= 1 << channel;
        }
        if mask & 2 != 0 {
            nr51 |= 1 << (channel + 4);
        }
    }
    nr51
}

fn clamp4(value: i16) -> u8 {
    u8::try_from(value.clamp(0, 15)).expect("four-bit value")
}
