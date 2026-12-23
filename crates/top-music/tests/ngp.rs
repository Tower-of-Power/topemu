// SPDX-License-Identifier: MPL-2.0
//! Neo Geo Pocket T6W28 + direct DAC music target: model, compiler, renderer and shared-RAM export.

use std::collections::BTreeMap;

use top_music::{
    DacInstrument, ENGINE, Effect, Expansion, Id, Instrument, Macro, MacroTarget, Note,
    PsgInstrument, RenderProfile, Row, SCHEMA, Sample, SampleLoop, Song, Subsong, System,
    compiler::{
        self,
        ngp::{self, FIRST_TICK, MAX_WRITES, SLOT_TICKS, tone_period},
    },
    format,
    midi::{self, ImportOptions},
    render::{Channel, MdChannel, Options, Renderer},
    rom::{self, ngp as ngp_rom},
    vgm,
};
use top_sound_rig::{
    EventLog, TimedWrite,
    ngp::{FIELD_TICKS, NgpRig, NgpWrite, Port, TICKS_PER_SECOND},
};

const A4: u8 = 57;

fn scratch() -> tempfile::TempDir {
    tempfile::tempdir_in(env!("CARGO_TARGET_TMPDIR")).unwrap()
}

fn psg(volume: u8) -> Instrument {
    Instrument::Psg(PsgInstrument {
        volume,
        macros: BTreeMap::new(),
    })
}

fn dac(sample: u8) -> Instrument {
    Instrument::Dac(DacInstrument {
        sample: Id(sample),
        root_note: 48,
    })
}

fn row(note: Note, instrument: Option<u8>, volume: Option<u8>, effect: Option<(u8, u8)>) -> Row {
    Row {
        note,
        instrument: instrument.map(Id),
        volume,
        effects: vec![effect.map(|(command, value)| Effect { command, value })],
    }
}

fn song(speed: u8, channels: [Vec<Row>; 6], samples: BTreeMap<Id, Sample>) -> Song {
    let patterns = channels
        .into_iter()
        .map(|rows| BTreeMap::from([(Id(0), rows)]))
        .collect();
    let mut instruments = BTreeMap::from([(Id(0), psg(14))]);
    if samples.contains_key(&Id(0)) {
        instruments.insert(Id(1), dac(0));
    }
    Song {
        version: SCHEMA,
        engine: ENGINE,
        render_profile: RenderProfile::NgpV1,
        target: System::Ngp,
        expansion: Expansion::None,
        pwm_rate: None,
        instruments,
        samples,
        subsongs: vec![Subsong {
            speed,
            grooves: BTreeMap::new(),
            orders: vec![vec![Id(0); 6]],
            patterns,
        }],
        ext: toml::Table::new(),
    }
}

fn sample(rate: u32, pcm: Vec<u8>, loop_bounds: Option<SampleLoop>) -> Sample {
    Sample {
        rate,
        pcm,
        loop_bounds,
    }
}

fn replay_fields(fields: &[Vec<NgpWrite>]) -> Vec<[i16; 2]> {
    let mut events = Vec::new();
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
    let log = EventLog::new(events).unwrap();
    let mut rig = NgpRig::new(&log);
    let mut pcm = Vec::new();
    rig.render_until(fields.len() as u64 * FIELD_TICKS, |_, frame| {
        pcm.push(frame);
    });
    pcm
}

