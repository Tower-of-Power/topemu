// SPDX-License-Identifier: MPL-2.0
//! Native `TopSound` Neo Geo CD timing and PCM parity on the NGCD core.
//!
//! A synthetic 512 KiB system ROM (zero stock firmware) carries a tiny
//! 68000 harness that uploads the exported homebrew package through
//! the 0BSD loader and ticks the Z80 player once per `VBlank`. The
//! observer records the player's `$FE00` field markers and every
//! YM2610 strobe; the first marker is the song epoch. Compiled events
//! must land at exact `epoch + tick` positions with zero jitter, and
//! the captured 48 kHz PCM must match an `NgcdRig` replay of the
//! captured strobes at board phase bit for bit.

use std::{collections::BTreeMap, num::NonZeroU64};

use top_core::ngcd::prelude::*;
use top_core::{
    Apply, CycleKind, Event, Flow, Inspect, Observer, Play, ProbeEvent, Rewind, RunOutcome, System,
    TableKind, Time,
    av::{AudioSink, PcmBatch},
    ngcd::{Board, Firmware, Ngcd, Profile, Region},
};
use top_music::{
    DacInstrument, Effect, FmInstrument, Id, Instrument, Note, Operator, PsgInstrument,
    RenderProfile, Row, SCHEMA, Sample, Song, Subsong, System as Target, compiler, rom,
};
use top_sound_rig::{
    EventLog, TimedWrite,
    ngcd::{FIELD_TICKS, NgcdRig, NgcdWrite, OpnbBank},
};

const MAIN: u8 = 0;
const SOUND: u8 = 1;
const FIELD: u64 = FIELD_TICKS;
const ENTRY: u32 = 0x00c0_0100;
const HANDLER: u32 = 0x00c0_0200;
const STUB: u32 = 0x00c0_0180;
const LOADER_BASE: u32 = 0x00c0_1000;
const PCM_BASE: u32 = 0x00c0_2000;
const Z80_HARDWARE_TICKS: u64 = 1764;

/// 68000 harness assembled with GNU Binutils 2.44 from:
/// `move.b #1,$FF016F; move.w #$30,$FF0004; move.w #$2000,sr;`
/// `topsound_ngcd_load_pcm(PCM, PCMLEN);`
/// `topsound_ngcd_load_z80(Z80, Z80LEN);`
/// `loop: stop #$2000; bra loop`
/// handler at `+0x100`: `move.w #4,$3C000C; jsr LOADER+8; rte`.
/// Enabling `VBlank` before the uploads keeps every tick on the
/// regular raster cadence (no latched replay), and the handler is
/// register-transparent while the loader runs.
/// Longword placeholders `0x1111_0000` (+offset), `0x2222_2222`,
/// `0x3333_3333`, `0x4444_4444` and `0x5555_5555` are patched to the
/// loader base and the uploaded image addresses/lengths before the ROM
/// is built.
const HARNESS: [u8; 272] = [
    0x13, 0xfc, 0x00, 0x01, 0x00, 0xff, 0x01, 0x6f, 0x33, 0xfc, 0x00, 0x30, 0x00, 0xff, 0x00, 0x04,
    0x46, 0xfc, 0x20, 0x00, 0x2f, 0x3c, 0x33, 0x33, 0x33, 0x33, 0x2f, 0x3c, 0x22, 0x22, 0x22, 0x22,
    0x4e, 0xb9, 0x11, 0x11, 0x00, 0x00, 0x50, 0x8f, 0x2f, 0x3c, 0x55, 0x55, 0x55, 0x55, 0x2f, 0x3c,
    0x44, 0x44, 0x44, 0x44, 0x4e, 0xb9, 0x11, 0x11, 0x00, 0x04, 0x50, 0x8f, 0x4e, 0x72, 0x20, 0x00,
    0x60, 0xfa, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
    0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
    0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
    0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
    0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
    0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
    0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
    0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
    0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
    0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
    0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
    0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
    0x33, 0xfc, 0x00, 0x04, 0x00, 0x3c, 0x00, 0x0c, 0x4e, 0xb9, 0x11, 0x11, 0x00, 0x08, 0x4e, 0x73,
];

