// SPDX-License-Identifier: MPL-2.0
//! Mega Drive VGM 1.71 and VGZ export of the scheduled writes. See the
//! [export contract](../../../docs/specs/music/vgm-export.md).

use std::{fmt, fmt::Write as _, io, io::Write as _};

use flate2::{Compression, write::GzEncoder};
use top_sound_rig::{EventLog, MdWrite, OPN2_SLOT_TICKS, Opn2Part, TimedWrite, ticks_per_second};

use top_sound_rig::expansion::{PcmWrite, PwmPort};
use top_sound_rig::neogeo::NeoGeoWrite;
use top_sound_rig::ngcd::NgcdWrite;
pub use top_sound_rig::ngcd::OpnbBank;

use crate::{
    Expansion, RenderProfile, Song,
    compiler::{self, gb::GbWrite},
};

const HEADER_SIZE: usize = 0x40;
const VERSION: u32 = 0x171;
const PSG_FEEDBACK: u16 = 0x0009;
const PSG_SHIFT_WIDTH: u8 = 16;
const PSG_FLAGS: u8 = 0x06;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Operation {
    Pcm(PcmWrite),
    Pwm { port: PwmPort, value: u16 },
    Ym2413 { reg: u8, value: u8 },
    GgStereo(u8),
    Ym2612 { part: Opn2Part, reg: u8, value: u8 },
    Ym2610 { bank: OpnbBank, reg: u8, value: u8 },
    GbDmg { reg: u8, value: u8 },
    Psg(u8),
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct TimedOperation {
    pub sample: u32,
    pub operation: Operation,
}

/// Index of the first loop operation, or the operation count for a silent loop.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct LoopPoint {
    pub operation_index: usize,
    pub sample: u32,
}

