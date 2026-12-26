// SPDX-License-Identifier: MPL-2.0
//! Per-frame register stream for POKEY and the TIA, and its replay routine.
//!
//! Unlike the other exports this is not a standalone cartridge. A program for
//! the Atari 7800 links the 0BSD routine `firmware/a7800-sound/replay.s`
//! ([`REPLAY_SOURCE`], assembled in [`REPLAY`]), places the stream [`pack`]
//! writes at a known address and calls `ts_frame` once per video frame. The
//! same stream and routine serve a 5200 or XEGS program (POKEY only, another
//! base address) once the routine is assembled with those settings.
//!
//! # Stream
//!
//! One record starts every frame.
//!
//! | First byte | Meaning |
//! |---|---|
//! | `$00`–`$69` | high nibble t (0–6), low nibble p (0–9): p POKEY writes, then t TIA writes, each an `(index, value)` pair. A POKEY index is the offset from AUDF1 ([`PokeyRegister::index`]) and a TIA index the offset from AUDC0 ([`TiaRegister::index`]) |
//! | `$80 + k` | `k` idle frames, 1 to 125 |
//! | `$FE l h` | jump: continue at `$hl` in the same frame. Never twice in a row |
//! | `$FF` | stop: idle frames forever |
//!
//! A frame writes a register at most once, POKEY registers in the order the
//! caller gives. The jump carries an absolute address, so [`pack`] takes the
//! address the program gives the stream, and [`to_ca65`] writes the stream as
//! source whose jump the linker resolves.
//!
//! # Cost
//!
//! One `ts_frame` call costs [`frame_cycles`] CPU cycles with the caller's
//! `JSR` and the `RTS`: 67 + 29p + 28t for p POKEY and t TIA writes (one less
//! when either is zero), 496 for all fifteen registers, 22 for a frame inside
//! an idle run. The figures come from the routine's listing and a cycle count
//! of every path; the source states the page-crossing penalties.

use std::fmt;

use top_sound_rig::{
    EventLog, TimedWrite,
    a2600::{TiaRegister, TiaWrite},
    pokey::{PokeyRegister, PokeyWrite},
};

use crate::{
    RenderProfile, Song, System,
    compiler::{self, tia::CompiledTia},
};

#[path = "a7800_replay.rs"]
mod replay;

/// The replay routine, assembled with its default settings: POKEY at `$0450`,
/// the TIA section and zero page `$E0`–`$E4`. It has no absolute jump, so it
/// runs wherever the program puts it.
pub const REPLAY: &[u8] = &replay::REPLAY;
/// Offset of `ts_init` in [`REPLAY`]: A and X hold the stream address.
pub const REPLAY_INIT: usize = 0;
/// Offset of `ts_frame` in [`REPLAY`].
pub const REPLAY_FRAME: usize = 0x1D;
/// The routine's ca65 source, for a program that needs other settings.
pub const REPLAY_SOURCE: &str = include_str!("../../../../firmware/a7800-sound/replay.s");

