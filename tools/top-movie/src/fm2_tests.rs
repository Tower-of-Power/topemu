// SPDX-License-Identifier: MPL-2.0
use std::fmt::Write as _;

use top_host_api::{HostEventKind, ResetKind};
use top_workbench::{BenchMovie, Manifest, MovieDefect, MovieStart, Record};

use super::{Fm2Error, Fm2Frame, Fm2Movie, Fm2Unsupported, import, parse_fm2};

const A: u8 = 0x01;
const B: u8 = 0x02;
const SELECT: u8 = 0x04;
const START: u8 = 0x08;
const UP: u8 = 0x10;
const DOWN: u8 = 0x20;
const LEFT: u8 = 0x40;
const RIGHT: u8 = 0x80;

/// The host events of a converted movie, with the turn of each.
fn events(movie: &BenchMovie) -> Vec<(u64, HostEventKind)> {
    let records = movie.log.records().iter();
    records
        .map(|record| match record {
            Record::Input { turn, event, .. } => {
                assert_eq!(event.at, None);
                (*turn, event.kind.clone())
            }
            other => panic!("not an input: {other:?}"),
        })
        .collect()
}

const fn pad(port: u32, buttons: u16) -> HostEventKind {
    HostEventKind::Pad { port, buttons }
}

#[test]
fn parse_valid_ntsc_two_player_with_crlf_comments_subtitles_and_blank_lines() {
    let text = concat!(
        "\u{feff}# leading comment\r\n",
        "\r\n",
        "version 3\r\n",
        "emuVersion 22020\r\n",
        "rerecordCount 42\r\n",
        "palFlag 0\r\n",
        "romFilename synthetic.nes\r\n",
        "romChecksum base64:AAAAAAAAAAAAAAAAAAAAAA==\r\n",
        "guid 00000000-0000-0000-0000-000000000001\r\n",
        "fourscore 0\r\n",
        "microphone 0\r\n",
        "port0 1\r\n",
        "port1 1\r\n",
        "port2 0\r\n",
        "FDS 0\r\n",
        "NewPPU 1\r\n",
        "binary 0\r\n",
        "comment author TopEmu\r\n",
        "comment notes synthetic test\r\n",
        "subtitle 0 Start\r\n",
        "subtitle 120 Midpoint reached\r\n",
        "\r\n",
        "# input rows\r\n",
        "|0|........|........||\r\n",
        "|0|R......A|....T...||\r\n",
        "|1|        |.L......||\r\n",
    );

    let movie: Fm2Movie = parse_fm2(text).unwrap();
    assert_eq!(movie.header.emu_version.as_deref(), Some("22020"));
    assert_eq!(movie.header.rerecord_count, Some(42));
    assert!(!movie.header.pal_flag());
    assert_eq!(movie.header.rom_filename.as_deref(), Some("synthetic.nes"));
    assert_eq!(
        movie.header.rom_checksum.as_deref(),
        Some("base64:AAAAAAAAAAAAAAAAAAAAAA==")
    );
    assert_eq!(
        movie.header.guid.as_deref(),
        Some("00000000-0000-0000-0000-000000000001")
    );
    assert!(!movie.header.microphone());
    assert_eq!(movie.header.port0, 1);
    assert_eq!(movie.header.port1, 1);
    assert!(movie.header.new_ppu());
    assert_eq!(
        movie.header.comments,
        vec![
            "author TopEmu".to_string(),
            "notes synthetic test".to_string()
        ]
    );
    assert_eq!(
        movie.header.subtitles,
        vec![
            (0, "Start".to_string()),
            (120, "Midpoint reached".to_string()),
        ]
    );
    assert_eq!(
        movie.frames,
        vec![
            Fm2Frame {
                soft_reset: false,
                port0: 0,
                port1: 0,
            },
            Fm2Frame {
                soft_reset: false,
                port0: RIGHT | A,
                port1: START,
            },
            Fm2Frame {
                soft_reset: true,
                port0: 0,
                port1: LEFT,
            },
        ]
    );
}

#[test]
fn parse_header_only_movie_yields_empty_frames() {
    let text = "version 3\npalFlag 0\nport0 1\nport1 0\n";
    let parsed = parse_fm2(text).unwrap();
    assert!(parsed.frames.is_empty());
}