#[test]
fn model_defines_six_channels_single_profile_and_instrument_compatibility() {
    assert_eq!(
        System::Ngp.channel_names(),
        ["Tone 1", "Tone 2", "Tone 3", "Noise", "DAC L", "DAC R"]
    );
    assert_eq!(RenderProfile::NgpV1.as_str(), "ngp-v1");
    assert!(RenderProfile::NgpV1.is_ngp());
    assert!(RenderProfile::NgpV1.matches_target(System::Ngp));
    assert!(!RenderProfile::NgpV1.matches_target(System::Md));
    assert!(!RenderProfile::Ntsc.matches_target(System::Ngp));
    assert_eq!(RenderProfile::NgpV1.tick_hz(), TICKS_PER_SECOND);
    assert_eq!(RenderProfile::NgpV1.field_ticks(), FIELD_TICKS);
    assert!(!RenderProfile::NgpV1.is_pal());

    let p = psg(12);
    let d = dac(0);
    for ch in 0..4 {
        assert!(System::Ngp.compatible(&p, ch));
        assert!(!System::Ngp.compatible(&d, ch));
        assert_eq!(System::Ngp.volume_max(ch), 15);
    }
    for ch in 4..6 {
        assert!(!System::Ngp.compatible(&p, ch));
        assert!(System::Ngp.compatible(&d, ch));
        assert_eq!(System::Ngp.volume_max(ch), 15);
    }
    assert!(!System::Ngp.compatible(&p, 6));
    assert!(!System::Ngp.compatible(&d, 6));
}

#[test]
fn tone_period_uses_t6w28_n_plus_one_visit_rule_and_clamps_to_10_bits() {
    // 96_000 / 440 = 218.18 -> N + 1 = 218 -> period 217.
    assert_eq!(tone_period(i32::from(A4) * 256), 217);
    // An octave higher halves (N + 1): 96_000 / 880 = 109.09 -> period 108.
    assert_eq!(tone_period(i32::from(A4 + 12) * 256), 108);
    // The highest pattern note, B-9, is still in range: 96_000 / 15_804 = 6.07 -> period 5.
    assert_eq!(tone_period(119 * 256), 5);
    // Very low notes clamp at 1023. Songs stop at B-9, so only a direct call reaches the
    // clamp at 0, above 64 kHz.
    assert_eq!(tone_period(0), 1023);
    assert_eq!(tone_period(144 * 256), 0);
}

#[test]
fn compiler_emits_t6w28_stereo_pan_dedicated_rate3_noise_and_exclusive_dac_source() {
    // Tone 3 and Noise rate 3 coexist without conflict because the T6W28 has a
    // dedicated right-port noise period (selection 4).
    let pcm = vec![20, 60, 120, 180, 240, 160, 80, 40];
    let mut s = song(
        2,
        [
            vec![
                row(Note::Pitch(A4), Some(0), None, Some((0x21, 2))), // left only
                row(Note::Off, None, None, None),
                Row::default(),
            ],
            vec![
                row(Note::Pitch(A4 + 7), Some(0), Some(10), Some((0x21, 1))), // right only
                row(Note::Off, None, None, None),
                Row::default(),
            ],
            vec![
                row(Note::Pitch(48), Some(0), None, None),
                row(Note::Off, None, None, None),
                Row::default(),
            ],
            vec![
                row(Note::Pitch(60), Some(0), Some(12), Some((0x20, 0x31))), // rate 3, white
                row(Note::Off, None, None, None),
                Row::default(),
            ],
            vec![
                Row::default(),
                Row::default(),
                row(Note::Pitch(48), Some(1), None, None),
            ],
            vec![
                Row::default(),
                Row::default(),
                row(Note::Pitch(48), Some(1), None, None),
            ],
        ],
        BTreeMap::from([(Id(0), sample(2000, pcm, None))]),
    );
    let compiled = ngp::compile(&s, 0, compiler::Options::default()).unwrap();
    assert_eq!(compiled.fields.len(), 6);

    // Field 0: PSG selected ($55), Tone 1 left-only (atten L=1, R stays 15),
    // Tone 2 right-only (atten R=5, L stays 15), Tone 3 on Port::Left sel 4,
    // Noise control $E7 on Port::Right and dedicated rate-3 period on Port::Right sel 4.
    let f0 = &compiled.fields[0];
    assert_eq!(f0[0], NgpWrite::Source(0x55));
    assert!(f0.contains(&NgpWrite::Psg {
        port: Port::Left,
        byte: 0x91, // Tone 1 left atten = 15 - 14 = 1
    }));
    assert!(!f0.contains(&NgpWrite::Psg {
        port: Port::Right,
        byte: 0x91,
    }));
    assert!(f0.contains(&NgpWrite::Psg {
        port: Port::Right,
        byte: 0xB5, // Tone 2 right atten = 15 - 10 = 5
    }));
    assert!(!f0.contains(&NgpWrite::Psg {
        port: Port::Left,
        byte: 0xB5,
    }));
    assert!(f0.contains(&NgpWrite::Psg {
        port: Port::Right,
        byte: 0xE7, // white (4) | rate 3 (3)
    }));
    let noise_p = tone_period(60 * 256);
    assert!(f0.contains(&NgpWrite::Psg {
        port: Port::Right,
        byte: 0xC0 | u8::try_from(noise_p & 15).unwrap(),
    }));

    // Field 2 (row 1, tick 0): the last PSG voice stops -> source returns to $AA.
    // Field 4 (row 2, tick 0): the source is already $AA, so DAC L and DAC R only
    // receive interleaved DAC writes.
    let source = |fields: &[Vec<NgpWrite>], field: usize| {
        fields[field].iter().find_map(|write| match write {
            NgpWrite::Source(byte) => Some(*byte),
            _ => None,
        })
    };
    assert_eq!(source(&compiled.fields, 2), Some(0xAA));
    assert_eq!(source(&compiled.fields, 4), None);
    let f4 = &compiled.fields[4];
    assert!(f4.iter().any(|w| matches!(
        w,
        NgpWrite::Dac {
            port: Port::Left,
            ..
        }
    )));
    assert!(f4.iter().any(|w| matches!(
        w,
        NgpWrite::Dac {
            port: Port::Right,
            ..
        }
    )));

    // With Tone 3 still held, the DACs take the source from the PSG in field 4.
    s.subsongs[0].patterns[2].get_mut(&Id(0)).unwrap()[1] = Row::default();
    let held = ngp::compile(&s, 0, compiler::Options::default()).unwrap();
    assert_eq!(source(&held.fields, 2), None);
    assert_eq!(source(&held.fields, 4), Some(0xAA));
}

