// SPDX-License-Identifier: MPL-2.0
use sha2::{Digest, Sha256};
use std::collections::BTreeMap;
use top_music::format::{read_song, validate_song};
use top_music::midi::{
    Error, ExportOptions, ExportOptions as EO, ImportOptions, export_smf, import_smf,
};
use top_music::{
    DacInstrument, Effect, Expansion, FmInstrument, Id, Instrument, Note, Operator, PsgInstrument,
    RenderProfile, RhythmInstrument, Row, SCHEMA, Sample, Song, Subsong, System,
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
        version: SCHEMA,
        engine: 1,
        render_profile: profile,
        target,
        expansion: Expansion::None,
        pwm_rate: None,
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
    find_off(song, channel, global_row).is_some()
}

fn find_off(song: &Song, channel: usize, global_row: usize) -> Option<Row> {
    let mut base = 0usize;
    for rows in song.subsongs[0].patterns[channel].values() {
        for (index, row) in rows.iter().enumerate() {
            if base + index == global_row && row.note == Note::Off {
                return Some(row.clone());
            }
        }
        base += rows.len();
    }
    None
}

#[derive(Clone, Debug, Eq, PartialEq)]
struct ParsedNote {
    start_tick: u64,
    end_tick: u64,
    channel: u8,
    pitch: u8,
    velocity: u8,
}

#[derive(Clone, Debug, Eq, PartialEq)]
struct ParsedTrack {
    name: Option<String>,
    tempos: Vec<(u64, u32)>,
    markers: Vec<(u64, String)>,
    programs: Vec<(u64, u8, u8)>,
    notes: Vec<ParsedNote>,
    total_ticks: u64,
}

#[derive(Clone, Debug, Eq, PartialEq)]
struct ParsedMidi {
    format: u16,
    track_count: u16,
    ppqn: u16,
    tracks: Vec<ParsedTrack>,
}

fn read_vlq_test(data: &[u8], pos: &mut usize) -> u32 {
    let mut val = 0u32;
    for _ in 0..4 {
        let b = data[*pos];
        *pos += 1;
        val = (val << 7) | u32::from(b & 0x7F);
        if b & 0x80 == 0 {
            return val;
        }
    }
    panic!("overlong VLQ in exported track");
}

fn decode_track_independent(payload: &[u8]) -> ParsedTrack {
    let mut cursor = 0usize;
    let mut tick = 0u64;
    let mut running = None;
    let mut name = None;
    let mut tempos = Vec::new();
    let mut markers = Vec::new();
    let mut programs = Vec::new();
    let mut notes = Vec::new();
    let mut active: BTreeMap<(u8, u8), (u64, u8)> = BTreeMap::new();
    let mut saw_eot = false;
    while cursor < payload.len() {
        tick += u64::from(read_vlq_test(payload, &mut cursor));
        let first = payload[cursor];
        cursor += 1;
        let (status, mut d) = if first < 0x80 {
            (running.unwrap(), Some(first))
        } else {
            running = (first < 0xF0).then_some(first);
            (first, None)
        };
        let mut next_data = || -> u8 {
            d.take().unwrap_or_else(|| {
                let b = payload[cursor];
                cursor += 1;
                b
            })
        };
        match status {
            0x80..=0x9F => {
                let ch = status & 0x0F;
                let pitch = next_data();
                let vel = next_data();
                assert!(pitch < 0x80 && vel < 0x80);
                if status >= 0x90 && vel > 0 {
                    assert!(
                        active.insert((ch, pitch), (tick, vel)).is_none(),
                        "overlapping active note on ch {ch} pitch {pitch}"
                    );
                } else {
                    let (start_tick, on_vel) = active
                        .remove(&(ch, pitch))
                        .expect("paired note off for active note");
                    notes.push(ParsedNote {
                        start_tick,
                        end_tick: tick,
                        channel: ch,
                        pitch,
                        velocity: on_vel,
                    });
                }
            }
            0xC0..=0xCF => {
                let prog = next_data();
                assert!(prog < 0x80);
                programs.push((tick, status & 0x0F, prog));
            }
            0xFF => {
                let meta = payload[cursor];
                cursor += 1;
                let mlen = usize::try_from(read_vlq_test(payload, &mut cursor)).unwrap();
                let mdata = &payload[cursor..cursor + mlen];
                cursor += mlen;
                match meta {
                    0x03 if name.is_none() => {
                        name = Some(String::from_utf8(mdata.to_vec()).unwrap());
                    }
                    0x06 => markers.push((tick, String::from_utf8(mdata.to_vec()).unwrap())),
                    0x51 => {
                        assert_eq!(mdata.len(), 3);
                        tempos.push((tick, u32::from_be_bytes([0, mdata[0], mdata[1], mdata[2]])));
                    }
                    0x2F => {
                        assert_eq!(mlen, 0);
                        assert_eq!(cursor, payload.len(), "FF 2F 00 must end track chunk");
                        saw_eot = true;
                    }
                    _ => {}
                }
            }
            other => panic!("unexpected status byte {other:#04x}"),
        }
    }
    assert!(saw_eot, "every MTrk must end with FF 2F 00");
    assert!(active.is_empty(), "every note must be closed before EOT");
    ParsedTrack {
        name,
        tempos,
        markers,
        programs,
        notes,
        total_ticks: tick,
    }
}