/// Multi-bank upload harness: fills program DRAM at $100000 with a
/// descending-counter pattern, loads callee-saved sentinels
/// (`d2/d3/a2`), exercises the NULL and zero-length no-op guards on
/// both upload routines, uploads the full image through `load_pcm`,
/// and corrupts byte 0 if any callee-saved register changed.
/// Placeholders are patched like [`HARNESS`].
const MULTIBANK_HARNESS: [u8; 202] = [
    0x13, 0xfc, 0x00, 0x01, 0x00, 0xff, 0x01, 0x6f, 0x2e, 0x7c, 0x00, 0x1f, 0xf0, 0x00, 0x20, 0x7c,
    0x00, 0x10, 0x00, 0x00, 0x20, 0x3c, 0x66, 0x66, 0x66, 0x66, 0x20, 0xc0, 0x59, 0x80, 0x66, 0xfa,
    0x24, 0x3c, 0xca, 0xfe, 0xba, 0xbe, 0x26, 0x3c, 0xde, 0xad, 0xbe, 0xef, 0x24, 0x7c, 0x13, 0x57,
    0x9b, 0xdf, 0x2f, 0x3c, 0x00, 0x00, 0x10, 0x00, 0x2f, 0x3c, 0x00, 0x00, 0x00, 0x00, 0x4e, 0xb9,
    0x11, 0x11, 0x00, 0x00, 0x50, 0x8f, 0x2f, 0x3c, 0x00, 0x00, 0x00, 0x00, 0x2f, 0x3c, 0x00, 0x10,
    0x00, 0x00, 0x4e, 0xb9, 0x11, 0x11, 0x00, 0x00, 0x50, 0x8f, 0x2f, 0x3c, 0x00, 0x00, 0x01, 0x00,
    0x2f, 0x3c, 0x00, 0x00, 0x00, 0x00, 0x4e, 0xb9, 0x11, 0x11, 0x00, 0x04, 0x50, 0x8f, 0x2f, 0x3c,
    0x00, 0x00, 0x00, 0x00, 0x2f, 0x3c, 0x00, 0x10, 0x00, 0x00, 0x4e, 0xb9, 0x11, 0x11, 0x00, 0x04,
    0x50, 0x8f, 0x2f, 0x3c, 0x66, 0x66, 0x66, 0x66, 0x2f, 0x3c, 0x00, 0x10, 0x00, 0x00, 0x4e, 0xb9,
    0x11, 0x11, 0x00, 0x00, 0x50, 0x8f, 0x0c, 0x82, 0xca, 0xfe, 0xba, 0xbe, 0x66, 0x10, 0x0c, 0x83,
    0xde, 0xad, 0xbe, 0xef, 0x66, 0x08, 0xb5, 0xfc, 0x13, 0x57, 0x9b, 0xdf, 0x67, 0x1a, 0x42, 0x39,
    0x00, 0x10, 0x00, 0x00, 0x2f, 0x3c, 0x00, 0x00, 0x00, 0x01, 0x2f, 0x3c, 0x00, 0x10, 0x00, 0x00,
    0x4e, 0xb9, 0x11, 0x11, 0x00, 0x00, 0x50, 0x8f, 0x60, 0xfe,
];

/// Mailbox control harness: uploads PCM and Z80 with `VBlank` masked off
/// in software (`$100001 = 0`), then arms `VBlank` (`$100001 = 1`) and
/// sequences step `$100000`: tick (0, 1), stop (2), ignored tick (3),
/// restart (4), tick (5, 6, ...). Placeholders are patched like
/// [`HARNESS`].
const CONTROL_HARNESS: [u8; 324] = [
    0x13, 0xfc, 0x00, 0x01, 0x00, 0xff, 0x01, 0x6f, 0x42, 0x39, 0x00, 0x10, 0x00, 0x00, 0x42, 0x39,
    0x00, 0x10, 0x00, 0x01, 0x33, 0xfc, 0x00, 0x30, 0x00, 0xff, 0x00, 0x04, 0x46, 0xfc, 0x20, 0x00,
    0x2f, 0x3c, 0x33, 0x33, 0x33, 0x33, 0x2f, 0x3c, 0x22, 0x22, 0x22, 0x22, 0x4e, 0xb9, 0x11, 0x11,
    0x00, 0x00, 0x50, 0x8f, 0x2f, 0x3c, 0x55, 0x55, 0x55, 0x55, 0x2f, 0x3c, 0x44, 0x44, 0x44, 0x44,
    0x4e, 0xb9, 0x11, 0x11, 0x00, 0x04, 0x50, 0x8f, 0x13, 0xfc, 0x00, 0x01, 0x00, 0x10, 0x00, 0x01,
    0x4e, 0x72, 0x20, 0x00, 0x60, 0xfa, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
    0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
    0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
    0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
    0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
    0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
    0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
    0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
    0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
    0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
    0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
    0x33, 0xfc, 0x00, 0x04, 0x00, 0x3c, 0x00, 0x0c, 0x4a, 0x39, 0x00, 0x10, 0x00, 0x01, 0x67, 0x32,
    0x2f, 0x00, 0x10, 0x39, 0x00, 0x10, 0x00, 0x00, 0x52, 0x39, 0x00, 0x10, 0x00, 0x00, 0x0c, 0x00,
    0x00, 0x02, 0x67, 0x0e, 0x0c, 0x00, 0x00, 0x04, 0x67, 0x10, 0x4e, 0xb9, 0x11, 0x11, 0x00, 0x08,
    0x60, 0x0e, 0x4e, 0xb9, 0x11, 0x11, 0x00, 0x0c, 0x60, 0x06, 0x4e, 0xb9, 0x11, 0x11, 0x00, 0x10,
    0x20, 0x1f, 0x4e, 0x73,
];

#[derive(Default)]
struct Trace {
    markers: Vec<u64>,
    strobes: Vec<(u64, NgcdWrite)>,
    status: Vec<(u64, u8)>,
    sound_resets: Vec<u64>,
}

impl Rewind for Trace {
    type Mark = (usize, usize, usize, usize);