#[test]
fn dual_dacs_interleave_within_budget_and_excess_rate_returns_budget_error() {
    let pcm: Vec<u8> = (1..=200u8).collect();
    // 2,400 Hz -> 40 bytes/side/field -> 80 writes <= MAX_WRITES (96).
    let in_budget = song(
        1,
        [
            vec![Row::default(); 2],
            vec![Row::default(); 2],
            vec![Row::default(); 2],
            vec![Row::default(); 2],
            vec![
                row(Note::Pitch(48), Some(1), None, None),
                row(Note::Off, None, None, None),
            ],
            vec![
                row(Note::Pitch(48), Some(1), None, None),
                row(Note::Off, None, None, None),
            ],
        ],
        BTreeMap::from([(
            Id(0),
            sample(2400, pcm, Some(SampleLoop { start: 0, end: 200 })),
        )]),
    );
    let compiled = ngp::compile(&in_budget, 0, compiler::Options::default()).unwrap();
    assert!(compiled.fields[0].len() <= MAX_WRITES);
    let left = compiled.fields[0]
        .iter()
        .filter(|w| {
            matches!(
                w,
                NgpWrite::Dac {
                    port: Port::Left,
                    ..
                }
            )
        })
        .count();
    let right = compiled.fields[0]
        .iter()
        .filter(|w| {
            matches!(
                w,
                NgpWrite::Dac {
                    port: Port::Right,
                    ..
                }
            )
        })
        .count();
    assert_eq!(left, 40);
    assert_eq!(right, 40);
    // Releasing both DACs clears both holds to zero.
    assert!(compiled.fields[1].contains(&NgpWrite::Dac {
        port: Port::Left,
        code: 0,
    }));
    assert!(compiled.fields[1].contains(&NgpWrite::Dac {
        port: Port::Right,
        code: 0,
    }));

    // 8,000 Hz stereo -> 133 bytes/side/field -> exceeds MAX_WRITES and must report Budget.
    let mut over_budget = in_budget;
    over_budget.samples.get_mut(&Id(0)).unwrap().rate = 8000;
    let err = ngp::compile(&over_budget, 0, compiler::Options::default()).unwrap_err();
    assert!(
        matches!(
            err,
            compiler::Error::Budget {
                limit: compiler::Limit::PlainSlots,
                available: MAX_WRITES,
                required,
                ..
            } if required > MAX_WRITES
        ),
        "expected PlainSlots budget error, got {err}"
    );
}

