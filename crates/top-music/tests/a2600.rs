// SPDX-License-Identifier: MPL-2.0
//! Atari 2600 TIA music target: model, compiler, renderer and cartridge export.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::process::Command;

use sha2::{Digest, Sha256};
use top_music::{
    ENGINE, Effect, Expansion, Id, Instrument, MacroTarget, Note, PsgInstrument, RenderProfile,
    Row, SCHEMA, Song, Subsong, System, TiaInstrument, compiler,
    compiler::tia::{self, FIRST_WRITE_LINE, SLOTS, WRITE_CLOCK},
    format,
    render::{Channel, Options, Renderer, TiaChannel},
    rom::{self, a2600},
    vgm,
};
use top_sound_rig::a2600::{LINE_TICKS, TiaRegister, TiaWrite};

const NTSC_FIELD: u64 = 262 * LINE_TICKS;
const A4: u8 = 57;

fn scratch() -> tempfile::TempDir {
    tempfile::tempdir_in(env!("CARGO_TARGET_TMPDIR")).unwrap()
}

fn tia(waveform: u8, volume: u8) -> Instrument {
    Instrument::Tia(TiaInstrument {
        waveform,
        volume,
        macros: BTreeMap::new(),
    })
}

fn row(note: Note, instrument: Option<u8>, volume: Option<u8>) -> Row {
    Row {
        note,
        instrument: instrument.map(Id),
        volume,
        effects: vec![None],
    }
}

fn song(profile: RenderProfile, speed: u8, channels: [Vec<Row>; 2]) -> Song {
    let patterns = channels
        .into_iter()
        .map(|rows| BTreeMap::from([(Id(0), rows)]))
        .collect();
    Song {
        version: SCHEMA,
        engine: ENGINE,
        render_profile: profile,
        target: System::A2600,
        expansion: Expansion::None,
        pwm_rate: None,
        instruments: BTreeMap::from([
            (Id(0), tia(12, 12)),
            (Id(1), tia(4, 15)),
            (Id(2), tia(8, 9)),
        ]),
        samples: BTreeMap::new(),
        subsongs: vec![Subsong {
            speed,
            grooves: BTreeMap::new(),
            orders: vec![vec![Id(0); 2]],
            patterns,
        }],
        ext: toml::Table::new(),
    }
}

/// One note on the first channel, then a note off.
fn simple(profile: RenderProfile) -> Song {
    song(
        profile,
        2,
        [
            vec![
                row(Note::Pitch(A4), Some(0), None),
                row(Note::Off, None, None),
            ],
            vec![Row::default(); 2],
        ],
    )
}

/// A jump to the first order on the last row of every pattern.
fn jump_back(song: &mut Song) {
    for pattern in &mut song.subsongs[0].patterns {
        for rows in pattern.values_mut() {
            let last = rows.len() - 1;
            rows[last].effects = vec![Some(Effect {
                command: 0xB,
                value: 0,
            })];
        }
    }
}

fn write(register: TiaRegister, value: u8) -> TiaWrite {
    TiaWrite { register, value }
}

#[test]
fn the_model_names_two_channels_and_two_profiles() {
    assert_eq!(System::A2600.channel_names(), ["AUD0", "AUD1"]);
    assert_eq!(RenderProfile::A2600Ntsc.as_str(), "a2600-ntsc-v1");
    assert_eq!(RenderProfile::A2600Pal.as_str(), "a2600-pal-v1");
    assert!(RenderProfile::A2600Ntsc.matches_target(System::A2600));
    assert!(!RenderProfile::A2600Ntsc.matches_target(System::Md));
    assert!(!RenderProfile::Ntsc.matches_target(System::A2600));
    assert_eq!(RenderProfile::A2600Ntsc.field_ticks(), NTSC_FIELD);
    assert_eq!(RenderProfile::A2600Pal.field_ticks(), 312 * LINE_TICKS);
    assert_eq!(RenderProfile::A2600Ntsc.tick_hz(), 161_079_525);
    assert_eq!(RenderProfile::A2600Pal.tick_hz(), 159_610_272);
    assert!(RenderProfile::A2600Pal.is_pal() && !RenderProfile::A2600Ntsc.is_pal());
    let tone = tia(4, 15);
    assert!(System::A2600.compatible(&tone, 0) && System::A2600.compatible(&tone, 1));
    assert!(!System::A2600.compatible(&tone, 2));
    assert!(!System::Md.compatible(&tone, 6));
    let psg = Instrument::Psg(PsgInstrument {
        volume: 15,
        macros: BTreeMap::new(),
    });
    assert!(!System::A2600.compatible(&psg, 0));
    assert_eq!(System::A2600.volume_max(0), 15);
}

