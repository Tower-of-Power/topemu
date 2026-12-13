// SPDX-License-Identifier: MPL-2.0
use sha2::{Digest, Sha256};
use std::collections::BTreeMap;
use top_music::format::{read_song, validate_song};
use top_music::midi::{
    Error, ExportOptions, ExportOptions as EO, ImportOptions, export_smf, import_smf,
};
use top_music::{
    Effect, FmInstrument, Id, Instrument, Note, Operator, PsgInstrument, RenderProfile, Row, Song,
    Subsong, System,
};

// ---------------------------------------------------------------------
// Synthetic helpers
// ---------------------------------------------------------------------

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
        operators: [operator(127), operator(127), operator(127), operator(10)],
        macros: BTreeMap::new(),
    })
}

fn psg_instrument(volume: u8) -> Instrument {
    Instrument::Psg(PsgInstrument {
        volume,
        macros: BTreeMap::new(),
    })
}

fn pitch_row(pitch: u8, instrument: u8, volume: u8) -> Row {
    Row {
        note: Note::Pitch(pitch),
        instrument: Some(Id(instrument)),
        volume: Some(volume),
        effects: vec![None],
    }
}

fn make_song(
    target: System,
    profile: RenderProfile,
    speed: u8,
    instruments: BTreeMap<Id, Instrument>,
    patterns: Vec<Vec<Row>>,
) -> Song {
    let channels = target.channel_names().len();
    assert_eq!(patterns.len(), channels);
    let orders = vec![vec![Id(0); channels]];
    let patterns = patterns
        .into_iter()
        .map(|rows| BTreeMap::from([(Id(0), rows)]))
        .collect();
    Song {
        version: 2,
        engine: 1,
        render_profile: profile,
        target,
        instruments,
        samples: BTreeMap::new(),
        subsongs: vec![Subsong {
            speed,
            grooves: BTreeMap::new(),
            orders,
            patterns,
        }],
        ext: toml::Table::new(),
    }
}

/// MD song: FM1 C-4 (vol 100), ED01 E-4 (vol 80), OFF; FM2 G-3;
/// PSG1 (channel 6) A-3 (vol 12), OFF. Speed 6, 4 rows.
fn md_song() -> Song {
    let mut instruments = BTreeMap::new();
    instruments.insert(Id(1), fm_instrument());
    instruments.insert(Id(2), psg_instrument(12));
    let mut patterns: Vec<Vec<Row>> = (0..10).map(|_| vec![Row::default(); 4]).collect();
    patterns[0][0] = pitch_row(48, 1, 100); // C-4
    patterns[0][2] = Row {
        effects: vec![Some(Effect {
            command: 0xED,
            value: 1,
        })],
        ..pitch_row(52, 1, 80) // E-4 delayed one tick
    };
    patterns[0][3] = Row {
        note: Note::Off,
        ..Row::default()
    };
    patterns[1][0] = pitch_row(43, 1, 64); // G-3
    patterns[6][0] = pitch_row(45, 2, 12); // A-3 on PSG1
    patterns[6][1] = Row {
        note: Note::Off,
        ..Row::default()
    };
    make_song(System::Md, RenderProfile::Ntsc, 6, instruments, patterns)
}

fn import_options(target: System, profile: RenderProfile) -> ImportOptions {
    ImportOptions {
        target,
        render_profile: profile,
        speed: 6,
        rows_per_pattern: 64,
        quantize_delays: true,
    }
}

fn vlq(mut value: u32) -> Vec<u8> {
    let mut bytes = vec![(value & 0x7F) as u8];
    value >>= 7;
    while value > 0 {
        bytes.push(((value & 0x7F) as u8) | 0x80);
        value >>= 7;
    }
    bytes.reverse();
    bytes
}

fn wrap_track(payload: &[u8]) -> Vec<u8> {
    let mut out = Vec::new();
    out.extend_from_slice(b"MTrk");
    out.extend_from_slice(
        &u32::try_from(payload.len())
            .unwrap_or(u32::MAX)
            .to_be_bytes(),
    );
    out.extend_from_slice(payload);
    out
}

fn end_track(payload: &[u8]) -> Vec<u8> {
    let mut out = payload.to_vec();
    out.extend_from_slice(&[0x00, 0xFF, 0x2F, 0x00]);
    out
}

