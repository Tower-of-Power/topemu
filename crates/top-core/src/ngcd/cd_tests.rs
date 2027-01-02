// SPDX-License-Identifier: MPL-2.0
use super::*;
use crate::{CdMedia, CdTrack, Frame, FrameSource, MediaFault, SectorKind};
use alloc::sync::Arc;
use core::sync::atomic::{AtomicBool, Ordering};
use top_bus::av::{AudioSink, PcmBatch};

const FIRST: u32 = 150;
const SECOND: u32 = 270;
const END: u32 = 390;
const STOP_CPU: [u16; 2] = [0x4e72, 0x2700];

#[derive(Default)]
struct Fixture {
    data: bool,
    unavailable: AtomicBool,
}

impl FrameSource for Fixture {
    fn identity(&self) -> [u8; 32] {
        [u8::from(self.data); 32]
    }

    fn media_digest(&self) -> [u8; 32] {
        self.identity()
    }

    fn read(&self, frame: u32, out: &mut Frame) -> Result<(), MediaFault> {
        if self.unavailable.load(Ordering::Relaxed) {
            return Err(MediaFault {
                frame,
                container: "fixture".into(),
                path: alloc::string::String::new(),
                code: 1,
                reason: "unavailable".into(),
            });
        }
        out.subcode = [0; 96];
        if self.data && frame < SECOND {
            out.kind = SectorKind::Mode1;
            out.raw = mode1();
        } else {
            out.kind = SectorKind::Audio;
            for (i, pair) in out.raw.as_chunks_mut::<4>().0.iter_mut().enumerate() {
                let [l, r] = audio_at(frame, u16::try_from(i).unwrap());
                pair[..2].copy_from_slice(&l.to_le_bytes());
                pair[2..].copy_from_slice(&r.to_le_bytes());
            }
        }
        Ok(())
    }
}

fn audio_at(frame: u32, pair: u16) -> [i16; 2] {
    [
        i16::try_from(frame).unwrap() * 10 + i16::try_from(pair).unwrap(),
        -(i16::try_from(frame).unwrap() * 12 + i16::try_from(pair).unwrap()),
    ]
}

fn mode1() -> [u8; 2352] {
    let mut raw = [0; 2352];
    raw[1..11].fill(0xff);
    raw[12..18].copy_from_slice(&[0, 2, 0, 1, 0x56, 0x78]);
    let edc = top_disc::cdrom::edc(&raw[..2064]).to_le_bytes();
    raw[2064..2068].copy_from_slice(&edc);
    raw
}

fn cd_boot(board: Board, code: &[u16], data: bool) -> (System<Ngcd>, Arc<Fixture>) {
    boot_tracks(
        board,
        code,
        Box::new([
            CdTrack {
                start: 0,
                index_one: FIRST,
                data,
            },
            CdTrack {
                start: SECOND,
                index_one: SECOND,
                data: false,
            },
        ]),
        END,
    )
}

fn boot_tracks(
    board: Board,
    code: &[u16],
    tracks: Box<[CdTrack]>,
    lead_out: u32,
) -> (System<Ngcd>, Arc<Fixture>) {
    let source = Arc::new(Fixture {
        data: tracks[0].data,
        ..Fixture::default()
    });
    let media = CdMedia::new(tracks, lead_out)
        .unwrap()
        .with_frame_source(source.clone())
        .unwrap();
    let discs = Box::new([Disc::new(media).unwrap()]);
    let profile = Profile { board, ..PROFILE };
    let machine = System::ngcd_boot_with_media(
        profile,
        firmware(code),
        None,
        NonZeroU64::MIN,
        discs,
        Some(0),
    )
    .unwrap();
    (machine, source)
}

pub(super) fn mounted_mode1(code: &[u16]) -> System<Ngcd> {
    cd_boot(Board::EarlyTop, code, true).0
}

pub(super) fn start_mode1(m: &mut NgcdMachine, at: u64) {
    dec_write(m, 1, 0x20);
    dec_write(m, 10, 0x84);
    send(m, track_cmd(1), at);
}

fn send(m: &mut NgcdMachine, mut bytes: [u8; 10], at: u64) {
    bytes[9] = !(bytes[..9].iter().sum::<u8>() + 5) & 15;
    for nibble in bytes {
        cpu_access(
            m,
            0xff_0163,
            CycleKind::Write,
            Size::Byte,
            u32::from(nibble),
            at,
        );
        cpu_access(m, 0xff_0165, CycleKind::Write, Size::Byte, 1, at);
    }
}

#[test]
fn diagnostics_accept_invalid_play_and_seek_below_the_program_area() {
    use crate::{DiagnosticEvent, DiagnosticMachine as _, Drive};
    let (mut system, _) = cd_boot(Board::EarlyTop, &STOP_CPU, true);
    for op in [3, 4] {
        let mut replies = Vec::new();
        for logging in [false, true] {
            system.set_diagnostics(logging);
            tamper(&mut system, |m| {
                send(m, [op, 0, 0, 0, 0, 1, 0, 0, 0, 0], 0);
                replies.push(receive(m));
            });
            let mut events = Vec::new();
            assert_eq!(system.drain_diagnostics(&mut |event| events.push(event)), 0);
            if logging {
                assert!(
                    events
                        .iter()
                        .any(|e| matches!(e, DiagnosticEvent::DriveCommand {
                    drive: Drive::NeoGeoCd, op: command, track: None, lba: Some(-75),
                    invalid_target: true, valid_packet: true, ..
                } if *command == op))
                );
            } else {
                assert!(events.is_empty());
            }
        }
        assert_eq!(replies[0], replies[1]);
    }
}

#[test]
fn diagnostics_count_repeated_status_polls() {
    use crate::{DiagnosticEvent, DiagnosticMachine as _, Drive};
    let (mut system, _) = cd_boot(Board::EarlyTop, &STOP_CPU, true);
    system.set_diagnostics(true);
    for _ in 0..3 {
        tamper(&mut system, |m| {
            send(m, [0; 10], 0);
            receive(m);
        });
    }
    let mut events = Vec::new();
    assert_eq!(system.drain_diagnostics(&mut |event| events.push(event)), 0);
    assert_eq!(
        events
            .iter()
            .filter(|e| matches!(e, DiagnosticEvent::DriveCommand { op: 0, .. }))
            .count(),
        1,
    );
    assert!(events.contains(&DiagnosticEvent::DrivePolls {
        drive: Drive::NeoGeoCd,
        status: 2,
        query: 0,
    }));
}

fn receive(m: &mut NgcdMachine) -> [u8; 10] {
    core::array::from_fn(|_| {
        write(m, 0xff_0165, Size::Byte, 2);
        let value = u8::try_from(read(m, 0xff_0161, Size::Byte)).unwrap();
        assert_eq!(read(m, 0xff_0160, Size::Word), u32::from(value));
        write(m, 0xff_0165, Size::Byte, 3);
        assert_eq!(
            u8::try_from(read(m, 0xff_0161, Size::Byte)).unwrap(),
            value | 0x10
        );
        value
    })
}

fn track_cmd(track: u8) -> [u8; 10] {
    [0xb, 0, 0, track, 0, 0, 0, 0, 0, 0]
}

fn query(m: &mut NgcdMachine, selector: u8, track: u8, at: u64) -> [u8; 10] {
    send(m, [2, 0, 0, selector, 0, track, 0, 0, 0, 0], at);
    receive(m)
}

fn dec_write(m: &mut NgcdMachine, index: u8, value: u8) {
    write(m, 0xff_0101, Size::Byte, u32::from(index));
    write(m, 0xff_0102, Size::Word, u32::from(value));
}

fn dec_read(m: &mut NgcdMachine, index: u8) -> u8 {
    write(m, 0xff_0101, Size::Byte, u32::from(index));
    u8::try_from(read(m, 0xff_0102, Size::Word)).unwrap()
}

#[derive(Default, Debug, PartialEq, Eq)]
struct AudioFrames(Vec<[i16; 2]>);

impl AudioSink for AudioFrames {
    fn push(&mut self, batch: PcmBatch<'_>) {
        assert_eq!(batch.rate, 48_000);
        self.0.extend_from_slice(batch.frames);
    }
}

fn pcm_to<O: Observer + Rewind>(
    sys: &mut System<Ngcd>,
    trace: &mut Inspect<O>,
    slot: &mut Slot<NgcdMachine>,
    at: u64,
    pcm: &mut AudioFrames,
) {
    assert!(matches!(
        sys.run_ngcd_with_audio(trace, Time::ngcd(at), slot, pcm),
        RunOutcome::Reached(cut) if cut == Time::ngcd(at)
    ));
}