#[test]
fn rldutsba_maps_every_button_bit_individually_and_combined() {
    let cases = [
        ("R.......", RIGHT),
        (".L......", LEFT),
        ("..D.....", DOWN),
        ("...U....", UP),
        ("....T...", START),
        (".....S..", SELECT),
        ("......B.", B),
        (".......A", A),
        ("RLDUTSBA", 0xff),
        ("XXXXXXXX", 0xff),
        ("........", 0x00),
        ("        ", 0x00),
    ];

    let mut text = "version 3\npalFlag 0\nport0 1\nport1 0\n".to_string();
    for (pattern, _) in cases {
        writeln!(text, "|0|{pattern}|||").unwrap();
    }

    let movie = parse_fm2(&text).unwrap();
    assert_eq!(movie.frames.len(), cases.len());
    for (frame, (_, expected)) in movie.frames.iter().zip(cases) {
        assert_eq!(frame.port0, expected);
        assert_eq!(frame.port1, 0);
        assert!(!frame.soft_reset);
    }
}

#[test]
fn a_row_is_a_turn_and_a_held_button_is_written_once() {
    let text = concat!(
        "version 3\n",
        "rerecordCount 42\n",
        "palFlag 0\n",
        "romFilename synthetic.nes\n",
        "port0 1\n",
        "port1 1\n",
        "comment author TopEmu\n",
        "comment notes synthetic\n",
        "comment author Another\n",
        "subtitle 3 half way\n",
        "|0|........|........||\n",
        "|0|........|........||\n",
        "|0|.......A|....T...||\n",
        "|0|.......A|....T...||\n",
        "|1|......B.|....T...||\n",
        "|0|......B.|....T...||\n",
    );
    let movie = import(&parse_fm2(text).unwrap()).unwrap();
    assert_eq!(
        events(&movie),
        [
            (0, pad(0, 0)),
            (0, pad(1, 0)),
            (2, pad(0, 1 << 8)),
            (2, pad(1, 1 << 3)),
            (4, HostEventKind::Reset(ResetKind::Soft)),
            (4, pad(0, 1)),
        ]
    );
    assert_eq!(movie.end, 6);
    assert_eq!(movie.manifest, Manifest::Unbound);
    assert!(matches!(movie.start, MovieStart::PowerOn { .. }));
    assert!(movie.anchors.is_empty());
    assert_eq!(movie.counters.as_ref().unwrap().rerecords, 42);
    let about = |key: &str| {
        let pair = movie.metadata.iter().find(|(name, _)| name == key);
        pair.map(|(_, value)| value.as_str())
    };
    assert_eq!(about("origin"), Some("imported:fm2"));
    assert_eq!(about("author"), Some("TopEmu\nAnother"));
    assert_eq!(about("comment"), Some("notes synthetic"));
    assert_eq!(about("fm2.palFlag"), Some("0"));
    assert_eq!(about("fm2.microphone"), Some("0"));
    assert_eq!(about("fm2.romFilename"), Some("synthetic.nes"));
    assert_eq!(about("fm2.emuVersion"), None);
    assert_eq!(about("fm2.subtitle"), Some("3 half way"));

    let bytes = movie.encode().unwrap();
    assert_eq!(BenchMovie::decode(&bytes).unwrap(), movie);
}

#[test]
fn every_button_reaches_the_host_button_that_the_console_reads_it_from() {
    // R L D U T S B A, and the bits of a host pad.
    let host = [7, 6, 5, 4, 3, 2, 0, 8];
    let mut text = "version 3\npalFlag 1\nport0 1\nport1 1\n".to_owned();
    for column in 0..8 {
        let mut pad = String::from("........");
        pad.replace_range(column..=column, "X");
        writeln!(text, "|0|{pad}|........||").unwrap();
    }
    let movie = import(&parse_fm2(&text).unwrap()).unwrap();
    let played = events(&movie);
    let first: Vec<_> = played
        .iter()
        .filter(|(_, kind)| matches!(kind, HostEventKind::Pad { port: 0, .. }))
        .cloned()
        .collect();
    let expected: Vec<_> = (0..).zip(host.map(|bit| pad(0, 1 << bit))).collect();
    assert_eq!(first, expected);
}