    fn mark(&mut self) -> Self::Mark {
        (
            self.markers.len(),
            self.strobes.len(),
            self.status.len(),
            self.sound_resets.len(),
        )
    }

    fn rewind(&mut self, mark: &Self::Mark) {
        self.markers.truncate(mark.0);
        self.strobes.truncate(mark.1);
        self.status.truncate(mark.2);
        self.sound_resets.truncate(mark.3);
    }
}

impl Observer for Trace {
    type Reason = ();
    const ENABLED: bool = true;

    fn event(&mut self, master: u8, event: &Event) {
        let Event::Cycle {
            kind,
            addr,
            data,
            effect,
            ..
        } = *event
        else {
            return;
        };
        let value = data.to_le_bytes()[0];
        if master == SOUND {
            match kind {
                CycleKind::Write if addr == 0xfe00 => self.markers.push(effect),
                CycleKind::IoWrite => {
                    let write = match addr.to_le_bytes()[0] {
                        4 => NgcdWrite::OpnbAddress {
                            bank: OpnbBank::A,
                            reg: value,
                        },
                        5 => NgcdWrite::OpnbData {
                            bank: OpnbBank::A,
                            value,
                        },
                        6 => NgcdWrite::OpnbAddress {
                            bank: OpnbBank::B,
                            reg: value,
                        },
                        7 => NgcdWrite::OpnbData {
                            bank: OpnbBank::B,
                            value,
                        },
                        0x0c => {
                            self.status.push((effect, value));
                            return;
                        }
                        _ => return,
                    };
                    self.strobes.push((effect, write));
                }
                _ => (),
            }
        } else if master == MAIN && kind == CycleKind::Write && addr == 0x00ff_0183 {
            self.sound_resets.push(effect);
        }
    }

    fn apply(&mut self, _: u16, _: &Apply) {}

    fn probe(&mut self, _: &ProbeEvent, _: bool) -> Flow<()> {
        Flow::Continue
    }
}

#[derive(Default)]
struct Pcm(Vec<[i16; 2]>);

impl AudioSink for Pcm {
    fn push(&mut self, batch: PcmBatch<'_>) {
        assert_eq!(batch.first, self.0.len() as u64);
        self.0.extend_from_slice(batch.frames);
    }
}

fn patch_long(bytes: &mut [u8], magic: u32, value: u32) -> usize {
    let mut count = 0;
    let mut at = 0;
    while at + 4 <= bytes.len() {
        if u32::from_be_bytes(bytes[at..at + 4].try_into().unwrap()) == magic {
            bytes[at..at + 4].copy_from_slice(&value.to_be_bytes());
            count += 1;
            at += 4;
        } else {
            at += 2;
        }
    }
    count
}

fn synthetic_firmware(
    harness: &[u8],
    loader: &[u8],
    pcm: Option<(&[u8], u32)>,
    z80: Option<(&[u8], u32)>,
) -> Firmware {
    let mut rom = vec![0u8; top_core::ngcd::SYSTEM_ROM_LEN];
    let put32 = |rom: &mut Vec<u8>, offset: usize, value: u32| {
        rom[offset..offset + 4].copy_from_slice(&value.to_be_bytes());
    };
    put32(&mut rom, 0x00, 0x0010_d000); // SSP
    put32(&mut rom, 0x04, ENTRY); // reset PC
    put32(&mut rom, 0x68, HANDLER); // IRQ1 vector $1A (LSPC VBlank)
    for vector in [0x15, 0x16, 0x19] {
        put32(&mut rom, 4 * vector, STUB);
    }
    rom[0x180..0x182].copy_from_slice(&[0x4e, 0x73]); // RTE stub
    rom[0x100..0x100 + harness.len()].copy_from_slice(harness);
    let loader_at = (LOADER_BASE - 0x00c0_0000) as usize;
    rom[loader_at..loader_at + loader.len()].copy_from_slice(loader);
    if let Some((pcm, base)) = pcm {
        let at = (base - 0x00c0_0000) as usize;
        rom[at..at + pcm.len()].copy_from_slice(pcm);
    }
    if let Some((z80, base)) = z80 {
        let at = (base - 0x00c0_0000) as usize;
        rom[at..at + z80.len()].copy_from_slice(z80);
    }
    Firmware::from_normalized(
        rom.into_boxed_slice(),
        vec![0u8; top_core::ngcd::ZOOM_ROM_LEN].into_boxed_slice(),
    )
    .unwrap()
}

fn boot(firmware: Firmware) -> System<Ngcd> {
    System::<Ngcd>::ngcd_boot(
        Profile {
            board: Board::EarlyTop,
            region: Region::Japan,
        },
        firmware,
        None,
        NonZeroU64::MIN,
    )
    .unwrap()
}

fn fm_instrument() -> Instrument {
    let operator = |tl: u8| Operator {
        detune: 0,
        multiplier: 1,
        tl,
        rate_scale: 0,
        attack: 31,
        am: false,
        decay: 4,
        sustain_rate: 0,
        sustain_level: 2,
        release: 8,
        ssg_eg: 0,
    };
    Instrument::Fm(FmInstrument {
        algorithm: 7,
        feedback: 0,
        ams: 0,
        fms: 0,
        operators: [operator(127), operator(127), operator(127), operator(12)],
        macros: BTreeMap::new(),
    })
}