#[derive(Default)]
struct CdTrace(Vec<Event>);

impl Observer for CdTrace {
    const ENABLED: bool = true;
    type Reason = ();

    fn apply(&mut self, _: u16, _: &Apply) {}
    fn probe(&mut self, _: &ProbeEvent, _: bool) -> Flow<()> {
        Flow::Continue
    }

    fn event(&mut self, _master: u8, event: &Event) {
        if matches!(
            event,
            Event::NgcdCdda { .. }
                | Event::NgcdSector { .. }
                | Event::NgcdAudioSector { .. }
                | Event::NgcdCommunication { .. }
                | Event::NgcdResponse { .. }
        ) {
            self.0.push(*event);
        }
    }
}

impl Rewind for CdTrace {
    type Mark = usize;
    fn mark(&mut self) -> usize {
        self.0.len()
    }
    fn rewind(&mut self, mark: &usize) {
        self.0.truncate(*mark);
    }
}

#[test]
fn toc_packets_are_indexed_and_a_partial_exchange_survives_restore() {
    // the NGCD drive spec (`crates/top-core/src/ngcd/drive.rs`) §1.3, including Geolith's absolute report 1.
    let (mut sys, _) = cd_boot(Board::Front, &STOP_CPU, true);
    let mut slot = sys.slot();
    tamper(&mut sys, |m| {
        assert_eq!(query(m, 4, 0, 0), [9, 4, 0, 1, 0, 2, 0, 0, 0, 10]);
        assert_eq!(&query(m, 3, 0, 0)[2..8], &[0, 0, 0, 5, 1, 5]);
        assert_eq!(&query(m, 5, 1, 0)[1..9], &[5, 0, 0, 0, 2, 8, 0, 1]);
        assert_eq!(&query(m, 5, 2, 0)[1..9], &[5, 0, 0, 0, 3, 4, 5, 2]);
        assert_eq!(&query(m, 0, 0, 0)[2..9], &[0, 0, 0, 2, 0, 0, 4]);
        assert_eq!(&query(m, 1, 0, 0)[2..9], &[0, 0, 0, 2, 0, 0, 4]);
        assert_eq!(&query(m, 2, 0, 0)[1..9], &[2, 0, 1, 0, 1, 0, 0, 4]);

        for nibble in [0xb, 0, 0] {
            write(m, 0xff_0163, Size::Byte, nibble);
            write(m, 0xff_0165, Size::Byte, 1);
        }
    });
    sys.save(&mut slot).unwrap();
    for restore in [false, true] {
        if restore {
            sys.load(&mut slot).unwrap();
        }
        tamper(&mut sys, |m| {
            // MOVE TO TRACK 02 with a valid checksum.
            for nibble in [2, 0, 0, 0, 0, 0, 13] {
                write(m, 0xff_0163, Size::Byte, nibble);
                write(m, 0xff_0165, Size::Byte, 1);
            }
            assert_eq!(receive(m), [1, 2, 0, 2, 0, 0, 0, 0, 0, 5]);
            send(m, [3, 0, 0, 0, 0, 8, 7, 5, 0, 0], 0);
            assert_eq!(&receive(m)[..3], &[1, 0, 0]); // Frame 75 is invalid.
            assert_eq!(m.controls.drive.audio_cursor(), Some((SECOND, 0)));
        });
    }
}

#[test]
fn native_board_cadence_uses_the_same_address_grid_and_independent_audio_rate() {
    for (board, data_period) in [
        (Board::Front, Grid::DATA_SECTOR),
        (Board::EarlyTop, Grid::DATA_SECTOR),
        (Board::LateTop, Grid::DATA_SECTOR),
        (Board::Cdz, Grid::CDZ_DATA_SECTOR),
    ] {
        let (mut sys, _) = cd_boot(board, &STOP_CPU, true);
        let mut slot = sys.slot();
        tamper(&mut sys, |m| {
            dec_write(m, 10, 0x84);
            send(m, track_cmd(1), 0);
        });
        let mut trace = Inspect::trace(CdTrace::default(), TableKind::Fast);
        run(&mut sys, &mut trace, 2 * data_period + 1, &mut slot);
        assert_eq!(
            trace.obs.0,
            [
                Event::NgcdSector {
                    at: data_period,
                    lba: 0
                },
                Event::NgcdCommunication { at: data_period },
                Event::NgcdSector {
                    at: 2 * data_period,
                    lba: 1
                },
                Event::NgcdCommunication {
                    at: 2 * data_period
                },
            ]
        );

        if matches!(board, Board::Front | Board::Cdz) {
            let at = sys.cut().edge;
            tamper(&mut sys, |m| {
                send(m, track_cmd(2), at);
            });
            trace.obs.0.clear();
            run(&mut sys, &mut trace, at + Grid::TICKS_PER_SECOND, &mut slot);
            let audio: Vec<_> = trace
                .obs
                .0
                .iter()
                .filter_map(|event| match event {
                    Event::NgcdCdda {
                        at,
                        lba,
                        pair,
                        sample,
                    } => Some((*at, *lba, *pair, *sample)),
                    _ => None,
                })
                .collect();
            assert_eq!(audio.len(), 44_100);
            let first = at.div_ceil(Grid::CDDA_PAIR) * Grid::CDDA_PAIR;
            assert_eq!(audio[0], (first, SECOND - FIRST, 0, audio_at(SECOND, 0)));
            assert_eq!(
                audio[588],
                (
                    first + Grid::CDDA_SECTOR,
                    SECOND + 1 - FIRST,
                    0,
                    audio_at(SECOND + 1, 0)
                )
            );
        }
    }
}

#[test]
fn audio_disc_probe_is_silent_until_the_player_starts_track_one() {
    // the NGCD drive spec (`crates/top-core/src/ngcd/drive.rs`) §1.4, single-source stock BIOS traces. The synthetic player
    // waits for pad 1 A (active low), then sends Move to track 01.
    let mut player = vec![0x0839, 4, 0x0030, 0, 0x66f6]; // BTST #4,$300000; BNE.S back
    for nibble in [0xb, 0, 0, 1, 0, 0, 0, 0, 0, 0xe] {
        player.extend_from_slice(&[0x13fc, nibble, 0xff, 0x0163, 0x13fc, 1, 0xff, 0x0165]);
    }
    player.extend_from_slice(&STOP_CPU);
    for board in [Board::Front, Board::EarlyTop, Board::Cdz] {
        let (mut sys, _) = cd_boot(board, &player, false);
        let mut slot = sys.slot();
        let mut trace = Inspect::trace(CdTrace::default(), TableKind::Fast);
        let mut pcm = AudioFrames::default();
        tamper(&mut sys, |m| {
            dec_write(m, 1, 0xe2);
            dec_write(m, 10, 0xa7);
            dec_write(m, 11, 0xf0);
            send(m, [3, 0, 0, 0, 0, 2, 1, 3, 0, 0], 0); // Play at LBA 13
            assert_eq!(&receive(m)[..4], &[1, 2, 0, 1]);
        });
        let at = 2 * Grid::CDDA_SECTOR + 1;
        pcm_to(&mut sys, &mut trace, &mut slot, at, &mut pcm);
        tamper(&mut sys, |m| {
            // The silent probe still advances at 75 Hz and reports audio Q.
            assert_eq!(&query(m, 0, 0, at)[..9], &[1, 0, 0, 0, 0, 2, 1, 5, 0]);
            assert_eq!(read(m, 0xff_0188, Size::Word), 0);
            // Front and Top can send a queued Play retry after decoder
            // teardown. It must neither unmute the tail nor publish a block.
            dec_write(m, 10, 0);
            send(m, [3, 0, 0, 0, 0, 2, 1, 3, 0, 0], at);
        });
        let mut saved = sys.slot();
        sys.save(&mut saved).unwrap();
        tamper(&mut sys, |m| send(m, track_cmd(1), at));
        sys.load(&mut saved).unwrap();
        let stop = at + Grid::CDDA_SECTOR;
        pcm_to(&mut sys, &mut trace, &mut slot, stop, &mut pcm);
        tamper(&mut sys, |m| send(m, [1, 0, 0, 0, 0, 0, 0, 0, 0, 0], stop));
        let press = stop + Grid::CDDA_SECTOR;
        pcm_to(&mut sys, &mut trace, &mut slot, press, &mut pcm);
        assert!(pcm.0.iter().all(|&pair| pair == [0; 2]));
        assert!(!trace.obs.0.iter().any(|e| matches!(e,
            Event::NgcdCdda { sample, .. } if *sample != [0; 2]
        )));
        let blocks = trace.obs.0.iter().filter_map(|e| match e {
            Event::NgcdAudioSector { lba, .. } => Some(*lba),
            _ => None,
        });
        assert!(blocks.eq([13, 14]));

        sys.submit_ngcd_pad(Time::ngcd(press), 0, 0x10, 0).unwrap();
        pcm.0.clear();
        pcm_to(
            &mut sys,
            &mut trace,
            &mut slot,
            press + Grid::CDDA_SECTOR,
            &mut pcm,
        );
        assert!(pcm.0.iter().any(|&[left, right]| left > 0 && right < 0));
        assert!(trace.obs.0.iter().any(|e| matches!(e,
            Event::NgcdCdda { lba: 0, pair: 0, sample, .. } if *sample == audio_at(FIRST, 0)
        )));
    }
}

