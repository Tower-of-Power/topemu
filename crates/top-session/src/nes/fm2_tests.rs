// SPDX-License-Identifier: MPL-2.0
use alloc::{format, string::ToString, vec, vec::Vec};
use core::{fmt::Write, num::NonZeroU64};
use top_core::nes::{JoyButton, NesConfig, NesConsoleProfile, NesHostEvent};
use top_host_api::{StateError, Time};

use super::{
    Fm2Error, Fm2Frame, Fm2Movie, Fm2Unsupported, NesMovieEntry, NesSession, import_fm2, parse_fm2,
};
use crate::IntegrityClaim;

const NTSC_FULL_FRAME_TICKS: u64 = 714_736;
const PAL_FULL_FRAME_TICKS: u64 = 1_063_920;

fn minimal_nrom_rom() -> Vec<u8> {
    let mut image = vec![0xea; 16 + 0x4000];
    image[..16].fill(0);
    image[..4].copy_from_slice(b"NES\x1a");
    image[4] = 1;
    image[6] = 2;
    image[8] = 1;
    // BIT $2002; BPL wait; LDA #$42; STA $6000; JMP self.
    image[16..29].copy_from_slice(&[
        0x2c, 0x02, 0x20, 0x10, 0xfb, 0xa9, 0x42, 0x8d, 0x00, 0x60, 0x4c, 0x0a, 0xc0,
    ]);
    image[16 + 0x3ffa..].copy_from_slice(&[0x0a, 0xc0, 0x00, 0xc0, 0x0a, 0xc0]);
    image
}

fn boot_profile(profile: NesConsoleProfile) -> NesSession {
    NesSession::boot(
        NesConfig::new(profile),
        &minimal_nrom_rom(),
        NonZeroU64::MIN,
    )
    .unwrap()
}

const fn movie_entry(edge: u64, event: NesHostEvent) -> NesMovieEntry {
    let at = Time::nes(edge);
    NesMovieEntry {
        accepted_at: at,
        at,
        event,
    }
}

fn advance_to_exact(session: &mut NesSession, target: Time) {
    while session.cut().edge < target.edge {
        session.advance_to(target).unwrap();
    }
    assert_eq!(session.cut(), target);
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
    assert_eq!(movie.header.version, 3);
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
    assert!(!movie.header.fourscore());
    assert!(!movie.header.microphone());
    assert_eq!(movie.header.port0, 1);
    assert_eq!(movie.header.port1, 1);
    assert_eq!(movie.header.port2, 0);
    assert!(!movie.header.fds());
    assert!(movie.header.new_ppu());
    assert!(!movie.header.binary());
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
                port0: JoyButton::Right as u8 | JoyButton::A as u8,
                port1: JoyButton::Start as u8,
            },
            Fm2Frame {
                soft_reset: true,
                port0: 0,
                port1: JoyButton::Left as u8,
            },
        ]
    );
}

#[test]
fn parse_header_only_movie_yields_empty_frames() {
    let text = "version 3\npalFlag 0\nport0 1\nport1 0\n";
    let parsed = parse_fm2(text).unwrap();
    assert!(parsed.frames.is_empty());

    let mut session = boot_profile(NesConsoleProfile::Nes001);
    let movie = session.import_fm2(text).unwrap();
    assert_eq!(
        movie.entries,
        vec![movie_entry(
            0,
            NesHostEvent::Attach {
                port: 1,
                connected: false,
            }
        )]
    );
}

