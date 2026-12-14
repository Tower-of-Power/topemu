// SPDX-License-Identifier: MPL-2.0
//! Data-only Echo export: `.esf` stream, `.eif` FM instruments, `.eef`
//! PSG envelopes and `.ewf` PCM waveforms.
//!
//! This module is a data exporter only: it emits the instrument files
//! and the note-stream bytes described by the public Echo format
//! specifications, and never embeds any third-party Echo driver binary.
//! Playback of the produced files is left to an external Echo driver.
//! Export is restricted to unexpanded Mega Drive songs
//! (`System::Md`, `Expansion::None`); the song is first validated with
//! [`crate::compiler::compile`], so traversal limits and effect
//! semantics match the rest of the engine.
//!
//! # `.esf` stream format
//!
//! A raw `.esf` carries no PAL/NTSC rate header: one delay tick is one
//! engine field, so playback timing is native-rate (60 Hz NTSC field)
//! regardless of the song's render profile. A single shared pointer
//! list (`0..=255`) addresses every `.eif`, `.eef` and `.ewf` entry in
//! first-use order. Channel nibbles skip `$x3` and `$x7` for FM:
//! FM1..FM6 use `0, 1, 2, 4, 5, 6`, PSG1..PSG3 and Noise use
//! `8, 9, 0xA, 0xB`, and PCM on FM6 uses `0xC`.
//!
//! | Opcode | Meaning |
//! |---|
//! | `$00\|ch nn` | FM note-on, `nn = 32*oct + 2*semi + 1` |
//! | `$08\|p nn` | PSG tone note-on, `nn = 24*oct + 2*semi` |
//! | `$0B mode` | PSG noise note-on |
//! | `$0C idx` | PCM note-on (EWF index) |
//! | `$10\|ch` | Note-off (`$1C` stops PCM and re-enables FM6) |
//! | `$20\|ch att` | Volume attenuation |
//! | `$30\|ch a4 a0` / `$38\|p lo hi` | Raw frequency write |
//! | `$3B mode` | PSG noise mode change without retrigger |
//! | `$40\|ch idx` / `$48\|p idx` | Set FM / PSG instrument |
//! | `$D0..$DF` | Short delay 1..=16 ticks |
//! | `$F0\|ch 0xC0` | FM channel pan (center) |
//! | `$FC` / `$FD` | Loop end / loop start |
//! | `$FE nn` | Long delay (`0` means 256 ticks) |
//! | `$FF` | End of stream (non-looping) |
//!
//! Raw PSG frequency writes (`$38..$3A`) suppress `.eef` semitone
//! shifting until the next note, per the upstream `esf.txt` caveat.
//! A loop is emitted as `$FD` at the loop field (after flushing the
//! preceding delay) with `$FC` terminating the stream; a non-looping
//! song flushes its trailing delay and ends with `$FF`. `$FC` and
//! `$FF` are never both emitted.
//!
//! # `.eif` instrument format
//!
//! The 29-byte FM patch layout is implemented by
//! [`crate::patch::export_eif`]; this module reuses it directly.
//!
//! # `.eef` envelope format
//!
//! One byte per tick (1/60 s): the low nibble is attenuation relative
//! to the note volume and the high nibble is a semitone shift added to
//! the current note. `$FE` marks the loop start and `$FF` the loop
//! end, with at least one tick byte between them. A PSG instrument
//! with no volume or arpeggio macro is the canonical flat envelope
//! `[0xFE, 0x00, 0xFF]`.
//!
//! # Unsupported effects and profile caveats
//!
//! FM control effects (`10xx` LFO, `11xx` feedback, `61xx` algorithm,
//! `12xx..15xx` per-operator TL overrides, `18xx` FM3 split) and FM
//! `Tl1..Tl4` macros are not emitted as raw `$F8`/`$F9` register writes
//! in this data-only exporter. [`crate::RenderProfile::Pal`] songs are
//! exported using one `.esf` delay tick per 50 Hz engine field because
//! raw `.esf` files have no rate header and assume 60 Hz NTSC timing.
//!
//! # `.ewf` waveform format and U-0923
//!
//! Unsigned 8-bit mono PCM in `$00..=$FE` (`0xFF` samples clamp to
//! `0xFE`), terminated by `$FF`. The playback rate is unresolved
//! (see `docs/unknowns/U-0923-echo-ewf-pcm-rate.md`: upstream gives
//! 10,250 Hz, the `MegaDrive` Wiki gives 10,650 Hz), so
//! [`export_song`] refuses to guess: when a DAC sample triggers and
//! [`ExportOptions::ewf_pcm_rate`] is `None` it returns
//! [`Error::UnresolvedPcmRate`]. Callers that have qualified a release
//! pass `Some(rate)` explicitly.
//!
//! # References
//!
//! - Official Echo documentation `Echo/doc/esf.txt`, `Echo/doc/eif.txt`,
//!   `Echo/doc/eef.txt` and `Echo/doc/ewf.txt` (format specifications
//!   only; no driver or tracker source code was consulted).
//! - `docs/unknowns/U-0923-echo-ewf-pcm-rate.md`.
//! - The pitch formulas mirror `compiler::voice` in this crate.

use std::{collections::HashMap, fmt};

use crate::compiler;
use crate::patch;
use crate::{
    Effect, Expansion, Id, Instrument, MacroTarget, Note, PsgInstrument, Row, Sample, Song, System,
};

const SEMITONE: i32 = 256;
const MAX_PITCH: i32 = 119 * SEMITONE;
const RATIO: [u64; 13] = [
    16_777_216, 17_774_841, 18_831_788, 19_951_585, 21_137_968, 22_394_897, 23_726_566, 25_137_421,
    26_632_170, 28_215_802, 29_893_600, 31_671_166, 33_554_432,
];
const FM_NIBBLES: [u8; 6] = [0x00, 0x01, 0x02, 0x04, 0x05, 0x06];
const PSG_NIBBLES: [u8; 4] = [0x08, 0x09, 0x0A, 0x0B];
const MACROS: [MacroTarget; 8] = [
    MacroTarget::Volume,
    MacroTarget::Arp,
    MacroTarget::Pitch,
    MacroTarget::Noise,
    MacroTarget::Tl1,
    MacroTarget::Tl2,
    MacroTarget::Tl3,
    MacroTarget::Tl4,
];
const EEF_UNROLL_CAP: usize = 256;