/// Export a 7800 subsong or an existing 2600 TIA subsong as linkable ca65
/// source. TIA-only packages leave the cartridge address space untouched.
///
/// # Errors
/// Returns diagnostics for invalid songs, incompatible targets or oversized streams.
pub fn export(
    song: &Song,
    subsong: usize,
    region: Option<RenderProfile>,
    options: compiler::Options,
) -> Result<super::package::Files, super::Error> {
    let pal = region.unwrap_or(song.render_profile).is_pal();
    let profile = match (song.target, pal) {
        (System::A7800, false) => RenderProfile::A7800Ntsc,
        (System::A7800, true) => RenderProfile::A7800Pal,
        (System::A2600, false) => RenderProfile::A2600Ntsc,
        (System::A2600, true) => RenderProfile::A2600Pal,
        _ => return Err(super::Error::Compile(compiler::Error::Target)),
    };
    let song = super::song_in_region(song, region.map(|_| profile));
    let (fields, loop_field) = if song.target == System::A2600 {
        let compiled =
            compiler::tia::compile(&song, subsong, options).map_err(super::Error::Compile)?;
        (tia_frames(&compiled), compiled.loop_field)
    } else {
        let compiled =
            compiler::a7800::compile(&song, subsong, options).map_err(super::Error::Compile)?;
        (compiled.fields, compiled.loop_field)
    };
    let stream = to_ca65(&fields, loop_field, "ts_song").map_err(super::Error::A7800Stream)?;
    let uses_pokey = fields.iter().any(|field| !field.pokey.is_empty());
    let driver = if uses_pokey {
        REPLAY_SOURCE.as_bytes().into()
    } else {
        format!("TS_POKEY = 0\n{REPLAY_SOURCE}").into_bytes().into()
    };
    let region = if pal { "PAL" } else { "NTSC" };
    let instructions = format!(
        "Atari 7800 ({region})\n\n\
         Assemble replay.s and song.s with ca65 and link both into your program.\n\
         Load A with #<ts_song and X with #>ts_song, then JSR ts_init once.\n\
         Call JSR ts_frame once per video frame. Reserve $E0 through $E4.\n\
         The player uses A, X and Y. See replay.s for address settings and timing.\n"
    );
    Ok(vec![
        ("replay.s", driver),
        ("song.s", stream.into_bytes().into()),
        ("README.md", instructions.into_bytes().into()),
        (
            "LICENSE",
            include_bytes!("../../../../firmware/a7800-sound/LICENSE")
                .as_slice()
                .into(),
        ),
    ])
}

/// A jump record: `$FE`, target low and high.
pub const JUMP: u8 = 0xFE;
/// The stop record.
pub const STOP: u8 = 0xFF;
/// Idle runs set bit 7 and count up to this many frames.
pub const RUN_MAX: usize = 0x7D;
/// POKEY writes one frame can hold: each audio register once.
pub const POKEY_SLOTS: usize = 9;
/// TIA writes one frame can hold: each audio register once.
pub const TIA_SLOTS: usize = 6;

/// The register writes of one video frame, in the order the routine makes
/// them: POKEY first, then the TIA.
#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct Frame {
    pub pokey: Vec<PokeyWrite>,
    pub tia: Vec<TiaWrite>,
}

impl Frame {
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.pokey.is_empty() && self.tia.is_empty()
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Error {
    /// A frame writes more registers of one chip than the chip has, or one
    /// register twice.
    Writes { frame: usize },
    /// The loop frame is not a frame of the song.
    Loop { frame: usize },
    /// The stream runs past `$FFFF` from its address.
    Capacity { frame: usize },
}

impl fmt::Display for Error {
    fn fmt(&self, out: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Writes { frame } => write!(
                out,
                "frame {frame} writes a register twice or more registers than the chip has"
            ),
            Self::Loop { frame } => write!(out, "loop frame {frame} is past the end of the song"),
            Self::Capacity { frame } => write!(
                out,
                "frame {frame} runs past the end of the address space from the stream address"
            ),
        }
    }
}

impl std::error::Error for Error {}

/// CPU cycles of one `ts_frame` call that plays a record with `pokey` POKEY
/// and `tia` TIA writes, with the caller's `JSR` and the `RTS`.
#[must_use]
pub const fn frame_cycles(pokey: usize, tia: usize) -> u64 {
    // Each section costs three cycles to skip, or four to enter plus its writes.
    let pokey = if pokey == 0 { 3 } else { 4 + 29 * pokey as u64 };
    let tia = if tia == 0 { 3 } else { 4 + 28 * tia as u64 };
    59 + pokey + tia
}

/// CPU cycles of one `ts_frame` call inside an idle run.
pub const IDLE_CYCLES: u64 = 22;
/// CPU cycles of the `ts_frame` call that starts an idle run.
pub const IDLE_START_CYCLES: u64 = 57;
/// CPU cycles of one `ts_frame` call on the stop record.
pub const STOP_CYCLES: u64 = 33;
/// CPU cycles a jump record adds to the call that meets it.
pub const JUMP_CYCLES: u64 = 41;

/// CPU cycles from the first cycle of the caller's `JSR` to the end of POKEY
/// write `index` (from 0) of a frame. One CPU cycle is one POKEY input clock.
#[must_use]
pub const fn pokey_write_cycle(index: usize) -> u64 {
    55 + 29 * index as u64
}