#[test]
fn a_port_without_a_pad_is_refused_by_its_number() {
    for (text, port) in [
        (
            "version 3\npalFlag 0\nport0 0\nport1 1\n|0||.......A||\n",
            0,
        ),
        (
            "version 3\npalFlag 0\nport0 1\nport1 0\n|0|.......A|||\n",
            1,
        ),
    ] {
        let refused = import(&parse_fm2(text).unwrap()).unwrap_err();
        assert_eq!(
            refused,
            Fm2Error::Unsupported(Fm2Unsupported::DetachedPad { port })
        );
        assert!(refused.to_string().contains(&format!("port{port}")));
    }
}

#[test]
fn rejects_missing_headers_wrong_version_and_malformed_headers() {
    assert_eq!(
        parse_fm2("palFlag 0\nport0 1\nport1 1\n"),
        Err(Fm2Error::MissingHeader("version"))
    );
    assert_eq!(
        parse_fm2("version 3\nport0 1\nport1 1\n"),
        Err(Fm2Error::MissingHeader("palFlag"))
    );
    assert_eq!(
        parse_fm2("version 3\npalFlag 0\nport1 1\n"),
        Err(Fm2Error::MissingHeader("port0"))
    );
    assert_eq!(
        parse_fm2("version 3\npalFlag 0\nport0 1\n"),
        Err(Fm2Error::MissingHeader("port1"))
    );
    assert_eq!(
        parse_fm2("version 2\npalFlag 0\nport0 1\nport1 1\n"),
        Err(Fm2Error::UnsupportedVersion(2))
    );
    assert_eq!(
        parse_fm2("version 3\npalFlag 2\nport0 1\nport1 1\n"),
        Err(Fm2Error::InvalidHeaderValue {
            line: 2,
            key: "palFlag",
        })
    );
    assert_eq!(
        parse_fm2("version 3\nversion 3\npalFlag 0\nport0 1\nport1 1\n"),
        Err(Fm2Error::DuplicateHeader {
            line: 2,
            key: "version",
        })
    );
    assert_eq!(
        parse_fm2("unknownKey 1\nversion 3\npalFlag 0\nport0 1\nport1 1\n"),
        Err(Fm2Error::MalformedHeader {
            line: 1,
            detail: "unknown header key",
        })
    );
    assert_eq!(
        parse_fm2(" version 3\npalFlag 0\nport0 1\nport1 1\n"),
        Err(Fm2Error::MalformedHeader {
            line: 1,
            detail: "empty header key",
        })
    );
    assert_eq!(
        parse_fm2("version 3\npalFlag 0\nport0 1\nport1 1\nsubtitle nope text\n"),
        Err(Fm2Error::InvalidHeaderValue {
            line: 5,
            key: "subtitle",
        })
    );
}

#[test]
fn rejects_unsupported_header_features() {
    assert_eq!(
        parse_fm2("version 3\npalFlag 0\nport0 1\nport1 1\nbinary 1\nraw payload\n"),
        Err(Fm2Error::Unsupported(Fm2Unsupported::BinaryLog))
    );
    assert_eq!(
        parse_fm2("version 3\npalFlag 0\nport0 1\nport1 1\nsavestate base64:AAAA\n"),
        Err(Fm2Error::Unsupported(Fm2Unsupported::Savestate))
    );
    assert_eq!(
        parse_fm2("version 3\npalFlag 0\nport0 1\nport1 1\nsavestate\n"),
        Err(Fm2Error::Unsupported(Fm2Unsupported::Savestate))
    );
    assert_eq!(
        parse_fm2("version 3\npalFlag 0\nport0 1\nport1 1\nFDS 1\n"),
        Err(Fm2Error::Unsupported(Fm2Unsupported::Fds))
    );
    assert_eq!(
        parse_fm2("version 3\npalFlag 0\nport0 1\nport1 1\nfourscore 1\n"),
        Err(Fm2Error::Unsupported(Fm2Unsupported::FourScore))
    );
    assert_eq!(
        parse_fm2("version 3\npalFlag 0\nport0 2\nport1 1\n"),
        Err(Fm2Error::Unsupported(Fm2Unsupported::PortDevice {
            port: 0,
            device: 2,
        }))
    );
    assert_eq!(
        parse_fm2("version 3\npalFlag 0\nport0 1\nport1 3\n"),
        Err(Fm2Error::Unsupported(Fm2Unsupported::PortDevice {
            port: 1,
            device: 3,
        }))
    );
    assert_eq!(
        parse_fm2("version 3\npalFlag 0\nport0 1\nport1 1\nport2 1\n"),
        Err(Fm2Error::Unsupported(Fm2Unsupported::ExpansionPort(1)))
    );
}

