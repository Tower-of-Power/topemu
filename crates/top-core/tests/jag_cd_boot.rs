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
//! Disc format (official): Atari, *Jaguar CD-ROM*, 15 June 1995, pp. 7,
//! 12, 27–31. Transcription in asterick/jag-docs at
//! `6feed689e189c7462edf57c77671183f2add5eb9`, `docs/cdrom/data-format.md:28–52,85–139`
//! and `docs/cdrom/bios-api.md:170–172`. The two data tracks have matching
//! headers and tailers. The final track reserves dummy space only.
//!
//! The media-free tests always run. The catalogue test also exercises
//! the retail empty-tray control when `TOPEMU_JAG_RETAIL_CD_ROM` is set.

use std::{env, fs, io::ErrorKind, num::NonZeroU64, sync::Arc};

use top_bus::{CycleKind, ProbeEvent};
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

// Absolute frames. Keep the six-frame seek inside the second session
// and allow the entire 31-frame marker search before the next track.
const PREGAP: u32 = 462;
const BOOT: u32 = PREGAP + 150;
const SEEK: u32 = BOOT - 6;
const BOOT_END: u32 = BOOT + 31;
const DUMMY: u32 = BOOT_END + 150;
const DUMMY_BYTES: u32 = 156_192;
const LEAD_OUT: u32 = DUMMY + DUMMY_BYTES.div_ceil(2352);

const ENTRY: u32 = 0x4000;
const MAILBOX: usize = 0x1_ff00;
const RESULT: [u8; 4] = *b"JCD!";
const PAYLOAD: &[u8] = &[
    0x23, 0xfc, b'J', b'C', b'D', b'!', 0x00, 0x01, 0xff, 0x00, // MOVE.L #result,$1ff00
    0x60, 0xfe, // BRA.S to itself
];

fn write_track(sectors: &mut [CdSector], sequence: u8, size: usize, body: &[u8]) {
    let sync = b"ATRI".repeat(16);
    let mut guest = sync.clone();
    guest.extend_from_slice(b"ATARI APPROVED DATA HEADER ATRI");
    guest.push(sequence);
    guest.extend_from_slice(body);
    assert!(guest.len() <= size - 96);
    guest.resize(size - 96, 0);
    guest.extend_from_slice(b"ATARI APPROVED DATA TAILER ATRI");
    guest.push(sequence);
    guest.extend_from_slice(&sync);

    // Butch note 7. Start at the first right word and store each
    // 16-bit guest sample in little-endian BIN order.
    assert_eq!(size % 4, 0);
    assert!(size + 2 <= sectors.len() * 2352);
    for (out, word) in sectors
        .iter_mut()
        .flat_map(|sector| sector.raw.chunks_exact_mut(2))
        .skip(1)
        .zip(guest.chunks_exact(2))
    {
        out.copy_from_slice(&[word[1], word[0]]);
    }
}

fn fixture_disc() -> CdMedia {
    let sessions = [
        CdSession {
            first_track: 1,
            last_track: 1,
            start: 0,
            lead_out: 450,
        },
        CdSession {
            first_track: 2,
            last_track: 3,
            start: PREGAP,
            lead_out: LEAD_OUT,
        },
    ];
    let extents = [
        (0, 150, sessions[0].lead_out),
        (PREGAP, BOOT, BOOT_END),
        (BOOT_END, DUMMY, LEAD_OUT),
    ]
    .map(|(start, index_one, end)| CdTrackExtent {
        start,
        stored_start: if start == 0 { index_one } else { start },
        index_one,
        program_end: end,
        raw_program_end: end,
        end,
        indices: Box::new([
            CdIndex {
                number: 0,
                absolute: start,
            },
            CdIndex {
                number: 1,
                absolute: index_one,
            },
        ]),
        stored_pregap: CdRawStatus::Stored,
        virtual_pregap: CdRawStatus::Synthesized,
    });
    let tracks = extents.each_ref().map(|track| CdTrack {
        start: track.start,
        index_one: track.index_one,
        data: false,
    });
    let layout = CdLayout::new(Box::new(sessions), Box::new(extents)).unwrap();

    let mut boot = ENTRY.to_be_bytes().to_vec();
    boot.extend_from_slice(&u32::try_from(PAYLOAD.len()).unwrap().to_be_bytes());
    boot.extend_from_slice(PAYLOAD);
    let mut sectors = vec![
        CdSector {
            raw: [0; 2352],
            subcode: [0; 96]
        };
        LEAD_OUT as usize
    ];
    let program = &mut sectors[BOOT as usize..BOOT_END as usize];
    let size = program.len() * 2352 - 4; // one word of alignment at each end
    write_track(program, b' ', size, &boot);
    write_track(
        &mut sectors[DUMMY as usize..],
        b'!',
        DUMMY_BYTES as usize,
        &[],
    );
    CdMedia::with_layout(Box::new(tracks), Arc::new(layout))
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
    assert_eq!(track.index_extent(0), Some(second.start..track.index_one));
    assert!(track.raw_program_end >= seek + 31);
    let mut frame = Frame::default();
    for at in seek..track.index_one {
        assert_eq!(disc.read_raw(at, &mut frame).unwrap(), CdRawStatus::Stored);
        assert!(frame.raw.iter().all(|&b| b == 0));
    }
}