#[derive(Debug, Eq, PartialEq)]
pub struct Projection {
    pub operations: Vec<TimedOperation>,
    pub total_samples: u32,
    pub loop_point: Option<LoopPoint>,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Format {
    Vgm,
    Vgz,
}

#[derive(Debug)]
pub enum Error {
    Compile(compiler::Error),
    Length,
    Loop,
    Unsupported {
        tick: u64,
        seq: u64,
        reason: &'static str,
    },
    Metadata(&'static str),
    Compression(io::Error),
    /// The target has no VGM chip.
    NoChip,
    /// Neo Geo Pocket direct DACs and `$B8` source switch have no VGM export.
    NgpUnsupported,
    /// Atari Lynx Mikey LFSR audio has no VGM chip command.
    LynxUnsupported,
}

impl fmt::Display for Error {
    fn fmt(&self, out: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Compile(error) => error.fmt(out),
            Self::Length => out.write_str("VGM length exceeds the supported range"),
            Self::Loop => {
                out.write_str("VGM loop must start before the end and span at least one sample")
            }
            Self::Unsupported { tick, seq, reason } => {
                write!(
                    out,
                    "unsupported VGM trace at tick {tick}, sequence {seq}: {reason}"
                )
            }
            Self::Metadata(key) => write!(out, "ext.metadata.{key} must be a string without NUL"),
            Self::Compression(error) => write!(out, "VGZ compression: {error}"),
            Self::NoChip => out.write_str(
                "the TIA has no VGM chip. Render audio or export the player instead",
            ),
            Self::NgpUnsupported => out.write_str(
                "Neo Geo Pocket export has no VGM support (direct DACs and the $B8 source switch have no VGM commands). Render audio or export the shared-RAM image instead",
            ),
            Self::LynxUnsupported => out.write_str(
                "Atari Lynx Mikey has no VGM chip command. Render audio or export a .lnx cartridge instead",
            ),
        }
    }
}

impl std::error::Error for Error {}

fn unsupported<W>(event: &TimedWrite<W>, reason: &'static str) -> Error {
    Error::Unsupported {
        tick: event.tick,
        seq: event.seq,
        reason,
    }
}

fn sample(tick: u64, tick_hz: u64) -> Result<u32, Error> {
    let hz = u128::from(tick_hz);
    u32::try_from((2 * u128::from(tick) * 44_100 + hz) / (2 * hz)).map_err(|_| Error::Length)
}

// Two slots allow the strobe to rearm. A rotating write needs its capture
// slot plus up to twelve commit slots before a new YM strobe can supersede it.
fn check_ym_spacing(event: &TimedWrite, gap: u64, rotating: bool) -> Result<(), Error> {
    let slots = if rotating { 13 } else { 2 };
    if gap < slots * u64::from(OPN2_SLOT_TICKS) {
        return Err(unsupported(
            event,
            "YM strobes can interfere with the previous write",
        ));
    }
    Ok(())
}

fn ym_operation(
    event: &TimedWrite,
    selected: Option<(Opn2Part, u8)>,
    data_part: Opn2Part,
    value: u8,
) -> Result<Operation, Error> {
    let Some((part, reg)) = selected else {
        return Err(unsupported(event, "YM data without an address selection"));
    };
    let global = part == Opn2Part::A
        && data_part == Opn2Part::A
        && matches!(reg, 0x22 | 0x24..=0x28 | 0x2a | 0x2b);
    let rotating = (0x30..=0xb7).contains(&reg) && reg & 3 != 3;
    if !global && !rotating {
        return Err(unsupported(
            event,
            "unmapped or unsupported YM register write",
        ));
    }
    Ok(Operation::Ym2612 { part, reg, value })
}

/// Resolve MD strobes to ordered VGM operations over the half-open song
/// interval. Loop membership follows the raw tick, even at a sample tie.
///
/// # Errors
/// Returns diagnostics for unsupported traces, invalid loops or sample overflow.
pub fn project(
    log: &EventLog,
    profile: RenderProfile,
    end_tick: u64,
    loop_tick: Option<u64>,
) -> Result<Projection, Error> {
    let hz = ticks_per_second(profile == RenderProfile::Pal);
    let total_samples = sample(end_tick, hz)?;
    let loop_sample = if let Some(tick) = loop_tick {
        let start = sample(tick, hz)?;
        if tick >= end_tick || start == total_samples {
            return Err(Error::Loop);
        }
        Some(start)
    } else {
        None
    };
    let mut operations = Vec::new();
    let mut loop_index = 0;
    let mut selected = None;
    let mut last_ym = None;
    let mut first_loop_ym = None;
    let mut loop_input = None;
    for event in log.as_slice() {
        if event.tick >= end_tick {
            return Err(unsupported(event, "strobe at or after the song end"));
        }
        let in_loop = loop_tick.is_some_and(|start| event.tick >= start);
        let mut rotating = false;
        let operation = match event.write {
            MdWrite::Opn2Address { part, reg } => {
                selected = Some((part, reg));
                None
            }
            MdWrite::Opn2Data { part, value } => {
                if in_loop && first_loop_ym.is_none() {
                    loop_input = selected;
                }
                let op = ym_operation(event, selected, part, value)?;
                rotating = matches!(op, Operation::Ym2612 { reg: 0x30.., .. });
                Some(op)
            }
            MdWrite::PsgWrite { value } => Some(Operation::Psg(value)),
            MdWrite::Pcm(write) => Some(Operation::Pcm(write)),
            MdWrite::Pwm { port, value } => {
                if value > 0x0fff {
                    return Err(unsupported(event, "PWM word exceeds twelve bits"));
                }
                Some(Operation::Pwm { port, value })
            }
        };
        if matches!(
            event.write,
            MdWrite::Opn2Address { .. } | MdWrite::Opn2Data { .. }
        ) {
            if let Some((previous, rotating)) = last_ym {
                check_ym_spacing(event, event.tick - previous, rotating)?;
            }
            last_ym = Some((event.tick, rotating));
            if in_loop {
                first_loop_ym.get_or_insert(event);
            }
        }
        if let Some(operation) = operation {
            operations.push(TimedOperation {
                sample: sample(event.tick, hz)?,
                operation,
            });
            if !in_loop {
                loop_index = operations.len();
            }
        }
    }
    if let (Some(start), Some(first), Some((last, rotating))) = (loop_tick, first_loop_ym, last_ym)
    {
        check_ym_spacing(first, end_tick - last + (first.tick - start), rotating)?;
        if loop_input.is_some() && loop_input != selected {
            return Err(unsupported(
                first,
                "loop begins with data whose YM selection changes on replay",
            ));
        }
    }
    Ok(Projection {
        operations,
        total_samples,
        loop_point: loop_sample.map(|sample| LoopPoint {
            operation_index: loop_index,
            sample,
        }),
    })
}

/// Project an 8-bit board log onto VGM’s 44.1 kHz wait grid.
///
/// # Errors
/// Returns diagnostics for nonrepresentable strobes or loop boundaries.
pub fn project_sms(
    log: &EventLog<top_sound_rig::sms::SmsWrite>,
    profile: RenderProfile,
    end_tick: u64,
    loop_tick: Option<u64>,
) -> Result<Projection, Error> {
    use top_sound_rig::sms::{Board, SmsWrite};
    let board = profile
        .sms_board()
        .ok_or(Error::Compile(compiler::Error::Target))?;
    let hz = profile.tick_hz();
    let total_samples = sample(end_tick, hz)?;
    let loop_sample = if let Some(tick) = loop_tick {
        let start = sample(tick, hz)?;
        if tick >= end_tick || start == total_samples {
            return Err(Error::Loop);
        }
        Some(start)
    } else {
        None
    };
    let mut operations = Vec::new();
    if board == Board::GameGear {
        operations.push(TimedOperation {
            sample: 0,
            operation: Operation::GgStereo(0xff),
        });
    }
    let mut loop_index = operations.len();
    let mut selected = None;
    let mut last_ym = None;
    let mut first_loop_ym = None;
    let mut fm_enabled = false;
    for event in log.as_slice() {
        if event.tick >= end_tick {
            return Err(unsupported(event, "strobe at or after the song end"));
        }
        let in_loop = loop_tick.is_some_and(|start| event.tick >= start);
        let operation = match event.write {
            SmsWrite::PsgWrite { value } => Some(Operation::Psg(value)),
            SmsWrite::GgStereo { value } if board == Board::GameGear => {
                Some(Operation::GgStereo(value))
            }
            SmsWrite::FmControl { value: 3 } if board.has_fm() => {
                fm_enabled = true;
                None
            }
            SmsWrite::Ym2413Address { .. } | SmsWrite::Ym2413Data { .. } if fm_enabled => {
                let address = matches!(event.write, SmsWrite::Ym2413Address { .. });
                if let Some((tick, gap)) = last_ym
                    && event.tick - tick < gap
                {
                    return Err(unsupported(event, "YM2413 strobe violates its bus wait"));
                }
                last_ym = Some((event.tick, (if address { 12 } else { 84 }) * 45));
                if in_loop {
                    first_loop_ym.get_or_insert((event, if address { None } else { selected }));
                }
                match event.write {
                    SmsWrite::Ym2413Address { reg } => {
                        selected = Some(reg);
                        None
                    }
                    SmsWrite::Ym2413Data { value } => {
                        let reg = selected.filter(|reg| matches!(reg, 0..=7 | 0x0e | 0x10..=0x18 | 0x20..=0x28 | 0x30..=0x38))
                            .ok_or_else(|| unsupported(event, "YM2413 data without a supported address"))?;
                        Some(Operation::Ym2413 { reg, value })
                    }
                    _ => unreachable!(),
                }
            }
            _ => {
                return Err(unsupported(
                    event,
                    "unsupported 8-bit audio port or FM routing",
                ));
            }
        };
        if let Some(operation) = operation {
            operations.push(TimedOperation {
                sample: sample(event.tick, hz)?,
                operation,
            });
            if !in_loop {
                loop_index = operations.len();
            }
        }
    }
    if let (Some(start), Some((first, input)), Some((last, gap))) =
        (loop_tick, first_loop_ym, last_ym)
        && (end_tick - last + (first.tick - start) < gap || input.is_some() && input != selected)
    {
        return Err(unsupported(
            first,
            "loop changes YM2413 selection or violates its bus wait",
        ));
    }
    Ok(Projection {
        operations,
        total_samples,
        loop_point: loop_sample.map(|sample| LoopPoint {
            operation_index: loop_index,
            sample,
        }),
    })
}

/// Project a Neo Geo CD log onto VGM operations. Loop membership follows
/// the raw tick, even at a sample tie. ADPCM-B registers (bank A
/// `$10..=$1B`), PCM RAM byte writes and sound resets are rejected
/// because the VGM 1.71 YM2610 subset cannot express them.
///
/// # Errors
/// Returns diagnostics for unsupported traces, invalid loops or sample overflow.
pub fn project_ngcd(
    log: &EventLog<NgcdWrite>,
    profile: RenderProfile,
    end_tick: u64,
    loop_tick: Option<u64>,
) -> Result<Projection, Error> {
    if profile != RenderProfile::NgcdV1 {
        return Err(Error::Compile(compiler::Error::Target));
    }
    let hz = profile.tick_hz();
    let total_samples = sample(end_tick, hz)?;
    let loop_sample = if let Some(tick) = loop_tick {
        let start = sample(tick, hz)?;
        if tick >= end_tick || start == total_samples {
            return Err(Error::Loop);
        }
        Some(start)
    } else {
        None
    };
    let mut operations = Vec::new();
    let mut loop_index = 0usize;
    let mut selected: Option<(OpnbBank, u8)> = None;
    let mut first_loop: Option<&TimedWrite<NgcdWrite>> = None;
    let mut first_loop_input: Option<(OpnbBank, u8)> = None;
    for event in log.as_slice() {
        if event.tick >= end_tick {
            return Err(unsupported(event, "strobe at or after the song end"));
        }
        let in_loop = loop_tick.is_some_and(|start| event.tick >= start);
        let operation = match event.write {
            NgcdWrite::OpnbAddress { bank, reg } => {
                if bank == OpnbBank::A && (0x10..=0x1b).contains(&reg) {
                    return Err(unsupported(
                        event,
                        "ADPCM-B register has no VGM YM2610 write",
                    ));
                }
                if in_loop && first_loop.is_none() {
                    first_loop = Some(event);
                }
                selected = Some((bank, reg));
                None
            }
            NgcdWrite::OpnbData { bank, value } => {
                let Some((sel_bank, reg)) = selected else {
                    return Err(unsupported(
                        event,
                        "YM2610 data without an address selection",
                    ));
                };
                if sel_bank != bank {
                    return Err(unsupported(
                        event,
                        "YM2610 data bank does not match its address",
                    ));
                }
                if in_loop && first_loop.is_none() {
                    first_loop = Some(event);
                    first_loop_input = selected;
                }
                Some(Operation::Ym2610 { bank, reg, value })
            }
            NgcdWrite::PcmByte { .. } | NgcdWrite::SoundReset => {
                return Err(unsupported(event, "write has no VGM YM2610 representation"));
            }
        };
        if let Some(operation) = operation {
            operations.push(TimedOperation {
                sample: sample(event.tick, hz)?,
                operation,
            });
            if !in_loop {
                loop_index = operations.len();
            }
        }
    }
    // Loops beginning with `OpnbAddress` re-select the register on every pass
    // (leaving `first_loop_input == None`), whereas hand-built loops starting
    // directly with `OpnbData` must preserve `selected == Some(input)`.
    if let (Some(first), Some(input)) = (first_loop, first_loop_input)
        && selected != Some(input)
    {
        return Err(unsupported(
            first,
            "loop begins with data whose YM2610 selection changes on replay",
        ));
    }
    Ok(Projection {
        operations,
        total_samples,
        loop_point: loop_sample.map(|sample| LoopPoint {
            operation_index: loop_index,
            sample,
        }),
    })
}

/// Project a Neo Geo cartridge log (YM2610 with ADPCM-B) onto VGM operations.
///
/// # Errors
/// Returns diagnostics for unsupported traces, invalid loops or sample overflow.
pub fn project_neogeo(
    log: &EventLog<NeoGeoWrite>,
    profile: RenderProfile,
    end_tick: u64,
    loop_tick: Option<u64>,
) -> Result<Projection, Error> {
    if !profile.is_neogeo() {
        return Err(Error::Compile(compiler::Error::Target));
    }
    let hz = profile.tick_hz();
    let total_samples = sample(end_tick, hz)?;
    let loop_sample = if let Some(tick) = loop_tick {
        let start = sample(tick, hz)?;
        if tick >= end_tick || start == total_samples {
            return Err(Error::Loop);
        }
        Some(start)
    } else {
        None
    };
    let mut operations = Vec::new();
    let mut loop_index = 0usize;
    let mut selected: Option<(OpnbBank, u8)> = None;
    let mut first_loop: Option<&TimedWrite<NeoGeoWrite>> = None;
    let mut first_loop_input: Option<(OpnbBank, u8)> = None;
    for event in log.as_slice() {
        if event.tick >= end_tick {
            return Err(unsupported(event, "strobe at or after the song end"));
        }
        let in_loop = loop_tick.is_some_and(|start| event.tick >= start);
        let operation = match event.write {
            NeoGeoWrite::OpnbAddress { bank, reg } => {
                if in_loop && first_loop.is_none() {
                    first_loop = Some(event);
                }
                selected = Some((bank, reg));
                None
            }
            NeoGeoWrite::OpnbData { bank, value } => {
                let Some((sel_bank, reg)) = selected else {
                    return Err(unsupported(
                        event,
                        "YM2610 data without an address selection",
                    ));
                };
                if sel_bank != bank {
                    return Err(unsupported(
                        event,
                        "YM2610 data bank does not match its address",
                    ));
                }
                if in_loop && first_loop.is_none() {
                    first_loop = Some(event);
                    first_loop_input = selected;
                }
                Some(Operation::Ym2610 { bank, reg, value })
            }
            NeoGeoWrite::SoundReset => {
                return Err(unsupported(event, "write has no VGM YM2610 representation"));
            }
        };
        if let Some(operation) = operation {
            operations.push(TimedOperation {
                sample: sample(event.tick, hz)?,
                operation,
            });
            if !in_loop {
                loop_index = operations.len();
            }
        }
    }
    if let (Some(first), Some(input)) = (first_loop, first_loop_input)
        && selected != Some(input)
    {
        return Err(unsupported(
            first,
            "loop begins with data whose YM2610 selection changes on replay",
        ));
    }
    Ok(Projection {
        operations,
        total_samples,
        loop_point: loop_sample.map(|sample| LoopPoint {
            operation_index: loop_index,
            sample,
        }),
    })
}

/// Project a Game Boy APU log onto VGM 1.71 DMG (`0xB3`) operations.
///
/// # Errors
/// Returns diagnostics for invalid profiles, out-of-range registers, invalid
/// loops or sample overflow.
pub fn project_gb(
    log: &EventLog<GbWrite>,
    profile: RenderProfile,
    end_tick: u64,
    loop_tick: Option<u64>,
) -> Result<Projection, Error> {
    if !profile.is_gb() {
        return Err(Error::Compile(compiler::Error::Target));
    }
    let hz = profile.tick_hz();
    let total_samples = sample(end_tick, hz)?;
    let loop_sample = if let Some(tick) = loop_tick {
        let start = sample(tick, hz)?;
        if tick >= end_tick || start == total_samples {
            return Err(Error::Loop);
        }
        Some(start)
    } else {
        None
    };
    let mut operations = Vec::new();
    let mut loop_index = 0usize;
    for event in log.as_slice() {
        if event.tick >= end_tick {
            return Err(unsupported(event, "strobe at or after the song end"));
        }
        if !(0x10..=0x3F).contains(&event.write.reg) {
            return Err(unsupported(
                event,
                "Game Boy register outside $FF10..=$FF3F",
            ));
        }
        let in_loop = loop_tick.is_some_and(|start| event.tick >= start);
        operations.push(TimedOperation {
            sample: sample(event.tick, hz)?,
            operation: Operation::GbDmg {
                reg: event.write.reg,
                value: event.write.value,
            },
        });
        if !in_loop {
            loop_index = operations.len();
        }
    }
    Ok(Projection {
        operations,
        total_samples,
        loop_point: loop_sample.map(|sample| LoopPoint {
            operation_index: loop_index,
            sample,
        }),
    })
}

/// Compile a zero-based subsong and return VGM bytes or their gzip representation.
///
/// # Errors
/// Returns compiler, projection, metadata or compression diagnostics.
#[allow(clippy::similar_names)] // ADPCM-A and ADPCM-B are the YM2610 channel names.
pub fn export(song: &Song, subsong: usize, format: Format) -> Result<Vec<u8>, Error> {
    if matches!(song.target, crate::System::A2600 | crate::System::A7800) {
        return Err(Error::NoChip);
    }
    if song.target == crate::System::Ngp {
        return Err(Error::NgpUnsupported);
    }
    if song.target == crate::System::Lynx {
        return Err(Error::LynxUnsupported);
    }
    let profile = song.render_profile;
    let opts = compiler::Options::default();
    let (projection, adpcm_a_rom, adpcm_b_rom) = if song.target == crate::System::Md {
        let compiled = compiler::compile(song, subsong, opts).map_err(Error::Compile)?;
        let loop_tick = compiled
            .driver
            .loop_tick()
            .map(|field| field as u64 * profile.field_ticks());
        (
            project(
                &compiled.events,
                profile,
                compiled.driver.end_time(),
                loop_tick,
            )?,
            None,
            None,
        )
    } else if song.target == crate::System::Ngcd {
        let compiled = compiler::ngcd::compile(song, subsong, opts).map_err(Error::Compile)?;
        let projection = project_ngcd(
            &compiled.events,
            profile,
            compiled.end_time(),
            compiled.loop_time(),
        )?;
        (projection, Some(compiled.pcm), None)
    } else if song.target == crate::System::NeoGeo {
        let compiled = compiler::neogeo::compile(song, subsong, opts).map_err(Error::Compile)?;
        let projection = project_neogeo(
            &compiled.events,
            profile,
            compiled.end_time(),
            compiled.loop_time(),
        )?;
        (projection, Some(compiled.va), Some(compiled.vb))
    } else if song.target == crate::System::Gb {
        let compiled = compiler::gb::compile(song, subsong, opts).map_err(Error::Compile)?;
        let projection = project_gb(
            &compiled.events,
            profile,
            compiled.end_time(),
            compiled.loop_time(),
        )?;
        (projection, None, None)
    } else {
        let compiled = compiler::sms::compile(song, subsong, opts).map_err(Error::Compile)?;
        (
            project_sms(
                &compiled.events,
                profile,
                compiled.end_time(),
                compiled.loop_time(),
            )?,
            None,
            None,
        )
    };
    let vgm = encode(
        &projection,
        song,
        adpcm_a_rom.as_deref(),
        adpcm_b_rom.as_deref(),
    )?;
    finish_format(vgm, format)
}

fn finish_format(vgm: Vec<u8>, format: Format) -> Result<Vec<u8>, Error> {
    match format {
        Format::Vgm => Ok(vgm),
        Format::Vgz => {
            let mut gzip = GzEncoder::new(Vec::new(), Compression::default());
            gzip.write_all(&vgm).map_err(Error::Compression)?;
            gzip.finish().map_err(Error::Compression)
        }
    }
}

/// One resolved YM2610 register write captured from a live Neo Geo session or
/// sound-command player, timestamped relative to the capture start (T-NEO-DBG5).
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Ym2610CaptureWrite {
    pub tick: u64,
    pub bank: OpnbBank,
    pub reg: u8,
    pub value: u8,
}

/// Live YM2610 capture payload encoded into VGM 1.71 / VGZ using the shared
/// VGM writer (T-NEO-DBG5).
#[derive(Clone, Copy, Debug)]
pub struct Ym2610Capture<'a> {
    pub tick_hz: u64,
    pub chip_hz: u32,
    pub duration_ticks: u64,
    pub writes: &'a [Ym2610CaptureWrite],
    /// ADPCM-A ROM / PCM RAM image (`67 66 82`), omitted when empty.
    pub adpcm_a: &'a [u8],
    /// ADPCM-B (Delta-T) ROM image (`67 66 83`), omitted when empty (always empty on NGCD).
    pub adpcm_b: &'a [u8],
    pub system: &'a str,
    pub system_ja: &'a str,
    pub title: &'a str,
    pub notes: &'a str,
}