fn row(
    note: Note,
    instrument: Option<Id>,
    volume: Option<u8>,
    effects: Vec<Option<Effect>>,
) -> Row {
    Row {
        note,
        instrument,
        volume,
        effects,
    }
}

#[allow(clippy::unnecessary_wraps)]
fn fx(command: u8, value: u8) -> Option<Effect> {
    Some(Effect { command, value })
}

/// Thirteen-channel fixture: FM in banks A and B, SSG tone/noise/both
/// and two ADPCM-A voices. `looping` adds a jump to order 0 on the
/// last row so the subsong repeats from its first field.
fn fixture(looping: bool) -> Song {
    let mut patterns: Vec<BTreeMap<Id, Vec<Row>>> = (0..13)
        .map(|_| BTreeMap::from([(Id(0), vec![Row::default(); 4])]))
        .collect();
    let mut set = |ch: usize, at: usize, value: Row| {
        patterns[ch].get_mut(&Id(0)).expect("pattern")[at] = value;
    };
    for (ch, pitch) in [(0usize, 60u8), (1, 67), (2, 72), (3, 55)] {
        set(
            ch,
            0,
            row(Note::Pitch(pitch), Some(Id(0)), Some(40), vec![fx(0x21, 3)]),
        );
        set(ch, 1, row(Note::Off, None, None, vec![None]));
    }
    if looping {
        set(0, 3, row(Note::Empty, None, None, vec![fx(0xB, 0)]));
    }
    set(
        4,
        0,
        row(Note::Pitch(60), Some(Id(1)), Some(6), vec![fx(0x20, 0)]),
    );
    set(4, 1, row(Note::Off, None, None, vec![None]));
    set(
        5,
        0,
        row(
            Note::Pitch(64),
            Some(Id(1)),
            Some(5),
            vec![fx(0x20, 1), fx(0x22, 5)],
        ),
    );
    set(5, 1, row(Note::Off, None, None, vec![None]));
    set(
        6,
        0,
        row(Note::Pitch(67), Some(Id(1)), Some(4), vec![fx(0x20, 2)]),
    );
    set(6, 1, row(Note::Off, None, None, vec![None]));
    set(
        7,
        0,
        row(Note::Pitch(48), Some(Id(2)), Some(10), vec![fx(0x21, 3)]),
    );
    set(7, 1, row(Note::Off, None, None, vec![None]));
    set(8, 0, row(Note::Pitch(48), Some(Id(2)), Some(8), vec![None]));
    set(8, 1, row(Note::Off, None, None, vec![None]));

    Song {
        version: SCHEMA,
        engine: top_music::ENGINE,
        render_profile: RenderProfile::NgcdV1,
        target: Target::Ngcd,
        expansion: top_music::Expansion::None,
        pwm_rate: None,
        instruments: BTreeMap::from([
            (Id(0), fm_instrument()),
            (
                Id(1),
                Instrument::Psg(PsgInstrument {
                    volume: 12,
                    macros: BTreeMap::new(),
                }),
            ),
            (
                Id(2),
                Instrument::AdpcmA(DacInstrument {
                    sample: Id(0),
                    root_note: 48,
                }),
            ),
        ]),
        samples: BTreeMap::from([(
            Id(0),
            Sample {
                rate: 8000,
                pcm: (0..512u32)
                    .map(|i| u8::try_from((i * 37 + 11) & 0xff).expect("byte"))
                    .collect(),
                loop_bounds: None,
            },
        )]),
        subsongs: vec![Subsong {
            speed: 4,
            grooves: BTreeMap::new(),
            orders: vec![vec![Id(0); 13]],
            patterns,
        }],
        ext: std::iter::empty().collect(),
    }
}

fn package_files(song: &Song) -> BTreeMap<&'static str, Vec<u8>> {
    rom::package::export(song, 0, None, compiler::Options::default())
        .unwrap()
        .into_iter()
        .map(|(name, bytes)| (name, bytes.into_owned()))
        .collect()
}

fn push_reg(writes: &mut Vec<NgcdWrite>, bank: OpnbBank, reg: u8, value: u8) {
    writes.push(NgcdWrite::OpnbAddress { bank, reg });
    writes.push(NgcdWrite::OpnbData { bank, value });
}

fn mute_sequence() -> Vec<NgcdWrite> {
    let mut writes = Vec::new();
    for key in [0x01, 0x02, 0x05, 0x06] {
        push_reg(&mut writes, OpnbBank::A, 0x28, key);
    }
    push_reg(&mut writes, OpnbBank::A, 0x07, 0x3f);
    for reg in [0x08, 0x09, 0x0a] {
        push_reg(&mut writes, OpnbBank::A, reg, 0);
    }
    push_reg(&mut writes, OpnbBank::B, 0x00, 0xbf);
    writes
}

struct RigCheck {
    fields_played: usize,
}

