// SPDX-License-Identifier: MPL-2.0
//! Structural tests for the data-only Echo exporters.
//!
//! The parser below is an independent test-local `.esf` validator: it
//! decodes every opcode, checks channel nibbles (FM skips `$x3`/`$x7`),
//! byte lengths, instrument indices against the bundle, `FD`/`FC`
//! versus `FF` termination, and the exact total tick count. Expected
//! byte strings are hand-derived literals from the format spec.

use std::collections::BTreeMap;

use sha2::{Digest, Sha256};
use top_music::{
    DacInstrument, Effect, Expansion, FmInstrument, Id, Instrument, Macro, MacroTarget, Note,
    Operator, PsgInstrument, RenderProfile, Row, Sample, SampleLoop, Song, Subsong, System,
    echo::{self, EchoBundle, ExportOptions, InstrumentKind},
    patch,
};

fn fm_operator() -> Operator {
    Operator {
        detune: 0,
        multiplier: 1,
        tl: 20,
        rate_scale: 0,
        attack: 31,
        am: false,
        decay: 4,
        sustain_rate: 0,
        sustain_level: 2,
        release: 8,
        ssg_eg: 0,
    }
}

fn fm_instrument() -> Instrument {
    Instrument::Fm(FmInstrument {
        algorithm: 7,
        feedback: 0,
        ams: 0,
        fms: 0,
        operators: [fm_operator(); 4],
        macros: BTreeMap::new(),
    })
}

#[allow(clippy::unnecessary_wraps)] // Row effect slots are Option<Effect>.
fn fx(command: u8, value: u8) -> Option<Effect> {
    Some(Effect { command, value })
}

fn trow(note: Note, instrument: Option<Id>, effects: Vec<Option<Effect>>) -> Row {
    Row {
        note,
        instrument,
        volume: None,
        effects,
    }
}

