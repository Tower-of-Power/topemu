// SPDX-License-Identifier: MPL-2.0
//! Atari Lynx (Mikey 4-channel LFSR) schema, compiler, renderer, ROM, VGM and MIDI tests.

use std::collections::BTreeMap;

use top_music::{
    ENGINE, Effect, Expansion, Id, Instrument, LynxInstrument, Macro, MacroTarget, Note,
    PsgInstrument, RenderProfile, Row, SCHEMA, Song, Subsong, System,
    compiler::{self, lynx},
    format,
    midi::{self, ExportOptions, ImportOptions},
    render::{Channel, LynxChannel, Options, Renderer},
    rom, vgm,
};
use top_sound_rig::lynx::{Board, FIELD_TICKS, LynxWrite, MPAN, TICKS_PER_SECOND};

const FIXTURE: &str = include_str!("fixtures/lynx.topsong");

fn lynx_inst(feedback: u16, shift_init: u16, integrate: bool, volume: u8, pan: u8) -> Instrument {
    Instrument::Lynx(LynxInstrument {
        feedback,
        shift_init,
        integrate,
        volume,
        pan,
        macros: BTreeMap::new(),
    })
}

fn note(pitch: u8, inst: u8) -> Row {
    Row {
        note: Note::Pitch(pitch),
        instrument: Some(Id(inst)),
        volume: None,
        effects: vec![None],
    }
}

fn off(effect: Option<Effect>) -> Row {
    Row {
        note: Note::Off,
        effects: vec![effect],
        ..Row::default()
    }
}

fn simple(profile: RenderProfile, looping: bool) -> Song {
    let jump = looping.then_some(Effect {
        command: 0xb,
        value: 0,
    });
    Song {
        version: SCHEMA,
        engine: ENGINE,
        render_profile: profile,
        target: System::Lynx,
        expansion: Expansion::None,
        pwm_rate: None,
        instruments: BTreeMap::from([
            (Id(0), lynx_inst(0x001, 0x000, false, 96, 0xf4)),
            (Id(1), lynx_inst(0x003, 0x000, false, 80, 0x4f)),
            (Id(2), lynx_inst(0x008, 0x000, true, 30, 0xff)),
            (Id(3), lynx_inst(0x181, 0x001, false, 64, 0xff)),
        ]),
        samples: BTreeMap::new(),
        ext: BTreeMap::new().into_iter().collect(),
        subsongs: vec![Subsong {
            speed: 2,
            grooves: BTreeMap::new(),
            orders: vec![vec![Id(0); 4]],
            patterns: vec![
                BTreeMap::from([(
                    Id(0),
                    vec![note(57, 0), Row::default(), note(64, 0), off(jump)],
                )]),
                BTreeMap::from([(
                    Id(0),
                    vec![Row::default(), note(48, 1), Row::default(), off(None)],
                )]),
                BTreeMap::from([(
                    Id(0),
                    vec![note(36, 2), Row::default(), note(43, 2), off(None)],
                )]),
                BTreeMap::from([(
                    Id(0),
                    vec![Row::default(), Row::default(), note(60, 3), off(None)],
                )]),
            ],
        }],
    }
}

#[test]
fn target_profiles_channels_and_compatibility() {
    assert_eq!(
        System::Lynx.channel_names(),
        ["AUD0", "AUD1", "AUD2", "AUD3"]
    );
    assert_eq!(RenderProfile::Lynx1V1.as_str(), "lynx1-v1");
    assert_eq!(RenderProfile::Lynx2V1.as_str(), "lynx2-v1");
    assert!(RenderProfile::Lynx1V1.is_lynx());
    assert!(RenderProfile::Lynx2V1.is_lynx());
    assert_eq!(RenderProfile::Lynx1V1.lynx_board(), Some(Board::LynxI));
    assert_eq!(RenderProfile::Lynx2V1.lynx_board(), Some(Board::LynxII));
    assert!(RenderProfile::Lynx1V1.matches_target(System::Lynx));
    assert!(RenderProfile::Lynx2V1.matches_target(System::Lynx));
    assert!(!RenderProfile::Lynx2V1.matches_target(System::Md));
    assert!(!RenderProfile::Ntsc.matches_target(System::Lynx));
    assert_eq!(RenderProfile::Lynx2V1.tick_hz(), TICKS_PER_SECOND);
    assert_eq!(RenderProfile::Lynx2V1.field_ticks(), FIELD_TICKS);

    let inst = lynx_inst(0x001, 0, false, 96, 0xff);
    let psg = Instrument::Psg(PsgInstrument {
        volume: 12,
        macros: BTreeMap::new(),
    });
    for ch in 0..4 {
        assert!(System::Lynx.compatible(&inst, ch));
        assert!(!System::Lynx.compatible(&psg, ch));
        assert_eq!(System::Lynx.volume_max(ch), 127);
    }
    assert!(!System::Lynx.compatible(&inst, 4));
}

