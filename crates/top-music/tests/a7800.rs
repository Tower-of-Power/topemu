// SPDX-License-Identifier: MPL-2.0
//! POKEY and TIA register stream for the Atari 7800: tuning, packing and the
//! round trip through the chip.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::process::Command;

use top_music::{
    ENGINE, Expansion, Id, Instrument, Note, RenderProfile, Row, SCHEMA, Song, Subsong, System,
    TiaInstrument, compiler,
    compiler::{pokey, tia},
    rom::a7800::{self, Frame},
};
use top_sound_rig::{
    a2600::{TiaRegister, TiaWrite},
    pokey::{AudioOutput, NTSC_INPUT_HZ, PokeyRegister, PokeyRig, PokeyWrite},
};

const A4: i32 = 57 * 256;
/// Input clocks between two calls of the routine, about one NTSC frame.
const FRAME_CLOCKS: u64 = 29_850;
const ORIGIN: u16 = 0x9000;

fn scratch() -> tempfile::TempDir {
    tempfile::tempdir_in(env!("CARGO_TARGET_TMPDIR")).unwrap()
}

fn have(tool: &str) -> bool {
    let home = std::env::var_os("HOME")
        .map(PathBuf::from)
        .unwrap_or_default();
    std::env::split_paths(&std::env::var_os("PATH").unwrap_or_default())
        .chain([home.join(".local/bin")])
        .any(|dir| dir.join(tool).is_file())
}

fn pokey_write(register: PokeyRegister, value: u8) -> PokeyWrite {
    PokeyWrite { register, value }
}

fn tia_write(register: TiaRegister, value: u8) -> TiaWrite {
    TiaWrite { register, value }
}

/// A short tune: a joined pair on the input clock, an 8-bit voice at 64 kHz,
/// a rest, a second note and a release, with the TIA under it.
fn tune() -> Vec<Frame> {
    let audctl = 0x50;
    let pair = pokey::tuning(NTSC_INPUT_HZ, audctl, 1, A4).unwrap();
    let (pair_high, pair_low) = pair.audf();
    let solo = pokey::tuning(NTSC_INPUT_HZ, audctl, 2, A4 + 7 * 256).unwrap();
    let next = pokey::tuning(NTSC_INPUT_HZ, audctl, 2, A4 + 12 * 256).unwrap();
    let bass = tia::tuning(RenderProfile::A2600Ntsc, 12, A4 - 12 * 256).unwrap();
    let mut frames = vec![Frame::default(); 40];
    frames[0] = Frame {
        pokey: vec![
            pokey_write(PokeyRegister::Audctl, audctl),
            pokey_write(PokeyRegister::Audf1, pair_low.unwrap()),
            pokey_write(PokeyRegister::Audf2, pair_high),
            pokey_write(PokeyRegister::Audc2, 0xA8),
            pokey_write(PokeyRegister::Audf3, solo.audf().0),
            pokey_write(PokeyRegister::Audc3, 0xA6),
        ],
        tia: vec![
            tia_write(TiaRegister::Audc0, 12),
            tia_write(TiaRegister::Audf0, bass.audf),
            tia_write(TiaRegister::Audv0, 9),
        ],
    };
    frames[1].pokey = vec![pokey_write(PokeyRegister::Audc3, 0xA4)];
    frames[20] = Frame {
        pokey: vec![
            pokey_write(PokeyRegister::Audf3, next.audf().0),
            pokey_write(PokeyRegister::Audc3, 0xA6),
        ],
        tia: vec![tia_write(TiaRegister::Audv0, 4)],
    };
    frames[30].tia = vec![tia_write(TiaRegister::Audv0, 0)];
    frames[39].pokey = vec![
        pokey_write(PokeyRegister::Audc2, 0xA0),
        pokey_write(PokeyRegister::Audc3, 0xA0),
    ];
    frames
}