impl Ym2610Capture<'_> {
    /// Length on the 44.1 kHz VGM sample grid, as stored in the header.
    ///
    /// # Errors
    /// Returns [`Error::Length`] for a zero tick rate or a sample overflow.
    pub fn total_samples(&self) -> Result<u32, Error> {
        if self.tick_hz == 0 {
            return Err(Error::Length);
        }
        sample(self.duration_ticks, self.tick_hz)
    }
}

/// Encode a captured YM2610 write log and its ADPCM-A / ADPCM-B ROM blocks into
/// VGM 1.71 or VGZ bytes, reusing the shared header, wait, data-block and GD3
/// writer.
///
/// # Errors
/// Returns diagnostics for zero tick rates, out-of-order timestamps, sample or
/// block length overflows, NUL bytes in GD3 strings, or gzip compression errors.
pub fn encode_ym2610_capture(
    capture: &Ym2610Capture<'_>,
    format: Format,
) -> Result<Vec<u8>, Error> {
    let total_samples = capture.total_samples()?;
    let size = 0x50;
    let mut bytes = vec![0; size];
    if !capture.adpcm_a.is_empty() {
        push_rom_block(&mut bytes, 0x82, capture.adpcm_a)?;
    }
    if !capture.adpcm_b.is_empty() {
        push_rom_block(&mut bytes, 0x83, capture.adpcm_b)?;
    }
    let mut position = 0u32;
    let mut last_tick = 0u64;
    for (seq, write) in capture.writes.iter().enumerate() {
        if write.tick < last_tick || write.tick > capture.duration_ticks {
            return Err(Error::Unsupported {
                tick: write.tick,
                seq: u64::try_from(seq).unwrap_or(u64::MAX),
                reason: "YM2610 capture write timestamp is out of order or past end",
            });
        }
        last_tick = write.tick;
        let at = sample(write.tick, capture.tick_hz)?;
        wait(&mut bytes, at.saturating_sub(position));
        position = at;
        let opcode = match write.bank {
            OpnbBank::A => 0x58,
            OpnbBank::B => 0x59,
        };
        bytes.extend([opcode, write.reg, write.value]);
    }
    wait(&mut bytes, total_samples.saturating_sub(position));
    bytes.push(0x66);
    offset(&mut bytes, 0x14)?;
    for (key, value) in [
        ("title", capture.title),
        ("system", capture.system),
        ("system_ja", capture.system_ja),
        ("notes", capture.notes),
    ] {
        if value.contains('\0') {
            return Err(Error::Metadata(key));
        }
    }
    write_gd3_fields(
        &mut bytes,
        [
            capture.title,
            "",
            "",
            "",
            capture.system,
            capture.system_ja,
            "",
            "",
            "",
            "TopEmu",
            capture.notes,
        ],
    )?;
    offset(&mut bytes, 0x04)?;
    bytes[..4].copy_from_slice(b"Vgm ");
    put(&mut bytes, 0x08, VERSION);
    put(&mut bytes, 0x18, total_samples);
    // Non-B YM2610 clock at $4C (bit 31 clear); PSG and YM2612 fields stay zero.
    put(&mut bytes, 0x4c, capture.chip_hz & 0x7fff_ffff);
    put(
        &mut bytes,
        0x34,
        u32::try_from(size - 0x34).map_err(|_| Error::Length)?,
    );
    finish_format(bytes, format)
}

