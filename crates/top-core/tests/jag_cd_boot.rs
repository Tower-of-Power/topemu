// SPDX-License-Identifier: MPL-2.0
//! Developer CD BIOS cold-boot fixture with an authored 68000 payload.

use std::{env, fs, io::ErrorKind, num::NonZeroU64, sync::Arc};

use top_core::{
    CdIndex, CdLayout, CdMedia, CdRawStatus, CdSector, CdSession, CdTrack, CdTrackExtent, Play,
    RunOutcome, System,
    jag::{Board, Console, Expansion, Firmware, Profile},
};
use top_time::Time;

const ENTRY: u32 = 0x4000;
const MAILBOX: usize = 0x1_ff00;
const RESULT: [u8; 4] = *b"JCD!";
const PAYLOAD: &[u8] = &[
    0x23, 0xfc, b'J', b'C', b'D', b'!', 0x00, 0x01, 0xff, 0x00, // MOVE.L #result,$1ff00
    0x60, 0xfe, // BRA.S to itself
];

fn fixture_disc() -> CdMedia {
    let sessions = [
        CdSession {
            first_track: 1,
            last_track: 1,
            start: 0,
            lead_out: 154,
        },
        CdSession {
            first_track: 2,
            last_track: 2,
            start: 156,
            lead_out: 161,
        },
    ];
    let tracks = [150, 157]
        .into_iter()
        .zip(sessions)
        .map(|(index_one, session)| CdTrack {
            start: session.start,
            index_one,
            data: false,
        })
        .collect::<Vec<_>>();
    let extents = tracks
        .iter()
        .zip(sessions)
        .map(|(track, session)| CdTrackExtent {
            start: track.start,
            stored_start: if track.start == 0 {
                track.index_one
            } else {
                track.start
            },
            index_one: track.index_one,
            program_end: session.lead_out,
            raw_program_end: session.lead_out,
            end: session.lead_out,
            indices: Box::new([
                CdIndex {
                    number: 0,
                    absolute: track.start,
                },
                CdIndex {
                    number: 1,
                    absolute: track.index_one,
                },
            ]),
            stored_pregap: CdRawStatus::Stored,
            virtual_pregap: CdRawStatus::Synthesized,
        })
        .collect::<Vec<_>>();
    let layout = CdLayout::new(Box::new(sessions), extents.into_boxed_slice()).unwrap();

    // See Butch note 7 and the Jaguar media probe for the public disc
    // framing. Leading padding leaves room for the guest to arm its FIFO, and
    // the marker starts on a right word like on retail discs.
    let mut guest = b"ATRI".repeat(16);
    guest.extend_from_slice(b"ATARI APPROVED DATA HEADER ATRI ");
    guest.extend_from_slice(&ENTRY.to_be_bytes());
    guest.extend_from_slice(&u32::try_from(PAYLOAD.len()).unwrap().to_be_bytes());
    guest.extend_from_slice(PAYLOAD);
    let mut sectors = vec![
        CdSector {
            raw: [0; 2352],
            subcode: [0; 96]
        };
        161
    ];
    for (out, words) in sectors[157].raw[514..]
        .chunks_exact_mut(2)
        .zip(guest.chunks_exact(2))
    {
        out.copy_from_slice(&[words[1], words[0]]);
    }
    CdMedia::with_layout(tracks.into_boxed_slice(), Arc::new(layout))
        .unwrap()
        .with_sectors(sectors.into_boxed_slice())
        .unwrap()
}

fn firmware_file(variable: &str) -> Option<Vec<u8>> {
    let Some(path) = env::var_os(variable) else {
        eprintln!("Skipping Jaguar CD developer boot fixture: {variable} is unset");
        return None;
    };
    match fs::read(path) {
        Ok(bytes) => Some(bytes),
        Err(error) if error.kind() == ErrorKind::NotFound => {
            eprintln!("Skipping Jaguar CD developer boot fixture: file for {variable} is absent");
            None
        }
        Err(error) => panic!("Cannot read Jaguar firmware supplied by {variable}: {error}"),
    }
}

#[test]
fn developer_cd_bios_loads_and_enters_second_session() {
    let Some(console) = firmware_file("TOPEMU_JAG_SERIES_K_ROM") else {
        return;
    };
    let Some(wave) = firmware_file("TOPEMU_JAG_JERRY_WAVE_ROM") else {
        return;
    };
    let Some(cd) = firmware_file("TOPEMU_JAG_DEVELOPER_CD_ROM") else {
        return;
    };
    let firmware = Firmware::resolve(
        Profile {
            board: Board::Cd,
            ..Profile::default()
        },
        Console::SeriesK,
        Expansion::Developer,
        Some(&console),
        Some(&wave),
        Some(&cd),
    )
    .expect("the fixture requires the catalogued firmware hashes");

    let mut sys = System::jag_power_on_with_discs(
        firmware,
        None,
        Arc::from([fixture_disc()]),
        0,
        NonZeroU64::MIN,
    )
    .unwrap();
    let mut recovery = sys.slot();
    let sector = sys.jag_timebase().sector_period(false);
    assert_ne!(&sys.jag_dram()[MAILBOX..MAILBOX + RESULT.len()], &RESULT);
    for step in 1..=375 {
        let cut = Time::jag(step * sector);
        assert!(matches!(
            sys.run_until(&mut Play, cut, &mut recovery),
            RunOutcome::Reached(reached) if reached == cut
        ));
        if sys.jag_dram()[MAILBOX..MAILBOX + RESULT.len()] == RESULT {
            let entry = usize::try_from(ENTRY).unwrap();
            assert_eq!(&sys.jag_dram()[entry..entry + PAYLOAD.len()], PAYLOAD);
            return;
        }
    }
    panic!(
        "Developer CD BIOS did not enter the authored second-session payload within five seconds"
    );
}