fn levels(frames: &[Frame]) -> Vec<AudioOutput> {
    let log = a7800::pokey_events(frames, FRAME_CLOCKS, 0);
    let mut rig = PokeyRig::new(&log);
    let mut out = Vec::new();
    rig.render_until(frames.len() as u64 * FRAME_CLOCKS, |_, output| {
        out.push(output);
    });
    out
}

#[test]
fn the_stream_round_trips_and_replays_like_the_preview() {
    let frames = tune();
    let stream = a7800::pack(&frames, None, ORIGIN).unwrap();
    // Six POKEY and three TIA writes, then one write, two idle runs around
    // the second note and the stop.
    assert_eq!(stream[0], 0x36);
    assert_eq!(stream[19], 0x01);
    assert_eq!(stream[22], 0x80 + 18);
    assert_eq!(*stream.last().unwrap(), a7800::STOP);
    let replayed = a7800::read_frames(&stream, ORIGIN, frames.len() + 5);
    assert_eq!(replayed[..frames.len()], frames[..]);
    assert!(replayed[frames.len()..].iter().all(Frame::is_empty));

    // The preview plays the frames the editor compiled. The replay plays the
    // frames read back from the stream. Both run the same chip model.
    let preview = levels(&frames);
    let replay = levels(&replayed[..frames.len()]);
    let halves = 2 * frames.len() as u64 * FRAME_CLOCKS;
    assert_eq!(preview.len() as u64, halves);
    assert_eq!(replay, preview);
    // Channels 2 and 3 sound and channels 1 and 4 stay silent.
    for channel in [1, 2] {
        assert!(preview.iter().any(|output| output.stems[channel] != 0));
    }
    for channel in [0, 3] {
        assert!(preview.iter().all(|output| output.stems[channel] == 0));
    }
    // The release in the last frame silences both.
    assert_eq!(preview.last().unwrap().stems, [0; 4]);
}

#[test]
fn the_chip_plays_the_period_the_tuning_reports() {
    for (audctl, index, pitch) in [
        (0x00, 0, A4),
        (0x01, 3, A4 - 24 * 256),
        (0x40, 0, A4 + 36 * 256),
        (0x50, 1, A4),
        (0x28, 3, A4 - 12 * 256),
    ] {
        let found = pokey::tuning(NTSC_INPUT_HZ, audctl, index, pitch).unwrap();
        assert!(found.in_range, "{audctl:#04x}: {found:?}");
        let (own, low) = found.audf();
        let mut writes = vec![pokey_write(PokeyRegister::Audctl, audctl)];
        if let Some(low) = low {
            writes.push(pokey_write(PokeyRegister::audf(index - 1), low));
        }
        writes.push(pokey_write(PokeyRegister::audf(index), own));
        writes.push(pokey_write(PokeyRegister::audc(index), 0xAF));
        let frames = [Frame {
            pokey: writes,
            tia: Vec::new(),
        }];
        let log = a7800::pokey_events(&frames, FRAME_CLOCKS, 0);
        let mut rig = PokeyRig::new(&log);
        let mut last = 0;
        let mut edges = Vec::new();
        rig.render_until(u64::from(found.period) * 12 + 2_000, |half, output| {
            if output.stems[index] != last {
                last = output.stems[index];
                edges.push(half);
            }
        });
        assert!(edges.len() >= 8, "{audctl:#04x}: {edges:?}");
        for pair in edges[3..].windows(2) {
            assert_eq!(
                pair[1] - pair[0],
                2 * u64::from(found.period),
                "{audctl:#04x}: {edges:?}"
            );
        }
    }
}

