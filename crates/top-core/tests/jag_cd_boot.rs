// SPDX-License-Identifier: MPL-2.0
//! Jaguar CD development boot with an authored 68000 payload.
//!
//! The catalogued developer ROM has erased startup fields. Series K can
//! probe it at reset but cannot obtain an entry address from it. Keep that
//! diagnostic separate from starting the developer program at $802000.
//! See `docs/specs/jag/cd-boot.md:27–58` (ROM observations, single source)
//! and Atari's August 1995 `cdboot.txt:4–16` and `cdgo.db:12–17` (official,
//! `jaguar-sdk` @ `b806b6fb8c8f18f3a0e7ce1eef841a0a212bf480`, `jaguar/cdboot`).
//! The latter describe a related development program, not a stock boot.
//!
//! The two media-free tests always run. The catalogue test also exercises
//! the retail empty-tray control when `TOPEMU_JAG_RETAIL_CD_ROM` is set.

use std::{env, fs, io::ErrorKind, num::NonZeroU64, sync::Arc};

use top_bus::CycleKind;
use top_core::{
    CdIndex, CdLayout, CdMedia, CdRawStatus, CdSector, CdSession, CdTrack, CdTrackExtent, Frame,
    System,
    jag::{
        Board, Console, Expansion, Firmware, Profile,
        debug::{CPU, DebugEvent, Debugger},
        open_cd_image,
    },
};
use top_time::Time;

// The BIOS seeks six frames early (Atari Jaguar CD-ROM, p. 12, and
// docs/specs/jag/cd-boot.md:78–90). The old index 157 landed at 151, so playback stopped
// at the first lead-out (154) before it could ever reach track 2.
const PREGAP: u32 = 156;
const BOOT: u32 = PREGAP + 6;
const LEAD_OUT: u32 = BOOT + 4;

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
            start: PREGAP,
            lead_out: LEAD_OUT,
        },
    ];
    let tracks = [150, BOOT]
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
        LEAD_OUT as usize
    ];
    for (out, words) in sectors[BOOT as usize].raw[514..]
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

#[test]
fn boot_track_has_six_stored_frames_before_index_one() {
    let disc = fixture_disc();
    let layout = disc.layout().unwrap();
    let second = layout.sessions()[1];
    let track = layout.track(second.first_track).unwrap();
    let seek = track.index_one - 6;
    assert!(seek >= second.start && seek >= layout.sessions()[0].lead_out);
    assert_eq!(track.index_extent(0), Some(seek..track.index_one));
    let mut frame = Frame::default();
    for at in seek..track.index_one {
        assert_eq!(disc.read_raw(at, &mut frame).unwrap(), CdRawStatus::Stored);
        assert!(frame.raw.iter().all(|&b| b == 0));
    }
}

// Project-authored test console standing in for a development monitor.
// Configure the board and enter the mapped program. All relocation, TOC
// reads, transfers and the jump to the payload belong to the CD firmware.
const MONITOR: &[u8] = &[
    0x00, 0x00, 0x40, 0x00, 0x00, 0xe0, 0x00, 0x08, // SSP, PC
    0x33, 0xfc, 0x18, 0x61, 0x00, 0xf0, 0x00, 0x00, // MOVE.W #$1861,MEMCON1
    0x33, 0xfc, 0x35, 0xcc, 0x00, 0xf0, 0x00, 0x02, // MOVE.W #$35CC,MEMCON2
    0x33, 0xfc, 0x06, 0xc1, 0x00, 0xf0, 0x00, 0x28, // MOVE.W #$06C1,VMODE
    0x4e, 0xf9, 0x00, 0x80, 0x20, 0x00, // JMP $802000
];

#[derive(Default, Debug)]
struct BootTrace {
    probed: bool,
    entered: bool,
    butch: bool,
    commands: Vec<u16>,
    frames: Vec<u32>,
}

impl Debugger for BootTrace {
    fn cd_enabled(&self) -> bool {
        true
    }

    fn check(&mut self, _: u64, _: &[DebugEvent]) -> Option<u64> {
        None
    }

    fn retain(&mut self, _: u64, events: &[DebugEvent]) {
        for &event in events {
            match event {
                DebugEvent::Access(a) | DebugEvent::RiscAccess(a) => {
                    self.probed |= (0x80_0000..0x80_2000).contains(&a.address);
                    self.entered |=
                        a.master == CPU && a.kind == CycleKind::Fetch && a.address == 0x80_2000;
                    self.butch |= (0xdf_ff00..0xdf_ff30).contains(&a.address);
                }
                DebugEvent::DsaCommand(word) => self.commands.push(word),
                DebugEvent::CdSector {
                    frame, readable, ..
                } => {
                    assert!(readable, "unreadable frame {frame}");
                    self.frames.push(frame);
                }
                _ => {}
            }
        }
    }
}