#[test]
fn second_session_has_a_framed_boot_track_and_separate_dummy_track() {
    let disc = fixture_disc();
    let layout = disc.layout().unwrap();
    let session = layout.session(2).unwrap();
    assert_eq!((session.first_track, session.last_track), (2, 3));
    for (number, sequence) in [(2, b' '), (3, b'!')] {
        let track = layout.track(number).unwrap();
        let mut frame = Frame::default();
        let mut bytes = Vec::new();
        for at in track.index_one..track.program_end {
            assert_eq!(disc.read_raw(at, &mut frame).unwrap(), CdRawStatus::Stored);
            for word in frame.raw.chunks_exact(2) {
                bytes.extend_from_slice(&[word[1], word[0]]);
            }
        }
        let end = bytes.iter().rposition(|&b| b != 0).unwrap() + 1;
        let data = &bytes[2..end];
        assert_eq!(&data[..64], b"ATRI".repeat(16));
        assert_eq!(&data[64..95], b"ATARI APPROVED DATA HEADER ATRI");
        assert_eq!(data[95], sequence);
        let tail = &data[data.len() - 96..];
        assert_eq!(&tail[..31], b"ATARI APPROVED DATA TAILER ATRI");
        assert_eq!(tail[31], sequence);
        assert_eq!(&tail[32..], b"ATRI".repeat(16));
        if number == 2 {
            assert_eq!(&data[96..100], &ENTRY.to_be_bytes());
            let size = u32::try_from(PAYLOAD.len()).unwrap();
            assert_eq!(&data[100..104], &size.to_be_bytes());
            assert_eq!(&data[104..104 + PAYLOAD.len()], PAYLOAD);
        } else {
            assert_eq!(data.len(), DUMMY_BYTES as usize);
            assert!(data[96..data.len() - 96].iter().all(|&b| b == 0));
        }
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

#[derive(Default, Debug, PartialEq, Eq)]
struct BootTrace {
    probed: bool,
    fetched: bool,
    expansion_at: Option<u64>,
    butch: bool,
    commands: Vec<u16>,
    frames: Vec<u32>,
    payload_at: Option<u64>,
    mailbox_at: Option<u64>,
}

impl Debugger for BootTrace {
    fn cd_enabled(&self) -> bool {
        true
    }

    fn check(&mut self, _: u64, _: &[DebugEvent]) -> Option<u64> {
        None
    }

    fn retain(&mut self, at: u64, events: &[DebugEvent]) {
        for &event in events {
            match event {
                DebugEvent::Access(a) | DebugEvent::RiscAccess(a) => {
                    self.probed |= (0x80_0000..0x80_2000).contains(&a.address);
                    self.fetched |=
                        a.master == CPU && a.kind == CycleKind::Fetch && a.address == 0x80_2000;
                    self.butch |= (0xdf_ff00..0xdf_ff30).contains(&a.address);
                }
                DebugEvent::Cpu(ProbeEvent::Insn { pc, .. }) => {
                    let address = pc & 0xff_ffff;
                    if address == 0x80_2000 {
                        self.expansion_at.get_or_insert(at);
                    }
                    if address == ENTRY && self.frames.contains(&BOOT) {
                        self.payload_at.get_or_insert(at);
                    }
                }
                DebugEvent::DramWrite { access, .. }
                    if self.payload_at.is_some()
                        && access.master == CPU
                        && access.address as usize == MAILBOX + 2 =>
                {
                    self.mailbox_at.get_or_insert(at);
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
    let first = run_monitor(expansion);
    assert_eq!(first, run_monitor(expansion));
    first
}

fn run_monitor(expansion: &[u8]) -> BootTrace {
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
            // First, last, session count and final lead-out, then each
            // track's number, binary MSF and zero-based session.
            assert_eq!(&dram[0x2c02..0x2c08], &[1, 3, 2, 0, 11, 35]);
            assert_eq!(&dram[0x2c08..0x2c0d], &[1, 0, 2, 0, 0]);
            assert_eq!(&dram[0x2c10..0x2c15], &[2, 0, 8, 12, 1]);
            assert_eq!(&dram[0x2c18..0x2c1d], &[3, 0, 10, 43, 1]);
            assert!(trace.fetched && trace.butch);
            let expansion_at = trace.expansion_at.expect("68000 did not enter the CD ROM");
            let entry_at = trace.payload_at.expect("68000 did not enter the payload");
            let written_at = trace.mailbox_at.expect("no 68000 mailbox write");
            assert!(expansion_at < entry_at && entry_at < written_at);
            let first_read: Vec<_> = (SEEK..=BOOT).collect();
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
        .windows(3)
        .filter(|w| w[2] >> 8 == 0x12)
        .collect();
    let preroll = [0x1000, 0x1108, 0x1206];
    assert_eq!(seeks, [preroll.as_slice(); 2]); // header, then payload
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
    assert!(!stock.fetched && stock.expansion_at.is_none() && !stock.butch);
    assert!(stock.commands.is_empty() && stock.frames.is_empty());

    if let Some(retail) = firmware_file("TOPEMU_JAG_RETAIL_CD_ROM") {
        let control = stock_reset(resolve(Expansion::Retail, &retail), Arc::from([]));
        assert!(control.fetched && control.expansion_at.is_some() && control.butch);
    }

    development_boot(&cd);
}