#[test]
fn a_loop_jumps_to_its_frame_and_idle_runs_stop_there() {
    let mut frames = vec![Frame::default(); 300];
    frames[0].pokey = vec![pokey_write(PokeyRegister::Audc1, 0xA8)];
    frames[299].tia = vec![tia_write(TiaRegister::Audv1, 3)];
    let stream = a7800::pack(&frames, Some(100), ORIGIN).unwrap();
    // One write, 99 idle frames up to the loop, then runs of 125, 74 and the
    // last write, and the jump to the record of frame 100.
    assert_eq!(stream[..3], [0x01, 1, 0xA8]);
    assert_eq!(stream[3..6], [0x80 + 99, 0x80 + 125, 0x80 + 74]);
    assert_eq!(stream[6..9], [0x10, 5, 3]);
    assert_eq!(stream[9..], [a7800::JUMP, 0x04, 0x90]);
    let replayed = a7800::read_frames(&stream, ORIGIN, 700);
    assert_eq!(replayed[..300], frames[..]);
    assert_eq!(replayed[300..500], frames[100..]);
    assert_eq!(replayed[500..700], frames[100..]);
}

#[test]
fn the_source_form_leaves_the_jump_to_the_linker() {
    let mut frames = vec![Frame::default(); 20];
    frames[0].pokey = vec![pokey_write(PokeyRegister::Audc1, 0xA8)];
    frames[19].tia = vec![tia_write(TiaRegister::Audv1, 3)];
    let looped = a7800::to_ca65(&frames, Some(1), "song").unwrap();
    assert_eq!(
        looped,
        "; TopSound register stream: 20 frames\n\
         .export song\n\
         song:\n    .byte $01, $01, $A8, $92, $10, $05, $03\n    .byte $FE\n    .word song + 3\n"
    );
    let once = a7800::to_ca65(&frames, None, "song").unwrap();
    assert!(once.ends_with("    .byte $01, $01, $A8, $92, $10, $05, $03, $FF\n"));
    assert!(!once.contains(".word"));
    assert_eq!(
        a7800::to_ca65(&frames, Some(20), "song"),
        Err(a7800::Error::Loop { frame: 20 })
    );
}

/// A tracker song for the TIA: one note on the first channel, then a note off.
fn tia_song() -> Song {
    let row = |note, instrument| Row {
        note,
        instrument,
        volume: None,
        effects: vec![None],
    };
    let patterns = [
        vec![row(Note::Pitch(57), Some(Id(0))), row(Note::Off, None)],
        vec![Row::default(); 2],
    ]
    .into_iter()
    .map(|rows| BTreeMap::from([(Id(0), rows)]))
    .collect();
    Song {
        version: SCHEMA,
        engine: ENGINE,
        render_profile: RenderProfile::A2600Ntsc,
        target: System::A2600,
        expansion: Expansion::None,
        pwm_rate: None,
        instruments: BTreeMap::from([(
            Id(0),
            Instrument::Tia(TiaInstrument {
                waveform: 12,
                volume: 12,
                macros: BTreeMap::new(),
            }),
        )]),
        samples: BTreeMap::new(),
        subsongs: vec![Subsong {
            speed: 2,
            grooves: BTreeMap::new(),
            orders: vec![vec![Id(0); 2]],
            patterns,
        }],
        ext: toml::Table::new(),
    }
}

#[test]
fn a_tia_song_of_the_tracker_becomes_a_stream() {
    let compiled = tia::compile(&tia_song(), 0, compiler::Options::default()).unwrap();
    let frames = a7800::tia_frames(&compiled);
    assert_eq!(frames.len(), compiled.fields.len());
    assert!(frames.iter().all(|frame| frame.pokey.is_empty()));
    // A4 on AUDC 12 is 3,579,545 / 114 / 6 / 12 = 436.1 Hz: AUDF 11.
    assert_eq!(
        frames[0].tia,
        [
            tia_write(TiaRegister::Audc0, 12),
            tia_write(TiaRegister::Audf0, 11),
            tia_write(TiaRegister::Audv0, 12),
        ]
    );
    let stream = a7800::pack(&frames, compiled.loop_field, ORIGIN).unwrap();
    assert_eq!(stream[..7], [0x30, 0, 12, 2, 11, 4, 12]);
    let replayed = a7800::read_frames(&stream, ORIGIN, frames.len());
    for (frame, field) in replayed.iter().zip(&compiled.fields) {
        assert_eq!(&frame.tia, field);
    }
    // The note off silences the channel with one AUDV write.
    assert!(
        replayed
            .iter()
            .any(|frame| frame.tia == [tia_write(TiaRegister::Audv0, 0)])
    );
}

