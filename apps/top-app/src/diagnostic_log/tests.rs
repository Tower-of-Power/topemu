// SPDX-License-Identifier: MPL-2.0
use std::{num::NonZeroU64, path::Path};

use top_core::{
    Board, CdBios, CdBiosStatus, CdModel, CdRegion, CdToc, CdTrack, MdCd, MdOptions, Mode1Config,
    System, WordRamProfile,
};
use top_host_api::{HostEvent, HostEventKind};
use top_runtime::{Command, MonotonicClock, Reply, Runtime};
use top_session::{Format, FrameDigests, NativeSession};

use super::Run;
use crate::{GameRuntime, launch::tests::command};

fn write_word(code: &mut Vec<u16>, value: u16, address: u32) {
    let [a, b, c, d] = address.to_be_bytes();
    code.extend([
        0x33fc,
        value,
        u16::from_be_bytes([a, b]),
        u16::from_be_bytes([c, d]),
    ]);
}

fn synthetic_cd() -> NativeSession<MdCd> {
    let mut sub = vec![0x0007, 0xfff0, 0, 8];
    write_word(&mut sub, 4, 0xff_8036);
    // PLAY 00:02:00 and SEEK 00:02:10. Wait for the first command to
    // finish seeking before posting the second packet.
    for (offset, value) in [(0x42, 0x0300), (0x44, 0), (0x46, 2), (0x48, 0), (0x4a, 10)] {
        write_word(&mut sub, value, 0xff_8000 + offset);
    }
    sub.extend([0x0839, 0, 0x00ff, 0x8036, 0x66f6]); // BTST #0,$ff8036; BNE
    write_word(&mut sub, 0x1000, 0xff_8034);
    for (offset, value) in [
        (0x42, 0x0400),
        (0x44, 0),
        (0x46, 2),
        (0x48, 0x0100),
        (0x4a, 8),
    ] {
        write_word(&mut sub, value, 0xff_8000 + offset);
    }
    sub.extend([0x4e72, 0x2700]);
    cd_with_sub_program(sub)
}

fn cd_with_sub_program(sub: Vec<u16>) -> NativeSession<MdCd> {
    let mut main = Vec::new();
    for (i, word) in sub.into_iter().enumerate() {
        write_word(&mut main, word, 0x42_0000 + 2 * u32::try_from(i).unwrap());
    }
    write_word(&mut main, 0x8104, 0xc0_0004);
    write_word(&mut main, 0x8c81, 0xc0_0004);
    write_word(&mut main, 0x8144, 0xc0_0004);
    main.extend([0x13fc, 1, 0x00a1, 0x2001, 0x4e72, 0x2700]); // release Sub reset
    let mut rom = vec![0; 0x800];
    rom[..8].copy_from_slice(&[0x00, 0xff, 0xff, 0xf0, 0, 0, 2, 0]);
    rom[0x100..0x110].copy_from_slice(b"SEGA MEGA DRIVE ");
    for (dst, word) in rom[0x200..].as_chunks_mut::<2>().0.iter_mut().zip(main) {
        dst.copy_from_slice(&word.to_be_bytes());
    }
    let toc = CdToc::new(
        vec![CdTrack {
            start: 0,
            index_one: 150,
            data: false,
        }]
        .into(),
        300,
    )
    .unwrap()
    .with_sectors(
        vec![
            top_core::CdSector {
                raw: [0; 2352],
                subcode: [0; 96]
            };
            300
        ]
        .into(),
    )
    .unwrap();
    let fingerprint = toc.media_digest();
    let toc = toc.with_fingerprint(fingerprint);
    let bios = CdBios::new(
        vec![0; top_core::CD_BIOS_LEN].into(),
        CdRegion::Usa,
        CdModel::Model1,
        CdBiosStatus::Candidate,
    )
    .unwrap();
    let system = System::<MdCd>::load_mode1(
        Mode1Config {
            board: Board::EARLY_NTSC,
            options: MdOptions::default(),
            bios,
            toc,
            phase: 0,
            drive_phase: 0,
            strict: false,
            word: WordRamProfile::default(),
        },
        &rom,
        Format::Raw,
        Box::default(),
        &[],
        None,
        NonZeroU64::MIN,
    )
    .unwrap();
    NativeSession::new_cd(system).unwrap()
}