#[test]
fn tuning_cycle_detection_and_ultrasonic_safety() {
    assert_eq!(lynx::lfsr_cycle_shifts(0x001, 0), 2);
    assert_eq!(lynx::lfsr_cycle_shifts(0x003, 0), 3);
    assert_eq!(lynx::lfsr_cycle_shifts(0x002, 0), 4);
    assert_eq!(lynx::lfsr_cycle_shifts(0x008, 0), 8);
    // Long noise cycle falls back to 2 shifts so pitch smoothly controls shift rate.
    assert_eq!(lynx::lfsr_cycle_shifts(0x181, 1), 2);

    // A-4 (440 Hz) on 50% square wave: 16 MHz / (128 * 142 * 2) = 440.14 Hz.
    let a4 = lynx::tuning(0x001, 0, 57 * 256);
    assert_eq!(a4.prescaler, 3);
    assert_eq!(a4.backup, 141);

    // Highest tracker note must never produce a < 32-tick ultrasonic borrow period.
    for pitch in [0, 12 * 256, 57 * 256, 96 * 256, 119 * 256] {
        let tuned = lynx::tuning(0x001, 0, pitch);
        let period = (16u32 << tuned.prescaler) * (u32::from(tuned.backup) + 1);
        assert!(
            period >= 32,
            "pitch {pitch} produced ultrasonic period {period}"
        );
    }
}

#[test]
fn schema_eight_round_trips_and_rejects_older_lynx() {
    let fixture = format::read_song(FIXTURE).unwrap();
    assert_eq!(fixture.version, SCHEMA);
    assert_eq!(fixture.target, System::Lynx);
    assert_eq!(fixture.render_profile, RenderProfile::Lynx2V1);

    let serialized = toml::to_string_pretty(&fixture).unwrap();
    let reparsed = format::read_song(&serialized).unwrap();
    assert_eq!(reparsed, fixture);

    let version_line = format!("version = {SCHEMA}");
    let downgraded = serialized.replace(&version_line, "version = 7");
    let err = format::read_song(&downgraded).unwrap_err();
    assert!(
        err.to_string().contains("Atari Lynx requires schema 8"),
        "{err}"
    );

    // Out-of-range Lynx instrument fields fail validation.
    let mut bad = fixture.clone();
    bad.instruments.insert(
        Id(0),
        Instrument::Lynx(LynxInstrument {
            feedback: 512,
            shift_init: 0,
            integrate: false,
            volume: 64,
            pan: 0xff,
            macros: BTreeMap::new(),
        }),
    );
    assert!(format::validate_song(&bad).is_err());

    // Volume macro 0..=127 and feedback (noise) macro 0..=511 validate cleanly.
    let mut with_macros = fixture;
    with_macros.instruments.insert(
        Id(0),
        Instrument::Lynx(LynxInstrument {
            feedback: 1,
            shift_init: 0,
            integrate: false,
            volume: 100,
            pan: 0xff,
            macros: BTreeMap::from([
                (
                    MacroTarget::Volume,
                    Macro {
                        values: vec![127, 96, 64],
                        loop_start: Some(1),
                    },
                ),
                (
                    MacroTarget::Noise,
                    Macro {
                        values: vec![1, 3, 511],
                        loop_start: None,
                    },
                ),
            ]),
        }),
    );
    format::validate_song(&with_macros).unwrap();
}