#[test]
fn bad_songs_are_refused() {
    let twice = [Frame {
        pokey: vec![
            pokey_write(PokeyRegister::Audf1, 1),
            pokey_write(PokeyRegister::Audf1, 2),
        ],
        tia: Vec::new(),
    }];
    assert_eq!(
        a7800::pack(&twice, None, ORIGIN),
        Err(a7800::Error::Writes { frame: 0 })
    );
    let one = [Frame::default()];
    assert_eq!(
        a7800::pack(&one, Some(1), ORIGIN),
        Err(a7800::Error::Loop { frame: 1 })
    );
    assert_eq!(a7800::pack(&[], None, ORIGIN), Ok(vec![a7800::STOP]));
    let busy: Vec<Frame> = (0..40)
        .map(|_| Frame {
            pokey: vec![pokey_write(PokeyRegister::Audf1, 1)],
            tia: Vec::new(),
        })
        .collect();
    assert_eq!(
        a7800::pack(&busy, None, 0xFFF0),
        Err(a7800::Error::Capacity { frame: 4 })
    );
}

#[test]
fn the_costs_match_the_routine() {
    assert_eq!(a7800::frame_cycles(0, 0), 65);
    assert_eq!(a7800::frame_cycles(1, 0), 95);
    assert_eq!(a7800::frame_cycles(0, 1), 94);
    assert_eq!(a7800::frame_cycles(9, 6), 496);
    assert_eq!(a7800::pokey_write_cycle(0), 55);
    assert_eq!(a7800::pokey_write_cycle(8), 287);
    assert_eq!(a7800::tia_write_cycle(0, 0), 68);
    assert_eq!(a7800::tia_write_cycle(9, 5), 470);
    // The last write of a full frame ends before the tail of the call.
    assert!(a7800::tia_write_cycle(9, 5) < a7800::frame_cycles(9, 6));
    assert_eq!(a7800::REPLAY[a7800::REPLAY_INIT], 0x85);
    assert_eq!(a7800::REPLAY[a7800::REPLAY_FRAME..][..2], [0xA5, 0xE2]);
    assert!(a7800::REPLAY_SOURCE.contains("ts_frame:"));
}

#[test]
fn the_tia_pitch_set_is_the_real_one() {
    let profile = RenderProfile::A2600Ntsc;
    // AUDC 4 divides by two: 3,579,545 / 114 / 2 = 15,699.8 Hz at AUDF 0,
    // just under B9 (note 119).
    let top = tia::sounding_pitch(profile, 4, 0).unwrap();
    assert!((118 * 256..119 * 256).contains(&top), "{top}");
    for audc in 1..16 {
        let Some(mut last) = tia::sounding_pitch(profile, audc, 0) else {
            assert_eq!(audc, 11);
            continue;
        };
        for audf in 1..32 {
            let pitch = tia::sounding_pitch(profile, audc, audf).unwrap();
            assert!(pitch < last, "AUDC {audc} AUDF {audf}");
            last = pitch;
        }
    }
    assert_eq!(tia::sounding_pitch(profile, 0, 3), None);
    // A5 on AUDC 4 is AUDF 17: 872.2 Hz, 15 cents flat.
    let a5 = A4 + 12 * 256;
    assert_eq!(tia::tuning(profile, 4, a5).unwrap().audf, 17);
    let error = tia::tuning_error(profile, 4, a5).unwrap();
    assert!((-42..=-37).contains(&error), "{error}");
}

#[test]
fn replay_matches_source() {
    if !have("ca65") || !have("ld65") {
        eprintln!("skipped: cc65 is not installed");
        return;
    }
    let script =
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../../firmware/a7800-sound/build-runtime.sh");
    let out = scratch();
    let status = Command::new("bash")
        .arg(script)
        .arg(out.path())
        .status()
        .unwrap();
    assert!(status.success(), "build-runtime.sh failed");
    let built = std::fs::read(out.path().join("a7800-replay.bin")).unwrap();
    assert_eq!(a7800::REPLAY, &built[..]);
}