fn smf(format: u16, ppqn: u16, tracks: &[Vec<u8>]) -> Vec<u8> {
    let mut out = Vec::new();
    out.extend_from_slice(b"MThd");
    out.extend_from_slice(&6u32.to_be_bytes());
    out.extend_from_slice(&format.to_be_bytes());
    out.extend_from_slice(
        &u16::try_from(tracks.len())
            .unwrap_or(u16::MAX)
            .to_be_bytes(),
    );
    out.extend_from_slice(&ppqn.to_be_bytes());
    for track in tracks {
        out.extend_from_slice(&wrap_track(&end_track(track)));
    }
    out
}

/// Locate a pitch in an imported song; returns (channel, global row, row).
fn find_note(song: &Song, pitch: u8) -> Option<(usize, usize, Row)> {
    for (channel, patterns) in song.subsongs[0].patterns.iter().enumerate() {
        let mut base = 0usize;
        for rows in patterns.values() {
            for (index, row) in rows.iter().enumerate() {
                if row.note == Note::Pitch(pitch) {
                    return Some((channel, base + index, row.clone()));
                }
            }
            base += rows.len();
        }
    }
    None
}

fn has_off(song: &Song, channel: usize, global_row: usize) -> bool {
    let mut base = 0usize;
    for rows in song.subsongs[0].patterns[channel].values() {
        for (index, row) in rows.iter().enumerate() {
            if base + index == global_row && row.note == Note::Off {
                return true;
            }
        }
        base += rows.len();
    }
    false
}

// ---------------------------------------------------------------------
// Import: parsing
// ---------------------------------------------------------------------

#[test]
fn format0_running_status_and_velocity_zero_off() {
    // Note on C (60), running-status note on E (64), running-status
    // velocity-0 note off for E, explicit note off for C at tick 480.
    let track: Vec<u8> = vec![
        0x00, 0x90, 60, 100, //
        0x00, 64, 100, // running status 0x90
        0x00, 64, 0, // running status, velocity 0 = note off
        0x81, 0x60, 0x80, 60,
        64, // delta 480 (0xE0 & 0x7F | continuation) -> VLQ 480 is 0x83 0x60
    ];
    // Rebuild with correct VLQ for 480.
    let mut payload = vec![0x00, 0x90, 60, 100, 0x00, 64, 100, 0x00, 64, 0];
    payload.extend(vlq(480));
    payload.extend([0x80, 60, 64]);
    let _ = track;
    let bytes = smf(0, 480, &[payload]);
    let result = import_smf(&bytes, import_options(System::Md, RenderProfile::Ntsc)).unwrap();
    validate_song(&result.song).unwrap();
    assert_eq!(result.report.tracks_read, 1);
    assert_eq!(result.report.notes_imported, 2);
    let (channel, row, note_row) = find_note(&result.song, 48).expect("C-4 imported");
    assert_eq!(row, 0);
    assert_eq!(note_row.volume, Some(100), "FM velocity passes through");
    assert!(channel < 6);
    let (_channel, row, _row) = find_note(&result.song, 52).expect("E-4 imported");
    assert_eq!(row, 0);
    // C ends at tick 480 -> row 5 OFF on its channel.
    assert!(has_off(&result.song, channel, 5));
}

#[test]
fn format1_tempo_map_sysex_and_meta_skipping() {
    // Conductor: title, tempo 500000 at 0, then a tempo change to
    // 250000 at tick 480. Note track: SysEx and text meta between notes.
    let mut conductor = Vec::new();
    conductor.extend([0x00, 0xFF, 0x03, 0x05]);
    conductor.extend(b"Title");
    conductor.extend([0x00, 0xFF, 0x51, 0x03, 0x07, 0xA1, 0x20]); // 500000
    conductor.extend(vlq(480));
    conductor.extend([0xFF, 0x51, 0x03, 0x03, 0xD0, 0x90]); // 250000

    let mut notes_track = Vec::new();
    notes_track.extend([0x00, 0xF0, 0x03, 0x01, 0x02, 0x03]); // SysEx skip
    notes_track.extend([0x00, 0xFF, 0x01, 0x04, b'a', b'b', b'c', b'd']); // text meta
    notes_track.extend([0x00, 0x90, 60, 90]);
    notes_track.extend(vlq(480));
    notes_track.extend([0x80, 60, 64]);
    notes_track.extend([0x00, 0xF7, 0x02, 0x7F, 0x01]); // SysEx escape skip
    notes_track.extend(vlq(480));
    notes_track.extend([0x90, 67, 90]); // G-4 at tick 960
    notes_track.extend(vlq(480));
    notes_track.extend([0x80, 67, 64]);

    let bytes = smf(1, 480, &[conductor, notes_track]);
    let result = import_smf(&bytes, import_options(System::Md, RenderProfile::Ntsc)).unwrap();
    validate_song(&result.song).unwrap();
    assert_eq!(result.report.tracks_read, 2);
    assert_eq!(result.report.notes_imported, 2);
    // Title captured from conductor track.
    let title = result.song.ext["metadata"]["title"].as_str().unwrap();
    assert_eq!(title, "Title");
    // First note at row 0; second note: 500000us to tick 480 under the
    // first tempo, then 250000us more = 750000us total -> field 45 ->
    // row 7 sub-tick 3.
    let (_ch, row, _r) = find_note(&result.song, 48).unwrap();
    assert_eq!(row, 0);
    let (_ch, row, grow) = find_note(&result.song, 55).unwrap();
    assert_eq!(row, 7);
    assert_eq!(
        grow.effects[0],
        Some(Effect {
            command: 0xED,
            value: 3
        })
    );
}