fn push_rom_block(bytes: &mut Vec<u8>, kind: u8, pcm: &[u8]) -> Result<(), Error> {
    let len = u32::try_from(pcm.len()).map_err(|_| Error::Length)?;
    let payload = len.checked_add(8).ok_or(Error::Length)?;
    bytes.extend([0x67, 0x66, kind]);
    bytes.extend(payload.to_le_bytes());
    bytes.extend(len.to_le_bytes());
    bytes.extend(0u32.to_le_bytes());
    bytes.extend_from_slice(pcm);
    Ok(())
}

#[allow(clippy::similar_names, clippy::too_many_lines)] // One pass over every chip command.
fn encode(
    projection: &Projection,
    song: &Song,
    adpcm_a_rom: Option<&[u8]>,
    adpcm_b_rom: Option<&[u8]>,
) -> Result<Vec<u8>, Error> {
    let is_ym2610 = matches!(song.target, crate::System::Ngcd | crate::System::NeoGeo);
    let is_gb = song.target == crate::System::Gb;
    let size = if is_gb {
        0x84
    } else if is_ym2610 {
        0x50
    } else {
        match song.expansion {
            Expansion::None => HEADER_SIZE,
            Expansion::MegaCd => 0x70,
            Expansion::X32 => 0x74,
        }
    };
    let mut bytes = vec![0; size];
    if is_ym2610 && let Some(pcm) = adpcm_a_rom.filter(|pcm| !pcm.is_empty()) {
        push_rom_block(&mut bytes, 0x82, pcm)?;
    }
    if song.target == crate::System::NeoGeo
        && let Some(pcm) = adpcm_b_rom.filter(|pcm| !pcm.is_empty())
    {
        push_rom_block(&mut bytes, 0x83, pcm)?;
    }
    let mut position = 0;
    let mut index = 0;
    loop {
        if let Some(point) = projection
            .loop_point
            .filter(|point| point.operation_index == index)
        {
            wait(&mut bytes, point.sample - position);
            position = point.sample;
            offset(&mut bytes, 0x1c)?;
            put(&mut bytes, 0x20, projection.total_samples - point.sample);
        }
        let Some(command) = projection.operations.get(index) else {
            break;
        };
        wait(&mut bytes, command.sample - position);
        position = command.sample;
        index += 1;
        match command.operation {
            Operation::Pcm(PcmWrite::Register { reg, value }) => bytes.extend([0xb1, reg, value]),
            Operation::Pcm(PcmWrite::Wave { address, value }) => {
                index = encode_pcm_wave(&mut bytes, projection, index, position, address, value)?;
            }
            Operation::Pwm { port, value } => {
                let [low, high] = value.to_le_bytes();
                bytes.extend([0xb2, (port as u8) << 4 | high, low]);
            }
            Operation::Ym2612 { part, reg, value } => {
                bytes.extend([if part == Opn2Part::A { 0x52 } else { 0x53 }, reg, value]);
            }
            Operation::Ym2610 { bank, reg, value } => {
                bytes.extend([if bank == OpnbBank::A { 0x58 } else { 0x59 }, reg, value]);
            }
            Operation::GbDmg { reg, value } => bytes.extend([0xb3, reg - 0x10, value]),
            Operation::Psg(value) => bytes.extend([0x50, value]),
            Operation::GgStereo(value) => bytes.extend([0x4f, value]),
            Operation::Ym2413 { reg, value } => bytes.extend([0x51, reg, value]),
        }
    }
    wait(&mut bytes, projection.total_samples - position);
    bytes.push(0x66);
    offset(&mut bytes, 0x14)?;
    gd3(&mut bytes, song)?;
    offset(&mut bytes, 0x04)?;
    bytes[..4].copy_from_slice(b"Vgm ");
    put(&mut bytes, 0x08, VERSION);
    let profile = song.render_profile;
    put(&mut bytes, 0x18, projection.total_samples);
    if is_gb {
        // VGM 1.71 Game Boy DMG clock at $80 (4,194,304 Hz).
        put(&mut bytes, 0x80, 4_194_304);
    } else if song.target == crate::System::Ngcd {
        // Non-B YM2610 clock at $4C (bit 31 clear); the PSG and YM2612
        // clock fields stay zero.
        put(&mut bytes, 0x4c, 8_056_000);
    } else if song.target == crate::System::NeoGeo {
        let clock = profile
            .neogeo_board()
            .map_or(8_000_000, top_sound_rig::neogeo::Board::ym_hz);
        put(&mut bytes, 0x4c, clock);
    } else {
        let clock = u32::try_from(profile.chip_hz()).map_err(|_| Error::Length)?;
        put(&mut bytes, 0x0c, clock);
        let (feedback, width, flags) = match song.target {
            crate::System::Gg => (PSG_FEEDBACK, PSG_SHIFT_WIDTH, 0x02),
            // Discrete TI part: 15-stage LFSR with 0/1 white taps, as in top-psg.
            crate::System::Sg1000 => (0x0003, 15, 0x05),
            _ => (PSG_FEEDBACK, PSG_SHIFT_WIDTH, PSG_FLAGS),
        };
        bytes[0x28..0x2a].copy_from_slice(&feedback.to_le_bytes());
        bytes[0x2a] = width;
        bytes[0x2b] = flags;
        if song.target == crate::System::Md {
            let mclk = u32::try_from(profile.mclk_hz()).map_err(|_| Error::Length)?;
            put(&mut bytes, 0x2c, (mclk + 3) / 7);
        }
        if song.target.has_opll() {
            put(&mut bytes, 0x10, clock);
        }
    }
    match song.expansion {
        Expansion::None => (),
        Expansion::MegaCd => put(&mut bytes, 0x6c, 12_500_000),
        Expansion::X32 => put(
            &mut bytes,
            0x70,
            u32::try_from((profile.tick_hz() + 3) / 7).map_err(|_| Error::Length)?,
        ),
    }
    put(
        &mut bytes,
        0x34,
        u32::try_from(size - 0x34).map_err(|_| Error::Length)?,
    );
    Ok(bytes)
}