fn parse_smf_independent(bytes: &[u8]) -> ParsedMidi {
    assert_eq!(&bytes[0..4], b"MThd");
    assert_eq!(u32::from_be_bytes(bytes[4..8].try_into().unwrap()), 6);
    let format = u16::from_be_bytes(bytes[8..10].try_into().unwrap());
    let track_count = u16::from_be_bytes(bytes[10..12].try_into().unwrap());
    let ppqn = u16::from_be_bytes(bytes[12..14].try_into().unwrap());
    let mut pos = 14usize;
    let mut tracks = Vec::new();
    while pos < bytes.len() {
        assert_eq!(&bytes[pos..pos + 4], b"MTrk");
        let len = usize::try_from(u32::from_be_bytes(
            bytes[pos + 4..pos + 8].try_into().unwrap(),
        ))
        .unwrap();
        pos += 8;
        tracks.push(decode_track_independent(&bytes[pos..pos + len]));
        pos += len;
    }
    assert_eq!(pos, bytes.len());
    assert_eq!(tracks.len(), usize::from(track_count));
    ParsedMidi {
        format,
        track_count,
        ppqn,
        tracks,
    }
}

// ---------------------------------------------------------------------
// Import: parsing
// ---------------------------------------------------------------------

#[test]
fn format0_running_status_and_velocity_zero_off() {
    // Note on C (60), running-status note on E (64), running-status
    // velocity-0 note off for E, explicit note off for C at tick 480.
    let mut payload = vec![0x00, 0x90, 60, 100, 0x00, 64, 100, 0x00, 64, 0];
    payload.extend(vlq(480));
    payload.extend([0x80, 60, 64]);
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
}