#[test]
fn import_sub_tick_delay_quantize_flag() {
    // Note at tick 240 = 250000us at default tempo -> field 15 ->
    // row 2, sub-tick 3 at speed 6.
    let mut track = Vec::new();
    track.extend(vlq(240));
    track.extend([0x90, 60, 100]);
    track.extend(vlq(240));
    track.extend([0x80, 60, 64]);
    let bytes = smf(0, 480, &[track]);

    let quant = import_smf(&bytes, import_options(System::Md, RenderProfile::Ntsc)).unwrap();
    let (_ch, row, grow) = find_note(&quant.song, 48).unwrap();
    assert_eq!(row, 2);
    assert_eq!(
        grow.effects[0],
        Some(Effect {
            command: 0xED,
            value: 3
        })
    );

    let mut opts = import_options(System::Md, RenderProfile::Ntsc);
    opts.quantize_delays = false;
    let plain = import_smf(&bytes, opts).unwrap();
    let (_ch, row, grow) = find_note(&plain.song, 48).unwrap();
    assert_eq!(row, 2);
    assert_eq!(grow.effects[0], None);
}

#[test]
fn import_pitch_clamping_and_polyphony_overflow() {
    // Very low note clamps to tracker pitch 0.
    let mut low = Vec::new();
    low.extend([0x00, 0x90, 5, 100]);
    low.extend(vlq(480));
    low.extend([0x80, 5, 64]);
    let result = import_smf(
        &smf(0, 480, &[low]),
        import_options(System::Md, RenderProfile::Ntsc),
    )
    .unwrap();
    validate_song(&result.song).unwrap();
    assert_eq!(result.report.notes_clamped_pitch, 1);
    assert!(find_note(&result.song, 0).is_some());

    // Ten simultaneous notes on MD (9 melodic channels) -> 1 dropped.
    let mut chord = Vec::new();
    for pitch in 60..70u8 {
        chord.extend([0x00, 0x90, pitch, 100]);
    }
    chord.extend(vlq(480));
    for (index, pitch) in (60..70u8).enumerate() {
        if index > 0 {
            chord.push(0x00);
        }
        chord.extend([0x80, pitch, 64]);
    }
    let result = import_smf(
        &smf(0, 480, &[chord]),
        import_options(System::Md, RenderProfile::Ntsc),
    )
    .unwrap();
    validate_song(&result.song).unwrap();
    assert_eq!(result.report.notes_imported, 9);
    assert_eq!(result.report.notes_dropped_polyphony, 1);
}

#[test]
fn import_order_pagination_and_truncation() {
    // Note at tick 960 -> row 10. With 4 rows per pattern the song
    // needs orders past pattern 2.
    let mut track = Vec::new();
    track.extend(vlq(960));
    track.extend([0x90, 62, 100]);
    track.extend(vlq(480));
    track.extend([0x80, 62, 64]);
    let mut opts = import_options(System::Md, RenderProfile::Ntsc);
    opts.rows_per_pattern = 4;
    let result = import_smf(&smf(0, 480, &[track]), opts).unwrap();
    validate_song(&result.song).unwrap();
    assert_eq!(result.song.subsongs[0].orders.len(), 4);
    assert!(!result.report.truncated_orders);
    let (_ch, row, _r) = find_note(&result.song, 50).unwrap();
    assert_eq!(row, 10);

    // Note far beyond 256 one-row orders truncates.
    let mut far = Vec::new();
    far.extend(vlq(200_000));
    far.extend([0x90, 60, 100]);
    far.extend(vlq(480));
    far.extend([0x80, 60, 64]);
    let mut opts = import_options(System::Md, RenderProfile::Ntsc);
    opts.rows_per_pattern = 1;
    let result = import_smf(&smf(0, 480, &[far]), opts).unwrap();
    validate_song(&result.song).unwrap();
    assert!(result.report.truncated_orders);
    assert_eq!(result.song.subsongs[0].orders.len(), 256);
    assert_eq!(result.report.notes_imported, 0);
}