fn encode_pcm_wave(
    bytes: &mut Vec<u8>,
    projection: &Projection,
    mut index: usize,
    position: u32,
    address: u16,
    value: u8,
) -> Result<usize, Error> {
    let loop_index = projection
        .loop_point
        .map_or(projection.operations.len(), |point| point.operation_index);
    let mut values = vec![value];
    while index != loop_index {
        let Some(TimedOperation {
            sample,
            operation:
                Operation::Pcm(PcmWrite::Wave {
                    address: next,
                    value,
                }),
        }) = projection.operations.get(index)
        else {
            break;
        };
        if *sample != position || usize::from(*next) != usize::from(address) + values.len() {
            break;
        }
        values.push(*value);
        index += 1;
    }
    if values.len() == 1 {
        bytes.push(0xc2);
        bytes.extend(address.to_le_bytes());
        bytes.push(value);
    } else {
        // C1 is the RF5C164 RAM-write data-block type. The C1
        // command is defined separately for RF5C68.
        bytes.extend([0x67, 0x66, 0xc1]);
        bytes.extend(
            u32::try_from(values.len() + 2)
                .map_err(|_| Error::Length)?
                .to_le_bytes(),
        );
        bytes.extend(address.to_le_bytes());
        bytes.extend(values);
    }
    Ok(index)
}