#[test]
fn tuning_follows_the_waveform_divider() {
    use top_music::compiler::tia::tuning;
    let a4 = i32::from(A4) * 256;
    // 161,079,525 Hz / 45 / 114 / (6 x 440 Hz) = 11.89, so AUDF 11.
    let tuned = tuning(RenderProfile::A2600Ntsc, 12, a4).unwrap();
    assert_eq!((tuned.audf, tuned.in_range), (11, true));
    // Divide by two cannot reach A4 and clamps to AUDF 31.
    let tuned = tuning(RenderProfile::A2600Ntsc, 4, a4).unwrap();
    assert_eq!((tuned.audf, tuned.in_range), (31, false));
    // An octave up the same waveform needs about half the divisor: 17.84.
    let tuned = tuning(RenderProfile::A2600Ntsc, 4, a4 + 12 * 256).unwrap();
    assert_eq!((tuned.audf, tuned.in_range), (17, true));
    // Waveforms that hold a level have no pitch.
    assert!(tuning(RenderProfile::A2600Ntsc, 0, a4).is_none());
    assert!(tuning(RenderProfile::A2600Ntsc, 11, a4).is_none());
    // PAL runs a slightly slower clock, so the same note takes a smaller divisor.
    let ntsc = tuning(RenderProfile::A2600Ntsc, 6, a4 - 24 * 256)
        .unwrap()
        .audf;
    let pal = tuning(RenderProfile::A2600Pal, 6, a4 - 24 * 256)
        .unwrap()
        .audf;
    assert!(pal <= ntsc);
}

#[test]
fn a_note_writes_the_waveform_divider_and_volume_in_slot_order() {
    let song = simple(RenderProfile::A2600Ntsc);
    let compiled = tia::compile(&song, 0, compiler::Options::default()).unwrap();
    assert_eq!(compiled.fields.len(), 4);
    assert_eq!(
        compiled.fields[0],
        [
            write(TiaRegister::Audc0, 12),
            write(TiaRegister::Audf0, 11),
            write(TiaRegister::Audv0, 12)
        ]
    );
    assert!(compiled.fields[1].is_empty());
    // The note off silences the channel and leaves the waveform and divider.
    assert_eq!(compiled.fields[2], [write(TiaRegister::Audv0, 0)]);
    assert!(compiled.fields[3].is_empty());
    assert_eq!(compiled.loop_field, None);
    assert_eq!(compiled.end_time(), 4 * NTSC_FIELD);
    // Each write takes the next scanline, 12 colour clocks into it.
    let ticks: Vec<_> = compiled.events.as_slice().iter().map(|e| e.tick).collect();
    let line = |n: u64| n * LINE_TICKS + WRITE_CLOCK * 45;
    assert_eq!(FIRST_WRITE_LINE, 4);
    assert_eq!(ticks, [line(4), line(5), line(6), 2 * NTSC_FIELD + line(4)]);
    assert_eq!(tia::slot_tick(RenderProfile::A2600Ntsc, 2, 0), ticks[3]);
    assert_eq!(SLOTS, 6);
}

#[test]
fn an_instrument_waveform_lane_changes_audc_within_a_note() {
    let mut song = simple(RenderProfile::A2600Ntsc);
    let lane = top_music::Macro {
        values: vec![12, 4],
        loop_start: None,
    };
    song.instruments.insert(
        Id(0),
        Instrument::Tia(TiaInstrument {
            waveform: 12,
            volume: 12,
            macros: BTreeMap::from([(MacroTarget::Noise, lane)]),
        }),
    );
    let compiled = tia::compile(&song, 0, compiler::Options::default()).unwrap();
    assert_eq!(compiled.fields[0][0], write(TiaRegister::Audc0, 12));
    // The second tick plays the second lane value and retunes the divider.
    let second = &compiled.fields[1];
    assert_eq!(second[0], write(TiaRegister::Audc0, 4));
    assert_eq!(second[1].register, TiaRegister::Audf0);
}