#[test]
fn import_payload_and_header_errors() {
    let opts = || import_options(System::Md, RenderProfile::Ntsc);

    // Truncated SysEx payload.
    let sysex_trunc = smf(0, 480, &[vec![0x00, 0xF0, 0x20, 0x01]]);
    assert!(matches!(
        import_smf(&sysex_trunc, opts()),
        Err(Error::Truncated)
    ));

    // Truncated meta payload.
    let meta_trunc = smf(0, 480, &[vec![0x00, 0xFF, 0x01, 0x20, b'a', b'b']]);
    assert!(matches!(
        import_smf(&meta_trunc, opts()),
        Err(Error::Truncated)
    ));

    // Invalid data byte (>= 0x80) inside note data.
    let bad_data = smf(0, 480, &[vec![0x00, 0x90, 0x80, 100]]);
    assert!(matches!(
        import_smf(&bad_data, opts()),
        Err(Error::InvalidData)
    ));

    // Invalid data byte inside system-common 0xF1.
    let bad_sys = smf(0, 480, &[vec![0x00, 0xF1, 0x80]]);
    assert!(matches!(
        import_smf(&bad_sys, opts()),
        Err(Error::InvalidData)
    ));

    // Declared track count mismatch.
    let mut mismatch = smf(1, 480, &[vec![]]);
    mismatch[11] = 2; // declares 2 tracks, only 1 present
    assert!(matches!(
        import_smf(&mismatch, opts()),
        Err(Error::TrackCountMismatch)
    ));

    // Too-short MThd header length (< 6).
    let mut short_hdr = smf(0, 480, &[vec![]]);
    short_hdr[7] = 4;
    assert!(matches!(
        import_smf(&short_hdr, opts()),
        Err(Error::BadHeader)
    ));

    // MThd declares header length past EOF.
    let mut trunc_hdr = smf(0, 480, &[vec![]]);
    trunc_hdr[7] = 10;
    trunc_hdr.truncate(14);
    assert!(matches!(
        import_smf(&trunc_hdr, opts()),
        Err(Error::Truncated)
    ));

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
    let parsed = parse_smf_independent(&bytes);
    assert_eq!(parsed.format, 1);
    assert_eq!(parsed.track_count, 11);
    assert_eq!(parsed.ppqn, 480);

    // Conductor track: NTSC initial tempo (400,516 us/qn) and no loop markers.
    let conductor = &parsed.tracks[0];
    assert_eq!(conductor.tempos, vec![(0, 400_516)]);
    assert!(conductor.markers.is_empty());
    assert_eq!(conductor.total_ticks, 480);

    // Channel tracks verify program changes and exact note-on/off ticks.
    assert_eq!(parsed.tracks[1].name.as_deref(), Some("FM1"));
    assert_eq!(parsed.tracks[1].programs, vec![(0, 0, 1)]);
    assert_eq!(
        parsed.tracks[1].notes,
        vec![
            ParsedNote {
                start_tick: 0,
                end_tick: 260,
                channel: 0,
                pitch: 60,
                velocity: 100,
            },
            ParsedNote {
                start_tick: 260,
                end_tick: 360,
                channel: 0,
                pitch: 64,
                velocity: 80,
            },
        ]
    );
    assert_eq!(parsed.tracks[2].name.as_deref(), Some("FM2"));
    assert_eq!(
        parsed.tracks[2].notes,
        vec![ParsedNote {
            start_tick: 0,
            end_tick: 480,
            channel: 1,
            pitch: 55,
            velocity: 64,
        }]
    );
    assert_eq!(parsed.tracks[7].name.as_deref(), Some("PSG1"));
    assert_eq!(parsed.tracks[7].programs, vec![(0, 6, 2)]);
    assert_eq!(
        parsed.tracks[7].notes,
        vec![ParsedNote {
            start_tick: 0,
            end_tick: 120,
            channel: 6,
            pitch: 57,
            velocity: 102,
        }]
    );
}