#[allow(clippy::too_many_lines)] // One harness comparison stays in one place.
fn run_song(song: &Song, looping: bool) -> RigCheck {
    let compiled = compiler::ngcd::compile(song, 0, compiler::Options::default()).unwrap();
    assert!(!compiled.pcm.is_empty(), "fixture must pack ADPCM-A PCM");
    let files = package_files(song);
    let z80 = &files["z80.bin"];
    let pcm = &files["pcm.bin"];
    let loader = &files["loader.bin"];
    assert_eq!(
        pcm, &compiled.pcm,
        "package PCM must match the compiler image"
    );
    assert!(!z80.is_empty() && !loader.is_empty());

    let z80_base = PCM_BASE + u32::try_from(pcm.len()).unwrap().div_ceil(0x1000) * 0x1000;
    assert!(z80_base as usize + z80.len() < 0xc0_0000 + 0x80000);
    let mut harness = HARNESS.to_vec();
    assert_eq!(patch_long(&mut harness, 0x1111_0000, LOADER_BASE), 1);
    assert_eq!(patch_long(&mut harness, 0x1111_0004, LOADER_BASE + 4), 1);
    assert_eq!(patch_long(&mut harness, 0x1111_0008, LOADER_BASE + 8), 1);
    assert_eq!(patch_long(&mut harness, 0x2222_2222, PCM_BASE), 1);
    assert_eq!(
        patch_long(&mut harness, 0x3333_3333, u32::try_from(pcm.len()).unwrap()),
        1
    );
    assert_eq!(patch_long(&mut harness, 0x4444_4444, z80_base), 1);
    assert_eq!(
        patch_long(&mut harness, 0x5555_5555, u32::try_from(z80.len()).unwrap()),
        1
    );
    let firmware = synthetic_firmware(
        &harness,
        loader,
        Some((pcm, PCM_BASE)),
        Some((z80, z80_base)),
    );
    let mut sys = boot(firmware);
    let mut slot = sys.slot();
    let mut obs = Inspect::trace(Trace::default(), TableKind::Exact);
    let mut pcm_out = Pcm::default();

    let probe_end = Time::ngcd(2 * FIELD);
    assert_eq!(
        sys.run_ngcd_with_audio(&mut obs, probe_end, &mut slot, &mut pcm_out),
        RunOutcome::Reached(probe_end)
    );
    assert!(
        !obs.obs.markers.is_empty(),
        "no field marker in the first two fields"
    );
    let epoch = obs.obs.markers[0];

    let fields = compiled.fields.len();
    let loop_field = compiled.loop_field;
    if looping {
        assert!(loop_field.is_some(), "looping fixture must loop");
    } else {
        assert!(loop_field.is_none(), "one-shot fixture must not loop");
    }
    let repeat = loop_field.map_or(0, |start| fields - start);
    // One-shot plays every field plus the stop dispatch; looping adds
    // two further passes through the loop body (three in total).
    let played = if looping {
        fields + 2 * repeat
    } else {
        fields + 1
    };
    let end = if looping {
        // Exclusive end of the last played field, before its successor
        // would dispatch and write another marker.
        epoch + played as u64 * FIELD - 1
    } else {
        // Half a field past the stop dispatch, for the mute sequence.
        epoch + played as u64 * FIELD + FIELD / 2 + 1
    };
    let cut = Time::ngcd(end);
    assert_eq!(
        sys.run_ngcd_with_audio(&mut obs, cut, &mut slot, &mut pcm_out),
        RunOutcome::Reached(cut)
    );
    assert_eq!(obs.obs.markers.len(), played, "field marker count");
    for (index, &at) in obs.obs.markers.iter().enumerate() {
        assert_eq!(at, epoch + index as u64 * FIELD, "marker {index} drift");
    }

    // Uploaded PCM RAM must equal pcm.bin byte for byte.
    let ram = sys.ngcd_ram_slice(2).expect("PCM RAM bank");
    assert_eq!(&ram[..pcm.len()], &pcm[..], "uploaded PCM RAM");
    assert!(ram[pcm.len()..].iter().all(|&byte| byte == 0));

    // Expected strobes at board phase: compiled schedule shifted by
    // the epoch, loop repeats appended, mute sequence for one-shot.
    let mut expected: Vec<TimedWrite<NgcdWrite>> = compiled
        .events
        .as_slice()
        .iter()
        .map(|event| TimedWrite {
            tick: epoch + event.tick,
            ..*event
        })
        .collect();
    let song_events = expected.len();
    if looping {
        let start = loop_field.expect("loop point");
        let loop_events: Vec<TimedWrite<NgcdWrite>> = compiled
            .events
            .as_slice()
            .iter()
            .filter(|event| event.tick >= start as u64 * FIELD)
            .copied()
            .collect();
        for pass in 1..=2u64 {
            expected.extend(loop_events.iter().map(|event| TimedWrite {
                tick: epoch + event.tick + pass * repeat as u64 * FIELD,
                ..*event
            }));
        }
    }
    let observed_count = obs.obs.strobes.len();
    let expected_count = if looping {
        expected.len()
    } else {
        expected.len() + mute_sequence().len()
    };
    assert_eq!(observed_count, expected_count, "strobe count");
    let mut max_jitter = 0u64;
    for (index, ((tick, write), event)) in obs.obs.strobes.iter().zip(expected.iter()).enumerate() {
        assert_eq!(*write, event.write, "strobe {index} write");
        max_jitter = max_jitter.max(tick.abs_diff(event.tick));
        assert_eq!(
            *tick,
            event.tick,
            "strobe {index} at {tick}, expected {} (delta {} ticks = {} Z80 T)",
            event.tick,
            i128::from(*tick) - i128::from(event.tick),
            (i128::from(*tick) - i128::from(event.tick)) / i128::from(Z80_HARDWARE_TICKS)
        );
    }
    assert_eq!(max_jitter, 0, "maximum strobe jitter in NGCD ticks");
    if !looping {
        let mutes: Vec<NgcdWrite> = obs.obs.strobes[song_events..]
            .iter()
            .map(|&(_, write)| write)
            .collect();
        assert_eq!(mutes, mute_sequence(), "stop mute sequence");
    }

    // PCM parity: replay every captured strobe (plus the sound-reset
    // strobes) through NgcdRig at board phase and compare frames.
    let mut replay: Vec<TimedWrite<NgcdWrite>> = obs
        .obs
        .strobes
        .iter()
        .map(|&(tick, write)| TimedWrite {
            tick,
            seq: 0,
            write,
        })
        .collect();
    replay.extend(obs.obs.sound_resets.iter().map(|&tick| TimedWrite {
        tick,
        seq: 0,
        write: NgcdWrite::SoundReset,
    }));
    replay.sort_by_key(|event| event.tick);
    for (seq, event) in replay.iter_mut().enumerate() {
        event.seq = seq as u64;
    }
    let log = EventLog::new(replay).unwrap();
    let mut rig = NgcdRig::new(&log, pcm);
    let mut frames = Vec::new();
    rig.render_until(end, |_, frame| frames.push(frame));
    assert_eq!(frames.len(), pcm_out.0.len(), "PCM frame count");
    assert_eq!(
        frames
            .iter()
            .zip(&pcm_out.0)
            .position(|(expected, observed)| expected != observed),
        None,
        "first mismatching PCM frame"
    );
    assert!(
        frames.iter().any(|frame| frame[0] != 0),
        "left channel must be audible"
    );
    assert!(
        frames.iter().any(|frame| frame[1] != 0),
        "right channel must be audible"
    );
    println!(
        "fields={played} strobes={} jitter={} ticks ({} Z80 T) PCM equal",
        observed_count,
        max_jitter,
        max_jitter / Z80_HARDWARE_TICKS
    );
    RigCheck {
        fields_played: played,
    }
}