#[test]
fn export_round_trip_preserves_writes_loop_long_idle_runs_and_48khz_pcm() {
    let fixture = format::read_song(include_str!("fixtures/ngp.topsong")).unwrap();
    let compiled = ngp::compile(&fixture, 0, compiler::Options::default()).unwrap();
    let image = rom::export(&fixture, 0, None).unwrap();
    assert!(image.len() > ngp_rom::image_offset());
    assert!(image.len() - ngp_rom::image_offset() <= top_ngp::sound::EXPORT_RAM);
    let (decoded_fields, decoded_loop) = ngp_rom::read_stream(&image).unwrap();
    assert_eq!(decoded_fields, compiled.fields);
    assert_eq!(decoded_loop, compiled.loop_field);
    assert_eq!(ngp_rom::read_fields(&image).unwrap(), compiled.fields);

    // Replaying the decoded export stream through NgpRig produces identical 48 kHz stereo PCM
    // to top-music's Renderer.
    let rendered = Renderer::new(&fixture, 0, Options::default())
        .unwrap()
        .render(None)
        .unwrap();
    assert_eq!(replay_fields(&decoded_fields), rendered);
    assert!(rendered.iter().any(|frame| frame[0] != 0 || frame[1] != 0));

    // A looping song with > 130 consecutive idle fields verifies IDLE_MAX (0x7D) chunking
    // never collides with JUMP ($FE) or STOP ($FF).
    let mut idle_rows = vec![Row::default(); 20];
    idle_rows[0] = row(Note::Pitch(A4), Some(0), None, None);
    idle_rows[19] = row(Note::Empty, None, None, Some((0xB, 0)));
    let looping = song(
        8,
        [
            idle_rows,
            vec![Row::default(); 20],
            vec![Row::default(); 20],
            vec![Row::default(); 20],
            vec![Row::default(); 20],
            vec![Row::default(); 20],
        ],
        BTreeMap::new(),
    );
    let compiled_loop = ngp::compile(&looping, 0, compiler::Options::default()).unwrap();
    assert!(compiled_loop.loop_field.is_some());
    assert!(compiled_loop.fields.len() > 140);
    let loop_image = rom::export(&looping, 0, None).unwrap();
    let (fields, loop_field) = ngp_rom::read_stream(&loop_image).unwrap();
    assert_eq!(fields, compiled_loop.fields);
    assert_eq!(loop_field, compiled_loop.loop_field);
}

#[test]
fn unsupported_exports_and_capacity_limits_report_typed_errors() {
    let fixture = format::read_song(include_str!("fixtures/ngp.topsong")).unwrap();
    assert!(matches!(
        rom::export(&fixture, 0, Some(RenderProfile::Pal)),
        Err(rom::Error::NgpRegion)
    ));
    assert!(matches!(
        rom::package::export(&fixture, 0, None, compiler::Options::default()),
        Err(rom::Error::NgpPackage)
    ));
    assert!(matches!(
        vgm::export(&fixture, 0, vgm::Format::Vgm),
        Err(vgm::Error::NgpUnsupported)
    ));
    let renderer = Renderer::new(&fixture, 0, Options::default()).unwrap();
    assert!(matches!(
        renderer.render_source(Some(Channel::Md(MdChannel::Psg1))),
        Err(top_music::render::Error::Stem)
    ));

    // A stream that fits the per-field budget (2,500 Hz = 41 bytes/field) but needs more
    // than EXPORT_RAM bytes in total fails with NgpCapacity.
    let pcm: Vec<u8> = (1..=255u8).cycle().take(4096).collect();
    let mut rows = vec![Row::default(); 40];
    rows[0] = row(Note::Pitch(48), Some(1), None, None);
    let huge = song(
        4,
        [
            vec![Row::default(); 40],
            vec![Row::default(); 40],
            vec![Row::default(); 40],
            vec![Row::default(); 40],
            rows,
            vec![Row::default(); 40],
        ],
        BTreeMap::from([(Id(0), sample(2500, pcm, None))]),
    );
    assert!(matches!(
        rom::export(&huge, 0, None),
        Err(rom::Error::NgpCapacity { .. })
    ));
}