#[test]
fn audio_probe_inserts_sync_and_reports_failed_blocks_until_disabled() {
    // See decoder.rs §2.3. SYDEN alone hunts for a real pattern. With SYDEN
    // and SYIEN both set, protected sync adds periodic boundaries.
    for board in [Board::Front, Board::EarlyTop, Board::Cdz] {
        let (mut sys, _) = cd_boot(board, &STOP_CPU, false);
        let mut slot = sys.slot();
        let mut trace = Inspect::trace(CdTrace::default(), TableKind::Fast);
        tamper(&mut sys, |m| {
            write(m, 0xff_0002, Size::Word, 0x0550);
            dec_write(m, 1, 0xe2);
            dec_write(m, 10, 0xa7);
            send(m, [3, 0, 0, 0, 0, 2, 1, 3, 0, 0], 0);
        });
        for (n, ctrl1) in [(1, 0x70), (2, 0xb0)] {
            tamper(&mut sys, |m| dec_write(m, 11, ctrl1));
            let at = n * Grid::CDDA_SECTOR;
            run(&mut sys, &mut trace, at + 1, &mut slot);
            tamper(&mut sys, |m| {
                assert_eq!(dec_read(m, 1), 0xfd, "CTRL1={ctrl1:#04x}");
                assert_eq!([8, 9].map(|i| dec_read(m, i)), [0, 0], "CTRL1={ctrl1:#04x}");
            });
        }
        tamper(&mut sys, |m| dec_write(m, 11, 0xf0));
        for n in 3..=4 {
            let at = n * Grid::CDDA_SECTOR;
            run(&mut sys, &mut trace, at, &mut slot);
            assert_eq!(tamper(&mut sys, |m| dec_read(m, 1)), 0xfd);
            run(&mut sys, &mut trace, at + 1, &mut slot);
            tamper(&mut sys, |m| {
                assert_eq!(m.controls.irq.acknowledge(2), Some(0x15));
                assert_eq!(dec_read(m, 1), 0xdd);
                assert_eq!(dec_read(m, 12), 0x21); // NOSYNC + UCEBLK, no ILSYNC or CRCOK
                let pt = u16::from_le_bytes([dec_read(m, 8), dec_read(m, 9)]);
                assert_eq!(pt, u16::try_from(n - 2).unwrap() * 2352);
                let frame = FIRST + 12 + u32::try_from(n).unwrap();
                let [left, right] = audio_at(frame, 3);
                // ECMA-130 Annex B starts with 01 80 00 60 at byte 12.
                let [left_lo, left_hi] = left.to_le_bytes();
                let [right_lo, right_hi] = right.to_le_bytes();
                let header = [left_lo ^ 1, left_hi ^ 0x80, right_lo, right_hi ^ 0x60];
                assert_eq!([4, 5, 6, 7].map(|i| dec_read(m, i)), header);
                let start = usize::from(pt);
                assert_eq!(
                    &m.memory.ram[board::DECODER_RAM].bytes()[start..start + 4],
                    &header
                );
                dec_read(m, 15);
                assert_eq!(dec_read(m, 1), 0xfd);
                write(m, 0xff_000f, Size::Byte, 0x20);
            });
        }
        tamper(&mut sys, |m| dec_write(m, 10, 0));
        run(&mut sys, &mut trace, 5 * Grid::CDDA_SECTOR + 1, &mut slot);
        assert_eq!(tamper(&mut sys, |m| dec_read(m, 1)), 0xfd);

        let publications: Vec<_> = trace
            .obs
            .0
            .iter()
            .copied()
            .filter(|e| matches!(e, Event::NgcdAudioSector { .. } | Event::NgcdSector { .. }))
            .collect();
        assert_eq!(
            publications,
            [
                Event::NgcdAudioSector {
                    at: 3 * Grid::CDDA_SECTOR,
                    lba: 15,
                },
                Event::NgcdAudioSector {
                    at: 4 * Grid::CDDA_SECTOR,
                    lba: 16,
                },
            ]
        );
    }
}

#[test]
fn cdz_resumes_audio_from_the_retained_position_after_recognition_stop() {
    // the NGCD drive spec (`crates/top-core/src/ngcd/drive.rs`) §1.2, single-source (NeoCD) with the stock CDZ BIOS trace.
    let resume = [7, 0, 0, 0, 0, 0, 0, 0, 0, 0];
    for board in [Board::Front, Board::EarlyTop, Board::LateTop, Board::Cdz] {
        let (mut sys, _) = cd_boot(board, &STOP_CPU, false);
        let mut slot = sys.slot();
        let mut trace = Inspect::trace(CdTrace::default(), TableKind::Fast);
        let mut pcm = AudioFrames::default();
        let at = tamper(&mut sys, |m| {
            dec_write(m, 1, 0xe2);
            dec_write(m, 10, 0xa7);
            dec_write(m, 11, 0xf0);
            send(m, [3, 0, 0, 0, 0, 2, 1, 3, 0, 0], 0); // Probe at LBA 13
            2 * Grid::CDDA_SECTOR + 1
        });
        pcm_to(&mut sys, &mut trace, &mut slot, at, &mut pcm);
        assert!(pcm.0.iter().all(|&pair| pair == [0; 2]));

        tamper(&mut sys, |m| {
            dec_write(m, 10, 0);
            send(m, [1, 0, 0, 0, 0, 0, 0, 0, 0, 0], at);
            assert_eq!(receive(m)[0], 0);
            assert_eq!(m.controls.drive.audio_cursor(), None);
            // The recognition probe advanced two sectors.
            assert_eq!(&query(m, 0, 0, at)[..8], &[9, 0, 0, 0, 0, 2, 1, 5]);
        });

        if board == Board::Cdz {
            for offset in 0..2 {
                let start = at + u64::from(offset) * Grid::CDDA_SECTOR;
                tamper(&mut sys, |m| {
                    send(m, resume, start);
                    assert_eq!(&receive(m)[..2], &[1, 0]);
                });
                trace.obs.0.clear();
                pcm.0.clear();
                pcm_to(
                    &mut sys,
                    &mut trace,
                    &mut slot,
                    start + Grid::CDDA_SECTOR,
                    &mut pcm,
                );
                let resumed_lba = 15 + offset;
                let first_pair = trace.obs.0.iter().find_map(|event| match event {
                    Event::NgcdCdda {
                        lba, pair, sample, ..
                    } => Some((*lba, *pair, *sample)),
                    _ => None,
                });
                assert_eq!(
                    first_pair,
                    Some((resumed_lba, 0, audio_at(FIRST + resumed_lba, 0)))
                );
                assert!(pcm.0.iter().any(|&[left, right]| left > 0 && right < 0));
            }
        } else {
            tamper(&mut sys, |m| {
                send(m, resume, at);
                assert_eq!(receive(m)[0], 9);
                assert_eq!(m.controls.drive.audio_cursor(), None);
                send(m, track_cmd(1), at);
                assert_eq!(m.controls.drive.audio_cursor(), Some((FIRST, 0)));
            });
        }
    }
}