#[test]
fn import_sub_row_polyphony_separation_and_clamped_counts() {
    // Note A spans fields 0..33 (row 5, sub 3); note B starts at field 30
    // (row 5, sub 0). Because they overlap in fields 30..33, B must move
    // to a second channel and A keeps its row-5 ED03 OFF.
    let mut track = Vec::new();
    track.extend([0x00, 0xFF, 0x51, 0x03, 0x06, 0x1C, 0x84]); // NTSC tempo: 1 field = 20 ticks
    track.extend([0x00, 0x90, 60, 100]); // note A on at field 0
    track.extend(vlq(600)); // delta 600 -> tick 600 = field 30 (row 5, sub 0)
    track.extend([0x90, 64, 90]); // note B on
    track.extend(vlq(60)); // delta 60 -> tick 660 = field 33 (row 5, sub 3)
    track.extend([0x80, 60, 64]); // note A off
    track.extend(vlq(180)); // delta 180 -> tick 840 = field 42
    track.extend([0x80, 64, 64]); // note B off
    let bytes = smf(0, 480, &[track]);

    let result = import_smf(&bytes, import_options(System::Md, RenderProfile::Ntsc)).unwrap();
    validate_song(&result.song).unwrap();
    assert_eq!(result.report.notes_imported, 2);
    assert_eq!(result.report.notes_dropped_polyphony, 0);
    let (ch_a, row_a, _) = find_note(&result.song, 48).unwrap();
    let (ch_b, row_b, _) = find_note(&result.song, 52).unwrap();
    assert_ne!(
        ch_a, ch_b,
        "sub-row overlap must allocate distinct channels"
    );
    assert_eq!(row_a, 0);
    assert_eq!(row_b, 5);
    let off_a = find_off(&result.song, ch_a, 5).expect("A retains its row-5 OFF");
    assert_eq!(
        off_a.effects[0],
        Some(Effect {
            command: 0xED,
            value: 3,
        })
    );

    // Saturate all 9 MD melodic channels on fields 0..33, then introduce a 10th
    // clamped low note (MIDI pitch 5) overlapping on field 30..42: dropped for
    // polyphony, yet counted in notes_clamped_pitch.
    let mut sat = Vec::new();
    sat.extend([0x00, 0xFF, 0x51, 0x03, 0x06, 0x1C, 0x84]);
    for pitch in 60..69u8 {
        sat.extend([0x00, 0x90, pitch, 100]);
    }
    sat.extend(vlq(600));
    sat.extend([0x90, 5, 100]); // clamped pitch dropped due to sub-row overlap
    sat.extend(vlq(60));
    for (idx, pitch) in (60..69u8).enumerate() {
        if idx > 0 {
            sat.push(0x00);
        }
        sat.extend([0x80, pitch, 64]);
    }
    sat.extend(vlq(180));
    sat.extend([0x80, 5, 64]);
    let sat_res = import_smf(
        &smf(0, 480, &[sat]),
        import_options(System::Md, RenderProfile::Ntsc),
    )
    .unwrap();
    assert_eq!(sat_res.report.notes_imported, 9);
    assert_eq!(sat_res.report.notes_dropped_polyphony, 1);
    assert_eq!(sat_res.report.notes_clamped_pitch, 1);

    // Clamped note dropped by order truncation also counts in notes_clamped_pitch.
    let mut trunc_low = Vec::new();
    trunc_low.extend(vlq(200_000));
    trunc_low.extend([0x90, 5, 100]);
    trunc_low.extend(vlq(240));
    trunc_low.extend([0x80, 5, 64]);
    let mut trunc_opts = import_options(System::Md, RenderProfile::Ntsc);
    trunc_opts.rows_per_pattern = 1;
    let trunc_res = import_smf(&smf(0, 480, &[trunc_low]), trunc_opts).unwrap();
    assert!(trunc_res.report.truncated_orders);
    assert_eq!(trunc_res.report.notes_imported, 0);
    assert_eq!(trunc_res.report.notes_clamped_pitch, 1);
}