#[test]
fn ngcd_one_shot_fm_ssg_adpcm_timing_and_pcm() {
    let check = run_song(&fixture(false), false);
    assert!(check.fields_played > 0);
}

#[test]
fn ngcd_looping_three_passes_timing_and_pcm() {
    let check = run_song(&fixture(true), true);
    assert!(check.fields_played > 0);
}

#[test]
fn ngcd_load_pcm_crosses_bank_boundary() {
    const LEN: u32 = 0x80000 + 0x2344;
    let files = package_files(&fixture(false));
    let loader = &files["loader.bin"];
    let mut harness = MULTIBANK_HARNESS.to_vec();
    assert_eq!(patch_long(&mut harness, 0x6666_6666, LEN), 2);
    assert_eq!(patch_long(&mut harness, 0x1111_0000, LOADER_BASE), 4);
    assert_eq!(patch_long(&mut harness, 0x1111_0004, LOADER_BASE + 4), 2);
    let firmware = synthetic_firmware(&harness, loader, None, None);
    let mut sys = boot(firmware);
    let mut slot = sys.slot();
    // Fill (~LEN/4 iterations) plus the loader copy loop at roughly
    // thirty 68000 cycles per byte; allow wide margin.
    let end = Time::ngcd(160 * FIELD);
    assert_eq!(
        sys.run_until(&mut Play, end, &mut slot),
        RunOutcome::Reached(end)
    );

    let mut expected = vec![0u8; LEN as usize];
    let mut value = LEN;
    for chunk in expected.chunks_exact_mut(4) {
        chunk.copy_from_slice(&value.to_be_bytes());
        value -= 4;
    }
    assert_eq!(value, 0);
    let ram = sys.ngcd_ram_slice(2).expect("PCM RAM bank");
    assert_eq!(
        ram[..expected.len()]
            .iter()
            .zip(&expected)
            .position(|(got, want)| got != want),
        None,
        "first mismatching PCM byte in multi-bank upload (ram[..8]={:02x?}, want[..8]={:02x?}, dram[..8]={:02x?})",
        &ram[..8],
        &expected[..8],
        &sys.ngcd_ram_slice(0).expect("DRAM")[0x10_0000..0x10_0008]
    );
    assert!(ram[expected.len()..].iter().all(|&byte| byte == 0));
}