/// Options for [`export_song`].
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct ExportOptions {
    /// PCM playback rate in Hz for `.ewf` resampling. `None` refuses
    /// any song that triggers a DAC sample (see U-0923 in the module
    /// documentation) instead of guessing a rate.
    pub ewf_pcm_rate: Option<u32>,
}

/// Kind of a file in the shared [`EchoBundle`] pointer list.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum InstrumentKind {
    /// Echo Instrument Format (`.eif`).
    Eif,
    /// Echo Envelope Format (`.eef`).
    Eef,
    /// Echo Waveform Format (`.ewf`).
    Ewf,
}

impl InstrumentKind {
    /// Lowercase file extension without a dot.
    #[must_use]
    pub const fn extension(self) -> &'static str {
        match self {
            Self::Eif => "eif",
            Self::Eef => "eef",
            Self::Ewf => "ewf",
        }
    }
}

/// One instrument file in the shared pointer list. `source_id` is the
/// instrument id for `.eif`/`.eef` entries and the sample id for
/// `.ewf` entries.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct EchoInstrument {
    /// Position in the shared pointer list (`0..=255`).
    pub index: u8,
    /// Source instrument or sample id.
    pub source_id: Id,
    /// File kind.
    pub kind: InstrumentKind,
    /// File bytes.
    pub bytes: Vec<u8>,
}

/// A complete Echo export: the `.esf` stream plus every instrument
/// file it references, in pointer-list order.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct EchoBundle {
    /// The `.esf` stream bytes.
    pub esf: Vec<u8>,
    /// Instrument files in first-use order; `instruments[i].index == i`.
    pub instruments: Vec<EchoInstrument>,
}