#[test]
fn playback_seek_skip_pause_and_file_restore_keep_native_cursor_and_mix() {
    let (mut sys, _) = cd_boot(Board::Cdz, &STOP_CPU, false);
    let mut slot = sys.slot();
    let mut scratch = sys.state_scratch();
    let mut trace = Inspect::trace(CdTrace::default(), TableKind::Fast);
    let mut pcm = AudioFrames::default();
    tamper(&mut sys, |m| {
        send(m, track_cmd(1), 0);
    });
    pcm_to(
        &mut sys,
        &mut trace,
        &mut slot,
        Grid::CDDA_PAIR + 1,
        &mut pcm,
    );
    tamper(&mut sys, |m| {
        let [l, r] = audio_at(FIRST, 0);
        assert_eq!(
            read(m, 0xff_0188, Size::Word),
            u32::from(u16::from_ne_bytes(l.to_ne_bytes()).reverse_bits())
        );
        assert_eq!(
            read(m, 0xff_018a, Size::Word),
            u32::from(u16::from_ne_bytes(r.to_ne_bytes()).reverse_bits())
        );
    });
    let cut = sys.cut().edge;
    let mut file = vec![0; 9 * 1024 * 1024];
    let len = sys.save_ngcd_file(&mut file, &mut scratch).unwrap();
    let end = 7 * Grid::CDDA_PAIR;
    let mut expected = AudioFrames::default();
    trace.obs.0.clear();
    pcm_to(&mut sys, &mut trace, &mut slot, end, &mut expected);
    let fingerprint = hash(&mut sys);
    let events = core::mem::take(&mut trace.obs.0);
    sys.load_ngcd_file(
        &file[..len],
        &mut scratch,
        &mut top_state::file::Directory::new(32),
    )
    .unwrap();
    let mut actual = AudioFrames::default();
    pcm_to(&mut sys, &mut trace, &mut slot, cut + 1, &mut actual);
    pcm_to(&mut sys, &mut trace, &mut slot, end, &mut actual);
    assert_eq!(expected, actual);
    assert_eq!(events, trace.obs.0);
    assert_eq!(hash(&mut sys), fingerprint);

    tamper(&mut sys, |m| {
        send(m, [6, 0, 0, 0, 0, 0, 0, 0, 0, 0], end);
        assert_eq!(receive(m)[0], 4);
        assert_eq!(read(m, 0xff_0188, Size::Word), 0);
        send(m, [7, 0, 0, 0, 0, 0, 0, 0, 0, 0], end);
        assert_eq!(m.controls.drive.audio_cursor(), Some((FIRST, 0)));
        send(m, [4, 0, 0, 0, 0, 3, 4, 5, 0, 0], end);
        assert_eq!(&receive(m)[..2], &[2, 0]);
    });
    let mut positional = vec![0; sys.ngcd_positional_size()];
    sys.save_ngcd_positional(&mut positional, &mut scratch)
        .unwrap();
    for restore in [false, true] {
        if restore {
            sys.load_ngcd_positional(&positional, &mut scratch).unwrap();
        }
        tamper(&mut sys, |m| {
            send(m, [0; 10], end);
            assert_eq!(&receive(m)[..2], &[4, 0]);
            assert_eq!(&query(m, 2, 0, end)[..6], &[4, 2, 0, 2, 0, 1]);
            send(m, [7, 0, 0, 0, 0, 0, 0, 0, 0, 0], end);
            assert_eq!(m.controls.drive.audio_cursor(), None);
            send(m, track_cmd(2), end);
            assert_eq!(m.controls.drive.audio_cursor(), Some((SECOND, 0)));
        });
    }
}

#[test]
fn mode1_publication_is_independent_of_sync_insertion() {
    let raw = mode1();
    let mut expected_ram = vec![0; decoder::DECODER_LEN];
    let start = 0x0930 - 12; // Initial WA points to the header, after the sync field.
    expected_ram[start..start + raw.len()].copy_from_slice(&raw);

    for ctrl1 in [0x30, 0x70, 0xf0] {
        let (mut sys, _) = cd_boot(Board::EarlyTop, &STOP_CPU, true);
        let mut slot = sys.slot();
        tamper(&mut sys, |m| {
            dec_write(m, 1, 0xe2);
            dec_write(m, 10, 0xa7);
            dec_write(m, 11, ctrl1);
            send(m, track_cmd(1), 0);
        });
        run(&mut sys, &mut Play, Grid::DATA_SECTOR + 1, &mut slot);

        tamper(&mut sys, |m| {
            assert_eq!(
                m.memory.ram[board::DECODER_RAM].bytes(),
                expected_ram.as_slice(),
                "CTRL1={ctrl1:#04x}"
            );
            assert_eq!(dec_read(m, 1), 0xdd); // Active-low DECI before reading STAT3.
            assert_eq!([4, 5, 6, 7].map(|i| dec_read(m, i)), [0, 2, 0, 1]);
            assert_eq!([8, 9].map(|i| dec_read(m, i)), [0x30, 0x09]);
            assert_eq!([10, 11].map(|i| dec_read(m, i)), [0x60, 0x12]);
            let status = [12, 13, 14, 15].map(|i| dec_read(m, i));
            assert_eq!(status, [0x80, 0, 0x10, 0]);
            assert_eq!(dec_read(m, 1), 0xfd);
        });
    }
}

#[test]
fn controller_snapshot_preserves_pending_decoder_irq_and_index() {
    let (mut sys, _) = cd_boot(Board::Cdz, &STOP_CPU, true);
    tamper(&mut sys, |m| {
        write(m, 0xff_0002, Size::Word, 0x0550);
        start_mode1(m, 0);
        // A data read with STAT3 selected would clear DECI and advance AR.
        write(m, 0xff_0101, Size::Byte, 15);
    });
    let mut slot = sys.slot();
    run(&mut sys, &mut Play, Grid::CDZ_DATA_SECTOR + 1, &mut slot);
    let cut = sys.cut();
    let before = hash(&mut sys);
    let state = sys.ngcd_debug_controller();
    assert_eq!(state.decoder.ar, 15);
    assert!(state.decoder.deci);
    assert_eq!(state.decoder.ifstat & 0x20, 0);
    assert_eq!(state.decoder.head, [0, 2, 0, 1]);
    assert_eq!((state.decoder.pt, state.decoder.wa), (0x930, 0x1260));
    assert_ne!(state.irq_pending & top_bus::neo_irq::DECODER, 0);
    assert_eq!(sys.ngcd_debug_controller(), state);
    assert_eq!(sys.cut(), cut);
    assert_eq!(hash(&mut sys), before);
    tamper(&mut sys, |m| {
        assert_eq!(m.controls.irq.acknowledge(2), Some(0x15));
        read(m, 0xff_0103, Size::Byte);
    });
    let after = sys.ngcd_debug_controller();
    assert_eq!(after.decoder.ar, 1);
    assert!(!after.decoder.deci);
}

#[test]
fn decoder_owns_wrapped_publication_transfer_and_irq_lifetimes() {
    let (mut sys, _) = cd_boot(Board::Cdz, &STOP_CPU, true);
    let mut slot = sys.slot();
    tamper(&mut sys, |m| {
        dec_write(m, 1, 0x22);
        dec_write(m, 8, 0xfe);
        dec_write(m, 9, 0xff);
        dec_write(m, 10, 0x84);
        write(m, 0xff_0002, Size::Word, 0x0550);
        write(m, 0xff_0181, Size::Byte, 1);
        assert_eq!(dec_read(m, 1), 0xfd);
        send(m, track_cmd(1), 0);
    });
    run(&mut sys, &mut Play, Grid::CDZ_DATA_SECTOR + 1, &mut slot);
    tamper(&mut sys, |m| {
        assert_eq!(read(m, 0xff_000f, Size::Byte), 0x30);
        assert_eq!(m.controls.irq.acknowledge(2), Some(0x15));
        assert_eq!(m.controls.irq.acknowledge(2), Some(0x16));
        assert_eq!(dec_read(m, 1), 0xdd);
        write(m, 0xff_0101, Size::Byte, 4);
        assert_eq!(
            core::array::from_fn::<_, 8, _>(
                |_| u8::try_from(read(m, 0xff_0103, Size::Byte)).unwrap()
            ),
            [0, 2, 0, 1, 0xfe, 0xff, 0x2e, 9]
        );
        assert_eq!(dec_read(m, 12), 0x80);
        assert_eq!(
            &m.memory.ram[board::DECODER_RAM].bytes()[2..4],
            &[0x56, 0x78]
        );
        dec_read(m, 15);
        assert_eq!(read(m, 0xff_0103, Size::Byte), 0xfd); // AR wraps F → 1.
        assert_eq!(read(m, 0xff_000f, Size::Byte), 0x30);
        write(m, 0xff_000f, Size::Byte, 0x30);

        dec_write(m, 2, 1);
        dec_write(m, 4, 2);
        dec_write(m, 6, 0);
        assert_eq!(dec_read(m, 1), 0xf5);
        dma_tests::program(m, 0xffc5, 0x0400, 0, 1);
        let start = dma::Dma::prepare(&m.controls, m.memory.video.bank());
        start.commit(&mut m.memory, &mut m.controls, Grid::CDZ_DATA_SECTOR + 1);
        assert_eq!(read(m, 0x0400, Size::Word), 0x5678);
        assert_eq!(m.controls.decoder.transfer.dac, 4);
        assert_eq!(dec_read(m, 1), 0xbd);
        assert_eq!(read(m, 0xff_000f, Size::Byte), 0);
        dec_write(m, 7, 0);
        assert_eq!(dec_read(m, 1), 0xfd);
        dec_write(m, 15, 0);
        assert_eq!(read(m, 0xff_0103, Size::Byte), 0);
        assert_eq!(dec_read(m, 10), 0x30);
        assert_eq!(dec_read(m, 1), 0xff);
        assert_eq!(m.memory.ram[board::DECODER_RAM].bytes()[2], 0);
    });
}