#[test]
fn export_expansions_mega_cd_and_32x() {
    // Mega CD 18-channel expansion: PCM1..8 included, PCM vol 255 -> 127,
    // and melodic channels past 15 stay within MIDI channels 0..=15.
    let pcm_sample = Sample {
        rate: 11_025,
        pcm: vec![0x80; 64],
        loop_bounds: None,
    };
    let mut mcd_rows: Vec<Vec<Row>> = (0..18).map(|_| vec![Row::default(); 2]).collect();
    mcd_rows[9][0] = pitch_row(40, 2, 12); // MD Noise on MIDI ch 9
    mcd_rows[10][0] = pitch_row(48, 3, 255); // PCM1
    mcd_rows[16][0] = pitch_row(50, 3, 128); // PCM7 -> wraps safely into MIDI ch 0..=15
    mcd_rows[17][0] = pitch_row(52, 3, 255); // PCM8
    let mut mcd_instruments = BTreeMap::from([
        (Id(1), fm_instrument()),
        (Id(2), psg_instrument(12)),
        (
            Id(3),
            Instrument::Pcm(DacInstrument {
                sample: Id(0),
                root_note: 48,
            }),
        ),
    ]);
    let mut mcd = Song {
        version: SCHEMA,
        engine: 1,
        render_profile: RenderProfile::Ntsc,
        target: System::Md,
        expansion: Expansion::MegaCd,
        pwm_rate: None,
        instruments: mcd_instruments.clone(),
        samples: BTreeMap::from([(Id(0), pcm_sample)]),
        subsongs: vec![Subsong {
            speed: 6,
            grooves: BTreeMap::new(),
            orders: vec![vec![Id(0); 18]],
            patterns: mcd_rows
                .into_iter()
                .map(|rows| BTreeMap::from([(Id(0), rows)]))
                .collect(),
        }],
        ext: toml::Table::new(),
    };
    validate_song(&mcd).unwrap();
    let parsed_mcd = parse_smf_independent(&export_smf(&mcd, 0, EO::default()).unwrap());
    assert_eq!(parsed_mcd.track_count, 19);
    assert_eq!(parsed_mcd.tracks[10].name.as_deref(), Some("Noise"));
    assert_eq!(parsed_mcd.tracks[10].notes[0].channel, 9);
    assert_eq!(parsed_mcd.tracks[10].notes[0].pitch, 52);
    assert_eq!(parsed_mcd.tracks[11].name.as_deref(), Some("PCM1"));
    assert_eq!(parsed_mcd.tracks[11].notes[0].velocity, 127);
    assert_eq!(parsed_mcd.tracks[17].name.as_deref(), Some("PCM7"));
    assert_eq!(parsed_mcd.tracks[17].notes[0].channel, 0);
    assert_eq!(parsed_mcd.tracks[17].notes[0].velocity, 64);
    assert_eq!(parsed_mcd.tracks[18].name.as_deref(), Some("PCM8"));
    assert_eq!(parsed_mcd.tracks[18].notes[0].channel, 1);

    // 32X 12-channel expansion.
    mcd_instruments.remove(&Id(3));
    mcd_instruments.insert(
        Id(4),
        Instrument::Pwm(DacInstrument {
            sample: Id(0),
            root_note: 48,
        }),
    );
    let mut x32_rows: Vec<Vec<Row>> = (0..12).map(|_| vec![Row::default(); 2]).collect();
    x32_rows[10][0] = pitch_row(48, 4, 15);
    x32_rows[11][0] = pitch_row(60, 4, 15);
    mcd.expansion = Expansion::X32;
    mcd.pwm_rate = Some(22_050);
    mcd.instruments = mcd_instruments;
    mcd.subsongs[0].orders = vec![vec![Id(0); 12]];
    mcd.subsongs[0].patterns = x32_rows
        .into_iter()
        .map(|rows| BTreeMap::from([(Id(0), rows)]))
        .collect();
    validate_song(&mcd).unwrap();
    let parsed_x32 = parse_smf_independent(&export_smf(&mcd, 0, EO::default()).unwrap());
    assert_eq!(parsed_x32.track_count, 13);
    assert_eq!(parsed_x32.tracks[11].name.as_deref(), Some("PWM L"));
    assert_eq!(parsed_x32.tracks[11].notes[0].velocity, 127);
    assert_eq!(parsed_x32.tracks[12].name.as_deref(), Some("PWM R"));
}