/// Errors returned by the Echo exporters.
#[derive(Debug)]
pub enum Error {
    /// The song does not compile for the Mega Drive driver format.
    Compile(compiler::Error),
    /// Encoding an FM instrument as `.eif` failed.
    Patch(patch::Error),
    /// Echo export supports unexpanded Mega Drive songs only.
    UnsupportedTarget,
    /// A DAC sample triggers but no PCM rate was supplied (U-0923).
    UnresolvedPcmRate,
    /// A zero PCM rate was supplied.
    InvalidPcmRate,
    /// A DAC usage has no fixed-rate `.ewf` equivalent.
    UnsupportedDac(&'static str),
    /// A PSG macro has no `.eef` equivalent.
    UnsupportedEnvelope(&'static str),
    /// A note pitch is outside the Echo note-on range for its channel.
    PitchOutOfRange {
        /// Tracker channel index (`0..10`).
        channel: usize,
        /// Offending pitch.
        pitch: u8,
    },
    /// More than 256 instruments would be required.
    TooManyInstruments,
}

impl fmt::Display for Error {
    fn fmt(&self, out: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Compile(error) => error.fmt(out),
            Self::Patch(error) => error.fmt(out),
            Self::UnsupportedTarget => {
                out.write_str("Echo export supports unexpanded Mega Drive songs only")
            }
            Self::UnresolvedPcmRate => out.write_str(
                "Echo EWF PCM playback rate is unresolved (U-0923): \
                 pass ExportOptions::ewf_pcm_rate explicitly",
            ),
            Self::InvalidPcmRate => out.write_str("Echo EWF PCM rate must be greater than zero"),
            Self::UnsupportedDac(reason) => write!(out, "unsupported DAC usage: {reason}"),
            Self::UnsupportedEnvelope(reason) => {
                write!(out, "unsupported PSG envelope: {reason}")
            }
            Self::PitchOutOfRange { channel, pitch } => {
                write!(out, "pitch {pitch} out of range on channel {}", channel + 1)
            }
            Self::TooManyInstruments => {
                out.write_str("Echo export requires more than 256 instruments")
            }
        }
    }
}

impl std::error::Error for Error {}

fn ratio_fraction(pitch: i32) -> u64 {
    let n = usize::try_from(pitch / SEMITONE).expect("octave interval");
    let fraction = u64::try_from(pitch % SEMITONE).expect("positive fraction");
    RATIO[n] + (RATIO[n + 1] - RATIO[n]) * fraction / 256
}

pub(crate) fn pitch_ratio(pitch: i32) -> u64 {
    let octave = pitch.div_euclid(12 * SEMITONE);
    let ratio = ratio_fraction(pitch.rem_euclid(12 * SEMITONE));
    if octave < 0 {
        ratio >> -octave
    } else {
        ratio << octave
    }
}

fn hz_q16(pitch: i32) -> u64 {
    (pitch_ratio(pitch) * 440 * 65_536) / (RATIO[9] << 4)
}

fn fm_pitch(pitch: i32, mclk: u64) -> u16 {
    let frequency = hz_q16(pitch);
    let block = u16::try_from((pitch / (12 * SEMITONE)).min(7)).expect("nonnegative pitch");
    let denominator = (mclk << block) * 65_536;
    let fnum = ((frequency * 1008 * (1 << 21) + denominator / 2) / denominator).min(2047);
    (block << 11) | u16::try_from(fnum).expect("11-bit frequency")
}

fn psg_period(pitch: i32, mclk: u64) -> u16 {
    let denominator = hz_q16(pitch) * 480;
    let period = ((mclk * 65_536 + denominator / 2) / denominator).clamp(1, 1023);
    u16::try_from(period).expect("10-bit period")
}

// ---------------------------------------------------------------------
// .eef
// ---------------------------------------------------------------------

fn arp_high_nibble(shift: i16) -> Result<u8, Error> {
    Ok(match shift {
        0 => 0x00,
        1 => 0x10,
        2 => 0x20,
        3 => 0x30,
        4 => 0x40,
        6 => 0x50,
        8 => 0x60,
        12 => 0x70,
        -1 => 0x80,
        -2 => 0x90,
        -3 => 0xA0,
        -4 => 0xB0,
        -6 => 0xC0,
        -8 => 0xD0,
        -12 => 0xE0,
        _ => {
            return Err(Error::UnsupportedEnvelope(
                "arpeggio shift not representable in .eef",
            ));
        }
    })
}

fn volume_nibble(value: i16) -> Result<u8, Error> {
    if (0..=15).contains(&value) {
        Ok(u8::try_from(15 - value).expect("attenuation fits"))
    } else {
        Err(Error::UnsupportedEnvelope(
            "volume macro value outside 0..=15",
        ))
    }
}

fn frame_non_looping(ticks: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(ticks.len() + 2);
    let (head, last) = ticks.split_at(ticks.len() - 1);
    out.extend_from_slice(head);
    out.push(0xFE);
    out.extend_from_slice(last);
    out.push(0xFF);
    out
}

fn frame_looping(ticks: &[u8], loop_start: usize) -> Vec<u8> {
    let mut out = Vec::with_capacity(ticks.len() + 2);
    out.extend_from_slice(&ticks[..loop_start]);
    out.push(0xFE);
    out.extend_from_slice(&ticks[loop_start..]);
    out.push(0xFF);
    out
}

/// Macro position at unrolled tick `t` for one lane.
fn lane_at(values: &[i16], loop_start: Option<usize>, t: usize) -> usize {
    if t < values.len() {
        t
    } else if let Some(ls) = loop_start {
        let period = values.len() - ls;
        ls + (t - ls) % period
    } else {
        values.len() - 1
    }
}

/// Export a PSG instrument as `.eef` envelope bytes.
///
/// # Errors
/// [`Error::UnsupportedEnvelope`] for macro targets other than
/// volume/arpeggio, out-of-range volume values, arpeggio shifts the
/// format cannot represent, empty macros, invalid loop starts, and
/// volume+arpeggio loops whose alignment exceeds the unroll cap.
pub fn export_eef(psg: &PsgInstrument) -> Result<Vec<u8>, Error> {
    for target in psg.macros.keys() {
        if !matches!(target, MacroTarget::Volume | MacroTarget::Arp) {
            return Err(Error::UnsupportedEnvelope(
                "only volume and arpeggio macros are representable in .eef",
            ));
        }
    }
    let volume = psg.macros.get(&MacroTarget::Volume);
    let arp = psg.macros.get(&MacroTarget::Arp);
    if volume.is_none() && arp.is_none() {
        return Ok(vec![0xFE, 0x00, 0xFF]);
    }
    // Validate every value up front and pre-encode per-note bytes.
    let vol_bytes: Option<Vec<u8>> = match volume {
        Some(mac) => {
            if mac.values.is_empty() {
                return Err(Error::UnsupportedEnvelope("empty volume macro"));
            }
            let loop_start = check_loop_start(mac.loop_start, mac.values.len())?;
            let _ = loop_start;
            Some(
                mac.values
                    .iter()
                    .map(|&v| volume_nibble(v))
                    .collect::<Result<_, _>>()?,
            )
        }
        None => None,
    };
    let arp_bytes: Option<Vec<u8>> = match arp {
        Some(mac) => {
            if mac.values.is_empty() {
                return Err(Error::UnsupportedEnvelope("empty arpeggio macro"));
            }
            let _ = check_loop_start(mac.loop_start, mac.values.len())?;
            Some(
                mac.values
                    .iter()
                    .map(|&v| arp_high_nibble(v))
                    .collect::<Result<_, _>>()?,
            )
        }
        None => None,
    };
    match (volume, arp, &vol_bytes, &arp_bytes) {
        (Some(mac), None, Some(vol), None) => Ok(frame_single(mac, vol)),
        (None, Some(mac), None, Some(arp)) => Ok(frame_single(mac, arp)),
        (Some(vol_mac), Some(arp_mac), Some(vol), Some(arp)) => {
            frame_both(vol_mac, arp_mac, vol, arp)
        }
        _ => unreachable!("macro presence matches encoded lanes"),
    }
}

fn check_loop_start(loop_start: Option<u16>, len: usize) -> Result<Option<usize>, Error> {
    match loop_start {
        Some(ls) => {
            let ls = usize::from(ls);
            if ls >= len {
                return Err(Error::UnsupportedEnvelope(
                    "macro loop start is outside the macro",
                ));
            }
            Ok(Some(ls))
        }
        None => Ok(None),
    }
}

fn frame_single(mac: &crate::Macro, bytes: &[u8]) -> Vec<u8> {
    match check_loop_start(mac.loop_start, bytes.len()) {
        Ok(Some(ls)) => frame_looping(bytes, ls),
        _ => frame_non_looping(bytes),
    }
}

fn frame_both(
    vol_mac: &crate::Macro,
    arp_mac: &crate::Macro,
    vol: &[u8],
    arp: &[u8],
) -> Result<Vec<u8>, Error> {
    let vol_loop = vol_mac.loop_start.map(usize::from);
    let arp_loop = arp_mac.loop_start.map(usize::from);
    if vol_loop.is_none() && arp_loop.is_none() {
        let len = vol.len().max(arp.len());
        let ticks: Vec<u8> = (0..len)
            .map(|i| vol[i.min(vol.len() - 1)] | arp[i.min(arp.len() - 1)])
            .collect();
        return Ok(frame_non_looping(&ticks));
    }
    if vol.len() == arp.len() {
        if let (Some(loop_start), Some(arp_start)) = (vol_loop, arp_loop) {
            if loop_start == arp_start {
                let ticks: Vec<u8> = vol.iter().zip(arp).map(|(&v, &a)| v | a).collect();
                return Ok(frame_looping(&ticks, loop_start));
            }
        }
    }
    // Unroll deterministic lane positions until the position pair
    // repeats; the repeated position opens the loop.
    let mut seen: HashMap<(usize, usize), usize> = HashMap::new();
    let mut ticks: Vec<u8> = Vec::new();
    let mut t = 0usize;
    loop {
        if t >= EEF_UNROLL_CAP {
            return Err(Error::UnsupportedEnvelope(
                "volume/arpeggio loop alignment exceeds the .eef unroll cap",
            ));
        }
        let vp = lane_at(&vol_mac.values, vol_loop, t);
        let ap = lane_at(&arp_mac.values, arp_loop, t);
        let state = (vp, ap);
        if let Some(&start) = seen.get(&state) {
            return Ok(frame_looping(&ticks, start));
        }
        seen.insert(state, t);
        ticks.push(vol[vp] | arp[ap]);
        t += 1;
    }
}

// ---------------------------------------------------------------------
// .ewf
// ---------------------------------------------------------------------

/// Export a sample as `.ewf` bytes at `target_rate` Hz.
///
/// # Errors
/// [`Error::InvalidPcmRate`] for a zero target rate and
/// [`Error::UnsupportedDac`] for empty/zero-rate or looping samples.
///
/// # Panics
/// Panics only if a length conversion that is checked on every
/// supported platform fails.
pub fn export_ewf(sample: &Sample, target_rate: u32) -> Result<Vec<u8>, Error> {
    if target_rate == 0 {
        return Err(Error::InvalidPcmRate);
    }
    if sample.rate == 0 || sample.pcm.is_empty() {
        return Err(Error::UnsupportedDac("empty or zero-rate DAC sample"));
    }
    if sample.loop_bounds.is_some() {
        return Err(Error::UnsupportedDac("looping DAC samples are unsupported"));
    }
    let source_len = u64::try_from(sample.pcm.len()).expect("sample length fits u64");
    let dest_len = usize::try_from(
        source_len
            .saturating_mul(u64::from(target_rate))
            .div_ceil(u64::from(sample.rate)),
    )
    .map_err(|_| Error::UnsupportedDac("DAC sample is too large"))?;
    let mut out: Vec<u8> = (0..dest_len)
        .map(|i| {
            let index = usize::try_from(
                u64::try_from(i).expect("index fits u64") * u64::from(sample.rate)
                    / u64::from(target_rate),
            )
            .expect("resampled index inside the source sample");
            let byte = sample.pcm[index];
            byte.min(0xFE)
        })
        .collect();
    out.push(0xFF);
    Ok(out)
}

// ---------------------------------------------------------------------
// .esf song export
// ---------------------------------------------------------------------

#[derive(Clone, Copy, Default)]
struct Effects([Option<Effect>; 4]);

impl Effects {
    fn last(&self, command: u8) -> Option<u8> {
        self.0
            .iter()
            .flatten()
            .rfind(|fx| fx.command == command)
            .map(|fx| fx.value)
    }