fn put(bytes: &mut [u8], at: usize, value: u32) {
    bytes[at..at + 4].copy_from_slice(&value.to_le_bytes());
}

fn offset(bytes: &mut [u8], at: usize) -> Result<(), Error> {
    let value = u32::try_from(bytes.len() - at).map_err(|_| Error::Length)?;
    put(bytes, at, value);
    Ok(())
}

fn wait(bytes: &mut Vec<u8>, mut count: u32) {
    while count > u32::from(u16::MAX) {
        bytes.extend([0x61, 0xff, 0xff]);
        count -= u32::from(u16::MAX);
    }
    match u16::try_from(count).expect("wait fits u16") {
        0 => {}
        n @ 1..=16 => bytes.push(0x6f + u8::try_from(n).expect("short wait fits u8")),
        735 => bytes.push(0x62),
        882 => bytes.push(0x63),
        n => {
            bytes.push(0x61);
            bytes.extend(n.to_le_bytes());
        }
    }
}

fn gd3(bytes: &mut Vec<u8>, song: &Song) -> Result<(), Error> {
    let metadata = song.ext.get("metadata").and_then(toml::Value::as_table);
    let field = |key| match metadata.and_then(|table| table.get(key)) {
        None => Ok(""),
        Some(value) => value
            .as_str()
            .filter(|value| !value.contains('\0'))
            .ok_or(Error::Metadata(key)),
    };
    let mut notes = field("notes")?.to_owned();
    if !notes.is_empty() {
        notes.push('\n');
    }
    write!(
        &mut notes,
        "render_profile={}\nengine={}",
        song.render_profile.as_str(),
        song.engine
    )
    .expect("writing to a String succeeds");
    let (system, japanese) = match song.target {
        crate::System::Md => ("Sega Mega Drive / Genesis", "セガ メガドライブ"),
        crate::System::Sms | crate::System::SmsFm | crate::System::SmsFmRhythm => {
            ("Sega Master System", "")
        }
        crate::System::Gg => ("Sega Game Gear", ""),
        crate::System::Sg1000 => ("Sega SG-1000", ""),
        crate::System::Ngcd => ("SNK Neo Geo CD", "ネオジオCD"),
        crate::System::NeoGeo => ("SNK Neo Geo", "ネオジオ"),
        crate::System::A2600 => ("Atari 2600", ""),
        crate::System::A7800 => ("Atari 7800", ""),
        crate::System::Ngp => ("SNK Neo Geo Pocket", ""),
        crate::System::Lynx => ("Atari Lynx", ""),
        crate::System::Gb => ("Nintendo Game Boy", ""),
    };
    let fields = [
        field("title")?,
        field("title_ja")?,
        field("game")?,
        field("game_ja")?,
        system,
        japanese,
        field("author")?,
        field("author_ja")?,
        field("date")?,
        field("creator")?,
        &notes,
    ];
    write_gd3_fields(bytes, fields)
}

fn write_gd3_fields(bytes: &mut Vec<u8>, fields: [&str; 11]) -> Result<(), Error> {
    bytes.extend(b"Gd3 ");
    bytes.extend(0x100_u32.to_le_bytes());
    let length_at = bytes.len();
    bytes.extend([0; 4]);
    for value in fields {
        for unit in value.encode_utf16().chain([0]) {
            bytes.extend(unit.to_le_bytes());
        }
    }
    let payload_len = u32::try_from(bytes.len() - length_at - 4).map_err(|_| Error::Length)?;
    put(bytes, length_at, payload_len);
    Ok(())
}

#[cfg(test)]
mod tests;