#[test]
fn rldutsba_maps_every_button_bit_individually_and_combined() {
    let cases = [
        ("R.......", JoyButton::Right as u8),
        (".L......", JoyButton::Left as u8),
        ("..D.....", JoyButton::Down as u8),
        ("...U....", JoyButton::Up as u8),
        ("....T...", JoyButton::Start as u8),
        (".....S..", JoyButton::Select as u8),
        ("......B.", JoyButton::B as u8),
        (".......A", JoyButton::A as u8),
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
fn import_ntsc_deduplicates_pads_emits_soft_reset_and_replays_bit_identically() {
    let text = concat!(
        "version 3\n",
        "palFlag 0\n",
        "port0 1\n",
        "port1 1\n",
        "|0|........|........||\n",
        "|0|........|........||\n",
        "|0|.......A|....T...||\n",
        "|0|.......A|....T...||\n",
        "|1|......B.|....T...||\n",
    );

    let mut exporter = boot_profile(NesConsoleProfile::Nes001);
    let movie = exporter.import_fm2(text).unwrap();
    assert_eq!(exporter.cut(), Time::nes(0));
    assert!(exporter.finish_movie().is_none());

    let expected_entries = vec![
        movie_entry(
            0,
            NesHostEvent::Pad {
                port: 0,
                buttons: 0,
            },
        ),
        movie_entry(
            0,
            NesHostEvent::Pad {
                port: 1,
                buttons: 0,
            },
        ),
        movie_entry(
            2 * NTSC_FULL_FRAME_TICKS,
            NesHostEvent::Pad {
                port: 0,
                buttons: JoyButton::A as u8,
            },
        ),
        movie_entry(
            2 * NTSC_FULL_FRAME_TICKS,
            NesHostEvent::Pad {
                port: 1,
                buttons: JoyButton::Start as u8,
            },
        ),
        movie_entry(4 * NTSC_FULL_FRAME_TICKS, NesHostEvent::Reset),
        movie_entry(
            4 * NTSC_FULL_FRAME_TICKS,
            NesHostEvent::Pad {
                port: 0,
                buttons: JoyButton::B as u8,
            },
        ),
    ];
    assert_eq!(movie.entries, expected_entries);

    let mut replayed = boot_profile(NesConsoleProfile::Nes001);
    replayed.advance_to(Time::nes(24)).unwrap();
    movie.restore_start(&mut replayed).unwrap();
    assert_eq!(replayed.cut(), Time::nes(0));

    let mut cursor = 0;
    while let Some(entry) = movie.entries.get(cursor) {
        advance_to_exact(&mut replayed, entry.accepted_at);
        movie.replay_due(&mut replayed, &mut cursor).unwrap();
    }
    assert_eq!(cursor, movie.entries.len());
    let end = Time::nes(5 * NTSC_FULL_FRAME_TICKS);
    advance_to_exact(&mut replayed, end);

    let mut manual = boot_profile(NesConsoleProfile::Nes001);
    for entry in &expected_entries {
        advance_to_exact(&mut manual, entry.accepted_at);
        manual.push_port_event(Some(entry.at), entry.event).unwrap();
    }
    advance_to_exact(&mut manual, end);

    assert_eq!(replayed.cut(), manual.cut());
    assert_eq!(replayed.state_hash().unwrap(), manual.state_hash().unwrap());
}

#[test]
fn import_pal_uses_pal_frame_ticks_and_replays() {
    let text = concat!(
        "version 3\n",
        "palFlag 1\n",
        "port0 1\n",
        "port1 0\n",
        "|0|R.......|||\n",
        "|0|R.......|||\n",
        "|0|.L......|||\n",
    );

    let mut session = boot_profile(NesConsoleProfile::PalNes);
    let movie = import_fm2(text, &mut session).unwrap();
    assert_eq!(
        movie.entries,
        vec![
            movie_entry(
                0,
                NesHostEvent::Attach {
                    port: 1,
                    connected: false,
                },
            ),
            movie_entry(
                0,
                NesHostEvent::Pad {
                    port: 0,
                    buttons: JoyButton::Right as u8,
                },
            ),
            movie_entry(
                2 * PAL_FULL_FRAME_TICKS,
                NesHostEvent::Pad {
                    port: 0,
                    buttons: JoyButton::Left as u8,
                },
            ),
        ]
    );

    let mut reader = boot_profile(NesConsoleProfile::PalNes);
    movie.restore_start(&mut reader).unwrap();
    let mut cursor = 0;
    while let Some(entry) = movie.entries.get(cursor) {
        advance_to_exact(&mut reader, entry.accepted_at);
        movie.replay_due(&mut reader, &mut cursor).unwrap();
    }
    assert_eq!(cursor, movie.entries.len());
}

#[test]
fn famicom_rf_accepts_microphone_header_and_refuses_non_mic_profiles() {
    let text = concat!(
        "version 3\n",
        "palFlag 0\n",
        "microphone 1\n",
        "port0 1\n",
        "port1 1\n",
        "|0|........|........||\n",
    );

    let mut famicom = boot_profile(NesConsoleProfile::FamicomRf);
    let movie = famicom.import_fm2(text).unwrap();
    assert_eq!(
        movie.entries,
        vec![
            movie_entry(
                0,
                NesHostEvent::Pad {
                    port: 0,
                    buttons: 0
                }
            ),
            movie_entry(
                0,
                NesHostEvent::Pad {
                    port: 1,
                    buttons: 0
                }
            ),
        ]
    );

    for profile in [
        NesConsoleProfile::Nes001,
        NesConsoleProfile::Nes101,
        NesConsoleProfile::AvFamicom,
    ] {
        let mut session = boot_profile(profile);
        assert_eq!(
            session.import_fm2(text).unwrap_err(),
            Fm2Error::Unsupported(Fm2Unsupported::Microphone(profile))
        );
    }
}

#[test]
fn detached_ports_work_on_nes001_and_are_refused_on_famicom_rf() {
    let detach_first = "version 3\npalFlag 0\nport0 0\nport1 1\n|0||.......A||\n";
    let detach_second = "version 3\npalFlag 0\nport0 1\nport1 0\n|0|.......A|||\n";

    let mut nes001 = boot_profile(NesConsoleProfile::Nes001);
    let first_movie = nes001.import_fm2(detach_first).unwrap();
    assert_eq!(
        first_movie.entries,
        vec![
            movie_entry(
                0,
                NesHostEvent::Attach {
                    port: 0,
                    connected: false,
                },
            ),
            movie_entry(
                0,
                NesHostEvent::Pad {
                    port: 1,
                    buttons: JoyButton::A as u8,
                },
            ),
        ]
    );

    let second_movie = nes001.import_fm2(detach_second).unwrap();
    assert_eq!(
        second_movie.entries[0].event,
        NesHostEvent::Attach {
            port: 1,
            connected: false,
        }
    );

    let mut famicom = boot_profile(NesConsoleProfile::FamicomRf);
    assert_eq!(
        famicom.import_fm2(detach_first).unwrap_err(),
        Fm2Error::Unsupported(Fm2Unsupported::DetachedHardwiredPad { port: 0 })
    );
    assert_eq!(
        famicom.import_fm2(detach_second).unwrap_err(),
        Fm2Error::Unsupported(Fm2Unsupported::DetachedHardwiredPad { port: 1 })
    );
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
fn rejects_timing_mismatch_dendy_non_cold_boot_and_integrity_claims() {
    let ntsc_fm2 = "version 3\npalFlag 0\nport0 1\nport1 1\n|0|........|........||\n";
    let pal_fm2 = "version 3\npalFlag 1\nport0 1\nport1 1\n|0|........|........||\n";

    for ntsc_profile in [NesConsoleProfile::Nes101, NesConsoleProfile::AvFamicom] {
        let mut session = boot_profile(ntsc_profile);
        assert!(session.import_fm2(ntsc_fm2).is_ok());
    }

    let mut ntsc = boot_profile(NesConsoleProfile::Nes001);
    assert_eq!(
        ntsc.import_fm2(pal_fm2).unwrap_err(),
        Fm2Error::Unsupported(Fm2Unsupported::TimingMismatch {
            pal_flag: true,
            profile: NesConsoleProfile::Nes001,
        })
    );

    let mut pal = boot_profile(NesConsoleProfile::PalNes);
    assert_eq!(
        pal.import_fm2(ntsc_fm2).unwrap_err(),
        Fm2Error::Unsupported(Fm2Unsupported::TimingMismatch {
            pal_flag: false,
            profile: NesConsoleProfile::PalNes,
        })
    );

    let mut dendy = boot_profile(NesConsoleProfile::Dendy);
    assert_eq!(
        dendy.import_fm2(ntsc_fm2).unwrap_err(),
        Fm2Error::Unsupported(Fm2Unsupported::DendyProfile)
    );
    assert_eq!(
        dendy.import_fm2(pal_fm2).unwrap_err(),
        Fm2Error::Unsupported(Fm2Unsupported::DendyProfile)
    );

    ntsc.advance_to(Time::nes(24)).unwrap();
    assert_eq!(
        ntsc.import_fm2(ntsc_fm2).unwrap_err(),
        Fm2Error::NotColdBoot(Time::nes(24))
    );

    for claim in [
        IntegrityClaim::Hardcore,
        IntegrityClaim::Ranked,
        IntegrityClaim::Verify,
    ] {
        let mut gated = boot_profile(NesConsoleProfile::Nes001);
        gated.enter_integrity_claim(claim).unwrap();
        assert_eq!(
            gated.import_fm2(ntsc_fm2).unwrap_err(),
            Fm2Error::IntegrityRefused
        );
    }
}

#[test]
fn error_display_and_source_are_non_empty() {
    let unsupported = Fm2Error::Unsupported(Fm2Unsupported::FourScore);
    assert!(!unsupported.to_string().is_empty());
    assert!(core::error::Error::source(&unsupported).is_some());

    for err in [
        Fm2Error::MissingHeader("version"),
        Fm2Error::TimestampOverflow { frame: 99 },
        Fm2Error::State(StateError::Invalid),
    ] {
        assert!(!err.to_string().is_empty());
        assert!(core::error::Error::source(&err).is_none());
    }
}