#[test]
fn a_looping_song_names_its_loop_field() {
    let mut song = simple(RenderProfile::A2600Ntsc);
    jump_back(&mut song);
    let compiled = tia::compile(&song, 0, compiler::Options::default()).unwrap();
    let start = compiled.loop_field.expect("the order jumps back to itself");
    assert!(start < compiled.fields.len());
    assert_eq!(
        compiled.loop_time(),
        Some(start as u64 * RenderProfile::A2600Ntsc.field_ticks())
    );
}

#[test]
fn rendering_is_silent_until_the_first_write_and_deterministic() {
    let song = simple(RenderProfile::A2600Ntsc);
    let renderer = Renderer::new(&song, 0, Options::default()).unwrap();
    let mix = renderer.render(None).unwrap();
    assert_eq!(mix.len() as u64, renderer.frame_count());
    // The first strobe lands 4.1 scanlines in, about 12.6 frames at 48 kHz.
    assert!(mix[..12].iter().all(|&frame| frame == [0, 0]));
    assert!(mix.iter().any(|&frame| frame != [0, 0]));
    assert!(mix.iter().all(|&[left, right]| left == right));
    assert_eq!(renderer.render(None).unwrap(), mix);
    // Only the first channel sounds, so its stem is the mix and the other is silent.
    let first = renderer
        .render_source(Some(Channel::Tia(TiaChannel::Tia0)))
        .unwrap();
    let second = renderer
        .render_source(Some(Channel::Tia(TiaChannel::Tia1)))
        .unwrap();
    assert_eq!(first, mix);
    assert!(second.iter().all(|&frame| frame == [0, 0]));
    // A stem of another board is refused.
    assert!(
        renderer
            .render_source(Some(Channel::Md(top_music::render::MdChannel::Fm1)))
            .is_err()
    );
}

#[test]
fn a_cartridge_holds_one_bank_with_the_player_config_and_vectors() {
    let song = simple(RenderProfile::A2600Ntsc);
    let rom = rom::export(&song, 0, None).unwrap();
    assert_eq!(rom.len(), a2600::BANK);
    assert_eq!(rom[0xFFC..], [0x00, 0xF0, 0x00, 0xF0]);
    let notice = include_bytes!("../../../firmware/a2600-sound/LICENSE");
    let start = 0xF000 + a2600::DATA + notice.len();
    let config = &rom[a2600::CONFIG..a2600::CONFIG + 4];
    let [low, high] = u16::try_from(start).unwrap().to_le_bytes();
    assert_eq!(
        config,
        [low, high, 0, 126],
        "stream address, hot spot of bank zero and the NTSC pad pairs"
    );
    assert_eq!(&rom[a2600::DATA..a2600::DATA + notice.len()], notice);
    let compiled = tia::compile(&song, 0, compiler::Options::default()).unwrap();
    assert_eq!(
        a2600::read_fields(&rom, compiled.fields.len()),
        compiled.fields
    );
    // The first record is a three-write field, then an idle run of one field.
    let first = start - 0xF000;
    assert_eq!(
        rom[first..first + 11],
        [3, 0, 12, 2, 11, 4, 12, 0x81, 1, 4, 0],
        "writes, one idle field and the note off"
    );
}

#[test]
fn the_authored_fixture_reads_compiles_and_exports() {
    let song = format::read_song(include_str!("fixtures/a2600.topsong")).unwrap();
    assert_eq!(song.target, System::A2600);
    assert_eq!(song.version, SCHEMA);
    assert_eq!(song.channel_names(), ["AUD0", "AUD1"]);
    let compiled = tia::compile(&song, 0, compiler::Options::default()).unwrap();
    // Four rows at speed three, played once.
    assert_eq!(compiled.fields.len(), 12);
    let rom = rom::export(&song, 0, None).unwrap();
    assert_eq!(a2600::read_fields(&rom, 12), compiled.fields);
}