fn vrow(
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

fn song(
    speed: u8,
    channel_rows: &[(usize, Vec<Row>)],
    instruments: BTreeMap<Id, Instrument>,
    samples: BTreeMap<Id, Sample>,
) -> Song {
    let mut patterns: Vec<BTreeMap<Id, Vec<Row>>> = (0..10)
        .map(|_| BTreeMap::from([(Id(0), vec![Row::default()])]))
        .collect();
    for (channel, rows) in channel_rows {
        patterns[*channel].insert(Id(0), rows.clone());
    }
    Song {
        version: top_music::SCHEMA,
        engine: 1,
        render_profile: RenderProfile::Ntsc,
        target: System::Md,
        expansion: Expansion::None,
        pwm_rate: None,
        instruments,
        samples,
        subsongs: vec![Subsong {
            speed,
            grooves: BTreeMap::new(),
            orders: vec![vec![Id(0); 10]],
            patterns,
        }],
        ext: toml::Table::new(),
    }
}

fn fm_song(channel: usize, pitch: u8) -> Song {
    song(
        1,
        &[(
            channel,
            vec![
                trow(Note::Pitch(pitch), Some(Id(1)), vec![None]),
                trow(Note::Off, None, vec![None]),
            ],
        )],
        BTreeMap::from([(Id(1), fm_instrument())]),
        BTreeMap::new(),
    )
}

fn psg_instrument(volume: u8, macros: BTreeMap<MacroTarget, Macro>) -> Instrument {
    Instrument::Psg(PsgInstrument { volume, macros })
}

// ---------------------------------------------------------------------
// Independent .esf parser
// ---------------------------------------------------------------------

#[derive(Clone, Debug, PartialEq)]
struct Event {
    tick: usize,
    opcode: u8,
    operands: Vec<u8>,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum Termination {
    LoopEnd,
    End,
}

struct Parsed {
    events: Vec<Event>,
    total_ticks: usize,
    loop_tick: Option<usize>,
    termination: Termination,
}

fn fm_nibble_valid(nibble: u8) -> bool {
    matches!(nibble, 0 | 1 | 2 | 4 | 5 | 6)
}

#[allow(clippy::too_many_lines)] // One decoder covering every opcode.
fn parse_esf(bundle: &EchoBundle) -> Parsed {
    let bytes = &bundle.esf;
    let mut events = Vec::new();
    let mut tick = 0usize;
    let mut loop_tick: Option<usize> = None;
    let mut pos = 0usize;
    let need = |pos: usize, count: usize, bytes: &[u8]| {
        assert!(pos + count <= bytes.len(), "truncated operand at {pos}");
    };
    while pos < bytes.len() {
        let opcode = bytes[pos];
        pos += 1;
        match opcode {
            0x00..=0x07 => {
                let nibble = opcode & 0x0F;
                assert!(
                    fm_nibble_valid(nibble),
                    "invalid FM note-on nibble {nibble:#x} at {pos}"
                );
                need(pos, 1, bytes);
                let nn = bytes[pos];
                assert_eq!(nn % 2, 1, "FM note-on nn must be odd");
                assert!(nn <= 32 * 7 + 2 * 11 + 1, "FM note-on nn out of range");
                events.push(Event {
                    tick,
                    opcode,
                    operands: vec![nn],
                });
                pos += 1;
            }
            0x08..=0x0A => {
                need(pos, 1, bytes);
                let nn = bytes[pos];
                assert_eq!(nn % 2, 0, "PSG note-on nn must be even");
                assert!(nn <= 24 * 5 + 2 * 11, "PSG note-on nn out of range");
                events.push(Event {
                    tick,
                    opcode,
                    operands: vec![nn],
                });
                pos += 1;
            }
            0x0B => {
                need(pos, 1, bytes);
                assert!(bytes[pos] <= 7, "noise mode out of range");
                events.push(Event {
                    tick,
                    opcode,
                    operands: vec![bytes[pos]],
                });
                pos += 1;
            }
            0x0C => {
                need(pos, 1, bytes);
                let idx = bytes[pos];
                let entry = bundle
                    .instruments
                    .iter()
                    .find(|e| e.index == idx)
                    .expect("PCM index in bundle");
                assert_eq!(entry.kind, InstrumentKind::Ewf);
                events.push(Event {
                    tick,
                    opcode,
                    operands: vec![idx],
                });
                pos += 1;
            }
            0x10..=0x1C => {
                let nibble = opcode & 0x0F;
                assert!(
                    fm_nibble_valid(nibble) || (8..=12).contains(&nibble),
                    "invalid note-off nibble {nibble:#x}"
                );
                events.push(Event {
                    tick,
                    opcode,
                    operands: vec![],
                });
            }
            0x20..=0x2F => {
                let nibble = opcode & 0x0F;
                need(pos, 1, bytes);
                let att = bytes[pos];
                if fm_nibble_valid(nibble) {
                    assert!(att <= 127, "FM attenuation out of range");
                } else {
                    assert!(
                        (8..=11).contains(&nibble),
                        "invalid volume nibble {nibble:#x}"
                    );
                    assert!(att <= 15, "PSG attenuation out of range");
                }
                events.push(Event {
                    tick,
                    opcode,
                    operands: vec![att],
                });
                pos += 1;
            }
            0x30..=0x37 => {
                let nibble = opcode & 0x0F;
                assert!(
                    fm_nibble_valid(nibble),
                    "invalid FM pitch nibble {nibble:#x}"
                );
                need(pos, 2, bytes);
                assert_eq!(bytes[pos] & 0x80, 0, "FM pitch a4 MSB must be 0");
                events.push(Event {
                    tick,
                    opcode,
                    operands: vec![bytes[pos], bytes[pos + 1]],
                });
                pos += 2;
            }
            0x38..=0x3B => {
                need(pos, 1, bytes);
                if opcode == 0x3B {
                    assert!(bytes[pos] <= 7, "noise mode change out of range");
                    events.push(Event {
                        tick,
                        opcode,
                        operands: vec![bytes[pos]],
                    });
                    pos += 1;
                } else {
                    need(pos, 2, bytes);
                    assert_eq!(bytes[pos] & 0x80, 0, "PSG pitch lo4 MSB must be 0");
                    events.push(Event {
                        tick,
                        opcode,
                        operands: vec![bytes[pos], bytes[pos + 1]],
                    });
                    pos += 2;
                }
            }
            0x40..=0x47 => {
                let nibble = opcode & 0x0F;
                assert!(
                    fm_nibble_valid(nibble),
                    "invalid FM instrument nibble {nibble:#x}"
                );
                need(pos, 1, bytes);
                let idx = bytes[pos];
                let entry = bundle
                    .instruments
                    .iter()
                    .find(|e| e.index == idx)
                    .expect("EIF index in bundle");
                assert_eq!(entry.kind, InstrumentKind::Eif);
                events.push(Event {
                    tick,
                    opcode,
                    operands: vec![idx],
                });
                pos += 1;
            }
            0x48..=0x4B => {
                need(pos, 1, bytes);
                let idx = bytes[pos];
                let entry = bundle
                    .instruments
                    .iter()
                    .find(|e| e.index == idx)
                    .expect("EEF index in bundle");
                assert_eq!(entry.kind, InstrumentKind::Eef);
                events.push(Event {
                    tick,
                    opcode,
                    operands: vec![idx],
                });
                pos += 1;
            }
            0xD0..=0xDF => {
                tick += usize::from(opcode - 0xD0) + 1;
            }
            0xF0..=0xF7 => {
                let nibble = opcode & 0x0F;
                assert!(fm_nibble_valid(nibble), "invalid FM pan nibble {nibble:#x}");
                need(pos, 1, bytes);
                assert_eq!(bytes[pos], 0xC0, "center pan operand");
                events.push(Event {
                    tick,
                    opcode,
                    operands: vec![bytes[pos]],
                });
                pos += 1;
            }
            0xFC => {
                assert_eq!(pos, bytes.len(), "$FC must terminate the stream");
                assert!(loop_tick.is_some(), "$FC without $FD loop start");
                return Parsed {
                    events,
                    total_ticks: tick,
                    loop_tick,
                    termination: Termination::LoopEnd,
                };
            }
            0xFD => {
                assert!(loop_tick.is_none(), "duplicate $FD loop start");
                loop_tick = Some(tick);
            }
            0xFE => {
                need(pos, 1, bytes);
                let n = bytes[pos];
                tick += if n == 0 { 256 } else { usize::from(n) };
                pos += 1;
            }
            0xFF => {
                assert_eq!(pos, bytes.len(), "$FF must terminate the stream");
                assert!(loop_tick.is_none(), "$FF used after $FD loop start");
                return Parsed {
                    events,
                    total_ticks: tick,
                    loop_tick,
                    termination: Termination::End,
                };
            }
            other => panic!("unknown .esf opcode {other:#04x} at byte {}", pos - 1),
        }
    }
    panic!("unterminated .esf stream");
}

fn events_with(parsed: &Parsed, opcode: u8) -> Vec<&Event> {
    parsed
        .events
        .iter()
        .filter(|e| e.opcode == opcode)
        .collect()
}

fn find_seq(haystack: &[u8], needle: &[u8]) -> bool {
    haystack.windows(needle.len()).any(|w| w == needle)
}

// ---------------------------------------------------------------------
// .eef
// ---------------------------------------------------------------------

#[test]
#[allow(clippy::too_many_lines)] // Hand-literal table for every macro framing.
fn eef_flat_single_and_both_macros_hand_literals() {
    // Flat instrument.
    assert_eq!(
        echo::export_eef(&PsgInstrument {
            volume: 5,
            macros: BTreeMap::new()
        })
        .unwrap(),
        vec![0xFE, 0x00, 0xFF]
    );
    // Volume only, non-looping: values [15,10,0] -> attenuations [0,5,15].
    let vol = |values: Vec<i16>, loop_start: Option<u16>| {
        BTreeMap::from([(MacroTarget::Volume, Macro { values, loop_start })])
    };
    assert_eq!(
        echo::export_eef(&PsgInstrument {
            volume: 9,
            macros: vol(vec![15, 10, 0], None)
        })
        .unwrap(),
        vec![0x00, 0x05, 0xFE, 0x0F, 0xFF]
    );
    // Volume only, looping from index 1.
    assert_eq!(
        echo::export_eef(&PsgInstrument {
            volume: 9,
            macros: vol(vec![15, 10, 0], Some(1))
        })
        .unwrap(),
        vec![0x00, 0xFE, 0x05, 0x0F, 0xFF]
    );
    // Arp only, non-looping: shifts [0,+1,-1,+12,-12].
    let arp = BTreeMap::from([(
        MacroTarget::Arp,
        Macro {
            values: vec![0, 1, -1, 12, -12],
            loop_start: None,
        },
    )]);
    assert_eq!(
        echo::export_eef(&PsgInstrument {
            volume: 9,
            macros: arp
        })
        .unwrap(),
        vec![0x00, 0x10, 0x80, 0x70, 0xFE, 0xE0, 0xFF]
    );
    // Both, non-looping with different lengths: the shorter volume
    // lane [15,10] (attenuation 0,5) is held at 5 for the third tick;
    // arp [0,+2,-2] -> 0x00,0x20,0x90. Ticks: 0x00, 0x25, 0x95.
    let both = BTreeMap::from([
        (
            MacroTarget::Volume,
            Macro {
                values: vec![15, 10],
                loop_start: None,
            },
        ),
        (
            MacroTarget::Arp,
            Macro {
                values: vec![0, 2, -2],
                loop_start: None,
            },
        ),
    ]);
    assert_eq!(
        echo::export_eef(&PsgInstrument {
            volume: 9,
            macros: both
        })
        .unwrap(),
        vec![0x00, 0x25, 0xFE, 0x95, 0xFF]
    );
    // Both, identical loop alignment: volume [15,0,10] loop at 1
    // (attenuation 0,15,5), arp [0,+1,0] loop at 1 (0x00,0x10,0x00).
    let both_loop = BTreeMap::from([
        (
            MacroTarget::Volume,
            Macro {
                values: vec![15, 0, 10],
                loop_start: Some(1),
            },
        ),
        (
            MacroTarget::Arp,
            Macro {
                values: vec![0, 1, 0],
                loop_start: Some(1),
            },
        ),
    ]);
    assert_eq!(
        echo::export_eef(&PsgInstrument {
            volume: 9,
            macros: both_loop
        })
        .unwrap(),
        vec![0x00, 0xFE, 0x1F, 0x05, 0xFF]
    );
    // One looping (volume [15,10] from 0) and one non-looping
    // (arp [0,+1], held): unrolled ticks 0x00, 0x15, 0x10 with the
    // loop opening at tick 1.
    let mixed = BTreeMap::from([
        (
            MacroTarget::Volume,
            Macro {
                values: vec![15, 10],
                loop_start: Some(0),
            },
        ),
        (
            MacroTarget::Arp,
            Macro {
                values: vec![0, 1],
                loop_start: None,
            },
        ),
    ]);
    assert_eq!(
        echo::export_eef(&PsgInstrument {
            volume: 9,
            macros: mixed
        })
        .unwrap(),
        vec![0x00, 0xFE, 0x15, 0x10, 0xFF]
    );
    // Every representable shift nibble.
    let all_shifts = BTreeMap::from([(
        MacroTarget::Arp,
        Macro {
            values: vec![0, 1, 2, 3, 4, 6, 8, 12, -1, -2, -3, -4, -6, -8, -12],
            loop_start: None,
        },
    )]);
    assert_eq!(
        echo::export_eef(&PsgInstrument {
            volume: 9,
            macros: all_shifts
        })
        .unwrap(),
        vec![
            0x00, 0x10, 0x20, 0x30, 0x40, 0x50, 0x60, 0x70, 0x80, 0x90, 0xA0, 0xB0, 0xC0, 0xD0,
            0xFE, 0xE0, 0xFF
        ]
    );
}

#[test]
fn eef_rejects_unsupported_macros() {
    // +5 semitones has no .eef encoding.
    let bad_arp = BTreeMap::from([(
        MacroTarget::Arp,
        Macro {
            values: vec![0, 5],
            loop_start: None,
        },
    )]);
    assert!(matches!(
        echo::export_eef(&PsgInstrument {
            volume: 9,
            macros: bad_arp
        }),
        Err(echo::Error::UnsupportedEnvelope(_))
    ));
    // Volume value above 15.
    let bad_vol = BTreeMap::from([(
        MacroTarget::Volume,
        Macro {
            values: vec![16],
            loop_start: None,
        },
    )]);
    assert!(matches!(
        echo::export_eef(&PsgInstrument {
            volume: 9,
            macros: bad_vol
        }),
        Err(echo::Error::UnsupportedEnvelope(_))
    ));
    // Pitch macro target.
    let pitch = BTreeMap::from([(
        MacroTarget::Pitch,
        Macro {
            values: vec![0],
            loop_start: None,
        },
    )]);
    assert!(matches!(
        echo::export_eef(&PsgInstrument {
            volume: 9,
            macros: pitch
        }),
        Err(echo::Error::UnsupportedEnvelope(_))
    ));
    // Noise macro target.
    let noise = BTreeMap::from([(
        MacroTarget::Noise,
        Macro {
            values: vec![0],
            loop_start: None,
        },
    )]);
    assert!(matches!(
        echo::export_eef(&PsgInstrument {
            volume: 9,
            macros: noise
        }),
        Err(echo::Error::UnsupportedEnvelope(_))
    ));
}

// ---------------------------------------------------------------------
// .ewf
// ---------------------------------------------------------------------

fn sample(rate: u32, pcm: Vec<u8>) -> Sample {
    Sample {
        rate,
        pcm,
        loop_bounds: None,
    }
}

#[test]
fn ewf_resampling_clamp_and_termination_literals() {
    let s = sample(8_000, vec![0x80, 0xC0, 0xFF, 0x40]);
    // Same rate: 0xFF clamps to 0xFE, stream ends with 0xFF.
    assert_eq!(
        echo::export_ewf(&s, 8_000).unwrap(),
        vec![0x80, 0xC0, 0xFE, 0x40, 0xFF]
    );
    // Half rate: dest_len = ceil(4*4000/8000) = 2, indices 0 and 2.
    assert_eq!(echo::export_ewf(&s, 4_000).unwrap(), vec![0x80, 0xFE, 0xFF]);
    // Double rate: dest_len = 8, indices 0,0,1,1,2,2,3,3.
    assert_eq!(
        echo::export_ewf(&s, 16_000).unwrap(),
        vec![0x80, 0x80, 0xC0, 0xC0, 0xFE, 0xFE, 0x40, 0x40, 0xFF]
    );
    // Non-integer ratio: 3 bytes at 8,000 -> 10,250 Hz gives
    // dest_len = ceil(3*10250/8000) = 4, indices floor(i*8000/10250)
    // = 0,0,1,2.
    let tiny = sample(8_000, vec![0x10, 0x20, 0xFF]);
    assert_eq!(
        echo::export_ewf(&tiny, 10_250).unwrap(),
        vec![0x10, 0x10, 0x20, 0xFE, 0xFF]
    );
}

#[test]
fn ewf_rejects_bad_rates_and_samples() {
    let s = sample(8_000, vec![0x80]);
    assert!(matches!(
        echo::export_ewf(&s, 0),
        Err(echo::Error::InvalidPcmRate)
    ));
    let empty = sample(8_000, vec![]);
    assert!(matches!(
        echo::export_ewf(&empty, 8_000),
        Err(echo::Error::UnsupportedDac(_))
    ));
    let zero_rate = sample(0, vec![0x80]);
    assert!(matches!(
        echo::export_ewf(&zero_rate, 8_000),
        Err(echo::Error::UnsupportedDac(_))
    ));
    let mut looping = sample(8_000, vec![0x80, 0x81]);
    looping.loop_bounds = Some(SampleLoop { start: 0, end: 2 });
    assert!(matches!(
        echo::export_ewf(&looping, 8_000),
        Err(echo::Error::UnsupportedDac(_))
    ));
}

// ---------------------------------------------------------------------
// .esf basics
// ---------------------------------------------------------------------

#[test]
fn fm_note_on_pan_volume_and_exact_stream() {
    // Channel 0, pitch 60 (octave 5, semitone 0): nn = 32*5+0+1 = 0xA1.
    let bundle = echo::export_song(&fm_song(0, 60), 0, ExportOptions::default()).unwrap();
    assert_eq!(
        bundle.esf,
        vec![
            0xF0, 0xC0, // FM1 center pan
            0x40, 0x00, // FM1 instrument 0
            0x20, 0x00, // FM1 attenuation 0 (volume 127)
            0x00, 0xA1, // FM1 note-on C
            0xD0, // delay 1
            0x10, // FM1 note-off
            0xD0, // trailing delay 1
            0xFF,
        ]
    );
    let parsed = parse_esf(&bundle);
    assert_eq!(parsed.total_ticks, 2);
    assert_eq!(parsed.termination, Termination::End);
    assert_eq!(parsed.loop_tick, None);
    assert_eq!(bundle.instruments.len(), 1);
    assert_eq!(bundle.instruments[0].kind, InstrumentKind::Eif);
    assert_eq!(bundle.instruments[0].index, 0);
    assert_eq!(bundle.instruments[0].source_id, Id(1));
    assert_eq!(bundle.instruments[0].bytes.len(), 29);
    // The .eif bytes are exactly patch::export_eif's output.
    let Instrument::Fm(fm) = fm_instrument() else {
        unreachable!()
    };
    assert_eq!(
        bundle.instruments[0].bytes,
        patch::export_eif(&fm).unwrap().to_vec()
    );
}

#[test]
fn fm_channels_skip_nibbles_three_and_seven() {
    // FM4 (tracker channel 3) uses nibble 4, FM5 uses 5, FM6 uses 6.
    for (channel, nibble) in [(3usize, 4u8), (4, 5), (5, 6)] {
        let bundle = echo::export_song(&fm_song(channel, 62), 0, ExportOptions::default()).unwrap();
        let parsed = parse_esf(&bundle);
        assert!(
            find_seq(&bundle.esf, &[0xF0 | nibble, 0xC0]),
            "pan ch {channel}"
        );
        assert!(
            find_seq(&bundle.esf, &[0x40 | nibble, 0x00]),
            "instrument ch {channel}"
        );
        assert!(
            find_seq(&bundle.esf, &[0x20 | nibble, 0x00]),
            "volume ch {channel}"
        );
        // Pitch 62: octave 5, semitone 2 -> nn = 160 + 4 + 1 = 165.
        assert!(
            find_seq(&bundle.esf, &[nibble, 165]),
            "note-on ch {channel} len={}",
            bundle.esf.len()
        );
        assert!(
            find_seq(&bundle.esf, &[0x10 | nibble]),
            "note-off ch {channel}"
        );
        assert_eq!(parsed.total_ticks, 2);
        // No $x3/$x7 channel opcodes anywhere (parser also enforces).
        for event in &parsed.events {
            assert_ne!(event.opcode & 0x0F, 3);
            assert_ne!(event.opcode & 0x0F, 7);
        }
    }
}

#[test]
fn fm_volume_column_emits_attenuation() {
    // Row 1 lowers the volume column to 64 while the note sustains:
    // attenuation becomes 127 - 64 = 63 emitted at tick 1.
    let played = song(
        1,
        &[(
            0,
            vec![
                trow(Note::Pitch(60), Some(Id(1)), vec![None]),
                vrow(Note::Empty, None, Some(64), vec![None]),
                trow(Note::Off, None, vec![None]),
            ],
        )],
        BTreeMap::from([(Id(1), fm_instrument())]),
        BTreeMap::new(),
    );
    let bundle = echo::export_song(&played, 0, ExportOptions::default()).unwrap();
    let parsed = parse_esf(&bundle);
    let vols = events_with(&parsed, 0x20);
    assert_eq!(vols.len(), 2);
    assert_eq!(vols[0].tick, 0);
    assert_eq!(vols[0].operands, vec![0]);
    assert_eq!(vols[1].tick, 1);
    assert_eq!(vols[1].operands, vec![63]);
    assert_eq!(parsed.total_ticks, 3);
}

#[test]
fn psg_tone_note_on_volume_and_exact_stream() {
    // PSG1, pitch 60: octave (60-36)/12 = 2, semitone 0 -> nn = 48.
    // Instrument volume 12 -> attenuation 3.
    let played = song(
        1,
        &[(
            6,
            vec![
                trow(Note::Pitch(60), Some(Id(2)), vec![None]),
                trow(Note::Off, None, vec![None]),
            ],
        )],
        BTreeMap::from([(Id(2), psg_instrument(12, BTreeMap::new()))]),
        BTreeMap::new(),
    );
    let bundle = echo::export_song(&played, 0, ExportOptions::default()).unwrap();
    assert_eq!(
        bundle.esf,
        vec![
            0x48, 0x00, // PSG1 instrument 0
            0x28, 0x03, // PSG1 attenuation 15-12
            0x08, 0x30, // PSG1 note-on
            0xD0, // delay 1
            0x18, // PSG1 note-off
            0xD0, 0xFF,
        ]
    );
    let parsed = parse_esf(&bundle);
    assert_eq!(parsed.total_ticks, 2);
    assert_eq!(bundle.instruments[0].kind, InstrumentKind::Eef);
    assert_eq!(bundle.instruments[0].bytes, vec![0xFE, 0x00, 0xFF]);
}

#[test]
fn psg_volume_macro_forces_loudest_channel_volume() {
    // A volume macro instrument is played with $28 = 0x00 so Echo's
    // envelope reproduces the macro attenuation curve.
    let macros = BTreeMap::from([(
        MacroTarget::Volume,
        Macro {
            values: vec![15, 10, 0],
            loop_start: None,
        },
    )]);
    let played = song(
        1,
        &[(
            6,
            vec![
                trow(Note::Pitch(60), Some(Id(2)), vec![None]),
                trow(Note::Off, None, vec![None]),
            ],
        )],
        BTreeMap::from([(Id(2), psg_instrument(12, macros))]),
        BTreeMap::new(),
    );
    let bundle = echo::export_song(&played, 0, ExportOptions::default()).unwrap();
    assert!(
        find_seq(&bundle.esf, &[0x28, 0x00]),
        "macro instrument loudest volume"
    );
    assert_eq!(
        bundle.instruments[0].bytes,
        vec![0x00, 0x05, 0xFE, 0x0F, 0xFF]
    );
    parse_esf(&bundle);
}

#[test]
fn psg_volume_column_changes_attenuation() {
    let played = song(
        1,
        &[(
            6,
            vec![
                trow(Note::Pitch(60), Some(Id(2)), vec![None]),
                vrow(Note::Empty, None, Some(5), vec![None]),
                trow(Note::Off, None, vec![None]),
            ],
        )],
        BTreeMap::from([(Id(2), psg_instrument(12, BTreeMap::new()))]),
        BTreeMap::new(),
    );
    let bundle = echo::export_song(&played, 0, ExportOptions::default()).unwrap();
    let parsed = parse_esf(&bundle);
    let vols = events_with(&parsed, 0x28);
    assert_eq!(vols.len(), 2);
    assert_eq!(vols[0].operands, vec![3]); // 15 - 12
    assert_eq!(vols[1].tick, 1);
    assert_eq!(vols[1].operands, vec![10]); // 15 - 5
}

#[test]
fn psg_noise_note_on_and_mid_note_mode_change() {
    // 20xx value 0x31 -> mode ((1)<<2)|(0x31>>4) = 7.
    // Row 1 changes it to 0x10 -> mode 1 via $3B without retrigger.
    let played = song(
        1,
        &[(
            9,
            vec![
                trow(Note::Pitch(60), Some(Id(2)), vec![fx(0x20, 0x31)]),
                trow(Note::Empty, None, vec![fx(0x20, 0x10)]),
                trow(Note::Off, None, vec![None]),
            ],
        )],
        BTreeMap::from([(Id(2), psg_instrument(15, BTreeMap::new()))]),
        BTreeMap::new(),
    );
    let bundle = echo::export_song(&played, 0, ExportOptions::default()).unwrap();
    let parsed = parse_esf(&bundle);
    let on = events_with(&parsed, 0x0B);
    assert_eq!(on.len(), 1);
    assert_eq!(on[0].tick, 0);
    assert_eq!(on[0].operands, vec![7]);
    let change = events_with(&parsed, 0x3B);
    assert_eq!(change.len(), 1);
    assert_eq!(change[0].tick, 1);
    assert_eq!(change[0].operands, vec![1]);
    assert!(
        find_seq(&bundle.esf, &[0x4B, 0x00]),
        "noise instrument set $48|3"
    );
    assert!(find_seq(&bundle.esf, &[0x2B, 0x00]), "noise attenuation 0");
    assert!(find_seq(&bundle.esf, &[0x1B]), "noise note-off");
    assert_eq!(parsed.total_ticks, 3);
}

// ---------------------------------------------------------------------
// Delays
// ---------------------------------------------------------------------

#[test]
fn delay_encodings_short_long_and_multi_chunk() {
    // (speed, note-off row, expected delay bytes). Patterns are capped
    // at 256 rows, so the 256/300-tick gaps use higher speeds.
    let cases: Vec<(u8, usize, Vec<u8>)> = vec![
        (1, 1, vec![0xD0]),
        (1, 16, vec![0xDF]),
        (1, 17, vec![0xFE, 17]),
        (1, 255, vec![0xFE, 0xFF]),
        (2, 128, vec![0xFE, 0x00]),
        (3, 100, vec![0xFE, 0x00, 0xFE, 44]),
    ];
    for (speed, off_row, delay) in cases {
        let mut rows = vec![Row::default(); off_row + 1];
        rows[0] = trow(Note::Pitch(60), Some(Id(1)), vec![None]);
        rows[off_row] = trow(Note::Off, None, vec![None]);
        let played = song(
            speed,
            &[(0, rows)],
            BTreeMap::from([(Id(1), fm_instrument())]),
            BTreeMap::new(),
        );
        let bundle = echo::export_song(&played, 0, ExportOptions::default()).unwrap();
        let parsed = parse_esf(&bundle);
        assert_eq!(
            parsed.total_ticks,
            (off_row + 1) * usize::from(speed),
            "off row {off_row} speed {speed}"
        );
        // The delay bytes sit between the note-on operand and the
        // note-off opcode: build the expected window around them.
        let mut window = vec![0x00u8, 0xA1];
        window.extend_from_slice(&delay);
        window.push(0x10);
        assert!(
            find_seq(&bundle.esf, &window),
            "off row {off_row}: esf {:02x?}",
            bundle.esf
        );
    }
}

// ---------------------------------------------------------------------
// Pitch writes ($30 / $38), ECxx / EDxx
// ---------------------------------------------------------------------

#[test]
fn fm_slide_emits_exact_raw_frequency_writes() {
    // Pitch 60 at speed 4; row 1 is 1xx with xx = 0x20 (32 pitch units
    // per tick). Hand-derived fm_pitch values (NTSC mclk 53,693,175):
    //   60*256     -> 0x2A84
    //   +32/tick   -> 0x2A89, 0x2A8D, 0x2A92
    // Events land at fields 5, 6, 7 (row 1 ticks 1..3).
    let played = song(
        4,
        &[(
            0,
            vec![
                trow(Note::Pitch(60), Some(Id(1)), vec![None]),
                trow(Note::Empty, None, vec![fx(0x01, 0x20)]),
                trow(Note::Off, None, vec![None]),
            ],
        )],
        BTreeMap::from([(Id(1), fm_instrument())]),
        BTreeMap::new(),
    );
    let bundle = echo::export_song(&played, 0, ExportOptions::default()).unwrap();
    let parsed = parse_esf(&bundle);
    let writes = events_with(&parsed, 0x30);
    let summary: Vec<(usize, Vec<u8>)> = writes
        .iter()
        .map(|e| (e.tick, e.operands.clone()))
        .collect();
    assert_eq!(
        summary,
        vec![
            (5, vec![0x2A, 0x89]),
            (6, vec![0x2A, 0x8D]),
            (7, vec![0x2A, 0x92]),
        ]
    );
    assert_eq!(parsed.total_ticks, 12);
}

#[test]
fn psg_arpeggio_effect_emits_exact_raw_period_writes() {
    // PSG pitch 60 (period 214 = 0x0D6) with 0x10 arpeggio at speed 3:
    // tick 1 is +1 semitone (pitch 61, period 202 = 0x0CA),
    // tick 2 returns to the base note.
    let played = song(
        3,
        &[(
            6,
            vec![
                trow(Note::Pitch(60), Some(Id(2)), vec![fx(0x00, 0x10)]),
                trow(Note::Off, None, vec![None]),
            ],
        )],
        BTreeMap::from([(Id(2), psg_instrument(12, BTreeMap::new()))]),
        BTreeMap::new(),
    );
    let bundle = echo::export_song(&played, 0, ExportOptions::default()).unwrap();
    let parsed = parse_esf(&bundle);
    let writes = events_with(&parsed, 0x38);
    let summary: Vec<(usize, Vec<u8>)> = writes
        .iter()
        .map(|e| (e.tick, e.operands.clone()))
        .collect();
    assert_eq!(
        summary,
        vec![
            (1, vec![0x0A, 0x0C]), // period 202: lo4=10, hi6=12
            (2, vec![0x06, 0x0D]), // period 214: lo4=6, hi6=13
        ]
    );
}

#[test]
fn vibrato_emits_mid_note_pitch_writes() {
    // 4xx with rate 8 (phase +128/tick) and depth 8 swings the pitch
    // offset between -128 and +127 units, forcing $38 writes on the
    // sustaining ticks.
    let played = song(
        4,
        &[(
            6,
            vec![
                trow(Note::Pitch(60), Some(Id(2)), vec![fx(0x04, 0x88)]),
                trow(Note::Off, None, vec![None]),
            ],
        )],
        BTreeMap::from([(Id(2), psg_instrument(12, BTreeMap::new()))]),
        BTreeMap::new(),
    );
    let bundle = echo::export_song(&played, 0, ExportOptions::default()).unwrap();
    let parsed = parse_esf(&bundle);
    let writes = events_with(&parsed, 0x38);
    assert!(writes.len() >= 2, "vibrato writes: {writes:?}");
    parse_esf(&bundle);
}

#[test]
fn ec_cut_and_ed_delay_ticks() {
    // ED02 delays the note-on to tick 2 of row 0 (field 2 at speed 4).
    let delayed = song(
        4,
        &[(
            0,
            vec![
                trow(Note::Pitch(60), Some(Id(1)), vec![fx(0xED, 0x02)]),
                trow(Note::Off, None, vec![None]),
            ],
        )],
        BTreeMap::from([(Id(1), fm_instrument())]),
        BTreeMap::new(),
    );
    let bundle = echo::export_song(&delayed, 0, ExportOptions::default()).unwrap();
    let parsed = parse_esf(&bundle);
    let ons = events_with(&parsed, 0x00);
    assert_eq!(ons.len(), 1);
    assert_eq!(ons[0].tick, 2);
    assert_eq!(&bundle.esf[..2], &[0xD1, 0xF0], "leading delay of 2 ticks");

    // EC02 on the note row cuts at tick 2.
    let cut = song(
        4,
        &[(
            0,
            vec![
                trow(Note::Pitch(60), Some(Id(1)), vec![fx(0xEC, 0x02)]),
                trow(Note::Empty, None, vec![None]),
            ],
        )],
        BTreeMap::from([(Id(1), fm_instrument())]),
        BTreeMap::new(),
    );
    let bundle = echo::export_song(&cut, 0, ExportOptions::default()).unwrap();
    let parsed = parse_esf(&bundle);
    let offs = events_with(&parsed, 0x10);
    assert_eq!(offs.len(), 1);
    assert_eq!(offs[0].tick, 2);
    assert_eq!(parsed.total_ticks, 8);
}

// ---------------------------------------------------------------------
// Loops
// ---------------------------------------------------------------------

#[test]
fn bxx_order_jump_loop_and_linear_end() {
    // Row 0 note, row 1 jumps back to order 0. The compiler records
    // the loop at the first repeated row-entry state (row 1, field
    // index 1 at speed 1); the stream covers 3 fields and ends $FC.
    let played = song(
        1,
        &[(
            0,
            vec![
                trow(Note::Pitch(60), Some(Id(1)), vec![None]),
                trow(Note::Empty, None, vec![fx(0x0B, 0x00)]),
            ],
        )],
        BTreeMap::from([(Id(1), fm_instrument())]),
        BTreeMap::new(),
    );
    let bundle = echo::export_song(&played, 0, ExportOptions::default()).unwrap();
    let parsed = parse_esf(&bundle);
    assert_eq!(parsed.termination, Termination::LoopEnd);
    assert_eq!(parsed.loop_tick, Some(1));
    assert_eq!(parsed.total_ticks, 3);
    assert_eq!(bundle.esf.last(), Some(&0xFC));

    // Same shape without the jump: linear $FF termination, no $FD.
    let linear = song(
        1,
        &[(
            0,
            vec![
                trow(Note::Pitch(60), Some(Id(1)), vec![None]),
                trow(Note::Off, None, vec![None]),
            ],
        )],
        BTreeMap::from([(Id(1), fm_instrument())]),
        BTreeMap::new(),
    );
    let bundle = echo::export_song(&linear, 0, ExportOptions::default()).unwrap();
    let parsed = parse_esf(&bundle);
    assert_eq!(parsed.termination, Termination::End);
    assert_eq!(parsed.loop_tick, None);
    assert_eq!(bundle.esf.last(), Some(&0xFF));
    assert!(!bundle.esf.contains(&0xFD));
}

#[test]
fn dxx_pattern_break_reaches_loop_termination() {
    // Pattern break to the next order, whose row jumps back to order
    // 0: the traversal loops and the stream must end with $FC.
    let mut played = song(
        1,
        &[(
            0,
            vec![
                trow(Note::Pitch(60), Some(Id(1)), vec![None]),
                trow(Note::Empty, None, vec![fx(0x0D, 0x00)]),
            ],
        )],
        BTreeMap::from([(Id(1), fm_instrument())]),
        BTreeMap::new(),
    );
    // Second order: a one-row pattern that jumps back to order 0.
    let mut patterns: Vec<BTreeMap<Id, Vec<Row>>> = (0..10)
        .map(|_| BTreeMap::from([(Id(0), vec![Row::default()])]))
        .collect();
    patterns[0].insert(Id(1), vec![trow(Note::Empty, None, vec![fx(0x0B, 0x00)])]);
    played.subsongs[0].patterns = patterns;
    played.subsongs[0].orders = vec![vec![Id(0); 10], {
        let mut order = vec![Id(0); 10];
        order[0] = Id(1);
        order
    }];
    let bundle = echo::export_song(&played, 0, ExportOptions::default()).unwrap();
    let parsed = parse_esf(&bundle);
    assert_eq!(parsed.termination, Termination::LoopEnd);
    assert!(parsed.loop_tick.is_some());
    assert_eq!(bundle.esf.last(), Some(&0xFC));
}

// ---------------------------------------------------------------------
// DAC / .ewf integration and U-0923
// ---------------------------------------------------------------------

fn dac_song(speed: u8, rows: Vec<Row>, sample_pcm: Vec<u8>, root: u8) -> Song {
    song(
        speed,
        &[(5, rows)],
        BTreeMap::from([
            (Id(1), fm_instrument()),
            (
                Id(3),
                Instrument::Dac(DacInstrument {
                    sample: Id(0),
                    root_note: root,
                }),
            ),
        ]),
        BTreeMap::from([(Id(0), sample(8_000, sample_pcm))]),
    )
}

fn dac_trigger_rows() -> Vec<Row> {
    vec![
        trow(Note::Pitch(48), Some(Id(3)), vec![fx(0x17, 0x01)]),
        trow(Note::Empty, None, vec![fx(0x17, 0x00)]),
        trow(Note::Pitch(50), Some(Id(1)), vec![None]),
    ]
}

#[test]
fn u0923_unresolved_rate_refused_then_explicit_rate_succeeds() {
    let mut pcm = vec![0xFFu8];
    pcm.extend((0..4_000).map(|i| u8::try_from((i * 17 + 0x40) & 0xFF).unwrap()));
    let played = dac_song(1, dac_trigger_rows(), pcm.clone(), 48);

    // Default options: a DAC sample triggers and the rate is
    // unresolved (U-0923) -- the error must say so.
    let err = echo::export_song(&played, 0, ExportOptions::default()).unwrap_err();
    assert!(matches!(err, echo::Error::UnresolvedPcmRate), "{err:?}");
    assert!(err.to_string().contains("U-0923"), "{err}");

    // An explicit rate succeeds and emits a valid .ewf plus $0C.
    let bundle = echo::export_song(
        &played,
        0,
        ExportOptions {
            ewf_pcm_rate: Some(10_250),
        },
    )
    .unwrap();
    let parsed = parse_esf(&bundle);
    let pcm_ons = events_with(&parsed, 0x0C);
    assert_eq!(pcm_ons.len(), 1);
    assert_eq!(pcm_ons[0].tick, 0);
    assert_eq!(pcm_ons[0].operands, vec![0]);
    // 1700 on row 1 stops PCM with $1C.
    let pcm_offs = events_with(&parsed, 0x1C);
    assert_eq!(pcm_offs.len(), 1);
    assert_eq!(pcm_offs[0].tick, 1);
    // FM6 is usable again on row 2 (nibble 6 note-on, pitch 50).
    let fm6_on = events_with(&parsed, 0x06);
    assert_eq!(fm6_on.len(), 1);
    assert_eq!(fm6_on[0].tick, 2);
    assert_eq!(fm6_on[0].operands, vec![32 * 4 + 2 * 2 + 1]);
    // The .ewf entry is first in the pointer list and matches a
    // standalone export_ewf of the same sample.
    assert_eq!(bundle.instruments[0].kind, InstrumentKind::Ewf);
    assert_eq!(bundle.instruments[0].source_id, Id(0));
    let standalone = echo::export_ewf(&sample(8_000, pcm), 10_250).unwrap();
    assert_eq!(bundle.instruments[0].bytes, standalone);
    assert_eq!(
        bundle.instruments[0].bytes[0], 0xFE,
        "0xFF sample clamps to 0xFE"
    );
    assert_eq!(bundle.instruments[0].bytes.last(), Some(&0xFF));
    // The FM instrument follows at index 1.
    assert_eq!(bundle.instruments[1].kind, InstrumentKind::Eif);
    assert_eq!(bundle.instruments[1].index, 1);
}

#[test]
fn dac_rejects_looping_shifted_bent_and_scaled_playback() {
    let long_pcm: Vec<u8> = (0..100_000)
        .map(|i| u8::try_from(i & 0x7F).unwrap())
        .collect();
    let rate = ExportOptions {
        ewf_pcm_rate: Some(10_250),
    };

    // Looping sample.
    let mut looping = dac_song(1, dac_trigger_rows(), long_pcm.clone(), 48);
    looping.samples.get_mut(&Id(0)).unwrap().loop_bounds = Some(SampleLoop { start: 0, end: 100 });
    assert!(matches!(
        echo::export_song(&looping, 0, rate),
        Err(echo::Error::UnsupportedDac(_))
    ));

    // Pitch-shifted trigger (note 49 against root 48).
    let shifted_rows = vec![
        trow(Note::Pitch(49), Some(Id(3)), vec![fx(0x17, 0x01)]),
        trow(Note::Empty, None, vec![fx(0x17, 0x00)]),
    ];
    let shifted = dac_song(1, shifted_rows, long_pcm.clone(), 48);
    assert!(matches!(
        echo::export_song(&shifted, 0, rate),
        Err(echo::Error::UnsupportedDac(_))
    ));

    // Pitch-bent playback: a 1xx slide on the next row while the
    // sample is still sounding (speed 2 so tick 1 modulates).
    let bent_rows = vec![
        trow(Note::Pitch(48), Some(Id(3)), vec![fx(0x17, 0x01)]),
        trow(Note::Empty, None, vec![fx(0x01, 0x10)]),
        trow(Note::Empty, None, vec![fx(0x17, 0x00)]),
    ];
    let bent = dac_song(2, bent_rows, long_pcm.clone(), 48);
    assert!(matches!(
        echo::export_song(&bent, 0, rate),
        Err(echo::Error::UnsupportedDac(_))
    ));

    // Volume-scaled trigger (volume column 64 != 127).
    let scaled_rows = vec![
        vrow(Note::Pitch(48), Some(Id(3)), Some(64), vec![fx(0x17, 0x01)]),
        trow(Note::Empty, None, vec![fx(0x17, 0x00)]),
    ];
    let scaled = dac_song(1, scaled_rows, long_pcm.clone(), 48);
    assert!(matches!(
        echo::export_song(&scaled, 0, rate),
        Err(echo::Error::UnsupportedDac(_))
    ));
}

// ---------------------------------------------------------------------
// Errors and determinism
// ---------------------------------------------------------------------

#[test]
fn export_errors_targets_rates_and_pitch_ranges() {
    // Non-MD target.
    let mut sms = fm_song(0, 60);
    sms.target = System::Sms;
    assert!(matches!(
        echo::export_song(&sms, 0, ExportOptions::default()),
        Err(echo::Error::UnsupportedTarget)
    ));
    // MD expansions.
    for expansion in [Expansion::MegaCd, Expansion::X32] {
        let mut expanded = fm_song(0, 60);
        expanded.expansion = expansion;
        assert!(matches!(
            echo::export_song(&expanded, 0, ExportOptions::default()),
            Err(echo::Error::UnsupportedTarget)
        ));
    }
    // Zero PCM rate.
    assert!(matches!(
        echo::export_song(
            &fm_song(0, 60),
            0,
            ExportOptions {
                ewf_pcm_rate: Some(0)
            }
        ),
        Err(echo::Error::InvalidPcmRate)
    ));
    // FM pitch above 95.
    assert!(matches!(
        echo::export_song(&fm_song(0, 96), 0, ExportOptions::default()),
        Err(echo::Error::PitchOutOfRange {
            channel: 0,
            pitch: 96
        })
    ));
    // PSG pitches below 36 and above 107.
    for pitch in [35u8, 108] {
        let played = song(
            1,
            &[(
                6,
                vec![
                    trow(Note::Pitch(pitch), Some(Id(2)), vec![None]),
                    trow(Note::Off, None, vec![None]),
                ],
            )],
            BTreeMap::from([(Id(2), psg_instrument(12, BTreeMap::new()))]),
            BTreeMap::new(),
        );
        assert!(
            matches!(
                echo::export_song(&played, 0, ExportOptions::default()),
                Err(echo::Error::PitchOutOfRange { channel: 6, pitch: p }) if p == pitch
            ),
            "pitch {pitch}"
        );
    }
    // Unsupported arpeggio shift inside a song (+5).
    let macros = BTreeMap::from([(
        MacroTarget::Arp,
        Macro {
            values: vec![5],
            loop_start: None,
        },
    )]);
    let played = song(
        1,
        &[(
            6,
            vec![
                trow(Note::Pitch(60), Some(Id(2)), vec![None]),
                trow(Note::Off, None, vec![None]),
            ],
        )],
        BTreeMap::from([(Id(2), psg_instrument(12, macros))]),
        BTreeMap::new(),
    );
    assert!(matches!(
        echo::export_song(&played, 0, ExportOptions::default()),
        Err(echo::Error::UnsupportedEnvelope(_))
    ));
}

fn bundle_digest(bundle: &EchoBundle) -> String {
    let mut hasher = Sha256::new();
    hasher.update(&bundle.esf);
    for entry in &bundle.instruments {
        hasher.update([entry.index]);
        hasher.update(entry.source_id.0.to_le_bytes());
        hasher.update(entry.kind.extension().as_bytes());
        hasher.update(&entry.bytes);
    }
    format!("{:x}", hasher.finalize())
}

#[test]
fn deterministic_bundle_digest() {
    let played = song(
        2,
        &[
            (
                0,
                vec![
                    trow(Note::Pitch(60), Some(Id(1)), vec![None]),
                    trow(Note::Off, None, vec![None]),
                ],
            ),
            (
                6,
                vec![
                    trow(Note::Pitch(57), Some(Id(2)), vec![None]),
                    trow(Note::Off, None, vec![None]),
                ],
            ),
        ],
        BTreeMap::from([
            (Id(1), fm_instrument()),
            (Id(2), psg_instrument(12, BTreeMap::new())),
        ]),
        BTreeMap::new(),
    );
    let first = echo::export_song(&played, 0, ExportOptions::default()).unwrap();
    let second = echo::export_song(&played, 0, ExportOptions::default()).unwrap();
    assert_eq!(first, second);
    assert_eq!(
        bundle_digest(&first),
        "44993c919471036a75f3a1d5649fdeb0fd3fee1663b924abf650a61c3acdf986"
    );
}

#[test]
fn loop_resets_suppression_state_for_second_iteration() {
    // Intro (order 0): FM1 plays Id(1) at vol 127 (att 0), then EC00 cut
    // (silences Echo without `$20`, resetting `Voice.levels` to 127).
    // Loop body (order 1): row 0 plays Id(1) at vol 127; row 1 plays vol 40
    // (att 87); row 2 cuts via EC00 while restoring row volume to 127 and
    // jumps back to order 1 (`B01`). `$FD..$FC` must re-emit patch/pan/attenuation
    // 0 after `$FD` so pass 2 does not inherit att 87 from row 1.
    let mut s = song(
        1,
        &[(
            0,
            vec![
                vrow(Note::Pitch(60), Some(Id(1)), Some(127), vec![None]),
                trow(Note::Empty, None, vec![fx(0xEC, 0x00)]),
            ],
        )],
        BTreeMap::from([(Id(1), fm_instrument())]),
        BTreeMap::new(),
    );
    let mut order1_patterns: Vec<BTreeMap<Id, Vec<Row>>> = s.subsongs[0].patterns.clone();
    order1_patterns[0].insert(
        Id(1),
        vec![
            vrow(Note::Pitch(60), Some(Id(1)), Some(127), vec![None]),
            vrow(Note::Pitch(60), Some(Id(1)), Some(40), vec![None]),
            vrow(
                Note::Empty,
                None,
                Some(127),
                vec![fx(0xEC, 0x00), fx(0x0B, 0x01)],
            ),
        ],
    );
    s.subsongs[0].patterns = order1_patterns;
    let mut order1 = vec![Id(0); 10];
    order1[0] = Id(1);
    s.subsongs[0].orders.push(order1);

    let bundle = echo::export_song(&s, 0, ExportOptions::default()).unwrap();
    let parsed = parse_esf(&bundle);
    assert_eq!(parsed.termination, Termination::LoopEnd);
    let loop_tick = parsed.loop_tick.expect("loop tick present");
    assert_eq!(loop_tick, 2);

    // Simulate intro + pass 1 + pass 2 tracking Echo channel 0 attenuation.
    let mut simulated_att: Option<u8> = None;
    let mut simulated_patch: Option<u8> = None;
    let mut pass2_loop_head_att: Option<u8> = None;
    let mut pass2_loop_head_patch: Option<u8> = None;
    let intro: Vec<&Event> = parsed
        .events
        .iter()
        .filter(|e| e.tick < loop_tick)
        .collect();
    let body: Vec<&Event> = parsed
        .events
        .iter()
        .filter(|e| e.tick >= loop_tick)
        .collect();
    let loop_head_tick = loop_tick;
    for (pass, slice) in [(0usize, &intro), (1, &body), (2, &body)] {
        for ev in slice {
            match ev.opcode {
                0x40 => simulated_patch = Some(ev.operands[0]),
                0x20 => simulated_att = Some(ev.operands[0]),
                0x00 if pass == 2 && ev.tick == loop_head_tick => {
                    pass2_loop_head_att = simulated_att;
                    pass2_loop_head_patch = simulated_patch;
                }
                _ => {}
            }
        }
    }
    assert_eq!(pass2_loop_head_patch, Some(0));
    assert_eq!(pass2_loop_head_att, Some(0x00));
    assert!(
        body.iter()
            .any(|e| e.tick == loop_head_tick && e.opcode == 0xF0),
        "loop head must re-emit FM pan after $FD: {body:?}"
    );
}

#[test]
fn retrigger_emits_raw_pitch_when_macro_or_vibrato_shifts_attack() {
    // FM1 with +2 semitone Arp macro on step 0 playing C-4 (48) at speed 2:
    // tick 0 must emit `$00 <C-4 nn>` immediately followed by `$30` for D-4
    // (50, NTSC F-num 723 = 0x02D3 -> 0x22D3), and tick 1 must not re-emit `$30`.
    let Instrument::Fm(mut fm) = fm_instrument() else {
        unreachable!();
    };
    fm.macros.insert(
        MacroTarget::Arp,
        Macro {
            values: vec![2],
            loop_start: None,
        },
    );
    let fm_song_macro = song(
        2,
        &[(
            0,
            vec![
                trow(Note::Pitch(48), Some(Id(1)), vec![None]),
                trow(Note::Off, None, vec![None]),
            ],
        )],
        BTreeMap::from([(Id(1), Instrument::Fm(fm))]),
        BTreeMap::new(),
    );
    let fm_bundle = echo::export_song(&fm_song_macro, 0, ExportOptions::default()).unwrap();
    let fm_parsed = parse_esf(&fm_bundle);
    let fm_raw = events_with(&fm_parsed, 0x30);
    assert_eq!(fm_raw.len(), 1, "fm raw writes: {fm_raw:?}");
    assert_eq!(fm_raw[0].tick, 0);
    // D-4 (pitch 50 = block 4, fnum 723 = 0x02D3 -> 0x22D3) at NTSC 53,693,175 Hz.
    assert_eq!(fm_raw[0].operands, vec![0x22, 0xD3]);

    // PSG1 playing C-4 (48) with 442 vibrato on row 0: tick 0 triangle = -128
    // shifts pitch by -32 units, so `$38` must emit right on attack tick 0.
    let psg_vib = song(
        2,
        &[(
            6,
            vec![
                trow(Note::Pitch(48), Some(Id(2)), vec![fx(0x04, 0x42)]),
                trow(Note::Off, None, vec![None]),
            ],
        )],
        BTreeMap::from([(Id(2), psg_instrument(12, BTreeMap::new()))]),
        BTreeMap::new(),
    );
    let psg_bundle = echo::export_song(&psg_vib, 0, ExportOptions::default()).unwrap();
    let psg_parsed = parse_esf(&psg_bundle);
    let psg_raw = events_with(&psg_parsed, 0x38);
    assert!(
        psg_raw.iter().any(|e| e.tick == 0),
        "expected attack-tick $38 write for tick-0 vibrato offset: {psg_raw:?}"
    );
}

#[test]
fn pal_profile_exports_and_too_many_instruments_display() {
    let mut pal = fm_song(0, 60);
    pal.render_profile = RenderProfile::Pal;
    let bundle = echo::export_song(&pal, 0, ExportOptions::default()).unwrap();
    let parsed = parse_esf(&bundle);
    assert_eq!(parsed.termination, Termination::End);
    assert_eq!(parsed.total_ticks, 2);
    assert!(echo::Error::TooManyInstruments.to_string().contains("256"));
}