fn development_boot(expansion: &[u8]) -> BootTrace {
    // The monitor fixture has a blank wave socket. The stock diagnostic
    // below uses the resolved Series K and Jerry images unchanged.
    let firmware = Firmware::synthetic_cd(MONITOR, expansion);
    let mut sys = System::jag_power_on_with_discs(
        firmware,
        None,
        Arc::from([fixture_disc()]),
        0,
        NonZeroU64::MIN,
    )
    .unwrap();
    let mut trace = BootTrace::default();
    let mut recovery = sys.slot();
    let sector = sys.jag_timebase().sector_period(false);
    assert_ne!(&sys.jag_dram()[MAILBOX..MAILBOX + RESULT.len()], &RESULT);
    for step in 1..=375 {
        let cut = Time::jag(step * sector);
        assert_eq!(
            sys.jag_run_debug_until_av(cut, &mut recovery, &mut trace, &mut (), &mut ()),
            Ok(cut)
        );
        let dram = sys.jag_dram();
        if dram[MAILBOX..MAILBOX + RESULT.len()] == RESULT {
            let entry = usize::try_from(ENTRY).unwrap();
            assert_eq!(&dram[entry..entry + PAYLOAD.len()], PAYLOAD);
            assert_eq!(&dram[0x3004..0x3006], &[4, 5]); // resident BIOS 4.05
            assert_eq!(&dram[0x2c02..0x2c05], &[1, 2, 2]); // first, last, sessions
            assert_eq!(&dram[0x2c10..0x2c15], &[2, 0, 2, 12, 1]); // track, MSF, session
            assert!(trace.entered && trace.butch);
            let first_read: Vec<_> = (PREGAP..=BOOT).collect();
            assert!(trace.frames.starts_with(&first_read), "{trace:x?}");
            return trace;
        }
    }
    panic!(
        "no second-session handoff within five seconds, PC={:x?}, {trace:x?}",
        sys.jag_debug_m68k().1
    );
}

#[test]
fn open_cd_enters_second_session_from_first_preroll_seek() {
    let trace = development_boot(&open_cd_image());
    let toc = [0x0300, 0x1400, 0x0301, 0x1401, 0x0302];
    assert!(trace.commands.windows(toc.len()).any(|words| words == toc));
    // A retry right at INDEX 01 would hide a seek into session zero.
    let seeks: Vec<_> = trace
        .commands
        .into_iter()
        .filter(|w| w >> 8 == 0x12)
        .collect();
    assert_eq!(seeks, [0x1206, 0x1206]); // header, then payload
}

fn stock_reset(firmware: Firmware, discs: Arc<[CdMedia]>) -> BootTrace {
    let mut sys =
        System::jag_power_on_with_discs(firmware, None, discs, 0, NonZeroU64::MIN).unwrap();
    let mut recovery = sys.slot();
    let mut trace = BootTrace::default();
    // The retail control reaches Butch after about 1.19 seconds (#2025).
    let cut = Time::jag(150 * sys.jag_timebase().sector_period(false));
    assert_eq!(
        sys.jag_run_debug_until_av(cut, &mut recovery, &mut trace, &mut (), &mut ()),
        Ok(cut)
    );
    assert!(trace.probed, "no expansion header access");
    trace
}

fn firmware_file(variable: &str) -> Option<Vec<u8>> {
    let Some(path) = env::var_os(variable) else {
        eprintln!("Skipping Jaguar CD catalogue check: {variable} is unset");
        return None;
    };
    match fs::read(path) {
        Ok(bytes) => Some(bytes),
        Err(error) if error.kind() == ErrorKind::NotFound => {
            eprintln!("Skipping Jaguar CD catalogue check: file for {variable} is absent");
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
    let resolve = |expansion, image: &[u8]| {
        Firmware::resolve(
            Profile {
                board: Board::Cd,
                ..Profile::default()
            },
            Console::SeriesK,
            expansion,
            Some(&console),
            Some(&wave),
            Some(image),
        )
        .expect("the fixture requires the catalogued firmware hashes")
    };
    let firmware = resolve(Expansion::Developer, &cd);
    assert_eq!(cd[0], 0xff);
    assert_eq!(&cd[0x400..0x40c], &[0xff; 12]);
    let stock = stock_reset(firmware, Arc::from([fixture_disc()]));
    assert!(!stock.entered && !stock.butch);
    assert!(stock.commands.is_empty() && stock.frames.is_empty());

    if let Some(retail) = firmware_file("TOPEMU_JAG_RETAIL_CD_ROM") {
        let control = stock_reset(resolve(Expansion::Retail, &retail), Arc::from([]));
        assert!(control.entered && control.butch);
    }

    development_boot(&cd);
}