#[test]
fn the_pal_region_retunes_and_lengthens_the_field() {
    let song = simple(RenderProfile::A2600Ntsc);
    let ntsc = rom::export(&song, 0, None).unwrap();
    let pal = rom::export(&song, 0, Some(RenderProfile::Pal)).unwrap();
    assert_eq!(pal[a2600::CONFIG + 3], 151);
    assert_ne!(ntsc[a2600::CONFIG + 3], pal[a2600::CONFIG + 3]);
    let compiled = {
        let mut song = song.clone();
        song.render_profile = RenderProfile::A2600Pal;
        tia::compile(&song, 0, compiler::Options::default()).unwrap()
    };
    assert_eq!(
        a2600::read_fields(&pal, compiled.fields.len()),
        compiled.fields
    );
    assert_eq!(compiled.end_time(), 4 * 312 * LINE_TICKS);
}

#[test]
fn a_long_song_spills_into_banks_and_reads_back_through_the_jumps() {
    let rows = |offset: u8| -> Vec<Row> {
        (0..=255u8)
            .map(|r| {
                row(
                    Note::Pitch(24 + (r.wrapping_mul(7).wrapping_add(offset) % 72)),
                    Some(0),
                    Some(r % 16),
                )
            })
            .collect()
    };
    let mut song = song(RenderProfile::A2600Ntsc, 1, [rows(0), rows(5)]);
    let patterns = &mut song.subsongs[0].patterns;
    for order in 1..8u8 {
        for (channel, pattern) in patterns.iter_mut().enumerate() {
            pattern.insert(
                Id(order),
                rows(order * 3 + u8::try_from(channel).unwrap() * 5),
            );
        }
    }
    song.subsongs[0].orders = (0..8u8).map(|order| vec![Id(order); 2]).collect();
    let compiled = tia::compile(&song, 0, compiler::Options::default()).unwrap();
    assert_eq!(compiled.fields.len(), 8 * 256);
    let rom = rom::export(&song, 0, None).unwrap();
    assert!(rom.len() >= 2 * a2600::BANK && rom.len().is_power_of_two());
    assert_eq!(rom.len() % a2600::BANK, 0);
    assert_eq!(
        a2600::read_fields(&rom, compiled.fields.len()),
        compiled.fields
    );
    // Every bank carries the player, so the CPU survives a bank switch
    // between two instructions.
    let banks: Vec<_> = rom.chunks_exact(a2600::BANK).collect();
    assert!(
        banks
            .windows(2)
            .all(|pair| pair[0][..a2600::CONFIG] == pair[1][..a2600::CONFIG])
    );
    assert!(
        banks
            .iter()
            .all(|bank| bank[0xFFC..] == [0x00, 0xF0, 0x00, 0xF0])
    );
}

#[test]
fn a_loop_returns_to_the_start_of_its_record() {
    let mut song = simple(RenderProfile::A2600Ntsc);
    jump_back(&mut song);
    let compiled = tia::compile(&song, 0, compiler::Options::default()).unwrap();
    let start = compiled.loop_field.unwrap();
    let rom = rom::export(&song, 0, None).unwrap();
    // Reading two passes past the end replays the loop body.
    let total = compiled.fields.len() + (compiled.fields.len() - start);
    let fields = a2600::read_fields(&rom, total);
    assert_eq!(fields[..compiled.fields.len()], compiled.fields);
    assert_eq!(fields[compiled.fields.len()..], compiled.fields[start..]);
}

#[test]
fn the_target_has_no_vgm_and_no_package() {
    let song = simple(RenderProfile::A2600Ntsc);
    let error = vgm::export(&song, 0, vgm::Format::Vgm).unwrap_err();
    assert!(error.to_string().contains("no VGM chip"), "{error}");
    let error = rom::package::export(&song, 0, None, compiler::Options::default()).unwrap_err();
    assert!(
        error.to_string().contains("standalone cartridge"),
        "{error}"
    );
}