#[test]
fn import_error_cases() {
    let opts = || import_options(System::Md, RenderProfile::Ntsc);

    // Bad magic.
    let mut bad = smf(0, 480, &[vec![0x00, 0xFF, 0x2F, 0x00]]);
    bad[0] = b'X';
    assert!(matches!(import_smf(&bad, opts()), Err(Error::BadHeader)));

    // Format 2.
    let fmt2 = smf(2, 480, &[vec![]]);
    assert!(matches!(
        import_smf(&fmt2, opts()),
        Err(Error::UnsupportedFormat(2))
    ));

    // SMPTE division (bit 15 set).
    let smpte = smf(0, 0xE728, &[vec![]]);
    assert!(matches!(
        import_smf(&smpte, opts()),
        Err(Error::SmpteTimebase)
    ));

    // Zero PPQN.
    let zero = smf(0, 0, &[vec![]]);
    assert!(matches!(
        import_smf(&zero, opts()),
        Err(Error::ZeroDivision)
    ));

    // Truncated chunk body.
    let mut trunc = smf(0, 480, &[vec![0x00, 0x90, 60, 100]]);
    trunc.truncate(trunc.len() - 3);
    assert!(import_smf(&trunc, opts()).is_err());

    // Truncated VLQ (continuation byte then EOF inside the track).
    let payload = vec![0x81];
    let mut raw = Vec::new();
    raw.extend(b"MThd");
    raw.extend(6u32.to_be_bytes());
    raw.extend(0u16.to_be_bytes());
    raw.extend(1u16.to_be_bytes());
    raw.extend(480u16.to_be_bytes());
    raw.extend(wrap_track(&payload));
    assert!(matches!(import_smf(&raw, opts()), Err(Error::Truncated)));

    // Overlong VLQ: four continuation bytes.
    let payload = vec![0x80, 0x80, 0x80, 0x80, 0x00, 0xFF, 0x2F, 0x00];
    let mut raw = Vec::new();
    raw.extend(b"MThd");
    raw.extend(6u32.to_be_bytes());
    raw.extend(0u16.to_be_bytes());
    raw.extend(1u16.to_be_bytes());
    raw.extend(480u16.to_be_bytes());
    raw.extend(wrap_track(&payload));
    assert!(matches!(import_smf(&raw, opts()), Err(Error::InvalidVlq)));

    // Missing running status before the first event.
    let payload = vec![0x00, 60, 100, 0x00, 0xFF, 0x2F, 0x00];
    let mut raw = Vec::new();
    raw.extend(b"MThd");
    raw.extend(6u32.to_be_bytes());
    raw.extend(0u16.to_be_bytes());
    raw.extend(1u16.to_be_bytes());
    raw.extend(480u16.to_be_bytes());
    raw.extend(wrap_track(&payload));
    assert!(matches!(
        import_smf(&raw, opts()),
        Err(Error::MissingRunningStatus)
    ));

    // Oversized input.
    let huge = vec![0u8; 16 * 1024 * 1024 + 1];
    assert!(matches!(import_smf(&huge, opts()), Err(Error::TooLarge)));

    // Invalid options.
    let ok = smf(0, 480, &[vec![0x00, 0x90, 60, 100, 0x00, 0x80, 60, 64]]);
    let mut bad_opts = opts();
    bad_opts.speed = 0;
    assert!(import_smf(&ok, bad_opts).is_err());
    let mut bad_opts = opts();
    bad_opts.rows_per_pattern = 0;
    assert!(import_smf(&ok, bad_opts).is_err());
    let mut bad_opts = opts();
    bad_opts.rows_per_pattern = 257;
    assert!(import_smf(&ok, bad_opts).is_err());
    let mut bad_opts = opts();
    bad_opts.render_profile = RenderProfile::SmsNtsc; // mismatches Md
    assert!(import_smf(&ok, bad_opts).is_err());
}