    fn slide(self) -> Option<Effect> {
        self.0
            .into_iter()
            .flatten()
            .rfind(|fx| matches!(fx.command, 1..=3))
    }
}

#[derive(Clone, Copy)]
struct Channel {
    selected: Option<Id>,
    patch: Option<Id>,
    emitted_patch: Option<Id>,
    active: bool,
    key_on: bool,
    base_pitch: i32,
    target: Option<i32>,
    volume: Option<u8>,
    memory: [u8; 6],
    vibrato_phase: u8,
    macro_steps: [u16; 8],
    pitch_offset: i32,
    noise_mode: u8,
    effects: Effects,
    pan_emitted: bool,
    last_attenuation: Option<u8>,
    last_fm_pitch: Option<u16>,
    last_psg_period: Option<u16>,
    last_noise: Option<u8>,
    playing_sample: Option<Id>,
}

impl Default for Channel {
    fn default() -> Self {
        Self {
            selected: None,
            patch: None,
            emitted_patch: None,
            active: false,
            key_on: false,
            base_pitch: 0,
            target: None,
            volume: None,
            memory: [0; 6],
            vibrato_phase: 0,
            macro_steps: [0; 8],
            pitch_offset: 0,
            noise_mode: 0,
            effects: Effects([None; 4]),
            pan_emitted: false,
            last_attenuation: None,
            last_fm_pitch: None,
            last_psg_period: None,
            last_noise: None,
            playing_sample: None,
        }
    }
}

fn resolve_effects(channel: &mut Channel, row: &Row) -> Effects {
    let mut result = [None; 4];
    for (out, effect) in result.iter_mut().zip(&row.effects) {
        *out = effect.map(|mut fx| {
            if let Some(mem) = match fx.command {
                0..=4 => Some(usize::from(fx.command)),
                0xA => Some(5),
                _ => None,
            } {
                let old = channel.memory[mem];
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
                channel.memory[mem] = fx.value;
            }
            fx
        });
    }
    Effects(result)
}

fn fm_instruments_macros(
    song: &Song,
    id: Id,
) -> Option<&std::collections::BTreeMap<MacroTarget, crate::Macro>> {
    match song.instruments.get(&id) {
        Some(Instrument::Fm(fm)) => Some(&fm.macros),
        Some(Instrument::Psg(psg)) => Some(&psg.macros),
        _ => None,
    }
}

fn macro_lane(song: &Song, ch: &Channel, target: MacroTarget) -> Option<i16> {
    let id = ch.patch?;
    let lanes = fm_instruments_macros(song, id)?;
    let lane = lanes.get(&target)?;
    let index = MACROS.iter().position(|&item| item == target)?;
    lane.values.get(usize::from(ch.macro_steps[index])).copied()
}

fn dac_of(song: &Song, id: Option<Id>) -> Option<crate::DacInstrument> {
    match id.and_then(|id| song.instruments.get(&id)) {
        Some(Instrument::Dac(dac)) => Some(*dac),
        _ => None,
    }
}

fn has_volume_macro(song: &Song, id: Id) -> bool {
    matches!(song.instruments.get(&id), Some(Instrument::Psg(psg)) if psg.macros.contains_key(&MacroTarget::Volume))
}

struct Encoder<'a> {
    song: &'a Song,
    options: ExportOptions,
    esf: Vec<u8>,
    events: Vec<u8>,
    instruments: Vec<EchoInstrument>,
    fm_index: HashMap<Id, u8>,
    psg_index: HashMap<Id, u8>,
    ewf_index: HashMap<Id, u8>,
    channels: [Channel; 10],
    dac_mode: bool,
    sample_phase: u64,
}