/// CPU cycles from the first cycle of the caller's `JSR` to the end of TIA
/// write `index` (from 0) of a frame with `pokey` POKEY writes.
#[must_use]
pub const fn tia_write_cycle(pokey: usize, index: usize) -> u64 {
    let start = if pokey == 0 {
        68
    } else {
        69 + 29 * pokey as u64
    };
    start + 28 * index as u64
}

fn check(frames: &[Frame]) -> Result<(), Error> {
    for (frame, writes) in frames.iter().enumerate() {
        let mut pokey = [false; POKEY_SLOTS];
        let mut tia = [false; TIA_SLOTS];
        let repeated =
            writes.pokey.iter().any(|write| {
                std::mem::replace(&mut pokey[usize::from(write.register.index())], true)
            }) || writes.tia.iter().any(|write| {
                std::mem::replace(&mut tia[usize::from(write.register.index())], true)
            });
        if repeated {
            return Err(Error::Writes { frame });
        }
    }
    Ok(())
}

/// The records of a song, each with the first frame it plays.
fn records(frames: &[Frame], loop_frame: Option<usize>) -> Vec<(usize, Vec<u8>)> {
    let mut records = Vec::new();
    let mut at = 0;
    while at < frames.len() {
        if frames[at].is_empty() {
            let mut end = at + 1;
            while end < frames.len()
                && end - at < RUN_MAX
                && frames[end].is_empty()
                && loop_frame != Some(end)
            {
                end += 1;
            }
            records.push((
                at,
                vec![0x80 | u8::try_from(end - at).expect("run fits seven bits")],
            ));
            at = end;
        } else {
            let frame = &frames[at];
            let head = (frame.tia.len() << 4) | frame.pokey.len();
            let mut bytes = vec![u8::try_from(head).expect("two nibbles")];
            for write in &frame.pokey {
                bytes.extend([write.register.index(), write.value]);
            }
            for write in &frame.tia {
                bytes.extend([write.register.index(), write.value]);
            }
            records.push((at, bytes));
            at += 1;
        }
    }
    records
}

/// Pack the frames of a song into a stream the routine plays from address
/// `origin`. A looping song jumps back to `loop_frame` after its last frame;
/// any other song ends on the stop record, which leaves the registers as the
/// last frame set them.
///
/// # Errors
/// Returns the first frame that repeats a register, a loop frame outside the
/// song, or the frame at which the stream leaves the address space.
///
/// # Panics
/// Never in practice: the capacity check keeps every record address in 16
/// bits.
pub fn pack(frames: &[Frame], loop_frame: Option<usize>, origin: u16) -> Result<Vec<u8>, Error> {
    check(frames)?;
    if let Some(frame) = loop_frame.filter(|&frame| frame >= frames.len()) {
        return Err(Error::Loop { frame });
    }
    let mut stream = Vec::new();
    let mut target = None;
    for (frame, bytes) in records(frames, loop_frame) {
        if loop_frame == Some(frame) {
            target = Some(stream.len());
        }
        stream.extend(bytes);
        // Three bytes stay free for the jump or one for the stop.
        if usize::from(origin) + stream.len() + 3 > 0x1_0000 {
            return Err(Error::Capacity { frame });
        }
    }
    if let Some(offset) = target {
        let address = u16::try_from(usize::from(origin) + offset).expect("inside the stream");
        let [low, high] = address.to_le_bytes();
        stream.extend([JUMP, low, high]);
    } else {
        stream.push(STOP);
    }
    Ok(stream)
}