#[test]
fn compiler_and_renderer_stereo_vs_mono_stems_and_tail() {
    let l2_song = simple(RenderProfile::Lynx2V1, true);
    let compiled_l2 = lynx::compile(&l2_song, 0, compiler::Options::default()).unwrap();
    assert!(compiled_l2.loop_field.is_some());
    assert!(
        compiled_l2
            .events
            .as_slice()
            .iter()
            .any(|event| event.write.reg == MPAN),
        "Lynx II emits MPAN for panned instruments"
    );

    let l1_song = simple(RenderProfile::Lynx1V1, false);
    let compiled_l1 = lynx::compile(&l1_song, 0, compiler::Options::default()).unwrap();
    assert!(compiled_l1.loop_field.is_none());
    assert!(
        compiled_l1
            .events
            .as_slice()
            .iter()
            .all(|event| event.write.reg < 0x40),
        "Lynx I omits stereo mixer registers"
    );

    let l2_renderer = Renderer::new(&l2_song, 0, Options::default()).unwrap();
    let mix = l2_renderer.render_source(None).unwrap();
    assert_eq!(mix.len() as u64, l2_renderer.frame_count());
    assert!(mix.iter().any(|&[l, r]| l != r), "Lynx II mix is stereo");
    let stem0 = l2_renderer
        .render_source(Some(Channel::Lynx(LynxChannel::Aud0)))
        .unwrap();
    let stem1 = l2_renderer
        .render_source(Some(Channel::Lynx(LynxChannel::Aud1)))
        .unwrap();
    assert_eq!(stem0.len(), mix.len());
    assert_ne!(stem0, mix);
    assert_ne!(stem0, stem1);

    let l1_renderer = Renderer::new(
        &l1_song,
        0,
        Options {
            tail_samples: 480,
            ..Options::default()
        },
    )
    .unwrap();
    let mono = l1_renderer.render_source(None).unwrap();
    assert_eq!(mono.len() as u64, l1_renderer.frame_count());
    assert!(mono.iter().any(|&[l, r]| l != 0 && r != 0));
    assert!(mono.iter().all(|&[l, r]| l == r), "Lynx I mix is mono");
}

#[test]
fn rom_export_stream_round_trip_vgm_and_midi() {
    let song = simple(RenderProfile::Lynx2V1, true);
    let compiled = lynx::compile(&song, 0, compiler::Options::default()).unwrap();
    let bytes = rom::export(&song, 0, None).unwrap();
    assert!(bytes.starts_with(b"LYNX"));
    let (decoded_fields, decoded_loop) = rom::lynx::read_stream(&bytes).unwrap();
    assert_eq!(decoded_fields, compiled.fields);
    assert_eq!(decoded_loop, compiled.loop_field);

    let boot = rom::lynx::boot_rom();
    assert_eq!(boot.len(), 512);
    assert_eq!(u16::from_le_bytes([boot[0x1fc], boot[0x1fd]]), 0xfe00);
    assert_eq!(rom::lynx::mute_sequence().len(), 12);
    assert!(
        rom::lynx::mute_sequence()
            .iter()
            .all(|write| LynxWrite::is_audio_reg(write.reg) && write.value == 0)
    );

    assert!(matches!(
        rom::export(&song, 0, Some(RenderProfile::Pal)),
        Err(rom::Error::LynxRegion)
    ));
    assert!(matches!(
        rom::package::export(&song, 0, None, compiler::Options::default()),
        Err(rom::Error::LynxPackage)
    ));
    assert!(matches!(
        vgm::export(&song, 0, vgm::Format::Vgm),
        Err(vgm::Error::LynxUnsupported)
    ));

    let smf = midi::export_smf(&song, 0, ExportOptions::default()).unwrap();
    let imported = midi::import_smf(
        &smf,
        ImportOptions {
            target: System::Lynx,
            render_profile: RenderProfile::Lynx2V1,
            ..ImportOptions::default()
        },
    )
    .unwrap();
    assert_eq!(imported.song.target, System::Lynx);
    assert_eq!(imported.song.render_profile, RenderProfile::Lynx2V1);
    assert!(imported.report.notes_imported > 0);
}