impl Encoder<'_> {
    fn push(&mut self, bytes: &[u8]) {
        self.events.extend_from_slice(bytes);
    }

    fn assign_eif(&mut self, id: Id) -> Result<u8, Error> {
        if let Some(&idx) = self.fm_index.get(&id) {
            return Ok(idx);
        }
        if self.instruments.len() >= 256 {
            return Err(Error::TooManyInstruments);
        }
        let Instrument::Fm(fm) = &self.song.instruments[&id] else {
            return Err(Error::UnsupportedTarget);
        };
        let bytes = patch::export_eif(fm).map_err(Error::Patch)?.to_vec();
        self.register_inner(id, InstrumentKind::Eif, bytes)
    }

    fn assign_eef(&mut self, id: Id) -> Result<u8, Error> {
        if let Some(&idx) = self.psg_index.get(&id) {
            return Ok(idx);
        }
        if self.instruments.len() >= 256 {
            return Err(Error::TooManyInstruments);
        }
        let Instrument::Psg(psg) = &self.song.instruments[&id] else {
            return Err(Error::UnsupportedTarget);
        };
        let bytes = export_eef(psg)?;
        self.register_inner(id, InstrumentKind::Eef, bytes)
    }

    fn assign_ewf(&mut self, sample_id: Id) -> Result<u8, Error> {
        if let Some(&idx) = self.ewf_index.get(&sample_id) {
            return Ok(idx);
        }
        if self.instruments.len() >= 256 {
            return Err(Error::TooManyInstruments);
        }
        let rate = self.options.ewf_pcm_rate.ok_or(Error::UnresolvedPcmRate)?;
        let sample = self
            .song
            .samples
            .get(&sample_id)
            .ok_or(Error::UnsupportedDac("DAC sample is missing"))?;
        let bytes = export_ewf(sample, rate)?;
        self.register_inner(sample_id, InstrumentKind::Ewf, bytes)
    }

    fn register_inner(
        &mut self,
        source_id: Id,
        kind: InstrumentKind,
        bytes: Vec<u8>,
    ) -> Result<u8, Error> {
        if self.instruments.len() >= 256 {
            return Err(Error::TooManyInstruments);
        }
        let index = u8::try_from(self.instruments.len()).expect("checked index fits u8");
        self.instruments.push(EchoInstrument {
            index,
            source_id,
            kind,
            bytes,
        });
        match kind {
            InstrumentKind::Eif => {
                self.fm_index.insert(source_id, index);
            }
            InstrumentKind::Eef => {
                self.psg_index.insert(source_id, index);
            }
            InstrumentKind::Ewf => {
                self.ewf_index.insert(source_id, index);
            }
        }
        Ok(index)
    }

    /// Emit the note-off for a sounding channel (also used by stops).
    fn note_off(&mut self, channel: usize) {
        if channel < 6 {
            let nibble = FM_NIBBLES[channel];
            if channel == 5 && self.dac_mode {
                if self.channels[5].playing_sample.is_some() {
                    self.push(&[0x1C]);
                    self.channels[5].playing_sample = None;
                }
            } else if self.channels[channel].patch.is_some_and(|id| {
                matches!(self.song.instruments.get(&id), Some(Instrument::Dac(_)))
            }) && channel == 5
            {
                // Sample instrument outside DAC mode cannot sound in a
                // compiled song; keep the PCM stop form for safety.
                self.push(&[0x1C]);
            } else {
                self.push(&[0x10 | nibble]);
            }
        } else {
            let nibble = PSG_NIBBLES[channel - 6];
            self.push(&[0x10 | nibble]);
        }
    }

    fn stop_channel(&mut self, channel: usize) {
        let ch = &mut self.channels[channel];
        if ch.active {
            // FM6 in DAC mode playing a sample stops via $1C.
            let is_dac = channel == 5 && self.dac_mode && ch.playing_sample.is_some();
            if is_dac {
                self.push(&[0x1C]);
                self.channels[channel].playing_sample = None;
            } else {
                self.note_off(channel);
            }
        }
        let ch = &mut self.channels[channel];
        ch.active = false;
        ch.key_on = false;
        ch.target = None;
        ch.last_fm_pitch = None;
        ch.last_psg_period = None;
    }

    fn pitch_now(&self, song: &Song, channel: usize) -> i32 {
        let ch = &self.channels[channel];
        let mut pitch = ch.base_pitch + ch.pitch_offset;
        if channel < 6 {
            pitch += i32::from(macro_lane(song, ch, MacroTarget::Arp).unwrap_or(0)) * SEMITONE;
            pitch += i32::from(macro_lane(song, ch, MacroTarget::Pitch).unwrap_or(0));
        }
        pitch.clamp(0, MAX_PITCH)
    }

    fn emit_psg_volume(&mut self, channel: usize, id: Id) {
        let nibble = PSG_NIBBLES[channel - 6];
        let attenuation = if has_volume_macro(self.song, id) {
            0
        } else {
            let vol = self.channels[channel]
                .volume
                .unwrap_or(match &self.song.instruments[&id] {
                    Instrument::Psg(psg) => psg.volume,
                    _ => 15,
                });
            15 - vol.min(15)
        };
        if self.channels[channel].last_attenuation != Some(attenuation) {
            self.channels[channel].last_attenuation = Some(attenuation);
            self.push(&[0x20 | nibble, attenuation]);
        }
    }

    fn emit_fm_volume(&mut self, channel: usize) {
        let nibble = FM_NIBBLES[channel];
        let attenuation = 127 - self.channels[channel].volume.unwrap_or(127).min(127);
        if self.channels[channel].last_attenuation != Some(attenuation) {
            self.channels[channel].last_attenuation = Some(attenuation);
            self.push(&[0x20 | nibble, attenuation]);
        }
    }

    /// Advance one channel for one field and emit its events.
    #[allow(clippy::too_many_lines)]
    fn field_channel(
        &mut self,
        channel: usize,
        row: &Row,
        tick_in_row: usize,
        dac_slots: usize,
        mode_switched_on: bool,
    ) -> Result<(), Error> {
        let tick_u8 = u8::try_from(tick_in_row).ok();
        let effects = self.channels[channel].effects;
        let due = tick_u8 == Some(effects.last(0xED).unwrap_or(0));
        let mut started = false;
        let mut pending_sample: Option<Id> = None;

        if due {
            if let Some(id) = row.instrument {
                self.channels[channel].selected = Some(id);
            }
            if row.note == Note::Off {
                self.stop_channel(channel);
            }
            if let Note::Pitch(note) = row.note {
                let pitch = i32::from(note) * SEMITONE;
                let portamento = self.channels[channel].active
                    && effects.slide().is_some_and(|fx| fx.command == 3);
                if portamento {
                    self.channels[channel].target = Some(pitch);
                } else {
                    // Stop the previous note, then start the new one.
                    self.stop_channel(channel);
                    let id = self.channels[channel]
                        .selected
                        .expect("compiled note has a selected instrument");
                    if self.channels[channel].patch != Some(id)
                        || self.channels[channel].volume.is_none()
                    {
                        self.channels[channel].volume = Some(match &self.song.instruments[&id] {
                            Instrument::Psg(psg) => psg.volume.min(15),
                            _ => 127,
                        });
                    }
                    {
                        let ch = &mut self.channels[channel];
                        ch.patch = Some(id);
                        ch.active = true;
                        ch.key_on = true;
                        ch.base_pitch = pitch;
                        ch.vibrato_phase = 0;
                        ch.macro_steps = [0; 8];
                        ch.target = None;
                        ch.last_fm_pitch = None;
                        ch.last_psg_period = None;
                    }
                    started = true;
                    if channel == 5 {
                        if let Some(dac) = dac_of(self.song, Some(id)) {
                            pending_sample = Some(dac.sample);
                        }
                    }
                }
            }
            if let Some(volume) = row.volume {
                self.channels[channel].volume = Some(volume);
            }
        }

        let row_start = tick_in_row == 0;
        if row_start {
            if let Some(value) = effects.last(0x20) {
                self.channels[channel].noise_mode = (value & 1) << 2 | value >> 4;
            }
        }

        if tick_in_row != 0 && self.channels[channel].active && !self.channels[channel].key_on {
            // Modulate: slides, vibrato phase, volume slide.
            if let Some(fx) = effects.slide() {
                let ch = &mut self.channels[channel];
                let step = i32::from(fx.value);
                ch.base_pitch = match fx.command {
                    1 => ch.base_pitch + step,
                    2 => ch.base_pitch - step,
                    _ => ch.target.map_or(ch.base_pitch, |target| {
                        ch.base_pitch + (target - ch.base_pitch).clamp(-step, step)
                    }),
                }
                .clamp(0, MAX_PITCH);
            }
            {
                let ch = &mut self.channels[channel];
                let rate = effects.last(4).unwrap_or(0) >> 4;
                ch.vibrato_phase = ch.vibrato_phase.wrapping_add(rate);
            }
            if let Some(value) = effects.last(0xA) {
                let max: i16 = if channel < 6 { 127 } else { 15 };
                let ch = &mut self.channels[channel];
                let current = i16::from(ch.volume.unwrap_or(if channel < 6 { 127 } else { 15 }));
                let next = (current + i16::from(value >> 4) - i16::from(value & 15)).clamp(0, max);
                ch.volume = Some(u8::try_from(next).expect("clamped volume fits u8"));
            }
        }

        let cut = tick_u8.is_some_and(|tick| effects.last(0xEC) == Some(tick));
        if cut {
            if started {
                // The note is cancelled in its birth field: emit
                // nothing for it (the previous note-off already went
                // out from the restart above).
                pending_sample = None;
                let ch = &mut self.channels[channel];
                ch.active = false;
                ch.key_on = false;
                ch.target = None;
            } else {
                self.stop_channel(channel);
            }
        }

        // Effect pitch offset (arpeggio + vibrato), mirroring voice.rs.
        {
            let arp = effects.last(0).unwrap_or(0);
            let offset = match tick_in_row % 3 {
                1 => arp >> 4,
                2 => arp & 15,
                _ => 0,
            };
            let depth = i32::from(effects.last(4).unwrap_or(0) & 15);
            let phase = i32::from(self.channels[channel].vibrato_phase);
            let triangle = if phase < 128 {
                phase * 2 - 128
            } else {
                383 - phase * 2
            };
            self.channels[channel].pitch_offset =
                i32::from(offset) * SEMITONE + triangle * depth * 16 / 128;
        }

        // DAC sample validation/sounding bookkeeping (channel 5).
        let mut sample_finished = false;
        if channel == 5 && self.dac_mode && self.channels[5].active {
            if let Some(dac) = dac_of(self.song, self.channels[5].patch) {
                let sample = self
                    .song
                    .samples
                    .get(&dac.sample)
                    .ok_or(Error::UnsupportedDac("DAC sample is missing"))?;
                if sample.loop_bounds.is_some() {
                    return Err(Error::UnsupportedDac("looping DAC samples are unsupported"));
                }
                if sample.rate == 0 || sample.pcm.is_empty() {
                    return Err(Error::UnsupportedDac("empty or zero-rate DAC sample"));
                }
                let played = dac_slots > 0;
                if played {
                    if self.channels[5].volume.unwrap_or(127) != 127 {
                        return Err(Error::UnsupportedDac("DAC sample volume differs from 127"));
                    }
                    let pitch_now = self.pitch_now(self.song, 5);
                    if pitch_now != i32::from(dac.root_note) * SEMITONE {
                        return Err(Error::UnsupportedDac(
                            "pitch-shifted or pitch-bent DAC playback",
                        ));
                    }
                }
                // Advance the sample phase by this field's DAC slots.
                let first_slot = if mode_switched_on { 2 } else { 0 };
                let played_slots = dac_slots.saturating_sub(first_slot);
                if pending_sample.is_some() {
                    self.sample_phase = 0;
                }
                let step = (1u64 << 24)
                    * u64::from(sample.rate)
                    * crate::driver::timing::DAC_SLOT
                    * crate::driver::timing::MCLK_PER_T
                    / self.song.render_profile.mclk_hz();
                let next_phase = u128::from(self.sample_phase)
                    + u128::from(step) * u128::try_from(played_slots).expect("slots fit u128");
                if (next_phase >> 24)
                    >= u128::try_from(sample.pcm.len()).expect("sample length fits u128")
                {
                    sample_finished = true;
                } else {
                    self.sample_phase = u64::try_from(next_phase).expect("phase fits u64");
                }
            }
        }

        // Emit stage.
        if self.channels[channel].active {
            let id = self.channels[channel]
                .patch
                .expect("active channel has a patch");
            // The nominal note pitch is recoverable from the row when
            // retriggered; for pitch-range checks use the row note.
            let trigger_pitch = if let Note::Pitch(p) = row.note {
                if started { Some(p) } else { None }
            } else {
                None
            };
            if channel < 6 {
                match &self.song.instruments[&id] {
                    Instrument::Fm(_) => {
                        self.emit_fm(channel, id, trigger_pitch)?;
                    }
                    Instrument::Dac(dac) if self.dac_mode && self.channels[channel].key_on => {
                        if let Some(pitch) = trigger_pitch {
                            if pitch != dac.root_note {
                                return Err(Error::UnsupportedDac("pitch-shifted DAC playback"));
                            }
                        }
                        if self.channels[5].volume.unwrap_or(127) != 127 {
                            return Err(Error::UnsupportedDac(
                                "DAC sample volume differs from 127",
                            ));
                        }
                        if pending_sample.is_some() && self.options.ewf_pcm_rate.is_none() {
                            return Err(Error::UnresolvedPcmRate);
                        }
                        let sample_id = dac.sample;
                        let idx = self.assign_ewf(sample_id)?;
                        self.push(&[0x0C, idx]);
                        self.channels[5].playing_sample = Some(sample_id);
                    }
                    _ => {}
                }
            } else {
                self.emit_psg(channel, id, trigger_pitch)?;
            }
        }

        if sample_finished {
            let ch = &mut self.channels[5];
            ch.active = false;
            ch.playing_sample = None;
            self.sample_phase = 0;
        }

        // finish_tick: macro advance, key consumption.
        {
            let ch = &mut self.channels[channel];
            let was_key_on = ch.key_on;
            let _ = was_key_on;
            ch.key_on = false;
            if ch.active {
                if let Some(patch_id) = ch.patch {
                    for (index, name) in MACROS.iter().enumerate() {
                        if let Some(lane) =
                            fm_instruments_macros(self.song, patch_id).and_then(|m| m.get(name))
                        {
                            let step = ch.macro_steps[index] + 1;
                            ch.macro_steps[index] = if usize::from(step) < lane.values.len() {
                                step
                            } else {
                                lane.loop_start.unwrap_or(step - 1)
                            };
                        }
                    }
                }
            }
        }
        Ok(())
    }

    fn emit_fm(&mut self, channel: usize, id: Id, trigger_pitch: Option<u8>) -> Result<(), Error> {
        let nibble = FM_NIBBLES[channel];
        let key_on = self.channels[channel].key_on;
        if key_on {
            let pitch = trigger_pitch.expect("FM retrigger carries the row pitch");
            if pitch > 95 {
                return Err(Error::PitchOutOfRange { channel, pitch });
            }
            if !self.channels[channel].pan_emitted {
                self.channels[channel].pan_emitted = true;
                self.push(&[0xF0 | nibble, 0xC0]);
            }
            if self.channels[channel].emitted_patch != Some(id) {
                let idx = self.assign_eif(id)?;
                self.channels[channel].emitted_patch = Some(id);
                self.push(&[0x40 | nibble, idx]);
            }
            self.emit_fm_volume(channel);
            let octave = pitch / 12;
            let semitone = pitch % 12;
            let nn = 32 * octave + 2 * semitone + 1;
            self.push(&[nibble, nn]);
            let mclk = self.song.render_profile.mclk_hz();
            let nominal = fm_pitch(i32::from(pitch) * SEMITONE, mclk);
            let raw = fm_pitch(self.pitch_now(self.song, channel), mclk);
            if raw != nominal {
                let [low, high] = raw.to_le_bytes();
                self.push(&[0x30 | nibble, high, low]);
            }
            self.channels[channel].last_fm_pitch = Some(raw);
        } else {
            self.emit_fm_volume(channel);
            let raw = fm_pitch(
                self.pitch_now(self.song, channel),
                self.song.render_profile.mclk_hz(),
            );
            if self.channels[channel].last_fm_pitch != Some(raw) {
                self.channels[channel].last_fm_pitch = Some(raw);
                let [low, high] = raw.to_le_bytes();
                self.push(&[0x30 | nibble, high, low]);
            }
        }
        Ok(())
    }

    fn emit_psg(&mut self, channel: usize, id: Id, trigger_pitch: Option<u8>) -> Result<(), Error> {
        let p = channel - 6;
        let key_on = self.channels[channel].key_on;
        if channel == 9 {
            // Noise.
            if key_on {
                if self.channels[channel].emitted_patch != Some(id) {
                    let idx = self.assign_eef(id)?;
                    self.channels[channel].emitted_patch = Some(id);
                    self.push(&[0x48 | 3, idx]);
                }
                self.emit_psg_volume(channel, id);
                let mode = self.channels[channel].noise_mode;
                self.channels[channel].last_noise = Some(mode);
                self.push(&[0x0B, mode]);
            } else {
                self.emit_psg_volume(channel, id);
                let mode = self.channels[channel].noise_mode;
                if self.channels[channel].last_noise != Some(mode) {
                    self.channels[channel].last_noise = Some(mode);
                    self.push(&[0x3B, mode]);
                }
            }
            return Ok(());
        }
        // Tone channels 6..8.
        if key_on {
            let pitch = trigger_pitch.expect("PSG retrigger carries the row pitch");
            if !(36..=107).contains(&pitch) {
                return Err(Error::PitchOutOfRange { channel, pitch });
            }
            if self.channels[channel].emitted_patch != Some(id) {
                let idx = self.assign_eef(id)?;
                self.channels[channel].emitted_patch = Some(id);
                self.push(&[0x48 | u8::try_from(p).expect("PSG index fits u8"), idx]);
            }
            self.emit_psg_volume(channel, id);
            let octave = (pitch - 36) / 12;
            let semitone = pitch % 12;
            let nn = 24 * octave + 2 * semitone;
            self.push(&[0x08 | u8::try_from(p).expect("PSG index fits u8"), nn]);
            let mclk = self.song.render_profile.mclk_hz();
            let nominal = psg_period(i32::from(pitch) * SEMITONE, mclk);
            let period = psg_period(self.pitch_now(self.song, channel), mclk);
            if period != nominal {
                self.push(&[
                    0x38 | u8::try_from(p).expect("PSG index fits u8"),
                    u8::try_from(period & 0x0F).expect("period low nibble fits u8"),
                    u8::try_from((period >> 4) & 0x3F).expect("period high bits fit u8"),
                ]);
            }
            self.channels[channel].last_psg_period = Some(period);
        } else {
            self.emit_psg_volume(channel, id);
            let period = psg_period(
                self.pitch_now(self.song, channel),
                self.song.render_profile.mclk_hz(),
            );
            if self.channels[channel].last_psg_period != Some(period) {
                self.channels[channel].last_psg_period = Some(period);
                self.push(&[
                    0x38 | u8::try_from(p).expect("PSG index fits u8"),
                    u8::try_from(period & 0x0F).expect("period low nibble fits u8"),
                    u8::try_from((period >> 4) & 0x3F).expect("period high bits fit u8"),
                ]);
            }
        }
        Ok(())
    }
}