#[test]
fn media_fault_retains_the_exclusive_cut_and_returns_a_retryable_prefix() {
    let (mut sys, source) = cd_boot(Board::EarlyTop, &STOP_CPU, false);
    let mut slot = sys.slot();
    let mut trace = Inspect::trace(CdTrace::default(), TableKind::Fast);
    let at = Grid::CDDA_PAIR;
    tamper(&mut sys, |m| send(m, track_cmd(1), 0));
    source.unavailable.store(true, Ordering::Relaxed);
    let mut pcm = AudioFrames::default();
    assert!(matches!(
        sys.run_ngcd_with_audio(&mut trace, Time::ngcd(at + 1), &mut slot, &mut pcm),
        RunOutcome::MediaFault { cut, fault } if cut == Time::ngcd(at) && fault.frame == FIRST
    ));
    assert!(trace.obs.0.is_empty());
    assert_eq!(pcm.0, [[0; 2]; 2]);
    source.unavailable.store(false, Ordering::Relaxed);
    pcm_to(&mut sys, &mut trace, &mut slot, at + 1, &mut pcm);
    assert_eq!(
        trace.obs.0,
        [Event::NgcdCdda {
            at,
            lba: 0,
            pair: 0,
            sample: audio_at(FIRST, 0)
        }]
    );
}

#[test]
fn open_wins_over_sector_and_sample_with_ordered_manifest_swaps() {
    for data in [false, true] {
        let t = Grid::DATA_SECTOR;
        for open in [t - 1, t, t + 1] {
            let build = || {
                let (mut sys, _) = cd_boot(Board::Front, &STOP_CPU, data);
                tamper(&mut sys, |m| {
                    dec_write(m, 10, 0x84);
                    send(m, track_cmd(1), 0);
                });
                assert_eq!(
                    sys.submit_ngcd(Time::ngcd(open), Input::Insert(0)),
                    Err(SubmitError::Invalid)
                );
                for input in [Input::TrayOpen(true), Input::Eject, Input::Insert(0)] {
                    sys.submit_ngcd(Time::ngcd(open), input).unwrap();
                }
                assert_eq!(
                    sys.submit_ngcd(Time::ngcd(open), Input::Insert(1)),
                    Err(SubmitError::Invalid)
                );
                sys
            };
            let mut large = build();
            let mut large_slot = large.slot();
            let mut large_trace = Inspect::trace(CdTrace::default(), TableKind::Fast);
            let mut expected = AudioFrames::default();
            pcm_to(
                &mut large,
                &mut large_trace,
                &mut large_slot,
                t + 2,
                &mut expected,
            );

            let mut sys = build();
            let mut slot = sys.slot();
            let mut saved = sys.slot();
            let mut trace = Inspect::trace(CdTrace::default(), TableKind::Exact);
            let mut pcm = AudioFrames::default();
            pcm_to(&mut sys, &mut trace, &mut slot, t - 1, &mut pcm);
            sys.save(&mut saved).unwrap();
            let mark = trace.obs.mark();
            let first = pcm.0.len();
            for restore in [false, true] {
                if restore {
                    sys.load(&mut saved).unwrap();
                    trace.obs.rewind(&mark);
                    pcm.0.truncate(first);
                }
                pcm_to(&mut sys, &mut trace, &mut slot, t, &mut pcm);
                pcm_to(&mut sys, &mut trace, &mut slot, t + 1, &mut pcm);
                let event_on_t = trace.obs.0.iter().any(|e| match e {
                    Event::NgcdCdda { at, .. }
                    | Event::NgcdSector { at, .. }
                    | Event::NgcdAudioSector { at, .. } => *at == t,
                    _ => false,
                });
                assert_eq!(event_on_t, open > t);
                pcm_to(&mut sys, &mut trace, &mut slot, t + 2, &mut pcm);
                tamper(&mut sys, |m| {
                    assert_eq!(read(m, 0xff_0188, Size::Word), 0);
                    assert_eq!(&query(m, 4, 0, t + 2)[..6], &[0, 4, 0, 1, 0, 0]);
                    assert_eq!(m.controls.drive.inserted, Some(0));
                });
                tamper(&mut large, |m| query(m, 4, 0, t + 2));
                // Restore the uninterrupted side's link before doing another report.
                assert_eq!(hash(&mut sys), hash(&mut large));
                assert_eq!(pcm, expected);
                assert_eq!(trace.obs.0, large_trace.obs.0);
            }
        }
    }
}

#[test]
fn real_decoder_publication_at_dma_start_is_visible_before_the_strobe() {
    let code = [0x13fc, 0x0040, 0x00ff, 0x0061, 0x4e72, 0x2700];
    let (mut probe, _) = cd_boot(Board::Cdz, &code, true);
    let mut slot = probe.slot();
    let mut trace = Inspect::trace(Trace::default(), TableKind::Exact);
    run(&mut probe, &mut trace, 80_000, &mut slot);
    let delay = Grid.align_up(&MAIN_CLOCK, Time::ngcd(Grid::CDZ_DATA_SECTOR));
    let t = delay
        + trace
            .obs
            .effects
            .iter()
            .find(|e| e.addr == 0xff_0061 && e.written == 0x40)
            .unwrap()
            .at
            .edge;
    for publication in [t - 1, t, t + 1] {
        let build = || {
            let (mut sys, _) = cd_boot(Board::Cdz, &code, true);
            tamper(&mut sys, |m| {
                send(m, track_cmd(1), 0);
                write(m, 0xff_0002, Size::Word, 0x0550);
                write(m, 0xff_0181, Size::Byte, 1);
                dec_write(m, 1, 0x22);
                dec_write(m, 10, 0x84);
                dec_write(m, 2, 1);
                dec_write(m, 4, 0x34);
                dec_write(m, 5, 9);
                dec_write(m, 6, 0);
                assert!(m.memory.ram[board::DECODER_RAM].write(0x934, &[0x12, 0x34]));
                dma_tests::program(m, 0xffc5, 0x0400, 0, 1);
                delay_main(m, delay);
                drive_service_at(m, publication);
            });
            sys
        };
        let mut baseline = build();
        let mut sys = build();
        let end = delay + 80_000;
        let mut baseline_slot = baseline.slot();
        let mut baseline_trace = Inspect::trace(Trace::default(), TableKind::Fast);
        let mut baseline_pcm = AudioFrames::default();
        pcm_to(
            &mut baseline,
            &mut baseline_trace,
            &mut baseline_slot,
            end,
            &mut baseline_pcm,
        );

        let mut slot = sys.slot();
        let mut saved = sys.slot();
        let mut trace = Inspect::trace(Trace::default(), TableKind::Exact);
        let mut pcm = AudioFrames::default();
        pcm_to(&mut sys, &mut trace, &mut slot, t - 1, &mut pcm);
        sys.save(&mut saved).unwrap();
        let mark = trace.obs.mark();
        let first = pcm.0.len();
        for restore in [false, true] {
            if restore {
                sys.load(&mut saved).unwrap();
                trace.obs.rewind(&mark);
                pcm.0.truncate(first);
            }
            for cut in [t, t + 1, end] {
                pcm_to(&mut sys, &mut trace, &mut slot, cut, &mut pcm);
            }
            assert_eq!(
                tamper(&mut sys, |m| read(m, 0x0400, Size::Word)),
                if publication <= t { 0x5678 } else { 0x1234 }
            );
            assert_eq!(tamper(&mut sys, |m| read(m, 0xff_000f, Size::Byte)), 0x30);
            assert_eq!(hash(&mut sys), hash(&mut baseline));
            assert_eq!(pcm, baseline_pcm);
            assert_eq!(trace.obs.events, baseline_trace.obs.events);
            assert_eq!(trace.obs.effects, baseline_trace.obs.effects);
        }
    }
}