#[test]
fn export_program_map_pal_tempo_effects_and_limits() {
    // Program mapping avoids aliasing Id(128) onto Id(0), plus PAL tempo,
    // ECxx cut, Fxx speed, 09xx groove, Dxx break, Bxx non-zero order jump,
    // and pitch 115 boundary (MIDI 127).
    let mut fx_song = md_song();
    fx_song.render_profile = RenderProfile::Pal;
    fx_song.instruments.insert(Id(0), fm_instrument());
    fx_song.instruments.insert(Id(128), fm_instrument());
    let mut o0: Vec<Vec<Row>> = (0..10).map(|_| vec![Row::default(); 3]).collect();
    let mut o1: Vec<Vec<Row>> = (0..10).map(|_| vec![Row::default(); 3]).collect();
    o0[0][0] = Row {
        effects: vec![Some(Effect {
            command: 0x0F,
            value: 4,
        })],
        ..pitch_row(115, 0, 127)
    };
    o0[0][1] = Row {
        effects: vec![Some(Effect {
            command: 0xEC,
            value: 2,
        })],
        ..Row::default()
    };
    o0[0][2] = Row {
        note: Note::Empty,
        instrument: None,
        volume: None,
        effects: vec![Some(Effect {
            command: 0x09,
            value: 1,
        })],
    };
    o0[1][2] = Row {
        note: Note::Empty,
        instrument: None,
        volume: None,
        effects: vec![Some(Effect {
            command: 0x0D,
            value: 1,
        })],
    };
    o1[0][1] = pitch_row(48, 128, 100);
    o1[0][2] = Row {
        effects: vec![Some(Effect {
            command: 0x0B,
            value: 1,
        })],
        ..Row::default()
    };
    fx_song.subsongs[0].grooves = BTreeMap::from([(Id(1), vec![3, 5])]);
    fx_song.subsongs[0].orders = vec![vec![Id(0); 10], vec![Id(1); 10]];
    fx_song.subsongs[0].patterns = (0..10)
        .map(|ch| BTreeMap::from([(Id(0), o0[ch].clone()), (Id(1), o1[ch].clone())]))
        .collect();
    validate_song(&fx_song).unwrap();
    let parsed_fx = parse_smf_independent(&export_smf(&fx_song, 0, EO::default()).unwrap());
    assert_eq!(parsed_fx.tracks[0].tempos, vec![(0, 482_883)]);
    assert!(
        parsed_fx.tracks[0]
            .markers
            .iter()
            .any(|(_, m)| m == "loopStart")
    );
    assert_eq!(
        parsed_fx.tracks[1].programs[0].2, 0,
        "Id(0) keeps program 0"
    );
    assert_eq!(
        parsed_fx.tracks[1].programs[1].2, 3,
        "Id(128) skips used 0, 1 and 2 without aliasing"
    );
    // Order 0 row 0 (speed 4): note pitch 115 -> MIDI 127 at tick 0, EC02 cut
    // at order 0 row 1 tick 2 = (4 + 2) * 20 = tick 120.
    assert_eq!(parsed_fx.tracks[1].notes[0].pitch, 127);
    assert_eq!(parsed_fx.tracks[1].notes[0].start_tick, 0);
    assert_eq!(parsed_fx.tracks[1].notes[0].end_tick, 120);
}

#[test]
fn export_rhythm_percussion_and_expanded_traversal_limits() {
    // SMS-FM rhythm percussion channels map to MIDI ch 9.
    let mut sms_fm = make_song(
        System::SmsFmRhythm,
        RenderProfile::SmsFmNtsc,
        6,
        BTreeMap::from([
            (Id(1), psg_instrument(15)),
            (Id(2), Instrument::Rhythm(RhythmInstrument { volume: 12 })),
        ]),
        {
            let mut p: Vec<Vec<Row>> = (0..15).map(|_| vec![Row::default(); 2]).collect();
            p[10][0] = pitch_row(36, 2, 12); // Bass Drum
            p
        },
    );
    validate_song(&sms_fm).unwrap();
    let parsed_rhythm = parse_smf_independent(&export_smf(&sms_fm, 0, EO::default()).unwrap());
    assert_eq!(parsed_rhythm.tracks[11].name.as_deref(), Some("Bass Drum"));
    assert_eq!(parsed_rhythm.tracks[11].notes[0].channel, 9);

    // BreakOutOfRange and expanded TraversalLimit.
    sms_fm.subsongs[0].patterns[0].get_mut(&Id(0)).unwrap()[0].effects = vec![
        Some(Effect {
            command: 0x0B,
            value: 0,
        }),
        Some(Effect {
            command: 0x0D,
            value: 99,
        }),
    ];
    assert!(matches!(
        export_smf(&sms_fm, 0, EO::default()),
        Err(Error::BreakOutOfRange { order: 0, row: 99 })
    ));

    let mut big_loop = md_song();
    let long_rows = vec![
        Row {
            note: Note::Empty,
            instrument: None,
            volume: None,
            effects: vec![None],
        };
        200
    ];
    let mut long_pats: Vec<BTreeMap<Id, Vec<Row>>> = (0..10)
        .map(|_| BTreeMap::from([(Id(0), long_rows.clone())]))
        .collect();
    long_pats[0].get_mut(&Id(0)).unwrap()[199].effects = vec![Some(Effect {
        command: 0x0B,
        value: 0,
    })];
    big_loop.subsongs[0].patterns = long_pats;
    // Unexpanded loop fits (200 rows * speed 6 = 1,200 fields < 32,768),
    // but 255 loop passes expand to 51,000 rows (> 8,192 / 32,768).
    assert!(matches!(
        export_smf(&big_loop, 0, EO { loops: 255 }),
        Err(Error::TraversalLimit)
    ));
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