fn record_synthetic_cd(
    run: &mut Run,
    directory: &Path,
    enabled: bool,
) -> (Vec<FrameDigests>, Vec<u8>) {
    let options = top_runtime::RuntimeOptions {
        playback: top_runtime::PlaybackConfig {
            rewind_enabled: Some(false),
            ..Default::default()
        },
        ..Default::default()
    };
    let mut game = GameRuntime::new(
        Runtime::spawn_with(MonotonicClock::default(), None, options, |_| {
            Ok(synthetic_cd())
        })
        .unwrap(),
    );
    if enabled {
        let log = run
            .enable(
                directory,
                "Synthetic Mega CD",
                None,
                &game.runtime.status(),
                |log| {
                    log.detail(format_args!("System: Mega CD\n\nSession events"));
                },
            )
            .unwrap();
        game.runtime
            .set_diagnostic_sink(Some(log.runtime_sink()))
            .unwrap();
        game.diagnostic_log = Some(log);
    }
    let mut digests = Vec::new();
    for field in 0..28 {
        if field == 1 || field == 2 {
            for buttons in [0x0010, if field == 1 { 0x0080 } else { 0 }] {
                command(
                    &mut game,
                    Command::Input(HostEvent {
                        at: None,
                        kind: HostEventKind::Pad { port: 0, buttons },
                    }),
                );
            }
        }
        command(&mut game, Command::RunField);
        digests.push(
            game.runtime
                .status()
                .digests
                .expect("completed A/V digests"),
        );
    }
    let Reply::State(state) = command(
        &mut game,
        Command::Save {
            label: "synthetic".into(),
        },
    ) else {
        panic!("no state");
    };
    if enabled {
        run.finish(&game.runtime.status(), "closed").unwrap();
    }
    game.runtime.shutdown().unwrap();
    (digests, state)
}

#[test]
fn synthetic_mega_cd_log_has_timestamped_play_and_seek_and_preserves_digests() {
    let dir = tempfile::tempdir().unwrap();
    let mut run = Run::new();
    let off = record_synthetic_cd(&mut run, dir.path(), false);
    assert_eq!(std::fs::read_dir(dir.path()).unwrap().count(), 0);
    let on = record_synthetic_cd(&mut run, dir.path(), true);
    assert!(off == on, "diagnostics changed A/V or state");
    let log = std::fs::read_to_string(run.path.unwrap()).unwrap();
    let events = log
        .split_once("\nSession events\n")
        .unwrap()
        .1
        .split_once("\nRun summary")
        .unwrap()
        .0;
    for message in [
        "CDD play track 1 LBA 0",
        "CDD seek track 1 LBA 10",
        "Input P1 pad 0x0080",
        "Input P1 pad 0x0000",
    ] {
        let line = events
            .lines()
            .find(|line| line.ends_with(message))
            .unwrap_or_else(|| panic!("missing {message}:\n{log}"));
        let (stamp, _) = line.split_once("] ").unwrap();
        let stamps: Vec<_> = stamp.split(" | ").collect();
        assert_eq!(stamps.len(), 3, "{line}");
        assert!(
            stamps[0]
                .strip_prefix("[f ")
                .unwrap()
                .parse::<u64>()
                .unwrap()
                > 0
        );
        assert!(stamps[1].contains(':') && stamps[1].ends_with(|c: char| c.is_ascii_digit()));
        assert!(stamps[2].starts_with('+'));
    }
    assert!(!events.contains("0x0010"), "{log}");
    for line in events.lines().filter(|line| !line.is_empty()) {
        assert!(line.starts_with("[f "), "{line}");
    }
    // Printed only under --nocapture, for a shareable synthetic example.
    println!("{events}");
}

#[test]
fn disabled_core_capture_stays_empty_even_when_the_guest_sends_commands() {
    use top_core::DiagnosticMachine as _;
    use top_host_api::{CoreSession as _, FrameOutputs, VideoOut};
    let mut session = synthetic_cd();
    for _ in 0..28 {
        let mut out = FrameOutputs {
            video: VideoOut::None,
            audio: &mut Discard,
            effects: &mut Discard,
        };
        let outcome = session.run_frame(
            top_host_api::RunControl {
                video: false,
                audio: false,
                audio_never_needed: false,
                phase: top_host_api::ExecutionPhase::Retained,
            },
            &mut out,
        );
        assert_eq!(outcome, top_host_api::RunOutcome::FrameDone);
        assert_eq!(
            session.drain_diagnostics(&mut |event| panic!("disabled event: {event:?}")),
            0
        );
    }
}