#[test]
fn projects_round_trip_and_require_schema_five() {
    let song = simple(RenderProfile::A2600Pal);
    let dir = scratch();
    let path = dir.path().join("tia.topsong");
    format::save_song(&path, &song).unwrap();
    assert_eq!(format::load_song(&path).unwrap(), song);
    let text = std::fs::read_to_string(&path).unwrap();
    let version_line = format!("version = {SCHEMA}");
    for needle in [
        version_line.as_str(),
        "target = \"a2600\"",
        "render_profile = \"a2600-pal-v1\"",
        "kind = \"tia\"",
    ] {
        assert!(text.contains(needle), "{needle}\n{text}");
    }
    let error = format::read_song(&text.replace(&version_line, "version = 4")).unwrap_err();
    assert!(
        error.to_string().contains("Atari 2600 requires schema 5"),
        "{error}"
    );
}

#[test]
fn validation_keeps_the_tia_constraints() {
    let good = simple(RenderProfile::A2600Ntsc);
    format::validate_song(&good).unwrap();
    let mut bad = good.clone();
    bad.instruments.insert(Id(0), tia(16, 12));
    assert!(format::validate_song(&bad).is_err());
    let mut bad = good.clone();
    bad.instruments.insert(Id(0), tia(12, 16));
    assert!(format::validate_song(&bad).is_err());
    let mut bad = good.clone();
    bad.instruments.insert(
        Id(9),
        Instrument::Psg(PsgInstrument {
            volume: 15,
            macros: BTreeMap::new(),
        }),
    );
    assert!(format::validate_song(&bad).is_err());
    let mut bad = good.clone();
    bad.render_profile = RenderProfile::Ntsc;
    assert!(format::validate_song(&bad).is_err());
    let mut bad = good.clone();
    bad.subsongs[0].patterns[0].get_mut(&Id(0)).unwrap()[0].volume = Some(16);
    assert!(format::validate_song(&bad).is_err());
    // Only the shared effects exist: no YM, noise-mode or stereo commands.
    for command in [0x10, 0x20, 0x21, 0x12] {
        let mut bad = good.clone();
        bad.subsongs[0].patterns[0].get_mut(&Id(0)).unwrap()[0].effects =
            vec![Some(Effect { command, value: 1 })];
        assert!(format::validate_song(&bad).is_err(), "{command:X}");
    }
    // Waveform lane values stay within AUDC.
    let mut bad = good.clone();
    bad.instruments.insert(
        Id(0),
        Instrument::Tia(TiaInstrument {
            waveform: 4,
            volume: 8,
            macros: BTreeMap::from([(
                MacroTarget::Noise,
                top_music::Macro {
                    values: vec![16],
                    loop_start: None,
                },
            )]),
        }),
    );
    assert!(format::validate_song(&bad).is_err());
}

#[test]
fn the_embedded_player_matches_its_manifest() {
    let rom = rom::export(&simple(RenderProfile::A2600Ntsc), 0, None).unwrap();
    let manifest = include_str!("../../../firmware/a2600-sound/runtime.sha256");
    let (digest, name) = manifest.trim().split_once("  ").unwrap();
    assert_eq!(name, "a2600-player.bin");
    assert_eq!(
        format!("{:x}", Sha256::digest(&rom[..a2600::CONFIG])),
        digest
    );
}

fn have(tool: &str) -> bool {
    let home = std::env::var_os("HOME")
        .map(PathBuf::from)
        .unwrap_or_default();
    std::env::split_paths(&std::env::var_os("PATH").unwrap_or_default())
        .chain([home.join(".local/bin")])
        .any(|dir| dir.join(tool).is_file())
}

#[test]
fn player_matches_source() {
    if !have("ca65") || !have("ld65") {
        eprintln!("skipped: cc65 is not installed");
        return;
    }
    let script =
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../../firmware/a2600-sound/build-runtime.sh");
    let out = scratch();
    let status = Command::new("bash")
        .arg(script)
        .arg(out.path())
        .status()
        .unwrap();
    assert!(status.success(), "build-runtime.sh failed");
    let built = std::fs::read(out.path().join("a2600-player.bin")).unwrap();
    let rom = rom::export(&simple(RenderProfile::A2600Ntsc), 0, None).unwrap();
    assert_eq!(rom[..a2600::CONFIG], built[..]);
}