fn flush_delay(out: &mut Vec<u8>, mut pending: usize) {
    while pending > 0 {
        if pending > 256 {
            out.extend([0xFE, 0x00]);
            pending -= 256;
        } else if pending == 256 {
            out.extend([0xFE, 0x00]);
            pending = 0;
        } else if pending <= 16 {
            out.push(0xD0 + u8::try_from(pending - 1).expect("short delay fits u8"));
            pending = 0;
        } else {
            out.extend([0xFE, u8::try_from(pending).expect("long delay fits u8")]);
            pending = 0;
        }
    }
}

/// Export one subsong as an Echo bundle (`.esf` plus instrument files).
///
/// # Errors
/// Returns [`Error::UnsupportedTarget`] for non-Mega Drive or expanded
/// songs, [`Error::InvalidPcmRate`] for `Some(0)`, compiler
/// diagnostics, [`Error::UnresolvedPcmRate`] when a DAC sample
/// triggers without an explicit PCM rate (U-0923), unsupported DAC /
/// envelope usages, pitch-range violations and pointer-list overflow.
#[allow(clippy::too_many_lines)] // Traversal, mode switching and delay flushing stay in one walk.
pub fn export_song(
    song: &Song,
    subsong: usize,
    options: ExportOptions,
) -> Result<EchoBundle, Error> {
    if song.target != System::Md || song.expansion != Expansion::None {
        return Err(Error::UnsupportedTarget);
    }
    if options.ewf_pcm_rate == Some(0) {
        return Err(Error::InvalidPcmRate);
    }
    let compiled =
        compiler::compile(song, subsong, compiler::Options::default()).map_err(Error::Compile)?;
    let total_fields = compiled.driver.ticks().len();
    let loop_tick = compiled.driver.loop_tick();
    let sub = &song.subsongs[subsong];
    let blank = Row::default();

    let mut enc = Encoder {
        song,
        options,
        esf: Vec::new(),
        events: Vec::new(),
        instruments: Vec::new(),
        fm_index: HashMap::new(),
        psg_index: HashMap::new(),
        ewf_index: HashMap::new(),
        channels: std::array::from_fn(|_| Channel::default()),
        dac_mode: false,
        sample_phase: 0,
    };

    let mut last_event_field = 0usize;
    let mut row_index = 0usize;
    for field in 0..total_fields {
        while row_index + 1 < compiled.rows.len() && compiled.rows[row_index + 1].1 <= field {
            row_index += 1;
        }
        let Some((location, row_start)) = compiled.rows.get(row_index) else {
            break;
        };
        let tick_in_row = field - *row_start;
        // Resolve row effects at the row head.
        if tick_in_row == 0 {
            let pattern_rows: Vec<&Row> = (0..10)
                .map(|ch| {
                    let pattern_id = sub.orders[location.order][ch];
                    sub.patterns[ch]
                        .get(&pattern_id)
                        .and_then(|pattern| pattern.get(location.row))
                        .unwrap_or(&blank)
                })
                .collect();
            for (ch, effect_row) in pattern_rows.iter().enumerate() {
                let effects = resolve_effects(&mut enc.channels[ch], effect_row);
                enc.channels[ch].effects = effects;
            }
        }
        // Loop marker at the loop field, before its events. Clear emission
        // suppression trackers so `$FD..$FC` is self-contained across repeats.
        if loop_tick == Some(field) {
            let delay = field.saturating_sub(last_event_field);
            flush_delay(&mut enc.esf, delay);
            enc.esf.push(0xFD);
            last_event_field = field;
            for ch in &mut enc.channels {
                ch.emitted_patch = None;
                ch.pan_emitted = false;
                ch.last_attenuation = None;
                ch.last_fm_pitch = None;
                ch.last_psg_period = None;
                ch.last_noise = None;
            }
        }
        // DAC mode switch (channel 5, 17xx) precedes voice advances.
        let mut mode_switched_on = false;
        if tick_in_row == 0 {
            if let Some(value) = enc.channels[5].effects.last(0x17) {
                let enabled = value != 0;
                if enabled != enc.dac_mode {
                    if enc.channels[5].active
                        && enc.dac_mode
                        && enc.channels[5].playing_sample.is_some()
                    {
                        enc.push(&[0x1C]);
                        enc.channels[5].playing_sample = None;
                    } else if enc.channels[5].active && !enc.dac_mode {
                        enc.note_off(5);
                    }
                    enc.dac_mode = enabled;
                    mode_switched_on = enabled;
                    let ch = &mut enc.channels[5];
                    ch.active = false;
                    ch.key_on = false;
                    ch.target = None;
                    enc.sample_phase = 0;
                }
            }
        }
        let dac_slots = match &compiled.driver.ticks()[field] {
            crate::driver::Tick::Dac(slots) => slots.len(),
            crate::driver::Tick::Plain(_) => 0,
        };
        for channel in 0..10 {
            let pattern_id = sub.orders[location.order][channel];
            let row = sub.patterns[channel]
                .get(&pattern_id)
                .and_then(|pattern| pattern.get(location.row))
                .unwrap_or(&blank);
            enc.field_channel(
                channel,
                row,
                tick_in_row,
                dac_slots,
                mode_switched_on && channel == 5,
            )?;
        }
        if !enc.events.is_empty() {
            // Delay from the last emitted event field; at the loop
            // field `last_event_field` was just reset to `field`.
            let delay = field.saturating_sub(last_event_field);
            flush_delay(&mut enc.esf, delay);
            enc.esf.append(&mut enc.events);
            last_event_field = field;
        }
    }
    let trailing = total_fields.saturating_sub(last_event_field);
    flush_delay(&mut enc.esf, trailing);
    match loop_tick {
        Some(_) => enc.esf.push(0xFC),
        None => enc.esf.push(0xFF),
    }
    Ok(EchoBundle {
        esf: enc.esf,
        instruments: enc.instruments,
    })
}