#[test]
fn decoder_error_flags_and_capture_preserve_the_bypassed_bytes() {
    // All-zero EDAC words are valid codewords. The absent sync is deliberate
    // and independently reported, even after the only symbol error is fixed.
    let mut raw = [0; 2352];
    raw[16] = 0x47;
    let (mut sys, _) = cd_boot(Board::Front, &STOP_CPU, true);
    tamper(&mut sys, |m| {
        for (ctrl0, ctrl1, flags, stat3, visible) in [
            (0x84, 0x00, 0x20, 0, 0x47),
            (0xa5, 0x00, 0x20, 0x20, 0x47),
            (0xa5, 0x10, 0x20, 0x20, 0),
        ] {
            dec_write(m, 8, 0);
            dec_write(m, 9, 0);
            dec_write(m, 10, ctrl0);
            dec_write(m, 11, ctrl1);
            assert!(
                !m.controls
                    .decoder
                    .publish(&raw, &mut m.memory.ram[board::DECODER_RAM])
            );
            assert_eq!(dec_read(m, 12), flags);
            assert_eq!(dec_read(m, 15), stat3);
            assert_eq!(m.memory.ram[board::DECODER_RAM].bytes()[4], visible);
            assert_eq!(raw[16], 0x47);
        }
        dec_write(m, 10, 0x80);
        dec_write(m, 8, 0x34);
        dec_write(m, 9, 0x12);
        m.controls
            .decoder
            .publish(&mode1(), &mut m.memory.ram[board::DECODER_RAM]);
        assert_eq!(dec_read(m, 8), 0);
        assert_eq!(dec_read(m, 9), 0);
        assert_eq!(dec_read(m, 10), 0x34);
        assert_eq!(dec_read(m, 11), 0x12);
        assert_eq!(dec_read(m, 12), 0x80);
        assert_eq!(dec_read(m, 15), 0);

        // Bytes in the sync field are outside the P/Q correction words.
        let mut missing_sync = [0; 2352];
        missing_sync[1] = 1;
        dec_write(m, 10, 0xa5);
        m.controls
            .decoder
            .publish(&missing_sync, &mut m.memory.ram[board::DECODER_RAM]);
        assert_eq!(dec_read(m, 12), 0x21);
        assert_eq!(dec_read(m, 15), 0);
    });
}

const FINAL_NIBBLE: [u16; 6] = [0x13fc, 1, 0x00ff, 0x0165, 0x4e72, 0x2700];

fn final_nibble_strobe() -> u64 {
    let mut probe = boot(&FINAL_NIBBLE);
    let mut slot = probe.slot();
    let mut trace = Inspect::trace(Trace::default(), TableKind::Exact);
    run(&mut probe, &mut trace, 80_000, &mut slot);
    effect_edge(&trace.obs, MAIN, 0xff_0165)
}

fn stage_command(m: &mut NgcdMachine, mut bytes: [u8; 10], strobe: u64, unshifted: u64) {
    bytes[9] = !(bytes[..9].iter().sum::<u8>() + 5) & 15;
    for nibble in &bytes[..9] {
        write(m, 0xff_0163, Size::Byte, u32::from(*nibble));
        write(m, 0xff_0165, Size::Byte, 1);
    }
    write(m, 0xff_0163, Size::Byte, u32::from(bytes[9]));
    delay_main(m, strobe - unshifted);
}

fn replay_cd_edges(mut sys: System<Ngcd>, cuts: [u64; 4]) -> Vec<Event> {
    let mut baseline_slot = sys.slot();
    let mut checkpoint = sys.slot();
    sys.save(&mut checkpoint).unwrap();
    let mut baseline = Inspect::trace(CdTrace::default(), TableKind::Fast);
    let mut expected = AudioFrames::default();
    pcm_to(
        &mut sys,
        &mut baseline,
        &mut baseline_slot,
        cuts[3],
        &mut expected,
    );
    let expected_hash = hash(&mut sys);
    sys.load(&mut checkpoint).unwrap();

    let mut slot = sys.slot();
    let mut save = sys.slot();
    let mut trace = Inspect::trace(CdTrace::default(), TableKind::Exact);
    let mut pcm = AudioFrames::default();
    pcm_to(&mut sys, &mut trace, &mut slot, cuts[0], &mut pcm);
    sys.save(&mut save).unwrap();
    let mark = trace.obs.mark();
    let first = pcm.0.len();
    for restore in [false, true] {
        if restore {
            sys.load(&mut save).unwrap();
            trace.obs.rewind(&mark);
            pcm.0.truncate(first);
        }
        for cut in &cuts[1..] {
            pcm_to(&mut sys, &mut trace, &mut slot, *cut, &mut pcm);
            assert!(trace.obs.0.iter().all(|e| event_at(*e) < *cut));
        }
        assert_eq!(trace.obs.0, baseline.obs.0);
        assert_eq!(pcm, expected);
        assert_eq!(hash(&mut sys), expected_hash);
    }
    trace.obs.0
}

fn event_at(event: Event) -> u64 {
    match event {
        Event::NgcdResponse { at, .. }
        | Event::NgcdCommunication { at }
        | Event::NgcdCdda { at, .. }
        | Event::NgcdAudioSector { at, .. }
        | Event::NgcdSector { at, .. } => at,
        _ => unreachable!("CD trace only records drive events"),
    }
}

#[test]
fn legal_seek_strobe_orders_sector_service_and_audio_across_the_cut() {
    // At this edge both the drive sample and the 68000 strobe use their
    // normal grids. Move the sector deadline by one tick, and exercise each
    // side of the sample with the adjacent legal 68000 strobes.
    let t = Grid::CDDA_PAIR * 147 * 5;
    let cpu = u64::from(Grid::M68000.get());
    let unshifted = final_nibble_strobe();
    for (comm, seek) in [(t - 1, t), (t, t), (t + 1, t), (t, t - cpu), (t, t + cpu)] {
        let (mut sys, _) = cd_boot(Board::Front, &FINAL_NIBBLE, false);
        tamper(&mut sys, |m| {
            send(m, track_cmd(1), 0);
            stage_command(m, [4, 0, 0, 0, 0, 3, 4, 5, 0, 0], seek, unshifted);
            drive_service_at(m, comm);
        });
        let events = replay_cd_edges(sys, [t - 1, t, t + 1, t + Grid::CDDA_PAIR + 1]);
        let relevant: Vec<_> = events
            .into_iter()
            .filter(|e| {
                matches!(
                    e,
                    Event::NgcdResponse { .. } | Event::NgcdCommunication { .. }
                ) || event_at(*e) == t
            })
            .collect();
        let reply = Event::NgcdResponse {
            at: seek,
            packet: [2, 0, 0, 0, 0, 0, 0, 0, 0, 8],
        };
        let pair = Event::NgcdCdda {
            at: t,
            lba: 1,
            pair: 146,
            sample: audio_at(FIRST + 1, 146),
        };
        let communication = Event::NgcdCommunication { at: comm };
        let expected = if seek < t {
            vec![reply]
        } else if comm > seek {
            vec![pair, reply]
        } else {
            vec![communication, pair, reply]
        };
        assert_eq!(relevant, expected);
    }
}