#[test]
fn ngcd_stop_and_restart_commands_mute_and_resume() {
    let song = fixture(false);
    let compiled = compiler::ngcd::compile(&song, 0, compiler::Options::default()).unwrap();
    let files = package_files(&song);
    let z80 = &files["z80.bin"];
    let pcm = &files["pcm.bin"];
    let loader = &files["loader.bin"];
    let z80_base = PCM_BASE + u32::try_from(pcm.len()).unwrap().div_ceil(0x1000) * 0x1000;
    assert!(z80_base as usize + z80.len() < 0xc0_0000 + 0x80000);

    let mut harness = CONTROL_HARNESS.to_vec();
    assert_eq!(patch_long(&mut harness, 0x1111_0000, LOADER_BASE), 1);
    assert_eq!(patch_long(&mut harness, 0x1111_0004, LOADER_BASE + 4), 1);
    assert_eq!(patch_long(&mut harness, 0x1111_0008, LOADER_BASE + 8), 1);
    assert_eq!(patch_long(&mut harness, 0x1111_000c, LOADER_BASE + 12), 1);
    assert_eq!(patch_long(&mut harness, 0x1111_0010, LOADER_BASE + 16), 1);
    assert_eq!(patch_long(&mut harness, 0x2222_2222, PCM_BASE), 1);
    assert_eq!(
        patch_long(&mut harness, 0x3333_3333, u32::try_from(pcm.len()).unwrap()),
        1
    );
    assert_eq!(patch_long(&mut harness, 0x4444_4444, z80_base), 1);
    assert_eq!(
        patch_long(&mut harness, 0x5555_5555, u32::try_from(z80.len()).unwrap()),
        1
    );

    let firmware = synthetic_firmware(
        &harness,
        loader,
        Some((pcm, PCM_BASE)),
        Some((z80, z80_base)),
    );
    let mut sys = boot(firmware);
    let mut slot = sys.slot();
    let mut obs = Inspect::trace(Trace::default(), TableKind::Exact);

    let probe_end = Time::ngcd(4 * FIELD);
    assert_eq!(
        sys.run_until(&mut obs, probe_end, &mut slot),
        RunOutcome::Reached(probe_end)
    );
    assert!(!obs.obs.markers.is_empty(), "expected initial field marker");
    let epoch = obs.obs.markers[0];

    let cut = Time::ngcd(epoch + 6 * FIELD + FIELD / 2);
    assert_eq!(
        sys.run_until(&mut obs, cut, &mut slot),
        RunOutcome::Reached(cut)
    );

    assert_eq!(obs.obs.markers.len(), 4, "markers across stop and restart");
    assert_eq!(obs.obs.markers[1], epoch + FIELD, "field 1 marker drift");
    let resumed = obs.obs.markers[2];
    assert!(
        resumed.abs_diff(epoch + 5 * FIELD) <= 4 * Z80_HARDWARE_TICKS,
        "resumed field 0 arrived at {resumed}, expected near {}",
        epoch + 5 * FIELD
    );
    assert_eq!(
        obs.obs.markers[3],
        resumed + FIELD,
        "resumed field 1 marker drift"
    );

    let statuses: Vec<u8> = obs.obs.status.iter().map(|&(_, s)| s).collect();
    assert_eq!(statuses, [1, 2, 2, 0, 1, 2, 2], "port $0C status bytes");

    let first_pass: Vec<TimedWrite<NgcdWrite>> = compiled
        .events
        .as_slice()
        .iter()
        .copied()
        .take_while(|event| event.tick < 2 * FIELD)
        .collect();
    let pass_len = first_pass.len();
    let mute = mute_sequence();
    assert_eq!(obs.obs.strobes.len(), pass_len * 2 + mute.len());

    for (index, (&(tick, write), event)) in obs.obs.strobes[..pass_len]
        .iter()
        .zip(&first_pass)
        .enumerate()
    {
        assert_eq!(write, event.write, "pre-stop strobe {index}");
        assert_eq!(tick, epoch + event.tick, "pre-stop strobe {index} timing");
    }
    let mute_slice = &obs.obs.strobes[pass_len..pass_len + mute.len()];
    let mute_writes: Vec<NgcdWrite> = mute_slice.iter().map(|&(_, write)| write).collect();
    assert_eq!(mute_writes, mute, "stop command mute sequence");
    for &(tick, _) in mute_slice {
        assert!(tick > epoch + 2 * FIELD && tick < epoch + 3 * FIELD);
    }
    for (index, (&(tick, write), event)) in obs.obs.strobes[pass_len + mute.len()..]
        .iter()
        .zip(&first_pass)
        .enumerate()
    {
        assert_eq!(write, event.write, "resumed strobe {index}");
        assert_eq!(tick, resumed + event.tick, "resumed strobe {index} timing");
    }
}