const SONG: &str = include_str!("fixtures/a7800.topsong");

fn tracker() -> Song {
    top_music::format::read_song(SONG).unwrap()
}

fn compile(song: &Song) -> compiler::a7800::Compiled {
    compiler::a7800::compile(song, 0, compiler::Options::default()).unwrap()
}

#[test]
fn pokey_and_tia_schema_and_channel_validation() {
    use top_music::format;

    let song = tracker();
    let dir = scratch();
    let path = dir.path().join("both.topsong");
    format::save_song(&path, &song).unwrap();
    assert_eq!(format::load_song(&path).unwrap(), song);
    for (from, to) in [
        ("version = 10", "version = 9"),
        ("a7800-ntsc-v1", "a2600-ntsc-v1"),
        ("A-4 01", "A-4 00"),
        ("A-4 00", "A-4 01"),
        ("waveform = 10", "waveform = 16"),
        ("volume = 8", "volume = 16"),
        ("[8, 6]", "[8, 16]"),
        ("A-4 01 .. ...", "A-4 01 .. 2001"),
    ] {
        assert!(format::read_song(&SONG.replace(from, to)).is_err(), "{to}");
    }
    let low = format::read_song(&SONG.replace("... .. .. 2050", "A-4 01 .. 2050")).unwrap();
    assert!(matches!(
        compiler::a7800::compile(&low, 0, compiler::Options::default()),
        Err(compiler::Error::Voice { channel: 2, .. })
    ));
    assert!(matches!(
        compiler::a7800::compile(&tia_song(), 0, compiler::Options::default()),
        Err(compiler::Error::Target)
    ));
}

#[test]
fn pokey_and_tia_compile_together_with_macros_holds_and_release() {
    let song = tracker();
    let compiled = compile(&song);
    assert_eq!(compiled.fields.len(), 6);
    assert_eq!(compiled.loop_field, None);
    assert_eq!(compiled.rows[2].1, 4);
    let first = &compiled.fields[0];
    assert_eq!(
        first.pokey,
        [
            pokey_write(PokeyRegister::Audctl, 0x50),
            pokey_write(PokeyRegister::Audf1, 0xeb),
            pokey_write(PokeyRegister::Audf2, 7),
            pokey_write(PokeyRegister::Audc2, 0xa8),
        ]
    );
    assert_eq!(
        first.tia,
        [
            tia_write(TiaRegister::Audc0, 12),
            tia_write(TiaRegister::Audf0, 11),
            tia_write(TiaRegister::Audv0, 12),
        ]
    );
    assert_eq!(
        compiled.fields[1].pokey,
        [pokey_write(PokeyRegister::Audc2, 0xa6)]
    );
    assert!(compiled.fields[2..4].iter().all(Frame::is_empty));
    assert_eq!(
        compiled.fields[4],
        Frame {
            pokey: vec![pokey_write(PokeyRegister::Audc2, 0xa0)],
            tia: vec![tia_write(TiaRegister::Audv0, 0)],
        }
    );
    let events = compiled.events.as_slice();
    assert_eq!(events.len(), 10);
    // Four fast POKEY stores precede the TIA section. Of the 185 CPU
    // cycles to the first TIA write, two take 132 ticks instead of 88.
    assert_eq!(events[3].tick, (55 + 29 * 3) * 88);
    assert_eq!(events[4].tick, 183 * 88 + 2 * 132);
    assert_eq!(events[5].tick - events[4].tick, 26 * 88 + 2 * 132);
    assert!(events.windows(2).all(|pair| pair[0].tick < pair[1].tick));
    let bytes = a7800::pack(&compiled.fields, None, ORIGIN).unwrap();
    assert_eq!(bytes[0], 0x34);
    assert_eq!(*bytes.last().unwrap(), a7800::STOP);
    assert_eq!(a7800::read_frames(&bytes, ORIGIN, 6), compiled.fields);
}