#[test]
fn command_on_shortened_cdz_period_drains_communication_after_the_strobe() {
    // Play shortens the period with one or two of the new periods already
    // elapsed. Only the communication ticks were due before the command.
    let cpu = u64::from(Grid::M68000.get());
    let period = Grid::CDZ_DATA_SECTOR;
    let t = cpu + 2 * period;
    let unshifted = final_nibble_strobe();
    for second_due in [t - 1, t, t + 1] {
        let (mut sys, _) = cd_boot(Board::Cdz, &FINAL_NIBBLE, true);
        tamper(&mut sys, |m| {
            dec_write(m, 10, 0x84);
            stage_command(m, track_cmd(1), t, unshifted);
            let origin = second_due - 2 * period;
            drive_service_at(m, origin + Grid::IDLE_COMM);
        });
        // The first slot strictly after the strobe, on the same divider phase.
        let first = if second_due > t {
            second_due
        } else {
            second_due + period
        };
        let trace = replay_cd_edges(sys, [t - 1, t, t + 1, first + period + 1]);
        let mut expected = vec![
            Event::NgcdResponse {
                at: t,
                packet: [1, 2, 0, 1, 0, 0, 0, 0, 0, 6],
            },
            Event::NgcdCommunication { at: t },
        ];
        if second_due <= t {
            expected.push(Event::NgcdCommunication { at: t });
        }
        for (at, lba) in [(first, 0), (first + period, 1)] {
            expected.push(Event::NgcdSector { at, lba });
            expected.push(Event::NgcdCommunication { at });
        }
        assert_eq!(trace, expected, "second slot at {second_due}");
    }
}

#[test]
fn restore_between_play_and_the_first_sector_keeps_every_slot() {
    // Drive §3, #5463. Play arrives with one data period already elapsed since
    // the idle exchange. Save after it and before the first sector, in memory
    // and as a File for a second machine.
    let t = u64::from(Grid::M68000.get()) + 2 * Grid::CDZ_DATA_SECTOR;
    let unshifted = final_nibble_strobe();
    for board in [Board::Front, Board::Cdz] {
        let period = CdSpeed::Native.data_period(board);
        let staged = || {
            let (mut sys, _) = cd_boot(board, &FINAL_NIBBLE, true);
            tamper(&mut sys, |m| {
                dec_write(m, 10, 0x84);
                stage_command(m, track_cmd(1), t, unshifted);
                drive_service_at(m, t - 1 - period + Grid::IDLE_COMM);
            });
            sys
        };
        let first = t - 1 + period;
        let end = first + period + 1;
        let expected = replay_cd_edges(staged(), [t + 1, first, first + 1, end]);
        let sectors: Vec<_> = expected
            .iter()
            .filter(|event| matches!(event, Event::NgcdSector { .. }))
            .copied()
            .collect();
        assert_eq!(
            sectors,
            [
                Event::NgcdSector { at: first, lba: 0 },
                Event::NgcdSector {
                    at: first + period,
                    lba: 1
                },
            ],
            "{board:?}"
        );

        let mut source = staged();
        let mut slot = source.slot();
        let mut trace = Inspect::trace(CdTrace::default(), TableKind::Fast);
        pcm_to(
            &mut source,
            &mut trace,
            &mut slot,
            t + 1,
            &mut AudioFrames::default(),
        );
        let mut file = vec![0; 9 * 1024 * 1024];
        let mut scratch = source.state_scratch();
        let len = source.save_ngcd_file(&mut file, &mut scratch).unwrap();

        let (mut restored, _) = cd_boot(board, &FINAL_NIBBLE, true);
        let mut scratch = restored.state_scratch();
        let mut directory = top_state::file::Directory::new(32);
        restored
            .load_ngcd_file(&file[..len], &mut scratch, &mut directory)
            .unwrap();
        let mut slot = restored.slot();
        pcm_to(
            &mut restored,
            &mut trace,
            &mut slot,
            end,
            &mut AudioFrames::default(),
        );
        assert_eq!(trace.obs.0, expected, "{board:?}");
    }
}

#[test]
fn cdz_resume_drains_communication_only_then_publishes_the_retained_sector() {
    // At the second elapsed slot, the final RESUME nibble must not cause
    // two publications between 68000 grants. Replay across the strobe.
    let period = Grid::CDZ_DATA_SECTOR;
    let t = 2 * period;
    let unshifted = final_nibble_strobe();
    let (mut sys, _) = cd_boot(Board::Cdz, &FINAL_NIBBLE, true);
    tamper(&mut sys, |m| {
        start_mode1(m, 0);
        send(m, [6, 0, 0, 0, 0, 0, 0, 0, 0, 0], 0);
        stage_command(m, [7, 0, 0, 0, 0, 0, 0, 0, 0, 0], t, unshifted);
    });
    let next = t + period;
    assert_eq!(
        replay_cd_edges(sys, [t - 1, t, t + 1, next + 1]),
        [
            Event::NgcdResponse {
                at: t,
                packet: [1, 0, 0, 0, 0, 0, 0, 0, 0, 9],
            },
            Event::NgcdCommunication { at: t },
            Event::NgcdCommunication { at: t },
            Event::NgcdSector { at: next, lba: 0 },
            Event::NgcdCommunication { at: next },
        ]
    );
}

#[test]
fn saved_media_identity_must_match_before_a_restore_mutates_the_board() {
    let (original, _) = cd_boot(Board::EarlyTop, &STOP_CPU, false);
    let mut scratch = original.state_scratch();
    let mut file = vec![0; 9 * 1024 * 1024];
    let len = original.save_ngcd_file(&mut file, &mut scratch).unwrap();
    let mut positional = vec![0; original.ngcd_positional_size()];
    original
        .save_ngcd_positional(&mut positional, &mut scratch)
        .unwrap();

    let (mut other, _) = cd_boot(Board::EarlyTop, &STOP_CPU, true);
    let mut slot = other.slot();
    run(&mut other, &mut Play, 10_000, &mut slot);
    let before = hash(&mut other);
    let mut scratch = other.state_scratch();
    assert!(
        other
            .load_ngcd_positional(&positional, &mut scratch)
            .is_err()
    );
    assert!(
        other
            .load_ngcd_file(
                &file[..len],
                &mut scratch,
                &mut top_state::file::Directory::new(32)
            )
            .is_err()
    );
    assert_eq!(hash(&mut other), before);
}

#[test]
fn stops_mute_audio_and_allow_play_after_an_idle_exchange() {
    for serial in [true, false] {
        let (mut sys, _) = cd_boot(Board::Front, &STOP_CPU, false);
        let mut slot = sys.slot();
        let mut trace = Inspect::trace(CdTrace::default(), TableKind::Fast);
        tamper(&mut sys, |m| send(m, track_cmd(1), 0));
        let stop = Grid::CDDA_PAIR + 1;
        run(&mut sys, &mut trace, stop, &mut slot);
        tamper(&mut sys, |m| {
            assert_ne!(read(m, 0xff_0188, Size::Word), 0);
            if serial {
                send(m, [1, 0, 0, 0, 0, 0, 0, 0, 0, 0], stop);
                assert_eq!(receive(m), [0, 0, 0, 0, 0, 0, 0, 0, 0, 0xa]);
            } else {
                cpu_access(m, 0xff_0000, CycleKind::Write, Size::Word, 0, stop);
                send(m, [0; 10], stop);
                assert_eq!(&receive(m)[..4], &[0, 2, 0, 1]);
            }
            assert_eq!(read(m, 0xff_0188, Size::Word), 0);
            assert_eq!(read(m, 0xff_018a, Size::Word), 0);
            assert_eq!(m.controls.drive.audio_cursor(), None);
        });
        let idle = Grid::IDLE_COMM;
        trace.obs.0.clear();
        run(&mut sys, &mut trace, idle + 1, &mut slot);
        assert_eq!(trace.obs.0, [Event::NgcdCommunication { at: idle }]);
        tamper(&mut sys, |m| {
            send(m, track_cmd(2), idle + 1);
            assert_eq!(&receive(m)[..4], &[1, 2, 0, 2]);
            assert_eq!(m.controls.drive.audio_cursor(), Some((SECOND, 0)));
        });
    }
}