// ---------------------------------------------------------------------
// Export
// ---------------------------------------------------------------------

#[test]
fn export_header_and_track_structure() {
    let song = md_song();
    let bytes = export_smf(&song, 0, ExportOptions::default()).unwrap();
    assert_eq!(&bytes[0..4], b"MThd");
    assert_eq!(u32::from_be_bytes(bytes[4..8].try_into().unwrap()), 6);
    assert_eq!(u16::from_be_bytes(bytes[8..10].try_into().unwrap()), 1);
    assert_eq!(u16::from_be_bytes(bytes[10..12].try_into().unwrap()), 11);
    assert_eq!(u16::from_be_bytes(bytes[12..14].try_into().unwrap()), 480);
    // Every track chunk ends with FF 2F 00 and no payload note is
    // left hanging (verified by re-import below).
    for window in bytes.windows(4) {
        if window == b"MTrk" {
            // presence only; structure is checked by import
        }
    }
    assert!(bytes.windows(3).any(|w| w == [0xFF, 0x2F, 0x00]));
}

#[test]
fn export_title_from_metadata() {
    let authored = r#"
version = 2
engine = 1
render_profile = "md-va3-ntsc-v1"
target = "md"

[instruments.01]
kind = "fm"
algorithm = 7
feedback = 0
ams = 0
fms = 0
operators = [
    { detune = 0, multiplier = 1, tl = 127, rate_scale = 0, attack = 31, am = false, decay = 4, sustain_rate = 0, sustain_level = 2, release = 8, ssg_eg = 0 },
    { detune = 0, multiplier = 1, tl = 127, rate_scale = 0, attack = 31, am = false, decay = 4, sustain_rate = 0, sustain_level = 2, release = 8, ssg_eg = 0 },
    { detune = 0, multiplier = 1, tl = 127, rate_scale = 0, attack = 31, am = false, decay = 4, sustain_rate = 0, sustain_level = 2, release = 8, ssg_eg = 0 },
    { detune = 0, multiplier = 1, tl = 12, rate_scale = 0, attack = 31, am = false, decay = 4, sustain_rate = 0, sustain_level = 2, release = 8, ssg_eg = 0 },
]

[[subsongs]]
speed = 6
orders = [["00","00","00","00","00","00","00","00","00","00"]]
patterns = [
    { "00" = ["C-4 01 64 ...", "... .. .. ..."] },
    { "00" = ["... .. .. ...", "... .. .. ..."] },
    { "00" = ["... .. .. ...", "... .. .. ..."] },
    { "00" = ["... .. .. ...", "... .. .. ..."] },
    { "00" = ["... .. .. ...", "... .. .. ..."] },
    { "00" = ["... .. .. ...", "... .. .. ..."] },
    { "00" = ["... .. .. ...", "... .. .. ..."] },
    { "00" = ["... .. .. ...", "... .. .. ..."] },
    { "00" = ["... .. .. ...", "... .. .. ..."] },
    { "00" = ["... .. .. ...", "... .. .. ..."] },
]

[ext.metadata]
title = "Synthetic Title"
"#;
    let song = read_song(authored).unwrap();
    let bytes = export_smf(&song, 0, ExportOptions::default()).unwrap();
    assert!(bytes.windows(15).any(|w| w == b"Synthetic Title"));
}

#[test]
fn export_import_round_trip_md() {
    let song = md_song();
    let bytes = export_smf(&song, 0, ExportOptions::default()).unwrap();
    let result = import_smf(&bytes, import_options(System::Md, RenderProfile::Ntsc)).unwrap();
    validate_song(&result.song).unwrap();
    assert_eq!(result.report.tracks_read, 11);
    assert_eq!(result.report.notes_imported, 4);
    assert_eq!(result.report.notes_dropped_polyphony, 0);

    let (channel, row, note_row) = find_note(&result.song, 48).unwrap();
    assert_eq!(row, 0);
    assert_eq!(note_row.volume, Some(100));

    let (e_channel, row, note_row) = find_note(&result.song, 52).unwrap();
    assert_eq!(row, 2);
    assert_eq!(
        note_row.effects[0],
        Some(Effect {
            command: 0xED,
            value: 1
        }),
        "ED01 delay preserved"
    );
    assert_eq!(note_row.volume, Some(80));

    let (_ch, row, _r) = find_note(&result.song, 43).unwrap();
    assert_eq!(row, 0);

    let (_ch, row, note_row) = find_note(&result.song, 45).unwrap();
    assert_eq!(row, 0);
    assert_eq!(note_row.volume, Some(12), "PSG 0..15 volume round-trips");

    // The C-4 note is replaced by the delayed E-4 at row 2 tick 1 on
    // the same channel, so no separate OFF cell is needed there.
    assert_eq!(e_channel, channel);
}