#[test]
fn pokey_and_tia_driver_package_is_deterministic_relocatable_and_region_aware() {
    use top_music::rom;

    let mut song = tracker();
    song.subsongs[0].patterns[5].get_mut(&Id(0)).unwrap()[0].effects[0] = Some(top_music::Effect {
        command: 0xb,
        value: 0,
    });
    let compiled = compile(&song);
    let start = compiled.loop_field.unwrap();
    let stream = a7800::pack(&compiled.fields, Some(start), ORIGIN).unwrap();
    let length = compiled.fields.len();
    let replayed = a7800::read_frames(&stream, ORIGIN, length * 2 - start);
    assert_eq!(replayed[length..], compiled.fields[start..]);
    let export =
        |region| rom::package::export(&song, 0, region, compiler::Options::default()).unwrap();
    let files = export(None);
    assert_eq!(files, export(None));
    let get = |name| files.iter().find(|file| file.0 == name).unwrap().1.as_ref();
    assert_eq!(get("replay.s"), a7800::REPLAY_SOURCE.as_bytes());
    let source = a7800::to_ca65(&compiled.fields, Some(start), "ts_song").unwrap();
    assert!(source.contains(".word ts_song + "));
    assert_eq!(get("song.s"), source.as_bytes());
    let pal = export(Some(RenderProfile::Pal));
    assert_ne!(
        get("song.s"),
        pal.iter()
            .find(|file| file.0 == "song.s")
            .unwrap()
            .1
            .as_ref()
    );
    assert!(matches!(
        rom::export(&song, 0, None),
        Err(rom::Error::A7800PackageRequired)
    ));
}

#[test]
fn tia_only_package_omits_pokey_initialization_and_matches_the_tracker() {
    let song = tia_song();
    let options = compiler::Options::default();
    let files = top_music::rom::package::export(&song, 0, None, options).unwrap();
    let compiled = tia::compile(&song, 0, options).unwrap();
    let expected = a7800::to_ca65(&a7800::tia_frames(&compiled), None, "ts_song").unwrap();
    assert!(
        files
            .iter()
            .any(|(name, data)| *name == "replay.s" && data.starts_with(b"TS_POKEY = 0\n"))
    );
    assert!(
        files
            .iter()
            .any(|(name, data)| *name == "song.s" && data.as_ref() == expected.as_bytes())
    );
}

#[test]
fn pokey_and_tia_preview_has_distinct_stems_and_is_independent_of_cuts() {
    use top_music::render::{Channel, Options, Renderer};
    use top_sound_rig::a7800::A7800Rig;

    for profile in [RenderProfile::A7800Ntsc, RenderProfile::A7800Pal] {
        let mut song = tracker();
        song.render_profile = profile;
        let renderer = Renderer::new(&song, 0, Options::default()).unwrap();
        let mix = renderer.render(None).unwrap();
        assert_eq!(mix.len() as u64, renderer.frame_count());
        assert_eq!(mix.last(), Some(&[0, 0]));
        let stem = |index| renderer.render_source(Some(Channel::A7800(index))).unwrap();
        let tia = stem(0);
        let pokey = stem(3);
        assert!(tia.iter().any(|frame| frame[0] != 0));
        assert!(pokey.iter().any(|frame| frame[0] != 0));
        assert_ne!(tia, pokey);
        assert!(stem(2).iter().all(|frame| *frame == [0, 0]));
        assert!(renderer.render_source(Some(Channel::A7800(6))).is_err());

        let compiled = compile(&song);
        let mut rig = A7800Rig::new(&compiled.events, profile.is_pal());
        let mut split = Vec::new();
        let mut start = 0;
        for end in [
            1,
            55 * 88,
            123_457,
            profile.field_ticks(),
            compiled.end_time(),
        ] {
            rig.replay_window(start..end, |_, frame| split.push(frame));
            start = end;
        }
        assert_eq!(split, mix);
    }
}