#[test]
fn schema_six_round_trips_rejects_older_ngp_and_validates_effects() {
    let fixture = format::read_song(include_str!("fixtures/ngp.topsong")).unwrap();
    let dir = scratch();
    let path = dir.path().join("pocket.topsong");
    format::save_song(&path, &fixture).unwrap();
    assert_eq!(format::load_song(&path).unwrap(), fixture);
    let text = std::fs::read_to_string(&path).unwrap();
    let version_line = format!("version = {SCHEMA}");
    for needle in [
        version_line.as_str(),
        "target = \"ngp\"",
        "render_profile = \"ngp-v1\"",
    ] {
        assert!(text.contains(needle), "{needle}\n{text}");
    }
    let error = format::read_song(&text.replace(&version_line, "version = 5")).unwrap_err();
    assert!(
        error
            .to_string()
            .contains("Neo Geo Pocket requires schema 6"),
        "{error}"
    );
    // Schema 5 A2600 fixture migrates cleanly to schema 6.
    let migrated = format::read_song(include_str!("fixtures/a2600.topsong")).unwrap();
    assert_eq!(migrated.version, SCHEMA);
    assert_eq!(migrated.target, System::A2600);

    // Invalid effects per channel are rejected.
    for (channel, command, value) in [
        (0usize, 0x10u8, 0u8),
        (0, 0x20, 0x01),
        (3, 0x20, 0x40),
        (0, 0x21, 4),
        (4, 0x21, 1),
        (4, 1, 4),
    ] {
        let mut bad = fixture.clone();
        bad.subsongs[0].patterns[channel].get_mut(&Id(0)).unwrap()[0].effects =
            vec![Some(Effect { command, value })];
        assert!(
            format::validate_song(&bad).is_err(),
            "channel {channel} effect {command:02X}={value} must fail validation"
        );
    }

    // Volume macro on a PSG instrument modulates attenuation across ticks.
    let mut with_macro = song(
        3,
        [
            vec![row(Note::Pitch(A4), Some(0), None, None)],
            vec![Row::default()],
            vec![Row::default()],
            vec![Row::default()],
            vec![Row::default()],
            vec![Row::default()],
        ],
        BTreeMap::new(),
    );
    with_macro.instruments.insert(
        Id(0),
        Instrument::Psg(PsgInstrument {
            volume: 15,
            macros: BTreeMap::from([(
                MacroTarget::Volume,
                Macro {
                    values: vec![15, 10, 5],
                    loop_start: None,
                },
            )]),
        }),
    );
    let compiled = ngp::compile(&with_macro, 0, compiler::Options::default()).unwrap();
    assert!(compiled.fields[1].contains(&NgpWrite::Psg {
        port: Port::Left,
        byte: 0x95, // 15 - 10
    }));
    assert!(compiled.fields[2].contains(&NgpWrite::Psg {
        port: Port::Right,
        byte: 0x9A, // 15 - 5
    }));
}

#[test]
fn midi_import_targets_ngp_psg_channels_and_compiles() {
    // Minimal format-0 SMF with one C-4 note.
    let smf = [
        b'M', b'T', b'h', b'd', 0, 0, 0, 6, 0, 0, 0, 1, 0, 96, b'M', b'T', b'r', b'k', 0, 0, 0, 12,
        0, 0x90, 60, 100, 96, 0x80, 60, 0, 0, 0xFF, 0x2F, 0,
    ];
    let imported = midi::import_smf(
        &smf,
        ImportOptions {
            target: System::Ngp,
            render_profile: RenderProfile::NgpV1,
            ..ImportOptions::default()
        },
    )
    .unwrap();
    assert_eq!(imported.song.target, System::Ngp);
    assert_eq!(imported.song.render_profile, RenderProfile::NgpV1);
    format::validate_song(&imported.song).unwrap();
    ngp::compile(&imported.song, 0, compiler::Options::default()).unwrap();
}