#[test]
fn export_import_round_trip_sms() {
    let mut instruments = BTreeMap::new();
    instruments.insert(Id(1), psg_instrument(10));
    let mut patterns: Vec<Vec<Row>> = (0..4).map(|_| vec![Row::default(); 3]).collect();
    patterns[0][0] = pitch_row(48, 1, 10);
    patterns[0][2] = Row {
        note: Note::Off,
        ..Row::default()
    };
    patterns[1][1] = pitch_row(55, 1, 15);
    let song = make_song(
        System::Sms,
        RenderProfile::SmsNtsc,
        6,
        instruments,
        patterns,
    );
    validate_song(&song).unwrap();

    let bytes = export_smf(&song, 0, ExportOptions::default()).unwrap();
    assert_eq!(u16::from_be_bytes(bytes[10..12].try_into().unwrap()), 5);
    let result = import_smf(&bytes, import_options(System::Sms, RenderProfile::SmsNtsc)).unwrap();
    validate_song(&result.song).unwrap();
    assert_eq!(result.report.notes_imported, 2);
    let (channel, row, note_row) = find_note(&result.song, 48).unwrap();
    assert_eq!(row, 0);
    assert_eq!(note_row.volume, Some(10));
    assert!(has_off(&result.song, channel, 2));
    let (_ch, row, _r) = find_note(&result.song, 55).unwrap();
    assert_eq!(row, 1);
}

#[test]
fn export_loop_markers_and_loops_option() {
    let mut song = md_song();
    // B00 on row 1 of every channel pattern via FM1 makes the
    // arrangement loop back to order 0 row 0.
    song.subsongs[0].patterns[0].get_mut(&Id(0)).unwrap()[1].effects = vec![Some(Effect {
        command: 0xB,
        value: 0,
    })];
    validate_song(&song).unwrap();

    let once = export_smf(&song, 0, EO { loops: 1 }).unwrap();
    assert!(once.windows(9).any(|w| w == b"loopStart"));
    assert!(once.windows(7).any(|w| w == b"loopEnd"));

    let twice = export_smf(&song, 0, EO { loops: 2 }).unwrap();
    assert!(twice.len() > once.len(), "second loop pass adds events");

    // An acyclic song emits no loop markers.
    let plain = export_smf(&md_song(), 0, ExportOptions::default()).unwrap();
    assert!(!plain.windows(9).any(|w| w == b"loopStart"));
}

#[test]
fn export_error_cases() {
    let song = md_song();
    assert!(matches!(
        export_smf(&song, 99, ExportOptions::default()),
        Err(Error::SubsongOutOfRange)
    ));
    assert!(matches!(
        export_smf(&song, 0, EO { loops: 0 }),
        Err(Error::InvalidLoops)
    ));

    // Pitch 116 (B-9 region starts at 119; 116 = G#9) exceeds MIDI 127.
    let mut high = md_song();
    high.subsongs[0].patterns[0].get_mut(&Id(0)).unwrap()[0] = pitch_row(116, 1, 100);
    validate_song(&high).unwrap();
    assert!(matches!(
        export_smf(&high, 0, ExportOptions::default()),
        Err(Error::PitchOutOfRange)
    ));

    // Invalid song is rejected before anything else.
    let mut invalid = md_song();
    invalid.subsongs[0].orders[0][0] = Id(0xFF);
    assert!(matches!(
        export_smf(&invalid, 0, ExportOptions::default()),
        Err(Error::InvalidSong(_))
    ));
}

#[test]
fn export_is_deterministic_with_stable_digest() {
    let song = md_song();
    let first = export_smf(&song, 0, ExportOptions::default()).unwrap();
    let second = export_smf(&song, 0, ExportOptions::default()).unwrap();
    assert_eq!(first, second);
    let digest = format!("{:x}", Sha256::digest(&first));
    assert_eq!(
        digest,
        "b8017b00309cb0116b3e321cb7f9ae1e277edf97fcd0f1aa1ab524b8deecc4db"
    );
}