fn full_capacity_z80(
    player_prefix: &[u8],
    cap: usize,
) -> (Vec<u8>, Vec<NgcdWrite>, [NgcdWrite; 2]) {
    let mut z80 = player_prefix.to_vec();
    let mut expected_f0 = Vec::with_capacity(cap);
    z80.extend_from_slice(&u16::try_from(cap).unwrap().to_le_bytes());
    for slot in 0..cap {
        let (port, value, write) = if slot % 2 == 0 {
            (
                0x04,
                0x07,
                NgcdWrite::OpnbAddress {
                    bank: OpnbBank::A,
                    reg: 0x07,
                },
            )
        } else {
            (
                0x05,
                0x3f,
                NgcdWrite::OpnbData {
                    bank: OpnbBank::A,
                    value: 0x3f,
                },
            )
        };
        z80.push(port);
        z80.push(value);
        expected_f0.push(write);
    }
    let field1_addr = u16::try_from(0x0200 + 4 + cap * 2).unwrap();
    z80.extend_from_slice(&field1_addr.to_le_bytes());

    let expected_f1 = [
        NgcdWrite::OpnbAddress {
            bank: OpnbBank::A,
            reg: 0x08,
        },
        NgcdWrite::OpnbData {
            bank: OpnbBank::A,
            value: 0x00,
        },
    ];
    z80.extend_from_slice(&2u16.to_le_bytes());
    z80.extend_from_slice(&[0x04, 0x08, 0x05, 0x00]);
    let stop_addr = field1_addr + 8;
    z80.extend_from_slice(&stop_addr.to_le_bytes());
    z80.extend_from_slice(&0xffffu16.to_le_bytes());
    (z80, expected_f0, expected_f1)
}

#[test]
fn ngcd_full_capacity_field_completes_without_lost_wakeup() {
    let cap = compiler::ngcd::capacity(RenderProfile::NgcdV1);
    assert_eq!(cap, 879);

    let files = package_files(&fixture(false));
    let loader = &files["loader.bin"];
    let player_prefix = &files["z80.bin"][..0x200];
    assert_eq!(&player_prefix[0x100..0x102], &0x0200u16.to_le_bytes());
    let (z80, expected_f0, expected_f1) = full_capacity_z80(player_prefix, cap);

    let z80_base = PCM_BASE + 0x1000;
    let mut harness = HARNESS.to_vec();
    assert_eq!(patch_long(&mut harness, 0x1111_0000, LOADER_BASE), 1);
    assert_eq!(patch_long(&mut harness, 0x1111_0004, LOADER_BASE + 4), 1);
    assert_eq!(patch_long(&mut harness, 0x1111_0008, LOADER_BASE + 8), 1);
    assert_eq!(patch_long(&mut harness, 0x2222_2222, PCM_BASE), 1);
    assert_eq!(patch_long(&mut harness, 0x3333_3333, 0), 1);
    assert_eq!(patch_long(&mut harness, 0x4444_4444, z80_base), 1);
    assert_eq!(
        patch_long(&mut harness, 0x5555_5555, u32::try_from(z80.len()).unwrap()),
        1
    );

    let firmware = synthetic_firmware(&harness, loader, None, Some((&z80, z80_base)));
    let mut sys = boot(firmware);
    let mut slot = sys.slot();
    let mut obs = Inspect::trace(Trace::default(), TableKind::Exact);

    let probe_end = Time::ngcd(2 * FIELD);
    assert_eq!(
        sys.run_until(&mut obs, probe_end, &mut slot),
        RunOutcome::Reached(probe_end)
    );
    assert!(
        !obs.obs.markers.is_empty(),
        "expected field 0 marker (sound_resets={:?}, status={:?}, strobes={})",
        obs.obs.sound_resets,
        obs.obs.status,
        obs.obs.strobes.len()
    );
    let epoch = obs.obs.markers[0];

    let cut = Time::ngcd(epoch + 3 * FIELD + FIELD / 2);
    assert_eq!(
        sys.run_until(&mut obs, cut, &mut slot),
        RunOutcome::Reached(cut)
    );

    assert_eq!(
        obs.obs.markers,
        [epoch, epoch + FIELD, epoch + 2 * FIELD],
        "full-capacity field must not lose the next VBlank NMI"
    );
    let statuses: Vec<u8> = obs.obs.status.iter().map(|&(_, s)| s).collect();
    assert_eq!(statuses, [1, 2, 2, 0], "port $0C status bytes");

    let mute = mute_sequence();
    assert_eq!(obs.obs.strobes.len(), cap + expected_f1.len() + mute.len());

    for (index, (&(tick, write), &want)) in
        obs.obs.strobes[..cap].iter().zip(&expected_f0).enumerate()
    {
        let expected_tick = epoch
            + (compiler::ngcd::FIRST_WRITE_T + index as u64 * compiler::ngcd::SLOT_T)
                * Z80_HARDWARE_TICKS;
        assert_eq!(write, want, "field 0 strobe {index}");
        assert_eq!(tick, expected_tick, "field 0 strobe {index} timing");
    }
    for (index, (&(tick, write), &want)) in obs.obs.strobes[cap..cap + expected_f1.len()]
        .iter()
        .zip(&expected_f1)
        .enumerate()
    {
        let expected_tick = epoch
            + FIELD
            + (compiler::ngcd::FIRST_WRITE_T + index as u64 * compiler::ngcd::SLOT_T)
                * Z80_HARDWARE_TICKS;
        assert_eq!(write, want, "field 1 strobe {index}");
        assert_eq!(tick, expected_tick, "field 1 strobe {index} timing");
    }
    let observed_mute: Vec<NgcdWrite> = obs.obs.strobes[cap + expected_f1.len()..]
        .iter()
        .map(|&(_, write)| write)
        .collect();
    assert_eq!(observed_mute, mute, "stop record mute sequence");
}