#[test]
fn rejects_unsupported_command_bits() {
    let base = "version 3\npalFlag 0\nport0 1\nport1 1\n";

    assert_eq!(
        parse_fm2(&format!("{base}|2|........|........||\n")),
        Err(Fm2Error::Unsupported(Fm2Unsupported::HardReset { line: 5 }))
    );
    assert_eq!(
        parse_fm2(&format!("{base}|4|........|........||\n")),
        Err(Fm2Error::Unsupported(Fm2Unsupported::FdsCommand {
            line: 5,
            command: 4,
        }))
    );
    assert_eq!(
        parse_fm2(&format!("{base}|8|........|........||\n")),
        Err(Fm2Error::Unsupported(Fm2Unsupported::FdsCommand {
            line: 5,
            command: 8,
        }))
    );
    assert_eq!(
        parse_fm2(&format!("{base}|16|........|........||\n")),
        Err(Fm2Error::Unsupported(Fm2Unsupported::VsInsertCoin {
            line: 5,
        }))
    );
    assert_eq!(
        parse_fm2(&format!("{base}|32|........|........||\n")),
        Err(Fm2Error::Unsupported(Fm2Unsupported::UnknownCommand {
            line: 5,
            command: 32,
        }))
    );
}

#[test]
fn rejects_malformed_input_rows() {
    let base = "version 3\npalFlag 0\nport0 1\nport1 1\n";

    assert_eq!(
        parse_fm2(&format!("{base}|0|.......|........||\n")),
        Err(Fm2Error::InvalidPadField { line: 5, port: 0 })
    );
    assert_eq!(
        parse_fm2(&format!("{base}|0|........|.........||\n")),
        Err(Fm2Error::InvalidPadField { line: 5, port: 1 })
    );
    assert_eq!(
        parse_fm2("version 3\npalFlag 0\nport0 0\nport1 1\n|0|.|........||\n"),
        Err(Fm2Error::InvalidPadField { line: 5, port: 0 })
    );
    assert_eq!(
        parse_fm2(&format!("{base}|0|........|........|x|\n")),
        Err(Fm2Error::MalformedInput {
            line: 5,
            detail: "non-empty port2 field when port2 is 0",
        })
    );
    assert_eq!(
        parse_fm2(&format!("{base}|0|\n")),
        Err(Fm2Error::MalformedInput {
            line: 5,
            detail: "missing port0 field",
        })
    );
    assert_eq!(
        parse_fm2(&format!("{base}|0|........|\n")),
        Err(Fm2Error::MalformedInput {
            line: 5,
            detail: "missing port1 field",
        })
    );
    assert_eq!(
        parse_fm2(&format!("{base}|0|........|........|\n")),
        Err(Fm2Error::MalformedInput {
            line: 5,
            detail: "missing port2 field",
        })
    );
    assert_eq!(
        parse_fm2(&format!("{base}|0|a|b|c|d|\n")),
        Err(Fm2Error::MalformedInput {
            line: 5,
            detail: "unexpected extra pipe-delimited field",
        })
    );
    assert_eq!(
        parse_fm2(&format!("{base}|0|........|........||trailing\n")),
        Err(Fm2Error::MalformedInput {
            line: 5,
            detail: "input row must start and end with '|'",
        })
    );
    assert_eq!(
        parse_fm2(&format!("{base}|0|........|........||\ncomment late\n")),
        Err(Fm2Error::MalformedInput {
            line: 6,
            detail: "unexpected non-input line after input log began",
        })
    );
}

#[test]
fn error_display_and_source_are_non_empty() {
    let unsupported = Fm2Error::Unsupported(Fm2Unsupported::FourScore);
    assert!(!unsupported.to_string().is_empty());
    assert!(std::error::Error::source(&unsupported).is_some());

    for err in [
        Fm2Error::MissingHeader("version"),
        Fm2Error::Defect(MovieDefect::Position),
    ] {
        assert!(!err.to_string().is_empty());
        assert!(std::error::Error::source(&err).is_none());
    }
}