/// The stream as ca65 source under `label`, for a program that does not want
/// to fix the stream's address: the loop jump is written as `label` plus an
/// offset, so the linker places it. The bytes are those of [`pack`].
///
/// # Errors
/// Returns what [`pack`] returns for the same song.
pub fn to_ca65(frames: &[Frame], loop_frame: Option<usize>, label: &str) -> Result<String, Error> {
    // Packed at address zero, the jump operand is the offset of its target.
    let stream = pack(frames, loop_frame, 0)?;
    let (body, jump) = if loop_frame.is_some() {
        let (body, jump) = stream.split_at(stream.len() - 3);
        (body, Some(u16::from_le_bytes([jump[1], jump[2]])))
    } else {
        (&stream[..], None)
    };
    let mut lines = vec![
        format!("; TopSound register stream: {} frames", frames.len()),
        format!(".export {label}"),
        format!("{label}:"),
    ];
    for row in body.chunks(16) {
        let bytes: Vec<String> = row.iter().map(|byte| format!("${byte:02X}")).collect();
        lines.push(format!("    .byte {}", bytes.join(", ")));
    }
    if let Some(offset) = jump {
        lines.push(format!("    .byte ${JUMP:02X}"));
        lines.push(format!("    .word {label} + {offset}"));
    }
    lines.push(String::new());
    Ok(lines.join("\n"))
}

/// Decode the frames a stream plays from address `origin`: the reference
/// reader for the routine, which the tests hold the packer to. Reading stops
/// after `count` frames.
///
/// # Panics
/// Panics if the stream is malformed.
#[must_use]
pub fn read_frames(stream: &[u8], origin: u16, count: usize) -> Vec<Frame> {
    let mut frames = Vec::new();
    let mut at = 0;
    let mut idle = 0;
    while frames.len() < count {
        if idle > 0 {
            idle -= 1;
            frames.push(Frame::default());
            continue;
        }
        match stream[at] {
            JUMP => {
                let address = u16::from_le_bytes([stream[at + 1], stream[at + 2]]);
                at = usize::from(address.checked_sub(origin).expect("a jump into the stream"));
            }
            STOP => frames.push(Frame::default()),
            head if head & 0x80 != 0 => {
                idle = usize::from(head & 0x7F) - 1;
                frames.push(Frame::default());
                at += 1;
            }
            head => {
                let pokey = usize::from(head & 0x0F);
                let tia = usize::from(head >> 4);
                let body = &stream[at + 1..at + 1 + 2 * (pokey + tia)];
                let (pokey_pairs, tia_pairs) = body.split_at(2 * pokey);
                frames.push(Frame {
                    pokey: pokey_pairs
                        .chunks_exact(2)
                        .map(|pair| PokeyWrite {
                            register: PokeyRegister::from_index(pair[0]).expect("POKEY register"),
                            value: pair[1],
                        })
                        .collect(),
                    tia: tia_pairs
                        .chunks_exact(2)
                        .map(|pair| TiaWrite {
                            register: TiaRegister::from_index(pair[0]).expect("TIA register"),
                            value: pair[1],
                        })
                        .collect(),
                });
                at += 1 + 2 * (pokey + tia);
            }
        }
    }
    frames
}

/// The frames of a compiled TIA subsong of the tracker (the Atari 2600
/// target), one per field and with no POKEY writes, for a 7800 program that
/// plays the console's TIA. Pack them with the subsong's `loop_field`. The
/// stream holds register values, so the pitch is the song's; the tempo is
/// the rate at which the program calls `ts_frame`, not the field rate of the
/// song's profile.
#[must_use]
pub fn tia_frames(compiled: &CompiledTia) -> Vec<Frame> {
    compiled
        .fields
        .iter()
        .map(|writes| Frame {
            pokey: Vec::new(),
            tia: writes.clone(),
        })
        .collect()
}

/// The POKEY strobes of `frames` played once from the top, for
/// [`top_sound_rig::pokey::PokeyRig`]. The program calls `ts_frame` every
/// `frame_clocks` input clocks and the first call starts at `first_call`.
/// A tick is one input clock, and a write is dated at the clock boundary
/// after its last cycle ([`pokey_write_cycle`]).
///
/// # Panics
/// Never in practice: each strobe has its own sequence number.
#[must_use]
pub fn pokey_events(frames: &[Frame], frame_clocks: u64, first_call: u64) -> EventLog<PokeyWrite> {
    let mut events = Vec::new();
    for (frame, writes) in frames.iter().enumerate() {
        for (index, &write) in writes.pokey.iter().enumerate() {
            events.push(TimedWrite {
                tick: first_call + frame as u64 * frame_clocks + pokey_write_cycle(index),
                seq: events.len() as u64,
                write,
            });
        }
    }
    EventLog::new(events).expect("unique sequence per strobe")
}