#[test]
fn synthetic_mega_cd_status_polls_stay_bounded_over_ten_seconds() {
    use top_core::DiagnosticMachine as _;
    use top_host_api::{
        CoreSession as _, ExecutionPhase, FrameOutputs, RunControl, RunOutcome, VideoOut,
    };
    use top_runtime::diagnostics::{Entry, Stamp};

    let mut sub = vec![0x0007, 0xfff0, 0, 8];
    write_word(&mut sub, 0x10, 0xff_8032); // Enable the CDD interrupt.
    write_word(&mut sub, 4, 0xff_8036); // Enable the command clock.
    for offset in (0xff_8042..=0xff_8048).step_by(2) {
        write_word(&mut sub, 0, offset);
    }
    sub.extend([0x4e72, 0x2000, 0x60fa]); // STOP and loop on each request.
    sub.resize(0x70 / 2, 0);
    sub.extend([0, 0x80]); // Level 4 autovector.
    sub.resize(0x80 / 2, 0);
    // Send a status packet with checksum F for the next exchange.
    write_word(&mut sub, 15, 0xff_804a);
    sub.push(0x4e73); // RTE.
    let mut session = cd_with_sub_program(sub);
    session.set_diagnostics(true);
    let status = top_runtime::Status::default();
    let dir = tempfile::tempdir().unwrap();
    let mut run = Run::new();
    let log = run
        .enable(dir.path(), "Polling fixture", None, &status, |_| {})
        .unwrap();
    let sink = log.runtime_sink();
    let mut field = 0;
    let hz = session.ticks_per_second().get();
    while session.cut().edge < 10 * hz {
        assert_eq!(
            session.run_frame(
                RunControl {
                    video: false,
                    audio: false,
                    audio_never_needed: false,
                    phase: ExecutionPhase::Retained,
                },
                &mut FrameOutputs {
                    video: VideoOut::None,
                    audio: &mut Discard,
                    effects: &mut Discard
                },
            ),
            RunOutcome::FrameDone
        );
        field += 1;
        let stamp = Stamp {
            field,
            emulated_ms: session.cut().edge * 1000 / hz,
        };
        sink(stamp, Entry::Position);
        assert_eq!(
            session.drain_diagnostics(&mut |event| sink(stamp, Entry::Core(event))),
            0
        );
    }
    run.finish(&status, "closed").unwrap();
    let log = std::fs::read_to_string(run.path.unwrap()).unwrap();
    let events = log.lines().filter(|line| line.starts_with("[f ")).count();
    let repeated: u32 = log
        .lines()
        .filter_map(|line| {
            let (_, amount) = line.split_once("CDD unchanged polls (")?;
            amount.split_once(" status,")?.0.parse::<u32>().ok()
        })
        .sum();
    assert!(log.contains("CDD status query"), "{log}");
    assert!(repeated > 700, "only {repeated} status polls: {log}");
    assert!(
        events < 30,
        "{events} event lines for {repeated} polls: {log}"
    );
}

#[test]
fn repeated_field_patterns_keep_first_changes_gaps_and_health_totals() {
    use top_runtime::diagnostics::{DiagnosticEvent, Drive, Entry, Stamp};

    let status = top_runtime::Status::default();
    let dir = tempfile::tempdir().unwrap();
    let mut run = Run::new();
    let log = run
        .enable(dir.path(), "Periodic fixture", None, &status, |_| {})
        .unwrap();
    let sink = log.runtime_sink();
    let mut query = 0;
    for field in 1..=600 {
        let stamp = Stamp {
            field,
            emulated_ms: field * 1000 / 60,
        };
        sink(stamp, Entry::Position);
        let width = if field % 2 == 0 { 320 } else { 256 };
        log.0.lock().unwrap().note_video(width, 224, true);
        for _ in 0..=u8::from(field % 4 == 0) {
            sink(
                stamp,
                Entry::Core(DiagnosticEvent::DriveCommand {
                    drive: Drive::Cdd,
                    op: 2,
                    query: Some(query),
                    lba: None,
                    track: None,
                    valid_packet: true,
                    invalid_target: false,
                    reply_status: Some([if field < 400 { 1 } else { 4 }, query]),
                }),
            );
            query = (query + 1) % 3;
        }
        if !(304..310).contains(&field) {
            let modes = if field >= 310 { [0, 1] } else { [4, 5] };
            for mode in modes {
                sink(stamp, Entry::Core(DiagnosticEvent::WordRam { mode }));
            }
            sink(
                stamp,
                Entry::Core(DiagnosticEvent::SubIrqs { irq1: 0, irq2: 1 }),
            );
            for active in [true, false] {
                sink(stamp, Entry::Core(DiagnosticEvent::Stamp { active }));
            }
            for display in [false, true] {
                sink(
                    stamp,
                    Entry::Core(DiagnosticEvent::VdpMode {
                        h40: true,
                        interlace: 0,
                        display,
                    }),
                );
            }
        }
        if field == 100 {
            sink(
                stamp,
                Entry::Core(DiagnosticEvent::DecoderError {
                    drive: Drive::Cdd,
                    lba: 123,
                    no_sync: true,
                }),
            );
        }
        if field % 300 == 0 {
            sink(
                stamp,
                Entry::Health {
                    speed: 1.0,
                    p50: None,
                    p99: None,
                    audio: status.audio,
                    drive: None,
                },
            );
        }
    }
    run.finish(&status, "closed").unwrap();
    let log = std::fs::read_to_string(run.path.unwrap()).unwrap();
    let lines = log.lines().filter(|line| line.starts_with("[f ")).count();
    assert!(lines <= 30, "{lines} lines: {log}");
    assert_eq!(log.matches("Activity in ").count(), 2);
    assert_eq!(log.matches("returned status 0x4").count(), 3);
    for expected in [
        "Word RAM changes ×598",
        "IRQ2 ack ×299",
        "Word RAM changes paused after field 303",
        "Word RAM: 1M",
        "Word RAM: 2M",
        "Stamp job started",
        "Stamp job finished",
        "VDP mode changes ×598",
        "Video output changes ×298",
        "CD track/status replies ×372",
        "CDD decoder NOSYNC at LBA 123",
    ] {
        assert!(log.contains(expected), "missing {expected}: {log}");
    }
}

struct Discard;
impl top_host_api::AudioSink for Discard {
    fn push(&mut self, _: top_host_api::PcmBatch<'_>) {}
}
impl top_host_api::EffectSink for Discard {
    fn stage(&mut self, _: top_host_api::Effect) {}
}