#[test]
fn scans_clamp_to_the_program_area_and_retain_the_selected_stream() {
    let (mut sys, _) = cd_boot(Board::Front, &STOP_CPU, false);
    tamper(&mut sys, |m| {
        let forward = [8, 0, 0, 0, 0, 0, 0, 0, 0, 0];
        let backward = [9, 0, 0, 0, 0, 0, 0, 0, 0, 0];
        send(m, track_cmd(2), 0);
        send(m, [1, 0, 0, 0, 0, 0, 0, 0, 0, 0], 0);
        send(m, backward, 0);
        assert_eq!(receive(m)[0], 3);
        assert_eq!(&query(m, 0, 0, 0)[..8], &[1, 0, 0, 0, 0, 2, 4, 5]);
        send(m, backward, 0);
        assert_eq!(receive(m)[0], 3);
        assert_eq!(&query(m, 0, 0, 0)[..8], &[1, 0, 0, 0, 0, 2, 0, 0]);
        assert_eq!(m.controls.drive.audio_cursor(), None);
        assert_eq!(m.controls.next_comm, Grid::IDLE_COMM);

        send(m, [4, 0, 0, 0, 0, 4, 0, 0, 0, 0], 0);
        assert_eq!(receive(m)[0], 2);
        send(m, forward, 0);
        assert_eq!(receive(m)[0], 3);
        assert_eq!(&query(m, 0, 0, 0)[..8], &[1, 0, 0, 0, 0, 5, 0, 0]);
        assert_eq!(m.controls.drive.audio_cursor(), None);
        assert_eq!(m.controls.next_comm, Grid::IDLE_COMM);
        send(m, forward, 0);
        assert_eq!(receive(m)[0], 3);
        assert_eq!(&query(m, 0, 0, 0)[..8], &[0xc, 0, 0, 0, 0, 5, 1, 4]);

        send(m, track_cmd(2), 0);
        send(m, forward, 0);
        assert_eq!(receive(m)[0], 3);
        assert_eq!(&query(m, 0, 0, 0)[..8], &[1, 0, 0, 0, 0, 4, 4, 5]);
        assert_eq!(m.controls.drive.audio_cursor(), Some((SECOND, 0)));
    });
}

#[test]
fn data_and_audio_end_at_lead_out_and_report_six_sets_end() {
    for data in [true, false] {
        let (mut sys, _) = boot_tracks(
            Board::Front,
            &STOP_CPU,
            Box::new([CdTrack {
                start: 0,
                index_one: FIRST,
                data,
            }]),
            FIRST + 1,
        );
        tamper(&mut sys, |m| {
            dec_write(m, 10, 0x84);
            send(m, track_cmd(1), 0);
        });
        let mut slot = sys.slot();
        let mut trace = Inspect::trace(CdTrace::default(), TableKind::Fast);
        let end = Grid::CDDA_SECTOR + Grid::CDDA_PAIR + 1;
        run(&mut sys, &mut trace, end, &mut slot);
        assert_eq!(
            trace
                .obs
                .0
                .iter()
                .filter(|e| matches!(e, Event::NgcdSector { lba: 0, .. }))
                .count(),
            usize::from(data)
        );
        assert_eq!(
            trace
                .obs
                .0
                .iter()
                .filter(|e| matches!(e, Event::NgcdCdda { lba: 0, .. }))
                .count(),
            if data { 0 } else { 588 }
        );
        assert!(trace.obs.0.iter().all(|e| !matches!(
            e,
            Event::NgcdSector { lba: 1.., .. } | Event::NgcdCdda { lba: 1.., .. }
        )));
        tamper(&mut sys, |m| {
            send(m, [0; 10], end);
            assert_eq!(receive(m)[0], 0xc);
            assert_eq!(read(m, 0xff_0188, Size::Word), 0);
            send(m, [6, 0, 0, 0, 0, 0, 0, 0, 0, 0], end);
            assert_eq!(receive(m)[0], 4);
            assert_eq!(
                &query(m, 6, 0, end)[..9],
                &[0xc, 6, 0, 0, 0, 0, 0, 0, u8::from(data) * 4]
            );
        });
    }
}

#[test]
fn final_data_sector_switches_to_audio_at_the_next_track_boundary() {
    let (mut sys, _) = cd_boot(Board::Cdz, &STOP_CPU, true);
    tamper(&mut sys, |m| {
        dec_write(m, 10, 0x84);
        // 00:03:44 is the last absolute sector of track one.
        send(m, [3, 0, 0, 0, 0, 3, 4, 4, 0, 0], 0);
        assert_eq!(&receive(m)[..4], &[1, 2, 0, 1]);
    });
    let at = Grid::CDZ_DATA_SECTOR;
    let mut slot = sys.slot();
    let mut trace = Inspect::trace(CdTrace::default(), TableKind::Fast);
    run(&mut sys, &mut trace, at + 1, &mut slot);
    assert_eq!(
        trace.obs.0,
        [
            Event::NgcdSector {
                at,
                lba: SECOND - 1 - FIRST
            },
            Event::NgcdCommunication { at },
            Event::NgcdCdda {
                at,
                lba: SECOND - FIRST,
                pair: 0,
                sample: audio_at(SECOND, 0)
            },
        ]
    );
    tamper(&mut sys, |m| {
        assert_eq!(&query(m, 2, 0, at + 1)[..6], &[1, 2, 0, 2, 0, 1]);
        assert_eq!(m.controls.next_comm, at + Grid::CDDA_SECTOR);
    });
}

#[test]
fn inconsistent_drive_deadlines_are_refused_in_every_state_form() {
    let (mut sys, _) = cd_boot(Board::Cdz, &STOP_CPU, false);
    let mut slot = sys.slot();
    run(&mut sys, &mut Play, 2 * Grid::IDLE_COMM + 1, &mut slot);
    let before = hash(&mut sys);
    let c = sys.machine().controls;
    let mut scratch = sys.state_scratch();
    let mut positional = vec![0; sys.ngcd_positional_size()];
    let mut file = vec![0; 9 * 1024 * 1024];
    let mut directory = top_state::file::Directory::new(32);
    for forge_origin in [false, true] {
        tamper(&mut sys, |m| {
            if forge_origin {
                // Both timestamps still bound the cut, but hundreds of periods
                // could otherwise be drained from an old origin at a far cut.
                m.controls.drive.last_service = 0;
            } else {
                m.controls.next_comm += 1;
            }
        });
        sys.save(&mut slot).unwrap();
        sys.save_ngcd_positional(&mut positional, &mut scratch)
            .unwrap();
        let len = sys.save_ngcd_file(&mut file, &mut scratch).unwrap();
        tamper(&mut sys, |m| m.controls = c);

        assert_eq!(sys.load(&mut slot), Err(StateError::InvalidScalar));
        assert_eq!(
            sys.load_ngcd_positional(&positional, &mut scratch),
            Err(StateError::InvalidScalar)
        );
        assert!(matches!(
            sys.load_ngcd_file(&file[..len], &mut scratch, &mut directory),
            Err(top_state::file::Error::Scalar(StateError::InvalidScalar))
        ));
        assert_eq!(hash(&mut sys), before);
    }
}

/// Subscribed to the Neo bus telemetry, keeping the decoder's buffer facts (T-NGCD-DMA).
#[derive(Default)]
struct BufferFacts(Vec<top_bus::NeoBusEvent>);

impl Observer for BufferFacts {
    const ENABLED: bool = true;
    const NEO_BUS_TELEMETRY: bool = true;
    type Reason = ();

    fn wants_neo_bus(&self) -> bool {
        true
    }

    fn neo_bus(&mut self, event: top_bus::NeoBusEvent) {
        if matches!(event, top_bus::NeoBusEvent::CdSectorBuffered { .. }) {
            self.0.push(event);
        }
    }

    fn event(&mut self, _: u8, _: &Event) {}

    fn apply(&mut self, _: u16, _: &Apply) {}

    fn probe(&mut self, _: &ProbeEvent, _: bool) -> Flow<()> {
        Flow::Continue
    }
}

impl Rewind for BufferFacts {
    type Mark = usize;

    fn mark(&mut self) -> usize {
        self.0.len()
    }

    fn rewind(&mut self, mark: &usize) {
        self.0.truncate(*mark);
    }
}

#[test]
fn an_observer_is_told_where_each_sector_landed_in_the_decoder_buffer() {
    use top_bus::NeoBusEvent;

    let (mut sys, _) = cd_boot(Board::Front, &STOP_CPU, true);
    let mut slot = sys.slot();
    tamper(&mut sys, |m| {
        dec_write(m, 10, 0x84);
        send(m, track_cmd(1), 0);
    });
    let mut trace = Inspect::trace(BufferFacts::default(), TableKind::Fast);
    run(&mut sys, &mut trace, 2 * Grid::DATA_SECTOR + 1, &mut slot);
    let [
        NeoBusEvent::CdSectorBuffered {
            lba: Some(0),
            position: first,
            at: first_at,
        },
        NeoBusEvent::CdSectorBuffered {
            lba: Some(1),
            position: second,
            at: second_at,
        },
    ] = trace.obs.0[..]
    else {
        panic!("two buffered sectors expected, got {:?}", trace.obs.0);
    };
    assert_eq!(
        (first_at, second_at),
        (Grid::DATA_SECTOR, 2 * Grid::DATA_SECTOR)
    );
    // The write pointer advances by one 2,352-byte block per sector.
    assert_eq!(second, first.wrapping_add(2352));
}
